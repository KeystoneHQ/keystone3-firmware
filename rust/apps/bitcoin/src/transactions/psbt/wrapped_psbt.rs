use super::review::InputOwnership;
use super::signatures::{InputSignatures, SignatureScheme};
use crate::errors::{BitcoinError, Result};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;

use bitcoin::script::Instruction;
use itertools::Itertools;

use crate::addresses::address::Address;
use crate::addresses::cashaddr::CashAddrCodec;
use crate::network::{self, CustomNewNetwork};
use crate::transactions::parsed_tx::{
    add_amount, ParseContext, ParsedInput, ParsedOutput, TxParser,
};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::str::{Chars, FromStr};
use keystore::algorithms::secp256k1::derive_public_key;

use crate::multi_sig::wallet::calculate_multi_sig_verify_code;
use crate::multi_sig::MultiSigFormat;
use bitcoin::bip32::{ChildNumber, DerivationPath, Fingerprint, KeySource, Xpub};
use bitcoin::psbt::{GetKey, KeyRequest, Psbt};
use bitcoin::psbt::{Input, Output};
use bitcoin::secp256k1::{Secp256k1, Signing, XOnlyPublicKey};
use bitcoin::taproot::TapLeafHash;
use bitcoin::transaction::{predict_weight, InputWeightPrediction};
use bitcoin::{secp256k1, NetworkKind};
use bitcoin::{Network, PrivateKey};
use bitcoin::{PublicKey, Script, ScriptBuf, TxOut};

pub struct WrappedPsbt {
    pub(crate) psbt: Psbt,
}

//TODO: use it later
#[allow(unused)]
pub enum SignStatus {
    Completed,
    PartlySigned,
    IdenticalPartlySigned(u32, u32),
    Unsigned,
    Invalid,
}

struct Keystore {
    mfp: Fingerprint,
    seed: Vec<u8>,
}

impl GetKey for Keystore {
    type Error = BitcoinError;

    fn get_key<C: Signing>(
        &self,
        key_request: KeyRequest,
        _: &Secp256k1<C>,
    ) -> core::result::Result<Option<PrivateKey>, Self::Error> {
        match key_request {
            KeyRequest::Bip32((fingerprint, path)) => {
                if self.mfp == fingerprint {
                    let key = keystore::algorithms::secp256k1::get_private_key_by_seed(
                        &self.seed,
                        &path.to_string(),
                    )
                    .map_err(|e| BitcoinError::GetKeyError(e.to_string()))?;
                    Ok(Some(PrivateKey::new(key, Network::Bitcoin)))
                } else {
                    Err(BitcoinError::GetKeyError("mfp is not match".to_string()))
                }
            }
            _ => Err(BitcoinError::GetKeyError(
                "get private key by public key is not supported".to_string(),
            )),
        }
    }
}

impl WrappedPsbt {
    fn input_weight_prediction(
        &self,
        input: &Input,
        index: usize,
        scheme: SignatureScheme,
    ) -> Option<InputWeightPrediction> {
        let prevout = self.get_input_prevout(input, index).ok()?;
        let (_, script) = scheme.split_output(prevout).ok()?;
        if script.is_p2pkh() {
            Some(InputWeightPrediction::P2PKH_COMPRESSED_MAX)
        } else if script.is_p2wpkh() {
            Some(InputWeightPrediction::P2WPKH_MAX)
        } else if script.is_p2sh()
            && input
                .redeem_script
                .as_ref()
                .is_some_and(|redeem| redeem.is_p2wpkh())
            && input.witness_script.is_none()
        {
            Some(InputWeightPrediction::new(23, [72usize, 33usize]))
        } else if script.is_p2tr() && input.tap_scripts.is_empty() {
            Some(if input.sighash_type.is_some() {
                InputWeightPrediction::P2TR_KEY_NON_DEFAULT_SIGHASH
            } else {
                InputWeightPrediction::P2TR_KEY_DEFAULT_SIGHASH
            })
        } else {
            // Multisig/script-path vsize cannot be estimated reliably here. The absolute-fee
            // warning still applies without guessing their fee rate.
            None
        }
    }

    pub(crate) fn estimated_signed_vbytes(&self, scheme: SignatureScheme) -> Option<u64> {
        if self
            .psbt
            .inputs
            .iter()
            .enumerate()
            .any(|(index, input)| self.input_weight_prediction(input, index, scheme).is_none())
        {
            return None;
        }
        Some(
            predict_weight(
                self.psbt
                    .inputs
                    .iter()
                    .enumerate()
                    .filter_map(|(index, input)| {
                        self.input_weight_prediction(input, index, scheme)
                    }),
                self.psbt
                    .unsigned_tx
                    .output
                    .iter()
                    .map(|output| output.script_pubkey.len()),
            )
            .to_vbytes_ceil(),
        )
    }

    pub(super) fn check_amounts(&self) -> Result<()> {
        self.psbt
            .inputs
            .iter()
            .enumerate()
            .try_fold(0, |sum, (index, input)| {
                add_amount(sum, self.get_input_prevout(input, index)?.value.to_sat())
            })?;
        self.psbt
            .unsigned_tx
            .output
            .iter()
            .try_fold(0, |sum, output| add_amount(sum, output.value.to_sat()))?;
        Ok(())
    }

    pub fn sign(&mut self, seed: &[u8], mfp: Fingerprint) -> Result<Psbt> {
        self.check_amounts()?;
        let k = Keystore {
            mfp,
            seed: seed.to_vec(),
        };
        self.psbt
            .sign(&k, &secp256k1::Secp256k1::new())
            .map_err(|_| BitcoinError::SignFailure("unknown error".to_string()))?;
        Ok(self.psbt.clone())
    }

    pub(super) fn parse_input(
        &self,
        input: &Input,
        index: usize,
        context: &ParseContext,
        network: &network::Network,
        signatures: &mut InputSignatures,
    ) -> Result<ParsedInput> {
        let prevout = self.get_input_prevout(input, index)?;
        let value = prevout.value.to_sat();
        let (token, script) = signatures.scheme.split_output(prevout)?;
        let address = Address::from_script(script, network.clone())
            .ok()
            .map(|address| address.to_string());
        let unsigned_tx = &self.psbt.unsigned_tx;
        let tx_in = unsigned_tx
            .input
            .get(index)
            .ok_or(BitcoinError::InvalidInput)?;
        let ownership = self.input_ownership(input, index, context, &prevout.script_pubkey)?;
        let need_sign = self.need_sign_input(index, context, &ownership, signatures);
        let path = ownership.path;
        let sign_status = self.get_input_sign_status(input, index);
        let verified_wallet_input = need_sign.is_some() && path.is_some();
        let verified_ecdsa = verified_wallet_input
            && !prevout.script_pubkey.is_p2tr()
            && !input.partial_sigs.is_empty()
            && self.verify_input_wallet(input, index, context).is_ok();
        let wallet_signed = if prevout.script_pubkey.is_p2tr() {
            verified_wallet_input && ownership.taproot_signers.is_empty()
        } else {
            verified_ecdsa
                && self
                    .ecdsa_wallet_origins(context, index, signatures.scheme)
                    .is_ok_and(|origins| {
                        origins
                            .iter()
                            .all(|(_, key)| input.partial_sigs.contains_key(&PublicKey::new(*key)))
                    })
        };
        let (signed, required) = sign_status;
        let has_required_signatures = need_sign == Some(true)
            && verified_ecdsa
            && input.bip32_derivation.len() > 1
            && required > 0
            && signed >= required
            && self
                .get_multi_sig_script_and_format(input)
                .is_ok_and(|(script, _)| script.is_multisig());
        let is_multisig = sign_status.1 > 1;
        Ok(ParsedInput {
            address,
            amount: Self::format_amount(value, network),
            value,
            token: token.map(|token| token.to_string()),
            input_txid: tx_in.previous_output.txid.to_string(),
            input_vout: tx_in.previous_output.vout,
            path: path.clone().map(|v| v.0),
            sign_status: need_sign.map(|_| sign_status),
            is_multisig,
            is_external: path.is_some_and(|(_, external)| external),
            need_sign: need_sign.unwrap_or(false),
            wallet_signed,
            has_required_signatures,
            ecdsa_sighash_type: input
                .sighash_type
                .map(|v| v.ecdsa_hash_ty().unwrap_or(bitcoin::EcdsaSighashType::All))
                .unwrap_or(bitcoin::EcdsaSighashType::All)
                .to_u32() as u8,
        })
    }

    pub fn check_inputs(&self, context: &ParseContext) -> Result<()> {
        if self.psbt.inputs.is_empty() {
            return Err(BitcoinError::NoInputs);
        }
        self.check_amounts()?;
        let has_my_input = self
            .psbt
            .inputs
            .iter()
            .enumerate()
            .map(|(i, inp)| self.judge_my_input_then_check(inp, i, context))
            .fold(Ok(false), |acc, cur| match (acc, cur) {
                (Ok(b1), Ok(b2)) => Ok(b1 | b2),
                (a, b) => a.and(b),
            })?;
        if !has_my_input {
            return Err(BitcoinError::NoMyInputs);
        }
        Ok(())
    }

    pub fn judge_my_input_then_check(
        &self,
        input: &Input,
        index: usize,
        context: &ParseContext,
    ) -> Result<bool> {
        let prevout = self.get_input_prevout(input, index)?;
        if self
            .input_ownership(input, index, context, &prevout.script_pubkey)?
            .path
            .is_none()
        {
            return Ok(false);
        }
        self.verify_input_wallet(input, index, context)?;
        self.check_my_input_signature(input, index, context)?;
        Ok(true)
    }

    pub(super) fn verify_input_wallet(
        &self,
        input: &Input,
        index: usize,
        context: &ParseContext,
    ) -> Result<()> {
        if context.multisig_wallet_config.is_some() {
            self.check_my_multisig_input_key_and_script(input, index, context)?;
        } else if context.verify_code.is_some() {
            self.check_legacy_multisig_input_script(input, index)?;
        } else {
            self.check_my_input_derivation(input, index)?;
            self.check_my_input_script(input, index)?;
        }
        self.check_my_wallet_type(input, context)
    }

    fn check_my_wallet_type(&self, input: &Input, context: &ParseContext) -> Result<()> {
        if let Some(config) = &context.multisig_wallet_config {
            if context.verify_code.as_ref().is_some_and(|verify_code| {
                verify_code != &config.verify_code && verify_code != &config.verify_without_mfp
            }) {
                return Err(BitcoinError::WalletTypeError(
                    "multisig wallet config does not match verify code".to_string(),
                ));
            }
            return Ok(());
        }
        let input_verify_code = if input.bip32_derivation.len() > 1 {
            Some(self.get_multi_sig_input_verify_code(input)?)
        } else {
            None
        };
        match &context.verify_code {
            //single sig
            None => {
                if input_verify_code.is_none() {
                    return Ok(());
                }
            }
            //multi sig
            Some(verify_code) => {
                if let Some(inner_verify_code) = &input_verify_code {
                    if verify_code == inner_verify_code {
                        return Ok(());
                    }
                }
            }
        };

        let input_verify_code = match input_verify_code {
            None => "null".to_string(),
            Some(verify_code) => verify_code,
        };

        let wallet_verify_code = match &context.verify_code {
            None => "null".to_string(),
            Some(verify_code) => verify_code.to_string(),
        };
        Err(BitcoinError::WalletTypeError(format!(
            "wallet type mismatch wallet verify code is {wallet_verify_code} input verify code is {input_verify_code}"
        )))
    }

    pub fn check_my_input_script(&self, _input: &Input, _index: usize) -> Result<()> {
        Ok(())
    }

    pub fn check_my_input_derivation(&self, _input: &Input, _index: usize) -> Result<()> {
        Ok(())
    }

    fn check_my_multisig_input_key_and_script(
        &self,
        input: &Input,
        index: usize,
        context: &ParseContext,
    ) -> Result<()> {
        let config = context
            .multisig_wallet_config
            .as_ref()
            .ok_or(BitcoinError::InvalidInput)?;
        if self.is_taproot_input(input, index) {
            return Err(BitcoinError::InvalidPsbt(
                "multisig with taproot is not supported".to_string(),
            ));
        }
        if config.xpub_items.len() as u32 != config.total {
            return Err(BitcoinError::InvalidTransaction(format!(
                "invalid input #{index}, current multisig wallet configuration is incomplete"
            )));
        }

        let mut expected_suffix: Option<DerivationPath> = None;
        for (cosigner_index, xpub_item) in config.xpub_items.iter().enumerate() {
            let parent_path_text =
                config
                    .get_derivation_by_index(cosigner_index)
                    .ok_or_else(|| {
                        BitcoinError::InvalidTransaction(format!(
                            "invalid input #{index}, missing cosigner derivation"
                        ))
                    })?;
            let parent_path = DerivationPath::from_str(&parent_path_text).map_err(|_| {
                BitcoinError::InvalidTransaction(format!(
                    "invalid input #{index}, cannot parse cosigner derivation"
                ))
            })?;
            let xpub = Xpub::from_str(&xpub_item.xpub).map_err(|_| {
                BitcoinError::InvalidTransaction(format!(
                    "invalid input #{index}, cannot parse cosigner xpub"
                ))
            })?;

            for (claimed_key, (fingerprint, path)) in input.bip32_derivation.iter() {
                if !xpub_item.xfp.eq_ignore_ascii_case(&fingerprint.to_string()) {
                    continue;
                }
                let Some(suffix) = Self::derivation_suffix(&parent_path, path) else {
                    continue;
                };
                let derived_key = derive_public_key_by_path(&xpub, &parent_path, path)?;
                if &derived_key != claimed_key {
                    continue;
                }
                if let Some(expected) = &expected_suffix {
                    if expected != &suffix {
                        return Err(BitcoinError::InvalidTransaction(format!(
                            "invalid input #{index}, cosigner derivation suffixes do not match"
                        )));
                    }
                }
                expected_suffix = Some(suffix);
            }
        }

        let suffix = expected_suffix.ok_or_else(|| {
            BitcoinError::InvalidTransaction(format!(
                "invalid input #{index}, no derivation matches current multisig wallet"
            ))
        })?;
        let mut derived_keys = Vec::with_capacity(config.total as usize);
        for (cosigner_index, xpub_item) in config.xpub_items.iter().enumerate() {
            let parent_path_text =
                config
                    .get_derivation_by_index(cosigner_index)
                    .ok_or_else(|| {
                        BitcoinError::InvalidTransaction(format!(
                            "invalid input #{index}, missing cosigner derivation"
                        ))
                    })?;
            let parent_path = DerivationPath::from_str(&parent_path_text).map_err(|_| {
                BitcoinError::InvalidTransaction(format!(
                    "invalid input #{index}, cannot parse cosigner derivation"
                ))
            })?;
            let xpub = Xpub::from_str(&xpub_item.xpub).map_err(|_| {
                BitcoinError::InvalidTransaction(format!(
                    "invalid input #{index}, cannot parse cosigner xpub"
                ))
            })?;
            let child_path = parent_path.extend(suffix.as_ref());
            let key = derive_public_key_by_path(&xpub, &parent_path, &child_path)?;
            let fingerprint =
                Fingerprint::from_str(&xpub_item.xfp).map_err(|_| BitcoinError::InvalidInput)?;
            if input.bip32_derivation.get(&key) != Some(&(fingerprint, child_path)) {
                return Err(BitcoinError::InvalidTransaction(format!(
                    "input #{index}, cosigner key origin does not match registered wallet"
                )));
            }
            derived_keys.push(bitcoin::PublicKey::new(key));
        }

        derived_keys.sort();
        let mut builder = bitcoin::script::Builder::new().push_int(config.threshold as i64);
        for key in derived_keys.iter() {
            builder = builder.push_key(key);
        }
        let multisig_script = builder
            .push_int(config.total as i64)
            .push_opcode(bitcoin::opcodes::all::OP_CHECKMULTISIG)
            .into_script();

        let format = MultiSigFormat::from(&config.format)?;
        let expected_script_pubkey = match format {
            MultiSigFormat::P2sh => {
                if input.redeem_script.as_ref() != Some(&multisig_script)
                    || input.witness_script.is_some()
                {
                    return Err(BitcoinError::InvalidTransaction(format!(
                        "invalid input #{index}, P2SH redeem script does not match current wallet"
                    )));
                }
                ScriptBuf::new_p2sh(&multisig_script.script_hash())
            }
            MultiSigFormat::P2wsh => {
                if input.witness_script.as_ref() != Some(&multisig_script)
                    || input.redeem_script.is_some()
                {
                    return Err(BitcoinError::InvalidTransaction(format!(
                        "invalid input #{index}, P2WSH witness script does not match current wallet"
                    )));
                }
                ScriptBuf::new_p2wsh(&multisig_script.wscript_hash())
            }
            MultiSigFormat::P2wshP2sh => {
                let expected_redeem_script = ScriptBuf::new_p2wsh(&multisig_script.wscript_hash());
                if input.witness_script.as_ref() != Some(&multisig_script)
                    || input.redeem_script.as_ref() != Some(&expected_redeem_script)
                {
                    return Err(BitcoinError::InvalidTransaction(format!(
                        "invalid input #{index}, nested multisig scripts do not match current wallet"
                    )));
                }
                ScriptBuf::new_p2sh(&expected_redeem_script.script_hash())
            }
        };

        if self.get_input_prevout(input, index)?.script_pubkey != expected_script_pubkey {
            return Err(BitcoinError::InvalidTransaction(format!(
                "invalid input #{index}, previous output does not belong to current multisig wallet"
            )));
        }
        Ok(())
    }

    fn check_legacy_multisig_input_script(&self, input: &Input, index: usize) -> Result<()> {
        let (multisig_script, format) = self.get_multi_sig_script_and_format(input)?;
        if !multisig_script.is_multisig() {
            return Err(BitcoinError::InvalidTransaction(format!(
                "invalid input #{index}, legacy multisig script is not multisig"
            )));
        }
        let script_keys = multisig_script
            .instructions()
            .filter_map(|ins| match ins {
                Ok(Instruction::PushBytes(bytes)) => {
                    secp256k1::PublicKey::from_slice(bytes.as_bytes()).ok()
                }
                _ => None,
            })
            .collect::<BTreeSet<_>>();
        if !script_keys.iter().eq(input.bip32_derivation.keys()) {
            return Err(BitcoinError::InvalidTransaction(format!(
                "input #{index}, multisig key origins do not match spending script"
            )));
        }
        let expected_script_pubkey = match format {
            MultiSigFormat::P2sh => ScriptBuf::new_p2sh(&multisig_script.script_hash()),
            MultiSigFormat::P2wsh => ScriptBuf::new_p2wsh(&multisig_script.wscript_hash()),
            MultiSigFormat::P2wshP2sh => {
                let expected_redeem_script = ScriptBuf::new_p2wsh(&multisig_script.wscript_hash());
                if input.redeem_script.as_ref() != Some(&expected_redeem_script) {
                    return Err(BitcoinError::InvalidTransaction(format!(
                        "invalid input #{index}, nested multisig redeem script is inconsistent"
                    )));
                }
                ScriptBuf::new_p2sh(&expected_redeem_script.script_hash())
            }
        };
        if self.get_input_prevout(input, index)?.script_pubkey != expected_script_pubkey {
            return Err(BitcoinError::InvalidTransaction(format!(
                "invalid input #{index}, multisig script does not match previous output"
            )));
        }
        Ok(())
    }

    fn derivation_suffix(
        parent_path: &DerivationPath,
        child_path: &DerivationPath,
    ) -> Option<DerivationPath> {
        if !child_path.as_ref().starts_with(parent_path.as_ref()) {
            return None;
        }
        Some(DerivationPath::from(
            &child_path.as_ref()[parent_path.len()..],
        ))
    }

    pub(super) fn get_input_prevout<'a>(
        &'a self,
        input: &'a Input,
        index: usize,
    ) -> Result<&'a TxOut> {
        let tx_in = self
            .psbt
            .unsigned_tx
            .input
            .get(index)
            .ok_or(BitcoinError::InvalidInput)?;
        let non_witness_prevout = if let Some(prev_tx) = &input.non_witness_utxo {
            if tx_in.previous_output.txid != prev_tx.compute_txid() {
                return Err(BitcoinError::InvalidTransaction(format!(
                    "invalid input #{index}, non-witness UTXO txid does not match prevout"
                )));
            }
            Some(
                prev_tx
                    .output
                    .get(tx_in.previous_output.vout as usize)
                    .ok_or(BitcoinError::InvalidInput)?,
            )
        } else {
            None
        };

        if let Some(witness_prevout) = &input.witness_utxo {
            if let Some(prevout) = non_witness_prevout {
                if prevout != witness_prevout {
                    return Err(BitcoinError::InputValueTampered(format!(
                        "input #{index}'s witness and non-witness UTXO do not match"
                    )));
                }
            }
            return Ok(witness_prevout);
        }
        non_witness_prevout.ok_or_else(|| {
            BitcoinError::InvalidTransaction(format!(
                "invalid input #{index}, missing previous output"
            ))
        })
    }

    pub fn check_my_input_signature(
        &self,
        input: &Input,
        index: usize,
        context: &ParseContext,
    ) -> Result<()> {
        if input.bip32_derivation.len() > 1 {
            // we consider this situation to be OK currently.

            // for key in input.bip32_derivation.keys() {
            //     let (fingerprint, _) = input
            //         .bip32_derivation
            //         .get(key)
            //         .ok_or(BitcoinError::InvalidInput)?;

            //     if fingerprint.eq(&context.master_fingerprint) {
            //         if input.partial_sigs.contains_key(&PublicKey::new(*key)) {
            //             return Err(BitcoinError::InvalidTransaction(format!(
            //                 "input #{} has already been signed",
            //                 index
            //             )));
            //         }
            //     }
            // }
            return Ok(());
        }
        if self.is_taproot_input(input, index) {
            if let Some((x_only_pubkey, leasfhashes)) =
                self.get_my_key_and_leafhashes_pair_for_taproot(input, context)
            {
                for leasfhash in leasfhashes.iter() {
                    if input
                        .tap_script_sigs
                        .contains_key(&(x_only_pubkey, *leasfhash))
                    {
                        return Err(BitcoinError::InvalidTransaction(format!(
                            "input #{index} has already been signed"
                        )));
                    }
                }
            }
            if input.tap_key_sig.is_some() {
                return Err(BitcoinError::InvalidTransaction(format!(
                    "input #{index} has already been signed"
                )));
            }
        } else if !input.partial_sigs.is_empty() {
            return Err(BitcoinError::InvalidTransaction(format!(
                "input #{index} has already been signed"
            )));
        }
        Ok(())
    }

    pub fn check_outputs(&self, context: &ParseContext) -> Result<()> {
        self.psbt
            .outputs
            .iter()
            .enumerate()
            .map(|(index, output)| self.judge_then_check_my_output(output, index, context))
            .fold(Ok(()), |acc, cur| acc.and(cur))
    }

    pub fn judge_then_check_my_output(
        &self,
        output: &Output,
        index: usize,
        context: &ParseContext,
    ) -> Result<()> {
        let _ = self.get_my_output_path(output, index, context)?;
        Ok(())
    }

    fn get_multi_sig_script_and_format<'a>(
        &'a self,
        input: &'a Input,
    ) -> Result<(&'a ScriptBuf, MultiSigFormat)> {
        match (&input.redeem_script, &input.witness_script) {
            (Some(script), None) => Ok((script, MultiSigFormat::P2sh)),
            (Some(_), Some(script)) => Ok((script, MultiSigFormat::P2wshP2sh)),
            (None, Some(script)) => Ok((script, MultiSigFormat::P2wsh)),
            (_, _) => Err(BitcoinError::MultiSigWalletAddressCalError(
                "invalid multi sig input".to_string(),
            )),
        }
    }

    // fn get_input_sign_status_text(&self, input: &Input) -> String {
    //     //this might be a multisig input;
    //     if input.bip32_derivation.len() > 1 {
    //         let result = self.get_multi_sig_script_and_format(input);
    //         if let Ok((script, _)) = result {
    //             if script.is_multisig() {
    //                 let mut instructions = script.instructions();
    //                 if let Some(Ok(Instruction::Op(op))) = instructions.next() {
    //                     //OP_PUSHNUM_1 to OP_PUSHNUM_16
    //                     if op.to_u8() >= 0x51 && op.to_u8() <= 0x60 {
    //                         let required_sigs = op.to_u8() - 0x50;
    //                         return Some(format!(
    //                             "{}/{} Signed",
    //                             input.partial_sigs.len(),
    //                             required_sigs,
    //                         ));
    //                     }
    //                 }
    //             }
    //         }
    //     }
    //     None
    // }

    //return: (sigs, required_sigs)
    fn get_input_sign_status(&self, input: &Input, index: usize) -> (u32, u32) {
        //this might be a multisig input;
        if input.bip32_derivation.len() > 1 {
            let result = self.get_multi_sig_script_and_format(input);
            if let Ok((script, _)) = result {
                if script.is_multisig() {
                    let mut instructions = script.instructions();
                    if let Some(Ok(Instruction::Op(op))) = instructions.next() {
                        //OP_PUSHNUM_1 to OP_PUSHNUM_16
                        if op.to_u8() >= 0x51 && op.to_u8() <= 0x60 {
                            let required_sigs = op.to_u8() - 0x50;
                            return (input.partial_sigs.len() as u32, required_sigs as u32);
                        }
                    }
                }
            }
        }
        if self.is_taproot_input(input, index) {
            return self.get_taproot_sign_status(input);
        }
        //there might be a (x, 0) forms of sign status which we don't care;
        (
            input.partial_sigs.len() as u32,
            input.bip32_derivation.len() as u32,
        )
    }

    pub(super) fn need_sign_input(
        &self,
        index: usize,
        context: &ParseContext,
        ownership: &InputOwnership,
        signatures: &mut InputSignatures,
    ) -> Option<bool> {
        let input = &self.psbt.inputs[index];
        let candidate = ownership.path.is_some()
            && input.final_script_sig.is_none()
            && input.final_script_witness.is_none();
        if !signatures.verify_for_review(index, candidate) {
            return None;
        }
        if !candidate {
            return Some(false);
        }
        if self.is_taproot_input(input, index) {
            return Some(!ownership.taproot_signers.is_empty());
        }
        Some(input.bip32_derivation.iter().any(|(key, (fp, _))| {
            *fp == context.master_fingerprint
                && !input.partial_sigs.contains_key(&PublicKey::new(*key))
        }))
    }

    pub(super) fn missing_taproot_signature(
        input: &Input,
        key: XOnlyPublicKey,
        leaves: &[TapLeafHash],
    ) -> bool {
        if leaves.is_empty() {
            input.tap_key_sig.is_none()
        } else {
            leaves
                .iter()
                .any(|leaf| !input.tap_script_sigs.contains_key(&(key, *leaf)))
        }
    }

    fn get_multi_sig_input_threshold_and_total(&self, script: &ScriptBuf) -> Result<(u8, u8)> {
        if !script.is_multisig() {
            return Err(BitcoinError::MultiSigInputError(
                "it's not a multi sig script".to_string(),
            ));
        }
        let mut required_sigs = 0;
        let mut total = 0;

        let mut instructions = script.instructions();

        if let Some(Ok(Instruction::Op(op))) = instructions.next() {
            if op.to_u8() >= 0x51 && op.to_u8() <= 0x60 {
                required_sigs = op.to_u8() - 0x50;
            }
        }
        while let Some(Ok(instruction)) = instructions.next() {
            if let Instruction::Op(op) = instruction {
                if op.to_u8() >= 0x51 && op.to_u8() <= 0x60 {
                    total = op.to_u8() - 0x50;
                }
            }
        }
        Ok((required_sigs, total))
    }

    fn get_xpub_from_psbt_by_fingerprint(
        &self,
        fp: &Fingerprint,
    ) -> Result<(&Xpub, &DerivationPath)> {
        for key in self.psbt.xpub.keys() {
            let (fingerprint, path) = self.psbt.xpub.get(key).ok_or(BitcoinError::InvalidInput)?;
            if fp == fingerprint {
                return Ok((key, path));
            }
        }
        Err(BitcoinError::MultiSigInputError(
            "have no match fingerprint in xpub".to_string(),
        ))
    }

    fn get_multi_sig_input_verify_code(&self, input: &Input) -> Result<String> {
        if self.psbt.xpub.is_empty() {
            return Err(BitcoinError::MultiSigInputError(
                "xpub is empty".to_string(),
            ));
        }

        let mut xpubs = vec![];
        for key in input.bip32_derivation.keys() {
            let (fingerprint, path) = input
                .bip32_derivation
                .get(key)
                .ok_or(BitcoinError::InvalidInput)?;
            let (xpub, derivation_path) = self.get_xpub_from_psbt_by_fingerprint(fingerprint)?;
            let public_key = derive_public_key_by_path(xpub, derivation_path, path)?;
            if public_key == *key {
                xpubs.push(xpub.to_string());
            }
        }

        if xpubs.is_empty() || xpubs.len() != input.bip32_derivation.len() {
            return Err(BitcoinError::MultiSigInputError(
                "xpub does not match bip32_derivation".to_string(),
            ));
        }

        let (script, format) = self.get_multi_sig_script_and_format(input)?;
        let (threshold, total) = self.get_multi_sig_input_threshold_and_total(script)?;

        let network = if let Some((xpub, _)) = self.psbt.xpub.first_key_value() {
            match xpub.network {
                NetworkKind::Main => network::Network::Bitcoin,
                _ => network::Network::BitcoinTestnet,
            }
        } else {
            return Err(BitcoinError::MultiSigNetworkError(
                "can not get network type".to_string(),
            ));
        };

        calculate_multi_sig_verify_code(
            &xpubs,
            threshold,
            total,
            format,
            &crate::multi_sig::Network::try_from(&network)?,
            None,
        )
    }

    pub fn get_overall_sign_status(&self) -> Option<String> {
        if self.psbt.inputs.is_empty() {
            return None;
        }
        let (first_sigs, first_requires) = self.get_input_sign_status(&self.psbt.inputs[0], 0);
        let all_inputs_status: Vec<(u32, u32)> = self
            .psbt
            .inputs
            .iter()
            .enumerate()
            .map(|(index, input)| self.get_input_sign_status(input, index))
            .collect();
        //none of inputs is signed
        if all_inputs_status.iter().all(|(sigs, _)| sigs.eq(&0)) {
            Some(String::from("Unsigned"))
        }
        //or some inputs are signed and completed
        else if all_inputs_status
            .iter()
            .all(|(sigs, requires)| sigs.ge(requires))
        {
            return Some(String::from("Completed"));
        }
        //or inputs are partially signed and all of them are multisig inputs
        else if all_inputs_status
            .iter()
            .all(|(sigs, requires)| sigs.eq(&first_sigs) && requires.eq(&first_requires))
        {
            return Some(format!("{first_sigs}/{first_requires} Signed"));
        } else {
            return Some(String::from("Partly Signed"));
        }
    }

    pub fn parse_output(
        &self,
        output: &Output,
        index: usize,
        context: &ParseContext,
        network: &network::Network,
        scheme: SignatureScheme,
    ) -> Result<ParsedOutput> {
        let unsigned_tx = &self.psbt.unsigned_tx;
        let tx_out = unsigned_tx
            .output
            .get(index)
            .ok_or(BitcoinError::InvalidOutput)?;
        let (token, script) = scheme.split_output(tx_out)?;
        let path = self.parse_my_output(&output.bip32_derivation, script, context)?;
        // A wallet sends tokens only to a token-aware address, so that is the
        // form in which the user has the address of the recipient.
        let address = if token.is_some() {
            CashAddrCodec::encode_token_aware(&Address::from_script(script, network.clone())?)?
        } else {
            self.calculate_address_for_output(tx_out, network)?
        };
        Ok(ParsedOutput {
            address,
            amount: Self::format_amount(tx_out.value.to_sat(), network),
            value: tx_out.value.to_sat(),
            token: token.map(|token| token.to_string()),
            path: path.clone().map(|v| v.0),
            is_mine: path.is_some(),
            is_external: path.clone().is_some_and(|v| v.1),
        })
    }

    pub fn calculate_address_for_output(
        &self,
        tx_out: &TxOut,
        network: &network::Network,
    ) -> Result<String> {
        match Address::from_script(&tx_out.script_pubkey, network.clone()) {
            Ok(address) => Ok(address.to_string()),
            Err(_) if tx_out.script_pubkey.is_empty() => Ok("(empty script)".to_string()),
            Err(_) => Ok(tx_out.script_pubkey.to_string()),
        }
    }

    pub fn get_my_output_path(
        &self,
        output: &Output,
        index: usize,
        context: &ParseContext,
    ) -> Result<Option<(String, bool)>> {
        let path = self.get_my_key_path(&output.bip32_derivation, index, "output", context)?;
        if path.is_some() {
            return Ok(path);
        }
        self.get_my_key_path_for_taproot(&output.tap_key_origins, index, "output", context)
    }

    // copy and modify from get_my_key_path
    // TODO: refactor multisig and singlesig to different workflows
    pub fn parse_my_output(
        &self,
        bip32_derivation: &BTreeMap<secp256k1::PublicKey, KeySource>,
        script: &Script,
        context: &ParseContext,
    ) -> Result<Option<(String, bool)>> {
        if let Some(config) = &context.multisig_wallet_config {
            let total = config.total;
            // not my key
            if bip32_derivation.keys().len() as u32 != total {
                return Ok(None);
            }

            let wallet_xfps = config
                .xpub_items
                .iter()
                .map(|v| v.xfp.clone())
                .sorted()
                .fold("".to_string(), |acc, cur| format!("{acc}{cur}"));
            let xfps = bip32_derivation
                .values()
                .map(|(fp, _)| fp.to_string())
                .sorted()
                .fold("".to_string(), |acc, cur| format!("{acc}{cur}"));
            // not my multisig key
            if !wallet_xfps.eq_ignore_ascii_case(&xfps) {
                return Ok(None);
            }

            let mut child_path = None;
            let mut matched_parent_path = None;
            for key in bip32_derivation.keys() {
                let (fingerprint, path) = bip32_derivation.get(key).unwrap();
                for (i, item) in config.xpub_items.iter().enumerate() {
                    if item.xfp.eq_ignore_ascii_case(&fingerprint.to_string()) {
                        if let Some(parent_path) = config.get_derivation_by_index(i) {
                            let path_str = path.to_string();
                            if path_str.starts_with(&parent_path) {
                                child_path = Some(path_str);
                                matched_parent_path = Some(parent_path);
                                break;
                            }
                        }
                    }
                }
                if child_path.is_some() {
                    break;
                }
            }

            if let Some(child) = child_path {
                let parent = matched_parent_path.unwrap();
                let suffix = child[parent.len()..].to_string();
                let mut pubkeys = Vec::new();
                for item in config.xpub_items.iter() {
                    let derived_pk = keystore::algorithms::secp256k1::derive_public_key(
                        &item.xpub,
                        &format!("m{suffix}"),
                    )
                    .map_err(|e| BitcoinError::DerivePublicKeyError(e.to_string()))?;
                    pubkeys.push(bitcoin::PublicKey::new(derived_pk));
                }
                pubkeys.sort();
                let pubkeys_len = pubkeys.len();
                let mut builder = bitcoin::script::Builder::new().push_int(config.threshold as i64);
                for key in pubkeys {
                    builder = builder.push_key(&key);
                }
                let p2ms = builder
                    .push_int(pubkeys_len as i64)
                    .push_opcode(bitcoin::opcodes::all::OP_CHECKMULTISIG)
                    .into_script();

                let format = MultiSigFormat::from(&config.format)?;
                let expected_script = match format {
                    MultiSigFormat::P2sh => ScriptBuf::new_p2sh(&p2ms.script_hash()),
                    MultiSigFormat::P2wshP2sh => {
                        let p2wsh = ScriptBuf::new_p2wsh(&p2ms.wscript_hash());
                        ScriptBuf::new_p2sh(&p2wsh.script_hash())
                    }
                    MultiSigFormat::P2wsh => ScriptBuf::new_p2wsh(&p2ms.wscript_hash()),
                };

                if expected_script != *script {
                    return Ok(None);
                } else {
                    return Ok(Some((
                        child.to_uppercase(),
                        Self::judge_external_key(child, parent),
                    )));
                }
            }
        }

        for key in bip32_derivation.keys() {
            let (fingerprint, path) = bip32_derivation
                .get(key)
                .ok_or(BitcoinError::InvalidInput)?;
            if fingerprint.eq(&context.master_fingerprint) {
                let child = path.to_string();

                for (_i, (parent_path, xpub)) in context.extended_public_keys.iter().enumerate() {
                    if child.starts_with(&parent_path.to_string()) {
                        let _child_path = match DerivationPath::from_str(&child) {
                            Ok(p) => p,
                            Err(_) => {
                                return Err(BitcoinError::InvalidTransaction(format!(
                                    "invalid output, cannot parse child derivation path"
                                )));
                            }
                        };
                        let public_key =
                            match derive_public_key_by_path(xpub, parent_path, &_child_path) {
                                Ok(pk) => pk,
                                Err(_) => {
                                    return Err(BitcoinError::InvalidTransaction(format!(
                                        "invalid output, cannot derive associated public key"
                                    )));
                                }
                            };

                        let expected_script = match parent_path.into_iter().next() {
                            Some(ChildNumber::Hardened { index: 44 }) => ScriptBuf::new_p2pkh(
                                &bitcoin::PublicKey::new(public_key).pubkey_hash(),
                            ),
                            Some(ChildNumber::Hardened { index: 49 }) => {
                                let p2wpkh = ScriptBuf::new_p2wpkh(
                                    &bitcoin::PublicKey::new(public_key).wpubkey_hash().map_err(
                                        |e| BitcoinError::DerivePublicKeyError(e.to_string()),
                                    )?,
                                );
                                ScriptBuf::new_p2sh(&p2wpkh.script_hash())
                            }
                            Some(ChildNumber::Hardened { index: 84 }) => ScriptBuf::new_p2wpkh(
                                &bitcoin::PublicKey::new(public_key).wpubkey_hash().map_err(
                                    |e| BitcoinError::DerivePublicKeyError(e.to_string()),
                                )?,
                            ),
                            _ => return Ok(None),
                        };

                        if expected_script != *script {
                            return Ok(None);
                        }

                        return Ok(Some((
                            child.to_uppercase(),
                            Self::judge_external_key(child, parent_path.to_string()),
                        )));
                    }
                }
                return Err(BitcoinError::InvalidTransaction(format!(
                    "invalid output, fingerprint matched but cannot derive associated public key"
                )));
            }
        }
        Ok(None)
    }

    pub fn get_my_key_path(
        &self,
        bip32_derivation: &BTreeMap<secp256k1::PublicKey, KeySource>,
        index: usize,
        purpose: &str,
        context: &ParseContext,
    ) -> Result<Option<(String, bool)>> {
        if let Some(config) = &context.multisig_wallet_config {
            let total = config.total;
            // not my key
            if bip32_derivation.keys().len() as u32 != total {
                return Ok(None);
            }

            let wallet_xfps = config
                .xpub_items
                .iter()
                .map(|v| v.xfp.clone())
                .sorted()
                .fold("".to_string(), |acc, cur| format!("{acc}{cur}"));
            let xfps = bip32_derivation
                .values()
                .map(|(fp, _)| fp.to_string())
                .sorted()
                .fold("".to_string(), |acc, cur| format!("{acc}{cur}"));
            // not my multisig key
            if !wallet_xfps.eq_ignore_ascii_case(&xfps) {
                return Ok(None);
            }
        }
        //it's a singlesig or it's my multisig input
        for key in bip32_derivation.keys() {
            let (fingerprint, path) = bip32_derivation
                .get(key)
                .ok_or(BitcoinError::InvalidInput)?;
            if fingerprint.eq(&context.master_fingerprint) {
                let child = path.to_string();
                match &context.multisig_wallet_config {
                    Some(config) => {
                        for (i, xpub_item) in config.xpub_items.iter().enumerate() {
                            if xpub_item.xfp.eq_ignore_ascii_case(&fingerprint.to_string()) {
                                if let Some(parent_path) = config.get_derivation_by_index(i) {
                                    if child.starts_with(&parent_path) {
                                        return Ok(Some((
                                            child.to_uppercase(),
                                            Self::judge_external_key(child, parent_path.clone()),
                                        )));
                                    }
                                }
                            }
                        }
                        return Err(BitcoinError::InvalidTransaction(format!(
                            "invalid {purpose} #{index}, fingerprint matched but cannot derive associated public key"
                        )));
                    }
                    None => {
                        for (_i, (parent_path, _xpub)) in
                            context.extended_public_keys.iter().enumerate()
                        {
                            if child.starts_with(&parent_path.to_string()) {
                                let _child_path = match DerivationPath::from_str(&child) {
                                    Ok(p) => p,
                                    Err(_) => {
                                        return Err(BitcoinError::InvalidTransaction(format!(
                                            "invalid {purpose} #{index}, cannot parse child derivation path"
                                        )));
                                    }
                                };
                                return Ok(Some((
                                    child.to_uppercase(),
                                    Self::judge_external_key(child, parent_path.to_string()),
                                )));
                            }
                        }
                        return Err(BitcoinError::InvalidTransaction(format!(
                            "invalid {purpose} #{index}, fingerprint matched but cannot derive associated public key"
                        )));
                    }
                }
            }
        }
        Ok(None)
    }

    fn judge_external_key(child: String, parent: String) -> bool {
        let sub_path = &child[parent.len()..];
        fn judge(v: &mut Chars) -> bool {
            match v.next() {
                Some('/') => judge(v),
                Some('0') => true,
                _ => false,
            }
        }
        judge(&mut sub_path.chars())
    }

    pub fn get_my_key_path_for_taproot(
        &self,
        tap_key_origins: &BTreeMap<XOnlyPublicKey, (Vec<TapLeafHash>, KeySource)>,
        index: usize,
        purpose: &str,
        context: &ParseContext,
    ) -> Result<Option<(String, bool)>> {
        for key in tap_key_origins.keys() {
            let (_, (fingerprint, path)) =
                tap_key_origins.get(key).ok_or(BitcoinError::InvalidInput)?;
            if fingerprint.eq(&context.master_fingerprint) {
                let child = path.to_string();
                for parent_path in context.extended_public_keys.keys() {
                    if child.starts_with(&parent_path.to_string()) {
                        return Ok(Some((
                            child.to_uppercase(),
                            Self::judge_external_key(child, parent_path.to_string()),
                        )));
                    }
                }
                return Err(BitcoinError::InvalidTransaction(format!(
                    "invalid {purpose} #{index}, fingerprint matched but cannot derive associated public key"
                )));
            }
        }
        Ok(None)
    }

    pub fn get_my_key_and_leafhashes_pair_for_taproot(
        &self,
        input: &Input,
        context: &ParseContext,
    ) -> Option<(XOnlyPublicKey, Vec<TapLeafHash>)> {
        for (pk, (leaf_hashes, (fingerprint, _))) in input.tap_key_origins.iter() {
            if *fingerprint == context.master_fingerprint && !leaf_hashes.is_empty() {
                return Some((*pk, leaf_hashes.clone()));
            }
        }
        None
    }

    fn get_taproot_sign_status(&self, input: &Input) -> (u32, u32) {
        let signed = input.tap_script_sigs.len() as u32 + u32::from(input.tap_key_sig.is_some());
        let requested = input
            .tap_key_origins
            .values()
            .map(|(leaves, _)| leaves.len().max(1) as u32)
            .sum::<u32>();
        (signed, requested.max(1))
    }

    fn is_taproot_input(&self, input: &Input, index: usize) -> bool {
        let output = input.witness_utxo.as_ref().or_else(|| {
            let vout = self.psbt.unsigned_tx.input.get(index)?.previous_output.vout;
            input.non_witness_utxo.as_ref()?.output.get(vout as usize)
        });
        output.is_some_and(|out| out.script_pubkey.is_p2tr())
    }

    // use global unknown for some custom usage
    // current use it for identify whether it is the fractal bitcoin tx
    pub fn identify_fractal_bitcoin_tx(&self) -> Option<CustomNewNetwork> {
        self.psbt.unknown.iter().find_map(|(item_key, item_value)| {
            (String::from_utf8(item_key.key.clone()).ok()? == "chain")
                .then(|| String::from_utf8(item_value.clone()).ok())
                .flatten()
                .and_then(|value| match value.as_str() {
                    "fb" => Some(CustomNewNetwork::FractalBitcoin),
                    "tfb" => Some(CustomNewNetwork::FractalBitcoinTest),
                    _ => None,
                })
        })
    }
}

fn derive_public_key_by_path(
    xpub: &Xpub,
    root_path: &DerivationPath,
    hd_path: &DerivationPath,
) -> Result<secp256k1::PublicKey> {
    let root_path = if !root_path.to_string().ends_with('/') {
        root_path.to_string() + "/"
    } else {
        root_path.to_string()
    };
    let sub_path = hd_path
        .to_string()
        .strip_prefix(&root_path)
        .ok_or(BitcoinError::InvalidPsbt(hd_path.to_string()))?
        .to_string();

    let public_key = derive_public_key(&xpub.to_string(), &format!("m/{sub_path}"))
        .map_err(|e| BitcoinError::DerivePublicKeyError(e.to_string()))?;

    Ok(public_key)
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec::Vec;
    use core::str::FromStr;

    use crate::TxChecker;
    use bitcoin::absolute::LockTime;
    use bitcoin::ecdsa::Signature;
    use bitcoin::psbt::Input;
    use bitcoin::secp256k1::{Secp256k1, SecretKey};
    use bitcoin::transaction::Version;
    use bitcoin::{ScriptBuf, Transaction};
    use either::Left;
    use hex::{self, FromHex, ToHex};

    use crate::multi_sig::wallet::{MultiSigWalletConfig, MultiSigXPubItem};
    use crate::multi_sig::Network as MultiSigNetwork;

    use super::*;

    fn empty_psbt() -> Psbt {
        let tx = Transaction {
            version: Version::TWO,
            lock_time: LockTime::ZERO,
            input: Vec::new(),
            output: Vec::new(),
        };
        Psbt::from_unsigned_tx(tx).unwrap()
    }

    fn dummy_pubkey() -> secp256k1::PublicKey {
        let sk =
            SecretKey::from_str("0000000000000000000000000000000000000000000000000000000000000001")
                .unwrap();
        secp256k1::PublicKey::from_secret_key(&Secp256k1::new(), &sk)
    }

    #[test]
    fn test_psbt_extend_supported_single_sig_scripts() {
        for (coin, purpose, network) in [
            (2, 49, network::Network::Litecoin),
            (2, 84, network::Network::Litecoin),
            (5, 44, network::Network::Dash),
            (145, 44, network::Network::BitcoinCash),
            (3, 44, network::Network::Dogecoin),
        ] {
            let public_key = bitcoin::PublicKey::new(dummy_pubkey());
            let witness_script = ScriptBuf::new_p2wpkh(&public_key.wpubkey_hash().unwrap());
            let script_pubkey = match purpose {
                44 => ScriptBuf::new_p2pkh(&public_key.pubkey_hash()),
                49 => ScriptBuf::new_p2sh(&witness_script.script_hash()),
                84 => witness_script.clone(),
                _ => unreachable!(),
            };
            let expected = Address::from_script(&script_pubkey, network)
                .unwrap()
                .to_string();
            let mut previous_tx = empty_psbt().unsigned_tx;
            previous_tx.output.push(TxOut {
                value: bitcoin::Amount::from_sat(100_000),
                script_pubkey: script_pubkey.clone(),
            });
            let mut unsigned_tx = empty_psbt().unsigned_tx;
            unsigned_tx.input.push(bitcoin::TxIn {
                previous_output: bitcoin::OutPoint::new(previous_tx.compute_txid(), 0),
                ..Default::default()
            });
            unsigned_tx.output.push(TxOut {
                value: bitcoin::Amount::from_sat(99_000),
                script_pubkey,
            });
            let mut psbt = Psbt::from_unsigned_tx(unsigned_tx).unwrap();
            psbt.inputs[0].non_witness_utxo = Some(previous_tx);
            if purpose == 49 {
                psbt.inputs[0].redeem_script = Some(witness_script);
            }
            let path = format!("m/{purpose}'/{coin}'/0'/0/0");
            psbt.inputs[0].bip32_derivation.insert(
                public_key.inner,
                (
                    Fingerprint::from_str("73c5da0a").unwrap(),
                    DerivationPath::from_str(&path).unwrap(),
                ),
            );
            let context = ParseContext::new(Fingerprint::default(), BTreeMap::new(), None, None);
            let parsed = WrappedPsbt { psbt }.parse(Some(&context)).unwrap();
            assert_eq!(
                parsed.overview.from,
                alloc::vec![expected.clone()],
                "{path}"
            );
            assert_eq!(
                parsed.detail.from[0].address.as_ref(),
                Some(&expected),
                "{path}"
            );
            assert_eq!(parsed.overview.to[0].address, expected, "{path}");
            assert_eq!(parsed.detail.to[0].address, expected, "{path}");
        }
    }

    #[test]
    fn test_psbt_extend_script_hash_outputs() {
        let wrapper = WrappedPsbt { psbt: empty_psbt() };
        let redeem_script = bitcoin::script::Builder::new()
            .push_int(1)
            .push_key(&bitcoin::PublicKey::new(dummy_pubkey()))
            .push_int(1)
            .push_opcode(bitcoin::opcodes::all::OP_CHECKMULTISIG)
            .into_script();
        for network in [
            network::Network::Litecoin,
            network::Network::Dash,
            network::Network::BitcoinCash,
            network::Network::Dogecoin,
        ] {
            let script = ScriptBuf::new_p2sh(&redeem_script.script_hash());
            let expected = Address::from_script(&script, network.clone())
                .unwrap()
                .to_string();
            let output = TxOut {
                value: bitcoin::Amount::from_sat(1000),
                script_pubkey: script,
            };
            assert_eq!(
                wrapper
                    .calculate_address_for_output(&output, &network)
                    .unwrap(),
                expected
            );
            assert_eq!(
                Address::from_str(&expected).unwrap().script_pubkey(),
                output.script_pubkey
            );
        }
        let script = ScriptBuf::new_p2wsh(&redeem_script.wscript_hash());
        let output = TxOut {
            value: bitcoin::Amount::from_sat(1000),
            script_pubkey: script,
        };
        let address = wrapper
            .calculate_address_for_output(&output, &network::Network::Litecoin)
            .unwrap();
        assert!(address.starts_with("ltc1q"));
        assert_eq!(
            Address::from_str(&address).unwrap().script_pubkey(),
            output.script_pubkey
        );
    }

    fn assert_demo_from_address(psbt_hex: &str, account_path: &str) {
        let psbt = Psbt::deserialize(&hex::decode(psbt_hex).unwrap()).unwrap();
        let wrapper = WrappedPsbt { psbt };
        let network = wrapper.determine_network().unwrap();
        let previous_output = &wrapper.psbt.inputs[0]
            .non_witness_utxo
            .as_ref()
            .unwrap()
            .output[wrapper.psbt.unsigned_tx.input[0].previous_output.vout as usize];
        let expected = Address::from_script(&previous_output.script_pubkey, network)
            .unwrap()
            .to_string();
        let seed = hex::decode("5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4").unwrap();
        let account_xpub = keystore::algorithms::secp256k1::get_extended_public_key_by_seed(
            &seed,
            &account_path.to_string(),
        )
        .unwrap();
        let context = ParseContext::new(
            Fingerprint::from_str("73c5da0a").unwrap(),
            BTreeMap::from([(
                DerivationPath::from_str(account_path).unwrap(),
                account_xpub,
            )]),
            None,
            None,
        );
        let parsed = wrapper.parse(Some(&context)).unwrap();
        assert_eq!(parsed.overview.from, alloc::vec![expected.clone()]);
        assert_eq!(parsed.detail.from[0].address.as_ref(), Some(&expected));
    }

    #[test]
    fn test_bch_demo_from_address() {
        assert_demo_from_address(
            "70736274ff0100770100000001df92cf31d578229fa876e7bf2f5696798f4d18d28e0066010e67feb6f5fb00b90000000000ffffffff02005a6202000000001976a9144f04b6e897c1a3dfe2b74bfc40cbc4d9c64daf3088ac18839303000000001976a914cfdcdfa3e0483ddd3c7b6ab6ee13c5087c26d5f188ac0000000000010057010000000153ef901d37f8bfee6f9453ff7b8dc3e0672ee715498dae97db9dca73261f9a3300000000020101ffffffff0100e1f505000000001976a914086a977c7dad32a56996af2ce90a727238d4899888ac0000000001030441000000220602bbe7dbcdf8b2261530a867df7180b17a90b482f74f2736b8a30d3f756e42e2171873c5da0a2c000080910000800000008000000000000000000000220202f178b9410d11e47e10bef8a8e4bc53e48d9ae15864a024a54f87a802dad5f5141873c5da0a2c0000809100008000000080010000000000000000",
            "m/44'/145'/0'",
        );
    }

    #[test]
    fn test_dash_demo_from_address() {
        assert_demo_from_address(
            "70736274ff010077010000000102754c72a9069560e14bf2faa47998f4442149e798cff5f8c953e7d92ab219d20000000000ffffffff02005a6202000000001976a9140a38ec3f3cc4c169c295ddb037c31c63bf2fa39188acf05f9303000000001976a914265a7d4ef63d643548a599c8fa53a0d9ef3fdca488ac0000000000010057010000000105d94a72185cf340264af0461c176c985bf0d55fef0026c94447f723ec03f90600000000020101ffffffff0100e1f505000000001976a9148a4f58c222cd5544c527bc66925652baa70b5e8088ac00000000010304010000002206026fa9a6f213b6ba86447965f6b4821264aaadd7521f049f00db9c43a770ea74051873c5da0a2c000080050000800000008000000000000000000000220202bd7b0ae9a8a0e67f82891d92545433e1b37074ab0bf5867b977f8c70b00f28671873c5da0a2c0000800500008000000080010000000000000000",
            "m/44'/5'/0'",
        );
    }

    fn testnet_witness_psbt() -> Psbt {
        Psbt::deserialize(&Vec::from_hex("70736274ff01005202000000016d41e6873468f85aff76d7709a93b47180ea0784edaac748228d2c474396ca550000000000fdffffff01a00f0000000000001600146623828c1f87be7841a9b1cc360d38ae0a8b6ed0000000000001011f6817000000000000160014d0c4a3ef09e997b6e99e397e518fe3e41a118ca1220602e7ab2537b5d49e970309aae06e9e49f36ce1c9febbd44ec8e0d1cca0b4f9c3191873c5da0a54000080010000800000008000000000000000000000").unwrap()).unwrap()
    }

    fn abandon_seed() -> Vec<u8> {
        hex::decode("5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4").unwrap()
    }

    fn testnet_context() -> ParseContext {
        account_context("m/84'/1'/0'")
    }

    fn account_context(path: &str) -> ParseContext {
        let xpub = keystore::algorithms::secp256k1::get_extended_public_key_by_seed(
            &abandon_seed(),
            &path.to_string(),
        )
        .unwrap();
        ParseContext::new(
            Fingerprint::from_str("73c5da0a").unwrap(),
            BTreeMap::from([(DerivationPath::from_str(path).unwrap(), xpub)]),
            None,
            None,
        )
    }

    #[test]
    fn standard_psbt_checks_firmware_network_before_authorizing_signing() {
        use crate::PsbtNetworkPolicy::{AllowTestnet, MainnetOnly};

        let mut psbt = testnet_witness_psbt();
        let bytes = psbt.serialize();
        assert!(MainnetOnly.check(&bytes, testnet_context()).is_err());
        assert!(MainnetOnly.review(&bytes, testnet_context()).is_err());
        assert!(AllowTestnet.check(&bytes, testnet_context()).is_ok());
        assert_eq!(
            AllowTestnet
                .review(&bytes, testnet_context())
                .unwrap()
                .0
                .overview
                .network,
            "Bitcoin Testnet"
        );

        let mainnet = || account_context("m/84'/0'/0'");
        let ctx = mainnet();
        let (account, xpub) = ctx.extended_public_keys.first_key_value().unwrap();
        let child = DerivationPath::from_str("0/0").unwrap();
        let key = xpub
            .derive_pub(&Secp256k1::new(), &child)
            .unwrap()
            .public_key;
        let input = &mut psbt.inputs[0];
        input.bip32_derivation =
            BTreeMap::from([(key, (ctx.master_fingerprint, account.extend(&child)))]);
        input.witness_utxo.as_mut().unwrap().script_pubkey =
            ScriptBuf::new_p2wpkh(&bitcoin::CompressedPublicKey(key).wpubkey_hash());

        let chain_key = bitcoin::psbt::raw::Key {
            type_value: 0xff,
            key: b"chain".to_vec(),
        };
        for (marker, name) in [(None, "Bitcoin Mainnet"), (Some(b"fb"), "Fractal Bitcoin")] {
            if let Some(value) = marker {
                psbt.unknown.insert(chain_key.clone(), value.to_vec());
            }
            let bytes = psbt.serialize();
            MainnetOnly.check(&bytes, mainnet()).unwrap();
            let (tx, review) = MainnetOnly.review(&bytes, mainnet()).unwrap();
            assert_eq!(tx.overview.network, name);
            let signed = review
                .sign(&bytes, &abandon_seed(), ctx.master_fingerprint)
                .unwrap();
            assert_eq!(signed.inputs[0].partial_sigs.len(), 1);
        }

        psbt.unknown.insert(chain_key, b"tfb".to_vec());
        let bytes = psbt.serialize();
        assert!(matches!(
            MainnetOnly.check(&bytes, mainnet()),
            Err(BitcoinError::InvalidPsbt(_))
        ));
        assert!(matches!(
            MainnetOnly.review(&bytes, mainnet()),
            Err(BitcoinError::InvalidPsbt(_))
        ));
    }

    fn mixed_input_psbt() -> Psbt {
        let mut psbt = testnet_witness_psbt();
        let mut previous = psbt.unsigned_tx.clone();
        previous.input[0].previous_output.vout += 1;
        let mut external = psbt.unsigned_tx.input[0].clone();
        external.previous_output = bitcoin::OutPoint::new(previous.compute_txid(), 0);
        psbt.unsigned_tx.input.push(external);
        psbt.inputs.push(Input {
            witness_utxo: Some(previous.output[0].clone()),
            non_witness_utxo: Some(previous),
            ..Default::default()
        });
        psbt
    }

    #[test]
    fn mixed_inputs_contribute_to_fee_and_allow_partial_signing() {
        for include_witness_copy in [true, false] {
            let mut psbt = mixed_input_psbt();
            if !include_witness_copy {
                psbt.inputs[1].witness_utxo = None;
            }
            let bytes = psbt.serialize();
            crate::check_psbt(bytes.clone(), testnet_context()).unwrap();
            let (parsed, review) = crate::review_psbt(&bytes, testnet_context()).unwrap();
            assert!(parsed.overview.has_witness_only_inputs);
            let external = &psbt.inputs[1].non_witness_utxo.as_ref().unwrap().output[0];
            let address =
                Address::from_script(&external.script_pubkey, network::Network::BitcoinTestnet)
                    .unwrap()
                    .to_string();
            assert_eq!(parsed.detail.from[1].address.as_ref(), Some(&address));
            assert!(parsed.overview.from.contains(&address));
            assert!(!parsed.detail.from[1].need_sign);
            assert!(parsed.detail.from[1].path.is_none());
            assert!(!parsed.detail.from[1].wallet_signed);
            assert_eq!(parsed.overview.fee_sat, "5992 sats");
            let signed = review
                .sign(
                    &bytes,
                    &abandon_seed(),
                    testnet_context().master_fingerprint,
                )
                .unwrap();
            assert_eq!(signed.inputs[0].partial_sigs.len(), 1);
            assert!(signed.inputs[1].partial_sigs.is_empty());
        }
    }

    #[test]
    fn external_signature_missing_its_witness_script_allows_wallet_signing_and_export() {
        use bitcoin::sighash::SighashCache;
        use bitcoin::{ecdsa, EcdsaSighashType, ScriptBuf};

        let mut psbt = mixed_input_psbt();
        let key = keystore::algorithms::secp256k1::get_private_key_by_seed(
            &abandon_seed(),
            &"m/84'/1'/1'/0/0".to_string(),
        )
        .unwrap();
        let secp = bitcoin::secp256k1::Secp256k1::new();
        let pubkey = bitcoin::PublicKey::new(key.public_key(&secp));
        let script = ScriptBuf::new_p2pk(&pubkey);
        let external = &mut psbt.inputs[1];
        let previous = external.non_witness_utxo.as_mut().unwrap();
        previous.output[0].script_pubkey = script.to_p2wsh();
        psbt.unsigned_tx.input[1].previous_output.txid = previous.compute_txid();
        external.witness_utxo = Some(previous.output[0].clone());
        let hash = SighashCache::new(&psbt.unsigned_tx)
            .p2wsh_signature_hash(1, &script, previous.output[0].value, EcdsaSighashType::All)
            .unwrap();
        external.partial_sigs.insert(
            pubkey,
            ecdsa::Signature::sighash_all(secp.sign_ecdsa(&hash.into(), &key)),
        );
        let bytes = psbt.serialize();
        crate::check_psbt(bytes.clone(), testnet_context()).unwrap();
        let (display, review) = crate::review_psbt(&bytes, testnet_context()).unwrap();
        assert!(display.detail.from[0].need_sign);
        assert!(!display.detail.from[1].need_sign);
        assert_eq!(display.detail.from[1].sign_status, None);
        assert_eq!(display.overview.sign_status.as_deref(), Some("Unknown"));
        let signed = review
            .sign(
                &bytes,
                &abandon_seed(),
                testnet_context().master_fingerprint,
            )
            .unwrap();
        assert_eq!(signed.inputs[0].partial_sigs.len(), 1);
        assert_eq!(signed.inputs[1], psbt.inputs[1]);
        let progress = crate::parse_psbt_hex_sign_status(&signed.serialize()).unwrap();
        assert_eq!(progress.sign_status.as_deref(), Some("Unknown"));
        assert!(!progress.is_completed);
    }

    #[test]
    fn native_signer_re_signs_an_ecdsa_input_when_another_input_needs_signing() {
        let mut psbt = testnet_witness_psbt();
        let mut second = psbt.unsigned_tx.input[0].clone();
        second.previous_output.vout += 1;
        psbt.unsigned_tx.input.push(second);
        psbt.inputs.push(psbt.inputs[0].clone());
        let bytes = psbt.serialize();
        let fp = testnet_context().master_fingerprint;
        let (_, review) = crate::review_psbt(&bytes, testnet_context()).unwrap();
        let complete = review.sign(&bytes, &abandon_seed(), fp).unwrap();
        let mut partial = complete.clone();
        partial.inputs[1].partial_sigs.clear();
        let (pubkey, (_, path)) = partial.inputs[0]
            .bip32_derivation
            .first_key_value()
            .unwrap();
        let sk = keystore::algorithms::secp256k1::get_private_key_by_seed(
            &abandon_seed(),
            &path.to_string(),
        )
        .unwrap();
        let mut cache = bitcoin::sighash::SighashCache::new(&partial.unsigned_tx);
        let (message, sighash_type) = partial.sighash_ecdsa(0, &mut cache).unwrap();
        let alternate = Signature {
            signature: Secp256k1::new().sign_ecdsa_with_noncedata(&message, &sk, &[1; 32]),
            sighash_type,
        };
        let pubkey = PublicKey::new(*pubkey);
        assert_ne!(complete.inputs[0].partial_sigs[&pubkey], alternate);
        partial.inputs[0].partial_sigs.insert(pubkey, alternate);
        let bytes = partial.serialize();
        crate::check_psbt(bytes.clone(), testnet_context()).unwrap();
        let (display, review) = crate::review_psbt(&bytes, testnet_context()).unwrap();
        assert!(display.detail.from[0].need_sign);
        assert!(display.detail.from[1].need_sign);
        assert!(display.detail.from[0].wallet_signed);
        assert!(!display.detail.from[1].wallet_signed);
        assert_eq!(review.sign(&bytes, &abandon_seed(), fp).unwrap(), complete);

        partial.unsigned_tx.output[0].value = bitcoin::Amount::from_sat(3500);
        let bytes = partial.serialize();
        assert!(crate::check_psbt(bytes.clone(), testnet_context()).is_err());
        assert!(crate::review_psbt(&bytes, testnet_context()).is_err());
        assert!(review.sign(&bytes, &abandon_seed(), fp).is_err());
    }

    #[test]
    fn need_sign_rejects_a_signature_for_another_transaction() {
        use super::super::signatures::SignatureScheme;
        let bytes = testnet_witness_psbt().serialize();
        let fp = testnet_context().master_fingerprint;
        let (_, review) = crate::review_psbt(&bytes, testnet_context()).unwrap();
        let mut signed = review.sign(&bytes, &abandon_seed(), fp).unwrap();
        signed.unsigned_tx.output[0].value = bitcoin::Amount::from_sat(1);
        let wrapper = WrappedPsbt { psbt: signed };
        let mut verifier = InputSignatures::new(&wrapper, SignatureScheme::Bitcoin);
        let input = &wrapper.psbt.inputs[0];
        let script = &wrapper.get_input_prevout(input, 0).unwrap().script_pubkey;
        let ownership = wrapper
            .input_ownership(input, 0, &testnet_context(), script)
            .unwrap();
        assert!(wrapper
            .need_sign_input(0, &testnet_context(), &ownership, &mut verifier)
            .is_none());
        let bytes = wrapper.psbt.serialize();
        assert!(crate::review_psbt(&bytes, testnet_context()).is_err());
        assert!(crate::check_psbt(bytes.clone(), testnet_context()).is_err());
        let progress = crate::parse_psbt_hex_sign_status(&bytes).unwrap();
        assert_eq!(progress.sign_status.as_deref(), Some("Unknown"));
        assert!(!progress.is_completed);
    }

    #[test]
    fn multisig_reviews_an_additional_signature_after_threshold() {
        use bitcoin::bip32::Xpriv;
        use cryptoxide::{hmac::Hmac, pbkdf2::pbkdf2, sha2::Sha512};

        let secp = Secp256k1::new();
        let mnemonic = "abandon ".repeat(11) + "about";
        let account = DerivationPath::from_str("m/48'/0'/0'/1'").unwrap();
        let path = account.extend(&DerivationPath::from_str("0/0").unwrap());
        let (mut psbt, _) = testnet_multisig();
        psbt.xpub.clear();
        psbt.outputs[0] = Output::default();
        let input = &mut psbt.inputs[0];
        input.bip32_derivation.clear();
        input.partial_sigs.clear();
        let mut signers = Vec::new();
        for passphrase in ["A", "B", ""] {
            let mut seed = [0u8; 64];
            pbkdf2(
                &mut Hmac::new(Sha512::new(), mnemonic.as_bytes()),
                format!("mnemonic{passphrase}").as_bytes(),
                2048,
                &mut seed,
            );
            let root = Xpriv::new_master(Network::Bitcoin, &seed).unwrap();
            let fp = root.fingerprint(&secp);
            let xpub = Xpub::from_priv(&secp, &root.derive_priv(&secp, &account).unwrap());
            let key = Xpub::from_priv(&secp, &root.derive_priv(&secp, &path).unwrap()).public_key;
            psbt.xpub.insert(xpub, (fp, account.clone()));
            input.bip32_derivation.insert(key, (fp, path.clone()));
            signers.push((seed, fp, PublicKey::new(key)));
        }
        let mut script = bitcoin::script::Builder::new().push_int(2);
        for key in input.bip32_derivation.keys() {
            script = script.push_key(&PublicKey::new(*key));
        }
        let witness = script
            .push_int(3)
            .push_opcode(bitcoin::opcodes::all::OP_CHECKMULTISIG)
            .into_script();
        let redeem = witness.to_p2wsh();
        input.witness_utxo.as_mut().unwrap().script_pubkey = redeem.to_p2sh();
        input.non_witness_utxo = None;
        input.witness_script = Some(witness);
        input.redeem_script = Some(redeem);

        for (count, (seed, fp, key)) in signers.into_iter().enumerate() {
            let (_, mut ctx) = testnet_multisig();
            let config = ctx.multisig_wallet_config.as_mut().unwrap();
            config.total = 3;
            config.network = MultiSigNetwork::MainNet;
            config.derivations = vec![account.to_string(); 3];
            config.xpub_items = psbt
                .xpub
                .iter()
                .map(|(xpub, (fp, _))| MultiSigXPubItem {
                    xfp: fp.to_string(),
                    xpub: xpub.to_string(),
                })
                .collect();
            ctx.master_fingerprint = fp;
            let bytes = psbt.serialize();
            let (display, review) = crate::PsbtNetworkPolicy::MainnetOnly
                .review(&bytes, ctx)
                .unwrap();
            let row = &display.detail.from[0];
            assert!(display.overview.need_sign && row.need_sign && !row.wallet_signed);
            assert_eq!(row.sign_status, Some((count as u32, 2)));
            assert_eq!(row.has_required_signatures, count == 2);
            let signed = review.sign(&bytes, &seed, fp).unwrap();
            let mut original = signed.clone();
            assert!(original.inputs[0].partial_sigs.remove(&key).is_some());
            assert_eq!(original, psbt);
            psbt = signed;
        }
        assert!(crate::parse_psbt_sign_status(psbt).unwrap().is_completed);
    }

    #[test]
    fn multisig_progress_only_counts_signatures_valid_for_the_input() {
        let (psbt, context) = testnet_multisig();
        let bytes = psbt.serialize();
        let fp = context.master_fingerprint;
        let (display, review) = crate::review_psbt(&bytes, context).unwrap();
        assert_eq!(display.detail.from[0].sign_status, Some((1, 2)));
        assert!(display.detail.from[0].need_sign);
        let mut signed = review.sign(&bytes, &abandon_seed(), fp).unwrap();
        let (display, _) = crate::review_psbt(&signed.serialize(), testnet_multisig().1).unwrap();
        assert_eq!(display.detail.from[0].sign_status, Some((2, 2)));
        assert!(!display.detail.from[0].has_required_signatures);
        assert!(display.detail.from[0].wallet_signed);
        assert!(!display.detail.from[0].need_sign);
        signed.inputs[0].sighash_type = Some(bitcoin::EcdsaSighashType::None.into());
        assert!(crate::check_psbt(signed.serialize(), testnet_multisig().1).is_err());
    }

    #[test]
    fn review_binds_taproot_script_signatures_to_verified_leaves() {
        use bitcoin::opcodes::all::OP_CHECKSIG;
        use bitcoin::taproot::{LeafVersion, TaprootBuilder};
        let context = || account_context("m/86'/1'/0'");
        let fp = context().master_fingerprint;
        let path = DerivationPath::from_str("m/86'/1'/0'/0/0").unwrap();
        let key = keystore::algorithms::secp256k1::get_private_key_by_seed(
            &abandon_seed(),
            &path.to_string(),
        )
        .unwrap()
        .public_key(&Secp256k1::new())
        .x_only_public_key()
        .0;
        let leaf = ScriptBuf::builder()
            .push_x_only_key(&key)
            .push_opcode(OP_CHECKSIG)
            .into_script();
        let other_leaf = ScriptBuf::builder()
            .push_int(1)
            .push_opcode(bitcoin::opcodes::all::OP_DROP)
            .push_x_only_key(&key)
            .push_opcode(OP_CHECKSIG)
            .into_script();
        let tree = TaprootBuilder::new()
            .add_leaf(1, leaf.clone())
            .unwrap()
            .add_leaf(1, other_leaf.clone())
            .unwrap()
            .finalize(&Secp256k1::new(), key)
            .unwrap();
        let hash = TapLeafHash::from_script(&leaf, LeafVersion::TapScript);
        let other_hash = TapLeafHash::from_script(&other_leaf, LeafVersion::TapScript);
        let mut psbt = testnet_witness_psbt();
        let input = &mut psbt.inputs[0];
        input.bip32_derivation.clear();
        input.witness_utxo.as_mut().unwrap().script_pubkey =
            ScriptBuf::new_p2tr_tweaked(tree.output_key());
        input.tap_internal_key = Some(key);
        input.tap_merkle_root = tree.merkle_root();
        for script in [leaf, other_leaf] {
            let control = tree
                .control_block(&(script.clone(), LeafVersion::TapScript))
                .unwrap();
            input
                .tap_scripts
                .insert(control, (script, LeafVersion::TapScript));
        }
        input
            .tap_key_origins
            .insert(key, (vec![hash, other_hash], (fp, path)));
        let bytes = psbt.serialize();
        let (_, review) = crate::review_psbt(&bytes, context()).unwrap();
        let complete = review.sign(&bytes, &abandon_seed(), fp).unwrap();
        let (display, _) = crate::review_psbt(&complete.serialize(), context()).unwrap();
        assert!(display.detail.from[0].path.is_some());
        assert!(!display.detail.from[0].need_sign);
        assert_eq!(display.detail.from[0].sign_status, Some((2, 2)));

        let mut partial = complete.clone();
        let other_signature = partial.inputs[0]
            .tap_script_sigs
            .remove(&(key, other_hash))
            .unwrap();
        let bytes = partial.serialize();
        let (display, review) = crate::review_psbt(&bytes, context()).unwrap();
        assert!(display.detail.from[0].need_sign);
        assert_eq!(display.detail.from[0].sign_status, Some((1, 2)));
        assert_eq!(review.sign(&bytes, &abandon_seed(), fp).unwrap(), complete);

        partial.inputs[0]
            .tap_script_sigs
            .insert((key, hash), other_signature);
        assert!(crate::check_psbt(partial.serialize(), context()).is_err());
        assert!(crate::review_psbt(&partial.serialize(), context()).is_err());
        let progress = crate::parse_psbt_hex_sign_status(&partial.serialize()).unwrap();
        assert_eq!(progress.sign_status.as_deref(), Some("Unknown"));
        assert!(!progress.is_completed);
        psbt.inputs[0].tap_scripts.clear();
        let bytes = psbt.serialize();
        assert_eq!(
            crate::check_psbt(bytes.clone(), context()),
            Err(BitcoinError::NoMyInputs)
        );
        let (display, review) = crate::review_psbt(&bytes, context()).unwrap();
        assert!(display.detail.from[0].path.is_none());
        assert!(!display.detail.from[0].need_sign);
        assert_eq!(
            review.sign(&bytes, &abandon_seed(), fp),
            Err(BitcoinError::NoMyInputs)
        );
    }

    fn assert_amount_rejected(psbt: &Psbt, expected: fn(&BitcoinError) -> bool) {
        let bytes = psbt.serialize();
        let errors = [
            crate::check_psbt(bytes.clone(), testnet_context()).unwrap_err(),
            crate::parse_psbt(bytes.clone(), testnet_context()).unwrap_err(),
            crate::sign_psbt(bytes, &abandon_seed(), testnet_context().master_fingerprint)
                .unwrap_err(),
        ];
        for error in errors {
            assert!(expected(&error), "unexpected error: {error:?}");
        }
    }

    #[test]
    fn external_input_requires_consistent_prevout() {
        let mut wrong_amount = mixed_input_psbt();
        wrong_amount.inputs[1].witness_utxo.as_mut().unwrap().value = bitcoin::Amount::from_sat(1);
        assert_amount_rejected(&wrong_amount, |e| {
            matches!(e, BitcoinError::InputValueTampered(_))
        });

        let mut psbt = mixed_input_psbt();
        psbt.inputs[1].witness_utxo.as_mut().unwrap().script_pubkey = ScriptBuf::new();
        assert_amount_rejected(&psbt, |e| matches!(e, BitcoinError::InputValueTampered(_)));
        psbt.inputs[1].witness_utxo = None;
        psbt.unsigned_tx.input[1].previous_output.vout = 1;
        assert_amount_rejected(&psbt, |e| matches!(e, BitcoinError::InvalidInput));
        psbt.unsigned_tx.input[1].previous_output = psbt.unsigned_tx.input[0].previous_output;
        assert_amount_rejected(
            &psbt,
            |e| matches!(e, BitcoinError::InvalidTransaction(msg) if msg.contains("txid")),
        );
        psbt.inputs[1].non_witness_utxo = None;
        assert_amount_rejected(
            &psbt,
            |e| matches!(e, BitcoinError::InvalidTransaction(msg) if msg.contains("missing previous output")),
        );
    }

    #[test]
    fn reject_input_and_output_total_overflow() {
        let overflow = |e: &BitcoinError| matches!(e, BitcoinError::InvalidTransaction(msg) if msg.contains("overflows"));
        let mut inputs = mixed_input_psbt();
        inputs.inputs[0].witness_utxo.as_mut().unwrap().value = bitcoin::Amount::from_sat(u64::MAX);
        assert_amount_rejected(&inputs, overflow);

        let mut outputs = testnet_witness_psbt();
        let mut output = outputs.unsigned_tx.output[0].clone();
        output.value = bitcoin::Amount::from_sat(u64::MAX);
        outputs.unsigned_tx.output.push(output);
        outputs.outputs.push(Output::default());
        assert_amount_rejected(&outputs, overflow);
    }

    #[test]
    fn test_new_sign() {
        {
            let mut wrapper = WrappedPsbt {
                psbt: testnet_witness_psbt(),
            };
            let seed = abandon_seed();
            let master_fingerprint = Fingerprint::from_str("73c5da0a").unwrap();
            let result = wrapper.sign(&seed, master_fingerprint).unwrap();
            let psbt_result = result.serialize().encode_hex::<String>();
            assert_eq!("70736274ff01005202000000016d41e6873468f85aff76d7709a93b47180ea0784edaac748228d2c474396ca550000000000fdffffff01a00f0000000000001600146623828c1f87be7841a9b1cc360d38ae0a8b6ed0000000000001011f6817000000000000160014d0c4a3ef09e997b6e99e397e518fe3e41a118ca1220202e7ab2537b5d49e970309aae06e9e49f36ce1c9febbd44ec8e0d1cca0b4f9c319483045022100e2b9a7963bed429203bbd73e5ea000bfe58e3fc46ef8c1939e8cf8d1cf8460810220587ba791fc2a42445db70e2b3373493a19e6d5c47a2af0447d811ff479721b0001220602e7ab2537b5d49e970309aae06e9e49f36ce1c9febbd44ec8e0d1cca0b4f9c3191873c5da0a54000080010000800000008000000000000000000000", psbt_result);
        }
    }

    #[test]
    fn test_identify_fractal_bitcoin_tx() {
        {
            // no value in global
            let psbt_hex = "70736274ff01005202000000016d41e6873468f85aff76d7709a93b47180ea0784edaac748228d2c474396ca550000000000fdffffff01a00f0000000000001600146623828c1f87be7841a9b1cc360d38ae0a8b6ed0000000000001011f6817000000000000160014d0c4a3ef09e997b6e99e397e518fe3e41a118ca1220602e7ab2537b5d49e970309aae06e9e49f36ce1c9febbd44ec8e0d1cca0b4f9c3191873c5da0a54000080010000800000008000000000000000000000";
            let psbt = Psbt::deserialize(&Vec::from_hex(psbt_hex).unwrap()).unwrap();
            let wrapper = WrappedPsbt { psbt };
            let result = wrapper.identify_fractal_bitcoin_tx();
            assert_eq!(result.is_none(), true);

            // globalkey: ff chain fb (utf-8)
            let psbt_hex = "70736274ff01005202000000016d41e6873468f85aff76d7709a93b47180ea0784edaac748228d2c474396ca550000000000fdffffff01a00f0000000000001600146623828c1f87be7841a9b1cc360d38ae0a8b6ed00000000006ff636861696e0266620001011f6817000000000000160014d0c4a3ef09e997b6e99e397e518fe3e41a118ca1220602e7ab2537b5d49e970309aae06e9e49f36ce1c9febbd44ec8e0d1cca0b4f9c3191873c5da0a54000080010000800000008000000000000000000000";
            let psbt = Psbt::deserialize(&Vec::from_hex(psbt_hex).unwrap()).unwrap();
            let wrapper = WrappedPsbt { psbt };
            let result = wrapper.identify_fractal_bitcoin_tx().unwrap();
            assert_eq!(result, CustomNewNetwork::FractalBitcoin);

            // globalkey: ff chain tfb (utf-8)
            let psbt_hex = "70736274ff01005202000000016d41e6873468f85aff76d7709a93b47180ea0784edaac748228d2c474396ca550000000000fdffffff01a00f0000000000001600146623828c1f87be7841a9b1cc360d38ae0a8b6ed00000000006ff636861696e037466620001011f6817000000000000160014d0c4a3ef09e997b6e99e397e518fe3e41a118ca1220602e7ab2537b5d49e970309aae06e9e49f36ce1c9febbd44ec8e0d1cca0b4f9c3191873c5da0a54000080010000800000008000000000000000000000";
            let psbt = Psbt::deserialize(&Vec::from_hex(psbt_hex).unwrap()).unwrap();
            let wrapper = WrappedPsbt { psbt };
            let result = wrapper.identify_fractal_bitcoin_tx().unwrap();
            assert_eq!(result, CustomNewNetwork::FractalBitcoinTest)
        }
    }

    fn testnet_taproot_psbt() -> Psbt {
        let psbt_hex = "70736274ff01005e02000000013aee4d6b51da574900e56d173041115bd1e1d01d4697a845784cf716a10c98060000000000ffffffff0100190000000000002251202258f2d4637b2ca3fd27614868b33dee1a242b42582d5474f51730005fa99ce8000000000001012bbc1900000000000022512022f3956cc27a6a9b0e0003a0afc113b04f31b95d5cad222a65476e8440371bd1010304000000002116b68df382cad577d8304d5a8e640c3cb42d77c10016ab754caa4d6e68b6cb296d190073c5da0a5600008001000080000000800000000002000000011720b68df382cad577d8304d5a8e640c3cb42d77c10016ab754caa4d6e68b6cb296d011820c913dc9a8009a074e7bbc493b9d8b7e741ba137f725f99d44fbce99300b2bb0a0000";
        Psbt::deserialize(&Vec::from_hex(psbt_hex).unwrap()).unwrap()
    }

    #[test]
    fn taproot_labels_and_signs_only_the_verified_wallet_input() {
        let context = || account_context("m/86'/1'/0'");
        let fp = context().master_fingerprint;
        let psbt = testnet_taproot_psbt();
        let mine = &psbt.inputs[0];
        let actual_address = Address::from_script(
            &mine.witness_utxo.as_ref().unwrap().script_pubkey,
            network::Network::BitcoinTestnet,
        )
        .unwrap()
        .to_string();
        let (_, (_, path)) = mine.tap_key_origins.values().next().unwrap();
        let expected_path = path.to_string().to_uppercase();
        let mut different_path = mine.clone();
        let (_, (_, path)) = different_path.tap_key_origins.values_mut().next().unwrap();
        *path = DerivationPath::from_str("m/86'/1'/0'/0/3").unwrap();
        let mut different_commitment = mine.clone();
        assert!(different_commitment.tap_merkle_root.take().is_some());
        let mut missing_metadata = mine.clone();
        missing_metadata.tap_internal_key = None;
        for unverified in [different_path, different_commitment, missing_metadata] {
            let mut mixed = psbt.clone();
            let mut second = mixed.unsigned_tx.input[0].clone();
            second.previous_output.vout += 1;
            mixed.unsigned_tx.input.push(second);
            mixed.inputs.push(unverified.clone());
            let bytes = mixed.serialize();
            if unverified.tap_internal_key.is_some() {
                assert!(crate::check_psbt(bytes.clone(), context()).is_err());
                assert!(crate::review_psbt(&bytes, context()).is_err());
                continue;
            }
            crate::check_psbt(bytes.clone(), context()).unwrap();
            let (display, review) = crate::review_psbt(&bytes, context()).unwrap();
            assert!(display.detail.from[0].need_sign);
            assert_eq!(display.detail.from[0].path.as_ref(), Some(&expected_path));
            let skipped = &display.detail.from[1];
            assert!(skipped.path.is_none());
            assert!(!skipped.is_external);
            assert!(!skipped.need_sign);
            assert_eq!(skipped.address.as_ref(), Some(&actual_address));
            let signed = review.sign(&bytes, &abandon_seed(), fp).unwrap();
            assert!(signed.inputs[0].tap_key_sig.is_some());
            assert_eq!(signed.inputs[1], unverified);
            let (display, _) = crate::review_psbt(&signed.serialize(), context()).unwrap();
            assert_eq!(display.detail.from[0].path.as_ref(), Some(&expected_path));
            assert!(!display.detail.from[0].need_sign);
        }
    }

    #[test]
    fn test_taproot_sign() {
        {
            let psbt = testnet_taproot_psbt();
            let bytes = psbt.serialize();
            let seed = abandon_seed();
            let context = account_context("m/86'/1'/0'");
            let fp = context.master_fingerprint;
            let (_, review) = crate::review_psbt(&bytes, context).unwrap();
            let result = review.sign(&bytes, &seed, fp).unwrap();
            let (display, _) =
                crate::review_psbt(&result.serialize(), account_context("m/86'/1'/0'")).unwrap();
            assert!(!display.detail.from[0].need_sign);
            let mut changed = result.clone();
            changed.unsigned_tx.output[0].value = bitcoin::Amount::from_sat(1);
            assert!(
                crate::review_psbt(&changed.serialize(), account_context("m/86'/1'/0'")).is_err()
            );
            let psbt_result = result.serialize().encode_hex::<String>();
            assert_eq!("70736274ff01005e02000000013aee4d6b51da574900e56d173041115bd1e1d01d4697a845784cf716a10c98060000000000ffffffff0100190000000000002251202258f2d4637b2ca3fd27614868b33dee1a242b42582d5474f51730005fa99ce8000000000001012bbc1900000000000022512022f3956cc27a6a9b0e0003a0afc113b04f31b95d5cad222a65476e8440371bd10103040000000001134092864dc9e56b6260ecbd54ec16b94bb597a2e6be7cca0de89d75e17921e0e1528cba32dd04217175c237e1835b5db1c8b384401718514f9443dce933c6ba9c872116b68df382cad577d8304d5a8e640c3cb42d77c10016ab754caa4d6e68b6cb296d190073c5da0a5600008001000080000000800000000002000000011720b68df382cad577d8304d5a8e640c3cb42d77c10016ab754caa4d6e68b6cb296d011820c913dc9a8009a074e7bbc493b9d8b7e741ba137f725f99d44fbce99300b2bb0a0000", psbt_result);
        }
    }

    #[test]
    fn test_check_psbt() {
        // single sig wallet and single sig input
        {
            let psbt_hex = "70736274ff01005e02000000013aee4d6b51da574900e56d173041115bd1e1d01d4697a845784cf716a10c98060000000000ffffffff0100190000000000002251202258f2d4637b2ca3fd27614868b33dee1a242b42582d5474f51730005fa99ce8000000000001012bbc1900000000000022512022f3956cc27a6a9b0e0003a0afc113b04f31b95d5cad222a65476e8440371bd1010304000000002116b68df382cad577d8304d5a8e640c3cb42d77c10016ab754caa4d6e68b6cb296d190073c5da0a5600008001000080000000800000000002000000011720b68df382cad577d8304d5a8e640c3cb42d77c10016ab754caa4d6e68b6cb296d011820c913dc9a8009a074e7bbc493b9d8b7e741ba137f725f99d44fbce99300b2bb0a0000";
            let psbt = Psbt::deserialize(&Vec::from_hex(psbt_hex).unwrap()).unwrap();
            let wpsbt = WrappedPsbt { psbt };
            let master_fingerprint = Fingerprint::from_str("73c5da0a").unwrap();
            let extended_pubkey = Xpub::from_str("tpubDDfvzhdVV4unsoKt5aE6dcsNsfeWbTgmLZPi8LQDYU2xixrYemMfWJ3BaVneH3u7DBQePdTwhpybaKRU95pi6PMUtLPBJLVQRpzEnjfjZzX").unwrap();
            let path = DerivationPath::from_str("m/86'/1'/0'").unwrap();
            let mut keys = BTreeMap::new();
            keys.insert(path, extended_pubkey);

            let reust = wpsbt.check(Left(&ParseContext {
                master_fingerprint: master_fingerprint.clone(),
                extended_public_keys: keys.clone(),
                verify_code: None,
                multisig_wallet_config: None,
            }));
            assert_eq!(Ok(()), reust);
        }

        // single sig wallet and multi sig input
        {
            let psbt_hex= "70736274ff01005e0200000001d8d89245a905abe9e2ab7bb834ebbc50a75947c82f96eeec7b38e0b399a62c490000000000fdffffff0158070000000000002200202b9710701f5c944606bb6bab82d2ef969677d8b9d04174f59e2a631812ae739bf76c27004f01043587cf0473f7e9418000000147f2d1b4bef083e346eb1949bcd8e2b59f95d8391a9eb4e1ea9005df926585480365fd7b1eca553df2c4e17bc5b88384ceda3d0d98fa3145cff5e61e471671a0b214c45358fa300000800100008000000080010000804f01043587cf04bac1483980000001a73adbe2878487634dcbfc3f7ebde8b1fc994f1ec06860cf01c3fe2ea791ddb602e62a2a9973ee6b3a7af47c229a5bde70bca59bd04bbb297f5693d7aa256b976d1473c5da0a3000008001000080000000800100008000010120110800000000000017a914980ec372495334ee232575505208c0b2e142dbb5872202032ed737f53936afb128247fc71a0b0b5be4d9348e9a48bfda9ef31efe3e45fa2e47304402203109d97095c61395881d6f75093943b16a91e1a4fff73bf193fcfe6e7689a35c02203bd187fed5bba45ee2c322911b8abb07f1d091520f5598259047d0dee058a75e01010304010000000104220020ffac81e598dd9856d08bd6c55b712fd23ea8522bd075fcf48ed467ced2ee015601054752210267ea4562439356307e786faf40503730d8d95a203a0e345cb355a5dfa03fce0321032ed737f53936afb128247fc71a0b0b5be4d9348e9a48bfda9ef31efe3e45fa2e52ae2206032ed737f53936afb128247fc71a0b0b5be4d9348e9a48bfda9ef31efe3e45fa2e1cc45358fa30000080010000800000008001000080000000000000000022060267ea4562439356307e786faf40503730d8d95a203a0e345cb355a5dfa03fce031c73c5da0a3000008001000080000000800100008000000000000000000000";
            let psbt = Psbt::deserialize(&Vec::from_hex(psbt_hex).unwrap()).unwrap();
            let wpsbt = WrappedPsbt { psbt };

            let master_fingerprint = Fingerprint::from_str("73c5da0a").unwrap();
            let extended_pubkey = Xpub::from_str("tpubDFH9dgzveyD8yHQb8VrpG8FYAuwcLMHMje2CCcbBo1FpaGzYVtJeYYxcYgRqSTta5utUFts8nPPHs9C2bqoxrey5jia6Dwf9mpwrPq7YvcJ").unwrap();
            let path = DerivationPath::from_str("m/48'/1'/0'/1'").unwrap();
            let mut keys = BTreeMap::new();
            keys.insert(path, extended_pubkey);

            let reust = wpsbt.check(Left(&ParseContext {
                master_fingerprint: master_fingerprint.clone(),
                extended_public_keys: keys.clone(),
                verify_code: None,
                multisig_wallet_config: None,
            }));
            assert_eq!(true, reust.is_err());
        }

        // multi sig wallet and single sig input
        {
            let psbt_hex = "70736274ff01005e02000000013aee4d6b51da574900e56d173041115bd1e1d01d4697a845784cf716a10c98060000000000ffffffff0100190000000000002251202258f2d4637b2ca3fd27614868b33dee1a242b42582d5474f51730005fa99ce8000000000001012bbc1900000000000022512022f3956cc27a6a9b0e0003a0afc113b04f31b95d5cad222a65476e8440371bd1010304000000002116b68df382cad577d8304d5a8e640c3cb42d77c10016ab754caa4d6e68b6cb296d190073c5da0a5600008001000080000000800000000002000000011720b68df382cad577d8304d5a8e640c3cb42d77c10016ab754caa4d6e68b6cb296d011820c913dc9a8009a074e7bbc493b9d8b7e741ba137f725f99d44fbce99300b2bb0a0000";
            let psbt = Psbt::deserialize(&Vec::from_hex(psbt_hex).unwrap()).unwrap();
            let wpsbt = WrappedPsbt { psbt };

            let master_fingerprint = Fingerprint::from_str("73c5da0a").unwrap();
            let extended_pubkey = Xpub::from_str("tpubDFH9dgzveyD8yHQb8VrpG8FYAuwcLMHMje2CCcbBo1FpaGzYVtJeYYxcYgRqSTta5utUFts8nPPHs9C2bqoxrey5jia6Dwf9mpwrPq7YvcJ").unwrap();
            let path = DerivationPath::from_str("m/48'/1'/0'/1'").unwrap();
            let mut keys = BTreeMap::new();
            keys.insert(path, extended_pubkey);

            let reust = wpsbt.check(Left(&ParseContext {
                master_fingerprint: master_fingerprint.clone(),
                extended_public_keys: keys.clone(),
                verify_code: Some("03669e02".to_string()),
                multisig_wallet_config: None,
            }));
            assert_eq!(true, reust.is_err());
        }

        // multi sig wallet and multi sig input, verify code is equal
        {
            let psbt_hex= "70736274ff01005e0200000001d8d89245a905abe9e2ab7bb834ebbc50a75947c82f96eeec7b38e0b399a62c490000000000fdffffff0158070000000000002200202b9710701f5c944606bb6bab82d2ef969677d8b9d04174f59e2a631812ae739bf76c27004f01043587cf0473f7e9418000000147f2d1b4bef083e346eb1949bcd8e2b59f95d8391a9eb4e1ea9005df926585480365fd7b1eca553df2c4e17bc5b88384ceda3d0d98fa3145cff5e61e471671a0b214c45358fa300000800100008000000080010000804f01043587cf04bac1483980000001a73adbe2878487634dcbfc3f7ebde8b1fc994f1ec06860cf01c3fe2ea791ddb602e62a2a9973ee6b3a7af47c229a5bde70bca59bd04bbb297f5693d7aa256b976d1473c5da0a3000008001000080000000800100008000010120110800000000000017a914980ec372495334ee232575505208c0b2e142dbb5872202032ed737f53936afb128247fc71a0b0b5be4d9348e9a48bfda9ef31efe3e45fa2e47304402203109d97095c61395881d6f75093943b16a91e1a4fff73bf193fcfe6e7689a35c02203bd187fed5bba45ee2c322911b8abb07f1d091520f5598259047d0dee058a75e01010304010000000104220020ffac81e598dd9856d08bd6c55b712fd23ea8522bd075fcf48ed467ced2ee015601054752210267ea4562439356307e786faf40503730d8d95a203a0e345cb355a5dfa03fce0321032ed737f53936afb128247fc71a0b0b5be4d9348e9a48bfda9ef31efe3e45fa2e52ae2206032ed737f53936afb128247fc71a0b0b5be4d9348e9a48bfda9ef31efe3e45fa2e1cc45358fa30000080010000800000008001000080000000000000000022060267ea4562439356307e786faf40503730d8d95a203a0e345cb355a5dfa03fce031c73c5da0a3000008001000080000000800100008000000000000000000000";
            let psbt = Psbt::deserialize(&Vec::from_hex(psbt_hex).unwrap()).unwrap();
            let wpsbt = WrappedPsbt { psbt };

            let master_fingerprint = Fingerprint::from_str("73c5da0a").unwrap();
            let extended_pubkey = Xpub::from_str("tpubDFH9dgzveyD8yHQb8VrpG8FYAuwcLMHMje2CCcbBo1FpaGzYVtJeYYxcYgRqSTta5utUFts8nPPHs9C2bqoxrey5jia6Dwf9mpwrPq7YvcJ").unwrap();
            let path = DerivationPath::from_str("m/48'/1'/0'/1'").unwrap();
            let mut keys = BTreeMap::new();
            keys.insert(path, extended_pubkey);

            let reust = wpsbt.check(Left(&ParseContext {
                master_fingerprint: master_fingerprint.clone(),
                extended_public_keys: keys.clone(),
                verify_code: Some("03669e02".to_string()),
                multisig_wallet_config: None,
            }));
            assert_eq!(Ok(()), reust);
        }

        // multi sig wallet and multi sig input, verify code is not equal
        {
            let psbt_hex= "70736274ff01005e0200000001d8d89245a905abe9e2ab7bb834ebbc50a75947c82f96eeec7b38e0b399a62c490000000000fdffffff0158070000000000002200202b9710701f5c944606bb6bab82d2ef969677d8b9d04174f59e2a631812ae739bf76c27004f01043587cf0473f7e9418000000147f2d1b4bef083e346eb1949bcd8e2b59f95d8391a9eb4e1ea9005df926585480365fd7b1eca553df2c4e17bc5b88384ceda3d0d98fa3145cff5e61e471671a0b214c45358fa300000800100008000000080010000804f01043587cf04bac1483980000001a73adbe2878487634dcbfc3f7ebde8b1fc994f1ec06860cf01c3fe2ea791ddb602e62a2a9973ee6b3a7af47c229a5bde70bca59bd04bbb297f5693d7aa256b976d1473c5da0a3000008001000080000000800100008000010120110800000000000017a914980ec372495334ee232575505208c0b2e142dbb5872202032ed737f53936afb128247fc71a0b0b5be4d9348e9a48bfda9ef31efe3e45fa2e47304402203109d97095c61395881d6f75093943b16a91e1a4fff73bf193fcfe6e7689a35c02203bd187fed5bba45ee2c322911b8abb07f1d091520f5598259047d0dee058a75e01010304010000000104220020ffac81e598dd9856d08bd6c55b712fd23ea8522bd075fcf48ed467ced2ee015601054752210267ea4562439356307e786faf40503730d8d95a203a0e345cb355a5dfa03fce0321032ed737f53936afb128247fc71a0b0b5be4d9348e9a48bfda9ef31efe3e45fa2e52ae2206032ed737f53936afb128247fc71a0b0b5be4d9348e9a48bfda9ef31efe3e45fa2e1cc45358fa30000080010000800000008001000080000000000000000022060267ea4562439356307e786faf40503730d8d95a203a0e345cb355a5dfa03fce031c73c5da0a3000008001000080000000800100008000000000000000000000";
            let psbt = Psbt::deserialize(&Vec::from_hex(psbt_hex).unwrap()).unwrap();
            let wpsbt = WrappedPsbt { psbt };

            let master_fingerprint = Fingerprint::from_str("73c5da0a").unwrap();
            let extended_pubkey = Xpub::from_str("tpubDFH9dgzveyD8yHQb8VrpG8FYAuwcLMHMje2CCcbBo1FpaGzYVtJeYYxcYgRqSTta5utUFts8nPPHs9C2bqoxrey5jia6Dwf9mpwrPq7YvcJ").unwrap();
            let path = DerivationPath::from_str("m/48'/1'/0'/1'").unwrap();
            let mut keys = BTreeMap::new();
            keys.insert(path, extended_pubkey);

            let reust = wpsbt.check(Left(&ParseContext {
                master_fingerprint: master_fingerprint.clone(),
                extended_public_keys: keys.clone(),
                verify_code: Some("12345678".to_string()),
                multisig_wallet_config: None,
            }));
            assert!(reust.is_err());
        }
    }

    fn testnet_multisig() -> (Psbt, ParseContext) {
        let psbt_hex = "70736274ff01005e0200000001d8d89245a905abe9e2ab7bb834ebbc50a75947c82f96eeec7b38e0b399a62c490000000000fdffffff0158070000000000002200202b9710701f5c944606bb6bab82d2ef969677d8b9d04174f59e2a631812ae739bf76c27004f01043587cf0473f7e9418000000147f2d1b4bef083e346eb1949bcd8e2b59f95d8391a9eb4e1ea9005df926585480365fd7b1eca553df2c4e17bc5b88384ceda3d0d98fa3145cff5e61e471671a0b214c45358fa300000800100008000000080010000804f01043587cf04bac1483980000001a73adbe2878487634dcbfc3f7ebde8b1fc994f1ec06860cf01c3fe2ea791ddb602e62a2a9973ee6b3a7af47c229a5bde70bca59bd04bbb297f5693d7aa256b976d1473c5da0a3000008001000080000000800100008000010120110800000000000017a914980ec372495334ee232575505208c0b2e142dbb5872202032ed737f53936afb128247fc71a0b0b5be4d9348e9a48bfda9ef31efe3e45fa2e47304402203109d97095c61395881d6f75093943b16a91e1a4fff73bf193fcfe6e7689a35c02203bd187fed5bba45ee2c322911b8abb07f1d091520f5598259047d0dee058a75e01010304010000000104220020ffac81e598dd9856d08bd6c55b712fd23ea8522bd075fcf48ed467ced2ee015601054752210267ea4562439356307e786faf40503730d8d95a203a0e345cb355a5dfa03fce0321032ed737f53936afb128247fc71a0b0b5be4d9348e9a48bfda9ef31efe3e45fa2e52ae2206032ed737f53936afb128247fc71a0b0b5be4d9348e9a48bfda9ef31efe3e45fa2e1cc45358fa30000080010000800000008001000080000000000000000022060267ea4562439356307e786faf40503730d8d95a203a0e345cb355a5dfa03fce031c73c5da0a3000008001000080000000800100008000000000000000000000";
        let psbt = Psbt::deserialize(&Vec::from_hex(psbt_hex).unwrap()).unwrap();
        let mut derivations = Vec::new();
        let mut xpub_items = Vec::new();
        for (xpub, (fingerprint, path)) in psbt.xpub.iter() {
            derivations.push(path.to_string());
            xpub_items.push(MultiSigXPubItem {
                xfp: fingerprint.to_string(),
                xpub: xpub.to_string(),
            });
        }
        let config = MultiSigWalletConfig {
            creator: "test".to_string(),
            name: "test".to_string(),
            threshold: 2,
            total: 2,
            derivations,
            format: "P2WSH-P2SH".to_string(),
            xpub_items,
            verify_code: "test".to_string(),
            verify_without_mfp: "without-mfp".to_string(),
            config_text: String::new(),
            network: MultiSigNetwork::TestNet,
        };
        let context = ParseContext {
            master_fingerprint: Fingerprint::from_str("73c5da0a").unwrap(),
            extended_public_keys: BTreeMap::new(),
            verify_code: Some("test".to_string()),
            multisig_wallet_config: Some(config),
        };
        (psbt, context)
    }

    #[test]
    fn single_wallet_rejects_unverified_multisig_input() {
        let (mut psbt, _) = testnet_multisig();
        psbt.xpub.clear();
        psbt.inputs[0].partial_sigs.clear();
        let key_path = psbt.inputs[0]
            .bip32_derivation
            .values()
            .find(|(fp, _)| *fp == testnet_context().master_fingerprint)
            .unwrap()
            .1
            .clone();
        let parent = DerivationPath::from(&key_path.as_ref()[..key_path.len() - 2]);
        let context = account_context(&parent.to_string());
        assert!(matches!(
            crate::review_psbt(&psbt.serialize(), context),
            Err(BitcoinError::MultiSigInputError(_))
        ));
    }

    #[test]
    fn multisig_review_rejects_native_signing_outside_the_selected_wallet() {
        let (mut psbt, context) = testnet_multisig();
        psbt.inputs[0].partial_sigs.clear();
        let single = testnet_witness_psbt();
        psbt.unsigned_tx.input.extend(single.unsigned_tx.input);
        psbt.inputs.extend(single.inputs);
        let bytes = psbt.serialize();
        assert!(crate::review_psbt(&bytes, context).is_err());
        assert!(crate::check_psbt(bytes, testnet_multisig().1).is_err());
    }

    #[test]
    fn test_multisig_wallet_config_validates_input_script() {
        let (psbt, mut context) = testnet_multisig();
        let wrapper = WrappedPsbt { psbt };
        let input = wrapper.psbt.inputs[0].clone();
        assert!(wrapper.check_my_wallet_type(&input, &context).is_ok());
        context.verify_code = Some("without-mfp".to_string());
        assert!(wrapper.check_my_wallet_type(&input, &context).is_ok());
        context.verify_code = Some("wrong".to_string());
        assert!(wrapper.check_my_wallet_type(&input, &context).is_err());
        context.verify_code = Some("test".to_string());
        assert!(wrapper
            .check_my_multisig_input_key_and_script(&input, 0, &context)
            .is_ok());

        let multisig_script = input.witness_script.clone().unwrap();
        context.multisig_wallet_config.as_mut().unwrap().format = "P2WSH".to_string();
        let mut native_input = input.clone();
        native_input.redeem_script = None;
        native_input.witness_utxo.as_mut().unwrap().script_pubkey =
            ScriptBuf::new_p2wsh(&multisig_script.wscript_hash());
        assert!(wrapper
            .check_my_multisig_input_key_and_script(&native_input, 0, &context)
            .is_ok());

        context.multisig_wallet_config.as_mut().unwrap().format = "P2SH".to_string();
        let mut legacy_input = input.clone();
        legacy_input.redeem_script = Some(multisig_script.clone());
        legacy_input.witness_script = None;
        legacy_input.witness_utxo.as_mut().unwrap().script_pubkey =
            ScriptBuf::new_p2sh(&multisig_script.script_hash());
        assert!(wrapper
            .check_my_multisig_input_key_and_script(&legacy_input, 0, &context)
            .is_ok());
        assert!(wrapper
            .check_legacy_multisig_input_script(&native_input, 0)
            .is_ok());
        assert!(wrapper
            .check_legacy_multisig_input_script(&legacy_input, 0)
            .is_ok());
        assert!(wrapper
            .check_legacy_multisig_input_script(&input, 0)
            .is_ok());

        let mut standard_input = input.clone();
        for script in [
            "76a914111111111111111111111111111111111111111188ac",
            "00142222222222222222222222222222222222222222",
            "51203333333333333333333333333333333333333333333333333333333333333333",
        ] {
            standard_input.witness_utxo.as_mut().unwrap().script_pubkey =
                ScriptBuf::from_hex(script).unwrap();
            assert!(wrapper
                .input_weight_prediction(&standard_input, 0, SignatureScheme::Bitcoin)
                .is_some());
        }

        context.multisig_wallet_config.as_mut().unwrap().total = 3;
        assert!(wrapper
            .check_my_multisig_input_key_and_script(&legacy_input, 0, &context)
            .is_err());
        context.multisig_wallet_config.as_mut().unwrap().total = 2;

        let saved_xpub = context.multisig_wallet_config.as_ref().unwrap().xpub_items[0]
            .xpub
            .clone();
        context.multisig_wallet_config.as_mut().unwrap().xpub_items[0].xpub = "invalid".to_string();
        assert!(wrapper
            .check_my_multisig_input_key_and_script(&legacy_input, 0, &context)
            .is_err());
        context.multisig_wallet_config.as_mut().unwrap().xpub_items[0].xpub = saved_xpub;

        let mut missing_prevout = legacy_input.clone();
        missing_prevout.witness_utxo = None;
        assert!(wrapper.get_input_prevout(&missing_prevout, 0).is_err());
        assert!(wrapper.get_input_prevout(&legacy_input, 1).is_err());

        let mut tampered_input = input;
        tampered_input.witness_script = Some(ScriptBuf::new());
        assert!(wrapper
            .check_my_multisig_input_key_and_script(&tampered_input, 0, &context)
            .is_err());
    }

    #[test]
    fn test_get_multi_sig_input_threshold_and_total() {
        let mut pk1 = vec![0x03];
        pk1.extend([0x11; 32]);
        let mut pk2 = vec![0x03];
        pk2.extend([0x22; 32]);
        let mut pk3 = vec![0x03];
        pk3.extend([0x33; 32]);
        let pk1 = bitcoin::script::PushBytesBuf::try_from(pk1).unwrap();
        let pk2 = bitcoin::script::PushBytesBuf::try_from(pk2).unwrap();
        let pk3 = bitcoin::script::PushBytesBuf::try_from(pk3).unwrap();
        let script = ScriptBuf::builder()
            .push_opcode(bitcoin::opcodes::all::OP_PUSHNUM_2)
            .push_slice(pk1.clone())
            .push_slice(pk2.clone())
            .push_slice(pk3.clone())
            .push_opcode(bitcoin::opcodes::all::OP_PUSHNUM_3)
            .push_opcode(bitcoin::opcodes::all::OP_CHECKMULTISIG)
            .into_script();
        let wrapper = WrappedPsbt { psbt: empty_psbt() };
        let (threshold, total) = wrapper
            .get_multi_sig_input_threshold_and_total(&script)
            .unwrap();
        assert_eq!(threshold, 2);
        assert_eq!(total, 3);

        let invalid_script = ScriptBuf::builder()
            .push_opcode(bitcoin::opcodes::all::OP_RETURN)
            .into_script();
        let err = wrapper
            .get_multi_sig_input_threshold_and_total(&invalid_script)
            .unwrap_err();
        assert!(matches!(
            err,
            BitcoinError::MultiSigInputError(message) if message == "it's not a multi sig script"
        ));
    }

    #[test]
    fn test_judge_external_key() {
        assert!(WrappedPsbt::judge_external_key(
            "M/84'/0'/0'/0/15".to_string(),
            "M/84'/0'/0'/".to_string()
        ));
        assert!(!WrappedPsbt::judge_external_key(
            "M/84'/0'/0'/1/3".to_string(),
            "M/84'/0'/0'/".to_string()
        ));
    }

    #[test]
    fn test_get_overall_sign_status_variants() {
        let wrapper_empty = WrappedPsbt { psbt: empty_psbt() };
        assert!(wrapper_empty.get_overall_sign_status().is_none());

        let mut psbt_unsigned = empty_psbt();
        let mut unsigned_input = Input::default();
        unsigned_input.bip32_derivation.insert(
            dummy_pubkey(),
            (
                Fingerprint::from_str("73c5da0a").unwrap(),
                DerivationPath::from_str("m/84'/0'/0'/0/0").unwrap(),
            ),
        );
        psbt_unsigned.inputs.push(unsigned_input);
        let wrapper_unsigned = WrappedPsbt {
            psbt: psbt_unsigned,
        };
        assert_eq!(
            wrapper_unsigned.get_overall_sign_status(),
            Some("Unsigned".to_string())
        );

        let mut psbt_signed = empty_psbt();
        let mut signed_input = Input::default();
        let key = dummy_pubkey();
        signed_input.bip32_derivation.insert(
            key,
            (
                Fingerprint::from_str("73c5da0a").unwrap(),
                DerivationPath::from_str("m/84'/0'/0'/0/0").unwrap(),
            ),
        );
        let signature = Signature::from_str("3045022100e2b9a7963bed429203bbd73e5ea000bfe58e3fc46ef8c1939e8cf8d1cf8460810220587ba791fc2a42445db70e2b3373493a19e6d5c47a2af0447d811ff479721b0001").unwrap();
        signed_input
            .partial_sigs
            .insert(bitcoin::PublicKey::new(key), signature);
        psbt_signed.inputs.push(signed_input);
        let wrapper_signed = WrappedPsbt { psbt: psbt_signed };
        assert_eq!(
            wrapper_signed.get_overall_sign_status(),
            Some("Completed".to_string())
        );
    }
}
