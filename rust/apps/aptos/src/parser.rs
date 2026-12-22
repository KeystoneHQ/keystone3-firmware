use crate::aptos_type::RawTransaction;
use crate::errors::{self, AptosError, Result};
use alloc::format;
use alloc::string::{String, ToString};

use bcs;
use hex;
use serde_json::{json, Value};

pub struct Parser;

// prefix bytes is sha3_256("APTOS::RawTransaction")
const TX_PREFIX: [u8; 32] = [
    0xb5, 0xe9, 0x7d, 0xb0, 0x7f, 0xa0, 0xbd, 0x0e, 0x55, 0x98, 0xaa, 0x36, 0x43, 0xa9, 0xbc, 0x6f,
    0x66, 0x93, 0xbd, 0xdc, 0x1a, 0x9f, 0xec, 0x9e, 0x67, 0x4a, 0x46, 0x1e, 0xaa, 0x00, 0xb1, 0x93,
];

const TX_WITH_DATA_PREFIX: [u8; 32] = [
    0x5e, 0xfa, 0x3c, 0x4f, 0x02, 0xf8, 0x3a, 0x0f, 0x4b, 0x2d, 0x69, 0xfc, 0x95, 0xc6, 0x07, 0xcc,
    0x02, 0x82, 0x5c, 0xc4, 0xe7, 0xbe, 0x53, 0x6e, 0xf0, 0x99, 0x2d, 0xf0, 0x50, 0xd9, 0xe6, 0x7c,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AptosPayloadType {
    RawTransaction,
    RawTransactionWithData,
    Message,
}

pub fn classify_payload(data: &[u8]) -> AptosPayloadType {
    if data.starts_with(&TX_PREFIX) {
        AptosPayloadType::RawTransaction
    } else if data.starts_with(&TX_WITH_DATA_PREFIX) {
        AptosPayloadType::RawTransactionWithData
    } else {
        AptosPayloadType::Message
    }
}

pub fn decode_utf8(msg: &[u8]) -> Result<String> {
    match core::str::from_utf8(msg) {
        Ok(s) => {
            if app_utils::is_cjk(s) {
                Err(errors::AptosError::InvalidData(String::from(
                    "contains CJK",
                )))
            } else {
                Ok(s.to_string())
            }
        }
        Err(e) => Err(errors::AptosError::InvalidData(e.to_string())),
    }
}

pub fn is_tx(data: &[u8]) -> bool {
    data.len() > 32 && classify_payload(data) != AptosPayloadType::Message
}

impl Parser {
    pub fn parse_tx(data: &[u8]) -> Result<AptosTx> {
        match classify_payload(data) {
            AptosPayloadType::RawTransaction => {
                let tx: RawTransaction = bcs::from_bytes(&data[32..]).map_err(|err| {
                    AptosError::ParseTxError(format!("bcs deserialize failed {err}"))
                })?;
                Ok(AptosTx::new(tx))
            }
            AptosPayloadType::RawTransactionWithData => Err(AptosError::ParseTxError(
                "RawTransactionWithData is not supported".to_string(),
            )),
            AptosPayloadType::Message => {
                let tx: RawTransaction = bcs::from_bytes(data).map_err(|err| {
                    AptosError::ParseTxError(format!("bcs deserialize failed {err}"))
                })?;
                Ok(AptosTx::new(tx))
            }
        }
    }

    pub fn parse_signing_tx(data: &[u8]) -> Result<AptosTx> {
        match classify_payload(data) {
            AptosPayloadType::RawTransaction => Self::parse_tx(data),
            AptosPayloadType::RawTransactionWithData => Err(AptosError::ParseTxError(
                "RawTransactionWithData is not supported".to_string(),
            )),
            AptosPayloadType::Message => Err(AptosError::ParseTxError(
                "missing Aptos transaction domain prefix".to_string(),
            )),
        }
    }

    pub fn parse_msg(data: &[u8]) -> Result<String> {
        if classify_payload(data) != AptosPayloadType::Message {
            return Err(AptosError::InvalidData(
                "transaction payload cannot be parsed as message".to_string(),
            ));
        }
        match decode_utf8(data) {
            Ok(v) => Ok(v),
            Err(_) => Ok(hex::encode(data)),
        }
    }
}

#[derive(Debug)]
pub struct AptosTx {
    tx: RawTransaction,
}

impl AptosTx {
    pub fn new(tx: RawTransaction) -> Self {
        AptosTx { tx }
    }

    pub fn get_raw_json(&self) -> Result<Value> {
        self.to_json_value()
    }

    pub fn get_formatted_json(&self) -> Result<Value> {
        match serde_json::to_string_pretty(&self.tx) {
            Ok(v) => Ok(Value::String(v)),
            Err(e) => Err(AptosError::ParseTxError(format!("to json failed {e}"))),
        }
    }

    fn to_json_value(&self) -> Result<Value> {
        let value = serde_json::to_value(&self.tx)
            .map_err(|e| AptosError::ParseTxError(format!("to json failed {e}")))?;
        Ok(value)
    }

    pub fn get_result(&self) -> Result<String> {
        let raw_json = self.get_raw_json()?;
        let formatted_json = self.get_formatted_json()?;
        let result = json!({
            "raw_json" : raw_json,
            "formatted_json": formatted_json
        });
        Ok(result.to_string())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use hex;

    #[test]
    fn test_decode_utf8_valid_ascii() {
        let ascii = b"hello, aptos";
        let result = decode_utf8(ascii);
        assert!(result.is_ok());
        assert_eq!(result.unwrap(), "hello, aptos");
    }

    #[test]
    fn test_decode_utf8_valid_utf8() {
        let utf8 = "hello, мир".as_bytes();
        let result = decode_utf8(utf8);
        assert!(result.is_ok());
        assert_eq!(result.unwrap(), "hello, мир");
    }

    #[test]
    fn test_decode_utf8_cjk_rejected() {
        let cjk = "中文".as_bytes();
        let result = decode_utf8(cjk);
        assert!(result.is_err());
        assert!(matches!(result.unwrap_err(), AptosError::InvalidData(_)));
    }

    #[test]
    fn test_decode_utf8_japanese_rejected() {
        let japanese = "日本語".as_bytes();
        let result = decode_utf8(japanese);
        assert!(result.is_err());
    }

    #[test]
    fn test_decode_utf8_korean_rejected() {
        let korean = "한국어".as_bytes();
        let result = decode_utf8(korean);
        assert!(result.is_err());
    }

    #[test]
    fn test_decode_utf8_invalid_utf8() {
        let invalid = vec![0xff, 0xfe, 0xfd];
        let result = decode_utf8(&invalid);
        assert!(result.is_err());
    }

    #[test]
    fn test_decode_utf8_empty() {
        let empty = vec![];
        let result = decode_utf8(&empty);
        assert!(result.is_ok());
        assert_eq!(result.unwrap(), "");
    }

    #[test]
    fn test_is_tx_with_prefix() {
        let tx_prefix: [u8; 32] = [
            0xb5, 0xe9, 0x7d, 0xb0, 0x7f, 0xa0, 0xbd, 0x0e, 0x55, 0x98, 0xaa, 0x36, 0x43, 0xa9,
            0xbc, 0x6f, 0x66, 0x93, 0xbd, 0xdc, 0x1a, 0x9f, 0xec, 0x9e, 0x67, 0x4a, 0x46, 0x1e,
            0xaa, 0x00, 0xb1, 0x93,
        ];
        let mut data = tx_prefix.to_vec();
        data.push(0x00);
        assert!(is_tx(&data));
    }

    #[test]
    fn test_is_tx_without_prefix() {
        let data = vec![0x00; 33];
        assert!(!is_tx(&data));
    }

    #[test]
    fn test_is_tx_too_short() {
        let data = vec![0xb5, 0xe9, 0x7d, 0xb0];
        assert!(!is_tx(&data));
    }

    #[test]
    fn test_is_tx_exact_length() {
        let tx_prefix: [u8; 32] = [
            0xb5, 0xe9, 0x7d, 0xb0, 0x7f, 0xa0, 0xbd, 0x0e, 0x55, 0x98, 0xaa, 0x36, 0x43, 0xa9,
            0xbc, 0x6f, 0x66, 0x93, 0xbd, 0xdc, 0x1a, 0x9f, 0xec, 0x9e, 0x67, 0x4a, 0x46, 0x1e,
            0xaa, 0x00, 0xb1, 0x93,
        ];
        // Exactly 32 bytes should return false (needs > 32)
        assert!(!is_tx(&tx_prefix));
    }

    #[test]
    fn test_aptos_tx_new() {
        let tx_data = hex::decode("8bbbb70ae8b90a8686b2a27f10e21e44f2fb64ffffcaa4bb0242e9f1ea698659010000000000000002000000000000000000000000000000000000000000000000000000000000000104636f696e087472616e73666572010700000000000000000000000000000000000000000000000000000000000000010a6170746f735f636f696e094170746f73436f696e000220834f4b75dcaacbd7c549a993cdd3140676e172d1fee0609bf6876c74aaa7116008400d0300000000009a0e0000000000006400000000000000b6b747630000000021").unwrap();
        let tx: RawTransaction = bcs::from_bytes(&tx_data).unwrap();
        let aptos_tx = AptosTx::new(tx);
        let result = aptos_tx.get_result();
        assert!(result.is_ok());
        let json_str = result.unwrap();
        assert!(json_str.contains("raw_json"));
        assert!(json_str.contains("formatted_json"));
    }

    #[test]
    fn test_prefix_constants_match_sha3_256() {
        use cryptoxide::hashing::sha3::Sha3_256;
        assert_eq!(
            TX_PREFIX,
            Sha3_256::new().update(b"APTOS::RawTransaction").finalize()
        );
        assert_eq!(
            TX_WITH_DATA_PREFIX,
            Sha3_256::new()
                .update(b"APTOS::RawTransactionWithData")
                .finalize()
        );
    }

    #[test]
    fn test_classify_payload_and_parse_tx_with_data() {
        let raw_tx_bytes = hex::decode("8bbbb70ae8b90a8686b2a27f10e21e44f2fb64ffffcaa4bb0242e9f1ea698659010000000000000002000000000000000000000000000000000000000000000000000000000000000104636f696e087472616e73666572010700000000000000000000000000000000000000000000000000000000000000010a6170746f735f636f696e094170746f73436f696e000220834f4b75dcaacbd7c549a993cdd3140676e172d1fee0609bf6876c74aaa7116008400d0300000000009a0e0000000000006400000000000000b6b747630000000021").unwrap();

        let mut multi_agent = TX_WITH_DATA_PREFIX.to_vec();
        multi_agent.push(0x00);
        multi_agent.extend_from_slice(&raw_tx_bytes);
        multi_agent.push(0x01);
        multi_agent.extend_from_slice(&[0x11; 32]);

        assert_eq!(
            classify_payload(&multi_agent),
            AptosPayloadType::RawTransactionWithData
        );
        assert!(is_tx(&multi_agent));
        assert!(Parser::parse_signing_tx(&multi_agent).is_err());

        let mut fee_payer = TX_WITH_DATA_PREFIX.to_vec();
        fee_payer.push(0x01);
        fee_payer.extend_from_slice(&raw_tx_bytes);
        fee_payer.push(0x00);
        fee_payer.extend_from_slice(&[0x22; 32]);

        assert_eq!(
            classify_payload(&fee_payer),
            AptosPayloadType::RawTransactionWithData
        );
        assert!(is_tx(&fee_payer));
        assert!(Parser::parse_signing_tx(&fee_payer).is_err());

        let mut raw_prefixed = TX_PREFIX.to_vec();
        raw_prefixed.extend_from_slice(&raw_tx_bytes);
        assert!(Parser::parse_msg(&raw_prefixed).is_err());
        assert!(Parser::parse_msg(&fee_payer).is_err());
        assert!(Parser::parse_msg(&TX_PREFIX).is_err());
        assert!(Parser::parse_msg(&TX_WITH_DATA_PREFIX).is_err());

        let mut with_trailing = raw_prefixed;
        with_trailing.push(0x00);
        assert!(Parser::parse_signing_tx(&with_trailing).is_err());

        assert!(Parser::parse_signing_tx(&raw_tx_bytes).is_err());
    }
}
