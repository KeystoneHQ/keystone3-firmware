use super::cashtokens::{check_balance, check_length, split};
use crate::addresses::address::p2sh32_hash;
use crate::errors::{BitcoinError, Result};
use alloc::{string::ToString, vec::Vec};
use bitcoin::{
    bip32::{ChildNumber, Fingerprint},
    consensus::{deserialize_partial, encode::VarInt, serialize, Encodable},
    hashes::{sha256d, Hash},
    psbt::{Input, Psbt},
    secp256k1::{Message, Secp256k1},
    PublicKey, ScriptBuf, Transaction, TxOut,
};

const ALL_FORKID: u32 = 0x41;
/// Signs all spent outputs too, with their amounts and tokens.
const ALL_FORKID_UTXOS: u32 = 0x61;

struct SigningKey(bitcoin::secp256k1::SecretKey);
impl Drop for SigningKey {
    fn drop(&mut self) {
        self.0.non_secure_erase();
    }
}

pub(crate) fn validate_outputs(psbt: &Psbt) -> Result<()> {
    if psbt.unsigned_tx.output.is_empty() {
        return Err(BitcoinError::NoOutputs);
    }
    for output in &psbt.unsigned_tx.output {
        let (_, script) = split(&output.script_pubkey)?;
        if !script.is_p2pkh() && !script.is_p2sh() && p2sh32_hash(script).is_none() {
            return Err(invalid(
                "unsupported BCH output: cannot display a recipient address",
            ));
        }
    }
    Ok(())
}

pub(super) fn invalid(message: &str) -> BitcoinError {
    BitcoinError::InvalidPsbt(message.to_string())
}

/// rust-bitcoin knows no signature type with FORKID, so in its hands every
/// signature is marked SIGHASH_ALL (1). In the PSBT that comes and goes, it has
/// the type that its input asks for.
fn hide_signature_types(bytes: &mut [u8]) -> Result<()> {
    rewrite_signature_types(bytes, |hash_type| (hash_type, 1))
}

fn restore_signature_types(bytes: &mut [u8]) -> Result<()> {
    rewrite_signature_types(bytes, |hash_type| (1, hash_type))
}

/// `change` gets the type of an input and says what the signatures of this input
/// must have now and what they get.
fn rewrite_signature_types(bytes: &mut [u8], change: fn(u8) -> (u8, u8)) -> Result<()> {
    if !bytes.starts_with(b"psbt\xff") {
        return Err(invalid("invalid PSBT magic"));
    }
    let mut pos = 5;
    let mut map = 0;
    let mut input_count = None;
    let mut type_bytes = Vec::new();
    let mut hash_type = ALL_FORKID as u8;
    while pos < bytes.len() {
        let key = field(bytes, &mut pos)?;
        if key.is_empty() {
            let (from, to) = change(hash_type);
            for position in type_bytes.drain(..) {
                if core::mem::replace(&mut bytes[position], to) != from {
                    return Err(invalid("BCH signature type does not match its input"));
                }
            }
            hash_type = ALL_FORKID as u8;
            map += 1;
            continue;
        }
        let value = field(bytes, &mut pos)?;
        if map == 0 && bytes[key.clone()] == [0] {
            let tx: Transaction = bitcoin::consensus::deserialize(&bytes[value.clone()])
                .map_err(|_| invalid("invalid unsigned transaction"))?;
            input_count = Some(tx.input.len());
        }
        if map > 0 && map <= input_count.ok_or_else(|| invalid("missing unsigned transaction"))? {
            match (bytes[key.start], value.is_empty()) {
                (2, true) => return Err(invalid("empty BCH signature")),
                (2, false) => type_bytes.push(value.end - 1),
                (3, false) => hash_type = bytes[value.start],
                _ => {}
            }
        }
    }
    Ok(())
}

fn field(bytes: &[u8], pos: &mut usize) -> Result<core::ops::Range<usize>> {
    let (size, consumed) = deserialize_partial::<VarInt>(&bytes[*pos..])
        .map_err(|_| invalid("invalid PSBT field length"))?;
    *pos += consumed;
    let size = usize::try_from(size.0).map_err(|_| invalid("PSBT field too large"))?;
    let end = pos
        .checked_add(size)
        .filter(|end| *end <= bytes.len())
        .ok_or_else(|| invalid("truncated PSBT field"))?;
    let range = *pos..end;
    *pos = end;
    Ok(range)
}

pub(crate) fn deserialize(bytes: &[u8]) -> Result<Psbt> {
    let mut normalized = bytes.to_vec();
    hide_signature_types(&mut normalized)?;
    let psbt = Psbt::deserialize(&normalized).map_err(|e| invalid(&e.to_string()))?;
    if psbt.inputs.is_empty() {
        return Err(BitcoinError::NoInputs);
    }
    validate_outputs(&psbt)?;
    let utxos = prevouts(&psbt)?;
    check_balance(&psbt.unsigned_tx, &utxos)?;
    check_length(&psbt.unsigned_tx, &utxos)?;
    for (input, output) in psbt.inputs.iter().zip(utxos) {
        let (_, script) = split(&output.script_pubkey)?;
        for key in input.bip32_derivation.keys() {
            if ScriptBuf::new_p2pkh(&PublicKey::new(*key).pubkey_hash()) != *script {
                return Err(invalid(
                    "BCH input public key does not match previous output",
                ));
            }
        }
        if !matches!(hash_type(input), ALL_FORKID | ALL_FORKID_UTXOS) {
            return Err(invalid(
                "BCH supports only SIGHASH_ALL | FORKID, with or without UTXOS",
            ));
        }
        for (_, path) in input.bip32_derivation.values() {
            let components = path.as_ref();
            if components.len() != 5
                || components[0] != (ChildNumber::Hardened { index: 44 })
                || components[1] != (ChildNumber::Hardened { index: 145 })
            {
                return Err(invalid("unsupported BCH derivation path"));
            }
        }
    }
    Ok(psbt)
}

fn hash_type(input: &Input) -> u32 {
    input.sighash_type.map_or(ALL_FORKID, |t| t.to_u32())
}

fn prevouts(psbt: &Psbt) -> Result<Vec<&TxOut>> {
    (0..psbt.inputs.len())
        .map(|index| prevout(psbt, index))
        .collect()
}

fn prevout(psbt: &Psbt, index: usize) -> Result<&TxOut> {
    let input = &psbt.inputs[index];
    let outpoint = psbt.unsigned_tx.input[index].previous_output;
    let previous = input
        .non_witness_utxo
        .as_ref()
        .ok_or_else(|| invalid("BCH signing requires non_witness_utxo"))?;
    if previous.compute_txid() != outpoint.txid {
        return Err(invalid("BCH previous transaction ID mismatch"));
    }
    let output = previous
        .output
        .get(outpoint.vout as usize)
        .ok_or(BitcoinError::InvalidInput)?;
    if input
        .witness_utxo
        .as_ref()
        .is_some_and(|witness| witness != output)
    {
        return Err(invalid("BCH UTXO data mismatch"));
    }
    if !split(&output.script_pubkey)?.1.is_p2pkh() {
        return Err(invalid("BCH supports only P2PKH inputs"));
    }
    Ok(output)
}

/// `utxos` are the outputs that `tx` spends, in the order of its inputs.
fn signature_hash(
    tx: &Transaction,
    index: usize,
    utxos: &[&TxOut],
    hash_type: u32,
) -> Result<sha256d::Hash> {
    let mut prevouts = Vec::new();
    let mut sequences = Vec::new();
    let mut outputs = Vec::new();
    for input in &tx.input {
        input.previous_output.consensus_encode(&mut prevouts)?;
        input.sequence.consensus_encode(&mut sequences)?;
    }
    for output in &tx.output {
        output.consensus_encode(&mut outputs)?;
    }
    let mut data = serialize(&tx.version);
    data.extend_from_slice(sha256d::Hash::hash(&prevouts).as_byte_array());
    if hash_type == ALL_FORKID_UTXOS {
        let mut spent = Vec::new();
        for utxo in utxos {
            utxo.consensus_encode(&mut spent)?;
        }
        data.extend_from_slice(sha256d::Hash::hash(&spent).as_byte_array());
    }
    data.extend_from_slice(sha256d::Hash::hash(&sequences).as_byte_array());
    tx.input[index]
        .previous_output
        .consensus_encode(&mut data)?;
    // The token stands as it is in front of the script and its length. Software
    // that does not know tokens makes an invalid signature and burns nothing.
    let utxo = utxos[index];
    let field = utxo.script_pubkey.as_bytes();
    let (_, script) = split(&utxo.script_pubkey)?;
    data.extend_from_slice(&field[..field.len() - script.len()]);
    script.consensus_encode(&mut data)?;
    utxo.value.consensus_encode(&mut data)?;
    tx.input[index].sequence.consensus_encode(&mut data)?;
    data.extend_from_slice(sha256d::Hash::hash(&outputs).as_byte_array());
    tx.lock_time.consensus_encode(&mut data)?;
    hash_type.consensus_encode(&mut data)?;
    Ok(sha256d::Hash::hash(&data))
}

pub(super) fn verify_input_signatures<C: bitcoin::secp256k1::Verification>(
    tx: &Transaction,
    input: &Input,
    index: usize,
    utxos: &[&TxOut],
    secp: &Secp256k1<C>,
) -> Result<()> {
    if input.tap_key_sig.is_some() || !input.tap_script_sigs.is_empty() {
        return Err(invalid("unexpected Taproot signature in BCH input"));
    }
    if !input.partial_sigs.is_empty() {
        let hash = signature_hash(tx, index, utxos, hash_type(input))?;
        let message = Message::from_digest(hash.to_byte_array());
        let (_, script) = split(&utxos[index].script_pubkey)?;
        for (key, sig) in &input.partial_sigs {
            if ScriptBuf::new_p2pkh(&key.pubkey_hash()) != *script {
                return Err(invalid("BCH signature public key mismatch"));
            }
            secp.verify_ecdsa(&message, &sig.signature, &key.inner)
                .map_err(|_| invalid("invalid existing BCH signature"))?;
        }
    }
    Ok(())
}

pub(crate) fn sign(bytes: &[u8], seed: &[u8], fingerprint: Fingerprint) -> Result<Vec<u8>> {
    let mut psbt = deserialize(bytes)?;
    let secp = Secp256k1::new();
    let mut owned = false;
    let utxos: Vec<TxOut> = prevouts(&psbt)?.into_iter().cloned().collect();
    let utxos: Vec<&TxOut> = utxos.iter().collect();
    for index in 0..psbt.inputs.len() {
        let input = &psbt.inputs[index];
        if input.final_script_sig.is_some()
            || input.final_script_witness.is_some()
            || input.redeem_script.is_some()
            || input.witness_script.is_some()
        {
            return Err(invalid("unsupported BCH input script fields"));
        }
        verify_input_signatures(&psbt.unsigned_tx, input, index, &utxos, &secp)?;
        let (_, script) = split(&utxos[index].script_pubkey)?;
        let hash_type = hash_type(input);
        let hash = signature_hash(&psbt.unsigned_tx, index, &utxos, hash_type)?;
        let message = Message::from_digest(hash.to_byte_array());
        let derivations = input.bip32_derivation.clone();
        for (key, (fp, path)) in derivations {
            if fp != fingerprint {
                continue;
            }
            let secret = SigningKey(
                keystore::algorithms::secp256k1::get_private_key_by_seed(seed, &path.to_string())
                    .map_err(|e| BitcoinError::GetKeyError(e.to_string()))?,
            );
            let public = PublicKey::new(secret.0.public_key(&secp));
            if public.inner != key || ScriptBuf::new_p2pkh(&public.pubkey_hash()) != *script {
                return Err(invalid("BCH derived public key does not match input"));
            }
            let signature = secp.sign_ecdsa(&message, &secret.0);
            psbt.inputs[index]
                .partial_sigs
                .insert(public, bitcoin::ecdsa::Signature::sighash_all(signature));
            owned = true;
        }
        psbt.inputs[index].sighash_type = Some(bitcoin::psbt::PsbtSighashType::from_u32(hash_type));
    }
    if !owned {
        return Err(BitcoinError::NoMyInputs);
    }
    let mut result = psbt.serialize();
    restore_signature_types(&mut result)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::str::FromStr;
    const BCH: &str = "70736274ff0100770100000001df92cf31d578229fa876e7bf2f5696798f4d18d28e0066010e67feb6f5fb00b90000000000ffffffff02005a6202000000001976a9144f04b6e897c1a3dfe2b74bfc40cbc4d9c64daf3088ac18839303000000001976a914cfdcdfa3e0483ddd3c7b6ab6ee13c5087c26d5f188ac0000000000010057010000000153ef901d37f8bfee6f9453ff7b8dc3e0672ee715498dae97db9dca73261f9a3300000000020101ffffffff0100e1f505000000001976a914086a977c7dad32a56996af2ce90a727238d4899888ac0000000001030441000000220602bbe7dbcdf8b2261530a867df7180b17a90b482f74f2736b8a30d3f756e42e2171873c5da0a2c000080910000800000008000000000000000000000220202f178b9410d11e47e10bef8a8e4bc53e48d9ae15864a024a54f87a802dad5f5141873c5da0a2c0000809100008000000080010000000000000000";
    fn seed() -> Vec<u8> {
        hex::decode("5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4").unwrap()
    }
    fn fp() -> Fingerprint {
        Fingerprint::from_str("73c5da0a").unwrap()
    }
    fn fixture() -> Psbt {
        Psbt::deserialize(&hex::decode(BCH).unwrap()).unwrap()
    }
    fn hash_of(psbt: &Psbt, index: usize) -> sha256d::Hash {
        let hash_type = hash_type(&psbt.inputs[index]);
        signature_hash(
            &psbt.unsigned_tx,
            index,
            &prevouts(psbt).unwrap(),
            hash_type,
        )
        .unwrap()
    }
    fn sign_psbt(psbt: &Psbt) -> Result<Vec<u8>> {
        crate::sign_psbt_extend(psbt.serialize(), &seed(), fp(), Some(145))
    }

    #[test]
    #[allow(deprecated)]
    fn bch_matches_legacy_digest_signature_and_final_transaction() {
        use crate::transactions::legacy::{input::TxIn, sign_legacy_tx, TxData};
        for variant in 0..3 {
            let mut psbt = fixture();
            if variant > 0 {
                psbt.unsigned_tx.version = bitcoin::transaction::Version::TWO;
                psbt.unsigned_tx.lock_time = bitcoin::absolute::LockTime::from_consensus(800_000);
                psbt.unsigned_tx.input[0].sequence = bitcoin::Sequence(0xfffffffe);
                psbt.unsigned_tx.output[0].value = bitcoin::Amount::from_sat(12_345_678);
            }
            if variant == 2 {
                let mut input = psbt.inputs[0].clone();
                let previous = input.non_witness_utxo.as_mut().unwrap();
                previous.output[0].value = bitcoin::Amount::from_sat(50_000_000);
                let mut txin = psbt.unsigned_tx.input[0].clone();
                txin.previous_output.txid = previous.compute_txid();
                txin.sequence = bitcoin::Sequence(0xfffffffd);
                psbt.inputs.push(input);
                psbt.unsigned_tx.input.push(txin);
            }
            let mut legacy = TxData {
                inputs: psbt
                    .inputs
                    .iter()
                    .enumerate()
                    .map(|(index, input)| {
                        let (key, (_, path)) = input.bip32_derivation.first_key_value().unwrap();
                        let outpoint = psbt.unsigned_tx.input[index].previous_output;
                        TxIn {
                            previous_output: outpoint.txid.to_string(),
                            vout: outpoint.vout,
                            value: prevout(&psbt, index).unwrap().value.to_sat(),
                            pubkey: key.to_string(),
                            hd_path: path.to_string(),
                        }
                    })
                    .collect(),
                outputs: vec![],
                script_type: "P2PKH".to_string(),
                network: "BCH".to_string(),
                extended_pubkey: alloc::string::String::new(),
                xfp: fp().to_string(),
                transaction: psbt.unsigned_tx.clone(),
            };
            for index in 0..psbt.inputs.len() {
                let old_hash = match legacy.signature_hash(index).unwrap() {
                    either::Right(hash) => hash.to_byte_array(),
                    _ => panic!("BCH must use ForkID"),
                };
                assert_eq!(old_hash, hash_of(&psbt, index).to_byte_array());
            }
            let signed = deserialize(&sign_psbt(&psbt).unwrap()).unwrap();
            let mut finalized = signed.unsigned_tx.clone();
            for (index, input) in signed.inputs.iter().enumerate() {
                let (key, signature) = input.partial_sigs.first_key_value().unwrap();
                let mut bytes = signature.signature.serialize_der().to_vec();
                bytes.push(0x41);
                finalized.input[index].script_sig = bitcoin::script::Builder::new()
                    .push_slice(bitcoin::script::PushBytesBuf::try_from(bytes).unwrap())
                    .push_key(key)
                    .into_script();
            }
            let legacy_bytes = sign_legacy_tx(&mut legacy, &seed()).unwrap();
            assert_eq!(serialize(&finalized), legacy_bytes, "variant {variant}");
            assert_eq!(finalized.compute_txid(), legacy.transaction.compute_txid());
        }
    }

    #[test]
    fn bch_psbt_does_not_hide_mismatched_change_and_rejects_no_outputs() {
        let mut psbt = fixture();
        let path = bitcoin::bip32::DerivationPath::from_str("m/44'/145'/0'").unwrap();
        let xpub = keystore::algorithms::secp256k1::get_extended_public_key_by_seed(
            &seed(),
            &path.to_string(),
        )
        .unwrap();
        let context = || {
            crate::parsed_tx::ParseContext::new(
                fp(),
                alloc::collections::BTreeMap::from([(path.clone(), xpub)]),
                None,
                None,
            )
        };
        crate::check_psbt(psbt.serialize(), context()).unwrap();
        psbt.unsigned_tx.output[1].script_pubkey = psbt.unsigned_tx.output[0].script_pubkey.clone();
        let display = crate::parse_psbt(psbt.serialize(), context()).unwrap();
        assert!(!display.detail.to[1].is_mine);
        assert_eq!(display.overview.total_output_sat, "99999000 sats");
        psbt.outputs[1]
            .bip32_derivation
            .values_mut()
            .next()
            .unwrap()
            .1 = bitcoin::bip32::DerivationPath::from_str("m/44'/145'/0'/1/1").unwrap();
        let display = crate::parse_psbt(psbt.serialize(), context()).unwrap();
        assert!(!display.detail.to[1].is_mine);
        assert_eq!(display.overview.total_output_sat, "99999000 sats");
        psbt.unsigned_tx.output.clear();
        psbt.outputs.clear();
        assert!(matches!(sign_psbt(&psbt), Err(BitcoinError::NoOutputs)));
    }

    #[test]
    fn bch_forkid_signature_and_wire_roundtrip() {
        let psbt = fixture();
        let expected =
            hex::decode("f292551b43d5fcc05ac26707d02303ff280513a489daf31f476b7ee1c326134a")
                .unwrap();
        assert_eq!(hash_of(&psbt, 0).as_byte_array(), expected.as_slice());
        let signed = sign_psbt(&psbt).unwrap();
        let parsed = deserialize(&signed).unwrap();
        assert_eq!(parsed.inputs[0].sighash_type.unwrap().to_u32(), 0x41);
        assert_eq!(parsed.inputs[0].partial_sigs.len(), 1);
        let (key, signature) = parsed.inputs[0].partial_sigs.first_key_value().unwrap();
        Secp256k1::verification_only()
            .verify_ecdsa(
                &Message::from_digest_slice(&expected).unwrap(),
                &signature.signature,
                &key.inner,
            )
            .unwrap();
        let mut wire = signature.signature.serialize_der().to_vec();
        wire.push(0x41);
        assert!(signed.windows(wire.len()).any(|value| value == wire));
        assert_eq!(parsed.unsigned_tx, psbt.unsigned_tx);
        assert!(
            crate::parse_psbt_hex_sign_status(&signed)
                .unwrap()
                .is_completed
        );
        let account_path = bitcoin::bip32::DerivationPath::from_str("m/44'/145'/0'").unwrap();
        let xpub = keystore::algorithms::secp256k1::get_extended_public_key_by_seed(
            &seed(),
            &account_path.to_string(),
        )
        .unwrap();
        let context = crate::parsed_tx::ParseContext::new(
            fp(),
            alloc::collections::BTreeMap::from([(account_path, xpub)]),
            None,
            None,
        );
        crate::check_psbt(
            psbt.serialize(),
            crate::parsed_tx::ParseContext::new(
                fp(),
                context.extended_public_keys.clone(),
                None,
                None,
            ),
        )
        .unwrap();
        let display = crate::parse_psbt(signed.clone(), context).unwrap();
        assert_eq!(
            display.overview.from,
            vec!["qqyx49mu0kkn9ftfj6hje6g2wfer34yfnq5tahq3q6".to_string()]
        );
        assert!(!display.overview.need_sign);
        let request =
            ur_registry::crypto_psbt_extend::CryptoPSBTExtend::new(signed.clone(), Some(145))
                .unwrap();
        let cbor: Vec<u8> = request.try_into().unwrap();
        let decoded = ur_registry::crypto_psbt_extend::CryptoPSBTExtend::try_from(cbor).unwrap();
        assert_eq!(decoded.get_coin_id(), Some(145));
        assert_eq!(decoded.get_psbt(), signed);
        assert_eq!(
            crate::sign_psbt_extend(signed.clone(), &seed(), fp(), Some(145)).unwrap(),
            signed
        );
        assert!(crate::sign_psbt(signed, &seed(), fp()).is_err());
    }

    #[test]
    fn bch_multiple_inputs_preserve_external_signatures() {
        let mut p = fixture();
        let second_txin = p.unsigned_tx.input[0].clone();
        let second_input = p.inputs[0].clone();
        p.unsigned_tx.input.push(second_txin);
        p.inputs.push(second_input);
        let previous = p.inputs[1].non_witness_utxo.as_mut().unwrap();
        previous.lock_time = bitcoin::absolute::LockTime::from_consensus(1);
        p.unsigned_tx.input[1].previous_output.txid = previous.compute_txid();
        let signed = sign_psbt(&p).unwrap();
        let mut parsed = deserialize(&signed).unwrap();
        for index in 0..2 {
            let (key, signature) = parsed.inputs[index].partial_sigs.first_key_value().unwrap();
            let msg = Message::from_digest(hash_of(&parsed, index).to_byte_array());
            Secp256k1::verification_only()
                .verify_ecdsa(&msg, &signature.signature, &key.inner)
                .unwrap();
        }
        parsed.inputs[1]
            .bip32_derivation
            .values_mut()
            .next()
            .unwrap()
            .0 = Fingerprint::default();
        let mut external = parsed.serialize();
        restore_signature_types(&mut external).unwrap();
        let resigned = crate::sign_psbt_extend(external, &seed(), fp(), Some(145)).unwrap();
        assert_eq!(
            deserialize(&resigned).unwrap().inputs[1].partial_sigs,
            parsed.inputs[1].partial_sigs
        );
    }

    #[test]
    fn bch_defaults_to_all_forkid_but_rejects_other_sighashes() {
        let mut psbt = fixture();
        psbt.inputs[0].sighash_type = None;
        let result = deserialize(&sign_psbt(&psbt).unwrap()).unwrap();
        assert_eq!(result.inputs[0].sighash_type.unwrap().to_u32(), 0x41);
        for value in [0, 1, 2, 3, 0x21, 0x42, 0x43, 0xc1, 0xe1, 0x141, 0x161] {
            psbt.inputs[0].sighash_type = Some(bitcoin::psbt::PsbtSighashType::from_u32(value));
            assert!(sign_psbt(&psbt).is_err(), "{value}");
        }
    }

    #[test]
    fn bch_rejects_wrong_utxo_key_path_and_script() {
        let original = fixture();
        let mut p = original.clone();
        p.inputs[0].non_witness_utxo.as_mut().unwrap().output[0].value =
            bitcoin::Amount::from_sat(1);
        assert!(sign_psbt(&p).is_err());
        let mut p = original.clone();
        p.inputs[0].witness_utxo = Some(TxOut {
            value: bitcoin::Amount::from_sat(1),
            ..prevout(&original, 0).unwrap().clone()
        });
        assert!(sign_psbt(&p).is_err());
        p.inputs[0].non_witness_utxo = None;
        assert!(sign_psbt(&p).is_err());
        let mut p = original.clone();
        p.inputs[0].bip32_derivation.values_mut().next().unwrap().1 =
            bitcoin::bip32::DerivationPath::from_str("m/44'/145'/0'/0/1").unwrap();
        assert!(sign_psbt(&p).is_err());
        p.inputs[0].bip32_derivation.values_mut().next().unwrap().1 =
            bitcoin::bip32::DerivationPath::from_str("m/44'/5'/0'/0/0").unwrap();
        assert!(sign_psbt(&p).is_err());
        assert!(crate::sign_psbt_extend(
            original.serialize(),
            &seed(),
            Fingerprint::default(),
            Some(145)
        )
        .is_err());
        let mut p = original.clone();
        let prev = p.inputs[0].non_witness_utxo.as_mut().unwrap();
        prev.output[0].script_pubkey = ScriptBuf::new();
        p.unsigned_tx.input[0].previous_output.txid = prev.compute_txid();
        assert!(sign_psbt(&p).is_err());
    }

    #[test]
    fn bch_preserves_unknown_fields_and_rejects_truncated_psbt() {
        let mut p = fixture();
        let key = bitcoin::psbt::raw::Key {
            type_value: 0xee,
            key: vec![1, 2],
        };
        p.inputs[0].unknown.insert(key.clone(), vec![2, 0x41, 0x01]);
        p.outputs[0].unknown.insert(key.clone(), vec![2, 0x41]);
        let signed = sign_psbt(&p).unwrap();
        let parsed = deserialize(&signed).unwrap();
        assert_eq!(parsed.inputs[0].unknown, p.inputs[0].unknown);
        assert_eq!(parsed.outputs[0].unknown, p.outputs[0].unknown);
        for end in 0..signed.len() {
            assert!(deserialize(&signed[..end]).is_err(), "{end}");
        }
        let mut changed = parsed;
        changed.unsigned_tx.output[0].value = bitcoin::Amount::from_sat(1);
        let mut changed_bytes = changed.serialize();
        restore_signature_types(&mut changed_bytes).unwrap();
        assert!(crate::sign_psbt_extend(changed_bytes, &seed(), fp(), Some(145)).is_err());
    }

    #[test]
    fn other_psbt_extend_chains_keep_standard_signatures() {
        for (coin, data) in [
            (2, "70736274ff01007101000000011bfed2d08a2b45c790930953230bdc406eca13e579b5049eb751086b3ed369420000000000ffffffff02005a62020000000016001477f2208e272bef80e98ce956e05d5ed8f596f5a3f05f930300000000160014267f2c10ac39e483c00c982efdd0112bcc3e62830000000000010054010000000130297791cbb43ddbe1b17406f92f79b653a585f061213749fb069644b7f7ffbb00000000020101ffffffff0100e1f5050000000016001496cd3178f3de0f307bcee1aeaa4d5987862dd30a0000000001011f00e1f5050000000016001496cd3178f3de0f307bcee1aeaa4d5987862dd30a01030401000000220602e49c9b9b5d0f127235dc26a0c252814c52fb333d651a946773f59d72c2da99041873c5da0a540000800200008000000080000000000000000000002202029857513f0fe1dc125f219ffef22098e14c653c4bcb0a2aaeff47b3a252569f1a1873c5da0a540000800200008000000080010000000000000000"),
            (3, "70736274ff0100770100000001faf994b04953ae7fbd735800e48605de15ded8126b9308556ad98962327ab3430000000000ffffffff02005a6202000000001976a9143bf96544e911ca728f5fabf5a4f3b65deab684c488acc0448403000000001976a91419115174dcc75cce4802aaec82e63b491274c2e288ac000000000001005701000000016f9512863e3f25696cc723f570d3c4077785f1944a895895a70750689453e48b00000000020101ffffffff0100e1f505000000001976a9144a483568665dcdfa68dd58a1f62893448a64333988ac0000000001030401000000220602cc6b0dc33aabcf3a23643e5e2919a80c50fb3dd2129ce409bbc5f0d4643d05e01873c5da0a2c0000800300008000000080000000000000000000002202020745c065a8b7cb03a843a57339cf9164d675a2e5010c6fbd61c09239bbb5f4df1873c5da0a2c0000800300008000000080010000000000000000"),
            (5, "70736274ff010077010000000102754c72a9069560e14bf2faa47998f4442149e798cff5f8c953e7d92ab219d20000000000ffffffff02005a6202000000001976a9140a38ec3f3cc4c169c295ddb037c31c63bf2fa39188acf05f9303000000001976a914265a7d4ef63d643548a599c8fa53a0d9ef3fdca488ac0000000000010057010000000105d94a72185cf340264af0461c176c985bf0d55fef0026c94447f723ec03f90600000000020101ffffffff0100e1f505000000001976a9148a4f58c222cd5544c527bc66925652baa70b5e8088ac00000000010304010000002206026fa9a6f213b6ba86447965f6b4821264aaadd7521f049f00db9c43a770ea74051873c5da0a2c000080050000800000008000000000000000000000220202bd7b0ae9a8a0e67f82891d92545433e1b37074ab0bf5867b977f8c70b00f28671873c5da0a2c0000800500008000000080010000000000000000"),
        ] {
            let bytes = hex::decode(data).unwrap();
            let result = crate::sign_psbt_extend(bytes.clone(), &seed(), fp(), Some(coin)).unwrap();
            assert_eq!(result, crate::sign_psbt(bytes, &seed(), fp()).unwrap());
            let parsed = Psbt::deserialize(&result).unwrap();
            let (key, signature) = parsed.inputs[0].partial_sigs.first_key_value().unwrap();
            let mut cache = bitcoin::sighash::SighashCache::new(&parsed.unsigned_tx);
            let (message, _) = parsed.sighash_ecdsa(0, &mut cache).unwrap();
            Secp256k1::verification_only().verify_ecdsa(&message, &signature.signature, &key.inner).unwrap();
            assert_eq!(signature.to_vec().last(), Some(&1));
            assert!(crate::sign_psbt_extend(hex::decode(data).unwrap(), &seed(), fp(), Some(145)).is_err());
        }
    }

    const P2SH32_SCRIPT: &str =
        "aa20da9d02205498da9325f244a8d733dc5efa887267dac9252d9496e45a3e0ef90e87";

    fn account_context() -> crate::parsed_tx::ParseContext {
        let path = bitcoin::bip32::DerivationPath::from_str("m/44'/145'/0'").unwrap();
        let xpub = keystore::algorithms::secp256k1::get_extended_public_key_by_seed(
            &seed(),
            &path.to_string(),
        )
        .unwrap();
        crate::parsed_tx::ParseContext::new(
            fp(),
            alloc::collections::BTreeMap::from([(path, xpub)]),
            None,
            None,
        )
    }

    #[test]
    fn bch_shows_and_signs_p2sh32_output() {
        let mut psbt = fixture();
        psbt.unsigned_tx.output[0].script_pubkey = ScriptBuf::from_hex(P2SH32_SCRIPT).unwrap();
        crate::check_psbt_extend(psbt.serialize(), account_context(), Some(145)).unwrap();
        let display =
            crate::parse_psbt_extend(psbt.serialize(), account_context(), Some(145)).unwrap();
        assert_eq!(
            display.detail.to[0].address,
            "p0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusufhw4dt5l"
        );
        assert!(!display.detail.to[0].is_mine);
        assert!(display.detail.to[1].is_mine);

        let signed = deserialize(&sign_psbt(&psbt).unwrap()).unwrap();
        assert_eq!(signed.unsigned_tx, psbt.unsigned_tx);
        let (key, signature) = signed.inputs[0].partial_sigs.first_key_value().unwrap();
        let hash = hash_of(&psbt, 0);
        Secp256k1::verification_only()
            .verify_ecdsa(
                &Message::from_digest(hash.to_byte_array()),
                &signature.signature,
                &key.inner,
            )
            .unwrap();

        // Key data of this wallet does not turn a P2SH32 output into its change.
        assert!(!psbt.outputs[1].bip32_derivation.is_empty());
        psbt.unsigned_tx.output[1].script_pubkey = ScriptBuf::from_hex(P2SH32_SCRIPT).unwrap();
        let display =
            crate::parse_psbt_extend(psbt.serialize(), account_context(), Some(145)).unwrap();
        assert!(!display.detail.to[1].is_mine);
    }

    #[test]
    fn bch_refuses_scripts_next_to_p2sh32() {
        let hash = "da9d02205498da9325f244a8d733dc5efa887267dac9252d9496e45a3e0ef90e";
        for script in [
            format!("aa1f{}87", &hash[..62]),     // 31 bytes
            format!("aa21{hash}0087"),            // 33 bytes
            format!("aa20{}87", &hash[..62]),     // a byte is missing
            format!("aa20{hash}0087"),            // a byte too many
            format!("aa20{hash}88"),              // OP_EQUALVERIFY
            format!("aa20{hash}"),                // no OP_EQUAL
            format!("a820{hash}87"),              // OP_SHA256
            format!("a920{hash}87"),              // OP_HASH160 with 32 bytes
            format!("aa4c20{hash}87"),            // OP_PUSHDATA1
            format!("ef{hash}10{P2SH32_SCRIPT}"), // token without its amount
            format!("0020{hash}"),                // witness program
            "6a".to_string(),                     // OP_RETURN
            "".to_string(),
        ] {
            let mut psbt = fixture();
            psbt.unsigned_tx.output[0].script_pubkey = ScriptBuf::from_hex(&script).unwrap();
            let bytes = psbt.serialize();
            assert!(sign_psbt(&psbt).is_err(), "{script}");
            assert!(
                crate::check_psbt_extend(bytes.clone(), account_context(), Some(145)).is_err(),
                "{script}"
            );
            assert!(
                crate::parse_psbt_extend(bytes, account_context(), Some(145)).is_err(),
                "{script}"
            );
        }
    }

    /// Puts a token in front of a script. `rest` is what follows the category.
    fn put_token(output: &mut TxOut, rest: &str) {
        let script = output.script_pubkey.to_hex_string();
        let field = format!("ef{}{rest}{script}", "bb".repeat(32));
        output.script_pubkey = ScriptBuf::from_hex(&field).unwrap();
    }

    /// The fixture with a token in the coin that it spends and in its outputs:
    /// the first one pays somebody, the second one is change without a token
    /// when its text is empty.
    fn token_fixture(spent: &str, paid: &str, change: &str) -> Psbt {
        let mut psbt = fixture();
        let previous = psbt.inputs[0].non_witness_utxo.as_mut().unwrap();
        put_token(&mut previous.output[0], spent);
        psbt.unsigned_tx.input[0].previous_output.txid = previous.compute_txid();
        put_token(&mut psbt.unsigned_tx.output[0], paid);
        if !change.is_empty() {
            put_token(&mut psbt.unsigned_tx.output[1], change);
        }
        psbt
    }

    fn show(psbt: &Psbt) -> crate::parsed_tx::ParsedTx {
        crate::parse_psbt_extend(psbt.serialize(), account_context(), Some(145)).unwrap()
    }

    fn assert_refused(psbt: &Psbt, text: &str) {
        let bytes = psbt.serialize();
        for error in [
            crate::check_psbt_extend(bytes.clone(), account_context(), Some(145)).unwrap_err(),
            crate::parse_psbt_extend(bytes, account_context(), Some(145)).unwrap_err(),
            sign_psbt(psbt).unwrap_err(),
        ] {
            assert!(error.to_string().contains(text), "{error}: {text}");
        }
    }

    fn assert_own_signature(signed: &Psbt, index: usize) {
        let (key, signature) = signed.inputs[index].partial_sigs.first_key_value().unwrap();
        Secp256k1::verification_only()
            .verify_ecdsa(
                &Message::from_digest(hash_of(signed, index).to_byte_array()),
                &signature.signature,
                &key.inner,
            )
            .unwrap();
    }

    // Tests 8ly0p3 and 5c0l83 of core.signing-serialization in the VMB tests of
    // Bitcoin Cash: five inputs and outputs with every kind of token. Input 1
    // brings its own signing data and an ECDSA signature of it. The two differ
    // in the signature type.
    const OFFICIAL_UTXOS: &str = "0510270000000000003bef03000000000000000000000000000000000000000000000000000000000000002276a91460011c6bf3f1dd98cff576437b9d85de780f497488ac102700000000000058ef02000000000000000000000000000000000000000000000000000000000000007101ff642103a524f43d6166ad3567f18b0a5c769c6ab4dc02149f4d5095ccf4e8ffa293e7856eac696ead7c8251947f757ba87b6fbbba10270000000000003fef0200000000000000000000000000000000000000000000000000000000000000600301020376a91460011c6bf3f1dd98cff576437b9d85de780f497488ac10270000000000003eef020000000000000000000000000000000000000000000000000000000000000010fe40420f00a914b472a266d0bd89c13706a4132ccfb16f7c3b9fcb87102700000000000017a914b472a266d0bd89c13706a4132ccfb16f7c3b9fcb87";
    const OFFICIAL_FORKID: &str = "02000000050100000000000000000000000000000000000000000000000000000000000000000000006441bd120e87194a857ef14ad91bdf7d7b89a10a9aa3321fe4d6d68036e3db90de78ed4133a6d137b1a87992f92b6bd71c1f8f0ea0333878794fabb016025f4e720bc32103a524f43d6166ad3567f18b0a5c769c6ab4dc02149f4d5095ccf4e8ffa293e78500000000010000000000000000000000000000000000000000000000000000000000000001000000fd40014cf50200000068225d8d7e2f476bdf91da4a471c72edca1c9a21d636b130a57027b10b9ff4b1f6eab7b91a423426d06da844347472994a738cc6b105c5fa695f74832818d173010000000000000000000000000000000000000000000000000000000000000001000000ef02000000000000000000000000000000000000000000000000000000000000007101ff64332103a524f43d6166ad3567f18b0a5c769c6ab4dc02149f4d5095ccf4e8ffa293e7856eac696ead7c8251947f757ba87b6fbbba102700000000000000000000b9efc8d67171530419023ecc4a973d051d306ae5c42f11d9017dc0623693eabd0000000041000000483045022100ee9c1ff9fbd849235c1ab130a461bcfd535be97389cc001e62ee80445ac54fbd02201602733783beebcba8a14b0a33e01808eb99839006faa17f12f4b7eb6259bd1641000000000100000000000000000000000000000000000000000000000000000000000000020000006441c6b3c6d3106c98045124984f4c15ae6b956b8f34b3b56b67ca1de1c3a6eee37a4bcc50d2194479c6c2663ae24d78cb2b66aef8453fe2f6f1661c21cc98b70ea3c32103a524f43d6166ad3567f18b0a5c769c6ab4dc02149f4d5095ccf4e8ffa293e78500000000010000000000000000000000000000000000000000000000000000000000000003000000025100000000000100000000000000000000000000000000000000000000000000000000000000040000000251000000000005e8030000000000003fef03000000000000000000000000000000000000000000000000000000000000006203abcdef76a9144af864646d46ee5a12f4695695ae78f993cad77588ace80300000000000041ef03000000000000000000000000000000000000000000000000000000000000006205010203040576a9144af864646d46ee5a12f4695695ae78f993cad77588ace80300000000000044ef02000000000000000000000000000000000000000000000000000000000000007003010203fea4420f0076a9144af864646d46ee5a12f4695695ae78f993cad77588ace8030000000000003fef02000000000000000000000000000000000000000000000000000000000000006103ffffff76a9144af864646d46ee5a12f4695695ae78f993cad77588ace8030000000000001976a9144af864646d46ee5a12f4695695ae78f993cad77588ac00000000";
    const OFFICIAL_FORKID_UTXOS: &str = "02000000050100000000000000000000000000000000000000000000000000000000000000000000006441bd120e87194a857ef14ad91bdf7d7b89a10a9aa3321fe4d6d68036e3db90de78ed4133a6d137b1a87992f92b6bd71c1f8f0ea0333878794fabb016025f4e720bc32103a524f43d6166ad3567f18b0a5c769c6ab4dc02149f4d5095ccf4e8ffa293e78500000000010000000000000000000000000000000000000000000000000000000000000001000000fd61014d15010200000068225d8d7e2f476bdf91da4a471c72edca1c9a21d636b130a57027b10b9ff4b10be8e3eedbbcc8983bfd5c5bee07c6800125f4b85b5fdd726b8e30413ada30c9f6eab7b91a423426d06da844347472994a738cc6b105c5fa695f74832818d173010000000000000000000000000000000000000000000000000000000000000001000000ef02000000000000000000000000000000000000000000000000000000000000007101ff64332103a524f43d6166ad3567f18b0a5c769c6ab4dc02149f4d5095ccf4e8ffa293e7856eac696ead7c8251947f757ba87b6fbbba102700000000000000000000b9efc8d67171530419023ecc4a973d051d306ae5c42f11d9017dc0623693eabd0000000061000000483045022100f3652076c6dac768b52e05c74aed9c71409e57180d78a6767c1b49fd383c1e1a0220422678706037b78d9ea8d4eca0f0efdda11135964f03ffc4e936b2610eb111f861000000000100000000000000000000000000000000000000000000000000000000000000020000006441c6b3c6d3106c98045124984f4c15ae6b956b8f34b3b56b67ca1de1c3a6eee37a4bcc50d2194479c6c2663ae24d78cb2b66aef8453fe2f6f1661c21cc98b70ea3c32103a524f43d6166ad3567f18b0a5c769c6ab4dc02149f4d5095ccf4e8ffa293e78500000000010000000000000000000000000000000000000000000000000000000000000003000000025100000000000100000000000000000000000000000000000000000000000000000000000000040000000251000000000005e8030000000000003fef03000000000000000000000000000000000000000000000000000000000000006203abcdef76a9144af864646d46ee5a12f4695695ae78f993cad77588ace80300000000000041ef03000000000000000000000000000000000000000000000000000000000000006205010203040576a9144af864646d46ee5a12f4695695ae78f993cad77588ace80300000000000044ef02000000000000000000000000000000000000000000000000000000000000007003010203fea4420f0076a9144af864646d46ee5a12f4695695ae78f993cad77588ace8030000000000003fef02000000000000000000000000000000000000000000000000000000000000006103ffffff76a9144af864646d46ee5a12f4695695ae78f993cad77588ace8030000000000001976a9144af864646d46ee5a12f4695695ae78f993cad77588ac00000000";

    #[test]
    fn bch_token_signature_hash_matches_official_vectors() {
        use bitcoin::script::Instruction;
        let utxos: Vec<TxOut> =
            bitcoin::consensus::deserialize(&hex::decode(OFFICIAL_UTXOS).unwrap()).unwrap();
        let utxos: Vec<&TxOut> = utxos.iter().collect();
        let key = PublicKey::from_str(
            "03a524f43d6166ad3567f18b0a5c769c6ab4dc02149f4d5095ccf4e8ffa293e785",
        )
        .unwrap();
        for (tx, own, other) in [
            (OFFICIAL_FORKID, ALL_FORKID, ALL_FORKID_UTXOS),
            (OFFICIAL_FORKID_UTXOS, ALL_FORKID_UTXOS, ALL_FORKID),
        ] {
            let tx: Transaction =
                bitcoin::consensus::deserialize(&hex::decode(tx).unwrap()).unwrap();
            let pushes: Vec<&[u8]> = tx.input[1]
                .script_sig
                .instructions()
                .map(|push| match push.unwrap() {
                    Instruction::PushBytes(bytes) => bytes.as_bytes(),
                    Instruction::Op(op) => panic!("{op}"),
                })
                .collect();
            let hash = signature_hash(&tx, 1, &utxos, own).unwrap();
            assert_eq!(hash, sha256d::Hash::hash(pushes[0]));
            assert_ne!(hash, signature_hash(&tx, 1, &utxos, other).unwrap());
            let (hash_type, signature) = pushes[1].split_last().unwrap();
            assert_eq!(u32::from(*hash_type), own);
            Secp256k1::verification_only()
                .verify_ecdsa(
                    &Message::from_digest(hash.to_byte_array()),
                    &bitcoin::secp256k1::ecdsa::Signature::from_der(signature).unwrap(),
                    &key.inner,
                )
                .unwrap();
        }
    }

    #[test]
    fn bch_shows_and_signs_tokens() {
        let amount = |amount: u8| {
            let id = "bb".repeat(32);
            Some(format!("Token amount: {amount} base units\nToken ID: {id}"))
        };
        let psbt = token_fixture("1064", "101e", "1046");
        crate::check_psbt_extend(psbt.serialize(), account_context(), Some(145)).unwrap();
        let plain = show(&fixture());
        let display = show(&psbt);
        // The own coin keeps the address that the device shows for receiving.
        let coin = &display.detail.from[0];
        assert_eq!(coin.address, plain.detail.from[0].address);
        assert_eq!(coin.token, amount(100));
        assert!(coin.need_sign);
        let [paid, change] = &display.detail.to[..] else {
            panic!("two outputs");
        };
        assert_eq!(paid.address, "zp8sfdhgjlq68hlzka9lcsxtcnvuvnd0xqpkmhvy88");
        assert_eq!(paid.token, amount(30));
        assert!(!paid.is_mine);
        assert_eq!(change.address, "zr8aeharupyrmhfu0d4tdmsnc5y8cfk47ya2swuku4");
        assert_eq!(change.token, amount(70));
        assert!(change.is_mine);
        assert_eq!(change.path, plain.detail.to[1].path);
        assert_eq!(change.amount, plain.detail.to[1].amount);
        for output in [paid, change] {
            assert!(display
                .overview
                .to
                .iter()
                .any(|row| row.address == output.address && row.token == output.token));
        }
        assert_eq!(plain.detail.from[0].token, None);
        assert_eq!(plain.detail.to[0].token, None);

        let bytes = sign_psbt(&psbt).unwrap();
        let signed = deserialize(&bytes).unwrap();
        assert_eq!(signed.unsigned_tx, psbt.unsigned_tx);
        assert_own_signature(&signed, 0);
        assert!(
            crate::parse_psbt_hex_sign_status(&bytes)
                .unwrap()
                .is_completed
        );
        let display = crate::parse_psbt_extend(bytes, account_context(), Some(145)).unwrap();
        assert!(display.detail.from[0].wallet_signed);
        assert!(!display.detail.from[0].need_sign);
    }

    #[test]
    fn bch_sends_tokens_to_scripts() {
        for (script, address) in [
            (
                "a91476a04053bda0a88bda5177b86a15c3b29f55987387",
                "rpm2qsznhks23z7629mms6s4cwef74vcwv59yeyr7n",
            ),
            (
                P2SH32_SCRIPT,
                "r0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusumyj552d5",
            ),
        ] {
            let mut psbt = token_fixture("6101cc", "6001cd", "");
            psbt.unsigned_tx.output[0].script_pubkey = ScriptBuf::from_hex(script).unwrap();
            put_token(&mut psbt.unsigned_tx.output[0], "6001cd");
            let display = show(&psbt);
            assert_eq!(display.detail.to[0].address, address);
            assert_eq!(
                display.detail.to[0].token,
                Some(format!(
                    "NFT: immutable\nNFT commitment: cd\nToken ID: {}",
                    "bb".repeat(32)
                ))
            );
            assert_eq!(display.detail.to[1].token, None);
            assert_own_signature(&deserialize(&sign_psbt(&psbt).unwrap()).unwrap(), 0);
        }
    }

    #[test]
    fn bch_refuses_lost_invented_and_broken_tokens() {
        assert!(sign_psbt(&token_fixture("1064", "1032", "1032")).is_ok());
        assert_refused(&token_fixture("1064", "1032", "1031"), "burn");
        assert_refused(&token_fixture("1064", "1032", "1033"), "creates");
        assert_refused(&token_fixture("1064", "1032", ""), "burn");
        assert_refused(&token_fixture("1064", "1000", "1064"), "out of range");
        assert_refused(&token_fixture("1000", "1032", "1032"), "out of range");
    }

    #[test]
    fn bch_refuses_tokens_that_do_not_fit_on_the_page() {
        let mut psbt = token_fixture("1064", "1032", "1032");
        // Pays for the outputs that are added below.
        psbt.unsigned_tx.output[0].value -= bitcoin::Amount::from_sat(100_000);
        let add_output = |psbt: &mut Psbt| {
            psbt.unsigned_tx.output.push(TxOut {
                value: bitcoin::Amount::from_sat(1000),
                script_pubkey: fixture().unsigned_tx.output[0].script_pubkey.clone(),
            });
            psbt.outputs.push(Default::default());
        };
        while psbt.outputs.len() < 43 {
            add_output(&mut psbt);
        }
        assert_eq!(show(&psbt).detail.to.len(), 43);
        assert!(sign_psbt(&psbt).is_ok());
        add_output(&mut psbt);
        assert_refused(&psbt, "too many CashTokens");
    }

    #[test]
    fn bch_overview_keeps_equal_rows_with_tokens() {
        let pay_twice = |psbt: &mut Psbt| {
            let script = psbt.unsigned_tx.output[0].script_pubkey.clone();
            psbt.unsigned_tx.output[1].script_pubkey = script;
        };
        // Two times 50 tokens to one address: one row would hide 50 of them.
        let mut psbt = token_fixture("1064", "1032", "1032");
        pay_twice(&mut psbt);
        let display = show(&psbt);
        assert_eq!(display.overview.to.len(), 2);
        assert_eq!(display.overview.to[0], display.overview.to[1]);
        // The key data of this wallet does not make the second one its change.
        assert!(!psbt.outputs[1].bip32_derivation.is_empty());
        assert!(!display.detail.to[1].is_mine);
        let mut psbt = fixture();
        pay_twice(&mut psbt);
        assert_eq!(show(&psbt).overview.to.len(), 1);
    }

    #[test]
    fn bch_warns_of_a_large_fee_next_to_tokens() {
        let mut psbt = token_fixture("1064", "1032", "1032");
        assert!(!show(&psbt).overview.is_large_fee);
        psbt.unsigned_tx.output[0].value = bitcoin::Amount::from_sat(39_900_000);
        assert!(show(&psbt).overview.is_large_fee);
    }

    /// Two own coins, the first with tokens and signed with 0x41, the second
    /// without and signed with 0x61.
    fn two_types() -> Psbt {
        let mut psbt = token_fixture("1064", "1032", "1032");
        let mut input = fixture().inputs[0].clone();
        let mut txin = psbt.unsigned_tx.input[0].clone();
        txin.previous_output.txid = input.non_witness_utxo.as_ref().unwrap().compute_txid();
        input.sighash_type = Some(bitcoin::psbt::PsbtSighashType::from_u32(ALL_FORKID_UTXOS));
        psbt.unsigned_tx.input.push(txin);
        psbt.inputs.push(input);
        psbt
    }

    #[test]
    fn bch_signs_with_the_type_of_each_input() {
        let bytes = sign_psbt(&two_types()).unwrap();
        let signed = deserialize(&bytes).unwrap();
        for (index, hash_type) in [(0, 0x41), (1, 0x61)] {
            let input = &signed.inputs[index];
            assert_eq!(input.sighash_type.unwrap().to_u32(), hash_type);
            assert_own_signature(&signed, index);
            let (_, signature) = input.partial_sigs.first_key_value().unwrap();
            let mut wire = signature.signature.serialize_der().to_vec();
            wire.push(hash_type as u8);
            assert!(bytes.windows(wire.len()).any(|value| value == wire));
        }
        assert_eq!(
            crate::sign_psbt_extend(bytes.clone(), &seed(), fp(), Some(145)).unwrap(),
            bytes
        );
        let display = crate::parse_psbt_extend(bytes, account_context(), Some(145)).unwrap();
        assert!(display.detail.from.iter().all(|input| input.wallet_signed));
        assert_eq!(display.overview.sighash_type.as_deref(), Some("ALL"));
    }

    #[test]
    fn bch_signature_type_must_be_that_of_its_input() {
        let bytes = sign_psbt(&two_types()).unwrap();
        // The last byte of the signature says one type, the input the other.
        for hash_type in [0x41, 0x61] {
            let mut changed = bytes.clone();
            let position = changed
                .windows(7)
                .position(|field| field == [1, 3, 4, hash_type, 0, 0, 0])
                .unwrap();
            changed[position + 3] ^= ALL_FORKID as u8 ^ ALL_FORKID_UTXOS as u8;
            let error = deserialize(&changed).unwrap_err().to_string();
            assert!(error.contains("does not match its input"), "{error}");
        }
        // Both say the same type, but the signature was made for the other one.
        for (index, other) in [(0, ALL_FORKID_UTXOS), (1, ALL_FORKID)] {
            let mut changed = deserialize(&bytes).unwrap();
            changed.inputs[index].sighash_type =
                Some(bitcoin::psbt::PsbtSighashType::from_u32(other));
            let mut changed = changed.serialize();
            restore_signature_types(&mut changed).unwrap();
            let error = crate::sign_psbt_extend(changed, &seed(), fp(), Some(145)).unwrap_err();
            assert!(error.to_string().contains("invalid existing BCH signature"));
        }
    }

    #[test]
    fn bch_utxos_type_covers_the_other_coins() {
        let psbt = two_types();
        let utxos: Vec<TxOut> = prevouts(&psbt).unwrap().into_iter().cloned().collect();
        let hash = |utxos: &[TxOut], hash_type| {
            let utxos: Vec<&TxOut> = utxos.iter().collect();
            signature_hash(&psbt.unsigned_tx, 0, &utxos, hash_type).unwrap()
        };
        let mut other_amount = utxos.clone();
        other_amount[1].value = bitcoin::Amount::from_sat(1);
        let mut other_token = utxos.clone();
        put_token(&mut other_token[1], "1001");
        for changed in [other_amount, other_token] {
            assert_eq!(hash(&utxos, ALL_FORKID), hash(&changed, ALL_FORKID));
            assert_ne!(
                hash(&utxos, ALL_FORKID_UTXOS),
                hash(&changed, ALL_FORKID_UTXOS)
            );
        }
    }
}
