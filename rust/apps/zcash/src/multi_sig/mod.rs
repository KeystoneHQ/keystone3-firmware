//! Transparent (P2SH) multi-sig accounts, as specified by [ZIP 48].
//!
//! The key derivation, sorted-multisig script construction and address encoding all come
//! from `zcash_transparent`’s `zip48` module, which implements the standard directly.
//! What lives here is the wallet the device holds on to: a threshold, the participants’
//! account public keys, and enough identity to recognize the wallet again.
//!
//! [ZIP 48]: https://zips.z.cash/zip-0048

pub mod address;
pub mod wallet;

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::num::NonZeroU8;

use zcash_vendor::{
    zcash_keys::keys::transparent::zip48,
    zcash_protocol::consensus::{self, NetworkConstants},
    zip32,
};

use crate::ZcashError;

/// The script type ZIP 48 assigns to P2SH multisig, the fourth element of the derivation
/// path `m/48'/<coin_type>'/<account>'/133000'`.
pub const ZIP_48_P2SH_SCRIPT_TYPE: u32 = 133_000;

/// The only multi-sig format Zcash defines.
///
/// Bitcoin’s equivalent also carries `P2WSH` and `P2WSH-P2SH`; Zcash has no segwit, so
/// those have no counterpart here. [`MultiSigFormat::from`] rejects them by name rather
/// than silently treating them as P2SH.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MultiSigFormat {
    P2sh,
}

impl MultiSigFormat {
    pub fn from(format_str: &str) -> Result<Self, ZcashError> {
        match format_str {
            "P2SH" => Ok(MultiSigFormat::P2sh),
            other => Err(ZcashError::MultiSigUnsupportedWalletFormat(
                other.to_string(),
            )),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            MultiSigFormat::P2sh => "P2SH",
        }
    }
}

/// The ZIP 48 account-level derivation path for a network and account index.
pub fn zip_48_path<P: consensus::Parameters>(params: &P, account: u32) -> String {
    format!(
        "m/48'/{}'/{}'/{}'",
        params.network_type().coin_type(),
        account,
        ZIP_48_P2SH_SCRIPT_TYPE
    )
}

/// This device’s own participant key, as a BIP 388 `KEY_INFO` expression.
///
/// This is what a user contributes to a coordinator building a multi-sig wallet. It is
/// derived from the seed because ZIP 48 keys live under `m/48'`, outside anything the
/// Zcash UFVK covers — so a device that could not produce this could never join a wallet.
pub fn key_info_expression<P: consensus::Parameters>(
    params: &P,
    seed: &[u8],
    account: u32,
) -> Result<String, ZcashError> {
    keystore::algorithms::zcash::ensure_non_trivial_seed(seed)
        .map_err(|e| ZcashError::InvalidDataError(e.to_string()))?;
    let account = zip32::AccountId::try_from(account)
        .map_err(|_| ZcashError::InvalidDataError("invalid account index".to_string()))?;
    zip48::AccountPrivKey::from_seed(params, seed, account)
        .map(|key| key.to_account_pubkey().key_info_expression(params))
        .map_err(|e| ZcashError::MultiSigWalletCreateError(format!("{e:?}")))
}

/// A ZIP 48 P2SH multi-sig wallet as the device holds it.
///
/// Wraps [`zip48::FullViewingKey`], which enforces the standard wallet descriptor
/// template `sh(sortedmulti(threshold, @0/**, …))` and that every participant key shares
/// one ZIP 48 derivation. The extra fields are the ones a user sees.
pub struct MultiSigWallet {
    /// Human-readable name, from the setup file that created the wallet.
    pub name: String,
    /// The tool that created the wallet, from the setup file’s header.
    pub creator: String,
    fvk: zip48::FullViewingKey,
    threshold: NonZeroU8,
    total: usize,
}

impl MultiSigWallet {
    /// Builds a wallet from the participants’ BIP 388 `KEY_INFO` expressions.
    ///
    /// Every expression must be a ZIP 48 key for `params`’ network, and they must all
    /// share a derivation path — `zip48::FullViewingKey::standard` enforces both.
    pub fn from_key_info_expressions<P: consensus::Parameters>(
        params: &P,
        name: String,
        creator: String,
        threshold: u8,
        key_info: &[String],
    ) -> Result<Self, ZcashError> {
        let threshold = NonZeroU8::new(threshold).ok_or_else(|| {
            ZcashError::MultiSigWalletParseError("threshold must be at least 1".to_string())
        })?;
        let keys = key_info
            .iter()
            .map(|expression| {
                zip48::AccountPubKey::parse_key_info_expression(expression, params).ok_or_else(
                    || {
                        ZcashError::MultiSigWalletImportXpubError(format!(
                            "not a ZIP 48 key for this network: {expression}"
                        ))
                    },
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let total = keys.len();
        let fvk = zip48::FullViewingKey::standard(threshold, keys)
            .map_err(|e| ZcashError::MultiSigWalletCreateError(format!("{e:?}")))?;
        Ok(Self {
            name,
            creator,
            fvk,
            threshold,
            total,
        })
    }

    /// How many signatures the wallet requires.
    pub fn threshold(&self) -> u8 {
        self.threshold.get()
    }

    /// How many participants the wallet has.
    pub fn total(&self) -> usize {
        self.total
    }

    /// The wallet’s viewing key, for address and redeem-script derivation.
    pub fn fvk(&self) -> &zip48::FullViewingKey {
        &self.fvk
    }

    /// The BIP 388 wallet descriptor template, e.g. `sh(sortedmulti(2,@0/**,@1/**))`.
    pub fn descriptor_template(&self) -> String {
        self.fvk.wallet_descriptor_template()
    }

    /// The BIP 389 multipath descriptor, which identifies the wallet in full.
    pub fn descriptor<P: consensus::Parameters>(&self, params: &P) -> String {
        self.fvk.multipath_descriptor(params)
    }

    /// Whether the seed holds one of this wallet’s participant keys.
    ///
    /// A wallet the device is not part of can be imported and its addresses derived, but
    /// it could never sign for one — so this is what lets the import refuse it up front
    /// rather than leaving the user to discover it on the signing screen.
    ///
    /// Needs the seed: ZIP 48 keys live under `m/48'`, so nothing derivable from the
    /// Zcash UFVK can answer this.
    pub fn contains_seed(&self, seed: &[u8]) -> Result<bool, ZcashError> {
        self.fvk
            .derive_matching_account_priv_key(seed)
            .map(|matched| matched.is_some())
            .map_err(|e| ZcashError::MultiSigWalletCreateError(format!("{e:?}")))
    }
}

/// Whether this PCZT looks like a spend from a ZIP 48 multi-sig wallet.
///
/// True when some transparent input is P2SH, supplies its redeem script, and carries a
/// derivation naming a ZIP 48 address — the evidence a wallet would be checked against.
/// Its presence is what separates “we do not hold that wallet” from “this transaction is
/// not ours”, which are otherwise the same refusal: with no wallet to compare against,
/// `p2sh_is_ours` answers `Ok(false)` for both and the spend dies as `PcztNoMyInputs`
/// either way.
///
/// Deliberately proves nothing about ownership. It takes no seed, derives no key and
/// consults no wallet, so a coordinator can make it answer true for a wallet we are not
/// part of. It decides only whether asking the user for a descriptor could help; the
/// import that follows is what establishes that the wallet is ours.
pub fn wants_multi_sig_wallet(pczt_bytes: &[u8]) -> Result<bool, ZcashError> {
    use zcash_vendor::{
        pczt::{roles::verifier::Verifier, Pczt},
        transparent::address::TransparentAddress,
    };

    let pczt = Pczt::parse(pczt_bytes).map_err(|e| ZcashError::InvalidPczt(format!("{e:?}")))?;
    let mut wants = false;
    Verifier::new(pczt)?
        .with_transparent(
            |bundle| -> Result<(), zcash_vendor::pczt::roles::verifier::TransparentError<ZcashError>> {
                for input in bundle.inputs() {
                    let script = input.script_pubkey().clone();
                    if !matches!(
                        TransparentAddress::from_script_from_chain(&script),
                        Some(TransparentAddress::ScriptHash(_))
                    ) {
                        continue;
                    }
                    if input.redeem_script().is_none() {
                        continue;
                    }
                    if input.bip32_derivation().values().any(|derivation| {
                        crate::pczt::check::zip_48_scope_and_index(derivation.derivation_path())
                            .is_some()
                    }) {
                        wants = true;
                    }
                }
                Ok(())
            },
        )
        .map_err(|e| ZcashError::InvalidPczt(format!("{e:?}")))?;

    Ok(wants)
}

/// How many signatures a PCZT’s transparent inputs already carry, against how many the
/// wallet needs.
///
/// The count is the *fewest* held by any input, because the transaction is spendable only
/// once every input has met the threshold — reporting the best-signed input would say a
/// round was finished while another input still needed a co-signer.
///
/// `None` when there are no transparent inputs, so a caller can leave the row off a
/// shielded-only transaction rather than showing “0 of 2”.
pub fn signature_status(
    pczt_bytes: &[u8],
    wallet: &MultiSigWallet,
) -> Result<Option<(u32, u32)>, ZcashError> {
    use zcash_vendor::pczt::{roles::verifier::Verifier, Pczt};

    let pczt = Pczt::parse(pczt_bytes).map_err(|e| ZcashError::InvalidPczt(format!("{e:?}")))?;
    let mut fewest: Option<usize> = None;
    Verifier::new(pczt)?
        .with_transparent(
            |bundle| -> Result<(), zcash_vendor::pczt::roles::verifier::TransparentError<ZcashError>> {
                for input in bundle.inputs() {
                    let held = input.partial_signatures().len();
                    fewest = Some(fewest.map_or(held, |least: usize| least.min(held)));
                }
                Ok(())
            },
        )
        .map_err(|e| ZcashError::InvalidPczt(format!("{e:?}")))?;

    Ok(fewest.map(|held| (held as u32, u32::from(wallet.threshold()))))
}
