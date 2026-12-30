use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde::{Serialize, Serializer};

use self::jetton::JettonMessage;
use self::nft::{NFTMessage, NFT_TRANSFER};
use self::traits::ParseCell;
use crate::vendor::cell::{ArcCell, CellBuilder, CellParser, TonCellError};
use crate::vendor::message::JETTON_TRANSFER;

pub mod jetton;
pub mod nft;
pub mod traits;

#[derive(Debug, Clone, Serialize)]
pub struct SigningMessage {
    pub messages: Vec<(u8, TransferMessage)>,
}

impl ParseCell for SigningMessage {
    fn parse(cell: &ArcCell) -> Result<Self, TonCellError> {
        if cell.is_exotic() || cell.bit_len < 104 {
            return Err(TonCellError::CellParserError(
                "Invalid wallet message header".into(),
            ));
        }
        cell.parse(|parser| {
            parser.load_u32(32)?;
            parser.load_u32(32)?;
            parser.load_u32(32)?;
            match parser.load_u8(8)? {
                0 => {}
                1..=3 => {
                    return Err(TonCellError::CellParserError(
                        "TON wallet plugins are not supported".into(),
                    ))
                }
                _ => {
                    return Err(TonCellError::CellParserError(
                        "Unsupported TON wallet operation".into(),
                    ))
                }
            }
            let refs = &cell.references;
            if !(1..=4).contains(&refs.len()) || parser.remaining_bits() != 8 * refs.len() {
                return Err(TonCellError::CellParserError(
                    "Expected one send mode per outgoing message".into(),
                ));
            }
            let mut messages = Vec::with_capacity(refs.len());
            for child in refs {
                let mode = parser.load_u8(8)?;
                if mode & 0x0c != 0 || mode & 0xc0 == 0xc0 {
                    return Err(TonCellError::CellParserError(
                        "Unsupported TON send mode".into(),
                    ));
                }
                if child.is_exotic() {
                    return Err(TonCellError::CellParserError(
                        "Expected an ordinary outgoing message".into(),
                    ));
                }
                messages.push((mode, TransferMessage::parse(child)?));
            }
            Ok(Self { messages })
        })
    }
}

pub(crate) fn format_ton(nanotons: &str) -> String {
    let digits = format!("{nanotons:0>10}");
    let (whole, fraction) = digits.split_at(digits.len() - 9);
    let fraction = fraction.trim_end_matches('0');
    if fraction.is_empty() {
        format!("{whole} Ton")
    } else {
        format!("{whole}.{fraction} Ton")
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct StateInitDetails {
    split_depth: Option<u8>,
    special: Option<TickTock>,
    code_hash: Option<String>,
    data_hash: Option<String>,
    library_hash: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
struct TickTock {
    tick: bool,
    tock: bool,
}

impl StateInitDetails {
    fn read(cell: &ArcCell, parser: &mut CellParser) -> Result<(Self, usize), TonCellError> {
        let split_depth = parser.load_bit()?.then(|| parser.load_u8(5)).transpose()?;
        let special = if parser.load_bit()? {
            Some(TickTock {
                tick: parser.load_bit()?,
                tock: parser.load_bit()?,
            })
        } else {
            None
        };
        if parser.remaining_bits() < 3 {
            return Err(TonCellError::cell_parser_error("Incomplete StateInit"));
        }
        let mut used = 0;
        let mut read_hash = || -> Result<Option<String>, TonCellError> {
            if !parser.load_bit()? {
                return Ok(None);
            }
            let hash = cell.reference(used)?.cell_hash();
            used += 1;
            Ok(Some(hex::encode(hash)))
        };
        let details = Self {
            split_depth,
            special,
            code_hash: read_hash()?,
            data_hash: read_hash()?,
            library_hash: read_hash()?,
        };
        Ok((details, used))
    }
}

pub(super) fn serialize_optional_address<S: Serializer>(
    address: &Option<String>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(address.as_deref().unwrap_or("addr_none"))
}

#[derive(Clone, Debug, Serialize)]
pub struct TransferMessage {
    pub ihr_disabled: bool,
    pub bounce: bool,
    pub bounced: bool,
    pub dest_addr: String,
    pub dest_addr_legacy: String,
    pub value: String,
    pub currency_coll: bool,
    pub ihr_fees: String,
    pub fwd_fees: String,
    pub state_init: Option<StateInitDetails>,
    pub data: Option<InternalMessage>,
}

impl ParseCell for TransferMessage {
    fn parse(cell: &ArcCell) -> Result<Self, TonCellError>
    where
        Self: Sized,
    {
        cell.parse(|parser| {
            if parser.load_bit()? {
                return Err(TonCellError::CellParserError(
                    "Unsupported outgoing message type".into(),
                ));
            }
            let ihr_disabled = parser.load_bit()?;
            let bounce = parser.load_bit()?;
            let bounced = parser.load_bit()?;
            let _src_addr = parser.load_address()?;
            let addr = parser.load_address()?;
            let dest_addr = addr.to_base64_url_flags(true, false);
            let dest_addr_legacy = addr.to_base64_std();
            let ton_value = format_ton(&parser.load_coins()?.to_string());
            let currency_coll = parser.load_bit()?;
            if currency_coll {
                return Err(TonCellError::CellParserError(
                    "Extra currencies are not supported".into(),
                ));
            }
            let ihr_fees = parser.load_coins()?.to_string();
            let fwd_fees = parser.load_coins()?.to_string();
            parser.load_u64(64)?;
            parser.load_u32(32)?;
            let (state_init, body_ref) = if !parser.load_bit()? {
                (None, 0)
            } else if parser.load_bit()? {
                let init = cell.reference(0)?;
                let details = init.parse_fully(|reader| {
                    let (details, used) = StateInitDetails::read(init, reader)?;
                    init.expect_reference_count(used)?;
                    Ok(details)
                })?;
                (Some(details), 1)
            } else {
                let (details, used) = StateInitDetails::read(cell, parser)?;
                (Some(details), used)
            };
            let body = read_payload(cell, parser, body_ref)?;
            let data = body.as_ref().map(InternalMessage::parse).transpose()?;
            Ok(Self {
                ihr_disabled,
                bounce,
                bounced,
                dest_addr,
                value: ton_value,
                currency_coll,
                ihr_fees,
                fwd_fees,
                state_init,
                dest_addr_legacy,
                data,
            })
        })
    }
}

fn read_payload(
    cell: &ArcCell,
    parser: &mut CellParser,
    first_ref: usize,
) -> Result<Option<ArcCell>, TonCellError> {
    if parser.remaining_bits() == 0 {
        return Err(TonCellError::cell_parser_error("Missing payload selector"));
    }
    let payload = if parser.load_bit()? {
        parser.ensure_empty()?;
        cell.expect_reference_count(first_ref + 1)?;
        cell.reference(first_ref)?.clone()
    } else {
        let refs = cell
            .references
            .get(first_ref..)
            .ok_or_else(|| TonCellError::cell_parser_error("Missing message references"))?;
        if parser.remaining_bits() == 0 && refs.is_empty() {
            return Ok(None);
        }
        CellBuilder::new()
            .store_remaining_bits(parser)?
            .store_references(refs)?
            .build()?
            .to_arc()
    };
    if payload.is_exotic() {
        return Err(TonCellError::cell_parser_error(
            "Expected an ordinary payload",
        ));
    }
    Ok((payload.bit_len != 0 || !payload.references.is_empty()).then_some(payload))
}

fn describe_payload(bytes: &[u8], bits: usize, refs: &[ArcCell]) -> String {
    let mut text = hex::encode(bytes);
    if bits % 8 != 0 {
        text.push_str(&format!(" ({bits} bits)"));
    }
    for child in refs {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&format!("Ref hash: {}", hex::encode(child.cell_hash())));
    }
    text
}

fn describe_cell(cell: &ArcCell) -> Result<String, TonCellError> {
    let bytes = cell.parser().load_bits(cell.bit_len)?;
    Ok(describe_payload(&bytes, cell.bit_len, &cell.references))
}

fn read_custom_payload(
    cell: &ArcCell,
    parser: &mut CellParser,
) -> Result<Option<String>, TonCellError> {
    if parser.load_bit()? {
        Ok(Some(describe_cell(cell.reference(0)?)?))
    } else {
        Ok(None)
    }
}

fn read_forward_payload(
    cell: &ArcCell,
    parser: &mut CellParser,
    first_ref: usize,
) -> Result<(Option<String>, Option<String>), TonCellError> {
    let Some(payload) = read_payload(cell, parser, first_ref)? else {
        return Ok((None, None));
    };
    let raw = describe_cell(&payload)?;
    let comment = Comment::parse(&payload).ok();
    Ok((Some(raw), comment))
}

#[derive(Clone, Debug, Serialize)]
pub struct InternalMessage {
    pub op_code: String,
    pub action: Option<String>,
    pub operation: Operation,
}

#[derive(Clone, Debug, Serialize)]
pub enum Operation {
    Comment(Comment),
    JettonMessage(JettonMessage),
    NFTMessage(NFTMessage),
    OtherMessage(OtherMessage),
}

fn infer_action(op_code: u32) -> Option<String> {
    match op_code {
        JETTON_TRANSFER => Some("Jetton Transfer".to_string()),
        NFT_TRANSFER => Some("NFT Transfer".to_string()),
        _ => None,
    }
}

impl ParseCell for InternalMessage {
    fn parse(cell: &ArcCell) -> Result<Self, TonCellError>
    where
        Self: Sized,
    {
        cell.parse(|parser| {
            if parser.remaining_bits() < 32 {
                return Err(TonCellError::cell_parser_error("Incomplete message opcode"));
            }
            let op_code = parser.load_u32(32)?;
            match op_code {
                JETTON_TRANSFER => Ok(Self {
                    op_code: format!("{op_code:x}"),
                    action: infer_action(op_code),
                    operation: Operation::JettonMessage(JettonMessage::parse(cell)?),
                }),
                NFT_TRANSFER => Ok(Self {
                    op_code: format!("{op_code:x}"),
                    action: infer_action(op_code),
                    operation: Operation::NFTMessage(NFTMessage::parse(cell)?),
                }),
                0x00000000 => {
                    let comment = Comment::parse(cell)?;
                    Ok(Self {
                        op_code: format!("{op_code:x}"),
                        action: None,
                        operation: Operation::Comment(comment),
                    })
                }
                _ => {
                    let bits = parser.remaining_bits();
                    Ok(Self {
                        op_code: format!("0x{op_code:08x}"),
                        action: Some("Contract Call".into()),
                        operation: Operation::OtherMessage(OtherMessage {
                            payload: describe_payload(
                                &parser.load_bits(bits)?,
                                bits,
                                &cell.references,
                            ),
                        }),
                    })
                }
            }
        })
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct OtherMessage {
    pub payload: String,
}

pub type Comment = String;

impl ParseCell for Comment {
    fn parse(cell: &ArcCell) -> Result<Self, TonCellError>
    where
        Self: Sized,
    {
        let mut part = cell;
        let mut parser = part.parser();
        if parser.remaining_bits() < 32 || parser.load_u32(32)? != 0 {
            return Err(TonCellError::CellParserError(
                "payload is not a comment".into(),
            ));
        }
        let mut bytes = Vec::new();
        loop {
            let bits = parser.remaining_bits();
            if part.is_exotic() || bits % 8 != 0 || part.references.len() > 1 {
                return Err(TonCellError::cell_parser_error("Invalid comment cell"));
            }
            bytes.extend(parser.load_bytes(bits / 8)?);
            let Some(next) = part.references.first() else {
                break;
            };
            part = next;
            parser = part.parser();
        }
        String::from_utf8(bytes)
            .map_err(|_| TonCellError::CellParserError("payload is not a comment".into()))
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use anyhow::Result;

    use super::nft::NFT_TRANSFER;
    use super::traits::ParseCell;
    use super::{infer_action, Comment, InternalMessage, Operation};
    use crate::vendor::cell::{ArcCell, CellBuilder, TonCellError};
    use crate::vendor::message::JETTON_TRANSFER;

    fn build_utf8_cell(payload: &str, child: Option<&ArcCell>) -> Result<ArcCell, TonCellError> {
        let mut builder = CellBuilder::new();
        builder.store_string(payload)?;
        if let Some(child) = child {
            builder.store_reference(child)?;
        }
        Ok(builder.build()?.to_arc())
    }

    fn build_internal_comment_cell(
        payload: &str,
        child: Option<&ArcCell>,
    ) -> Result<ArcCell, TonCellError> {
        let mut builder = CellBuilder::new();
        builder.store_u32(32, 0)?;
        builder.store_string(payload)?;
        if let Some(child) = child {
            builder.store_reference(child)?;
        }
        Ok(builder.build()?.to_arc())
    }

    fn assert_invalid_comment_error(cell: &ArcCell) {
        let err = Comment::parse(cell).unwrap_err();
        assert!(
            matches!(err, TonCellError::CellParserError(ref message) if message == "payload is not a comment")
                || matches!(err, TonCellError::NonEmptyReader(_))
        );
    }

    #[test]
    fn test_infer_action_known_and_unknown() {
        assert_eq!(
            infer_action(JETTON_TRANSFER).as_deref(),
            Some("Jetton Transfer")
        );
        assert_eq!(infer_action(NFT_TRANSFER).as_deref(), Some("NFT Transfer"));
        assert_eq!(infer_action(0xDEADBEEF), None);
    }

    #[test]
    fn test_parse_internal_comment_with_child_chain() -> Result<()> {
        let tail = build_utf8_cell("world", None)?;
        let mid = build_utf8_cell(" ", Some(&tail))?;
        let root = build_internal_comment_cell("hello", Some(&mid))?;

        let parsed = InternalMessage::parse(&root)?;
        assert_eq!(parsed.op_code, "0");
        assert_eq!(parsed.action, None);

        match parsed.operation {
            Operation::Comment(comment) => assert_eq!(comment, "hello world"),
            _ => panic!("expected comment operation"),
        }

        Ok(())
    }

    #[test]
    fn test_parse_internal_other_message() -> Result<()> {
        let mut builder = CellBuilder::new();
        builder.store_u32(32, 0x12345678)?;
        builder.store_slice(&[0xAA, 0xBB, 0xCC])?;
        let cell = builder.build()?.to_arc();

        let parsed = InternalMessage::parse(&cell)?;
        assert_eq!(parsed.op_code, "0x12345678");
        assert_eq!(parsed.action.as_deref(), Some("Contract Call"));

        match parsed.operation {
            Operation::OtherMessage(other) => assert_eq!(other.payload, "aabbcc"),
            _ => panic!("expected other message operation"),
        }

        Ok(())
    }

    #[test]
    fn test_parse_comment_success() -> Result<()> {
        let cell = build_internal_comment_cell("memo", None)?;
        let comment = Comment::parse(&cell)?;
        assert_eq!(comment, "memo");
        Ok(())
    }

    #[test]
    fn test_parse_comment_rejects_short_payload() -> Result<()> {
        let mut builder = CellBuilder::new();
        builder.store_u8(8, 0xFF)?;
        let cell = builder.build()?.to_arc();
        assert_invalid_comment_error(&cell);
        Ok(())
    }

    #[test]
    fn test_parse_comment_rejects_non_zero_opcode() -> Result<()> {
        let mut builder = CellBuilder::new();
        builder.store_u32(32, 1)?;
        let cell = builder.build()?.to_arc();
        assert_invalid_comment_error(&cell);
        Ok(())
    }

    #[test]
    fn test_parse_comment_rejects_invalid_utf8() -> Result<()> {
        let mut builder = CellBuilder::new();
        builder.store_u32(32, 0)?;
        builder.store_byte(0xFF)?;
        let cell = builder.build()?.to_arc();
        assert_invalid_comment_error(&cell);
        Ok(())
    }
}
