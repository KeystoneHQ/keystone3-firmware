use super::*;
use alloc::vec::Vec;
use ur_registry::crypto_key_path::CryptoKeyPath;

const FINGERPRINT: [u8; 4] = [0x73, 0xc5, 0xda, 0x0a];
const PUBLIC_KEY: &str = "7952e94118f34607c75e23258dd9220d66ccac5a3ee074125c25068e8107bfbf";
const ADDRESS: &str = "UQAzWZa6nM5mJev91wGc7VCSfBoIsYRqKJpV78N8Add9-RKY";
const ACCOUNT_ID: &str = "335996ba9cce6625ebfdd7019ced50927c1a08b1846a289a55efc37c01d77df9";

fn seed() -> Vec<u8> {
    hex::decode("5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4").unwrap()
}

fn request(kind: DataType, serial: Vec<u8>) -> TonSignRequest {
    TonSignRequest::new(
        None,
        serial,
        kind,
        None,
        alloc::format!("0:{ACCOUNT_ID}"),
        None,
    )
}

fn proof_bytes() -> Vec<u8> {
    let mut bytes = b"ton-proof-item-v2/".to_vec();
    bytes.extend(0i32.to_be_bytes());
    bytes.extend(hex::decode(ACCOUNT_ID).unwrap());
    bytes.extend(7u32.to_le_bytes());
    bytes.extend(b"example");
    bytes.extend(1893456000u64.to_le_bytes());
    bytes.extend(b"connect");
    bytes
}

#[test]
fn transaction_signatures_match_the_reviewed_account_with_or_without_a_path() {
    let body = hex::decode("b5ee9c7241010401009b00021e29a9a31770dbd8800000000100030001020068620019accb5d4e673312f5feeb80ce76a8493e0d0458c235144d2af7e1be00ebbefca02faf080000000000000000000000000000016862006a937384a7ef578d0fedb136ef73766f4ed5912676007b456a0e8459426d854c207735940000000000000000000000000001030032000000006d756c7469206d6573736167652066697874757265f2f34087").unwrap();
    let review = app_ton::transaction::parse_transaction(&body).unwrap();
    let mut tx = request(DataType::Transaction, body);
    let pk = hex::decode(PUBLIC_KEY).unwrap().try_into().unwrap();
    for path in [
        None,
        Some(CryptoKeyPath::from_path(TON_ACCOUNT_PATH.into(), Some(FINGERPRINT)).unwrap()),
    ] {
        tx.set_derivation_path(path);
        check_path(&tx, &FINGERPRINT).unwrap();
        let from = verified_address(&tx, pk).unwrap();
        assert_eq!(from, ADDRESS);
        let sig = sign_reviewed(
            &tx,
            &seed(),
            DataType::Transaction,
            &from,
            &review.signing_hash,
        )
        .unwrap();
        assert!(cryptoxide::ed25519::verify(&review.signing_hash, &pk, &sig));
    }
}

#[test]
fn proof_signature_matches_the_review_and_rejects_account_or_content_changes() {
    let bytes = proof_bytes();
    let proof = account_proof(&bytes, ADDRESS).unwrap();
    let hash: [u8; 32] = Sha256::digest(&bytes).into();
    let mut tx = request(DataType::SignProof, bytes.clone());
    let pk = hex::decode(PUBLIC_KEY).unwrap().try_into().unwrap();
    let sign = |tx: &TonSignRequest, address: &str| {
        sign_reviewed(tx, &seed(), DataType::SignProof, address, &hash)
    };
    let sig = sign(&tx, &proof.address).unwrap();
    let digest = Sha256::new()
        .chain_update(b"\xff\xffton-connect")
        .chain_update(hash)
        .finalize();
    assert!(cryptoxide::ed25519::verify(&digest, &pk, &sig));

    let other_key =
        ed25519::slip10_ed25519::get_public_key_by_seed(&seed(), &"44'/607'/1'".into()).unwrap();
    let other_address = app_ton::ton_public_key_to_address(other_key.to_vec()).unwrap();
    assert!(sign(&tx, &other_address).is_err());
    assert!(account_proof(&bytes, &other_address).is_err());
    tx.set_address(other_address);
    assert!(sign(&tx, ADDRESS).is_err());
    tx.set_address(ADDRESS.into());
    tx.set_sign_data([bytes.as_slice(), b"2"].concat());
    assert!(sign(&tx, ADDRESS).is_err());
    tx.set_data_type(DataType::Transaction);
    assert!(sign(&tx, ADDRESS).is_err());
}

#[test]
fn review_and_signing_reject_unsupported_paths_and_conflicting_fingerprints() {
    let bytes = proof_bytes();
    let hash = Sha256::digest(&bytes).into();
    let mut tx = request(DataType::SignProof, bytes);
    for (path, fp) in [
        ("44'/607'/1'", FINGERPRINT),
        ("44'/607'/0", FINGERPRINT),
        ("44'/60'/0'", FINGERPRINT),
        (TON_ACCOUNT_PATH, [0; 4]),
    ] {
        tx.set_derivation_path(Some(
            CryptoKeyPath::from_path(path.into(), Some(fp)).unwrap(),
        ));
        assert!(check_path(&tx, &FINGERPRINT).is_err());
        assert!(sign_reviewed(&tx, &seed(), DataType::SignProof, ADDRESS, &hash).is_err());
    }
}

#[test]
fn proof_requires_the_exact_prefix_workchain_and_complete_domain_and_timestamp() {
    let mut bytes = proof_bytes();
    bytes[0] = b'T';
    assert!(account_proof(&bytes, ADDRESS).is_err());
    let mut bytes = proof_bytes();
    let offset = b"ton-proof-item-v2/".len();
    bytes[offset..offset + 4].copy_from_slice(&256i32.to_be_bytes());
    assert!(account_proof(&bytes, ADDRESS).is_err());
    let bytes = proof_bytes();
    let timestamp_end = offset + 40 + 7 + 8;
    for end in offset + 40..timestamp_end {
        assert!(account_proof(&bytes[..end], ADDRESS).is_err());
    }
}
