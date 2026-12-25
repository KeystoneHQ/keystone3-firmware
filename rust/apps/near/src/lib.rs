#![no_std]

#[allow(unused_imports)] //stupid compiler
#[macro_use]
extern crate alloc;

#[cfg(test)]
#[macro_use]
extern crate std;

use crate::errors::{NearError, Result};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use bitcoin::base58;

use cryptoxide::hashing::sha256;

mod account_id;
mod crypto;
pub mod errors;
pub mod parser;
mod primitives_core;

pub const NEAR_COIN_TYPE: u32 = 397;

pub fn sign(message: &Vec<u8>, hd_path: &String, seed: &[u8]) -> Result<[u8; 64]> {
    let message = sha256(message);
    keystore::algorithms::ed25519::slip10_ed25519::sign_message_by_seed(seed, hd_path, &message)
        .map_err(|e| NearError::KeystoreError(format!("sign failed {:?}", e.to_string())))
}

pub fn parse(data: &Vec<u8>) -> Result<parser::structs::ParsedNearTx> {
    parser::structs::ParsedNearTx::build(data)
}

pub fn parse_for_display(data: &Vec<u8>) -> parser::structs::ParsedNearTx {
    match parse(data) {
        Ok(parsed) => parsed,
        Err(_) => parser::structs::ParsedNearTx::hash_fallback(data),
    }
}

pub fn derive_public_key(seed: &[u8], hd_path: &String) -> Result<[u8; 32]> {
    keystore::algorithms::ed25519::slip10_ed25519::get_public_key_by_seed(seed, hd_path)
        .map_err(|e| NearError::KeystoreError(format!("derive failed {:?}", e.to_string())))
}

fn decode_public_key(pub_key: &str) -> Result<[u8; 32]> {
    let bytes = hex::decode(pub_key).map_err(|_| {
        NearError::ParseTxError("public key must be 32-byte hex".to_string())
    })?;
    bytes.try_into().map_err(|_| {
        NearError::ParseTxError("public key must be 32 bytes".to_string())
    })
}

pub fn generate_address(pub_key: &str) -> Result<String> {
    let bytes = decode_public_key(pub_key)?;
    Ok(hex::encode(bytes))
}

pub fn format_public_key(pub_key: &str) -> Result<String> {
    let bytes = decode_public_key(pub_key)?;
    Ok(format!("ed25519:{}", base58::encode(&bytes)))
}

pub fn account_path(account: u32) -> String {
    format!("m/44'/{}'/{}'", NEAR_COIN_TYPE, account)
}

#[cfg(test)]
mod tests {
    use super::*;

    use hex::ToHex;
    use ur_registry::near::near_sign_request::NearSignRequest;
    #[test]
    fn test_near_sign() {
        let hd_path = "m/44'/397'/0'".to_string();
        let cbor_str="a301d82550ed2ab5bb9cc24571b7dcbec9e5bc7b79028159016040000000333138323466626632343335666231656361346466633339373734313833636232356631336231303335326435643533323736313662353963333565616539660031824fbf2435fb1eca4dfc39774183cb25f13b10352d5d5327616b59c35eae9f442d16f48e3f00003c000000613062383639393163363231386233366331643139643461326539656230636533363036656234382e666163746f72792e6272696467652e6e6561728db41252bff5ecc0b28f55fc078d1b2de23990f728fc762502688d340bb42c9301000000020b00000066745f7472616e73666572630000007b22616d6f756e74223a223232303030222c2272656365697665725f6964223a2230346361353938333132633631656464646165656531333035333938303366323931313464363534353537643330333066313561623533316335653730613264227d00e057eb481b00000100000000000000000000000000000003d90130a20186182cf519018df500f5021a707eed6c";
        let near_sign_request = NearSignRequest::try_from(hex::decode(cbor_str).unwrap()).unwrap();
        let seed = hex::decode("5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4").unwrap();
        let sign_data = near_sign_request.get_sign_data();
        let signature = sign(&sign_data[0], &hd_path, seed.as_slice()).unwrap();
        assert_eq!("e93a63ffb66009874463fabec3d0097e2480a0dccecfb8d5ce1da34c45df28f7af9eced2bc731baa2ffdad44dd3ca2c80cec9c7b69b72991ebf08a790c378a0e", signature.encode_hex::<String>());
    }

    #[test]
    fn test_slip10_derivation_and_address_formats() {
        let seed = hex::decode("5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4").unwrap();
        let path0 = account_path(0);
        let path1 = account_path(1);
        assert_eq!("m/44'/397'/0'", path0);
        assert_eq!("m/44'/397'/1'", path1);

        let pubkey0 = derive_public_key(seed.as_slice(), &path0).unwrap();
        let pubkey1 = derive_public_key(seed.as_slice(), &path1).unwrap();
        assert_ne!(pubkey0, pubkey1);

        let pubkey_hex = hex::encode(pubkey0);
        let implicit = generate_address(&pubkey_hex).unwrap();
        assert_eq!(64, implicit.len());
        assert_eq!(pubkey_hex, implicit);
        assert_eq!(implicit, implicit.to_lowercase());

        let formatted = format_public_key(&pubkey_hex).unwrap();
        assert!(formatted.starts_with("ed25519:"));
        let decoded = bitcoin::base58::decode(formatted.trim_start_matches("ed25519:")).unwrap();
        assert_eq!(pubkey0.to_vec(), decoded);
    }

    #[test]
    fn test_ed25519_signature_verification() {
        let seed = hex::decode("5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4").unwrap();
        let hd_path = account_path(0);
        let payload = b"near-clear-sign-payload".to_vec();
        let signature = sign(&payload, &hd_path, seed.as_slice()).unwrap();
        let pubkey = derive_public_key(seed.as_slice(), &hd_path).unwrap();
        let digest = sha256(&payload);
        assert!(cryptoxide::ed25519::verify(&digest, &pubkey, &signature));
        let mut tampered = signature;
        tampered[0] ^= 0x01;
        assert!(!cryptoxide::ed25519::verify(&digest, &pubkey, &tampered));
    }

    #[test]
    fn test_unknown_payload_falls_back_to_hash() {
        let payload = b"not-a-borsh-near-transaction".to_vec();
        let parsed = parse_for_display(&payload);
        match parsed.overview {
            parser::overview::NearTxOverview::HashFallback(overview) => {
                assert_eq!(hex::encode(sha256(&payload)), overview.raw_hash);
            }
            _ => panic!("expected hash fallback"),
        }
    }
}
