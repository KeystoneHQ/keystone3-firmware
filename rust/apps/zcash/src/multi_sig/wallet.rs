//! Importing and exporting a ZIP 48 multi-sig wallet as a [BIP 389] multipath descriptor.
//!
//! `zip48::FullViewingKey::multipath_descriptor` emits
//! `sh(sortedmulti(k,<KEY_INFO>/<0;1>/*,…))`, and this reads that back. The wrapper is
//! fixed by ZIP 48 — the only wallet descriptor template a standard `FullViewingKey`
//! admits — so parsing it is a matter of checking the shape and handing each key
//! expression to `zip48::AccountPubKey::parse_key_info_expression`, which is what
//! actually validates the derivation, the network and the key.
//!
//! A trailing [BIP 380] checksum is optional, as coordinators differ on whether they
//! append one, but when present it must match.
//!
//! [BIP 380]: https://github.com/bitcoin/bips/blob/master/bip-0380.mediawiki#checksum
//! [BIP 389]: https://github.com/bitcoin/bips/blob/master/bip-0389.mediawiki

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use zcash_vendor::zcash_protocol::consensus;

use crate::{multi_sig::MultiSigWallet, ZcashError};

const DESCRIPTOR_PREFIX: &str = "sh(sortedmulti(";
const DESCRIPTOR_SUFFIX: &str = "))";
/// The BIP 389 multipath suffix ZIP 48 uses: external chain then internal chain.
const MULTIPATH_SUFFIX: &str = "/<0;1>/*";

/// The characters a descriptor may contain, ordered so that each one’s position encodes a
/// 5-bit symbol and a group number.
const CHECKSUM_INPUT_CHARSET: &str =
    "0123456789()[],'/*abcdefgh@:$%{}IJKLMNOPQRSTUVWXYZ&+-.;<=>?!^_|~ijklmnopqrstuvwxyzABCDEFGH`#\"\\ ";
/// The bech32 character set the checksum is written in.
const CHECKSUM_CHARSET: &[u8; 32] = b"qpzry9x8gf2tvdw0s3jn54khce6mua7l";
const CHECKSUM_GENERATOR: [u64; 5] = [
    0xf5dee51989,
    0xa9fdca3312,
    0x1bab10e32d,
    0x3706b1677a,
    0x644d626ffd,
];

/// One step of the BCH code’s polynomial reduction.
fn checksum_polymod_step(chk: u64, value: u64) -> u64 {
    let top = chk >> 35;
    let mut chk = ((chk & 0x7_ffff_ffff) << 5) ^ value;
    for (i, generator) in CHECKSUM_GENERATOR.iter().enumerate() {
        if (top >> i) & 1 == 1 {
            chk ^= generator;
        }
    }
    chk
}

/// The BIP 380 checksum of a descriptor, or `None` if it contains a character outside
/// the descriptor character set. Follows the BIP’s reference `descsum_create`, folding
/// each group of three characters’ group numbers in as one extra symbol.
fn descriptor_checksum(descriptor: &str) -> Option<String> {
    let mut chk = 1;
    let (mut groups, mut group_count) = (0, 0);
    for c in descriptor.chars() {
        let position = CHECKSUM_INPUT_CHARSET.find(c)? as u64;
        chk = checksum_polymod_step(chk, position & 31);
        groups = groups * 3 + (position >> 5);
        group_count += 1;
        if group_count == 3 {
            chk = checksum_polymod_step(chk, groups);
            (groups, group_count) = (0, 0);
        }
    }
    if group_count > 0 {
        chk = checksum_polymod_step(chk, groups);
    }
    for _ in 0..8 {
        chk = checksum_polymod_step(chk, 0);
    }
    chk ^= 1;
    Some(
        (0..8)
            .map(|i| CHECKSUM_CHARSET[((chk >> (5 * (7 - i))) & 31) as usize] as char)
            .collect(),
    )
}

/// The descriptor without its checksum, having checked the checksum if there is one.
fn strip_checksum(descriptor: &str) -> Result<&str, ZcashError> {
    match descriptor.rsplit_once('#') {
        None => Ok(descriptor),
        Some((body, checksum)) if descriptor_checksum(body).as_deref() == Some(checksum) => {
            Ok(body)
        }
        Some(_) => Err(ZcashError::MultiSigWalletParseError(
            "descriptor checksum does not match".to_string(),
        )),
    }
}

/// The threshold and participant `KEY_INFO` expressions of a multipath descriptor.
fn parse_multipath_descriptor(descriptor: &str) -> Result<(u8, Vec<String>), ZcashError> {
    let descriptor = strip_checksum(descriptor.trim())?;
    let body = descriptor
        .strip_prefix(DESCRIPTOR_PREFIX)
        .and_then(|rest| rest.strip_suffix(DESCRIPTOR_SUFFIX))
        .ok_or_else(|| {
            ZcashError::MultiSigWalletParseError(
                "descriptor is not of the form sh(sortedmulti(...))".to_string(),
            )
        })?;

    let mut fields = body.split(',');
    let threshold = fields
        .next()
        .ok_or_else(|| ZcashError::MultiSigWalletParseError("descriptor is empty".to_string()))?
        .trim()
        .parse::<u8>()
        .map_err(|_| {
            ZcashError::MultiSigWalletParseError("threshold is not a number".to_string())
        })?;

    let key_info = fields
        .map(|field| {
            let field = field.trim();
            field
                .strip_suffix(MULTIPATH_SUFFIX)
                .map(ToString::to_string)
                .ok_or_else(|| {
                    ZcashError::MultiSigWalletParseError(format!(
                        "key expression does not end in the multipath suffix {MULTIPATH_SUFFIX}: {field}"
                    ))
                })
        })
        .collect::<Result<Vec<_>, _>>()?;

    if key_info.is_empty() {
        return Err(ZcashError::MultiSigWalletParseError(
            "descriptor names no participants".to_string(),
        ));
    }

    Ok((threshold, key_info))
}

/// Reads a wallet from the BIP 389 multipath descriptor a coordinator exported.
///
/// `name` and `creator` are not carried by the descriptor — it identifies the wallet, not
/// how a user labels it — so the caller supplies them.
pub fn import_wallet_from_descriptor<P: consensus::Parameters>(
    params: &P,
    name: String,
    creator: String,
    descriptor: &str,
) -> Result<MultiSigWallet, ZcashError> {
    let (threshold, key_info) = parse_multipath_descriptor(descriptor)?;
    MultiSigWallet::from_key_info_expressions(params, name, creator, threshold, &key_info)
}

/// Whether `descriptor` reads as a ZIP 48 multi-sig wallet for this network.
///
/// Used to recognize a scanned or read file as a wallet import without committing to it.
pub fn is_valid_wallet_descriptor<P: consensus::Parameters>(params: &P, descriptor: &str) -> bool {
    import_wallet_from_descriptor(params, String::new(), String::new(), descriptor).is_ok()
}

#[cfg(test)]
mod tests {
    extern crate std;

    use alloc::{string::String, vec::Vec};

    use zcash_vendor::{
        zcash_keys::keys::transparent::zip48,
        zcash_protocol::consensus::{MainNetwork, TestNetwork},
        zip32,
    };

    use super::*;

    fn key_info<P: consensus::Parameters>(params: &P, seeds: &[[u8; 32]]) -> Vec<String> {
        seeds
            .iter()
            .map(|seed| {
                zip48::AccountPrivKey::from_seed(params, seed, zip32::AccountId::ZERO)
                    .expect("valid ZIP 48 seed")
                    .to_account_pubkey()
                    .key_info_expression(params)
            })
            .collect()
    }

    fn descriptor_2_of_2<P: consensus::Parameters>(params: &P) -> String {
        MultiSigWallet::from_key_info_expressions(
            params,
            "test".into(),
            "keystone".into(),
            2,
            &key_info(params, &[[7u8; 32], [9u8; 32]]),
        )
        .unwrap()
        .descriptor(params)
    }

    #[test]
    fn descriptor_round_trips() {
        let params = MainNetwork;
        let exported = descriptor_2_of_2(&params);
        let wallet =
            import_wallet_from_descriptor(&params, "test".into(), "keystone".into(), &exported)
                .expect("our own descriptor should import");
        assert_eq!(wallet.threshold(), 2);
        assert_eq!(wallet.total(), 2);
        assert_eq!(wallet.descriptor(&params), exported);
        assert_eq!(
            wallet.descriptor_template(),
            "sh(sortedmulti(2,@0/**,@1/**))"
        );
    }

    #[test]
    fn a_descriptor_for_another_network_is_rejected() {
        let testnet = descriptor_2_of_2(&TestNetwork);
        assert!(!is_valid_wallet_descriptor(&MainNetwork, &testnet));
        assert!(is_valid_wallet_descriptor(&TestNetwork, &testnet));
    }

    #[test]
    fn a_descriptor_with_the_wrong_wrapper_is_rejected() {
        let params = MainNetwork;
        let inner = descriptor_2_of_2(&params);
        let inner = inner
            .strip_prefix("sh(sortedmulti(")
            .unwrap()
            .strip_suffix("))")
            .unwrap();

        // ZIP 48 fixes the template, so an unsorted `multi` or a bare `wsh` is not the
        // same wallet and must not be read as one.
        for wrong in [
            format!("sh(multi({inner}))"),
            format!("wsh(sortedmulti({inner}))"),
            format!("sortedmulti({inner})"),
        ] {
            assert!(!is_valid_wallet_descriptor(&params, &wrong), "{wrong}");
        }
    }

    #[test]
    fn a_descriptor_without_the_multipath_suffix_is_rejected() {
        let params = MainNetwork;
        // A single-path descriptor names only the external chain, so importing it would
        // silently lose the ability to recognize change.
        let single_path = descriptor_2_of_2(&params).replace("/<0;1>/*", "/0/*");
        assert!(!is_valid_wallet_descriptor(&params, &single_path));
    }

    #[test]
    fn a_non_numeric_threshold_is_rejected() {
        let params = MainNetwork;
        let bad = descriptor_2_of_2(&params).replacen("sortedmulti(2,", "sortedmulti(two,", 1);
        assert!(!is_valid_wallet_descriptor(&params, &bad));
    }

    #[test]
    fn a_descriptor_with_no_participants_is_rejected() {
        assert!(!is_valid_wallet_descriptor(
            &MainNetwork,
            "sh(sortedmulti(1))"
        ));
    }

    /// A testnet 2-of-2 descriptor built from two zcash-devtool `zip48 derive-account`
    /// keys, with its BIP 380 checksum computed by the BIP’s reference Python code.
    const CHECKSUMMED_TESTNET_DESCRIPTOR: &str = "sh(sortedmulti(2,[397556c3/48'/1'/0'/133000']tpubDEHPJfMdkCaEQAbLgYKynLKuMCrLa4Ev8RCuWpM7m4iZgyQrY7hucZ6UNegmZ24VGsew34nK1b8nZx3Fg2EuyKvyiWYadeWKJnxCVpTA9av/<0;1>/*,[53b59538/48'/1'/0'/133000']tpubDFmm5grRAYaVLYGPsRiZ87cELps4wRDQ6qLySLS8ridV6gGxtPz8sjLCw9DN8hTrVGayLVebtot5fRNHPNPumy74weNM1wkehBwBn7AvMHn/<0;1>/*))#880zp4qa";

    /// The checksum vectors from BIP 380.
    #[test]
    fn descriptor_checksum_matches_bip_380() {
        assert_eq!(
            descriptor_checksum("raw(deadbeef)").as_deref(),
            Some("89f8spxm")
        );
        assert_ne!(
            descriptor_checksum("raw(deedbeef)").as_deref(),
            Some("89f8spxm")
        );
        assert_eq!(descriptor_checksum("raw(Ü)"), None);
    }

    #[test]
    fn a_descriptor_with_its_checksum_imports() {
        // Coordinators commonly append the checksum, and the device must read the
        // descriptor they export.
        assert!(is_valid_wallet_descriptor(
            &TestNetwork,
            CHECKSUMMED_TESTNET_DESCRIPTOR
        ));
    }

    #[test]
    fn a_descriptor_with_a_wrong_checksum_is_rejected() {
        let (body, _) = CHECKSUMMED_TESTNET_DESCRIPTOR.split_once('#').unwrap();
        for wrong in ["880zp4qb", "880zp4q", "880zp4qaq", ""] {
            let descriptor = format!("{body}#{wrong}");
            assert!(
                !is_valid_wallet_descriptor(&TestNetwork, &descriptor),
                "{descriptor}"
            );
        }
    }

    #[test]
    fn surrounding_whitespace_is_tolerated() {
        let params = MainNetwork;
        let padded = format!("  {}\n", descriptor_2_of_2(&params));
        assert!(is_valid_wallet_descriptor(&params, &padded));
    }
}
