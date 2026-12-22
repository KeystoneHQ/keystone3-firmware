use crate::errors::{Result, TonError};
use crate::jettons;
use crate::messages::jetton::JettonMessage;
use crate::messages::nft::NFTMessage;
use crate::messages::traits::ParseCell;
use crate::messages::{format_ton, Operation, SigningMessage, TransferMessage};
use crate::vendor::address::TonAddress;
use crate::vendor::cell::BagOfCells;
use alloc::format;
use alloc::{
    string::{String, ToString},
    vec::Vec,
};

use hex;
use serde::Serialize;
use serde_json::{self, json, Value};

#[derive(Debug, Clone, Serialize, Default)]
pub struct TonMessage {
    pub mode_description: String,
    pub to: String,
    pub amount: String,
    pub action: String,
    pub comment: Option<String>,
    pub data_view: Option<String>,
    pub contract_data: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct TonTransaction {
    pub signing_hash: [u8; 32],
    pub raw_data: String,
    pub messages: Vec<TonMessage>,
}

impl TonTransaction {
    pub fn parse(boc: BagOfCells) -> Result<Self> {
        let root = boc.single_root()?;
        let signing_message = SigningMessage::parse(root)?;
        let mut tx = Self::try_from(&signing_message)?;
        tx.signing_hash = root.cell_hash();
        Ok(tx)
    }

    pub fn parse_hex(serial: &[u8]) -> Result<Self> {
        let boc = BagOfCells::parse(serial)?;
        Self::parse(boc).map(|mut v| {
            v.raw_data = crate::utils::shorten_string(hex::encode(serial));
            v
        })
    }

    pub fn to_json(&self) -> Result<Value> {
        serde_json::to_value(self).map_err(|e| TonError::TransactionJsonError(e.to_string()))
    }
}

impl TonMessage {
    fn from_transfer(message: &TransferMessage, native_amount: &str) -> Result<Self> {
        let to = message.dest_addr.clone();
        let amount = native_amount.to_string();
        let native_action = if message.state_init.is_some() {
            "Contract Initialization"
        } else {
            "Ton Transfer"
        };
        let mut details = Value::Null;
        let mut review = match &message.data {
            None => Self {
                to,
                amount,
                action: native_action.into(),
                ..Default::default()
            },
            Some(data) => {
                let action = match &data.action {
                    Some(call) if message.state_init.is_some() => {
                        format!("{native_action}\n{call}")
                    }
                    Some(call) => call.clone(),
                    None => native_action.into(),
                };
                match &data.operation {
                    Operation::Comment(comment) => Self {
                        to,
                        amount,
                        action,
                        comment: Some(comment.clone()),
                        ..Default::default()
                    },
                    Operation::JettonMessage(jetton_message) => match jetton_message {
                        JettonMessage::JettonTransferMessage(jetton_transfer_message) => {
                            let wallet = &message.dest_addr_legacy;
                            let jetton_amount = jettons::get_jetton_amount_text(
                                jetton_transfer_message.amount.clone(),
                                wallet.clone(),
                            )?;
                            let mut fields = alloc::vec![
                                json!({"title": "Attached TON", "value": native_amount}),
                                json!({"title": "Forward TON to recipient", "value": format_ton(&jetton_transfer_message.forward_ton_amount)}),
                                json!({"title": "Jetton Wallet Address", "value": wallet}),
                            ];
                            if let Some(refund) = &jetton_transfer_message.response_destination {
                                fields.push(json!({"title": "Refund Address", "value": refund}));
                            }
                            details = serde_json::to_value(jetton_transfer_message)
                                .map_err(|e| TonError::TransactionJsonError(e.to_string()))?;
                            Self {
                                to: jetton_transfer_message
                                    .destination
                                    .as_deref()
                                    .unwrap_or("addr_none")
                                    .to_string(),
                                amount: jetton_amount,
                                action,
                                comment: jetton_transfer_message.comment.clone(),
                                contract_data: Some(Value::Array(fields).to_string()),
                                ..Default::default()
                            }
                        }
                    },
                    Operation::NFTMessage(nft_message) => match nft_message {
                        NFTMessage::NFTTransferMessage(nft_transfer_message) => {
                            let mut fields = alloc::vec![
                                json!({"title": "Attached TON", "value": native_amount}),
                                json!({"title": "Forward TON to recipient", "value": format_ton(&nft_transfer_message.forward_ton_amount)}),
                                json!({"title": "NFT Wallet Address", "value": to}),
                            ];
                            if let Some(response) = &nft_transfer_message.response_address {
                                fields
                                    .push(json!({"title": "Response Address", "value": response}));
                            }
                            details = serde_json::to_value(nft_transfer_message)
                                .map_err(|e| TonError::TransactionJsonError(e.to_string()))?;
                            Self {
                                to: nft_transfer_message
                                    .new_owner_address
                                    .as_deref()
                                    .unwrap_or("addr_none")
                                    .to_string(),
                                amount: "1 NFT".into(),
                                action,
                                comment: nft_transfer_message.comment.clone(),
                                contract_data: Some(Value::Array(fields).to_string()),
                                ..Default::default()
                            }
                        }
                    },
                    Operation::OtherMessage(other) => {
                        details = json!({"opcode": data.op_code, "payload": other.payload});
                        Self {
                            to,
                            amount,
                            action,
                            contract_data: Some(
                                json!([{"title": "Opcode", "value": data.op_code}]).to_string(),
                            ),
                            ..Default::default()
                        }
                    }
                }
            }
        };
        if let Some(state_init) = &message.state_init {
            details["state_init"] = json!(state_init);
        }
        if !details.is_null() {
            review.data_view = Some(details.to_string());
        }
        Ok(review)
    }
}

impl TryFrom<&SigningMessage> for TonTransaction {
    type Error = TonError;

    fn try_from(signing_message: &SigningMessage) -> Result<Self> {
        let mut tx = Self::default();
        for &(mode, ref transfer) in &signing_message.messages {
            let amount_rule = match mode & 0xc0 {
                128 => Some("All remaining wallet balance"),
                64 => Some("Encoded amount plus remaining inbound value"),
                _ => None,
            };
            let mut message =
                TonMessage::from_transfer(transfer, amount_rule.unwrap_or(&transfer.value))?;
            message.mode_description = describe_send_mode(mode);
            if amount_rule.is_some() {
                message.mode_description.push_str(&format!(
                    "\n\nEncoded value: {}\nTON destination: {}",
                    transfer.value, transfer.dest_addr
                ));
            }
            tx.messages.push(message);
        }
        Ok(tx)
    }
}

fn describe_send_mode(mode: u8) -> String {
    let mut lines = Vec::new();
    let base = mode & 0xc0;
    if base == 128 {
        lines.push("Sends the entire remaining TON balance.");
    } else if base == 64 {
        lines.push("Adds remaining inbound value, subject to fees.");
    } else {
        lines.push("Sends the encoded TON value.");
    }
    lines.push(if mode & 1 != 0 && base != 128 {
        "Forward fees paid separately."
    } else {
        "Forward fees deducted from outgoing value."
    });
    if mode & 2 != 0 {
        lines.push("Skips eligible send errors.");
    }
    if mode & 16 != 0 {
        lines.push("Requests bounce on an unignored action failure.");
    }
    if mode & 32 != 0 {
        lines.push(if base == 128 {
            "Destroys the wallet contract if the balance reaches zero."
        } else {
            "Destroy flag has no effect without sending the full balance."
        });
    }
    format!("{mode} (0x{mode:02x})\n{}", lines.join("\n"))
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct TonProof {
    pub domain: String,
    pub payload: String,
    pub address: String,
    pub raw_message: String,
}

impl TonProof {
    pub fn parse_hex(serial: &[u8]) -> Result<Self> {
        const PREFIX: &[u8] = b"ton-proof-item-v2/";
        let too_short = || TonError::InvalidProof("proof is too short".into());
        if serial.len() < PREFIX.len() + 40 + 8 {
            return Err(too_short());
        }
        let body = serial
            .strip_prefix(PREFIX)
            .ok_or_else(|| TonError::InvalidProof("invalid proof prefix".into()))?;
        let (fields, tail) = body.split_at(40);
        let workchain = i32::from_be_bytes(fields[..4].try_into().unwrap());
        i8::try_from(workchain).map_err(|_| TonError::InvalidProof("invalid workchain".into()))?;
        let address = TonAddress::new(workchain, fields[4..36].try_into().unwrap())
            .to_base64_url_flags(true, false);
        let domain_len = u32::from_le_bytes(fields[36..40].try_into().unwrap()) as usize;
        let domain_bytes = tail.get(..domain_len).ok_or_else(too_short)?;
        let payload_bytes = tail[domain_len..].get(8..).ok_or_else(too_short)?;
        let display_text = |bytes: &[u8]| {
            if bytes.contains(&0) {
                return Err(TonError::InvalidProof("text contains a NUL byte".into()));
            }
            String::from_utf8(bytes.to_vec()).map_err(|e| TonError::InvalidProof(e.to_string()))
        };
        let domain = display_text(domain_bytes)?;
        let payload = display_text(payload_bytes)?;

        Ok(Self {
            domain,
            payload,
            address,
            raw_message: hex::encode(serial),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use alloc::vec;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use num_bigint::BigUint;
    use std::println;

    use crate::transaction::{buffer_to_sign, sign_reviewed_transaction};
    use crate::vendor::cell::CellBuilder;

    fn test_account(index: u32) -> ([u8; 32], TonAddress) {
        let seed = hex::decode("5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4").unwrap();
        let path = format!("m/44'/607'/{index}'");
        let sk =
            keystore::algorithms::ed25519::slip10_ed25519::get_private_key_by_seed(&seed, &path)
                .unwrap();
        let (_, pk) = cryptoxide::ed25519::keypair(&sk);
        let address = crate::ton_public_key_to_address(pk.to_vec())
            .unwrap()
            .parse()
            .unwrap();
        (sk, address)
    }

    fn wallet_header(op: u8) -> CellBuilder {
        let mut root = CellBuilder::new();
        root.store_u32(32, 0x29a9a317).unwrap();
        root.store_u32(32, 1893456000).unwrap();
        root.store_u32(32, 1).unwrap();
        root.store_u8(8, op).unwrap();
        root
    }

    fn transfer_header(dest: &TonAddress, value: u64) -> CellBuilder {
        let mut builder = CellBuilder::new();
        builder.store_bit(false).unwrap();
        builder.store_bit(true).unwrap();
        builder.store_bit(true).unwrap();
        builder.store_bit(false).unwrap();
        builder.store_address(&TonAddress::NULL).unwrap();
        builder.store_address(dest).unwrap();
        builder.store_coins(&BigUint::from(value)).unwrap();
        builder.store_bit(false).unwrap();
        builder.store_coins(&BigUint::from(0u64)).unwrap();
        builder.store_coins(&BigUint::from(0u64)).unwrap();
        builder.store_u64(64, 0).unwrap();
        builder.store_u32(32, 0).unwrap();
        builder
    }

    fn build_transfer_message(
        dest: &TonAddress,
        value: u64,
        data: Option<crate::vendor::cell::Cell>,
    ) -> crate::vendor::cell::Cell {
        let mut builder = transfer_header(dest, value);
        builder.store_bit(false).unwrap();
        builder.store_bit(data.is_some()).unwrap();
        if let Some(data) = data {
            builder.store_child(data).unwrap();
        }
        builder.build().unwrap()
    }

    #[test]
    fn inline_and_referenced_asset_payloads_have_the_same_review() -> anyhow::Result<()> {
        use crate::messages::{jetton::JETTON_TRANSFER, nft::NFT_TRANSFER};
        let (_, destination) = test_account(0);
        let (_, contract) = test_account(1);
        let tail = CellBuilder::new().store_string("memo")?.build()?;
        let forward = CellBuilder::new()
            .store_u32(32, 0)?
            .store_child(tail)?
            .build()?
            .to_arc();
        let custom_child = CellBuilder::new().store_string("custom")?.build()?;
        let expected_custom = format!("Ref hash: {}", hex::encode(custom_child.cell_hash()));
        let custom = CellBuilder::new()
            .store_child(custom_child)?
            .build()?
            .to_arc();
        for (opcode, action) in [
            (JETTON_TRANSFER, "Jetton Transfer"),
            (NFT_TRANSFER, "NFT Transfer"),
        ] {
            for forward_by_ref in [false, true] {
                let mut body = CellBuilder::new();
                body.store_u32(32, opcode)?.store_u64(64, 7)?;
                if opcode == JETTON_TRANSFER {
                    body.store_coins(&42u8.into())?;
                }
                body.store_address(&destination)?
                    .store_u8(2, 0)?
                    .store_bit(true)?
                    .store_reference(&custom)?
                    .store_coins(&1u8.into())?
                    .store_bit(forward_by_ref)?;
                if forward_by_ref {
                    body.store_reference(&forward)?;
                } else {
                    body.store_cell(&forward)?;
                }
                let body = body.build()?.to_arc();
                for body_by_ref in [false, true] {
                    let mut msg = transfer_header(&contract, 100);
                    msg.store_bit(false)?.store_bit(body_by_ref)?;
                    if body_by_ref {
                        msg.store_reference(&body)?;
                    } else {
                        msg.store_cell(&body)?;
                    }
                    let mut root = wallet_header(0);
                    root.store_byte(0)?.store_child(msg.build()?)?;
                    let tx = TonTransaction::parse(BagOfCells::from_root(root.build()?))?;
                    let reviewed = &tx.messages[0];
                    assert_eq!(reviewed.action, action);
                    assert_eq!(reviewed.comment.as_deref(), Some("memo"));
                    assert_eq!(reviewed.to, destination.to_base64_url_flags(true, false));
                    let details: Value =
                        serde_json::from_str(reviewed.data_view.as_ref().unwrap())?;
                    assert_eq!(details["comment"], "memo");
                    assert_eq!(details["custom_payload"], expected_custom);
                    assert!(details["forward_payload"]
                        .as_str()
                        .unwrap()
                        .contains("Ref hash:"));
                }
            }
        }
        Ok(())
    }

    #[test]
    fn nft_review_distinguishes_absent_and_explicit_zero_addresses() -> anyhow::Result<()> {
        use crate::messages::nft::NFT_TRANSFER;
        let (_, contract) = test_account(0);
        let zero = TonAddress::NULL;
        let (_, refund) = test_account(1);
        for (owner, response) in [
            (None, Some(&zero)),
            (Some(&zero), None),
            (Some(&contract), Some(&refund)),
        ] {
            let mut body = CellBuilder::new();
            body.store_u32(32, NFT_TRANSFER)?.store_u64(64, 0)?;
            for address in [owner, response] {
                if let Some(address) = address {
                    body.store_raw_address(address)?;
                } else {
                    body.store_u8(2, 0)?;
                }
            }
            body.store_bit(false)?
                .store_coins(&0u8.into())?
                .store_bit(false)?;
            let outgoing = build_transfer_message(&contract, 1, Some(body.build()?));
            let root = wallet_header(0)
                .store_byte(3)?
                .store_child(outgoing)?
                .build()?;
            let tx = TonTransaction::parse(BagOfCells::from_root(root))?;
            let message = &tx.messages[0];
            let details: Value = serde_json::from_str(message.data_view.as_ref().unwrap())?;
            let owner_text = owner.map(|address| address.to_base64_url_flags(true, false));
            let response_text = response.map(|address| address.to_base64_url_flags(true, false));
            let fields: Value = serde_json::from_str(message.contract_data.as_ref().unwrap())?;
            assert_eq!(message.amount, "1 NFT");
            let mut expected = alloc::vec![
                json!({"title": "Attached TON", "value": "0.000000001 Ton"}),
                json!({"title": "Forward TON to recipient", "value": "0 Ton"}),
                json!({"title": "NFT Wallet Address", "value": contract.to_base64_url_flags(true, false)}),
            ];
            if let Some(address) = &response_text {
                expected.push(json!({"title": "Response Address", "value": address}));
            }
            assert_eq!(fields, Value::Array(expected));
            assert_eq!(message.to, owner_text.as_deref().unwrap_or("addr_none"));
            assert_eq!(details.get("new_owner_address"), Some(&json!(owner_text)));
            assert_eq!(
                details.get("response_address"),
                Some(&json!(response_text.as_deref().unwrap_or("addr_none")))
            );
        }
        Ok(())
    }

    #[test]
    fn jetton_overview_shows_attached_ton_and_the_encoded_refund_address() -> anyhow::Result<()> {
        use crate::messages::jetton::JETTON_TRANSFER;
        let (_, owner) = test_account(0);
        let (_, wallet) = test_account(1);
        let (_, refund) = test_account(2);
        for (mode, nanotons, response, expected_ton) in [
            (3, 100_000_000, Some(&refund), "0.1 Ton"),
            (0, 0, None, "0 Ton"),
            (
                64,
                1,
                Some(&TonAddress::NULL),
                "Encoded amount plus remaining inbound value",
            ),
            (128, 0, None, "All remaining wallet balance"),
        ] {
            let mut body = CellBuilder::new();
            body.store_u32(32, JETTON_TRANSFER)?
                .store_u64(64, 0)?
                .store_coins(&42u8.into())?
                .store_address(&owner)?;
            if let Some(address) = response {
                body.store_raw_address(address)?;
            } else {
                body.store_u8(2, 0)?;
            }
            body.store_bit(false)?
                .store_coins(&1u8.into())?
                .store_bit(false)?;
            let outgoing = build_transfer_message(&wallet, nanotons, Some(body.build()?));
            let root = wallet_header(0)
                .store_byte(mode)?
                .store_child(outgoing)?
                .build()?;
            let tx = TonTransaction::parse(BagOfCells::from_root(root))?;
            let message = &tx.messages[0];
            assert_eq!(message.to, owner.to_base64_url_flags(true, false));
            assert_eq!(message.amount, "42 Unit");
            assert!(message.comment.is_none());
            let mut expected = alloc::vec![
                json!({"title": "Attached TON", "value": expected_ton}),
                json!({"title": "Forward TON to recipient", "value": "0.000000001 Ton"}),
                json!({"title": "Jetton Wallet Address", "value": wallet.to_base64_std()}),
            ];
            let refund_text = response.map(|a| a.to_base64_url_flags(true, false));
            if let Some(address) = &refund_text {
                expected.push(json!({"title": "Refund Address", "value": address}));
            }
            let fields: Value = serde_json::from_str(message.contract_data.as_ref().unwrap())?;
            assert_eq!(fields, Value::Array(expected));
            let details: Value = serde_json::from_str(message.data_view.as_ref().unwrap())?;
            assert_eq!(details["response_destination"], json!(refund_text));
            assert_eq!(details["forward_ton_amount"], "1");
        }
        Ok(())
    }

    #[test]
    fn jetton_review_preserves_the_encoded_destination() -> anyhow::Result<()> {
        use crate::messages::jetton::JETTON_TRANSFER;
        let (_, wallet) = test_account(0);
        for dest in [None, Some(TonAddress::NULL)] {
            let mut body = CellBuilder::new();
            body.store_u32(32, JETTON_TRANSFER)?
                .store_u64(64, 0)?
                .store_coins(&42u8.into())?;
            if let Some(address) = &dest {
                body.store_raw_address(address)?;
            } else {
                body.store_u8(2, 0)?;
            }
            body.store_u8(2, 0)?
                .store_bit(false)?
                .store_coins(&0u8.into())?
                .store_bit(false)?;
            let outgoing = build_transfer_message(&wallet, 10, Some(body.build()?));
            let root = wallet_header(0)
                .store_byte(3)?
                .store_child(outgoing)?
                .build()?;
            let tx = TonTransaction::parse(BagOfCells::from_root(root))?;
            let expected = dest
                .map(|a| a.to_base64_url_flags(true, false))
                .unwrap_or_else(|| "addr_none".into());
            let reviewed = &tx.messages[0];
            let details: Value = serde_json::from_str(reviewed.data_view.as_ref().unwrap())?;
            assert_eq!(reviewed.to, expected);
            assert_eq!(details["destination"], expected);
        }
        Ok(())
    }

    #[test]
    fn contract_call_keeps_state_init_and_body_references_separate() -> anyhow::Result<()> {
        let (_, dest) = test_account(0);
        let code = CellBuilder::new().store_string("code")?.build()?.to_arc();
        let data = CellBuilder::new().store_string("data")?.build()?.to_arc();
        let library = CellBuilder::new().store_string("lib")?.build()?.to_arc();
        let child = CellBuilder::new().store_string("body")?.build()?.to_arc();
        let init = CellBuilder::new()
            .store_bit(true)?
            .store_u8(5, 4)?
            .store_bit(true)?
            .store_bit(true)?
            .store_bit(false)?
            .store_u8(3, 7)?
            .store_references(&[code.clone(), data.clone(), library.clone()])?
            .build()?
            .to_arc();
        let body = CellBuilder::new()
            .store_u32(32, 42)?
            .store_u8(3, 5)?
            .store_reference(&child)?
            .build()?
            .to_arc();
        for init_ref in [false, true] {
            for body_ref in [false, true] {
                let mut msg = transfer_header(&dest, 10);
                msg.store_bit(true)?.store_bit(init_ref)?;
                if init_ref {
                    msg.store_reference(&init)?;
                } else {
                    msg.store_cell(&init)?;
                }
                msg.store_bit(body_ref)?;
                if body_ref {
                    msg.store_reference(&body)?;
                } else {
                    msg.store_cell(&body)?;
                }
                let root = wallet_header(0)
                    .store_byte(0)?
                    .store_child(msg.build()?)?
                    .build()?;
                let tx = TonTransaction::parse(BagOfCells::from_root(root))?;
                let review = &tx.messages[0];
                assert_eq!(review.action, "Contract Initialization\nContract Call");
                assert!(review
                    .contract_data
                    .as_ref()
                    .unwrap()
                    .contains("0x0000002a"));
                let details: Value = serde_json::from_str(review.data_view.as_ref().unwrap())?;
                assert_eq!(details["opcode"], "0x0000002a");
                assert_eq!(
                    details["payload"],
                    format!("a0 (3 bits)\nRef hash: {}", hex::encode(child.cell_hash()))
                );
                assert_eq!(
                    details["state_init"],
                    json!({
                        "split_depth": 4, "special": {"tick":true, "tock":false},
                        "code_hash": hex::encode(code.cell_hash()), "data_hash": hex::encode(data.cell_hash()),
                        "library_hash": hex::encode(library.cell_hash())
                    })
                );
            }
        }
        Ok(())
    }

    #[test]
    fn unreadable_asset_body_rejects_review_and_signing() -> anyhow::Result<()> {
        use crate::messages::{jetton::JETTON_TRANSFER, nft::NFT_TRANSFER};
        let (sk, dest) = test_account(0);
        for opcode in [JETTON_TRANSFER, NFT_TRANSFER] {
            let incomplete = CellBuilder::new().store_u32(32, opcode)?.build()?;
            let msg = build_transfer_message(&dest, 0, Some(incomplete));
            let root = wallet_header(0).store_byte(0)?.store_child(msg)?.build()?;
            let hash = root.cell_hash();
            let serial = BagOfCells::from_root(root).serialize(false)?;
            assert!(TonTransaction::parse_hex(&serial).is_err());
            assert!(sign_reviewed_transaction(&serial, sk, &hash).is_err());
        }
        Ok(())
    }

    #[test]
    fn test_build_multi_message_fixture() {
        let (sk, address1) = test_account(0);
        let (_, address2) = test_account(1);
        let message1 = build_transfer_message(&address1, 100_000_000, None);

        let mut comment = CellBuilder::new();
        comment.store_u32(32, 0).unwrap();
        comment.store_string("multi message fixture").unwrap();
        let comment = comment.build().unwrap();
        let message2 = build_transfer_message(&address2, 250_000_000, Some(comment));

        let mut root = wallet_header(0);
        root.store_u8(8, 3).unwrap();
        root.store_u8(8, 0).unwrap();
        root.store_child(message1).unwrap();
        root.store_child(message2).unwrap();

        let boc = BagOfCells::from_root(root.build().unwrap());
        let serial = boc.serialize(true).unwrap();
        let tx = TonTransaction::parse_hex(&serial).unwrap();

        println!("multi message fixture body={}", STANDARD.encode(&serial));
        println!("multi message fixture hex={}", hex::encode(&serial));
        assert!(tx.messages[0].mode_description.starts_with("3 (0x03)"));
        assert!(tx.messages[1].mode_description.starts_with("0 (0x00)"));
        let signature = sign_reviewed_transaction(&serial, sk, &tx.signing_hash).unwrap();
        let (_, pk) = cryptoxide::ed25519::keypair(&sk);
        assert!(cryptoxide::ed25519::verify(
            &tx.signing_hash,
            &pk,
            &signature
        ));
        let mut wrong_hash = tx.signing_hash;
        wrong_hash[0] ^= 1;
        assert!(sign_reviewed_transaction(&serial, sk, &wrong_hash).is_err());
        assert_eq!(tx.messages.len(), 2);
        assert_eq!(tx.messages[0].amount, "0.1 Ton");
        assert_eq!(tx.messages[1].amount, "0.25 Ton");
        assert_eq!(
            tx.messages[1].comment.as_deref(),
            Some("multi message fixture")
        );
    }

    #[test]
    fn review_mode_effects_and_reject_unsupported_modes() {
        let (sk, address) = test_account(0);
        let msg = build_transfer_message(&address, 1, None);
        for (mode, expected, allowed) in [
            (64, "remaining inbound", true),
            (128, "entire remaining", true),
            (161, "Destroys the wallet", true),
            (16, "bounce", true),
            (4, "Unsupported", false),
            (192, "Unsupported", false),
        ] {
            let mut root = wallet_header(0);
            root.store_u8(8, mode)
                .unwrap()
                .store_child(msg.clone())
                .unwrap();
            let serial = BagOfCells::from_root(root.build().unwrap())
                .serialize(false)
                .unwrap();
            if !allowed {
                assert!(TonTransaction::parse_hex(&serial).is_err());
                assert!(buffer_to_sign(&serial).is_err());
                continue;
            }
            let tx = TonTransaction::parse_hex(&serial).unwrap();
            assert!(tx.messages[0].mode_description.contains(expected));
            if mode == 128 {
                assert_eq!(tx.messages[0].amount, "All remaining wallet balance");
                let effect = &tx.messages[0].mode_description;
                assert!(effect.contains("0.000000001 Ton"));
                assert!(effect.contains(&address.to_base64_url_flags(true, false)));
            }
            assert!(sign_reviewed_transaction(&serial, sk, &tx.signing_hash).is_ok());
        }
    }

    #[test]
    fn wallet_header_requires_one_mode_per_reference() {
        let (_, address) = test_account(0);
        let msg = build_transfer_message(&address, 1, None).to_arc();
        for modes in [vec![], vec![3, 3]] {
            let mut root = wallet_header(0);
            root.store_slice(&modes)
                .unwrap()
                .store_reference(&msg)
                .unwrap();
            let serial = BagOfCells::from_root(root.build().unwrap())
                .serialize(false)
                .unwrap();
            assert!(TonTransaction::parse_hex(&serial).is_err());
            assert!(buffer_to_sign(&serial).is_err());
        }
        let mut root = wallet_header(0);
        root.store_u8(7, 0).unwrap().store_reference(&msg).unwrap();
        let serial = BagOfCells::from_root(root.build().unwrap())
            .serialize(false)
            .unwrap();
        assert!(buffer_to_sign(&serial).is_err());
    }

    #[test]
    fn rejects_plugin_and_unknown_operations_before_review_and_signing() {
        let (sk, _) = test_account(0);
        for op in [1, 2, 3, 4] {
            let root = wallet_header(op).build().unwrap();
            let hash = root.cell_hash();
            let serial = BagOfCells::from_root(root).serialize(false).unwrap();
            let err = TonTransaction::parse_hex(&serial).unwrap_err().to_string();
            assert!(err.contains(if op <= 3 {
                "plugins"
            } else {
                "wallet operation"
            }));
            assert!(sign_reviewed_transaction(&serial, sk, &hash).is_err());
        }
    }

    #[test]
    fn test_parse_simple_ton_transfer() {
        // Simple TON transfer without comment
        let body = "te6cckEBAgEARwABHCmpoxdmOz6lAAAACAADAQBoQgArFnMvHAX9tOjTp4/RDd3vP2Bn8xG+U5MTuKRKUE1NoqHc1lAAAAAAAAAAAAAAAAAAAHBy4G8=";
        let serial = STANDARD.decode(body).unwrap();

        let tx = TonTransaction::parse_hex(&serial).unwrap();

        assert_eq!(tx.messages.len(), 1);
        let message = &tx.messages[0];
        assert_eq!(message.action, "Ton Transfer");
        assert!(message.comment.is_none());
        assert!(message.data_view.is_none());
        assert!(message.contract_data.is_none());
        assert!(!message.to.is_empty());
        assert!(!message.amount.is_empty());
        assert!(!tx.raw_data.is_empty());
    }

    #[test]
    fn test_parse_ton_transfer_with_comment() {
        // TON transfer with a long comment
        let serial = "b5ee9c724102050100019700011c29a9a31766611df6000000140003010166420013587ccf19c39b1ca51c29f0253ac98d03b8e5ccfc64c3ac2f21c59c20ee8b65987a1200000000000000000000000000010201fe000000004b657973746f6e652068617264776172652077616c6c6574206f666665727320756e6265617461626c65207365637572697479207769746820332050434920736563757269747920636869707320746f206d616e61676520426974636f696e20616e64206f746865722063727970746f20617373657473206f66660301fe6c696e652e4b657973746f6e65206f666665727320332077616c6c6574732c207768696368206d65616e7320796f752063616e206d616e616765206d756c7469706c65206163636f756e74732073657061726174656c79206f6e206f6e65206465766963652e4b657973746f6e65206f666665727320332077616c6c6574730400942c207768696368206d65616e7320796f752063616e206d616e616765206d756c7469706c65206163636f756e74732073657061726174656c79206f6e206f6e65206465766963652e0a0ac04eabc7";
        let serial = hex::decode(serial).unwrap();

        let tx = TonTransaction::parse_hex(&serial).unwrap();

        assert_eq!(
            tx.raw_data,
            crate::utils::shorten_string(hex::encode(&serial))
        );
        assert_eq!(tx.messages.len(), 1);
        let message = &tx.messages[0];
        assert_eq!(message.action, "Ton Transfer");
        assert!(message.comment.is_some());
        let comment = message.comment.as_ref().unwrap();
        assert!(comment.contains("Keystone"));
        assert!(!message.to.is_empty());
        assert!(!message.amount.is_empty());
    }

    #[test]
    fn test_parse_jetton_transfer() {
        // Jetton transfer (STON)
        let serial = "b5ee9c7241010301009e00011c29a9a3176656eb410000001000030101686200091c1bd942402db834b5977d2a1313119c3a3800c8e10233fa8eaf36c655ecab202faf0800000000000000000000000000010200a80f8a7ea5546de4ef815e87fb3989680800ac59ccbc7017f6d3a34e9e3f443777bcfd819fcc46f94e4c4ee291294135368b002d48cb0c90c22c52394f297b33990c2f6bbf6c425780862733961fa457f014ec02025f1050ae";
        let serial = hex::decode(serial).unwrap();

        let tx = TonTransaction::parse_hex(&serial).unwrap();

        assert_eq!(tx.messages.len(), 1);
        let message = &tx.messages[0];
        assert_eq!(message.action, "Jetton Transfer");
        assert!(message.data_view.is_some());
        assert!(message.contract_data.is_some());
        assert!(!message.to.is_empty());

        // Contract data should contain Jetton Wallet Address
        let contract_data = message.contract_data.as_ref().unwrap();
        assert!(contract_data.contains("Jetton Wallet Address"));
    }

    #[test]
    fn test_parse_transaction_from_boc() {
        let body = "te6cckEBAgEARwABHCmpoxdmOz6lAAAACAADAQBoQgArFnMvHAX9tOjTp4/RDd3vP2Bn8xG+U5MTuKRKUE1NoqHc1lAAAAAAAAAAAAAAAAAAAHBy4G8=";
        let serial = STANDARD.decode(body).unwrap();
        let boc = BagOfCells::parse(&serial).unwrap();

        let tx = TonTransaction::parse(boc).unwrap();

        assert_eq!(tx.messages.len(), 1);
        assert_eq!(tx.messages[0].action, "Ton Transfer");
        assert!(!tx.messages[0].to.is_empty());
        assert!(!tx.messages[0].amount.is_empty());
    }

    #[test]
    fn test_transaction_to_json() {
        let body = "te6cckEBAgEARwABHCmpoxdmOz6lAAAACAADAQBoQgArFnMvHAX9tOjTp4/RDd3vP2Bn8xG+U5MTuKRKUE1NoqHc1lAAAAAAAAAAAAAAAAAAAHBy4G8=";
        let serial = STANDARD.decode(body).unwrap();

        let tx = TonTransaction::parse_hex(&serial).unwrap();
        let json = tx.to_json().unwrap();

        assert!(json.is_object());
        assert!(json.get("raw_data").is_some());
        assert!(json.get("messages").is_some());
        let messages = json.get("messages").unwrap().as_array().unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].get("action").unwrap(), "Ton Transfer");
    }

    #[test]
    fn test_parse_invalid_transaction_empty() {
        // Try to parse empty data
        let serial = vec![];
        let result = TonTransaction::parse_hex(&serial);

        assert!(result.is_err());
    }

    #[test]
    fn test_parse_invalid_transaction_corrupted() {
        // Try to parse corrupted data
        let serial = vec![0x00, 0x01, 0x02, 0x03];
        let result = TonTransaction::parse_hex(&serial);

        assert!(result.is_err());
    }

    #[test]
    fn test_parse_ton_proof() {
        // Valid TON proof data
        let serial = hex::decode("746f6e2d70726f6f662d6974656d2d76322f00000000b5232c324308b148e53ca5ecce6430bdaefdb1095e02189cce587e915fc053b015000000746b6170702e746f6e706f6b65722e6f6e6c696e65142b5866000000003735323061653632393534653666666330303030303030303636353765333639").unwrap();

        let proof = TonProof::parse_hex(&serial).unwrap();

        assert_eq!(proof.domain, "tkapp.tonpoker.online");
        assert!(!proof.address.is_empty());
        assert!(!proof.payload.is_empty());
        assert!(!proof.raw_message.is_empty());
        println!("Proof address: {}", proof.address);
        println!("Proof domain: {}", proof.domain);
        println!("Proof payload: {}", proof.payload);
    }

    #[test]
    fn test_parse_ton_proof_invalid_too_short() {
        // Proof data that is too short
        let serial = vec![0x74, 0x6f, 0x6e]; // "ton"
        let result = TonProof::parse_hex(&serial);

        assert!(result.is_err());
        if let Err(TonError::InvalidProof(msg)) = result {
            assert!(msg.contains("too short"));
        } else {
            panic!("Expected InvalidProof error");
        }
    }

    #[test]
    fn test_parse_ton_proof_invalid_utf8() {
        // Create valid structure but with invalid UTF-8 in domain
        let mut serial = b"ton-proof-item-v2/".to_vec();
        serial.extend_from_slice(&[0u8; 4]); // workchain
        serial.extend_from_slice(&[0u8; 32]); // address hash
        serial.extend_from_slice(&[5, 0, 0, 0]); // domain length = 5
        serial.extend_from_slice(&[0xFF, 0xFE, 0xFD, 0xFC, 0xFB]); // invalid UTF-8
        serial.extend_from_slice(&[0u8; 8]); // timestamp

        let result = TonProof::parse_hex(&serial);
        // Should fail due to invalid UTF-8 in domain
        assert!(result.is_err());
    }

    #[test]
    fn test_parse_ton_proof_invalid_domain_length() {
        // Valid header but domain length exceeds actual data
        let mut serial = b"ton-proof-item-v2/".to_vec();
        serial.extend_from_slice(&[0u8; 4]); // workchain
        serial.extend_from_slice(&[0u8; 32]); // address hash
        serial.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0x7F]); // invalid domain length (very large)
        serial.extend_from_slice(&[0u8; 10]); // timestamp + small data

        let result = TonProof::parse_hex(&serial);
        assert!(result.is_err());
        if let Err(TonError::InvalidProof(msg)) = result {
            assert!(msg.contains("too short"));
        } else {
            panic!("Expected InvalidProof error");
        }
    }

    #[test]
    fn test_ton_transaction_default() {
        let tx = TonTransaction::default();

        assert_eq!(tx.raw_data, "");
        assert!(tx.messages.is_empty());
    }

    #[test]
    fn test_ton_proof_default() {
        let proof = TonProof::default();

        assert_eq!(proof.domain, "");
        assert_eq!(proof.payload, "");
        assert_eq!(proof.address, "");
        assert_eq!(proof.raw_message, "");
    }

    #[test]
    fn test_transaction_clone() {
        let body = "te6cckEBAgEARwABHCmpoxdmOz6lAAAACAADAQBoQgArFnMvHAX9tOjTp4/RDd3vP2Bn8xG+U5MTuKRKUE1NoqHc1lAAAAAAAAAAAAAAAAAAAHBy4G8=";
        let serial = STANDARD.decode(body).unwrap();

        let tx1 = TonTransaction::parse_hex(&serial).unwrap();
        let tx2 = tx1.clone();

        assert_eq!(tx1.messages.len(), tx2.messages.len());
        assert_eq!(tx1.messages[0].to, tx2.messages[0].to);
        assert_eq!(tx1.messages[0].amount, tx2.messages[0].amount);
        assert_eq!(tx1.messages[0].action, tx2.messages[0].action);
    }

    #[test]
    fn test_proof_clone() {
        let serial = hex::decode("746f6e2d70726f6f662d6974656d2d76322f00000000b5232c324308b148e53ca5ecce6430bdaefdb1095e02189cce587e915fc053b015000000746b6170702e746f6e706f6b65722e6f6e6c696e65142b5866000000003735323061653632393534653666666330303030303030303636353765333639").unwrap();

        let proof1 = TonProof::parse_hex(&serial).unwrap();
        let proof2 = proof1.clone();

        assert_eq!(proof1.domain, proof2.domain);
        assert_eq!(proof1.payload, proof2.payload);
        assert_eq!(proof1.address, proof2.address);
    }

    #[test]
    fn test_transaction_with_empty_messages() {
        // This should fail as transaction needs at least one message
        // We need to craft a BOC with valid structure but empty messages
        let body = "te6cckEBAgEARwABHCmpoxdmOz6lAAAACAADAQBoQgArFnMvHAX9tOjTp4/RDd3vP2Bn8xG+U5MTuKRKUE1NoqHc1lAAAAAAAAAAAAAAAAAAAHBy4G8=";
        let serial = STANDARD.decode(body).unwrap();

        // This is a valid transaction, so it should succeed
        let result = TonTransaction::parse_hex(&serial);
        assert!(result.is_ok());
    }

    #[test]
    fn test_raw_data_contains_hex() {
        let body = "te6cckEBAgEARwABHCmpoxdmOz6lAAAACAADAQBoQgArFnMvHAX9tOjTp4/RDd3vP2Bn8xG+U5MTuKRKUE1NoqHc1lAAAAAAAAAAAAAAAAAAAHBy4G8=";
        let serial = STANDARD.decode(body).unwrap();

        let tx = TonTransaction::parse_hex(&serial).unwrap();

        assert_eq!(tx.raw_data, hex::encode(&serial));
    }
}
