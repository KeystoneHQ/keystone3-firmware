extern crate alloc;

use crate::addresses::address::{Address, Payload};
use crate::addresses::constants::PUBKEY_ADDRESS_PREFIX_BCH;
use crate::errors::BitcoinError;
use crate::errors::Result;
use crate::network::Network;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use bitcoin::{PubkeyHash, ScriptHash};
use bitcoin_hashes::Hash;
use core::{fmt, str};

// Prefixes
const DASH_PREFIX: &str = "bitcoincash";

const CHARSET: &[u8; 32] = b"qpzry9x8gf2tvdw0s3jn54khce6mua7l";
const BASE58_CHARS: &[u8] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

#[rustfmt::skip]
const BASE58_DIGITS: [Option<u8>; 128] = [
    None, None, None, None, None, None, None, None,     // 0-7
    None, None, None, None, None, None, None, None,     // 8-15
    None, None, None, None, None, None, None, None,     // 16-23
    None, None, None, None, None, None, None, None,     // 24-31
    None, None, None, None, None, None, None, None,     // 32-39
    None, None, None, None, None, None, None, None,     // 40-47
    None, Some(0), Some(1), Some(2), Some(3), Some(4), Some(5), Some(6),  // 48-55
    Some(7), Some(8), None, None, None, None, None, None,     // 56-63
    None, Some(9), Some(10), Some(11), Some(12), Some(13), Some(14), Some(15), // 64-71
    Some(16), None, Some(17), Some(18), Some(19), Some(20), Some(21), None,     // 72-79
    Some(22), Some(23), Some(24), Some(25), Some(26), Some(27), Some(28), Some(29), // 80-87
    Some(30), Some(31), Some(32), None, None, None, None, None,     // 88-95
    None, Some(33), Some(34), Some(35), Some(36), Some(37), Some(38), Some(39), // 96-103
    Some(40), Some(41), Some(42), Some(43), None, Some(44), Some(45), Some(46), // 104-111
    Some(47), Some(48), Some(49), Some(50), Some(51), Some(52), Some(53), Some(54), // 112-119
    Some(55), Some(56), Some(57), None, None, None, None, None,     // 120-127
];

#[rustfmt::skip]
const CHARSET_REV: [Option<u8>; 128] = [
    None,     None,     None,     None,     None,     None,     None,     None,
    None,     None,     None,     None,     None,     None,     None,     None,
    None,     None,     None,     None,     None,     None,     None,     None,
    None,     None,     None,     None,     None,     None,     None,     None,
    None,     None,     None,     None,     None,     None,     None,     None,
    None,     None,     None,     None,     None,     None,     None,     None,
    Some(15), None,     Some(10), Some(17), Some(21), Some(20), Some(26), Some(30),
    Some(7),  Some(5),  None,     None,     None,     None,     None,     None,
    None,     Some(29), None,     Some(24), Some(13), Some(25), Some(9),  Some(8),
    Some(23), None,     Some(18), Some(22), Some(31), Some(27), Some(19), None,
    Some(1),  Some(0),  Some(3),  Some(16), Some(11), Some(28), Some(12), Some(14),
    Some(6),  Some(4),  Some(2),  None,     None,     None,     None,     None,
    None,     Some(29),  None,    Some(24), Some(13), Some(25), Some(9),  Some(8),
    Some(23), None,     Some(18), Some(22), Some(31), Some(27), Some(19), None,
    Some(1),  Some(0),  Some(3),  Some(16), Some(11), Some(28), Some(12), Some(14),
    Some(6),  Some(4),  Some(2),  None,     None,     None,     None,     None,
];

// Version byte flags
#[allow(dead_code)]
mod version_byte_flags {
    pub const TYPE_P2PKH: u8 = 0x00;
    pub const TYPE_P2SH: u8 = 0x08;
    // The receiver can hold CashTokens. The script is that of the plain type.
    pub const TYPE_TOKEN_P2PKH: u8 = 0x10;
    pub const TYPE_TOKEN_P2SH: u8 = 0x18;

    pub const SIZE_160: u8 = 0x00;
    pub const SIZE_192: u8 = 0x01;
    pub const SIZE_224: u8 = 0x02;
    pub const SIZE_256: u8 = 0x03;
    pub const SIZE_320: u8 = 0x04;
    pub const SIZE_384: u8 = 0x05;
    pub const SIZE_448: u8 = 0x06;
    pub const SIZE_512: u8 = 0x07;

    // Whole version bytes: type and size together, the reserved top bit clear.
    pub const P2PKH: u8 = TYPE_P2PKH | SIZE_160;
    pub const P2SH: u8 = TYPE_P2SH | SIZE_160;
    pub const P2SH32: u8 = TYPE_P2SH | SIZE_256;
    pub const TOKEN_P2PKH: u8 = TYPE_TOKEN_P2PKH | SIZE_160;
    pub const TOKEN_P2SH: u8 = TYPE_TOKEN_P2SH | SIZE_160;
    pub const TOKEN_P2SH32: u8 = TYPE_TOKEN_P2SH | SIZE_256;
}

// https://github.com/Bitcoin-ABC/bitcoin-abc/blob/2804a49bfc0764ba02ce2999809c52b3b9bb501e/src/cashaddr.cpp#L42
fn polymod(v: &[u8]) -> u64 {
    let mut c: u64 = 1;
    for d in v.iter() {
        let c0: u8 = (c >> 35) as u8;
        c = ((c & 0x0007_ffff_ffff) << 5) ^ u64::from(*d);
        if c0 & 0x01 != 0 {
            c ^= 0x0098_f2bc_8e61;
        }
        if c0 & 0x02 != 0 {
            c ^= 0x0079_b76d_99e2;
        }
        if c0 & 0x04 != 0 {
            c ^= 0x00f3_3e5f_b3c4;
        }
        if c0 & 0x08 != 0 {
            c ^= 0x00ae_2eab_e2a8;
        }
        if c0 & 0x10 != 0 {
            c ^= 0x001e_4f43_e470;
        }
    }
    c ^ 1
}

// Expand the addresses prefix for the checksum operation.
fn expand_prefix(prefix: &str) -> Vec<u8> {
    let mut ret: Vec<u8> = prefix.chars().map(|c| (c as u8) & 0x1f).collect();
    ret.push(0);
    ret
}

fn convert_bits(data: &[u8], inbits: u8, outbits: u8, pad: bool) -> Vec<u8> {
    assert!(inbits <= 8 && outbits <= 8);
    let num_bytes = (data.len() * inbits as usize).div_ceil(outbits as usize);
    let mut ret = Vec::with_capacity(num_bytes);
    let mut acc: u16 = 0; // accumulator of bits
    let mut num: u8 = 0; // num bits in acc
    let groupmask = (1 << outbits) - 1;
    for d in data.iter() {
        // We push each input chunk into a 16-bit accumulator
        acc = (acc << inbits) | u16::from(*d);
        num += inbits;
        // Then we extract all the output groups we can
        while num > outbits {
            ret.push((acc >> (num - outbits)) as u8);
            acc &= !(groupmask << (num - outbits));
            num -= outbits;
        }
    }
    if pad {
        // If there's some bits left, pad and add it
        if num > 0 {
            ret.push((acc << (outbits - num)) as u8);
        }
    } else {
        // If there's some bits left, figure out if we need to remove padding and add it
        let padding = (data.len() * inbits as usize) % outbits as usize;
        if num as usize > padding {
            ret.push((acc >> padding) as u8);
        }
    }
    ret
}

fn from_base58_str(data: &str) -> Result<Vec<u8>> {
    // 11/15 is just over log_256(58)
    let mut scratch = vec![0u8; 1 + data.len() * 11 / 15];
    // Build in base 256
    for d58 in data.bytes() {
        // Compute "X = X * 58 + next_digit" in base 256
        if d58 as usize > BASE58_DIGITS.len() {
            return Err(BitcoinError::AddressError("invalid char".to_string()));
        }
        let mut carry = match BASE58_DIGITS[d58 as usize] {
            Some(d58) => u32::from(d58),
            None => {
                return Err(BitcoinError::AddressError("invalid char".to_string()));
            }
        };
        for d256 in scratch.iter_mut().rev() {
            carry += u32::from(*d256) * 58;
            *d256 = carry as u8;
            carry /= 256;
        }
        assert_eq!(carry, 0);
    }

    // Copy leading zeroes directly
    let mut ret: Vec<u8> = data
        .bytes()
        .take_while(|&x| x == BASE58_CHARS[0])
        .map(|_| 0)
        .collect();
    // Copy rest of string
    ret.extend(scratch.into_iter().skip_while(|&x| x == 0));
    Ok(ret)
}

pub struct CashAddrCodec;

pub struct Base58Codec;

impl Base58Codec {
    pub fn decode(addr_str: &str) -> Result<Vec<u8>> {
        // Convert from base58
        let raw = from_base58_str(addr_str)?;
        let length = raw.len();
        if length != 25 {
            return Err(BitcoinError::AddressError(format!(
                "BCH addresses decode error: invalid length {length:?}"
            )));
        }
        let version_byte = raw[0];
        if version_byte != PUBKEY_ADDRESS_PREFIX_BCH {
            return Err(BitcoinError::AddressError(format!(
                "invalid version {version_byte:?}"
            )));
        };
        // Verify checksum
        let payload = &raw[0..raw.len() - 4];
        let checksum_actual = &raw[raw.len() - 4..];
        let checksum_expected = &bitcoin_hashes::sha256d::Hash::hash(payload)[0..4];
        if checksum_expected != checksum_actual {
            return Err(BitcoinError::AddressError("checksum failed".to_string()));
        }

        let body = payload[1..].to_vec();
        Ok(body)
    }
}

impl CashAddrCodec {
    pub fn encode_to_fmt(fmt: &mut fmt::Formatter, raw: Vec<u8>) -> fmt::Result {
        let encoded = CashAddrCodec::encode(raw).map_err(|_| fmt::Error)?;
        write!(fmt, "{encoded}")
    }

    pub fn encode(raw: Vec<u8>) -> Result<String> {
        Self::encode_with_type(raw, version_byte_flags::TYPE_P2PKH)
    }

    pub fn encode_p2sh(raw: Vec<u8>) -> Result<String> {
        Self::encode_with_type(raw, version_byte_flags::TYPE_P2SH)
    }

    /// Writes the form of an address that says its owner can hold CashTokens.
    pub fn encode_token_aware(address: &Address) -> Result<String> {
        let (hash, hash_flag) = match &address.payload {
            Payload::P2pkh { pubkey_hash } => (
                pubkey_hash[..].to_vec(),
                version_byte_flags::TYPE_TOKEN_P2PKH,
            ),
            Payload::P2sh { script_hash } => (
                script_hash[..].to_vec(),
                version_byte_flags::TYPE_TOKEN_P2SH,
            ),
            Payload::P2sh32 { script_hash } => {
                (script_hash.to_vec(), version_byte_flags::TYPE_TOKEN_P2SH)
            }
            Payload::Segwit { .. } => {
                return Err(BitcoinError::AddressError(
                    "no token-aware form of a witness address".to_string(),
                ))
            }
        };
        Self::encode_with_type(hash, hash_flag)
    }

    fn encode_with_type(raw: Vec<u8>, hash_flag: u8) -> Result<String> {
        // Calculate version byte
        let length = raw.len();
        let version_byte = match length {
            20 => version_byte_flags::SIZE_160,
            24 => version_byte_flags::SIZE_192,
            28 => version_byte_flags::SIZE_224,
            32 => version_byte_flags::SIZE_256,
            40 => version_byte_flags::SIZE_320,
            48 => version_byte_flags::SIZE_384,
            56 => version_byte_flags::SIZE_448,
            64 => version_byte_flags::SIZE_512,
            _ => {
                return Err(BitcoinError::AddressError(
                    "invalid version bytes".to_string(),
                ))
            }
        } | hash_flag;

        // Get prefix
        let prefix = DASH_PREFIX;

        // Convert payload to 5 bit array
        let mut payload = Vec::with_capacity(1 + raw.len());
        payload.push(version_byte);
        payload.extend(raw);
        let payload_5_bits = convert_bits(&payload, 8, 5, true);

        // Construct payload string using CHARSET
        let mut payload_str: String = payload_5_bits
            .iter()
            .map(|b| CHARSET[*b as usize] as char)
            .collect();

        // Create checksum
        let expanded_prefix = expand_prefix(prefix);
        let checksum_input = [&expanded_prefix[..], &payload_5_bits, &[0; 8][..]].concat();
        let checksum = polymod(&checksum_input);

        // Convert checksum to string
        let checksum_str: String = (0..8)
            .rev()
            .map(|i| CHARSET[((checksum >> (i * 5)) & 31) as usize] as char)
            .collect();

        payload_str.push_str(&checksum_str);
        Ok(payload_str)
    }

    /// Reads a P2PKH or 20-byte P2SH address, the types that a request of any
    /// coin may carry.
    pub fn decode(addr_str: &str) -> Result<Address> {
        let (version, hash) = Self::version_and_hash(&Self::decode_data(addr_str)?)?;
        match version {
            version_byte_flags::P2PKH | version_byte_flags::P2SH => {
                Self::address_from(version, &hash)
            }
            _ => Err(Self::invalid_version(version)),
        }
    }

    /// Reads every address type of Bitcoin Cash: also P2SH32 and the
    /// token-aware forms, which pay to the same scripts as the plain ones.
    pub fn decode_bch(addr_str: &str) -> Result<Address> {
        let data = Self::decode_data(addr_str)?;
        if !Self::has_zero_padding(&data) {
            return Err(BitcoinError::AddressError("invalid padding".to_string()));
        }
        let (version, hash) = Self::version_and_hash(&data)?;
        Self::address_from(version, &hash)
    }

    fn invalid_version(version: u8) -> BitcoinError {
        BitcoinError::AddressError(format!("invalid version {version:?}"))
    }

    // The hash types check the length: 20 bytes, or 32 for P2SH32.
    fn address_from(version: u8, hash: &[u8]) -> Result<Address> {
        let payload = match version {
            version_byte_flags::P2PKH | version_byte_flags::TOKEN_P2PKH => Payload::P2pkh {
                pubkey_hash: PubkeyHash::from_slice(hash).map_err(|_| {
                    BitcoinError::AddressError("invalid public key hash".to_string())
                })?,
            },
            version_byte_flags::P2SH | version_byte_flags::TOKEN_P2SH => Payload::P2sh {
                script_hash: ScriptHash::from_slice(hash)
                    .map_err(|_| BitcoinError::AddressError("invalid script hash".to_string()))?,
            },
            version_byte_flags::P2SH32 | version_byte_flags::TOKEN_P2SH32 => Payload::P2sh32 {
                script_hash: hash
                    .try_into()
                    .map_err(|_| BitcoinError::AddressError("invalid script hash".to_string()))?,
            },
            _ => return Err(Self::invalid_version(version)),
        };
        Ok(Address {
            payload,
            network: Network::BitcoinCash,
        })
    }

    // Fewer than 5 bits are left over after the last whole byte, and all are 0.
    fn has_zero_padding(data: &[u8]) -> bool {
        let unused_bits = data.len() * 5 % 8;
        unused_bits < 5
            && data
                .last()
                .is_none_or(|last| last.trailing_zeros() as usize >= unused_bits)
    }

    // The 5-bit groups of an address with a right checksum, without the checksum.
    fn decode_data(addr_str: &str) -> Result<Vec<u8>> {
        // Do some sanity checks on the string
        let prefix = DASH_PREFIX;
        let mut payload_chars = addr_str.chars();
        if let Some(first_char) = payload_chars.next() {
            if first_char.is_lowercase() {
                if payload_chars.any(|c| c.is_uppercase()) {
                    return Err(BitcoinError::AddressError("mixed case".to_string()));
                }
            } else if payload_chars.any(|c| c.is_lowercase()) {
                return Err(BitcoinError::AddressError("mixed case".to_string()));
            }
        } else {
            return Err(BitcoinError::AddressError("invalid length".to_string()));
        }

        // Decode payload to 5 bit array
        let payload_chars = addr_str.chars(); // Reintialize iterator here
        let payload_5_bits: Result<Vec<u8>> = payload_chars
            .map(|c| {
                let i = c as usize;
                if let Some(Some(d)) = CHARSET_REV.get(i) {
                    Ok(*d)
                } else {
                    Err(BitcoinError::AddressError("invalid char".to_string()))
                }
            })
            .collect();
        let mut payload_5_bits = payload_5_bits?;

        // Verify the checksum
        let checksum = polymod(&[&expand_prefix(prefix), &payload_5_bits[..]].concat());
        if checksum != 0 {
            return Err(BitcoinError::AddressError("invalid checksum".to_string()));
        }

        let data_len = payload_5_bits
            .len()
            .checked_sub(8)
            .ok_or_else(|| BitcoinError::AddressError("invalid length".to_string()))?;
        payload_5_bits.truncate(data_len);
        Ok(payload_5_bits)
    }

    fn version_and_hash(data: &[u8]) -> Result<(u8, Vec<u8>)> {
        // Convert from 5 bit array to byte array
        let payload = convert_bits(data, 5, 8, false);
        let (version, hash) = payload
            .split_first()
            .ok_or_else(|| BitcoinError::AddressError("invalid length".to_string()))?;
        Ok((*version, hash.to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use hex::ToHex;

    fn sample_cashaddr() -> &'static str {
        "qpm2qsznhks23z7629mms6s4cwef74vcwvy22gdx6a"
    }

    #[test]
    fn test_decode_cash_addr() {
        let addr_str = "qz65ywjm92m27wshfnew2w3us5vsgxqkxc55t9lqcw";
        let address = CashAddrCodec::decode(addr_str).unwrap();
        let script = address.script_pubkey();
        assert_eq!(
            script.encode_hex::<String>(),
            "76a914b5423a5b2ab6af3a174cf2e53a3c85190418163688ac"
        );
    }

    #[test]
    fn test_cashaddr_encode_roundtrip() {
        let address = CashAddrCodec::decode(sample_cashaddr()).unwrap();
        let pubkey_hash = match address.payload {
            Payload::P2pkh { pubkey_hash } => pubkey_hash,
            _ => panic!("expected p2pkh payload"),
        };
        let encoded = CashAddrCodec::encode(pubkey_hash.to_byte_array().to_vec()).unwrap();
        assert_eq!(encoded, sample_cashaddr());
    }

    #[test]
    fn test_cashaddr_decode_mixed_case_error() {
        let err = CashAddrCodec::decode("qPm2qsznhks23z7629mms6s4cwef74vcwvy22gdx6a");
        assert!(matches!(err, Err(BitcoinError::AddressError(_))));
    }

    #[test]
    fn test_cashaddr_decode_invalid_checksum() {
        let mut addr = sample_cashaddr().to_string();
        addr.pop();
        addr.push('z');
        let err = CashAddrCodec::decode(&addr);
        assert!(matches!(err, Err(BitcoinError::AddressError(_))));
    }

    #[test]
    fn test_expand_prefix_appends_separator() {
        let expanded = expand_prefix("bitcoincash");
        assert_eq!(expanded.last(), Some(&0));
        let expected: Vec<u8> = "bitcoincash".chars().map(|c| (c as u8) & 0x1f).collect();
        assert_eq!(&expanded[..expected.len()], expected.as_slice());
    }

    #[test]
    fn test_convert_bits_padding_behavior() {
        let data = [0xff];
        let padded = convert_bits(&data, 8, 5, true);
        assert_eq!(padded, vec![31, 28]);

        let unpadded = convert_bits(&data, 8, 5, false);
        assert_eq!(unpadded, vec![31]);
    }

    #[test]
    fn test_polymod_known_sequence() {
        let checksum = polymod(&[1, 2, 3, 4, 5]);
        assert_eq!(checksum, 34671748);
    }

    #[test]
    fn test_base58_decode_success() {
        // Legacy BCH address in base58 format
        let body = Base58Codec::decode("1BpEi6DfDAUFd7GtittLSdBeYJvcoaVggu").unwrap();
        assert_eq!(body.len(), 20);
    }

    #[test]
    fn test_base58_decode_invalid_char() {
        let err = Base58Codec::decode("1BpEi6DfDAUFd7GtittLSdBeYJvcoaVgg!");
        assert!(matches!(err, Err(BitcoinError::AddressError(_))));
    }

    #[test]
    fn test_from_base58_str_leading_zeroes() {
        let decoded = from_base58_str("1111").unwrap();
        assert_eq!(decoded, vec![0, 0, 0, 0]);
    }

    // Made with a separate implementation of the CashAddr specification.
    const PLAIN: [(&str, &str); 2] = [
        (
            "qq6wnnkrz7ykaqvxrx4hmjvayvzjzml54uyk76arx4",
            "76a91434e9cec317896e818619ab7dc99d2305216ff4af88ac",
        ),
        (
            "pq6wnnkrz7ykaqvxrx4hmjvayvzjzml54unnr46qag",
            "a91434e9cec317896e818619ab7dc99d2305216ff4af87",
        ),
    ];
    const BCH_ONLY: [(&str, &str, &str); 4] = [
        // version 0x0b, P2SH32
        (
            "p0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusufhw4dt5l",
            "aa20da9d02205498da9325f244a8d733dc5efa887267dac9252d9496e45a3e0ef90e87",
            "p0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusufhw4dt5l",
        ),
        // 0x10, token-aware P2PKH
        (
            "zq6wnnkrz7ykaqvxrx4hmjvayvzjzml54urudyn9ex",
            "76a91434e9cec317896e818619ab7dc99d2305216ff4af88ac",
            "qq6wnnkrz7ykaqvxrx4hmjvayvzjzml54uyk76arx4",
        ),
        // 0x18, token-aware P2SH
        (
            "rq6wnnkrz7ykaqvxrx4hmjvayvzjzml54u5est5xzm",
            "a91434e9cec317896e818619ab7dc99d2305216ff4af87",
            "pq6wnnkrz7ykaqvxrx4hmjvayvzjzml54unnr46qag",
        ),
        // 0x1b, token-aware P2SH32
        (
            "r0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusumyj552d5",
            "aa20da9d02205498da9325f244a8d733dc5efa887267dac9252d9496e45a3e0ef90e87",
            "p0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusufhw4dt5l",
        ),
    ];
    // Right checksums, but no address that anything can be paid to.
    const REFUSED: [&str; 23] = [
        "q0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusuq2qp4lvw", // 0x03, 32-byte key hash
        "z0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusujeuqv749", // 0x13, the same for tokens
        "yq6wnnkrz7ykaqvxrx4hmjvayvzjzml54u2z30p036",                    // 0x20, unknown type
        "py6wnnkrz7ykaqvxrx4hmjvayvzjzml54uqqqqqqr00r7jz8",              // 0x09, 24 bytes
        "pg6wnnkrz7ykaqvxrx4hmjvayvzjzml54uqqqqqqqqqqqqq2r3xrggm",       // 0x0a, 28 bytes
        "pndf6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusuqqqqqqqqqqqqq7pycr6zw", // 0x0c, 40 bytes
        "sq6wnnkrz7ykaqvxrx4hmjvayvzjzml54u45tuk6gq", // 0x80, reserved bit
        "3Q6WNNKRZ7YKAQVXRX4HMJVAYVZJZML54UZ3KN3ENA", // 0x88, a first digit asks for capitals
        "30DF6Q3Q2JVD4YE97FZ234ENM3004ZRJVLDVJFFDJJTWGK37PMUSU5ZCA6RR4", // 0x8b, the same
        "jq6wnnkrz7ykaqvxrx4hmjvayvzjzml54uj7czcuhn", // 0x90
        "n0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusux3yurz67", // 0x9b
        "qq6wnnkrz7ykaqvxrx4hmjvayvzjzml5wza39epa",   // 0x00 with 19 bytes
        "qq6wnnkrz7ykaqvxrx4hmjvayvzjzml54uqq8a0kaj3f", // 0x00 with 21
        "pq6wnnkrz7ykaqvxrx4hmjvayvzjzml5wl36wxss",   // 0x08 with 19
        "prdf6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusu6lr2z2wy", // 0x08 with 32
        "pv6wnnkrz7ykaqvxrx4hmjvayvzjzml54uz3v6nnng", // 0x0b with 20
        "p0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmuszwu6ceqj", // 0x0b with 31
        "p0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusuqq9pj63zes", // 0x0b with 33
        "rrdf6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusugvltmth0", // 0x18 with 32
        "rv6wnnkrz7ykaqvxrx4hmjvayvzjzml54u9mlya4vm", // 0x1b with 20
        "r0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusf4jnw4uz", // 0x1b with 31
        "r0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusuqqj5yp6dl0", // 0x1b with 33
        "qqyq78nf2w",                                 // 0x00 and no hash
    ];

    #[test]
    fn test_decode_bch_all_address_types() {
        for (text, script) in PLAIN {
            for address in [
                CashAddrCodec::decode(text).unwrap(),
                CashAddrCodec::decode_bch(text).unwrap(),
            ] {
                assert_eq!(address.script_pubkey().to_hex_string(), script);
                assert_eq!(address.to_string(), text);
            }
        }
        for (text, script, shown) in BCH_ONLY {
            let address = CashAddrCodec::decode_bch(text).unwrap();
            assert_eq!(address.script_pubkey().to_hex_string(), script, "{text}");
            assert_eq!(address.to_string(), shown, "{text}");
            let upper = CashAddrCodec::decode_bch(&text.to_uppercase()).unwrap();
            assert_eq!(upper.script_pubkey(), address.script_pubkey());
        }
    }

    // The mainnet addresses of the CashTokens specification: plain, token-aware, hash.
    const SPECIFICATION: [(&str, &str, &str); 14] = [
        (
            "qr7fzmep8g7h7ymfxy74lgc0v950j3r2959lhtxxsl",
            "zr7fzmep8g7h7ymfxy74lgc0v950j3r295z4y4gq0v",
            "fc916f213a3d7f1369313d5fa30f6168f9446a2d",
        ),
        (
            "qpagr634w55t4wp56ftxx53xukhqgl24yse53qxdge",
            "zpagr634w55t4wp56ftxx53xukhqgl24ys77z7gth2",
            "7a81ea357528bab834d256635226e5ae047d5524",
        ),
        (
            "qq9l9e2dgkx0hp43qm3c3h252e9euugrfc6vlt3r9e",
            "zq9l9e2dgkx0hp43qm3c3h252e9euugrfcaxv4l962",
            "0bf2e54d458cfb86b106e388dd54564b9e71034e",
        ),
        (
            "qre24q38ghy6k3pegpyvtxahu8q8hqmxmqqn28z85p",
            "zre24q38ghy6k3pegpyvtxahu8q8hqmxmq8eeevptj",
            "f2aa822745c9ab44394048c59bb7e1c07b8366d8",
        ),
        (
            "qz7xc0vl85nck65ffrsx5wvewjznp9lflgktxc5878",
            "zz7xc0vl85nck65ffrsx5wvewjznp9lflg3p4x6pp5",
            "bc6c3d9f3d278b6a8948e06a399974853097e9fa",
        ),
        (
            "ppawqn2h74a4t50phuza84kdp3794pq3ccvm92p8sh",
            "rpawqn2h74a4t50phuza84kdp3794pq3cct3k50p0y",
            "7ae04d57f57b55d1e1bf05d3d6cd0c7c5a8411c6",
        ),
        (
            "pqv53dwyatxse2xh7nnlqhyr6ryjgfdtagkd4vc388",
            "rqv53dwyatxse2xh7nnlqhyr6ryjgfdtag38xjkhc5",
            "1948b5c4eacd0ca8d7f4e7f05c83d0c92425abea",
        ),
        (
            "prseh0a4aejjcewhc665wjqhppgwrz2lw5txgn666a",
            "rrseh0a4aejjcewhc665wjqhppgwrz2lw5vvmd5u9w",
            "e19bbfb5ee652c65d7c6b54748170850e1895f75",
        ),
        (
            "pzltaslh7xnrsxeqm7qtvh0v53n3gfk0v5wwf6d7j4",
            "rzltaslh7xnrsxeqm7qtvh0v53n3gfk0v5fy6yrcdx",
            "bebec3f7f1a6381b20df80b65deca4671426cf65",
        ),
        (
            "pvqqqqqqqqqqqqqqqqqqqqqqzg69v7ysqqqqqqqqqqqqqqqqqqqqqpkp7fqn0",
            "rvqqqqqqqqqqqqqqqqqqqqqqzg69v7ysqqqqqqqqqqqqqqqqqqqqqn9alsp2y",
            "0000000000000000000000000000123456789000000000000000000000000000",
        ),
        (
            "pdzyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3jh2p5nn",
            "rdzyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zygrpttc42c",
            "4444444444444444444444444444444444444444444444444444444444444444",
        ),
        (
            "pwyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zygsh3sujgcr",
            "rwyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zyg3zygs9zvatfpg",
            "8888888888888888888888888888888888888888888888888888888888888888",
        ),
        (
            "p0xvenxvenxvenxvenxvenxvenxvenxvenxvenxvenxvenxvenxvcm6gz4t77",
            "r0xvenxvenxvenxvenxvenxvenxvenxvenxvenxvenxvenxvenxvcff5rv284",
            "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
        ),
        (
            "p0llllllllllllllllllllllllllllllllllllllllllllllllll7x3vthu35",
            "r0llllllllllllllllllllllllllllllllllllllllllllllllll75zs2wagl",
            "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
        ),
    ];

    #[test]
    fn test_decode_bch_addresses_of_the_cashtokens_specification() {
        for (plain, token_aware, hash) in SPECIFICATION {
            let script = match (&plain[..1], hash.len()) {
                ("q", 40) => format!("76a914{hash}88ac"),
                ("p", 40) => format!("a914{hash}87"),
                ("p", 64) => format!("aa20{hash}87"),
                _ => panic!("unexpected {plain}"),
            };
            for text in [plain, token_aware] {
                let address = CashAddrCodec::decode_bch(text).unwrap();
                assert_eq!(address.script_pubkey().to_hex_string(), script, "{text}");
                assert_eq!(address.to_string(), plain, "{text}");
                assert_eq!(
                    CashAddrCodec::encode_token_aware(&address).unwrap(),
                    token_aware
                );
            }
        }
    }

    #[test]
    fn test_decode_leaves_bch_only_types_out() {
        for (text, _, _) in BCH_ONLY {
            assert!(CashAddrCodec::decode(text).is_err(), "{text}");
        }
    }

    #[test]
    fn test_decode_refuses_unknown_versions_and_lengths() {
        for text in REFUSED {
            assert!(CashAddrCodec::decode_data(text).is_ok(), "{text}");
            assert!(CashAddrCodec::decode(text).is_err(), "{text}");
            assert!(CashAddrCodec::decode_bch(text).is_err(), "{text}");
        }
    }

    #[test]
    fn test_decode_bch_refuses_wrong_padding() {
        for text in [
            // The hashes of BCH_ONLY and right checksums, but a padding bit is set.
            "p0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusa65h75g87",
            "zq6wnnkrz7ykaqvxrx4hmjvayvzjzml54asl502x28",
            "zq6wnnkrz7ykaqvxrx4hmjvayvzjzml547v6kjgrky",
            "rq6wnnkrz7ykaqvxrx4hmjvayvzjzml54a86fqd936",
            "rq6wnnkrz7ykaqvxrx4hmjvayvzjzml547mlta0qde",
            "r0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusag8tldf74",
            // One character of zeros too many.
            "p0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusuq34mv90cg",
            "zq6wnnkrz7ykaqvxrx4hmjvayvzjzml54uqqgxw8umz",
            "rq6wnnkrz7ykaqvxrx4hmjvayvzjzml54uqy9n97h84",
            "r0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusuqwkxhcfl6",
        ] {
            // Refused for the padding: the checksum is right.
            assert!(CashAddrCodec::decode_data(text).is_ok(), "{text}");
            assert!(CashAddrCodec::decode_bch(text).is_err(), "{text}");
            assert!(CashAddrCodec::decode(text).is_err(), "{text}");
        }
    }

    #[test]
    fn test_decode_refuses_text_without_data() {
        // The first one is a right checksum over nothing.
        for text in ["a5a8yrhz", "", "q", "qqqqqqq", "qqqqqqqq"] {
            assert!(CashAddrCodec::decode(text).is_err(), "{text}");
            assert!(CashAddrCodec::decode_bch(text).is_err(), "{text}");
        }
    }
}
