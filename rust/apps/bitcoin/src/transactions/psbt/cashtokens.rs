//! CashTokens: the tokens of Bitcoin Cash.
//!
//! The script field of an output that carries a token holds the token first and
//! the locking script behind it. A signature covers the token too, so what this
//! module reads is what gets signed.
//! Specification: <https://github.com/cashtokens/cashtokens>

use super::bch::invalid;
use crate::errors::Result;
use alloc::{collections::BTreeMap, vec::Vec};
use bitcoin::{
    consensus::{deserialize_partial, encode::VarInt},
    hashes::Hash,
    OutPoint, Script, Transaction, TxOut, Txid,
};
use core::fmt;

const PREFIX: u8 = 0xef;
const RESERVED: u8 = 0x80;
const HAS_COMMITMENT: u8 = 0x40;
const HAS_NFT: u8 = 0x20;
const HAS_AMOUNT: u8 = 0x10;
/// 40 bytes until the network upgrade of May 2026.
const MAX_COMMITMENT: u64 = 128;
const MAX_AMOUNT: u64 = i64::MAX as u64;

/// Pixels that a page has for all inputs or for all outputs.
const PAGE: usize = 7700;
/// Pixels of an input and of an output without its token, with every line that
/// they can have.
const INPUT: usize = 300;
const OUTPUT: usize = 170;
const LINE: usize = 30;
/// Hex digits that fit in a line at least.
const DIGITS: usize = 25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Capability {
    Immutable,
    Mutable,
    Minting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Nft<'a> {
    capability: Capability,
    commitment: &'a [u8],
}

/// The tokens in one output: fungible ones, a non-fungible one, or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Token<'a> {
    category: Txid,
    nft: Option<Nft<'a>>,
    amount: u64,
}

/// What the device shows. It cannot check the name or the decimals of a token
/// without a network, so it shows the amount as it is in the transaction.
impl fmt::Display for Token<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.amount > 0 {
            writeln!(f, "Token amount: {} base units", self.amount)?;
        }
        if let Some(nft) = &self.nft {
            let capability = match nft.capability {
                Capability::Immutable => "immutable",
                Capability::Mutable => "mutable",
                Capability::Minting => "minting",
            };
            writeln!(f, "NFT: {capability}")?;
            if !nft.commitment.is_empty() {
                writeln!(f, "NFT commitment: {}", hex::encode(nft.commitment))?;
            }
        }
        write!(f, "Token ID: {}", self.category)
    }
}

impl Token<'_> {
    /// Lines on the screen at most. A long word starts in a line of its own.
    fn lines(&self) -> usize {
        let hex = |bytes: usize| 1 + (2 * bytes).div_ceil(DIGITS);
        let amount = if self.amount > 0 { 2 } else { 0 };
        let nft = match &self.nft {
            None => 0,
            Some(nft) if nft.commitment.is_empty() => 1,
            Some(nft) => 1 + hex(nft.commitment.len()),
        };
        amount + nft + hex(Txid::LEN)
    }
}

/// Takes the script field of an output apart. A field that starts like a token
/// and is not a valid one is refused.
pub(super) fn split(field: &Script) -> Result<(Option<Token<'_>>, &Script)> {
    let mut rest = field.as_bytes();
    if rest.first() != Some(&PREFIX) {
        return Ok((None, field));
    }
    take(&mut rest, 1)?;
    let category = Txid::from_slice(take(&mut rest, 32)?)
        .map_err(|_| invalid("invalid CashTokens category"))?;
    let bitfield = take(&mut rest, 1)?[0];
    let has = |flag: u8| bitfield & flag != 0;
    let capability = match bitfield & 0x0f {
        0 => Capability::Immutable,
        1 => Capability::Mutable,
        2 => Capability::Minting,
        _ => return Err(invalid("invalid CashTokens capability")),
    };
    if has(RESERVED)
        || !(has(HAS_NFT) || has(HAS_AMOUNT))
        || (!has(HAS_NFT) && (has(HAS_COMMITMENT) || capability != Capability::Immutable))
    {
        return Err(invalid("invalid CashTokens bitfield"));
    }
    let commitment = if has(HAS_COMMITMENT) {
        let length = number(&mut rest, MAX_COMMITMENT)?;
        take(&mut rest, length as usize)?
    } else {
        &[]
    };
    let amount = if has(HAS_AMOUNT) {
        number(&mut rest, MAX_AMOUNT)?
    } else {
        0
    };
    let nft = has(HAS_NFT).then_some(Nft {
        capability,
        commitment,
    });
    let token = Token {
        category,
        nft,
        amount,
    };
    Ok((Some(token), Script::from_bytes(rest)))
}

fn take<'a>(rest: &mut &'a [u8], length: usize) -> Result<&'a [u8]> {
    if length > rest.len() {
        return Err(invalid("truncated CashTokens prefix"));
    }
    let (taken, behind) = rest.split_at(length);
    *rest = behind;
    Ok(taken)
}

/// Reads a number from 1 to `max`, written in the shortest form.
fn number(rest: &mut &[u8], max: u64) -> Result<u64> {
    let (value, size) = deserialize_partial::<VarInt>(rest)
        .map_err(|_| invalid("invalid number in CashTokens prefix"))?;
    if !(1..=max).contains(&value.0) {
        return Err(invalid("CashTokens number out of range"));
    }
    take(rest, size)?;
    Ok(value.0)
}

/// Compares the tokens that go in with the tokens that come out. Tokens that do
/// not come out again are lost for good, so such a transaction is refused, and
/// so is one that the network would not accept because it creates tokens.
pub(super) fn check_balance(tx: &Transaction, utxos: &[&TxOut]) -> Result<()> {
    let mut categories: BTreeMap<Txid, [Vec<Token>; 2]> = BTreeMap::new();
    let spent = utxos.iter().map(|output| (0, *output));
    let created = tx.output.iter().map(|output| (1, output));
    for (side, output) in spent.chain(created) {
        if let (Some(token), _) = split(&output.script_pubkey)? {
            categories.entry(token.category).or_default()[side].push(token);
        }
    }
    for (category, [spent, created]) in &categories {
        let (before, after) = (total(spent)?, total(created)?);
        // Only the transaction that spends output 0 of the transaction with the
        // ID of the category can create it, once and with any content.
        let origin = OutPoint::new(*category, 0);
        if tx.input.iter().any(|input| input.previous_output == origin) {
            continue;
        }
        if after > before {
            return Err(invalid(
                "transaction creates CashTokens that it does not have",
            ));
        }
        if after < before {
            return Err(invalid("transaction would burn CashTokens"));
        }
        check_nfts(spent, created)?;
    }
    Ok(())
}

/// Tokens make the rows on the page long, and the user has to see all of them.
/// So a transaction with tokens is refused when it needs more than one page has.
pub(super) fn check_length(tx: &Transaction, utxos: &[&TxOut]) -> Result<()> {
    let spent = lines(utxos.iter().copied())?;
    let created = lines(&tx.output)?;
    let inputs = utxos.len() * INPUT + spent * LINE;
    let outputs = tx.output.len() * OUTPUT + created * LINE;
    if spent + created > 0 && inputs.max(outputs) > PAGE {
        return Err(invalid(
            "too many CashTokens inputs or outputs to show, use smaller transactions",
        ));
    }
    Ok(())
}

fn lines<'a>(outputs: impl IntoIterator<Item = &'a TxOut>) -> Result<usize> {
    let mut lines = 0;
    for output in outputs {
        if let (Some(token), _) = split(&output.script_pubkey)? {
            lines += token.lines();
        }
    }
    Ok(lines)
}

fn total(tokens: &[Token]) -> Result<u64> {
    tokens
        .iter()
        .try_fold(0u64, |sum, token| sum.checked_add(token.amount))
        .filter(|sum| *sum <= MAX_AMOUNT)
        .ok_or_else(|| invalid("CashTokens amount out of range"))
}

/// Every NFT has to come out again: an immutable one unchanged, a mutable one
/// with any commitment and mutable or immutable, a minting one still minting.
/// Only a minting one can create more.
fn check_nfts(spent: &[Token], created: &[Token]) -> Result<()> {
    let count = |tokens: &[Token], capability| {
        nfts(tokens)
            .filter(|nft| nft.capability == capability)
            .count()
    };
    let mut changed: Vec<&[u8]> = nfts(created)
        .filter(|nft| nft.capability == Capability::Immutable)
        .map(|nft| nft.commitment)
        .collect();
    for nft in nfts(spent).filter(|nft| nft.capability == Capability::Immutable) {
        let same = changed
            .iter()
            .position(|commitment| *commitment == nft.commitment)
            .ok_or_else(|| invalid("transaction would burn a CashTokens NFT"))?;
        changed.swap_remove(same);
    }
    let minting = count(spent, Capability::Minting);
    let minting_after = count(created, Capability::Minting);
    let mutable = count(spent, Capability::Mutable);
    let mutable_after = count(created, Capability::Mutable) + changed.len();
    if minting_after < minting || mutable_after < mutable {
        return Err(invalid("transaction would burn a CashTokens NFT"));
    }
    if minting == 0 && (minting_after > 0 || mutable_after > mutable) {
        return Err(invalid(
            "transaction creates a CashTokens NFT without the right to",
        ));
    }
    Ok(())
}

fn nfts<'a>(tokens: &'a [Token<'a>]) -> impl Iterator<Item = Nft<'a>> + 'a {
    tokens.iter().filter_map(|token| token.nft)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::{String, ToString};
    use bitcoin::{absolute::LockTime, transaction::Version, Amount, ScriptBuf, TxIn};

    const SCRIPT: &str = "76a91476a04053bda0a88bda5177b86a15c3b29f55987388ac";

    /// A token of the category `id` (one byte repeated) in front of a script.
    /// `rest` is what follows the category: bitfield, commitment, amount.
    fn field(id: &str, rest: &str) -> ScriptBuf {
        ScriptBuf::from_hex(&format!("ef{}{rest}{SCRIPT}", id.repeat(32))).unwrap()
    }

    fn message<T: fmt::Debug>(result: Result<T>) -> String {
        result.unwrap_err().to_string()
    }

    #[test]
    fn reads_and_shows_tokens() {
        let long = "cc".repeat(128);
        for (rest, shown) in [
            ("1001", "Token amount: 1 base units\n"),
            ("10fc", "Token amount: 252 base units\n"),
            ("10fdfd00", "Token amount: 253 base units\n"),
            ("10fe00000100", "Token amount: 65536 base units\n"),
            (
                "10ffffffffffffffff7f",
                "Token amount: 9223372036854775807 base units\n",
            ),
            ("20", "NFT: immutable\n"),
            ("21", "NFT: mutable\n"),
            ("22", "NFT: minting\n"),
            ("6001cc", "NFT: immutable\nNFT commitment: cc\n"),
            (
                "7202ccddfdffff",
                "Token amount: 65535 base units\nNFT: minting\nNFT commitment: ccdd\n",
            ),
            (
                &format!("6080{long}"),
                &format!("NFT: immutable\nNFT commitment: {long}\n"),
            ),
        ] {
            let field = field("bb", rest);
            let (token, script) = split(&field).unwrap();
            assert_eq!(script.to_hex_string(), SCRIPT, "{rest}");
            assert_eq!(
                token.unwrap().to_string(),
                format!("{shown}Token ID: {}", "bb".repeat(32))
            );
        }
        // The ID is written like the ID of the transaction that it comes from.
        let id = "1234567890000000000000000000000000000000000000000000000987654321";
        let field = ScriptBuf::from_hex(&format!(
            "ef21436587090000000000000000000000000000000000000000000090785634121001{SCRIPT}"
        ))
        .unwrap();
        let token = split(&field).unwrap().0.unwrap();
        assert_eq!(token.category.to_string(), id);
        // No token.
        for script in [SCRIPT, "", "6a"] {
            let script = ScriptBuf::from_hex(script).unwrap();
            assert_eq!(split(&script).unwrap(), (None, script.as_script()));
        }
    }

    /// What follows the category in the invalid prefixes of the specification,
    /// and at the end a commitment without an NFT that is complete otherwise.
    #[rustfmt::skip]
    const BROKEN: &[&str] = &[
        "00", "80", "a0", "9001", "23", "24", "25", "26", "27", "28", "29", "2a", "2b", "2c",
        "2d", "2e", "2f", "1101", "1201", "40", "5001", "60", "61", "62", "60fd0100cc",
        "60fe01000000cc", "60ff0100000000000000cc", "6000", "700001", "6001", "6101", "6102cc",
        "6202cc", "10", "10fd00", "10fe000000", "10ff00000000000000", "7001cc", "7001ccfd00",
        "7001ccfe000000", "7001ccff00000000000000", "30", "1000", "3000", "10fd0100",
        "10fe01000000", "10ff0100000000000000", "30fd0100", "30fe01000000",
        "30ff0100000000000000", "10ff0000000000000080", "30ff0000000000000080",
        "5001cc01",
    ];

    #[test]
    fn refuses_broken_prefixes() {
        let category = "bb".repeat(32);
        for rest in BROKEN {
            let field = ScriptBuf::from_hex(&format!("ef{category}{rest}")).unwrap();
            assert!(split(&field).is_err(), "{rest}");
        }
        // The specification leaves the length open, the network does not.
        let long = field("bb", &format!("6081{}", "cc".repeat(129)));
        assert!(message(split(&long)).ends_with("CashTokens number out of range"));
        // Every prefix that ends too early.
        let whole = hex::decode(format!("ef{category}7202ccddfdffff")).unwrap();
        assert!(split(Script::from_bytes(&whole)).is_ok());
        for end in 1..whole.len() {
            assert!(split(Script::from_bytes(&whole[..end])).is_err(), "{end}");
        }
    }

    /// Checks a transaction with one input for each token in `spent`, one more
    /// input that spends `origin`, and one output for each token in `created`.
    fn balance(spent: &[(&str, &str)], origin: OutPoint, created: &[(&str, &str)]) -> Result<()> {
        let outputs = |tokens: &[(&str, &str)]| -> Vec<TxOut> {
            tokens
                .iter()
                .map(|(id, rest)| TxOut {
                    value: Amount::from_sat(1000),
                    script_pubkey: field(id, rest),
                })
                .collect()
        };
        let mut utxos = outputs(spent);
        utxos.push(TxOut {
            value: Amount::from_sat(1000),
            script_pubkey: ScriptBuf::from_hex(SCRIPT).unwrap(),
        });
        let input = |previous_output| TxIn {
            previous_output,
            ..Default::default()
        };
        let mut inputs: Vec<TxIn> = (1..utxos.len() as u32)
            .map(|vout| input(OutPoint::new(Txid::all_zeros(), vout)))
            .collect();
        inputs.push(input(origin));
        let tx = Transaction {
            version: Version::TWO,
            lock_time: LockTime::ZERO,
            input: inputs,
            output: outputs(created),
        };
        check_balance(&tx, &utxos.iter().collect::<Vec<_>>())
    }

    #[test]
    fn tokens_that_go_in_must_come_out() {
        const BURN: &str = "would burn CashTokens";
        const BURN_NFT: &str = "would burn a CashTokens NFT";
        const CREATE: &str = "creates CashTokens that it does not have";
        const CREATE_NFT: &str = "creates a CashTokens NFT without the right to";
        const MAX: &str = "10ffffffffffffffff7f";
        type Side = &'static [&'static str];
        let table: &[(Side, Side, Option<&str>)] = &[
            (&[], &[], None),
            // Fungible tokens, one less and one more.
            (&["1064"], &["1064"], None),
            (&["1064"], &["1063"], Some(BURN)),
            (&["1064"], &["1065"], Some(CREATE)),
            (&["1032", "1032"], &["1001", "1063"], None),
            (&["1032", "1032"], &["1001", "1062"], Some(BURN)),
            (&["1032", "1032"], &["1001", "1064"], Some(CREATE)),
            (&["1001"], &[], Some(BURN)),
            (&[], &["1001"], Some(CREATE)),
            (&[MAX], &[MAX], None),
            (&[MAX, "1001"], &[MAX, "1001"], Some("amount out of range")),
            // The amount next to an NFT counts like any other.
            (&["7001cc05"], &["6001cc", "1005"], None),
            (&["7001cc05"], &["6001cc"], Some(BURN)),
            (&["7001cc05"], &["1005"], Some(BURN_NFT)),
            // Immutable: unchanged, once for once.
            (&["6001cc"], &["6001cc"], None),
            (&["6001cc"], &["6001cd"], Some(BURN_NFT)),
            (&["6001cc"], &["20"], Some(BURN_NFT)),
            (&["6001cc"], &["6101cc"], Some(BURN_NFT)),
            (&["6001cc"], &[], Some(BURN_NFT)),
            (&["6001cc", "6001cc"], &["6001cc"], Some(BURN_NFT)),
            (&["6001cc"], &["6001cc", "6001cc"], Some(CREATE_NFT)),
            (&["6001cc", "6001cd"], &["6001cd", "6001cc"], None),
            (&[], &["20"], Some(CREATE_NFT)),
            // Mutable: any commitment, may become immutable.
            (&["6101cc"], &["6101cd"], None),
            (&["6101cc"], &["6001cd"], None),
            (&["6101cc", "6001cc"], &["6001cc", "6001cd"], None),
            (&["6101cc", "6001cc"], &["6001cc"], Some(BURN_NFT)),
            (&["6101cc"], &[], Some(BURN_NFT)),
            (&["6101cc"], &["21", "20"], Some(CREATE_NFT)),
            (&["6101cc"], &["22"], Some(BURN_NFT)),
            (&["6101cc"], &["21", "22"], Some(CREATE_NFT)),
            // Minting: creates any NFT and has to stay.
            (&["22"], &["22"], None),
            (&["22"], &["22", "22", "21", "6001cc"], None),
            (&["22"], &["21"], Some(BURN_NFT)),
            (&["22"], &[], Some(BURN_NFT)),
            (&["22", "22"], &["22"], Some(BURN_NFT)),
            (&["22", "21"], &["22"], Some(BURN_NFT)),
            (&["22", "6001cc"], &["22", "6001cd"], Some(BURN_NFT)),
            (&["22"], &["22", "1001"], Some(CREATE)),
        ];
        let elsewhere = OutPoint::new(Txid::from_byte_array([0xbb; 32]), 1);
        for (spent, created, expected) in table {
            let of = |tokens: &[&'static str]| -> Vec<(&str, &str)> {
                tokens.iter().map(|rest| ("bb", *rest)).collect()
            };
            let result = balance(&of(spent), elsewhere, &of(created));
            match expected {
                None => assert_eq!(result, Ok(()), "{spent:?} {created:?}"),
                Some(text) => assert!(
                    message(result).ends_with(text),
                    "{spent:?} {created:?} {text}"
                ),
            }
        }
        // One category does not stand in for another.
        let both = [("bb", "1001"), ("cc", "1002")];
        let swapped = [("bb", "1002"), ("cc", "1001")];
        assert_eq!(balance(&both, elsewhere, &both), Ok(()));
        assert!(balance(&both, elsewhere, &swapped).is_err());
        assert!(balance(&[("bb", "20")], elsewhere, &[("cc", "20")]).is_err());
    }

    #[test]
    fn everything_must_fit_on_the_page() {
        let length = |spent: &[&str], created: &[&str]| {
            let output = |rest: &&str| TxOut {
                value: Amount::from_sat(1000),
                script_pubkey: match *rest {
                    "" => ScriptBuf::from_hex(SCRIPT).unwrap(),
                    rest => field("bb", rest),
                },
            };
            let utxos: Vec<TxOut> = spent.iter().map(output).collect();
            let tx = Transaction {
                version: Version::TWO,
                lock_time: LockTime::ZERO,
                input: Vec::new(),
                output: created.iter().map(output).collect(),
            };
            check_length(&tx, &utxos.iter().collect::<Vec<_>>())
        };
        let long = format!("6080{}", "cc".repeat(128));
        for (row, inputs, outputs) in [("1001", 16, 22), ("20", 17, 24), (&*long, 9, 11)] {
            assert_eq!(length(&vec![row; inputs], &vec![row; outputs]), Ok(()));
            for result in [
                length(&vec![row; inputs + 1], &[]),
                length(&[], &vec![row; outputs + 1]),
            ] {
                assert!(message(result).contains("too many CashTokens"));
            }
        }
        // Rows without a token count, too, but only next to one with a token.
        let mut rows = vec![""; 44];
        rows[0] = "1001";
        assert_eq!(length(&[], &rows), Ok(()));
        rows.push("");
        assert!(length(&[], &rows).is_err());
        assert_eq!(length(&["1001"], &[""; 45]), Ok(()));
        assert!(length(&["1001"], &[""; 46]).is_err());
        assert_eq!(length(&[""; 200], &[""; 200]), Ok(()));
    }

    #[test]
    fn only_the_origin_creates_a_category() {
        let created = [("bb", "72010105"), ("bb", "20")];
        let id = Txid::from_byte_array([0xbb; 32]);
        assert_eq!(balance(&[], OutPoint::new(id, 0), &created), Ok(()));
        assert!(balance(&[], OutPoint::new(id, 1), &created).is_err());
        let other = Txid::from_byte_array([0xbc; 32]);
        assert!(balance(&[], OutPoint::new(other, 0), &created).is_err());
        // Its amounts together have to stay below 2^63, too.
        let max = ("bb", "10ffffffffffffffff7f");
        assert_eq!(balance(&[], OutPoint::new(id, 0), &[max]), Ok(()));
        assert!(balance(&[], OutPoint::new(id, 0), &[max, ("bb", "1001")]).is_err());
    }
}
