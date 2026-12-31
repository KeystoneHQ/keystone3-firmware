use super::signatures::SignatureScheme;
use super::wrapped_psbt::WrappedPsbt;
use crate::errors::{BitcoinError, Result};
use crate::parsed_tx::{ParseContext, ParsedTx};
use alloc::{
    collections::BTreeMap,
    string::{String, ToString},
    vec::Vec,
};
use bitcoin::bip32::{ChildNumber, DerivationPath, Fingerprint};
use bitcoin::hashes::{sha256, Hash};
use bitcoin::opcodes::all::{
    OP_CHECKSIG, OP_CHECKSIGADD, OP_CHECKSIGVERIFY, OP_CODESEPARATOR, OP_ELSE, OP_ENDIF, OP_IF,
    OP_NOTIF,
};
use bitcoin::opcodes::{Class, ClassifyContext};
use bitcoin::psbt::{Input, Psbt};
use bitcoin::script::Instruction;
use bitcoin::secp256k1::{PublicKey, Secp256k1, XOnlyPublicKey};
use bitcoin::taproot::{LeafVersion, TapLeafHash};
use bitcoin::{Script, ScriptBuf};

type Origin = (DerivationPath, PublicKey);

#[derive(Default)]
pub(super) struct InputOwnership {
    pub(super) path: Option<(String, bool)>,
    pub(super) taproot_signers: Vec<Origin>,
}

pub struct PsbtReview {
    digest: sha256::Hash,
    fingerprint: Fingerprint,
    wallet_keys: BTreeMap<DerivationPath, PublicKey>,
}

fn invalid(index: usize) -> BitcoinError {
    BitcoinError::InvalidTransaction(format!("input #{index} does not match the selected wallet"))
}

fn derive(context: &ParseContext, path: &DerivationPath, index: usize) -> Result<PublicKey> {
    for (parent, xpub) in &context.extended_public_keys {
        if let Some(suffix @ [ChildNumber::Normal { index: 0 | 1 }, ChildNumber::Normal { .. }]) =
            path.as_ref().strip_prefix(parent.as_ref())
        {
            return xpub
                .derive_pub(&Secp256k1::verification_only(), &suffix)
                .map(|x| x.public_key)
                .map_err(|_| invalid(index));
        }
    }
    Err(invalid(index))
}

fn single_script(
    input: &Input,
    path: &DerivationPath,
    key: PublicKey,
    index: usize,
) -> Result<ScriptBuf> {
    let key = bitcoin::PublicKey::new(key);
    let witness = ScriptBuf::new_p2wpkh(&key.wpubkey_hash().map_err(|_| invalid(index))?);
    if input.witness_script.is_some() {
        return Err(invalid(index));
    }
    match path.as_ref() {
        [ChildNumber::Hardened { index: 49 }, ..]
            if input.redeem_script.as_ref() == Some(&witness) =>
        {
            Ok(witness.to_p2sh())
        }
        [ChildNumber::Hardened { index: 84 }, ..]
        | [ChildNumber::Hardened { index: 44 }, ChildNumber::Hardened { index: 60 }, ..]
            if input.redeem_script.is_none() =>
        {
            Ok(witness)
        }
        [ChildNumber::Hardened { index: 44 }, ..] if input.redeem_script.is_none() => {
            Ok(ScriptBuf::new_p2pkh(&key.pubkey_hash()))
        }
        _ => Err(invalid(index)),
    }
}

fn leaf_uses_key(script: &Script, key: XOnlyPublicKey) -> bool {
    let mut pushed_key = false;
    let mut uses_key = false;
    for instruction in script.instructions() {
        match instruction {
            Ok(Instruction::PushBytes(bytes)) => pushed_key = bytes.as_bytes() == key.serialize(),
            Ok(Instruction::Op(op)) => {
                if matches!(op, OP_IF | OP_NOTIF | OP_ELSE | OP_ENDIF | OP_CODESEPARATOR)
                    || matches!(
                        op.classify(ClassifyContext::TapScript),
                        Class::SuccessOp | Class::IllegalOp | Class::ReturnOp
                    )
                {
                    return false;
                }
                uses_key |=
                    pushed_key && matches!(op, OP_CHECKSIG | OP_CHECKSIGVERIFY | OP_CHECKSIGADD);
                pushed_key = false;
            }
            Err(_) => return false,
        }
    }
    uses_key
}

pub(super) fn check_taproot(
    input: &Input,
    script: &Script,
    key: XOnlyPublicKey,
    leaves: &[TapLeafHash],
    index: usize,
) -> Result<()> {
    let secp = Secp256k1::verification_only();
    let output_key =
        XOnlyPublicKey::from_slice(&script.as_bytes()[2..]).map_err(|_| invalid(index))?;
    if leaves.is_empty() {
        if input.tap_internal_key == Some(key)
            && ScriptBuf::new_p2tr(&secp, key, input.tap_merkle_root).as_script() == script
        {
            return Ok(());
        }
    } else if leaves.iter().all(|leaf| {
        input
            .tap_scripts
            .iter()
            .any(|(control, (script, version))| {
                *version == LeafVersion::TapScript
                    && control.leaf_version == *version
                    && TapLeafHash::from_script(script, *version) == *leaf
                    && control.verify_taproot_commitment(&secp, output_key, script)
                    && leaf_uses_key(script, key)
            })
    }) {
        return Ok(());
    }
    Err(invalid(index))
}

impl WrappedPsbt {
    fn taproot_ownership(
        input: &Input,
        script: &Script,
        context: &ParseContext,
        index: usize,
    ) -> InputOwnership {
        let mut ownership = InputOwnership::default();
        for (key, (leaves, (fingerprint, path))) in &input.tap_key_origins {
            if *fingerprint != context.master_fingerprint {
                continue;
            }
            let [ChildNumber::Hardened { index: 86 }, .., branch, _] = path.as_ref() else {
                continue;
            };
            let Ok(derived) = derive(context, path, index) else {
                continue;
            };
            if derived.x_only_public_key().0 != *key
                || check_taproot(input, script, *key, leaves, index).is_err()
            {
                continue;
            }
            ownership.path.get_or_insert_with(|| {
                (
                    path.to_string().to_uppercase(),
                    *branch == ChildNumber::Normal { index: 0 },
                )
            });
            if Self::missing_taproot_signature(input, *key, leaves) {
                ownership.taproot_signers.push((path.clone(), derived));
            }
        }
        ownership
    }

    pub(super) fn input_ownership(
        &self,
        input: &Input,
        index: usize,
        context: &ParseContext,
        script: &Script,
    ) -> Result<InputOwnership> {
        if script.is_p2tr() {
            if context.multisig_wallet_config.is_some() {
                return Err(BitcoinError::InvalidPsbt(
                    "multisig with taproot is not supported".to_string(),
                ));
            }
            Ok(Self::taproot_ownership(input, script, context, index))
        } else {
            Ok(InputOwnership {
                path: self.get_my_key_path(&input.bip32_derivation, index, "input", context)?,
                ..Default::default()
            })
        }
    }

    pub(super) fn ecdsa_wallet_origins(
        &self,
        context: &ParseContext,
        index: usize,
        scheme: SignatureScheme,
    ) -> Result<Vec<Origin>> {
        let input = &self.psbt.inputs[index];
        let mut origins = Vec::new();
        let (_, script) = scheme.split_output(self.get_input_prevout(input, index)?)?;
        let multisig = context.multisig_wallet_config.is_some() || context.verify_code.is_some();
        for (key, (fp, path)) in &input.bip32_derivation {
            if *fp != context.master_fingerprint {
                continue;
            }
            if context.multisig_wallet_config.is_none() && derive(context, path, index)? != *key {
                return Err(invalid(index));
            }
            if !multisig && single_script(input, path, *key, index)? != *script {
                return Err(invalid(index));
            }
            origins.push((path.clone(), *key));
        }
        Ok(origins)
    }
}

impl PsbtReview {
    pub(crate) fn new(
        bytes: &[u8],
        wrapper: &WrappedPsbt,
        context: &ParseContext,
        tx: &mut ParsedTx,
        scheme: SignatureScheme,
    ) -> Result<Self> {
        let mut wallet_keys = BTreeMap::new();
        let will_sign = scheme == SignatureScheme::Bitcoin && tx.overview.need_sign;
        for (index, row) in tx.detail.from.iter_mut().enumerate() {
            let input = &wrapper.psbt.inputs[index];
            if row.path.is_some() {
                wrapper.verify_input_wallet(input, index, context)?;
            }
            if !will_sign {
                row.need_sign = false;
                continue;
            }
            let script = &wrapper.get_input_prevout(input, index)?.script_pubkey;
            let origins = if script.is_p2tr() {
                let verified =
                    WrappedPsbt::taproot_ownership(input, script, context, index).taproot_signers;
                let requested = input
                    .tap_key_origins
                    .iter()
                    .filter(|(key, (leaves, (fp, _)))| {
                        *fp == context.master_fingerprint
                            && (!leaves.is_empty() || input.tap_internal_key == Some(**key))
                            && WrappedPsbt::missing_taproot_signature(input, **key, leaves)
                    })
                    .count();
                if requested != verified.len() {
                    return Err(invalid(index));
                }
                verified
            } else {
                wrapper.ecdsa_wallet_origins(context, index, scheme)?
            };
            row.need_sign = !origins.is_empty();
            if row.need_sign && (row.path.is_none() || row.sign_status.is_none()) {
                return Err(BitcoinError::InvalidTransaction(format!(
                    "cannot verify input #{index} for signing with the selected wallet"
                )));
            }
            for (path, key) in origins {
                if wallet_keys.insert(path, key).is_some_and(|old| old != key) {
                    return Err(invalid(index));
                }
            }
        }
        tx.overview.need_sign = !wallet_keys.is_empty();
        Ok(Self {
            digest: sha256::Hash::hash(bytes),
            fingerprint: context.master_fingerprint,
            wallet_keys,
        })
    }

    pub fn sign(&self, bytes: &[u8], seed: &[u8], fingerprint: Fingerprint) -> Result<Psbt> {
        if fingerprint != self.fingerprint || sha256::Hash::hash(bytes) != self.digest {
            return Err(BitcoinError::InvalidPsbt(
                "PSBT or wallet changed after review".to_string(),
            ));
        }
        if self.wallet_keys.is_empty() {
            return Err(BitcoinError::NoMyInputs);
        }
        let secp = Secp256k1::new();
        for (path, expected) in &self.wallet_keys {
            let public_key =
                keystore::algorithms::secp256k1::get_private_key_by_seed(seed, &path.to_string())
                    .map_err(|e| BitcoinError::GetKeyError(e.to_string()))?
                    .public_key(&secp);
            if public_key != *expected {
                return Err(BitcoinError::GetKeyError(
                    "wallet key changed after review".to_string(),
                ));
            }
        }
        crate::sign_psbt_no_serialize(bytes, seed, fingerprint)
    }
}
