#![no_std]
#[allow(unused_imports)]
#[macro_use]
extern crate alloc;
extern crate core;
#[cfg(test)]
#[macro_use]
extern crate std;

use crate::{
    errors::{Result, SuiError},
    types::intent::IntentScope,
};
use alloc::{
    string::{String, ToString},
    vec::Vec,
};
use bitcoin::bip32::{ChildNumber::Hardened, DerivationPath};
use blake2::{
    digest::{Update, VariableOutput},
    Blake2bVar,
};
use core::str::FromStr;
use serde_derive::{Deserialize, Serialize};
use sui_transaction_types_core::TransactionData;
use types::{
    intent::{IntentMessage, PersonalMessage},
    msg::PersonalMessageUtf8,
};

pub mod errors;
pub mod types;

#[derive(Debug, Serialize, Deserialize)]
pub enum Intent<T = types::transaction::SuiTransactionData> {
    TransactionData(IntentMessage<T>),
    TransactionEffects(IntentMessage<T>),
    PersonalMessage(IntentMessage<PersonalMessageUtf8>),
}

pub fn generate_address(pub_key: &str) -> Result<String> {
    let mut hasher = Blake2bVar::new(32)
        .map_err(|e| SuiError::InvalidData(format!("blake2b new failed: {e}")))?;
    let mut buf: Vec<u8> = hex::decode(pub_key)?;
    let buf_len = buf.len();
    if buf_len != 32 {
        return Err(SuiError::InvalidData(format!(
            "invalid public key length: {buf_len}"
        )));
    }
    // insert flag, ed25519 is 0, secp256k1 is 1, secp256r1 is 2, multi sign is 3.
    buf.insert(0, 0);
    hasher.update(&buf);
    let mut addr = [0u8; 32];
    hasher
        .finalize_variable(&mut addr)
        .map_err(|e| SuiError::InvalidData(format!("blake2b finalize failed: {e}")))?;
    Ok(format!("0x{}", hex::encode(addr)))
}

pub fn parse_intent(intent: &[u8]) -> Result<Intent> {
    decode_intent(intent)
}

pub type IotaIntent = Intent<TransactionData>;

pub fn parse_iota_intent(intent: &[u8]) -> Result<IotaIntent> {
    decode_intent(intent)
}

fn decode_intent<T: serde::de::DeserializeOwned>(intent: &[u8]) -> Result<Intent<T>> {
    if intent.is_empty() {
        return Err(SuiError::InvalidData("intent is empty".to_string()));
    }
    match IntentScope::try_from(intent[0])? {
        IntentScope::TransactionData | IntentScope::TransactionEffects => {
            let tx: IntentMessage<T> = bcs::from_bytes(intent).map_err(SuiError::from)?;
            Ok(Intent::TransactionData(tx))
        }
        IntentScope::PersonalMessage => {
            let msg: IntentMessage<PersonalMessage> = match bcs::from_bytes(intent) {
                Ok(msg) => msg,
                Err(_) => {
                    if intent.len() < 4 {
                        return Err(SuiError::InvalidData("message too short".to_string()));
                    }
                    let intent_bytes = &intent[..3];
                    IntentMessage::<PersonalMessage>::new(
                        types::intent::Intent::from_str(&hex::encode(intent_bytes))?,
                        PersonalMessage {
                            message: intent[3..].to_vec(),
                        },
                    )
                }
            };
            let m = match decode_utf8(&msg.value.message) {
                Ok(m) => m,
                Err(_) => serde_json::to_string(&msg.value.message)?,
            };
            Ok(Intent::PersonalMessage(IntentMessage::<
                PersonalMessageUtf8,
            > {
                intent: msg.intent,
                value: PersonalMessageUtf8 { message: m },
            }))
        }
        _ => Err(SuiError::InvalidData("unsupported intent".to_string())),
    }
}

pub fn decode_utf8(msg: &[u8]) -> Result<String> {
    match String::from_utf8(msg.to_vec()) {
        Ok(utf8_msg) => {
            if app_utils::is_cjk(&utf8_msg) {
                Err(errors::SuiError::InvalidData("contains CJK".to_string()))
            } else {
                Ok(utf8_msg)
            }
        }
        Err(e) => Err(errors::SuiError::InvalidData(e.to_string())),
    }
}

pub fn sign_intent(seed: &[u8], path: &String, intent: &[u8]) -> Result<[u8; 64]> {
    let mut hasher = Blake2bVar::new(32)
        .map_err(|e| SuiError::InvalidData(format!("blake2b new failed: {e}")))?;
    hasher.update(intent);
    let mut hash = [0u8; 32];
    hasher
        .finalize_variable(&mut hash)
        .map_err(|e| SuiError::InvalidData(format!("blake2b finalize failed: {e}")))?;
    let sig =
        keystore::algorithms::ed25519::slip10_ed25519::sign_message_by_seed(seed, path, &hash)
            .map_err(|e| errors::SuiError::SignFailure(e.to_string()))?;
    Ok(sig)
}

#[derive(Clone, Copy)]
pub enum HashSigningChain {
    Sui,
    Iota,
}

impl HashSigningChain {
    pub fn validate_path(self, path: &String) -> Result<()> {
        let path = DerivationPath::from_str(&app_utils::normalize_path(path))
            .map_err(|e| SuiError::InvalidData(e.to_string()))?;
        match (self, path.as_ref()) {
            (
                Self::Sui,
                [Hardened { index: 44 }, Hardened { index: 784 }, Hardened { .. }, Hardened { .. }, Hardened { .. }],
            ) => Ok(()),
            (
                Self::Iota,
                [Hardened { index: 44 }, Hardened { index: 4218 }, Hardened { index: 0..=9 }, Hardened { index: 0 }, Hardened { index: 0 }],
            ) => Ok(()),
            _ => Err(SuiError::InvalidData(
                "Unsupported signing path".to_string(),
            )),
        }
    }

    pub fn sign_digest(self, seed: &[u8], path: &String, digest: &[u8; 32]) -> Result<[u8; 64]> {
        self.validate_path(path)?;
        keystore::algorithms::ed25519::slip10_ed25519::sign_message_by_seed(seed, path, digest)
            .map_err(|e| SuiError::SignFailure(e.to_string()))
    }
}

pub fn sign_hash(seed: &[u8], path: &String, hash: &[u8]) -> Result<[u8; 64]> {
    let digest = hash
        .try_into()
        .map_err(|_| SuiError::InvalidData("Expected a 32-byte digest".to_string()))?;
    HashSigningChain::Sui.sign_digest(seed, path, digest)
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString;

    use core::str::FromStr;
    use serde_json::json;

    use super::*;

    #[test]
    fn test_generate_address() {
        let pub_key = "edbe1b9b3b040ff88fbfa4ccda6f5f8d404ae7ffe35f9b220dec08679d5c336f";
        let address = generate_address(pub_key).unwrap();
        assert_eq!(
            "0x504886c9ec43bff70af37f55865094cc3a799cb54479f252d30cd3717f15ecdc",
            address
        );
    }

    #[test]
    fn test_parse_tx_transfer_objects() {
        let bytes = hex::decode("000000000002002086ac6179ca6ad9a7b1ccb47202d06ae09a131e66309944922af9c73d3c203b660100d833a8eabc697a0b2e23740aca7be9b0b9e1560a39d2f390cf2534e94429f91ced0c00000000000020190ca0d64215ac63f50dbffa47563404182304e0c10ea30b5e4d671b7173a34c0101010101000100000e4d9313fb5b3f166bb6f2aea587edbe21fb1c094472ccd002f34b9d0633c71901280f4809b93ed87cc06f3397cd42a800a1034316e80d05443bce08e810817a96f50c0000000000002051c8eb5d437fb66c8d296e1cdf446c91be29fbc89f8430a2407acb0179a503880e4d9313fb5b3f166bb6f2aea587edbe21fb1c094472ccd002f34b9d0633c719e803000000000000d00700000000000000").unwrap();

        let intent = parse_intent(&bytes);
        assert_eq!(json!(intent.unwrap()).to_string(), "{\"TransactionData\":{\"intent\":{\"app_id\":\"Sui\",\"scope\":\"TransactionData\",\"version\":\"V0\"},\"value\":{\"V1\":{\"expiration\":\"None\",\"gas_data\":{\"budget\":2000,\"owner\":\"0x0e4d9313fb5b3f166bb6f2aea587edbe21fb1c094472ccd002f34b9d0633c719\",\"payment\":[[\"0x280f4809b93ed87cc06f3397cd42a800a1034316e80d05443bce08e810817a96\",3317,\"6WFidAcGkUzUEPvSChbMXg9AZUHj3gzJL4U7HkxJA43H\"]],\"price\":1000},\"kind\":{\"ProgrammableTransaction\":{\"commands\":[{\"TransferObjects\":[[{\"Input\":1}],{\"Input\":0}]}],\"inputs\":[{\"Pure\":[134,172,97,121,202,106,217,167,177,204,180,114,2,208,106,224,154,19,30,102,48,153,68,146,42,249,199,61,60,32,59,102]},{\"Object\":{\"ImmOrOwnedObject\":[\"0xd833a8eabc697a0b2e23740aca7be9b0b9e1560a39d2f390cf2534e94429f91c\",3309,\"2gnMwEZqfMY1Q2Ree5iW3cAt7rhauevfBDY74SH3Ef1D\"]}}]}},\"sender\":\"0x0e4d9313fb5b3f166bb6f2aea587edbe21fb1c094472ccd002f34b9d0633c719\"}}}}");
    }

    #[test]
    fn test_parse_tx_move_call() {
        let bytes = hex::decode("0000000000020100d833a8eabc697a0b2e23740aca7be9b0b9e1560a39d2f390cf2534e94429f91ced0c00000000000020190ca0d64215ac63f50dbffa47563404182304e0c10ea30b5e4d671b7173a34c00090140420f000000000001000000000000000000000000000000000000000000000000000000000000000002037061790973706c69745f76656301070000000000000000000000000000000000000000000000000000000000000002037375690353554900020100000101000e4d9313fb5b3f166bb6f2aea587edbe21fb1c094472ccd002f34b9d0633c71901280f4809b93ed87cc06f3397cd42a800a1034316e80d05443bce08e810817a96f50c0000000000002051c8eb5d437fb66c8d296e1cdf446c91be29fbc89f8430a2407acb0179a503880e4d9313fb5b3f166bb6f2aea587edbe21fb1c094472ccd002f34b9d0633c719e803000000000000e80300000000000000").unwrap();

        let intent = parse_intent(&bytes);
        assert_eq!(json!(intent.unwrap()).to_string(), "{\"TransactionData\":{\"intent\":{\"app_id\":\"Sui\",\"scope\":\"TransactionData\",\"version\":\"V0\"},\"value\":{\"V1\":{\"expiration\":\"None\",\"gas_data\":{\"budget\":1000,\"owner\":\"0x0e4d9313fb5b3f166bb6f2aea587edbe21fb1c094472ccd002f34b9d0633c719\",\"payment\":[[\"0x280f4809b93ed87cc06f3397cd42a800a1034316e80d05443bce08e810817a96\",3317,\"6WFidAcGkUzUEPvSChbMXg9AZUHj3gzJL4U7HkxJA43H\"]],\"price\":1000},\"kind\":{\"ProgrammableTransaction\":{\"commands\":[{\"MoveCall\":{\"arguments\":[{\"Input\":0},{\"Input\":1}],\"function\":\"split_vec\",\"module\":\"pay\",\"package\":\"0x0000000000000000000000000000000000000000000000000000000000000002\",\"type_arguments\":[{\"struct\":{\"address\":\"0x0000000000000000000000000000000000000000000000000000000000000002\",\"module\":\"sui\",\"name\":\"SUI\",\"type_args\":[]}}]}}],\"inputs\":[{\"Object\":{\"ImmOrOwnedObject\":[\"0xd833a8eabc697a0b2e23740aca7be9b0b9e1560a39d2f390cf2534e94429f91c\",3309,\"2gnMwEZqfMY1Q2Ree5iW3cAt7rhauevfBDY74SH3Ef1D\"]}},{\"Pure\":[1,64,66,15,0,0,0,0,0]}]}},\"sender\":\"0x0e4d9313fb5b3f166bb6f2aea587edbe21fb1c094472ccd002f34b9d0633c719\"}}}}");
    }

    #[test]
    fn test_parse_tx_split_coins() {
        let bytes = hex::decode("00000000000200201ff915a5e9e32fdbe0135535b6c69a00a9809aaf7f7c0275d3239ca79db20d6400081027000000000000020200010101000101020000010000ebe623e33b7307f1350f8934beb3fb16baef0fc1b3f1b92868eec3944093886901a2e3e42930675d9571a467eb5d4b22553c93ccb84e9097972e02c490b4e7a22ab73200000000000020176c4727433105da34209f04ac3f22e192a2573d7948cb2fabde7d13a7f4f149ebe623e33b7307f1350f8934beb3fb16baef0fc1b3f1b92868eec39440938869e803000000000000640000000000000000").unwrap();

        let intent = parse_intent(&bytes);
        assert_eq!(json!(intent.unwrap()).to_string(), "{\"TransactionData\":{\"intent\":{\"app_id\":\"Sui\",\"scope\":\"TransactionData\",\"version\":\"V0\"},\"value\":{\"V1\":{\"expiration\":\"None\",\"gas_data\":{\"budget\":100,\"owner\":\"0xebe623e33b7307f1350f8934beb3fb16baef0fc1b3f1b92868eec39440938869\",\"payment\":[[\"0xa2e3e42930675d9571a467eb5d4b22553c93ccb84e9097972e02c490b4e7a22a\",12983,\"2aS93HVFS54TNKfAFunntFgoRMbMCzp1bDfqSTRPRYpg\"]],\"price\":1000},\"kind\":{\"ProgrammableTransaction\":{\"commands\":[{\"SplitCoins\":[\"GasCoin\",[{\"Input\":1}]]},{\"TransferObjects\":[[{\"Result\":0}],{\"Input\":0}]}],\"inputs\":[{\"Pure\":[31,249,21,165,233,227,47,219,224,19,85,53,182,198,154,0,169,128,154,175,127,124,2,117,211,35,156,167,157,178,13,100]},{\"Pure\":[16,39,0,0,0,0,0,0]}]}},\"sender\":\"0xebe623e33b7307f1350f8934beb3fb16baef0fc1b3f1b92868eec39440938869\"}}}}");
    }

    #[test]
    fn test_parse_tx_valid_during() {
        let bytes = hex::decode("00000000000100203834b40abc2ec8d6822a7bcc1bba08c9a05f071a80603a1dde978c2aeafe2dad010101000100002bfcba587d296b747dca3e7e42a2ed6686cfe435b4e399bc2f4b96eb8b1c78ba028c6b3ae412eaae7326b259f1a2b53b6def4d3316a4381ccbfa47c5ff21f801a0f1c188230000000020c0d2ab0e7c117370305783826bbdd4460e47268cf9f48fadb4e6bcb26f5b28b7328d5e9ff8ebad9574f6aa65aa6e60a469efd2c8bc0525e1f272418a164bb836f2c188230000000020ff4799b923f01f5fa1a2add3827e72df9b02cff1344881f4a1de90437a6895d12bfcba587d296b747dca3e7e42a2ed6686cfe435b4e399bc2f4b96eb8b1c78ba2d02000000000000f0122000000000000201420400000000000001430400000000000000002035834a8ac17ca48fb14ac8f99c17c98747e95dd07294ae41a46b382246a4499bc520ad24").unwrap();

        let intent = parse_intent(&bytes).unwrap();
        match &intent {
            Intent::TransactionData(msg) => {
                let json_str = serde_json::to_string(&msg.value).unwrap();
                assert!(json_str.contains("ValidDuring"));
                assert!(json_str.contains("ProgrammableTransaction"));
            }
            _ => panic!("expected TransactionData"),
        }
    }

    #[test]
    fn test_parse_msg() {
        let bytes = hex::decode("0300000a48656c6c6f2c20537569").unwrap();

        let intent = parse_intent(&bytes);
        assert_eq!(json!(intent.unwrap()).to_string(), "{\"PersonalMessage\":{\"intent\":{\"app_id\":\"Sui\",\"scope\":\"PersonalMessage\",\"version\":\"V0\"},\"value\":{\"message\":\"Hello, Sui\"}}}");
    }

    #[test]
    fn test_parse_msg_not_bcs() {
        let bytes = hex::decode("030000506C656173652C20766572696679206F776E657273686970206279207369676E696E672074686973206D6573736167652E").unwrap();

        let intent = parse_intent(&bytes);
        assert_eq!(json!(intent.unwrap()).to_string(), "{\"PersonalMessage\":{\"intent\":{\"app_id\":\"Sui\",\"scope\":\"PersonalMessage\",\"version\":\"V0\"},\"value\":{\"message\":\"Please, verify ownership by signing this message.\"}}}");
    }

    #[test]
    fn test_decode_utf8() {
        let bytes = hex::decode("48656c6c6f2c20537569").unwrap();

        let msg_str = decode_utf8(&bytes);
        assert_eq!(msg_str.unwrap(), "Hello, Sui");
    }

    #[test]
    fn test_decode_utf8_cjk_rejected() {
        // "你好，Sui" in UTF-8
        let bytes = "e4bda0e5a5bdefbc8cs7569".replace('s', "");
        let bytes = hex::decode(bytes + "2c20537569").unwrap();

        let msg_str = decode_utf8(&bytes);
        assert!(msg_str.is_err());
    }

    #[test]
    fn test_decode_utf8_allows_emoji() {
        // "Hello, 😀" in UTF-8, not CJK
        let bytes = hex::decode("48656c6c6f2c20f09f9880").unwrap();
        let msg_str = decode_utf8(&bytes);
        assert_eq!(msg_str.unwrap(), "Hello, 😀");
    }

    #[test]
    fn test_personal_message_bcs_roundtrip_and_parse() {
        // Build a proper BCS-encoded IntentMessage<PersonalMessage>
        let intent = types::intent::Intent::sui_app(IntentScope::PersonalMessage);
        let original = IntentMessage::<PersonalMessage> {
            intent,
            value: PersonalMessage {
                message: b"Hello via BCS".to_vec(),
            },
        };
        let bytes = bcs::to_bytes(&original).unwrap();
        // Ensure parse_intent recognizes it and preserves message
        let parsed = parse_intent(&bytes).unwrap();
        match parsed {
            Intent::PersonalMessage(m) => {
                assert_eq!(m.intent.app_id as u8, 0);
                assert!(matches!(m.intent.scope, IntentScope::PersonalMessage));
                assert_eq!(m.value.message, "Hello via BCS");
            }
            _ => panic!("unexpected variant"),
        }
    }

    #[test]
    fn test_sign() {
        let seed = hex::decode("a33b2bdc2dc3c53d24081e5ed2273e6e8e0e43f8b26c746fbd1db2b8f1d4d8faa033545d3ec9303d36e743a4574b80b124353d380535532bb69455dc0ee442c4").unwrap();
        let hd_path = "m/44'/784'/0'/0'/0'".to_string();
        let msg =  hex::decode("00000000000200201ff915a5e9e32fdbe0135535b6c69a00a9809aaf7f7c0275d3239ca79db20d6400081027000000000000020200010101000101020000010000ebe623e33b7307f1350f8934beb3fb16baef0fc1b3f1b92868eec3944093886901a2e3e42930675d9571a467eb5d4b22553c93ccb84e9097972e02c490b4e7a22ab73200000000000020176c4727433105da34209f04ac3f22e192a2573d7948cb2fabde7d13a7f4f149ebe623e33b7307f1350f8934beb3fb16baef0fc1b3f1b92868eec39440938869e803000000000000640000000000000000").unwrap();
        let signature = sign_intent(&seed, &hd_path, &msg).unwrap();
        let expected_signature = hex::decode("f4b79835417490958c72492723409289b444f3af18274ba484a9eeaca9e760520e453776e5975df058b537476932a45239685f694fc6362fe5af6ba714da6505").unwrap();
        assert_eq!(expected_signature, signature);
    }

    #[test]
    fn test_sign_message_hash() {
        let seed = hex::decode("a33b2bdc2dc3c53d24081e5ed2273e6e8e0e43f8b26c746fbd1db2b8f1d4d8faa033545d3ec9303d36e743a4574b80b124353d380535532bb69455dc0ee442c4").unwrap();
        let hd_path = "m/44'/784'/0'/0'/0'".to_string();
        let msg =  hex::decode("00000000000200201ff915a5e9e32fdbe0135535b6c69a00a9809aaf7f7c0275d3239ca79db20d6400081027000000000000020200010101000101020000010000ebe623e33b7307f1350f8934beb3fb16baef0fc1b3f1b92868eec3944093886901a2e3e42930675d9571a467eb5d4b22553c93ccb84e9097972e02c490b4e7a22ab73200000000000020176c4727433105da34209f04ac3f22e192a2573d7948cb2fabde7d13a7f4f149ebe623e33b7307f1350f8934beb3fb16baef0fc1b3f1b92868eec39440938869e803000000000000640000000000000000").unwrap();
        // msg_hash = blake2b(msg_bytes)
        let mut hasher = Blake2bVar::new(32).unwrap();
        hasher.update(&msg);
        let mut hash = [0u8; 32];
        hasher.finalize_variable(&mut hash).unwrap();
        let signature = sign_hash(&seed, &hd_path, &hash).unwrap();
        let expected_signature = hex::decode("f4b79835417490958c72492723409289b444f3af18274ba484a9eeaca9e760520e453776e5975df058b537476932a45239685f694fc6362fe5af6ba714da6505").unwrap();
        assert_eq!(expected_signature, signature);
    }

    #[test]
    fn hash_signing_checks_digest_and_chain_path() {
        let seed = hex::decode("5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4").unwrap();
        let sui = "m/44'/784'/1'/0'/0'".to_string();
        let iota = "m/44'/4218'/1'/0'/0'".to_string();
        for size in [0, 31, 33] {
            assert!(sign_hash(&seed, &sui, &vec![0xaa; size]).is_err());
        }
        for path in [
            &iota[..],
            "m/44'/784'/1'/0/0'",
            "m/44'/784'/1'",
            "m/44'/784'/1'/0'/0'/0'",
        ] {
            assert!(sign_hash(&seed, &path.to_string(), &[0xaa; 32]).is_err());
        }
        assert!(sign_hash(&seed, &sui, &[0xaa; 32]).is_ok());
        assert!(HashSigningChain::Iota
            .sign_digest(&seed, &iota, &[0xaa; 32])
            .is_ok());
        assert!(HashSigningChain::Iota
            .sign_digest(&seed, &sui, &[0xaa; 32])
            .is_err());
    }

    #[test]
    fn test_generate_address_invalid_length() {
        let pub_key = "invalid";
        let result = generate_address(pub_key);
        assert!(result.is_err());
    }

    #[test]
    fn test_generate_address_wrong_length() {
        // 62 hex chars -> 31 bytes (wrong length)
        let pub_key = "edbe1b9b3b040ff88fbfa4ccda6f5f8d404ae7ffe35f9b220dec08679d5c33";
        let result = generate_address(pub_key);
        assert!(result.is_err());
    }

    #[test]
    fn test_generate_address_non_hex_prefix() {
        // leading 0x should fail hex decoding
        let pub_key = "0xedbe1b9b3b040ff88fbfa4ccda6f5f8d404ae7ffe35f9b220dec08679d5c336f";
        let result = generate_address(pub_key);
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_intent_empty() {
        let result = parse_intent(&[]);
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_intent_invalid_scope() {
        let bytes = hex::decode("ff000000").unwrap();
        let result = parse_intent(&bytes);
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_msg_too_short() {
        // PersonalMessage scope (0x03) but total length < 4 should error in fallback path
        let bytes = hex::decode("03").unwrap();
        let result = parse_intent(&bytes);
        assert!(result.is_err());
        let bytes = hex::decode("0300").unwrap();
        let result = parse_intent(&bytes);
        assert!(result.is_err());
        let bytes = hex::decode("030000").unwrap();
        let result = parse_intent(&bytes);
        assert!(result.is_err());
    }

    #[test]
    fn test_intent_constructors() {
        let itx = types::intent::Intent::sui_transaction();
        assert!(matches!(itx.scope, IntentScope::TransactionData));
        assert_eq!(itx.version as u8, 0);
        assert_eq!(itx.app_id as u8, 0);

        let intent_pm = types::intent::Intent::sui_app(IntentScope::PersonalMessage);
        assert!(matches!(intent_pm.scope, IntentScope::PersonalMessage));
        assert_eq!(intent_pm.version as u8, 0);
        assert_eq!(intent_pm.app_id as u8, 0);
    }

    #[test]
    fn test_intent_scope_try_from_values() {
        // Validate known discriminants 0..=6 map correctly
        for (val, expect) in [
            (0u8, IntentScope::TransactionData),
            (1, IntentScope::TransactionEffects),
            (2, IntentScope::CheckpointSummary),
            (3, IntentScope::PersonalMessage),
            (4, IntentScope::SenderSignedTransaction),
            (5, IntentScope::ProofOfPossession),
            (6, IntentScope::HeaderDigest),
        ] {
            let parsed = IntentScope::try_from(val).unwrap();
            assert!(core::mem::discriminant(&parsed) == core::mem::discriminant(&expect));
        }
        // Out-of-range should fail
        assert!(IntentScope::try_from(7u8).is_err());
        assert!(IntentScope::try_from(255u8).is_err());
    }

    #[test]
    fn test_intent_version_try_from_invalid() {
        // Only V0(0) is valid
        assert!(types::intent::IntentVersion::try_from(1u8).is_err());
        assert!(types::intent::IntentVersion::try_from(255u8).is_err());
    }

    #[test]
    fn test_intent_from_str_narwhal() {
        // scope=TransactionData(0), version=V0(0), app=Narwhal(1) => 000001
        let i = types::intent::Intent::from_str("000001").unwrap();
        assert_eq!(i.scope as u8, 0);
        assert_eq!(i.version as u8, 0);
        assert_eq!(i.app_id as u8, 1);
    }

    #[test]
    fn test_sign_intent_deterministic_and_path_isolation() {
        let seed = hex::decode("a33b2bdc2dc3c53d24081e5ed2273e6e8e0e43f8b26c746fbd1db2b8f1d4d8faa033545d3ec9303d36e743a4574b80b124353d380535532bb69455dc0ee442c4").unwrap();
        let path1 = "m/44'/784'/0'/0'/0'".to_string();
        let path2 = "m/44'/784'/0'/0'/1'".to_string();
        let msg = hex::decode("00000000000200201ff915a5e9e32fdbe0135535b6c69a00a9809aaf7f7c0275d3239ca79db20d6400081027000000000000020200010101000101020000010000ebe623e33b7307f1350f8934beb3fb16baef0fc1b3f1b92868eec3944093886901a2e3e42930675d9571a467eb5d4b22553c93ccb84e9097972e02c490b4e7a22ab73200000000000020176c4727433105da34209f04ac3f22e192a2573d7948cb2fabde7d13a7f4f149ebe623e33b7307f1350f8934beb3fb16baef0fc1b3f1b92868eec39440938869e803000000000000640000000000000000").unwrap();
        let sig1a = sign_intent(&seed, &path1, &msg).unwrap();
        let sig1b = sign_intent(&seed, &path1, &msg).unwrap();
        assert_eq!(sig1a, sig1b); // deterministic
        let sig2 = sign_intent(&seed, &path2, &msg).unwrap();
        assert_ne!(sig1a, sig2); // different path => different signature
    }

    #[test]
    fn test_utils_normalize_path_via_sui() {
        // Ensure utils behavior is reachable and correct via sui crate dependency
        let p = "44'/784'/0'".to_string();
        let normalized = app_utils::normalize_path(&p);
        assert_eq!(normalized, "m/44'/784'/0'");

        let p2 = "m/44'/784'/0'".to_string();
        let normalized2 = app_utils::normalize_path(&p2);
        assert_eq!(normalized2, p2);
    }
}
