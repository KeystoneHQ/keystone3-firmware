use super::{
    bch,
    cashtokens::{split, Token},
    review::check_taproot,
    wrapped_psbt::WrappedPsbt,
};
use crate::errors::{BitcoinError, Result};
use alloc::vec::Vec;
use bitcoin::psbt::Input;
use bitcoin::script::Instruction;
use bitcoin::secp256k1::{Message, Secp256k1, Verification, VerifyOnly, XOnlyPublicKey};
use bitcoin::sighash::{Prevouts, SighashCache};
use bitcoin::{PublicKey, Script, ScriptBuf, Transaction, TxOut};

fn invalid(index: usize) -> BitcoinError {
    BitcoinError::InvalidTransaction(format!(
        "input #{index} has an invalid partial signature or signing script"
    ))
}

#[derive(Clone, Copy, PartialEq)]
enum Spend {
    Legacy,
    WitnessKeyHash,
    WitnessScriptHash,
}

fn spending_script<'a>(
    output: &'a Script,
    input: &'a Input,
    index: usize,
) -> Result<(&'a Script, Spend)> {
    let script = if output.is_p2sh() {
        input
            .redeem_script
            .as_deref()
            .filter(|s| s.to_p2sh().as_script() == output)
            .ok_or_else(|| invalid(index))?
    } else {
        output
    };
    if script.is_p2wsh() {
        let witness = input
            .witness_script
            .as_deref()
            .filter(|s| s.to_p2wsh().as_script() == script)
            .ok_or_else(|| invalid(index))?;
        Ok((witness, Spend::WitnessScriptHash))
    } else {
        Ok((
            script,
            if script.is_p2wpkh() {
                Spend::WitnessKeyHash
            } else {
                Spend::Legacy
            },
        ))
    }
}

fn has_signer(spend: Spend, script: &Script, key: &PublicKey) -> bool {
    if script.is_p2pkh() {
        script == ScriptBuf::new_p2pkh(&key.pubkey_hash()).as_script()
    } else if spend == Spend::WitnessKeyHash {
        key.wpubkey_hash()
            .is_ok_and(|hash| script == ScriptBuf::new_p2wpkh(&hash).as_script())
    } else {
        if script.p2pk_public_key().as_ref() == Some(key) {
            return true;
        }
        script.is_multisig()
            && script.instructions().any(|item| match item {
                Ok(Instruction::PushBytes(bytes)) => {
                    PublicKey::from_slice(bytes.as_bytes()).ok().as_ref() == Some(key)
                }
                _ => false,
            })
    }
}

fn verify_ecdsa<C: Verification>(
    input: &Input,
    index: usize,
    output: &TxOut,
    cache: &mut SighashCache<&Transaction>,
    secp: &Secp256k1<C>,
) -> Result<()> {
    let (script, spend) = spending_script(&output.script_pubkey, input, index)?;
    for (key, sig) in &input.partial_sigs {
        let ty = sig.sighash_type;
        if input
            .sighash_type
            .is_some_and(|requested| requested != ty.into())
            || !has_signer(spend, script, key)
        {
            return Err(invalid(index));
        }
        let message = if spend == Spend::WitnessKeyHash {
            Message::from(
                cache
                    .p2wpkh_signature_hash(index, script, output.value, ty)
                    .map_err(|_| invalid(index))?,
            )
        } else if spend == Spend::WitnessScriptHash {
            Message::from(
                cache
                    .p2wsh_signature_hash(index, script, output.value, ty)
                    .map_err(|_| invalid(index))?,
            )
        } else {
            Message::from(
                cache
                    .legacy_signature_hash(index, script, ty.to_u32())
                    .map_err(|_| invalid(index))?,
            )
        };
        secp.verify_ecdsa(&message, &sig.signature, &key.inner)
            .map_err(|_| invalid(index))?;
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum SignatureScheme {
    Bitcoin,
    BitcoinCash,
}

impl SignatureScheme {
    /// The locking script of an output and, on Bitcoin Cash, the token in front of it.
    pub(super) fn split_output(self, output: &TxOut) -> Result<(Option<Token<'_>>, &Script)> {
        match self {
            Self::Bitcoin => Ok((None, &output.script_pubkey)),
            Self::BitcoinCash => split(&output.script_pubkey),
        }
    }
}

pub(crate) struct InputSignatures<'a> {
    wrapper: &'a WrappedPsbt,
    pub(super) scheme: SignatureScheme,
    cache: SighashCache<&'a Transaction>,
    prevouts: Option<Vec<&'a TxOut>>,
    secp: Option<Secp256k1<VerifyOnly>>,
    first_wallet_error: Option<BitcoinError>,
}

impl<'a> InputSignatures<'a> {
    pub(crate) fn new(wrapper: &'a WrappedPsbt, scheme: SignatureScheme) -> Self {
        Self {
            wrapper,
            scheme,
            cache: SighashCache::new(&wrapper.psbt.unsigned_tx),
            prevouts: None,
            secp: None,
            first_wallet_error: None,
        }
    }

    pub(super) fn verify_for_review(&mut self, index: usize, wallet_candidate: bool) -> bool {
        if let Err(error) = self.verify(index) {
            if wallet_candidate {
                self.first_wallet_error.get_or_insert(error);
            }
            return false;
        }
        true
    }

    pub(super) fn finish_review(self, has_signable_input: bool) -> Result<()> {
        if !has_signable_input {
            if let Some(error) = self.first_wallet_error {
                return Err(error);
            }
        }
        Ok(())
    }

    pub(crate) fn verify(&mut self, index: usize) -> Result<()> {
        let input = &self.wrapper.psbt.inputs[index];
        if input.partial_sigs.is_empty()
            && input.tap_key_sig.is_none()
            && input.tap_script_sigs.is_empty()
        {
            return Ok(());
        }
        let output = self.wrapper.get_input_prevout(input, index)?;
        let secp = self.secp.get_or_insert_with(Secp256k1::verification_only);
        let is_bch = self.scheme == SignatureScheme::BitcoinCash;
        if !is_bch {
            if !input.partial_sigs.is_empty() {
                verify_ecdsa(input, index, output, &mut self.cache, secp)?;
            }
            if input.tap_key_sig.is_none() && input.tap_script_sigs.is_empty() {
                return Ok(());
            }
        }
        if self.prevouts.is_none() {
            self.prevouts = Some(
                self.wrapper
                    .psbt
                    .inputs
                    .iter()
                    .enumerate()
                    .map(|(i, inp)| self.wrapper.get_input_prevout(inp, i))
                    .collect::<Result<Vec<_>>>()?,
            );
        }
        let prevouts = self.prevouts.as_deref().ok_or(BitcoinError::InvalidInput)?;
        if is_bch {
            let tx = &self.wrapper.psbt.unsigned_tx;
            return bch::verify_input_signatures(tx, input, index, prevouts, secp);
        }
        let prevouts = Prevouts::All(prevouts);
        let script = &output.script_pubkey;
        if !script.is_p2tr() {
            return Err(invalid(index));
        }
        if let Some(sig) = input.tap_key_sig {
            if input
                .sighash_type
                .is_some_and(|t| t != sig.sighash_type.into())
            {
                return Err(invalid(index));
            }
            let key =
                XOnlyPublicKey::from_slice(&script.as_bytes()[2..]).map_err(|_| invalid(index))?;
            let hash = self
                .cache
                .taproot_key_spend_signature_hash(index, &prevouts, sig.sighash_type)
                .map_err(|_| invalid(index))?;
            secp.verify_schnorr(&sig.signature, &Message::from(hash), &key)
                .map_err(|_| invalid(index))?;
        }
        for (&(key, leaf), sig) in &input.tap_script_sigs {
            if input
                .sighash_type
                .is_some_and(|t| t != sig.sighash_type.into())
            {
                return Err(invalid(index));
            }
            check_taproot(input, script, key, &[leaf], index)?;
            let hash = self
                .cache
                .taproot_script_spend_signature_hash(index, &prevouts, leaf, sig.sighash_type)
                .map_err(|_| invalid(index))?;
            secp.verify_schnorr(&sig.signature, &Message::from(hash), &key)
                .map_err(|_| invalid(index))?;
        }

        Ok(())
    }
}

impl WrappedPsbt {
    pub(crate) fn verified_sign_status(&self, scheme: SignatureScheme) -> crate::PsbtSignStatus {
        let mut signatures = InputSignatures::new(self, scheme);
        let sign_status =
            if (0..self.psbt.inputs.len()).all(|index| signatures.verify(index).is_ok()) {
                self.get_overall_sign_status()
            } else {
                Some("Unknown".into())
            };
        crate::PsbtSignStatus {
            is_completed: sign_status.as_deref() == Some("Completed"),
            sign_status,
        }
    }
}
