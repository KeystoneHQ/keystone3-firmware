use zcash_vendor::zcash_protocol::value::Zatoshis;
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use bitcoin::secp256k1;
use keystore::algorithms::{
    secp256k1::{get_private_key_by_seed, get_public_key_by_seed},
    zcash::calculate_seed_fingerprint,
};
use zcash_vendor::{
    pczt::{
        roles::{
            low_level_signer,
            redactor::{orchard::OrchardRedactor, Redactor},
            updater::Updater,
        },
        Pczt,
    },
    transparent,
    zcash_protocol::consensus,
};

/// The key is derived as a `bitcoin` secp256k1 key, and returned as the secp256k1 key
/// type that `zcash_transparent` signs with. The intermediate copy of the key bytes is
/// zeroized.
#[cfg(any(feature = "cypherpunk", feature = "multi_coins"))]
fn transparent_signing_key(
    seed: &[u8],
    path: &String,
) -> crate::Result<zcash_vendor::secp256k1::SecretKey> {
    let sk = get_private_key_by_seed(seed, path)
        .map_err(|e| ZcashError::SigningError(format!("failed to get private key: {e:?}")))?;
    let mut bytes = sk.secret_bytes();
    let converted = zcash_vendor::secp256k1::SecretKey::from_secret_bytes(bytes);
    zeroize::Zeroize::zeroize(&mut bytes);
    converted.map_err(|e| ZcashError::SigningError(format!("invalid private key: {e:?}")))
}

#[cfg(feature = "cypherpunk")]
use zcash_vendor::orchard;

#[cfg(any(feature = "cypherpunk", feature = "multi_coins"))]
use zcash_vendor::{
    pczt_ext::{self, PcztSigner},
    transparent::sighash::SignableInput,
};

#[cfg(feature = "cypherpunk")]
use {
    blake2b_simd::Hash,
    core::cell::{Cell, RefCell},
    zcash_vendor::zcash_protocol::consensus::NetworkConstants,
    zcash_vendor::zcash_script::script::Evaluable,
};

#[cfg(feature = "cypherpunk")]
use crate::rng::DeviceRng;
use crate::{errors::ZcashError, version::KEYSTONE_FW_VERSION};

/// `global.proprietary` key stamped into every signed PCZT response.
/// Value is 3 bytes `[major, minor, build]`. Wallets read this to check
/// whether the device meets their minimum version requirements.
const PROP_KEY_FW_VERSION: &str = "keystone:fw_version";

#[cfg(all(feature = "multi_coins", not(feature = "cypherpunk")))]
struct SeedSigner<'a> {
    seed: &'a [u8],
}

#[cfg(all(feature = "multi_coins", not(feature = "cypherpunk")))]
impl PcztSigner for SeedSigner<'_> {
    type Error = ZcashError;

    fn sign_transparent<F>(
        &self,
        index: usize,
        input: &mut transparent::pczt::Input<Zatoshis>,
        hash: F,
    ) -> Result<(), Self::Error>
    where
        F: FnOnce(SignableInput<Zatoshis>) -> [u8; 32],
    {
        if let Some(path) = transparent_key_path_for_input(self.seed, input)? {
            let sk = transparent_signing_key(self.seed, &path)?;
            input
                .sign(index, hash, &sk)
                .map_err(|e| ZcashError::SigningError(format!("failed to sign input: {e:?}")))?;
        }

        Ok(())
    }
}

/// Transparent signing takes its paths from the PCZT, so this build never reads the
/// network; it is taken so both builds share one signature.
#[cfg(not(feature = "cypherpunk"))]
pub fn sign_pczt<P: consensus::Parameters>(
    params: &P,
    pczt: Pczt,
    seed: &[u8],
) -> crate::Result<Vec<u8>> {
    sign_pczt_with_encoding(params, pczt, seed, super::PcztEncoding::V2)
}

#[cfg(not(feature = "cypherpunk"))]
pub(crate) fn sign_pczt_with_encoding<P: consensus::Parameters>(
    _params: &P,
    pczt: Pczt,
    seed: &[u8],
    encoding: super::PcztEncoding,
) -> crate::Result<Vec<u8>> {
    reject_unsupported_pczt(&pczt)?;
    super::validate_supported_pczt(&pczt)?;

    let signer = low_level_signer::Signer::new(pczt);

    #[cfg(feature = "multi_coins")]
    let signer = pczt_ext::sign_transparent(signer, &SeedSigner { seed })
        .map_err(|e| ZcashError::SigningError(e.to_string()))?;

    encoding
        .serialize(stamp_and_redact(signer.finish())?)
        .map_err(|e| ZcashError::SigningError(format!("serialize signed PCZT: {e:?}")))
}

#[cfg(not(feature = "cypherpunk"))]
fn reject_unsupported_pczt(pczt: &Pczt) -> Result<(), ZcashError> {
    {
        // This path only signs transparent data. Reject shielded content and unknown
        // transaction formats; the shared sighash helper handles transparent-only v6.
        if super::pczt_is_unsupported_by_transparent_only(pczt) {
            return Err(ZcashError::SigningError(
                "PCZT is not supported by transparent-only signing".to_string(),
            ));
        }
    }
    Ok(())
}

/// One cached spend authorizing key slot, scrubbed on replacement and drop.
///
#[cfg(feature = "cypherpunk")]
struct AskCacheSlot(
    Option<(
        zcash_vendor::zip32::AccountId,
        orchard::keys::SpendAuthorizingKey,
    )>,
);

#[cfg(feature = "cypherpunk")]
#[allow(dead_code)]
fn assert_orchard_keys_zeroize_on_drop() {
    fn zeroize_on_drop<T: zeroize::ZeroizeOnDrop>() {}
    zeroize_on_drop::<orchard::keys::SpendAuthorizingKey>();
    zeroize_on_drop::<orchard::keys::SpendingKey>();
}

#[cfg(feature = "cypherpunk")]
impl AskCacheSlot {
    fn empty() -> Self {
        Self(None)
    }

    fn get(
        &self,
        account: zcash_vendor::zip32::AccountId,
    ) -> Option<&orchard::keys::SpendAuthorizingKey> {
        match &self.0 {
            Some((cached, ask)) if *cached == account => Some(ask),
            _ => None,
        }
    }

    fn replace(
        &mut self,
        account: zcash_vendor::zip32::AccountId,
        ask: orchard::keys::SpendAuthorizingKey,
    ) {
        self.0 = Some((account, ask));
    }

    #[cfg(test)]
    fn cached_account(&self) -> Option<zcash_vendor::zip32::AccountId> {
        self.0.as_ref().map(|(account, _)| *account)
    }
}

/// One inline, scrubbed spend authorizing key slot shared by every PCZT and
/// pool pass in a signing request.
///
/// Create one cache per request, pass it to each PCZT signed with the same seed
/// and network, never reuse it with another seed or network (the slot is keyed by
/// account alone), and let it drop before the seed leaves request scope. A hit reuses the cached key without another ZIP 32 derivation.
/// Changing account scrubs the old key before replacement; dropping the cache
/// scrubs the final key.
#[cfg(feature = "cypherpunk")]
pub struct SpendAuthCache(RefCell<AskCacheSlot>);

#[cfg(feature = "cypherpunk")]
impl SpendAuthCache {
    /// Creates an empty request-scoped cache.
    pub fn new() -> Self {
        Self(RefCell::new(AskCacheSlot::empty()))
    }
}

#[cfg(feature = "cypherpunk")]
impl Default for SpendAuthCache {
    fn default() -> Self {
        Self::new()
    }
}

/// Lean signer for the cypherpunk path. Drives the shallow `low_level_signer` and
/// derives keys / signs each action in place, instead of materializing a full
/// `RoleSigner` (which reconstructs the whole transaction to compute the sighash and
/// blows the task stack). The sighash itself is the byte-level
/// `pczt_ext::shielded_sig_commitment`, proven bit-exact against `RoleSigner` by the
/// `test_lean_sighash_*` oracle tests.
#[cfg(feature = "cypherpunk")]
struct SeedSigner<'a> {
    seed: &'a [u8],
    seed_fingerprint: [u8; 32],
    /// The network's ZIP 32 coin type, which both the spend paths are checked against
    /// and the keys are derived under.
    coin_type: u32,
    /// Restricts checked production signing to the account the user reviewed.
    /// The raw `sign_pczt` helper passes `None` to preserve its unscoped API.
    selected_account: Option<zcash_vendor::zip32::AccountId>,
    pool: ShieldedPool,
    /// Borrowed so every PCZT and both pool passes can share one scrubbed
    /// slot. See [`SpendAuthCache`] for the request-scoping contract.
    ask_cache: &'a SpendAuthCache,
    /// Number of authorizations produced, so `sign_pczt` can distinguish "nothing of
    /// ours to sign" (`PcztNoMyInputs`) from a successful signing.
    signed: Cell<usize>,
    /// The multi-sig wallet the PCZT carried its own descriptor for, if it carried one.
    ///
    /// A stateless spend need contain no `bip32_derivation` at all, so the key comes from
    /// this wallet and the input's own `zip48:path` instead of from a derivation entry.
    embedded_wallet: Option<&'a crate::multi_sig::MultiSigWallet>,
}

#[cfg(feature = "cypherpunk")]
impl<'a> SeedSigner<'a> {
    fn new(
        seed: &'a [u8],
        seed_fingerprint: [u8; 32],
        coin_type: u32,
        selected_account: Option<zcash_vendor::zip32::AccountId>,
        pool: ShieldedPool,
        ask_cache: &'a SpendAuthCache,
        embedded_wallet: Option<&'a crate::multi_sig::MultiSigWallet>,
    ) -> Self {
        Self {
            seed,
            embedded_wallet,
            seed_fingerprint,
            coin_type,
            selected_account,
            pool,
            ask_cache,
            signed: Cell::new(0),
        }
    }

    fn derive_spend_authorizing_key(
        &self,
        account_index: zcash_vendor::zip32::AccountId,
    ) -> Result<orchard::keys::SpendAuthorizingKey, ZcashError> {
        let osk =
            orchard::keys::SpendingKey::from_zip32_seed(self.seed, self.coin_type, account_index)
                .map_err(|e| {
                    ZcashError::SigningError(format!(
                        "failed to derive {} spending key: {e:?}",
                        self.pool
                    ))
                })?;
        Ok(orchard::keys::SpendAuthorizingKey::from(&osk))
    }

    /// Looks up (or derives and caches) the spend authorizing key for
    /// `account_index` and runs `f` against it in place, so no unscrubbed
    /// copies of the key are handed out. On an account change, the slot scrubs
    /// the old key in place before storing the replacement.
    fn with_spend_authorizing_key<R>(
        &self,
        account_index: zcash_vendor::zip32::AccountId,
        f: impl FnOnce(&orchard::keys::SpendAuthorizingKey) -> Result<R, ZcashError>,
    ) -> Result<R, ZcashError> {
        // Mutably borrowed across `f`, which is fine: `f` only signs and never
        // re-enters the cache.
        let mut cache = self.ask_cache.0.borrow_mut();
        if cache.get(account_index).is_none() {
            let ask = self.derive_spend_authorizing_key(account_index)?;
            cache.replace(account_index, ask);
        }
        f(cache
            .get(account_index)
            .expect("cache contains the requested account"))
    }
}

#[cfg(feature = "cypherpunk")]
impl SeedSigner<'_> {
    /// The key that signs `input`, when the PCZT brought the wallet it spends under.
    ///
    /// `Ok(None)` when the PCZT carried no wallet, when this input carries no
    /// `zip48:path`, or when the seed derives none of the wallet's participant keys –
    /// the last of which is a spend for a wallet this device is not part of, rather than
    /// a malformed one.
    fn embedded_wallet_signing_key(
        &self,
        input: &transparent::pczt::Input<Zatoshis>,
    ) -> crate::Result<Option<zcash_vendor::secp256k1::SecretKey>> {
        let Some(wallet) = self.embedded_wallet else {
            return Ok(None);
        };
        let Some(path) = input
            .proprietary()
            .get(crate::multi_sig::zip48_fields::PROPRIETARY_PATH)
        else {
            return Ok(None);
        };
        let path = crate::multi_sig::zip48_fields::Zip48Path::from_bytes(path)?;
        let index =
            zcash_vendor::zcash_keys::keys::transparent::NonHardenedChildIndex::from_index(path.index())
                .ok_or_else(|| {
            ZcashError::SigningError(format!("address index {} is hardened", path.index()))
        })?;

        Ok(wallet
            .fvk()
            .derive_matching_account_priv_key(self.seed)
            .map_err(|e| ZcashError::SigningError(format!("{e:?}")))?
            .map(|account| account.derive_signing_key(path.scope(), index))
            .map(|sk| {
                // `derive_signing_key` hands back a `bitcoin` key; the PCZT signs with the
                // `secp256k1` of `zcash_transparent`. The intermediate bytes are zeroized.
                let mut bytes = sk.secret_bytes();
                let converted =
                    zcash_vendor::secp256k1::SecretKey::from_secret_bytes(bytes);
                zeroize::Zeroize::zeroize(&mut bytes);
                converted.map_err(|e| {
                    ZcashError::SigningError(format!("invalid signing key: {e:?}"))
                })
            })
            .transpose()?)
    }
}

#[cfg(feature = "cypherpunk")]
impl PcztSigner for SeedSigner<'_> {
    type Error = ZcashError;

    fn sign_transparent<F>(
        &self,
        index: usize,
        input: &mut transparent::pczt::Input<Zatoshis>,
        hash: F,
    ) -> Result<(), Self::Error>
    where
        F: FnOnce(SignableInput<Zatoshis>) -> [u8; 32],
    {
        // A PCZT that brought its own wallet says where our key is without needing a
        // derivation: the checks have already matched this input's redeem script against
        // that wallet at this path. `None` means the seed derives no participant key, so
        // `signed` stays at zero and the spend is refused as `PcztNoMyInputs` rather than
        // signed on somebody else's behalf.
        if let Some(sk) = self.embedded_wallet_signing_key(input)? {
            input
                .sign(index, hash, &sk)
                .map_err(|e| ZcashError::SigningError(format!("failed to sign input: {e:?}")))?;
            self.signed.set(self.signed.get() + 1);
            return Ok(());
        }

        if let Some(path) = transparent_key_path_for_input(self.seed, input)? {
            let sk = transparent_signing_key(self.seed, &path)?;
            input
                .sign(index, hash, &sk)
                .map_err(|e| ZcashError::SigningError(format!("failed to sign input: {e:?}")))?;
            self.signed.set(self.signed.get() + 1);
        }
        Ok(())
    }

    fn sign_orchard(
        &self,
        action: &mut orchard::pczt::Action,
        hash: Hash,
    ) -> Result<(), Self::Error> {
        // Strict per-action validation, ported verbatim from the previous
        // collect_orchard_bundle_signing_keys so the lean signer keeps identical
        // skip/reject semantics to the RoleSigner path.
        if action.spend().spend_auth_sig().is_some() {
            return Ok(());
        }
        if action.spend().dummy_sk().is_some() {
            match action.spend().value().map(|value| value.inner()) {
                Some(0) | None => return Ok(()),
                Some(_) => {
                    return Err(ZcashError::InvalidPczt(format!(
                        "{} spend dummy_sk is only valid for dummy spends",
                        self.pool
                    )));
                }
            }
        }
        // Batch transport clears `dummy_sk`, the finalized dummy signature, and
        // `alpha`; the wallet retains that signature for extraction. A zero-value
        // spend with no `alpha` cannot be signed here and authorizes no value, so
        // skip it. Wallet-controlled zero-value spends retain `alpha` and sign.
        if matches!(action.spend().value(), Some(value) if value.inner() == 0)
            && action.spend().alpha().is_none()
        {
            return Ok(());
        }
        if action.spend().value().is_none() {
            return Ok(());
        }
        let Some(account_index) = super::matching_seed_supported_orchard_account(
            &self.seed_fingerprint,
            action.spend().zip32_derivation().as_ref(),
            self.coin_type,
            self.pool,
        )?
        else {
            // Not derivable from this seed; not ours to sign.
            return Ok(());
        };
        if self
            .selected_account
            .is_some_and(|selected_account| selected_account != account_index)
        {
            return Err(ZcashError::PcztNoMyInputs);
        }

        self.with_spend_authorizing_key(account_index, |ask| {
            action
                .sign(
                    hash.as_bytes().try_into().expect("sighash is 32 bytes"),
                    ask,
                    DeviceRng,
                )
                .map_err(|e| {
                    ZcashError::SigningError(format!("failed to sign {} action: {e:?}", self.pool))
                })
        })?;
        self.signed.set(self.signed.get() + 1);
        Ok(())
    }
}

/// Signs `pczt` and serializes the stamped, redacted response.
///
/// Thin wrapper over `sign_and_redact_pczt`; see it for the full contract.
#[cfg(feature = "cypherpunk")]
pub fn sign_pczt<P: consensus::Parameters>(
    params: &P,
    pczt: Pczt,
    seed: &[u8],
) -> crate::Result<Vec<u8>> {
    sign_pczt_with_encoding(params, pczt, seed, super::PcztEncoding::V2)
}

#[cfg(feature = "cypherpunk")]
pub(crate) fn sign_pczt_with_encoding<P: consensus::Parameters>(
    params: &P,
    pczt: Pczt,
    seed: &[u8],
    encoding: super::PcztEncoding,
) -> crate::Result<Vec<u8>> {
    encoding
        .serialize(sign_and_redact_pczt(params, pczt, seed)?)
        .map_err(|e| ZcashError::SigningError(format!("serialize signed PCZT: {e:?}")))
}

/// `sign_pczt`, but returns the stamped, redacted PCZT without serializing it,
/// so callers that still need the parsed value (in-memory post-sign
/// verification) avoid a byte round trip. Derives keys into a fresh
/// [`SpendAuthCache`]; the batch signing path instead reuses a request-scoped
/// cache so PCZTs for the selected account share one derivation.
#[cfg(feature = "cypherpunk")]
pub fn sign_and_redact_pczt<P: consensus::Parameters>(
    params: &P,
    pczt: Pczt,
    seed: &[u8],
) -> crate::Result<Pczt> {
    sign_and_redact_pczt_with_cache(params, pczt, seed, None, &SpendAuthCache::new(), None)
}

/// [`sign_and_redact_pczt`] with a caller-provided [`SpendAuthCache`]. When
/// `selected_account` is `Some`, every same-seed shielded authorization is
/// restricted to that reviewed account. `None` is reserved for the raw,
/// unscoped [`sign_pczt`] path. The normal batch path derives its selected
/// account key once and reuses it across PCZTs and pools. An account change
/// scrubs and replaces the slot. The cache must not be reused with another seed.
#[cfg(feature = "cypherpunk")]
pub(crate) fn sign_and_redact_pczt_with_cache<P: consensus::Parameters>(
    params: &P,
    pczt: Pczt,
    seed: &[u8],
    selected_account: Option<zcash_vendor::zip32::AccountId>,
    ask_cache: &SpendAuthCache,
    embedded_wallet: Option<&crate::multi_sig::MultiSigWallet>,
) -> crate::Result<Pczt> {
    super::validate_supported_pczt(&pczt)?;

    let seed_fingerprint =
        calculate_seed_fingerprint(seed).map_err(|e| ZcashError::SigningError(e.to_string()))?;

    let process_ironwood = super::pczt_should_process_ironwood(&pczt);

    // The orchard signer handles both the transparent inputs and the Orchard bundle
    // (the pool only changes error labels for shielded actions). Ironwood gets its own.
    let orchard_signer = SeedSigner::new(
        seed,
        seed_fingerprint,
        params.coin_type(),
        selected_account,
        ShieldedPool::Orchard,
        ask_cache,
        embedded_wallet,
    );

    // Propagate signer errors directly so strict path validation remains
    // `InvalidPczt`.
    let signer = low_level_signer::Signer::new(pczt)?;
    let signer = pczt_ext::sign_transparent(signer, &orchard_signer)?;
    let signer = pczt_ext::sign_orchard(signer, &orchard_signer)?;

    let ironwood_signer = SeedSigner::new(
        seed,
        seed_fingerprint,
        params.coin_type(),
        selected_account,
        ShieldedPool::Ironwood,
        ask_cache,
        embedded_wallet,
    );
    let signer = if process_ironwood {
        pczt_ext::sign_ironwood(signer, &ironwood_signer)?
    } else {
        signer
    };

    if orchard_signer.signed.get() + ironwood_signer.signed.get() == 0 {
        return Err(ZcashError::PcztNoMyInputs);
    }

    stamp_and_redact(signer.finish())
}

fn stamp_and_redact(pczt: Pczt) -> crate::Result<Pczt> {
    // Stamp the firmware version into `global.proprietary` so the wallet can
    // tell exactly which version of Keystone firmware produced this signature.
    // The Redactor below intentionally does not touch `global`, so this value
    // survives the redaction pass into the returned bytes.
    let stamped_pczt = Updater::new(pczt)?
        .update_global_with(|mut g| {
            g.set_proprietary(
                PROP_KEY_FW_VERSION.into(),
                KEYSTONE_FW_VERSION.encode().to_vec(),
            );
        })
        .finish();

    // Now that we've created the signature, remove optional fields that the
    // signing response does not need. This keeps the QR round trip small while
    // preserving signatures and global proprietary fields for the wallet.
    let redactor = Redactor::new(stamped_pczt)?.redact_orchard_with(redact_orchard_bundle);
    let redactor = redactor.redact_ironwood_with(redact_orchard_bundle);

    Ok(redactor
        .redact_sapling_with(|mut r| {
            r.redact_spends(|mut sr| {
                sr.clear_zkproof();
                sr.clear_recipient();
                sr.clear_value();
                sr.clear_rcm();
                sr.clear_rseed();
                sr.clear_rcv();
                sr.clear_proof_generation_key();
                sr.clear_witness();
                sr.clear_alpha();
                sr.clear_zip32_derivation();
                sr.clear_dummy_ask();
            });
            r.redact_outputs(|mut or| {
                or.clear_zkproof();
                or.clear_recipient();
                or.clear_value();
                or.clear_rseed();
                or.clear_rcv();
                or.clear_ock();
                or.clear_zip32_derivation();
                or.clear_user_address();
            });
            r.clear_bsk();
        })
        .redact_transparent_with(|mut r| {
            r.redact_inputs(|mut ir| {
                ir.clear_redeem_script();
                ir.clear_bip32_derivation();
                ir.clear_ripemd160_preimages();
                ir.clear_sha256_preimages();
                ir.clear_hash160_preimages();
                ir.clear_hash256_preimages();
            });
            r.redact_outputs(|mut or| {
                or.clear_redeem_script();
                or.clear_bip32_derivation();
                or.clear_user_address();
            });
        })
        .finish())
}

fn redact_orchard_bundle(mut r: OrchardRedactor<'_>) {
    r.redact_actions(|mut ar| {
        ar.clear_spend_recipient();
        ar.clear_spend_value();
        ar.clear_spend_rho();
        ar.clear_spend_rseed();
        ar.clear_spend_fvk();
        ar.clear_spend_witness();
        ar.clear_spend_alpha();
        ar.clear_spend_zip32_derivation();
        ar.clear_spend_dummy_sk();
        ar.clear_output_recipient();
        ar.clear_output_value();
        ar.clear_output_rseed();
        ar.clear_output_ock();
        ar.clear_output_zip32_derivation();
        ar.clear_output_user_address();
        ar.clear_rcv();
    });
    r.clear_zkproof();
    r.clear_bsk();
}

#[cfg(any(
    feature = "cypherpunk",
    all(feature = "multi_coins", not(feature = "cypherpunk"))
))]
fn transparent_key_path_for_input(
    seed: &[u8],
    input: &transparent::pczt::Input<Zatoshis>,
) -> Result<Option<String>, ZcashError> {
    let fingerprint =
        calculate_seed_fingerprint(seed).map_err(|e| ZcashError::SigningError(e.to_string()))?;

    for (pubkey, path) in input.bip32_derivation().iter() {
        let path_fingerprint = *path.seed_fingerprint();
        if fingerprint != path_fingerprint {
            continue;
        }

        let path = derivation_path_string(path.derivation_path());

        match get_public_key_by_seed(seed, &path) {
            Ok(my_pubkey) if my_pubkey.serialize().to_vec().eq(pubkey) => return Ok(Some(path)),
            Err(e) => return Err(ZcashError::SigningError(e.to_string())),
            _ => {}
        }
    }

    #[cfg(feature = "cypherpunk")]
    if let Some(path) = p2sh_key_path_from_any_derivation(seed, input)? {
        return Ok(Some(path));
    }

    Ok(None)
}

/// Our key path for a P2SH input that carries only other participants’ derivations.
///
/// Every key of a standard ZIP 48 wallet shares the derivation path, so any participant’s
/// names where our key is. The input is ours to sign when the key this seed derives there
/// is pushed by the redeem script; the check has already matched that script against the
/// imported wallet.
#[cfg(feature = "cypherpunk")]
fn p2sh_key_path_from_any_derivation(
    seed: &[u8],
    input: &transparent::pczt::Input<Zatoshis>,
) -> Result<Option<String>, ZcashError> {
    let Some(redeem_script) = input.redeem_script().as_ref() else {
        return Ok(None);
    };
    let redeem_script = redeem_script.to_bytes();

    for derivation in input.bip32_derivation().values() {
        if super::check::zip_48_scope_and_index(derivation.derivation_path()).is_none() {
            continue;
        }
        let path = derivation_path_string(derivation.derivation_path());
        let my_pubkey = get_public_key_by_seed(seed, &path)
            .map_err(|e| ZcashError::SigningError(e.to_string()))?
            .serialize();
        // A compressed key appears in a multisig script as a 33-byte push.
        let push = [&[0x21][..], &my_pubkey[..]].concat();
        if redeem_script.windows(push.len()).any(|window| window == push) {
            return Ok(Some(path));
        }
    }

    Ok(None)
}

fn derivation_path_string(path: &[zcash_vendor::bip32::ChildNumber]) -> String {
    let mut ret = "m".to_string();
    for i in path.iter() {
        if i.is_hardened() {
            ret.push_str(&format!("/{}'", i.index()));
        } else {
            ret.push_str(&format!("/{}", i.index()));
        }
    }
    ret
}

#[cfg(feature = "cypherpunk")]
use super::ShieldedPool;

#[cfg(all(test, feature = "cypherpunk"))]
mod tests {
    use zcash_vendor::zcash_protocol::consensus::NetworkType;
    use super::*;
    // RoleSigner is the upstream reference signer; tests use its sighash as the
    // bit-exact oracle for the lean pczt_ext::shielded_sig_commitment.
    use zcash_vendor::pczt::roles::redactor::Redactor;
    use zcash_vendor::pczt::roles::signer::Signer as RoleSigner;

    fn assert_invalid_pczt_message<T: core::fmt::Debug>(result: crate::Result<T>, expected: &str) {
        match result {
            Err(ZcashError::InvalidPczt(message)) if message == expected => {}
            other => panic!("unexpected InvalidPczt result: {other:?}"),
        }
    }

    use zcash_vendor::{
        pasta_curves::{group::ff::Field, Fq},
        zcash_protocol::consensus::MAIN_NETWORK,
        zip32,
    };

    fn ask_scalar_bytes(ask: &orchard::keys::SpendAuthorizingKey) -> [u8; 32] {
        let rsk = ask.randomize(&Fq::ZERO);
        (&orchard::primitives::redpallas::VerificationKey::from(&rsk)).into()
    }

    #[test]
    fn test_ask_cache_slot_replaces_cached_key() {
        let seed = [7u8; 32];
        let ask = |i: u32| {
            let osk = orchard::keys::SpendingKey::from_zip32_seed(
                &seed,
                133,
                zip32::AccountId::try_from(i).unwrap(),
            )
            .unwrap();
            orchard::keys::SpendAuthorizingKey::from(&osk)
        };
        let mut slot = AskCacheSlot::empty();
        let zero = zip32::AccountId::ZERO;
        let one = zip32::AccountId::try_from(1).unwrap();

        slot.replace(zero, ask(0));
        assert_eq!(
            ask_scalar_bytes(slot.get(zero).unwrap()),
            ask_scalar_bytes(&ask(0))
        );
        slot.replace(one, ask(1));
        assert!(slot.get(zero).is_none());
        assert_eq!(slot.cached_account(), Some(one));
    }

    #[test]
    fn test_ask_cache_shared_single_slot_consistent() {
        let seed = [7u8; 32];
        let fingerprint = calculate_seed_fingerprint(&seed).unwrap();
        let cache = SpendAuthCache::new();
        let account = |i: u32| zip32::AccountId::try_from(i).unwrap();
        let fresh = |i: u32| {
            let osk = orchard::keys::SpendingKey::from_zip32_seed(&seed, 133, account(i)).unwrap();
            ask_scalar_bytes(&orchard::keys::SpendAuthorizingKey::from(&osk))
        };

        // Separate signers model PCZT and pool passes sharing one request-scoped
        // slot. Every lookup must return the requested account's key, including
        // after replacing the cached account.
        for (pool, i) in [
            (ShieldedPool::Orchard, 0u32),
            (ShieldedPool::Ironwood, 0),
            (ShieldedPool::Ironwood, 1),
            (ShieldedPool::Orchard, 1),
            (ShieldedPool::Orchard, 0),
        ] {
            let signer = SeedSigner::new(
                &seed,
                fingerprint,
                MAIN_NETWORK.coin_type(),
                None,
                pool,
                &cache,
                None,
            );
            let bytes = signer
                .with_spend_authorizing_key(account(i), |ask| Ok(ask_scalar_bytes(ask)))
                .unwrap();
            assert_eq!(bytes, fresh(i), "account {i} must match a fresh derivation");
        }

        // The slot holds exactly the most recently used account's key.
        assert_eq!(cache.0.borrow().cached_account(), Some(account(0)));
    }

    #[test]
    fn test_ask_cache_can_be_reused_across_pczt_calls() {
        let sample = signable_sample_pczt();
        let cache = SpendAuthCache::new();

        for _ in 0..2 {
            sign_and_redact_pczt_with_cache(
                &MAIN_NETWORK,
                Pczt::parse(&sample.bytes).unwrap(),
                &sample.seed,
                None,
                &cache,
                None,
            )
            .expect("shared-cache PCZT should sign");
        }

        assert_eq!(
            cache.0.borrow().cached_account(),
            Some(zip32::AccountId::ZERO)
        );
    }

    #[test]
    fn test_scoped_signer_only_signs_selected_account() {
        let sample = crate::pczt::test_support::sample_migration_pczt_from_account(1);
        let account_one = zip32::AccountId::try_from(1).unwrap();
        let pczt = Pczt::parse(&sample.bytes).unwrap();
        let sighash = RoleSigner::new(pczt.clone(), NetworkType::Main)
            .expect("account-1 PCZT signer should initialize")
            .shielded_sighash().unwrap();
        let signed = sign_and_redact_pczt_with_cache(
            &MAIN_NETWORK,
            pczt,
            &sample.seed,
            Some(account_one),
            &SpendAuthCache::new(),
            None,
        )
        .expect("account-1 spend should sign when account 1 is selected");
        let action = signed
            .orchard()
            .actions()
            .iter()
            .find(|action| action.spend().spend_auth_sig().is_some())
            .expect("account-1 spend must be signed");
        let sig: orchard::primitives::redpallas::Signature<
            orchard::primitives::redpallas::SpendAuth,
        > = action.spend().spend_auth_sig().unwrap().into();
        let rk = orchard::primitives::redpallas::VerificationKey::<
            orchard::primitives::redpallas::SpendAuth,
        >::try_from(*action.spend().rk())
        .expect("randomized validating key must parse");
        rk.verify(&sighash, &sig)
            .expect("account-1 signature must match its randomized key");

        let result = sign_and_redact_pczt_with_cache(
            &MAIN_NETWORK,
            Pczt::parse(&sample.bytes).unwrap(),
            &sample.seed,
            Some(zip32::AccountId::ZERO),
            &SpendAuthCache::new(),
            None,
        );

        assert!(matches!(result, Err(ZcashError::PcztNoMyInputs)));
    }

    #[test]
    fn test_scoped_ironwood_signer_rejects_unselected_account() {
        let sample = crate::pczt::test_support::sample_ironwood_pczt();
        let result = sign_and_redact_pczt_with_cache(
            &MAIN_NETWORK,
            Pczt::parse(&sample.bytes).unwrap(),
            &sample.seed,
            Some(zip32::AccountId::try_from(1).unwrap()),
            &SpendAuthCache::new(),
            None,
        );

        assert!(matches!(result, Err(ZcashError::PcztNoMyInputs)));
    }

    fn signable_sample_pczt() -> crate::pczt::test_support::SamplePczt {
        crate::pczt::test_support::sample_ironwood_pczt()
    }

    #[test]
    fn test_sign_pczt_invalid_seed_fingerprint() {
        let sample = signable_sample_pczt();
        let pczt = Pczt::parse(&sample.bytes).unwrap();
        let mismatched_seed = [9u8; 32];

        let result = sign_pczt(&MAIN_NETWORK, pczt, &mismatched_seed);
        assert!(matches!(result, Err(ZcashError::PcztNoMyInputs)));
    }

    // Consensus guard: the lean byte-level sighash (pczt_ext::shielded_sig_commitment) MUST
    // equal the upstream RoleSigner sighash for every shielded shape we sign. These assert it
    // bit-exact for an Orchard-only tx, a dual-pool Orchard->Ironwood migration, and an
    // Ironwood spend, so any upstream sighash change turns CI red instead of silently
    // producing wrong signatures on-device.
    #[test]
    fn test_lean_sighash_transparent_only_v6() {
        struct SighashCapture(Cell<Option<[u8; 32]>>);

        impl PcztSigner for SighashCapture {
            type Error = ZcashError;

            fn sign_transparent<F>(
                &self,
                index: usize,
                input: &mut transparent::pczt::Input<Zatoshis>,
                hash: F,
            ) -> Result<(), Self::Error>
            where
                F: FnOnce(SignableInput<Zatoshis>) -> [u8; 32],
            {
                self.0.set(Some(
                    input
                        .with_signable_input(index, hash)
                        .expect("transparent input should be signable"),
                ));
                Ok(())
            }

            fn sign_orchard(
                &self,
                _action: &mut orchard::pczt::Action,
                _hash: Hash,
            ) -> Result<(), Self::Error> {
                Ok(())
            }
        }

        let sample = crate::pczt::legacy_test_support::legacy_transparent_v6_sample();
        let pczt = Pczt::parse(&sample.bytes).unwrap();
        let oracle = RoleSigner::new(pczt.clone(), NetworkType::Main)
            .unwrap()
            .transparent_sighash(0)
            .unwrap();
        let capture = SighashCapture(Cell::new(None));

        pczt_ext::sign_transparent(low_level_signer::Signer::new(pczt).unwrap(), &capture).unwrap();

        assert_eq!(capture.0.get(), Some(oracle));
    }

    #[test]
    fn test_lean_sighash_control_orchard_only() {
        let sample = crate::pczt::test_support::sample_orchard_change_pczt();
        let pczt = Pczt::parse(&sample.bytes).unwrap();
        let oracle = RoleSigner::new(pczt.clone(), NetworkType::Main).unwrap().shielded_sighash().unwrap();
        let lean: [u8; 32] = zcash_vendor::pczt_ext::shielded_sig_commitment(&pczt, 0, None)
            .as_bytes()
            .try_into()
            .unwrap();
        assert_eq!(
            lean, oracle,
            "orchard-only: lean 4-node sighash should already equal RoleSigner"
        );
    }

    #[test]
    fn test_lean_sighash_migration_dualpool() {
        let sample = crate::pczt::test_support::sample_migration_pczt();
        let pczt = Pczt::parse(&sample.bytes).unwrap();
        let oracle = RoleSigner::new(pczt.clone(), NetworkType::Main).unwrap().shielded_sighash().unwrap();
        let lean: [u8; 32] = zcash_vendor::pczt_ext::shielded_sig_commitment(&pczt, 0, None)
            .as_bytes()
            .try_into()
            .unwrap();
        assert_eq!(
            lean, oracle,
            "migration: lean sighash must match RoleSigner v6 (Ironwood) sighash"
        );
    }

    #[test]
    fn test_lean_sighash_ironwood_spend() {
        // Exercises a populated Ironwood bundle with a real spend action.
        let sample = crate::pczt::test_support::sample_ironwood_pczt();
        let pczt = Pczt::parse(&sample.bytes).unwrap();
        let oracle = RoleSigner::new(pczt.clone(), NetworkType::Main).unwrap().shielded_sighash().unwrap();
        let lean: [u8; 32] = zcash_vendor::pczt_ext::shielded_sig_commitment(&pczt, 0, None)
            .as_bytes()
            .try_into()
            .unwrap();
        assert_eq!(
            lean, oracle,
            "ironwood-spend: lean sighash must match RoleSigner v6 sighash"
        );
    }

    // End-to-end: an Orchard->Ironwood migration signs the Orchard spend and leaves the
    // output-only Ironwood bundle unsigned.
    #[test]
    fn test_sign_pczt_migration_signs_orchard_only() {
        let sample = crate::pczt::test_support::sample_migration_pczt();
        let signed = sign_pczt(
            &MAIN_NETWORK,
            Pczt::parse(&sample.bytes).unwrap(),
            &sample.seed,
        )
        .expect("migration PCZT should sign");
        let parsed = Pczt::parse(&signed).expect("signed migration PCZT must parse");
        assert!(
            parsed
                .orchard()
                .actions()
                .iter()
                .any(|a| a.spend().spend_auth_sig().is_some()),
            "migration Orchard spend must be authorized",
        );
        assert!(
            parsed
                .ironwood()
                .actions()
                .iter()
                .all(|a| a.spend().spend_auth_sig().is_none()),
            "output-only Ironwood bundle must not be authorized",
        );
    }

    #[test]
    fn test_sign_pczt_ironwood_spend() {
        let sample = crate::pczt::test_support::sample_ironwood_pczt();
        let pczt = Pczt::parse(&sample.bytes).unwrap();

        let base_sighash = RoleSigner::new(pczt.clone(), NetworkType::Main)
            .expect("Ironwood PCZT signer should initialize")
            .shielded_sighash().unwrap();
        // Mirror the wallet's batch redaction: clearing the anchor rebuilds the
        // anchor-elided request the wallet sends for batch PCZTs, with the
        // full-anchor PCZT as its own oracle. The v6 Ironwood sighash does not
        // commit the anchor, so the elided form must leave the shielded sighash
        // unchanged; a client-provided anchor may equally stay on the wire.
        let cleared_anchor_pczt = Redactor::new(pczt.clone()).unwrap()
            .redact_ironwood_with(|mut r| r.clear_anchor())
            .finish();
        assert_ne!(
            pczt.ironwood().anchor(),
            cleared_anchor_pczt.ironwood().anchor()
        );
        assert_eq!(
            base_sighash,
            RoleSigner::new(cleared_anchor_pczt, NetworkType::Main)
                .expect("anchor-cleared Ironwood PCZT signer should initialize")
                .shielded_sighash().unwrap(),
            "v6 Ironwood spend signatures must not commit to the anchor"
        );

        let signed_pczt_bytes =
            sign_pczt(&MAIN_NETWORK, pczt, &sample.seed).expect("Ironwood PCZT should sign");
        let parsed = Pczt::parse(&signed_pczt_bytes).expect("signed PCZT must parse");

        let stamp = parsed
            .global()
            .proprietary()
            .get(PROP_KEY_FW_VERSION)
            .expect("firmware version stamp must be present");
        assert_eq!(stamp, &KEYSTONE_FW_VERSION.encode().to_vec());
        assert!(
            parsed
                .ironwood()
                .actions()
                .iter()
                .any(|action| action.spend().spend_auth_sig().is_some()),
            "Ironwood spend authorization signature must be present",
        );
        for action in parsed.ironwood().actions().iter() {
            if let Some(sig) = action.spend().spend_auth_sig() {
                let rk = orchard::primitives::redpallas::VerificationKey::<
                    orchard::primitives::redpallas::SpendAuth,
                >::try_from(*action.spend().rk())
                .expect("Ironwood randomized validating key must parse");
                let sig: orchard::primitives::redpallas::Signature<
                    orchard::primitives::redpallas::SpendAuth,
                > = (*sig).into();

                rk.verify(&base_sighash, &sig)
                    .expect("Ironwood spend authorization signature must match v6 sighash");
            }
        }
        assert!(
            signed_pczt_bytes.len() < sample.bytes.len(),
            "signed response should be redacted",
        );
    }

    #[test]
    fn test_sign_pczt_ironwood_spend_rejects_unsupported_zip32_path() {
        let sample = crate::pczt::test_support::sample_ironwood_pczt();
        for (path, reason) in crate::pczt::test_support::unsupported_orchard_spend_paths() {
            let pczt = crate::pczt::test_support::ironwood_pczt_with_spend_derivation(
                &sample.bytes,
                sample.seed_fingerprint,
                path,
            );

            assert_invalid_pczt_message(
                sign_pczt(&MAIN_NETWORK, Pczt::parse(&pczt).unwrap(), &sample.seed),
                &alloc::format!("unsupported Ironwood spend ZIP 32 derivation path: {reason}"),
            );
        }
    }

    #[test]
    fn test_sign_pczt_ironwood_spend_ignores_dummy_zip32_metadata() {
        let sample = crate::pczt::test_support::sample_ironwood_pczt_with_dummy_keys();
        let pczt = crate::pczt::test_support::ironwood_pczt_with_dummy_spend_derivation(
            &sample.bytes,
            sample.seed_fingerprint,
            crate::pczt::test_support::orchard_spend_path(MAIN_NETWORK.coin_type(), 1),
        );

        // The padding actions still carry their dummy keys, so finalize the IO as a
        // coordinator does: that signs each one and drops the key, which both satisfies
        // canonical's refusal to hand a signer dummy secrets and leaves the signatures
        // that make this firmware skip those actions instead of trying to sign them.
        let pczt = zcash_vendor::pczt::roles::io_finalizer::IoFinalizer::new(
            Pczt::parse(&pczt).unwrap(),
        )
        .finalize_io(crate::rng::DeviceRng)
        .expect("the sample finalizes");
        let signed = sign_pczt(&MAIN_NETWORK, pczt, &sample.seed)
            .expect("dummy spend ZIP 32 metadata must not block signing real spends");
        let parsed = Pczt::parse(&signed).expect("signed PCZT must parse");
        assert!(
            parsed
                .ironwood()
                .actions()
                .iter()
                .any(|action| action.spend().spend_auth_sig().is_some()),
            "Ironwood spend authorization signature must be present",
        );
    }

    #[test]
    fn test_sign_pczt_skips_finalized_redacted_dummy_spend() {
        let sample = crate::pczt::test_support::sample_ironwood_pczt_with_dummy_keys();
        let pczt = crate::pczt::test_support::ironwood_pczt_with_dummy_spend_derivation(
            &sample.bytes,
            sample.seed_fingerprint,
            crate::pczt::test_support::orchard_spend_path(MAIN_NETWORK.coin_type(), 0),
        );
        let pczt = Pczt::parse(&pczt).unwrap();
        let mut dummy_indices = Vec::new();
        let pczt = zcash_vendor::pczt::roles::verifier::Verifier::new(pczt).expect("PCZT validates")
            .with_ironwood::<(), _>(|bundle| {
                dummy_indices.extend(bundle.actions().iter().enumerate().filter_map(
                    |(index, action)| {
                        matches!(action.spend().value().map(|value| value.inner()), Some(0))
                            .then_some(index)
                    },
                ));
                Ok(())
            })
            .unwrap()
            .finish();
        assert!(!dummy_indices.is_empty());
        let pczt = zcash_vendor::pczt::roles::io_finalizer::IoFinalizer::new(pczt)
            .finalize_io(crate::rng::DeviceRng)
            .unwrap();
        let pczt = zcash_vendor::pczt::roles::verifier::Verifier::new(pczt).expect("PCZT validates")
            .with_ironwood::<(), _>(|bundle| {
                for index in &dummy_indices {
                    let spend = bundle.actions()[*index].spend();
                    assert!(spend.dummy_sk().is_none());
                    assert!(spend.spend_auth_sig().is_some());
                    assert!(spend.alpha().is_some());
                    assert!(spend.zip32_derivation().is_some());
                }
                Ok(())
            })
            .unwrap()
            .finish();

        // Match Vizor's batch transport after IO finalization: the finalizer
        // consumed dummy_sk, then redaction removed the dummy signature and
        // alpha while retaining the output action's spend derivation.
        let pczt = Redactor::new(pczt).unwrap()
            .redact_ironwood_with(|mut bundle| {
                bundle.redact_actions(|mut action| {
                    action.clear_spend_fvk();
                    action.clear_spend_auth_sig();
                });
                for index in dummy_indices {
                    bundle.redact_action(index, |mut action| {
                        action.clear_spend_alpha();
                    });
                }
            })
            .finish();

        let signed = sign_pczt(&MAIN_NETWORK, pczt, &sample.seed)
            .expect("finalized redacted dummy spend must not block the real signature");
        let signed_count = Pczt::parse(&signed)
            .unwrap()
            .ironwood()
            .actions()
            .iter()
            .filter(|action| action.spend().spend_auth_sig().is_some())
            .count();
        assert_eq!(signed_count, 1, "only the real spend should be signed");
    }

    /// The unchecked path too derives under the network's coin type: on testnet the
    /// spends are at `m/32'/1'/…`, and a signer fixed to 133 refuses them.
    #[test]
    fn test_sign_pczt_testnet_orchard_spend() {
        let sample = crate::pczt::test_support::sample_testnet_orchard_change_pczt();
        let pczt = Pczt::parse(&sample.bytes).unwrap();

        let signed = sign_pczt(
            &crate::pczt::test_support::Nu6_3TestNetwork,
            pczt,
            &sample.seed,
        )
        .expect("testnet Orchard spend should sign");
        let signed_actions = Pczt::parse(&signed)
            .expect("signed PCZT must parse")
            .orchard()
            .actions()
            .iter()
            .filter(|action| action.spend().spend_auth_sig().is_some())
            .count();
        assert_eq!(signed_actions, 2);
    }

    #[test]
    fn test_sign_pczt_orchard_change_output_spend() {
        let sample = crate::pczt::test_support::sample_orchard_change_pczt();
        let pczt = Pczt::parse(&sample.bytes).unwrap();

        let signed = sign_pczt(&MAIN_NETWORK, pczt, &sample.seed)
            .expect("Orchard change output spend should sign");
        let parsed = Pczt::parse(&signed).expect("signed PCZT must parse");
        let signed_actions = parsed
            .orchard()
            .actions()
            .iter()
            .filter(|action| action.spend().spend_auth_sig().is_some())
            .count();
        assert_eq!(
            signed_actions, 2,
            "real spend and wallet controlled zero value spend must be signed",
        );
    }

    fn pczt_with_min_version(min_version: &[u8]) -> Pczt {
        let sample = signable_sample_pczt();
        let base = Pczt::parse(&sample.bytes).unwrap();
        let min_version = min_version.to_vec();
        Updater::new(base).unwrap()
            .update_global_with(|mut g| {
                g.set_proprietary("test:min_fw_version".to_string(), min_version);
            })
            .finish()
    }

    fn test_seed() -> Vec<u8> {
        [7u8; 32].to_vec()
    }

    #[test]
    fn firmware_equal_version_stamps_response() {
        let pczt = pczt_with_min_version(&KEYSTONE_FW_VERSION.encode());
        let signed =
            sign_pczt(&MAIN_NETWORK, pczt, &test_seed()).expect("equal-version PCZT should sign");
        let parsed = Pczt::parse(&signed).expect("signed PCZT must parse");

        let stamp = parsed
            .global()
            .proprietary()
            .get(PROP_KEY_FW_VERSION)
            .expect("firmware version stamp must be present");
        assert_eq!(stamp, &KEYSTONE_FW_VERSION.encode().to_vec());

        let request_min = parsed
            .global()
            .proprietary()
            .get("test:min_fw_version")
            .expect("request min-version should round-trip");
        assert_eq!(request_min, &KEYSTONE_FW_VERSION.encode().to_vec());
    }

    #[test]
    fn firmware_older_min_version_still_stamps_response() {
        let pczt = pczt_with_min_version(&[1, 0, 0]);
        let signed =
            sign_pczt(&MAIN_NETWORK, pczt, &test_seed()).expect("older-min PCZT should sign");
        let parsed = Pczt::parse(&signed).expect("signed PCZT must parse");

        let stamp = parsed
            .global()
            .proprietary()
            .get(PROP_KEY_FW_VERSION)
            .expect("firmware version stamp must be present");
        assert_eq!(stamp, &KEYSTONE_FW_VERSION.encode().to_vec());
    }

    #[test]
    fn malformed_min_version_round_trips_and_stamps() {
        let pczt = pczt_with_min_version(&[1, 2]);
        let signed = sign_pczt(&MAIN_NETWORK, pczt, &test_seed())
            .expect("malformed min bytes must not block signing");
        let parsed = Pczt::parse(&signed).expect("signed PCZT must parse");

        let stamp = parsed
            .global()
            .proprietary()
            .get(PROP_KEY_FW_VERSION)
            .expect("firmware version stamp must be present");
        assert_eq!(stamp, &KEYSTONE_FW_VERSION.encode().to_vec());

        let request_min = parsed
            .global()
            .proprietary()
            .get("test:min_fw_version")
            .expect("wallet-set min key must survive round trip");
        assert_eq!(request_min.as_slice(), &[1u8, 2][..]);
    }
}

#[cfg(all(test, feature = "multi_coins", not(feature = "cypherpunk")))]
mod legacy_tests {
    use super::*;
    use zcash_vendor::zcash_protocol::consensus::MAIN_NETWORK;

    #[test]
    fn legacy_signing_accepts_transparent_only_v6_pczt() {
        let sample = super::super::legacy_test_support::legacy_transparent_v6_sample();
        let signed = sign_pczt(
            &MAIN_NETWORK,
            Pczt::parse(&sample.bytes).unwrap(),
            &sample.seed,
        )
        .expect("transparent-only v6 PCZT should sign");
        let signed = Pczt::parse(&signed).unwrap();

        assert!(super::super::pczt_is_v6(&signed));
        assert_eq!(
            signed.global().proprietary().get(PROP_KEY_FW_VERSION),
            Some(&KEYSTONE_FW_VERSION.encode().to_vec())
        );
    }
}
