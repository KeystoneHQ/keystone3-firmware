//! The [ZIP 48] policy a PCZT can carry, in two proprietary fields.
//!
//! A P2SH `scriptPubKey` commits only to the hash of a redeem script, so nothing in a
//! PCZT says what policy its transparent inputs spend under. Normally the device knows
//! because the wallet was imported and stored. A PCZT carrying these fields says so
//! itself, which is all a device holding only its seed needs:
//!
//! - [`PROPRIETARY_DESCRIPTOR`], globally, is the account's BIP 389 multipath descriptor.
//! - [`PROPRIETARY_PATH`], on each transparent input and each change output, is the
//!   `(scope, index)` within it.
//!
//! Neither field is authoritative. A caller re-derives each script from the descriptor at
//! the claimed path and checks it against the PCZT, so a path pointing elsewhere fails
//! rather than relabelling the transaction. The [ZIP 244] signature digest commits to
//! every input's `scriptPubKey`, so the coins being spent pin the policy: a descriptor
//! that does not derive them cannot be the one the signature authorises.
//!
//! ## This duplicates `pczt::zip48`
//!
//! The same format, writer and verifier live in `pczt::zip48` in librustzcash, which is
//! what `zcash-devtool` writes these fields with. That module is not released, and the
//! firmware cannot depend on an unreleased private branch: the Nix build vendors crates
//! from `Cargo.lock` inside a sandbox with neither credentials nor `ssh`, so a git
//! dependency on a private repository cannot be fetched there at all.
//!
//! So this is a deliberate copy, kept small and tied to the other side by a shared test
//! vector that `zcash-devtool` generates and the tests below read. That tie holds in one
//! direction only: a change here fails those tests at once, while a change to
//! `pczt::zip48` goes unnoticed until the vector is regenerated, which is therefore part
//! of changing it. `docs/ZCASH_MULTISIG.md` gives the command.
//!
//! When `pczt::zip48` is published, this should be deleted in favor of it.
//!
//! [ZIP 48]: https://zips.z.cash/zip-0048
//! [ZIP 244]: https://zips.z.cash/zip-0244

use alloc::{format, string::String};

use zcash_vendor::{pczt::Pczt, zcash_protocol::consensus, zip32::Scope};

use crate::{
    multi_sig::{wallet, MultiSigWallet},
    ZcashError,
};

/// The global proprietary field holding the account's BIP 389 multipath descriptor.
pub const PROPRIETARY_DESCRIPTOR: &str = "zip48:descriptor";

/// The per-input and per-change-output proprietary field holding a [`Zip48Path`].
pub const PROPRIETARY_PATH: &str = "zip48:path";

/// The encoded length of a [`PROPRIETARY_PATH`] value.
pub const PATH_ENCODING_LEN: usize = 5;

/// The [`PROPRIETARY_PATH`] scope byte denoting the `/0` branch.
const SCOPE_EXTERNAL: u8 = 0;

/// The [`PROPRIETARY_PATH`] scope byte denoting the `/1` branch.
const SCOPE_INTERNAL: u8 = 1;

/// The name a wallet read out of a PCZT is given.
///
/// A descriptor identifies an account, not what a user calls it, and nothing was imported
/// here for a user to have named. The review screen shows the account's first receive
/// address instead, which is what identifies the wallet without taking the transaction's
/// word for it.
const EMBEDDED_WALLET_NAME: &str = "";

/// A position within a [ZIP 48] account: a branch of the `/<0;1>/*` multipath derivation,
/// and an index along it.
///
/// [ZIP 48]: https://zips.z.cash/zip-0048
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zip48Path {
    scope: Scope,
    index: u32,
}

impl Zip48Path {
    /// Returns the branch: [`Scope::External`] is `/0`, [`Scope::Internal`] is `/1`.
    pub fn scope(&self) -> Scope {
        self.scope
    }

    /// Returns the index along the branch, which is never hardened.
    pub fn index(&self) -> u32 {
        self.index
    }

    /// Decodes a [`PROPRIETARY_PATH`] value: the scope byte, then the index as a
    /// little-endian `u32`.
    ///
    /// Returns an error for any length but [`PATH_ENCODING_LEN`], for a scope byte that is
    /// neither branch, and for a hardened index. ZIP 48's standard template allows only
    /// the two branches of `/<0;1>/*`, so a third scope is malformed rather than a scope
    /// this device has yet to learn about.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ZcashError> {
        let bytes: [u8; PATH_ENCODING_LEN] = bytes.try_into().map_err(|_| {
            ZcashError::InvalidPczt(format!(
                "a {PROPRIETARY_PATH} is {PATH_ENCODING_LEN} bytes, and this one is {}",
                bytes.len()
            ))
        })?;

        let scope = match bytes[0] {
            SCOPE_EXTERNAL => Scope::External,
            SCOPE_INTERNAL => Scope::Internal,
            byte => {
                return Err(ZcashError::InvalidPczt(format!(
                    "{byte} is not a ZIP 48 scope"
                )))
            }
        };

        let index = u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
        if index > i32::MAX as u32 {
            return Err(ZcashError::InvalidPczt(format!(
                "ZIP 48 address index {index} is hardened"
            )));
        }

        Ok(Self { scope, index })
    }
}

/// The wallet a PCZT carries its own policy for, if it carries one.
///
/// `Ok(None)` means the PCZT has no [`PROPRIETARY_DESCRIPTOR`], so the device's imported
/// wallets apply as they always have. An unusable descriptor is an error rather than a
/// fallback: a PCZT that names a policy and gets it wrong is not something to fall back
/// from, because the fallback would check the same inputs against a wallet the *user*
/// chose instead of the one the coordinator named.
///
/// The descriptor is parsed by the same [`wallet::import_wallet_from_descriptor`] an
/// import uses, so a wallet from a PCZT and a wallet from flash are the same thing to
/// everything downstream.
pub fn embedded_wallet<P: consensus::Parameters>(
    params: &P,
    pczt: &Pczt,
) -> Result<Option<MultiSigWallet>, ZcashError> {
    let Some(descriptor) = pczt.global().proprietary().get(PROPRIETARY_DESCRIPTOR) else {
        return Ok(None);
    };

    let descriptor = core::str::from_utf8(descriptor).map_err(|_| {
        ZcashError::InvalidPczt(format!("the {PROPRIETARY_DESCRIPTOR} field is not UTF-8"))
    })?;

    wallet::import_wallet_from_descriptor(
        params,
        String::from(EMBEDDED_WALLET_NAME),
        String::from(EMBEDDED_WALLET_NAME),
        descriptor,
    )
    .map(Some)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use zcash_vendor::zcash_protocol::consensus::MAIN_NETWORK;

    use super::*;

    /// A mainnet v5 PCZT spending the `/0/0` input of a 2-of-3 ZIP 48 account to one
    /// foreign payment and one `/1/0` change output, carrying `zip48:descriptor` and the
    /// `zip48:path` of each.
    ///
    /// Produced by `zcash-devtool`'s `pczt attach-zip48` over a spend its own transaction
    /// builder made, from the participant seeds `[1; 32]`, `[2; 32]` and `[3; 32]`.
    /// Refresh it with that repository's ignored `print_shared_vector` test.
    ///
    /// The bytes deliberately come from the producer rather than from a fixture written
    /// here: it is the coordinator's output this has to accept. Since `zip48_fields`
    /// duplicates `pczt::zip48`, this vector is what holds the two copies together – a
    /// drift in either encoding fails here rather than reaching a device.
    const STATELESS_PCZT: &str = "50435a5401000000058ace9cb502d5a09cc70c0100a8b4a60185010001107a697034383a64657363726970746f72d403736828736f727465646d756c746928322c5b34626134333630332f3438272f313333272f30272f313333303030275d787075623645393656486771384d4b6b5947754e4c446a784c7848334c4839334e474a583578537566566a6e68377a4d38624b656847723369656b4a4c796338574a694d656d595775584c504b77796774336a396e664a436170506b5952664363355946767a6233614d4c735164562f3c303b313e2f2a2c5b38646663396233342f3438272f313333272f30272f313333303030275d7870756236457551614a5148776266326d6279486f5963796a636a394279423845654b70347a534b5454394564786661514a44676f75335352336f5974503741596f4851744555736e736a67645a44386e376337473450763469584d74393873437664574e587331627668457532392f3c303b313e2f2a2c5b35366334666163332f3438272f313333272f30272f313333303030275d787075623645564a42433672563371614e77664b334368626a7045486e7168796d534c6d76714231724b75377352504837737a533966346a444169507941463750626e52483531327548685434746536454a7070624357555274444b62697967475770686435656a32316f4e7141782f3c303b313e2f2a29290107070707070707070707070707070707070707070707070707070707070707070000000000a08d0617a914ed92cc41052e3bc58a237274e548547b83b18dcb8701695221026c55c49c16f76a1736bbe8bd57953326350890af09f599b5109f620b8247dd9f21033de3dc88d0970ab1c2ceeb4dc505e3d5696143532221c3c57cbb38105525e4292103cdd6e049ff95fd619618e708a61e0af44cb0c085b04b8d6fab560a26d20fe46153ae00010000000000010a7a697034383a7061746805000000000002d086031976a914090909090909090909090909090909090909090988ac0000012374314a684e7571797054505a75357664636a737647487a62544372546439587774727500c0b80217a9140168f155fad593f2be324fb10f0ab3bcad658021870000012374334a68354b636f7a704a72666d506d36527362594e39527478636958474478666577010a7a697034383a7061746805010000000000000000000000000000000000000000000000000000000000000000000000000000000100000000000000000000000000000000000000000000000000000000000000000003000000000000000000000000000000000000000000000000000000000000000000000000";

    /// The same transaction before the descriptor and paths were attached, which is what
    /// a coordinator that does not use this mode produces.
    const BARE_PCZT: &str = "50435a5401000000058ace9cb502d5a09cc70c0100a8b4a601850100000107070707070707070707070707070707070707070707070707070707070707070000000000a08d0617a914ed92cc41052e3bc58a237274e548547b83b18dcb8701695221026c55c49c16f76a1736bbe8bd57953326350890af09f599b5109f620b8247dd9f21033de3dc88d0970ab1c2ceeb4dc505e3d5696143532221c3c57cbb38105525e4292103cdd6e049ff95fd619618e708a61e0af44cb0c085b04b8d6fab560a26d20fe46153ae000100000000000002d086031976a914090909090909090909090909090909090909090988ac0000012374314a684e7571797054505a75357664636a737647487a62544372546439587774727500c0b80217a9140168f155fad593f2be324fb10f0ab3bcad658021870000012374334a68354b636f7a704a72666d506d36527362594e395274786369584744786665770000000000000000000000000000000000000000000000000000000000000000000000000100000000000000000000000000000000000000000000000000000000000000000003000000000000000000000000000000000000000000000000000000000000000000000000";

    /// The descriptor [`STATELESS_PCZT`] carries.
    const DESCRIPTOR: &str = "sh(sortedmulti(2,[4ba43603/48'/133'/0'/133000']xpub6E96VHgq8MKkYGuNLDjxLxH3LH93NGJX5xSufVjnh7zM8bKehGr3iekJLyc8WJiMemYWuXLPKwygt3j9nfJCapPkYRfCc5YFvzb3aMLsQdV/<0;1>/*,[8dfc9b34/48'/133'/0'/133000']xpub6EuQaJQHwbf2mbyHoYcyjcj9ByB8EeKp4zSKTT9EdxfaQJDgou3SR3oYtP7AYoHQtEUsnsjgdZD8n7c7G4Pv4iXMt98sCvdWNXs1bvhEu29/<0;1>/*,[56c4fac3/48'/133'/0'/133000']xpub6EVJBC6rV3qaNwfK3ChbjpEHnqhymSLmvqB1rKu7sRPH7szS9f4jDAiPyAF7PbnRH512uHhT4te6EJppbCWURtDKbiygGWphd5ej21oNqAx/<0;1>/*))";

    /// The `/0/0` address of the account [`DESCRIPTOR`] describes, which is what the
    /// review screen shows for comparison out of band.
    const PRIMARY_ADDRESS: &str = "t3gDnw36YBC6SSmccqJYCsq6xtzGXamGxKd";

    /// The seed of the first participant of [`DESCRIPTOR`].
    const PARTICIPANT_SEED: [u8; 32] = [1; 32];

    /// A seed that is not any participant's.
    const OUTSIDER_SEED: [u8; 32] = [4; 32];

    /// The account's 2-of-3, for the assertions that read it back.
    const THRESHOLD: u8 = 2;
    const PARTICIPANTS: usize = 3;

    fn pczt(hex_bytes: &str) -> Pczt {
        Pczt::parse(&hex::decode(hex_bytes).expect("the vector is hex")).expect("it parses")
    }

    /// The policy, and everything the review screen shows, read from the PCZT with no
    /// wallet imported.
    #[test]
    fn the_policy_is_readable_without_a_stored_wallet() {
        let wallet = embedded_wallet(&MAIN_NETWORK, &pczt(STATELESS_PCZT))
            .expect("the vector's descriptor parses")
            .expect("the vector carries one");

        assert_eq!(wallet.threshold(), THRESHOLD);
        assert_eq!(wallet.total(), PARTICIPANTS);
        assert_eq!(
            crate::multi_sig::address::derive_encoded_address(
                &MAIN_NETWORK,
                &wallet,
                Scope::External,
                0,
            )
            .expect("the account derives its first receive address"),
            PRIMARY_ADDRESS,
        );
        assert_eq!(wallet.descriptor(&MAIN_NETWORK), DESCRIPTOR);
    }

    /// The device finds its own key among the participants, and does not claim one it
    /// does not hold.
    #[test]
    fn a_participants_seed_is_recognized() {
        let wallet = embedded_wallet(&MAIN_NETWORK, &pczt(STATELESS_PCZT))
            .expect("parses")
            .expect("carries one");

        assert!(wallet.contains_seed(&PARTICIPANT_SEED).expect("derives"));
        assert!(!wallet.contains_seed(&OUTSIDER_SEED).expect("derives"));
    }

    /// A PCZT with no embedded descriptor leaves the imported wallets in charge, rather
    /// than failing: the same transaction is still signable against one.
    #[test]
    fn a_pczt_without_a_descriptor_carries_no_policy() {
        assert!(embedded_wallet(&MAIN_NETWORK, &pczt(BARE_PCZT))
            .expect("a PCZT without a descriptor is not an error")
            .is_none());
    }

    #[test]
    fn path_decoding_refuses_malformed_values() {
        // The scope byte and a little-endian index, five bytes exactly.
        assert_eq!(
            Zip48Path::from_bytes(&[SCOPE_INTERNAL, 7, 0, 0, 0]).expect("valid"),
            Zip48Path {
                scope: Scope::Internal,
                index: 7,
            },
        );

        assert!(Zip48Path::from_bytes(&[SCOPE_EXTERNAL; PATH_ENCODING_LEN - 1]).is_err());
        assert!(Zip48Path::from_bytes(&[SCOPE_EXTERNAL; PATH_ENCODING_LEN + 1]).is_err());
        assert!(Zip48Path::from_bytes(&[SCOPE_INTERNAL + 1, 0, 0, 0, 0]).is_err());
        // The hardened bit is not a legal address index.
        assert!(Zip48Path::from_bytes(&[SCOPE_EXTERNAL, 0, 0, 0, 0x80]).is_err());
    }

    /// The whole point, through the real signing path: the policy comes from the PCZT,
    /// the key from the seed, no wallet is imported, and the checks run inside `sign`.
    #[test]
    fn a_stateless_pczt_signs_for_a_participant_and_refuses_an_outsider() {
        use keystore::algorithms::zcash::calculate_seed_fingerprint;

        let bytes = hex::decode(STATELESS_PCZT).expect("the vector is hex");

        let sfp = calculate_seed_fingerprint(&PARTICIPANT_SEED).expect("derives");
        crate::sign_checked_pczt(
            &MAIN_NETWORK,
            &bytes,
            &PARTICIPANT_SEED,
            &sfp,
            0,
            // No imported wallet: the whole point is that the device needs none.
            None,
        )
        .expect("a participant's seed should sign a spend whose policy the PCZT carries");

        let sfp = calculate_seed_fingerprint(&OUTSIDER_SEED).expect("derives");
        let refused =
            crate::sign_checked_pczt(&MAIN_NETWORK, &bytes, &OUTSIDER_SEED, &sfp, 0, None);
        assert!(
            matches!(refused, Err(ZcashError::PcztNoMyInputs)),
            "a seed that derives no participant key must not sign: {refused:?}",
        );
    }

    /// A path pointing somewhere other than what is being spent is refused, not
    /// relabeled. This is the check that stops a path from moving a spend's meaning.
    #[test]
    fn a_tampered_path_is_refused() {
        use keystore::algorithms::zcash::calculate_seed_fingerprint;

        let bytes = hex::decode(STATELESS_PCZT).expect("the vector is hex");
        let key = PROPRIETARY_PATH.as_bytes();
        let at = bytes
            .windows(key.len())
            .position(|window| window == key)
            .expect("the vector carries a path");

        // Past the key and its length byte, the scope byte, then the index: move the
        // input to an address the account derives, but not the one it spends.
        let mut tampered = bytes;
        tampered[at + key.len() + 2] = 1;

        // Signing re-runs the transparent checks rather than trusting that `check` ran
        // them on these bytes, so it is enough to go through it with a participant's seed.
        let sfp = calculate_seed_fingerprint(&PARTICIPANT_SEED).expect("derives");
        let refused =
            crate::sign_checked_pczt(&MAIN_NETWORK, &tampered, &PARTICIPANT_SEED, &sfp, 0, None);
        assert!(
            refused.is_err(),
            "a path pointing elsewhere must be refused: {refused:?}",
        );
    }
}
