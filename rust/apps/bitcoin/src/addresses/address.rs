extern crate alloc;

use crate::addresses::cashaddr::CashAddrCodec;
use crate::addresses::constants::{
    PUBKEY_ADDRESS_PREFIX_BCH, PUBKEY_ADDRESS_PREFIX_BTC, PUBKEY_ADDRESS_PREFIX_DASH,
    PUBKEY_ADDRESS_PREFIX_DASH_P2SH, PUBKEY_ADDRESS_PREFIX_DOGE, PUBKEY_ADDRESS_PREFIX_TEST,
    PUBKEY_ADDRESS_PREFIX_ZEC_BYTE0, PUBKEY_ADDRESS_PREFIX_ZEC_BYTE1, SCRIPT_ADDRESS_PREFIX_BTC,
    SCRIPT_ADDRESS_PREFIX_DOGE, SCRIPT_ADDRESS_PREFIX_LTC, SCRIPT_ADDRESS_PREFIX_LTC_P2PKH,
    SCRIPT_ADDRESS_PREFIX_TEST,
};
use crate::addresses::encoding::{
    BCHAddressEncoding, BTCAddressEncoding, DASHAddressEncoding, DOGEAddressEncoding,
    LTCAddressEncoding, ZECAddressEncoding,
};
use crate::errors::BitcoinError;
use crate::network::Network;
use alloc::string::ToString;
use bech32;
use bitcoin::blockdata::script;
use bitcoin::opcodes::all::{OP_EQUAL, OP_HASH256};
use bitcoin::script::PushBytesBuf;
use bitcoin::secp256k1::{Secp256k1, XOnlyPublicKey};
use bitcoin::{base58, ScriptBuf, TapNodeHash};
use bitcoin::{CompressedPublicKey, PublicKey};
use bitcoin::{PubkeyHash, ScriptHash};
use bitcoin::{WitnessProgram, WitnessVersion};
use bitcoin_hashes::Hash;
use core::fmt;
use core::str::FromStr;

/// What an address pays to. `bitcoin::address::AddressData` has no 32-byte
/// script hash, so P2SH32 has a variant of its own here and can never be taken
/// for a 20-byte one. Only Bitcoin Cash uses it.
#[derive(Debug, Clone, Copy)]
pub enum Payload {
    P2pkh { pubkey_hash: PubkeyHash },
    P2sh { script_hash: ScriptHash },
    P2sh32 { script_hash: [u8; 32] },
    Segwit { witness_program: WitnessProgram },
}

/// The hash of a P2SH32 output script: OP_HASH256 <32 bytes> OP_EQUAL.
pub(crate) fn p2sh32_hash(script: &script::Script) -> Option<[u8; 32]> {
    match script.as_bytes() {
        [0xaa, 0x20, hash @ .., 0x87] => hash.try_into().ok(),
        _ => None,
    }
}

#[derive(Debug)]
pub struct Address {
    pub payload: Payload,
    pub network: Network,
}

impl Address {
    #[inline]
    pub fn p2pkh(pk: &PublicKey, network: Network) -> Result<Address, BitcoinError> {
        match network {
            Network::Bitcoin
            | Network::BitcoinTestnet
            | Network::Litecoin
            | Network::Dogecoin
            | Network::BitcoinCash
            | Network::Zcash
            | Network::Dash => Ok(Address {
                network,
                payload: Payload::P2pkh {
                    pubkey_hash: pk.pubkey_hash(),
                },
            }),
            _ => Err(BitcoinError::AddressError(format!(
                "Invalid network for p2pkh {network:?}"
            ))),
        }
    }

    pub fn p2wpkh(pk: &PublicKey, network: Network) -> Result<Address, BitcoinError> {
        match network {
            Network::Bitcoin
            | Network::BitcoinTestnet
            | Network::AvaxBtcBridge
            | Network::Litecoin => {
                let payload = Payload::Segwit {
                    witness_program: WitnessProgram::p2wpkh(
                        &CompressedPublicKey::try_from(*pk).map_err(|e| {
                            BitcoinError::AddressError(format!("invalid payload for p2wpkh: {e}"))
                        })?,
                    ),
                };
                Ok(Address { network, payload })
            }
            _ => Err(BitcoinError::AddressError(format!(
                "Invalid network for p2wpkh {network:?}"
            ))),
        }
    }

    pub fn p2tr_no_script(pk: &PublicKey, network: Network) -> Result<Address, BitcoinError> {
        match network {
            Network::Bitcoin | Network::BitcoinTestnet => {
                let secp = Secp256k1::verification_only();
                let payload = Payload::Segwit {
                    witness_program: WitnessProgram::p2tr(
                        &secp,
                        XOnlyPublicKey::from(pk.inner),
                        None,
                    ),
                };
                Ok(Address { network, payload })
            }
            _ => Err(BitcoinError::AddressError(format!(
                "Invalid network for p2tr {network:?}"
            ))),
        }
    }

    pub fn p2tr(
        x_only_pubkey: &XOnlyPublicKey,
        merkle_root: Option<TapNodeHash>,
        network: Network,
    ) -> Result<Address, BitcoinError> {
        match network {
            Network::Bitcoin | Network::BitcoinTestnet => {
                let secp = Secp256k1::verification_only();
                let payload = Payload::Segwit {
                    witness_program: WitnessProgram::p2tr(&secp, *x_only_pubkey, merkle_root),
                };
                Ok(Address { network, payload })
            }
            _ => Err(BitcoinError::AddressError(format!(
                "Invalid network for p2tr {network:?}"
            ))),
        }
    }

    pub fn p2shp2wpkh(pk: &PublicKey, network: Network) -> Result<Address, BitcoinError> {
        match network {
            Network::Bitcoin | Network::BitcoinTestnet | Network::Litecoin | Network::Dogecoin => {
                let builder =
                    script::Builder::new()
                        .push_int(0)
                        .push_slice(pk.wpubkey_hash().map_err(|e| {
                            BitcoinError::AddressError(format!("invalid payload for p2shwpkh: {e}"))
                        })?);
                let script_hash = builder.as_script().script_hash();
                let payload = Payload::P2sh { script_hash };
                Ok(Address { network, payload })
            }
            _ => Err(BitcoinError::AddressError(
                "Invalid network for p2wpkh".to_string(),
            )),
        }
    }

    /// Reads the address of an output in a request for `network`. Only Bitcoin
    /// Cash knows P2SH32 and token-aware addresses.
    pub fn from_str_for(s: &str, network: &Network) -> Result<Address, BitcoinError> {
        if matches!(network, Network::BitcoinCash) {
            if let Ok(address) = CashAddrCodec::decode_bch(s) {
                return Ok(address);
            }
        }
        Address::from_str(s)
    }

    pub fn from_script(script: &script::Script, network: Network) -> Result<Address, BitcoinError> {
        if matches!(network, Network::BitcoinCash) {
            if let Some(script_hash) = p2sh32_hash(script) {
                return Ok(Address {
                    network,
                    payload: Payload::P2sh32 { script_hash },
                });
            }
        }
        if script.is_p2pkh() {
            let bytes = script.as_bytes()[3..23]
                .try_into()
                .expect("statically 20B long");
            let hash = PubkeyHash::from_byte_array(bytes);
            Ok(Address {
                network,
                payload: Payload::P2pkh { pubkey_hash: hash },
            })
        } else if script.is_p2sh() {
            let bytes = script.as_bytes()[2..22]
                .try_into()
                .expect("statically 20B long");
            let hash = ScriptHash::from_byte_array(bytes);
            Ok(Address {
                network,
                payload: Payload::P2sh { script_hash: hash },
            })
        } else if script.is_witness_program() {
            if matches!(network, Network::Dogecoin | Network::Dash) {
                return Err(BitcoinError::AddressError(
                    "no witness address format for this network".to_string(),
                ));
            }
            let opcode = script
                .first_opcode()
                .expect("is_witness_program guarantees len > 4");

            let version = WitnessVersion::try_from(opcode)
                .map_err(|e| BitcoinError::AddressError(format!("invalid witness version: {e}")))?;
            let program = WitnessProgram::new(version, &script.as_bytes()[2..])?;
            Ok(Address {
                network,
                payload: Payload::Segwit {
                    witness_program: program,
                },
            })
        } else {
            Err(BitcoinError::AddressError(
                "unrecognized script".to_string(),
            ))
        }
    }

    pub fn script_pubkey(&self) -> ScriptBuf {
        match self.payload {
            Payload::P2pkh { pubkey_hash } => ScriptBuf::new_p2pkh(&pubkey_hash),
            Payload::P2sh { script_hash } => ScriptBuf::new_p2sh(&script_hash),
            Payload::P2sh32 { script_hash } => script::Builder::new()
                .push_opcode(OP_HASH256)
                .push_slice(script_hash)
                .push_opcode(OP_EQUAL)
                .into_script(),
            Payload::Segwit { witness_program } => ScriptBuf::new_witness_program(&witness_program),
        }
    }
}

impl fmt::Display for Address {
    fn fmt(&self, fmt: &mut fmt::Formatter) -> fmt::Result {
        match self.network {
            Network::Bitcoin => {
                let encoding = BTCAddressEncoding {
                    payload: &self.payload,
                    p2pkh_prefix: PUBKEY_ADDRESS_PREFIX_BTC,
                    p2sh_prefix: SCRIPT_ADDRESS_PREFIX_BTC,
                    bech32_hrp: "bc",
                };
                encoding.fmt(fmt)
            }
            Network::BitcoinTestnet => {
                let encoding = BTCAddressEncoding {
                    payload: &self.payload,
                    p2pkh_prefix: PUBKEY_ADDRESS_PREFIX_TEST,
                    p2sh_prefix: SCRIPT_ADDRESS_PREFIX_TEST,
                    bech32_hrp: "tb",
                };
                encoding.fmt(fmt)
            }
            Network::Dash => {
                let encoding = DASHAddressEncoding {
                    payload: &self.payload,
                    p2pkh_prefix: PUBKEY_ADDRESS_PREFIX_DASH,
                    p2sh_prefix: PUBKEY_ADDRESS_PREFIX_DASH_P2SH,
                };
                encoding.fmt(fmt)
            }
            Network::Litecoin => {
                let encoding = LTCAddressEncoding {
                    payload: &self.payload,
                    p2sh_prefix: SCRIPT_ADDRESS_PREFIX_LTC,
                    p2pkh_prefix: SCRIPT_ADDRESS_PREFIX_LTC_P2PKH,
                    bech32_hrp: "ltc",
                };
                encoding.fmt(fmt)
            }
            Network::Zcash => {
                let encoding = ZECAddressEncoding {
                    payload: &self.payload,
                    p2pkh_prefix_byte0: PUBKEY_ADDRESS_PREFIX_ZEC_BYTE0,
                    p2pkh_prefix_byte1: PUBKEY_ADDRESS_PREFIX_ZEC_BYTE1,
                };
                encoding.fmt(fmt)
            }
            Network::BitcoinCash => {
                let encoding = BCHAddressEncoding {
                    payload: &self.payload,
                    p2pkh_prefix: PUBKEY_ADDRESS_PREFIX_BCH,
                };
                encoding.fmt(fmt)
            }
            Network::AvaxBtcBridge => {
                let encoding = BTCAddressEncoding {
                    payload: &self.payload,
                    p2pkh_prefix: PUBKEY_ADDRESS_PREFIX_BTC,
                    p2sh_prefix: SCRIPT_ADDRESS_PREFIX_BTC,
                    bech32_hrp: "bc",
                };
                encoding.fmt(fmt)
            }
            Network::Dogecoin => {
                let encoding = DOGEAddressEncoding {
                    payload: &self.payload,
                    p2pkh_prefix: PUBKEY_ADDRESS_PREFIX_DOGE,
                    p2sh_prefix: SCRIPT_ADDRESS_PREFIX_DOGE,
                };
                encoding.fmt(fmt)
            }
        }
    }
}

fn find_bech32_prefix(bech32: &str) -> &str {
    match bech32.rfind('1') {
        None => bech32,
        Some(sep) => bech32.split_at(sep).0,
    }
}

impl FromStr for Address {
    type Err = BitcoinError;

    fn from_str(s: &str) -> Result<Address, Self::Err> {
        let bech32_network = match find_bech32_prefix(s) {
            "bc" | "BC" => Some(Network::Bitcoin),
            "tb" | "TB" => Some(Network::BitcoinTestnet),
            "ltc" | "LTC" => Some(Network::Litecoin),
            _ => None,
        };
        let cash_addr = CashAddrCodec::decode(s);
        if cash_addr.is_ok() {
            return cash_addr;
        }
        if let Some(network) = bech32_network {
            let (_hrp, version, data) = bech32::segwit::decode(s)?;
            let version = WitnessVersion::try_from(version).expect("we know this is in range 0-16");
            let program = PushBytesBuf::try_from(data).expect("decode() guarantees valid length");
            let witness_program = WitnessProgram::new(version, program.as_bytes())?;

            return Ok(Address {
                network,
                payload: Payload::Segwit { witness_program },
            });
            // let (_, payload, variant) = bech32::decode(s)
            //     .map_err(|_e_| Self::Err::AddressError(format!("bech32 decode failed")))?;
            // if payload.is_empty() {
            //     return Err(Self::Err::AddressError(format!("empty bech32 payload")));
            // }

            // // Get the script version and program (converted from 5-bit to 8-bit)
            // let (version, program): (WitnessVersion, Vec<u8>) = {
            //     let (v, p5) = payload.split_at(1);
            //     let witness_version = WitnessVersion::try_from(v[0])
            //         .map_err(|_e| Self::Err::AddressError(format!("invalid witness version")))?;
            //     let program = bech32::FromBase32::from_base32(p5)
            //         .map_err(|_e| Self::Err::AddressError(format!("invalid base32")))?;
            //     (witness_version, program)
            // };

            // if program.len() < 2 || program.len() > 40 {
            //     return Err(Self::Err::AddressError(format!(
            //         "invalid witness program length {}",
            //         (program.len() as u8).to_string()
            //     )));
            // }

            // // Specific segwit v0 check.
            // if version == WitnessVersion::V0 && (program.len() != 20 && program.len() != 32) {
            //     return Err(Self::Err::AddressError(format!(
            //         "invalid segwit v0 program length"
            //     )));
            // }

            // // Encoding check
            // let expected = version.bech32_variant();
            // if expected != variant {
            //     return Err(Self::Err::AddressError(format!("invalid bech32 variant")));
            // }

            // return Ok(Address {
            //     payload: Payload::WitnessProgram(
            //         WitnessProgram::new(version, program)
            //             .map_err(|e| BitcoinError::AddressError(format!("{}", e)))?,
            //     ),
            //     network,
            // });
        }

        // Base58
        if s.len() > 50 {
            return Err(Self::Err::AddressError(format!(
                "invalid base58 length {}",
                (s.len() as u8)
            )));
        }
        let data = base58::decode_check(s)
            .map_err(|_e| Self::Err::AddressError("invalid base58 check".to_string()))?;
        if data.len() != 21 {
            return Err(Self::Err::AddressError(format!(
                "invalid base58 length {}",
                (data.len() as u8)
            )));
        }

        let (network, payload) = match data[0] {
            PUBKEY_ADDRESS_PREFIX_BTC => {
                let pubkey_hash = PubkeyHash::from_slice(&data[1..]).map_err(|_| {
                    Self::Err::AddressError("failed to get pubkey hash".to_string())
                })?;
                (Network::Bitcoin, Payload::P2pkh { pubkey_hash })
            }
            PUBKEY_ADDRESS_PREFIX_TEST => {
                let pubkey_hash = PubkeyHash::from_slice(&data[1..]).map_err(|_| {
                    Self::Err::AddressError("failed to get pubkey hash".to_string())
                })?;
                (Network::BitcoinTestnet, Payload::P2pkh { pubkey_hash })
            }
            PUBKEY_ADDRESS_PREFIX_DASH => {
                let pubkey_hash = PubkeyHash::from_slice(&data[1..]).map_err(|_| {
                    Self::Err::AddressError("failed to get pubkey hash".to_string())
                })?;
                (Network::Dash, Payload::P2pkh { pubkey_hash })
            }
            PUBKEY_ADDRESS_PREFIX_DASH_P2SH => {
                let script_hash = ScriptHash::from_slice(&data[1..]).map_err(|_| {
                    Self::Err::AddressError("failed to get script hash".to_string())
                })?;
                (Network::Dash, Payload::P2sh { script_hash })
            }
            SCRIPT_ADDRESS_PREFIX_LTC_P2PKH => {
                let pubkey_hash = PubkeyHash::from_slice(&data[1..]).map_err(|_| {
                    Self::Err::AddressError("failed to get pubkey hash".to_string())
                })?;
                (Network::Litecoin, Payload::P2pkh { pubkey_hash })
            }
            SCRIPT_ADDRESS_PREFIX_LTC => {
                let script_hash = ScriptHash::from_slice(&data[1..]).map_err(|_| {
                    Self::Err::AddressError("failed to get script hash".to_string())
                })?;
                (Network::Litecoin, Payload::P2sh { script_hash })
            }
            SCRIPT_ADDRESS_PREFIX_BTC => {
                let script_hash = ScriptHash::from_slice(&data[1..]).map_err(|_| {
                    Self::Err::AddressError("failed to get script hash".to_string())
                })?;
                (Network::Bitcoin, Payload::P2sh { script_hash })
            }
            SCRIPT_ADDRESS_PREFIX_TEST => {
                let script_hash = ScriptHash::from_slice(&data[1..]).map_err(|_| {
                    Self::Err::AddressError("failed to get script hash".to_string())
                })?;
                (Network::BitcoinTestnet, Payload::P2sh { script_hash })
            }
            PUBKEY_ADDRESS_PREFIX_DOGE => {
                let pubkey_hash = PubkeyHash::from_slice(&data[1..]).map_err(|_| {
                    Self::Err::AddressError("failed to get pubkey hash".to_string())
                })?;
                (Network::Dogecoin, Payload::P2pkh { pubkey_hash })
            }
            SCRIPT_ADDRESS_PREFIX_DOGE => {
                let script_hash = ScriptHash::from_slice(&data[1..]).map_err(|_| {
                    Self::Err::AddressError("failed to get script hash".to_string())
                })?;
                (Network::Dogecoin, Payload::P2sh { script_hash })
            }
            _x => {
                return Err(Self::Err::AddressError(
                    "invalid address version".to_string(),
                ))
            }
        };

        Ok(Address { network, payload })
    }
}

#[cfg(test)]
mod tests {
    use crate::network::NetworkT;
    use bitcoin::secp256k1::{PublicKey as SecpPublicKey, SecretKey};

    use super::*;

    fn sample_pubkey() -> PublicKey {
        let secp = Secp256k1::new();
        let secret_key = SecretKey::from_slice(&[1u8; 32]).unwrap();
        let public_key = SecpPublicKey::from_secret_key(&secp, &secret_key);
        PublicKey::new(public_key)
    }

    #[test]
    fn test_address_btc_p2pkh() {
        let addr = Address::from_str("1BvBMSEYstWetqTFn5Au4m4GFg7xJaNVN2").unwrap();
        assert_eq!(addr.network.get_unit(), "BTC");
        assert_eq!(addr.to_string(), "1BvBMSEYstWetqTFn5Au4m4GFg7xJaNVN2");
    }

    #[test]
    fn test_address_btc_p2pkh_testnet() {
        let addr = Address::from_str("mszm85TQkAhvAigVfraWicXNnCypp1TTbH").unwrap();
        assert_eq!(addr.network.get_unit(), "tBTC");
        assert_eq!(addr.to_string(), "mszm85TQkAhvAigVfraWicXNnCypp1TTbH");
    }

    #[test]
    fn test_address_btc_p2sh() {
        let addr = Address::from_str("3J98t1WpEZ73CNmQviecrnyiWrnqRhWNLy").unwrap();
        assert_eq!(addr.network.get_unit(), "BTC");
        assert_eq!(addr.to_string(), "3J98t1WpEZ73CNmQviecrnyiWrnqRhWNLy");
    }

    #[test]
    fn test_address_btc_p2sh_testnet() {
        let addr = Address::from_str("2NCuF1UQSRXn4WTCKQRGBdUhuFtTg1VpjtK").unwrap();
        assert_eq!(addr.network.get_unit(), "tBTC");
        assert_eq!(addr.to_string(), "2NCuF1UQSRXn4WTCKQRGBdUhuFtTg1VpjtK");
    }

    #[test]
    fn test_address_btc_p2wpkh() {
        let addr = Address::from_str("bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4").unwrap();
        assert_eq!(addr.network.get_unit(), "BTC");
        assert_eq!(
            addr.to_string(),
            "bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4"
        );
    }

    #[test]
    fn test_address_btc_p2wpkh_testnet() {
        let addr = Address::from_str("tb1q6sjunnh9w9epn9z7he2dxmklgfg7x38yefmld7").unwrap();
        assert_eq!(addr.network.get_unit(), "tBTC");
        assert_eq!(
            addr.to_string(),
            "tb1q6sjunnh9w9epn9z7he2dxmklgfg7x38yefmld7"
        );
    }

    #[test]
    fn test_address_btc_p2tr() {
        let addr =
            Address::from_str("bc1p5d7rjq7g6rdk2yhzks9smlaqtedr4dekq08ge8ztwac72sfr9rusxg3297")
                .unwrap();
        assert_eq!(addr.network.get_unit(), "BTC");
        assert_eq!(
            addr.to_string(),
            "bc1p5d7rjq7g6rdk2yhzks9smlaqtedr4dekq08ge8ztwac72sfr9rusxg3297"
        );
    }

    #[test]
    fn test_address_btc_p2tr_testnet() {
        let addr =
            Address::from_str("tb1p8wpt9v4frpf3tkn0srd97pksgsxc5hs52lafxwru9kgeephvs7rqlqt9zj")
                .unwrap();
        assert_eq!(addr.network.get_unit(), "tBTC");
        assert_eq!(
            addr.to_string(),
            "tb1p8wpt9v4frpf3tkn0srd97pksgsxc5hs52lafxwru9kgeephvs7rqlqt9zj"
        );
    }

    #[test]
    fn test_address_ltc_p2wpkh() {
        let addr = Address::from_str("ltc1qum864wd9nwsc0u9ytkctz6wzrw6g7zdn08yddf").unwrap();
        assert_eq!(addr.network.get_unit(), "LTC");
        assert_eq!(
            addr.to_string(),
            "ltc1qum864wd9nwsc0u9ytkctz6wzrw6g7zdn08yddf"
        );
    }

    #[test]
    fn test_address_ltc_p2sh() {
        let addr = Address::from_str("MR5Hu9zXPX3o9QuYNJGft1VMpRP418QDfW").unwrap();
        assert_eq!(addr.network.get_unit(), "LTC");
        assert_eq!(addr.to_string(), "MR5Hu9zXPX3o9QuYNJGft1VMpRP418QDfW");
    }

    #[test]
    fn test_address_ltc_p2pkh() {
        let addr = Address::from_str("LhyLNfBkoKshT7R8Pce6vkB9T2cP2o84hx").unwrap();
        assert_eq!(addr.network.get_unit(), "LTC");
        assert_eq!(addr.to_string(), "LhyLNfBkoKshT7R8Pce6vkB9T2cP2o84hx");
    }

    #[test]
    fn test_address_bch() {
        let addr = Address::from_str("qpm2qsznhks23z7629mms6s4cwef74vcwvy22gdx6a").unwrap();
        assert_eq!(addr.network.get_unit(), "BCH");
        assert_eq!(
            addr.to_string(),
            "qpm2qsznhks23z7629mms6s4cwef74vcwvy22gdx6a"
        );
    }

    #[test]
    fn test_address_dash_p2wpkh() {
        let addr = Address::from_str("XdAUmwtig27HBG6WfYyHAzP8n6XC9jESEw").unwrap();
        assert_eq!(addr.network.get_unit(), "DASH");
        assert_eq!(addr.to_string(), "XdAUmwtig27HBG6WfYyHAzP8n6XC9jESEw");
    }

    #[test]
    fn test_address_dash_p2sh() {
        let addr = Address::from_str("7qd1hqQqZzMRaJA5drqkpEZL41s3JktRuZ").unwrap();
        assert_eq!(addr.network.get_unit(), "DASH");
        assert_eq!(addr.to_string(), "7qd1hqQqZzMRaJA5drqkpEZL41s3JktRuZ");
    }

    #[test]
    fn test_find_bech32_prefix_variants() {
        assert_eq!(
            find_bech32_prefix("bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4"),
            "bc"
        );
        assert_eq!(find_bech32_prefix("nobech32prefix"), "nobech32prefix");
    }

    #[test]
    fn test_address_from_script_roundtrip_p2pkh() {
        let addr = Address::from_str("1BvBMSEYstWetqTFn5Au4m4GFg7xJaNVN2").unwrap();
        let expected = addr.to_string();
        let network = addr.network.clone();
        let script = addr.script_pubkey();

        let reconstructed = Address::from_script(&script, network).unwrap();
        assert_eq!(reconstructed.to_string(), expected);
    }

    #[test]
    fn test_address_from_script_roundtrip_p2sh() {
        let addr = Address::from_str("3J98t1WpEZ73CNmQviecrnyiWrnqRhWNLy").unwrap();
        let expected = addr.to_string();
        let network = addr.network.clone();
        let script = addr.script_pubkey();

        let reconstructed = Address::from_script(&script, network).unwrap();
        assert_eq!(reconstructed.to_string(), expected);
    }

    #[test]
    fn test_address_from_script_roundtrip_segwit() {
        let addr = Address::from_str("bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4").unwrap();
        let expected = addr.to_string();
        let network = addr.network.clone();
        let script = addr.script_pubkey();

        let reconstructed = Address::from_script(&script, network).unwrap();
        assert_eq!(reconstructed.to_string(), expected);
    }

    #[test]
    fn test_address_from_script_unrecognized() {
        let script = ScriptBuf::from_bytes(vec![0x51]); // OP_1
        let err = Address::from_script(&script, Network::Bitcoin).unwrap_err();
        assert!(matches!(err, BitcoinError::AddressError(_)));
    }

    #[test]
    fn test_address_p2pkh_invalid_network() {
        let pk = sample_pubkey();
        let result = Address::p2pkh(&pk, Network::AvaxBtcBridge);
        assert!(matches!(result, Err(BitcoinError::AddressError(_))));
    }

    #[test]
    fn test_address_p2wpkh_invalid_network() {
        let pk = sample_pubkey();
        let result = Address::p2wpkh(&pk, Network::BitcoinCash);
        assert!(matches!(result, Err(BitcoinError::AddressError(_))));
    }

    #[test]
    fn test_address_parse_invalid_base58_length() {
        let long_address = "1".repeat(51);
        let err = Address::from_str(&long_address);
        assert!(matches!(err, Err(BitcoinError::AddressError(_))));
    }

    #[test]
    fn test_address_p2tr_no_script_invalid_network() {
        let pk = sample_pubkey();
        let result = Address::p2tr_no_script(&pk, Network::Litecoin);
        assert!(matches!(result, Err(BitcoinError::AddressError(_))));
    }

    const P2SH32: &str = "p0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusufhw4dt5l";
    const P2SH32_SCRIPT: &str =
        "aa20da9d02205498da9325f244a8d733dc5efa887267dac9252d9496e45a3e0ef90e87";

    #[test]
    fn test_p2sh32_script_and_address_of_bitcoin_cash() {
        let script = ScriptBuf::from_hex(P2SH32_SCRIPT).unwrap();
        let address = Address::from_script(&script, Network::BitcoinCash).unwrap();
        assert!(matches!(address.payload, Payload::P2sh32 { .. }));
        assert_eq!(address.to_string(), P2SH32);
        assert_eq!(address.script_pubkey(), script);
    }

    #[test]
    fn test_p2sh32_is_unknown_to_other_networks() {
        let script = ScriptBuf::from_hex(P2SH32_SCRIPT).unwrap();
        for network in [
            Network::Bitcoin,
            Network::BitcoinTestnet,
            Network::Litecoin,
            Network::Dogecoin,
            Network::Dash,
            Network::AvaxBtcBridge,
            Network::Zcash,
        ] {
            assert!(Address::from_script(&script, network.clone()).is_err());
            let shown = Address {
                payload: Payload::P2sh32 {
                    script_hash: [1; 32],
                },
                network,
            };
            assert_eq!(shown.to_string(), "invalid payload");
        }
    }

    #[test]
    fn test_from_str_for_refuses_malformed_bitcoin_cash_addresses() {
        for text in [
            // a padding bit is set
            "p0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusa65h75g87",
            // the prefix has no place in a request, for old and new types
            "bitcoincash:qq6wnnkrz7ykaqvxrx4hmjvayvzjzml54uyk76arx4",
            "bitcoincash:p0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusufhw4dt5l",
            // reserved bit
            "sq6wnnkrz7ykaqvxrx4hmjvayvzjzml54u45tuk6gq",
        ] {
            assert!(Address::from_str_for(text, &Network::BitcoinCash).is_err());
        }
    }

    #[test]
    fn test_from_str_for_reads_new_types_for_bitcoin_cash_only() {
        let new_types = [
            P2SH32,
            "zq6wnnkrz7ykaqvxrx4hmjvayvzjzml54urudyn9ex",
            "rq6wnnkrz7ykaqvxrx4hmjvayvzjzml54u5est5xzm",
            "r0df6q3q2jvd4ye97fz234enm3004zrjvldvjffdjjtwgk37pmusumyj552d5",
        ];
        for text in new_types {
            assert!(Address::from_str_for(text, &Network::BitcoinCash).is_ok());
            assert!(Address::from_str(text).is_err(), "{text}");
            for network in [
                Network::Bitcoin,
                Network::Litecoin,
                Network::Dogecoin,
                Network::Dash,
            ] {
                assert!(Address::from_str_for(text, &network).is_err(), "{text}");
            }
        }
        // The other address types are read the same way for every network.
        for text in [
            "qq6wnnkrz7ykaqvxrx4hmjvayvzjzml54uyk76arx4",
            "pq6wnnkrz7ykaqvxrx4hmjvayvzjzml54unnr46qag",
            "1BvBMSEYstWetqTFn5Au4m4GFg7xJaNVN2",
            "3J98t1WpEZ73CNmQviecrnyiWrnqRhWNLy",
            "M7wtsL7wSHDBJVMWWhtQfTMSYYkyooAAXM",
            "XoJA8qE3N2Y3jMLEtZ3vcN42qseZ8LvFf5",
        ] {
            let before = Address::from_str(text).unwrap();
            for network in [
                Network::Bitcoin,
                Network::Litecoin,
                Network::Dogecoin,
                Network::Dash,
                Network::BitcoinCash,
            ] {
                let now = Address::from_str_for(text, &network).unwrap();
                assert_eq!(now.script_pubkey(), before.script_pubkey(), "{text}");
                assert_eq!(now.to_string(), before.to_string(), "{text}");
            }
        }
    }
}
