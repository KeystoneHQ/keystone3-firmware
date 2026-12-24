use core::str::FromStr;

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use bitcoin::bip32::{ChildNumber, DerivationPath};
#[cfg(feature = "cypherpunk")]
use zcash_vendor::orchard;
use zcash_vendor::{
    zcash_address::unified::{Encoding, Fvk, Revision, Ufvk, Uitem},
    zcash_keys::keys::UnifiedSpendingKey,
    zcash_protocol::consensus::{self, NetworkConstants},
    zip32::{self, fingerprint::SeedFingerprint},
};

use crate::algorithms::utils::ensure_valid_seed;

use crate::errors::{KeystoreError, Result};

/// The value a hardened child index names, without the hardened bit.
///
/// The inverse of `zip32::ChildIndex::hardened`, which the crate itself does not expose.
/// Total: every `ChildIndex` is hardened by construction — `hardened` asserts its
/// argument is below 2³¹ before setting the bit, and `from_index` rejects anything with
/// the bit clear — so the subtraction cannot underflow, and the result is always a value
/// `zip32::AccountId` accepts.
fn unharden(index: zip32::ChildIndex) -> u32 {
    index.index() - (1 << 31)
}

/// The ZIP 32 account path `m/32'/<coin_type>'/<account>'`, where a unified account's keys
/// live.
///
/// The path is a function of the coin type and the account, so it is written out here
/// rather than at each site that needs one. A recorded path and the key derived under it
/// can then only come to disagree in one place.
///
/// Taking the coin type rather than `consensus::Parameters` follows
/// `zcash_transparent::zip48::AccountPrivKey`, which splits `from_seed` from a
/// coin-type-taking constructor for the same reason; callers holding parameters pass
/// `params.coin_type()`.
pub fn zip32_account_path(coin_type: u32, account: zip32::AccountId) -> [zip32::ChildIndex; 3] {
    [
        zip32::ChildIndex::hardened(32),
        zip32::ChildIndex::hardened(coin_type),
        account.into(),
    ]
}

/// Why a path is not a ZIP 32 account path for the coin type it was checked against.
///
/// The arity is fixed by the argument type, so only the components can be wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zip32PathError {
    /// The purpose component is something other than ZIP 32's `32'`.
    NotZip32 { purpose: u32 },
    /// The path names a coin type, and so a network, other than the expected one.
    CoinTypeMismatch { expected: u32, actual: u32 },
    /// The account component does not name an account index.
    ///
    /// Unreachable while `unharden` is total, which makes it land exactly in the range
    /// `zip32::AccountId` accepts — but that range is another crate's invariant, and the
    /// firmware's panic handler logs and spins rather than unwinding, so a wrong
    /// assumption here would hang the device instead of failing the derivation.
    NotAnAccount { account: u32 },
}

impl core::fmt::Display for Zip32PathError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotZip32 { purpose } => write!(f, "purpose is {purpose}', not 32'"),
            Self::CoinTypeMismatch { expected, actual } => {
                write!(f, "coin type is {actual}', expected {expected}'")
            }
            Self::NotAnAccount { account } => write!(f, "{account}' is not an account index"),
        }
    }
}

/// The account a ZIP 32 account path names under `coin_type`. Retraction of
/// `zip32_account_path`, which is injective, so this recovers exactly the account that
/// produced the path.
pub fn zip32_account_from_path(
    coin_type: u32,
    path: &[zip32::ChildIndex; 3],
) -> core::result::Result<zip32::AccountId, Zip32PathError> {
    let [purpose, path_coin_type, account] = path;
    if *purpose != zip32::ChildIndex::hardened(32) {
        return Err(Zip32PathError::NotZip32 {
            purpose: unharden(*purpose),
        });
    }
    if *path_coin_type != zip32::ChildIndex::hardened(coin_type) {
        return Err(Zip32PathError::CoinTypeMismatch {
            expected: coin_type,
            actual: unharden(*path_coin_type),
        });
    }
    let account = unharden(*account);
    zip32::AccountId::try_from(account).map_err(|_| Zip32PathError::NotAnAccount { account })
}

/// A BIP 32 path as three hardened ZIP 32 child indices, or `None` if it is not three
/// components or any of them is unhardened.
fn zip32_components(path: &DerivationPath) -> Option<[zip32::ChildIndex; 3]> {
    let [purpose, coin_type, account] = <&[ChildNumber; 3]>::try_from(path.as_ref()).ok()?;
    Some([
        zip32::ChildIndex::from_index(u32::from(*purpose))?,
        zip32::ChildIndex::from_index(u32::from(*coin_type))?,
        zip32::ChildIndex::from_index(u32::from(*account))?,
    ])
}

pub fn derive_ufvk<P: consensus::Parameters>(
    params: &P,
    seed: &[u8],
    account_path: &str,
) -> Result<String> {
    ensure_non_trivial_seed(seed)?;
    let account_path = DerivationPath::from_str(account_path.to_lowercase().as_str())
        .map_err(|e| KeystoreError::DerivationError(e.to_string()))?;
    let invalid = |reason| {
        KeystoreError::DerivationError(format!("invalid account path {account_path}: {reason}"))
    };
    // `UnifiedSpendingKey::from_seed` derives under `params.coin_type()` whatever this
    // path says, so the path is checked against the same coin type — a literal 133 would
    // accept a path on testnet and then produce a key somewhere else.
    let account_index = zip32_account_from_path(
        params.coin_type(),
        &zip32_components(&account_path)
            .ok_or_else(|| invalid("not three hardened components".to_string()))?,
    )
    .map_err(|e| invalid(e.to_string()))?;
    let usk = UnifiedSpendingKey::from_seed(params, seed, account_index)
        .map_err(|e| KeystoreError::DerivationError(e.to_string()))?;
    // Canonical `librustzcash` turns on `zcash_keys/sapling` through `pczt/signer`, which
    // this firmware needs for Orchard signing. That makes
    // `UnifiedSpendingKey::to_unified_full_viewing_key` fold a Sapling key into the UFVK,
    // which would change the key every already-paired wallet knows for a given seed, and
    // advertise a Sapling receiver this firmware has no signing path for. So assemble the
    // unified container from the two pools we actually hold, exactly as `zcash_keys`'
    // own `to_ufvk` does, minus the Sapling item.
    //
    // `UnifiedFullViewingKey::new` would say the same thing, but it is gated behind
    // `zcash_keys/test-dependencies`, which does not belong in a firmware build.
    let mut items = Vec::new();
    #[cfg(feature = "cypherpunk")]
    if let Some(sk) = usk.orchard() {
        items.push(Uitem::Data(Fvk::Orchard(
            orchard::keys::FullViewingKey::from(sk).to_bytes(),
        )));
    }
    if let Some(key) = usk.transparent() {
        items.push(Uitem::Data(Fvk::P2pkh(
            key.to_account_pubkey()
                .serialize()
                .try_into()
                .expect("a BIP 44 account public key is 65 bytes"),
        )));
    }
    let ufvk = Ufvk::try_from_items(Revision::R2, items)
        .map_err(|e| KeystoreError::DerivationError(e.to_string()))?;
    Ok(ufvk.encode(&params.network_type()))
}

/// Refuses a seed the keystore never filled — what a zeroed or erased buffer holds,
/// rather than anything a mnemonic produces.
pub fn ensure_non_trivial_seed(seed: &[u8]) -> Result<()> {
    ensure_valid_seed(seed)
}

pub fn calculate_seed_fingerprint(seed: &[u8]) -> Result<[u8; 32]> {
    ensure_non_trivial_seed(seed)?;
    let sfp = SeedFingerprint::from_seed(seed).ok_or(KeystoreError::SeedError(
        "Invalid seed, cannot calculate ZIP-32 Seed Fingerprint".into(),
    ))?;
    Ok(sfp.to_bytes())
}

#[cfg(feature = "cypherpunk")]
#[cfg(test)]
mod orchard_tests {
    use super::*;
    use zcash_vendor::{
        pasta_curves::Fq,
        zcash_keys::keys::{UnifiedAddressRequest, UnifiedFullViewingKey},
        zcash_protocol::consensus::MAIN_NETWORK,
        zip32::AccountId,
    };

    use zcash_vendor::orchard::keys::{SpendAuthorizingKey, SpendingKey};
    use zcash_vendor::pasta_curves::group::ff::PrimeField;

    use hex;
    use rand_chacha_010::rand_core::SeedableRng;
    use rand_chacha_010::ChaCha8Rng;

    extern crate std;

    #[test]
    fn test_ufvk_generation_and_encoding() {
        // Test seed from which we'll derive keys
        let seed = hex::decode("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f")
            .unwrap();

        // Derive the Unified Full Viewing Key by the same route the firmware uses, rather
        // than through `UnifiedSpendingKey::to_unified_full_viewing_key`: that one folds in
        // a Sapling key under canonical `librustzcash`, which `derive_ufvk` deliberately
        // leaves out. See the comment there.
        let ufvk = UnifiedFullViewingKey::decode(
            &MAIN_NETWORK,
            &derive_ufvk(&MAIN_NETWORK, &seed, "m/32'/133'/0'").unwrap(),
        )
        .unwrap();
        assert!(
            ufvk.sapling().is_none(),
            "the firmware signs no Sapling, so its UFVK must not advertise a receiver for it"
        );

        // Verify transparent component exists and can be serialized
        let transparent_bytes = ufvk.p2pkh().unwrap().serialize();
        assert!(!transparent_bytes.is_empty());

        // Verify orchard component exists and can be serialized
        let orchard_bytes = ufvk.orchard().unwrap().to_bytes();
        assert!(!orchard_bytes.is_empty());

        // Verify UFVK can be encoded to string format
        let encoded_ufvk = ufvk.encode(&MAIN_NETWORK).unwrap();
        assert!(!encoded_ufvk.is_empty());
        assert!(encoded_ufvk.starts_with("uview"));

        // Verify we can generate a valid address from the UFVK
        let address = ufvk
            .default_address(UnifiedAddressRequest::AllAvailableKeys)
            .unwrap();
        let encoded_address = address.0.encode(&MAIN_NETWORK);

        assert!(!encoded_address.is_empty());
        assert!(encoded_address.starts_with("u1"));
        assert_eq!(encoded_address, "u1mnn47asanfdtlsljutd53ha2335q5wvy2r4udavqkxg6e3uzyg2ghrqenzn9my8pr7gfq27yaj80x6ypshmh9tcc3qghzekhzw9tphh2rl3glkdrkg7jl8n3v3mnl7xs7pn7k00zxyx");

        let seed_fingerprint = super::calculate_seed_fingerprint(&seed).unwrap();
        assert_eq!(
            hex::encode(seed_fingerprint),
            "deff604c246710f7176dead02aa746f2fd8d5389f7072556dcb555fdbe5e3ae3"
        );
    }

    #[test]
    fn test_orchard_signing() {
        let rng_seed = [0u8; 32];
        let mut rng: ChaCha8Rng = ChaCha8Rng::from_seed(rng_seed);
        let seed: std::vec::Vec<u8> =
            hex::decode("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f")
                .unwrap();

        let osk = SpendingKey::from_zip32_seed(&seed, 133, AccountId::ZERO).unwrap();

        let osak = SpendAuthorizingKey::from(&osk);

        let mut bytes: [u8; 32] =
            hex::decode("1f98c5acf5b566b8521f7ea2d9f67f1a565f6ab0e57b45aed4a3d69e7c3c8262")
                .unwrap()
                .try_into()
                .unwrap();
        bytes.reverse();
        let randm = Fq::from_repr(bytes).unwrap();
        // randm.to_repr();
        let msg = hex::decode("90b4ba49d75eb5df50b68e927dbd196a6f120ba8544664b116f6d74f0bc3812c")
            .unwrap();
        let sig = osak.randomize(&randm).sign(&mut rng, &msg);
        let bytes = <[u8; 64]>::from(&sig);
        assert_eq!(hex::encode(bytes), "065ef82c33af0ed487e8932112e3359e93c5955d3eac6c3a1f9cb6dd24e19d8a2bba454a4274154dd4ad0c6bdb2022a646950ed521f3de18e99015f4821cbb10");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn test_reject_trivial_seed() {
        // all-zero seed should be rejected
        let zero_seed = vec![0u8; 32];
        let result = calculate_seed_fingerprint(&zero_seed);
        assert!(result.is_err());
        assert!(matches!(result, Err(KeystoreError::SeedError(_))));

        // all-0xFF seed should also be rejected
        let ff_seed = vec![0xffu8; 32];
        let result = calculate_seed_fingerprint(&ff_seed);
        assert!(result.is_err());
        assert!(matches!(result, Err(KeystoreError::SeedError(_))));
    }

    const MAINNET_COIN_TYPE: u32 = 133;
    const TESTNET_COIN_TYPE: u32 = 1;

    /// The coin type follows the network, so each one accepts only its own path and
    /// produces a key under its own HRP. Deriving testnet at `m/32'/133'` would record a
    /// path the key was not derived under.
    #[test]
    fn each_network_derives_under_its_own_coin_type() {
        use zcash_vendor::zcash_protocol::consensus::{MAIN_NETWORK, TEST_NETWORK};

        let seed = [7u8; 64];

        let mainnet = derive_ufvk(&MAIN_NETWORK, &seed, "M/32'/133'/0'")
            .expect("mainnet derives at coin type 133");
        assert!(mainnet.starts_with("uvf1"), "got {mainnet}");

        let testnet = derive_ufvk(&TEST_NETWORK, &seed, "M/32'/1'/0'")
            .expect("testnet derives at coin type 1");
        assert!(testnet.starts_with("uvftest1"), "got {testnet}");

        assert_ne!(mainnet, testnet, "the two networks are different keys");

        // Each rejects the other's path rather than deriving somewhere the path does not
        // name, which is what a literal 133 check lets through.
        assert!(derive_ufvk(&TEST_NETWORK, &seed, "M/32'/133'/0'").is_err());
        assert!(derive_ufvk(&MAIN_NETWORK, &seed, "M/32'/1'/0'").is_err());
    }

    /// `zip32_account_from_path` is a retraction of `zip32_account_path`, so it recovers
    /// the account from any path that coin type produced.
    #[test]
    fn account_paths_round_trip() {
        for account_id in [0, 1, 7, (1 << 31) - 1] {
            let account = zip32::AccountId::try_from(account_id).expect("valid account");
            for coin_type in [MAINNET_COIN_TYPE, TESTNET_COIN_TYPE] {
                let path = zip32_account_path(coin_type, account);
                assert_eq!(zip32_account_from_path(coin_type, &path), Ok(account));
            }
        }
    }

    /// Both ways a path can fail to be this coin type's, told apart. The coin type case is
    /// the one that matters: it is a path for the other network, which names keys that are
    /// nothing to do with this one.
    #[test]
    fn account_paths_name_their_own_coin_type_and_purpose() {
        let account = zip32::AccountId::ZERO;
        let path = zip32_account_path(MAINNET_COIN_TYPE, account);

        assert_eq!(
            zip32_account_from_path(TESTNET_COIN_TYPE, &path),
            Err(Zip32PathError::CoinTypeMismatch {
                expected: TESTNET_COIN_TYPE,
                actual: MAINNET_COIN_TYPE,
            })
        );

        let bip44 = [zip32::ChildIndex::hardened(44), path[1], path[2]];
        assert_eq!(
            zip32_account_from_path(MAINNET_COIN_TYPE, &bip44),
            Err(Zip32PathError::NotZip32 { purpose: 44 })
        );
    }
}
