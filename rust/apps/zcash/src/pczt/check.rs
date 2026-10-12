// checking logic for PCZT

#[cfg(feature = "cypherpunk")]
use zcash_vendor::zcash_protocol::value::Zatoshis;
use alloc::vec;
use alloc::{format, string::ToString};

use crate::errors::ZcashError;
use crate::multi_sig::{zip48_fields, MultiSigWallet};
use zcash_vendor::zcash_script::script::Evaluable;

#[cfg(feature = "cypherpunk")]
use zcash_vendor::{
    orchard::{self, keys::FullViewingKey, value::ValueSum},
    zcash_keys::keys::UnifiedFullViewingKey,
};

use zcash_vendor::{
    pczt::{self, roles::verifier::Verifier, Pczt},
    ripemd::Ripemd160,
    sha2::{Digest, Sha256},
    transparent::{self, address::TransparentAddress},
    zcash_keys::keys::transparent::AccountPubKey,
    zcash_address::{ToAddress, ZcashAddress},
    zcash_protocol::consensus::{self},
    zip32,
};

#[cfg(feature = "cypherpunk")]
use keystore::algorithms::zcash::zip32_account_path;
#[cfg(feature = "cypherpunk")]
use zcash_vendor::zcash_protocol::consensus::NetworkConstants;

#[cfg(feature = "cypherpunk")]
use super::parse::WalletKeys;
#[cfg(feature = "cypherpunk")]
use super::structs::{ParsedOrchard, ParsedTo};
#[cfg(feature = "cypherpunk")]
use super::ShieldedPool;

#[cfg(feature = "cypherpunk")]
fn map_orchard_verifier_error(
    error: pczt::roles::verifier::OrchardError<ZcashError>,
) -> ZcashError {
    match error {
        pczt::roles::verifier::OrchardError::Custom(error) => error,
        error => ZcashError::InvalidDataError(format!("{error:?}")),
    }
}

#[cfg(feature = "cypherpunk")]
pub fn check_pczt_orchard<P: consensus::Parameters>(
    params: &P,
    seed_fingerprint: &[u8; 32],
    account_index: zip32::AccountId,
    ufvk: &UnifiedFullViewingKey,
    pczt: &Pczt,
) -> Result<(), ZcashError> {
    super::validate_supported_pczt(pczt)?;
    let keys = WalletKeys::derive(ufvk)?;
    let should_process_ironwood = super::pczt_should_process_ironwood(pczt);
    let verifier = Verifier::new(pczt.clone())?
        .with_orchard(|bundle| {
            check_shielded_bundle(
                params,
                seed_fingerprint,
                account_index,
                ufvk,
                &keys,
                bundle,
                ShieldedPool::Orchard,
            )
            .map_err(pczt::roles::verifier::OrchardError::Custom)?;
            Ok(())
        })
        .map_err(map_orchard_verifier_error)?;
    if should_process_ironwood {
        verifier
            .with_ironwood(|bundle| {
                check_shielded_bundle(
                    params,
                    seed_fingerprint,
                    account_index,
                    ufvk,
                    &keys,
                    bundle,
                    ShieldedPool::Ironwood,
                )
                .map_err(pczt::roles::verifier::OrchardError::Custom)?;
                Ok(())
            })
            .map_err(map_orchard_verifier_error)?;
    }
    Ok(())
}

/// Shielded display rows and checked actions produced by one validation pass.
/// A pool is `None` when it contains no displayable actions.
#[cfg(feature = "cypherpunk")]
pub(crate) struct CheckedShieldedParse {
    pub(crate) orchard: Option<ParsedOrchard>,
    pub(crate) ironwood: Option<ParsedOrchard>,
    pub(crate) checked_actions: alloc::vec::Vec<ShieldedAction>,
}

/// Identifies a checked Orchard or Ironwood action and retains the spend fields
/// needed to evaluate its signability after the remaining PCZT checks.
#[cfg(feature = "cypherpunk")]
pub(crate) struct ShieldedAction {
    pub(crate) pool: ShieldedPool,
    pub(crate) index: usize,
    pub(crate) spend_value: Option<u64>,
    pub(crate) spend_has_dummy_sk: bool,
    pub(crate) spend_derivation: Option<([u8; 32], alloc::vec::Vec<zip32::ChildIndex>)>,
}

/// Validates shielded actions while collecting their [`ParsedOrchard`] display
/// rows and the [`ShieldedAction`] values needed by the later batch policy. The
/// result feeds [`super::parse::parse_pczt_cypherpunk_with_checked_shielded`]
/// without another shielded bundle walk.
///
/// The caller supplies the batch's [`WalletKeys`] and must run
/// `validate_supported_pczt` first to preserve validation ordering. The
/// PCZT owned by the Verifier is returned with the checked actions for later
/// checks.
#[cfg(feature = "cypherpunk")]
pub(crate) fn check_and_parse_pczt_shielded<P: consensus::Parameters>(
    params: &P,
    seed_fingerprint: &[u8; 32],
    account_index: zip32::AccountId,
    ufvk: &UnifiedFullViewingKey,
    keys: &WalletKeys,
    pczt: Pczt,
) -> Result<(CheckedShieldedParse, Pczt), ZcashError> {
    let mut parsed_orchard = None;
    let mut checked_actions = alloc::vec::Vec::new();
    let mut parsed_ironwood = None;
    let should_process_ironwood = super::pczt_should_process_ironwood(&pczt);

    // Validate Orchard while collecting the rows shown during review.
    let verifier = Verifier::new(pczt)?
        .with_orchard(|bundle| {
            parsed_orchard = check_and_parse_shielded_bundle(
                params,
                seed_fingerprint,
                account_index,
                ufvk,
                keys,
                bundle,
                ShieldedPool::Orchard,
                &mut checked_actions,
            )
            .map_err(pczt::roles::verifier::OrchardError::Custom)?;
            Ok(())
        })
        .map_err(map_orchard_verifier_error)?;

    // Continue through Ironwood when this transaction version enables it.
    let verifier = if should_process_ironwood {
        verifier
            .with_ironwood(|bundle| {
                parsed_ironwood = check_and_parse_shielded_bundle(
                    params,
                    seed_fingerprint,
                    account_index,
                    ufvk,
                    keys,
                    bundle,
                    ShieldedPool::Ironwood,
                    &mut checked_actions,
                )
                .map_err(pczt::roles::verifier::OrchardError::Custom)?;
                Ok(())
            })
            .map_err(map_orchard_verifier_error)?
    } else {
        verifier
    };

    // Return the verifier-owned PCZT for the remaining checks.
    Ok((
        CheckedShieldedParse {
            orchard: parsed_orchard,
            ironwood: parsed_ironwood,
            checked_actions,
        },
        verifier.finish(),
    ))
}

pub fn check_pczt_transparent<P: consensus::Parameters>(
    params: &P,
    seed_fingerprint: &[u8; 32],
    account_index: zip32::AccountId,
    xpub: &AccountPubKey,
    multi_sig: Option<&MultiSigWallet>,
    pczt: &Pczt,
    check_sfp: bool,
) -> Result<bool, ZcashError> {
    super::validate_supported_pczt(pczt)?;
    // A PCZT carrying its own ZIP 48 descriptor names the policy its signature commits
    // to, so it is preferred over whatever wallet the user happens to have selected. An
    // unusable descriptor is refused rather than fallen back from.
    let embedded = zip48_fields::embedded_wallet(params, pczt)?;
    let multi_sig = embedded.as_ref().or(multi_sig);
    let mut has_my_input = false;
    Verifier::new(pczt.clone())?
        .with_transparent(|bundle| {
            has_my_input = check_transparent(
                params,
                seed_fingerprint,
                account_index,
                xpub,
                multi_sig,
                bundle,
                check_sfp,
            )
            .map_err(pczt::roles::verifier::TransparentError::Custom)?;
            Ok(())
        })
        .map_err(|e| match e {
            pczt::roles::verifier::TransparentError::Custom(e) => e,
            _e => ZcashError::InvalidDataError(format!("{:?}", _e)),
        })?;
    Ok(has_my_input)
}

fn check_transparent<P: consensus::Parameters>(
    params: &P,
    seed_fingerprint: &[u8; 32],
    account_index: zip32::AccountId,
    xpub: &AccountPubKey,
    multi_sig: Option<&MultiSigWallet>,
    bundle: &transparent::pczt::Bundle<Zatoshis>,
    check_sfp: bool,
) -> Result<bool, ZcashError> {
    let mut has_my_input = false;
    bundle.inputs().iter().try_for_each(|input| {
        check_transparent_sighash_type(input)?;
        let _has = check_transparent_input(
            params,
            seed_fingerprint,
            account_index,
            xpub,
            multi_sig,
            input,
        )?;
        if _has {
            has_my_input = true;
        }
        Ok::<_, ZcashError>(())
    })?;
    bundle.outputs().iter().try_for_each(|output| {
        check_transparent_output(
            params,
            seed_fingerprint,
            account_index,
            xpub,
            multi_sig,
            output,
        )?;
        Ok::<_, ZcashError>(())
    })?;
    if check_sfp && !has_my_input {
        return Err(ZcashError::PcztNoMyInputs);
    }
    Ok(has_my_input)
}

/// Refuses a transparent input that is not signed with `SIGHASH_ALL`.
///
/// `pczt_ext::transparent_sig_digest` asserts this — "this should have been checked
/// earlier" — and nothing checked it earlier, so a PCZT naming any other sighash type
/// reached that assert and panicked. A PCZT is untrusted input and its sighash type
/// survives `Pczt::parse`, so the panic was reachable from a scanned QR code even though
/// no builder in these crates emits one: `InputUpdater` has no setter for the field.
///
/// Only `SIGHASH_ALL` is signed because it is the only type the digest implementation
/// covers; the others change which parts of the transaction the signature commits to, and
/// a signature over less than the whole transaction is not one this device should make.
fn check_transparent_sighash_type(input: &transparent::pczt::Input<Zatoshis>) -> Result<(), ZcashError> {
    let sighash_type = input.sighash_type().encode();
    if sighash_type != zcash_vendor::pczt_ext::SIGHASH_ALL {
        return Err(ZcashError::InvalidPczt(format!(
            "transparent input sighash type {sighash_type:#04x} is not SIGHASH_ALL"
        )));
    }
    Ok(())
}

fn check_transparent_input<P: consensus::Parameters>(
    params: &P,
    seed_fingerprint: &[u8; 32],
    account_index: zip32::AccountId,
    xpub: &AccountPubKey,
    multi_sig: Option<&MultiSigWallet>,
    input: &transparent::pczt::Input<Zatoshis>,
) -> Result<bool, ZcashError> {
    let script = input.script_pubkey().clone();
    match TransparentAddress::from_script_from_chain(&script) {
        Some(TransparentAddress::PublicKeyHash(hash)) => {
            // 1: find my derivation (none means the input isn't ours, pass)
            input
                .bip32_derivation()
                .iter()
                .find(|(_pubkey, derivation)| seed_fingerprint == derivation.seed_fingerprint())
                .map_or(Ok(false), |(pubkey, derivation)| {
                    // 2: derive my pubkey
                    super::check_transparent_derivation(
                        params,
                        account_index,
                        xpub,
                        pubkey,
                        derivation,
                        "input",
                    )?;
                    // 3: check script pubkey
                    if hash[..] != Ripemd160::digest(Sha256::digest(pubkey))[..] {
                        return Err(ZcashError::InvalidPczt(
                            "transparent input script pubkey mismatch".to_string(),
                        ));
                    }
                    Ok(true)
                })
        }
        Some(TransparentAddress::ScriptHash(hash)) => {
            p2sh_input_is_ours(seed_fingerprint, multi_sig, input, &hash)
        }
        None => Err(ZcashError::InvalidPczt(
            "transparent input script pubkey is not a supported script".to_string(),
        )),
    }
}

/// Whether a P2SH input is one the imported multi-sig wallet can spend.
///
/// A P2SH scriptPubKey commits only to the hash of a redeem script, so — unlike P2PKH,
/// where the scriptPubKey commits to our pubkey directly — the BIP 32 derivation the PCZT
/// supplies proves nothing on its own. The input is ours only if the wallet itself would
/// have produced this exact script:
///
/// 1. an imported wallet is required, and
/// 2. the PCZT must supply the redeem script, and
/// 3. it must hash to the script hash in the scriptPubKey, and
/// 4. the wallet must derive that same address and redeem script at the claimed scope and
///    index.
///
/// Step 4 subsumes checking that our own key appears in the script: the derivation names a
/// scope and index, and `derive_address` rebuilds the sorted-multisig script from every
/// participant key — ours among them — so a script we can reproduce is one we are party to.
pub(crate) fn p2sh_input_is_ours(
    seed_fingerprint: &[u8; 32],
    multi_sig: Option<&MultiSigWallet>,
    input: &transparent::pczt::Input<Zatoshis>,
    script_hash: &[u8; 20],
) -> Result<bool, ZcashError> {
    // A PCZT carrying its own `zip48:path` says where to look without needing a BIP 32
    // derivation, which a stateless spend need not contain at all: a coordinator knowing
    // the wallet only from its key information vector has no seed fingerprint of ours to
    // attach. What the script is checked against is unchanged.
    if let Some(wallet) = multi_sig {
        if let Some(path) = input.proprietary().get(zip48_fields::PROPRIETARY_PATH) {
            let path = zip48_fields::Zip48Path::from_bytes(path)?;
            return p2sh_matches_wallet_at(
                wallet,
                path.scope(),
                path.index(),
                input.redeem_script().as_ref().map(|s| s.to_bytes()),
                // Nothing can be signed without it, so an input lacking one is malformed
                // rather than somebody else's.
                RedeemScript::Required,
                script_hash,
                "input",
            );
        }
    }

    p2sh_is_ours(
        seed_fingerprint,
        multi_sig,
        input.bip32_derivation(),
        input.redeem_script().as_ref().map(|s| s.to_bytes()),
        script_hash,
        "input",
    )
}

/// The same rule for a transparent output, which is how a P2SH change output is
/// recognized. An output we cannot prove is ours is shown as a payment to someone else,
/// which is the safe way round: marking it change would hide it from the user.
pub(crate) fn p2sh_output_is_ours(
    seed_fingerprint: &[u8; 32],
    multi_sig: Option<&MultiSigWallet>,
    output: &transparent::pczt::Output<Zatoshis>,
    script_hash: &[u8; 20],
) -> Result<bool, ZcashError> {
    // An output is change only on the internal branch. One carrying a `/0` path pays the
    // account's own receive address, which is a payment: the funds leave this spend's
    // change and have to be rediscovered by syncing, so calling it change would
    // understate what the transaction sends.
    if let Some(wallet) = multi_sig {
        if let Some(path) = output.proprietary().get(zip48_fields::PROPRIETARY_PATH) {
            let path = zip48_fields::Zip48Path::from_bytes(path)?;
            if path.scope() != zip32::Scope::Internal {
                return Ok(false);
            }
            return p2sh_matches_wallet_at(
                wallet,
                path.scope(),
                path.index(),
                output.redeem_script().as_ref().map(|s| s.to_bytes()),
                // An output is never satisfied by this transaction, so a coordinator has
                // no reason to carry its redeem script and most do not. The script hash
                // the wallet derives is what proves the funds come back to it.
                RedeemScript::Optional,
                script_hash,
                "output",
            );
        }
    }

    p2sh_is_ours(
        seed_fingerprint,
        multi_sig,
        output.bip32_derivation(),
        output.redeem_script().as_ref().map(|s| s.to_bytes()),
        script_hash,
        "output",
    )
}

fn p2sh_is_ours(
    seed_fingerprint: &[u8; 32],
    multi_sig: Option<&MultiSigWallet>,
    bip32_derivation: &alloc::collections::BTreeMap<
        [u8; 33],
        transparent::pczt::Bip32Derivation,
    >,
    redeem_script: Option<alloc::vec::Vec<u8>>,
    script_hash: &[u8; 20],
    field_label: &str,
) -> Result<bool, ZcashError> {
    // Without a wallet there is nothing to check the script against, so the input is
    // simply not ours. This is not an error: a PCZT may legitimately spend P2SH inputs
    // belonging to someone else.
    let Some(wallet) = multi_sig else {
        return Ok(false);
    };

    // The derivation only names the address to check. Ours is preferred, but any
    // participant’s ZIP 48 derivation will do: every key of a standard wallet shares the
    // path, and a coordinator that knows the wallet only from its key information vector
    // has no seed fingerprint of ours to attach. The checks below establish ownership.
    let (scope, index) = match bip32_derivation
        .values()
        .find(|derivation| seed_fingerprint == derivation.seed_fingerprint())
    {
        // A BIP 44 derivation is genuinely ours but says nothing about who can spend a
        // P2SH script, so it is not evidence here.
        Some(derivation) => {
            zip_48_scope_and_index(derivation.derivation_path()).ok_or_else(|| {
                ZcashError::InvalidPczt(format!(
                    "transparent P2SH {field_label} bip32 derivation is not a ZIP 48 path"
                ))
            })?
        }
        None => match bip32_derivation
            .values()
            .find_map(|derivation| zip_48_scope_and_index(derivation.derivation_path()))
        {
            Some(scope_and_index) => scope_and_index,
            // One naming no ZIP 48 address at all is somebody else's.
            None => return Ok(false),
        },
    };

    p2sh_matches_wallet_at(
        wallet,
        scope,
        index,
        redeem_script,
        RedeemScript::Required,
        script_hash,
        field_label,
    )
}

/// Whether the PCZT has to supply the redeem script of a P2SH field for that field to be
/// recognized as the wallet's.
enum RedeemScript {
    /// Its absence is malformed, because the field cannot be used without it.
    Required,
    /// The field may omit it, and one that is present must still match.
    Optional,
}

/// Whether a P2SH script is the one `wallet` derives at `(scope, index)`.
///
/// Split out of [`p2sh_is_ours`] so that a PCZT carrying its own `zip48:path` can give
/// the position directly. The checks are the same either way; only where the position
/// comes from differs.
fn p2sh_matches_wallet_at(
    wallet: &MultiSigWallet,
    scope: zip32::Scope,
    index: u32,
    redeem_script: Option<alloc::vec::Vec<u8>>,
    requirement: RedeemScript,
    script_hash: &[u8; 20],
    field_label: &str,
) -> Result<bool, ZcashError> {
    let redeem_script = match (redeem_script, requirement) {
        (Some(redeem_script), _) => {
            if script_hash[..] != Ripemd160::digest(Sha256::digest(&redeem_script))[..] {
                return Err(ZcashError::InvalidPczt(format!(
                    "transparent P2SH {field_label} redeem script does not match its script hash"
                )));
            }
            Some(redeem_script)
        }
        (None, RedeemScript::Required) => {
            return Err(ZcashError::InvalidPczt(format!(
                "transparent P2SH {field_label} has no redeem script"
            )))
        }
        (None, RedeemScript::Optional) => None,
    };

    let (expected_address, expected_redeem_script) =
        crate::multi_sig::address::derive_address(wallet, scope, index)?;
    let expected_hash = match expected_address {
        TransparentAddress::ScriptHash(hash) => hash,
        _ => {
            return Err(ZcashError::InvalidPczt(
                "multi-sig wallet did not derive a P2SH address".to_string(),
            ))
        }
    };
    // The script hash is what the chain pays, so comparing it against the one the wallet
    // derives is the whole of the proof. A redeem script, where there is one, has already
    // been checked to hash to that same value, so this only catches the case of two
    // scripts sharing a hash.
    if &expected_hash != script_hash
        || redeem_script.is_some_and(|script| expected_redeem_script.to_bytes() != script)
    {
        return Err(ZcashError::PcztNotMyMultiSigWallet(field_label.to_string()));
    }

    Ok(true)
}

/// Splits a ZIP 48 derivation path into the scope and address index it names.
///
/// Returns `None` for anything that is not
/// `m/48'/<coin>'/<account>'/133000'/<scope>/<index>` with a non-hardened scope and index.
pub(crate) fn zip_48_scope_and_index(
    path: &[zcash_vendor::bip32::ChildNumber],
) -> Option<(zip32::Scope, u32)> {
    match path {
        [purpose, _coin_type, _account, script_type, scope, index]
            if purpose.is_hardened()
                && purpose.index() == 48
                && script_type.is_hardened()
                && script_type.index() == crate::multi_sig::ZIP_48_P2SH_SCRIPT_TYPE
                && !scope.is_hardened()
                && !index.is_hardened() =>
        {
            let scope = match scope.index() {
                0 => zip32::Scope::External,
                1 => zip32::Scope::Internal,
                _ => return None,
            };
            Some((scope, index.index()))
        }
        _ => None,
    }
}

fn check_transparent_output<P: consensus::Parameters>(
    params: &P,
    seed_fingerprint: &[u8; 32],
    account_index: zip32::AccountId,
    xpub: &AccountPubKey,
    multi_sig: Option<&MultiSigWallet>,
    output: &transparent::pczt::Output<Zatoshis>,
) -> Result<(), ZcashError> {
    let script = output.script_pubkey().clone();
    match TransparentAddress::from_script_pubkey(&script) {
        Some(TransparentAddress::PublicKeyHash(hash)) => {
            //check user_address and script_pubkey
            match output.user_address() {
                Some(user_address) => {
                    let ta =
                        ZcashAddress::from_transparent_p2pkh(params.network_type(), hash).encode();
                    if user_address != &ta {
                        return Err(ZcashError::InvalidPczt(
                            "transparent output user_address mismatch".to_string(),
                        ));
                    }
                }
                None => {
                    return Err(ZcashError::InvalidPczt(
                        "transparent output user_address is None".to_string(),
                    ))
                }
            }

            let pubkey = output
                .bip32_derivation()
                .keys()
                .find(|pubkey| hash[..] == Ripemd160::digest(Sha256::digest(pubkey))[..]);
            match pubkey {
                Some(pubkey) => {
                    match output.bip32_derivation().get(pubkey) {
                        Some(bip32_derivation) => {
                            if seed_fingerprint == bip32_derivation.seed_fingerprint() {
                                super::check_transparent_derivation(
                                    params,
                                    account_index,
                                    xpub,
                                    pubkey,
                                    bip32_derivation,
                                    "output",
                                )?;
                                Ok(())
                            } else {
                                //not my output, pass
                                Ok(())
                            }
                        }
                        //not my output, pass
                        None => Ok(()),
                    }
                }
                //not my output, pass
                None => Ok(()),
            }
        }
        Some(TransparentAddress::ScriptHash(hash)) => {
            //check user_address
            match output.user_address() {
                Some(user_address) => {
                    let ta =
                        ZcashAddress::from_transparent_p2sh(params.network_type(), hash).encode();
                    if user_address != &ta {
                        return Err(ZcashError::InvalidPczt(
                            "transparent output user_address mismatch".to_string(),
                        ));
                    }
                }
                None => {
                    return Err(ZcashError::InvalidPczt(
                        "transparent output user_address is None".to_string(),
                    ))
                }
            }
            // A P2SH output is ours only on the same evidence an input needs: the
            // wallet has to derive this exact address and redeem script. `check_transparent_derivation`
            // is deliberately not used — it validates a BIP 44 key, which proves nothing
            // about who can spend a P2SH script.
            p2sh_output_is_ours(seed_fingerprint, multi_sig, output, &hash)?;
            Ok(())
        }
        _ => Err(ZcashError::InvalidPczt(
            "transparent output script pubkey is not a public key hash".to_string(),
        )),
    }
}

#[cfg(feature = "cypherpunk")]
// check orchard bundle
fn check_shielded_bundle<P: consensus::Parameters>(
    params: &P,
    seed_fingerprint: &[u8; 32],
    account_index: zip32::AccountId,
    ufvk: &UnifiedFullViewingKey,
    keys: &WalletKeys,
    bundle: &orchard::pczt::Bundle,
    pool: ShieldedPool,
) -> Result<(), ZcashError> {
    let fvk = ufvk.orchard().ok_or(ZcashError::InvalidDataError(
        "orchard fvk is not present".to_string(),
    ))?;
    bundle.actions().iter().try_for_each(|action| {
        check_action(
            params,
            seed_fingerprint,
            account_index,
            fvk,
            keys,
            action,
            bundle.flags(),
            pool,
        )?;
        Ok::<_, ZcashError>(())
    })?;

    // At this point, we know that every `value` field in the Orchard bundle is present.
    // Check that `value_sum` is correct so we can use it for fee calculations later.
    let calculated_value_balance = bundle
        .actions()
        .iter()
        .map(|action| {
            action.spend().value().expect("present") - action.output().value().expect("present")
        })
        .sum::<Result<ValueSum, _>>();

    match calculated_value_balance {
        Ok(value_balance) if &value_balance == bundle.value_sum() => Ok(()),
        _ => Err(ZcashError::InvalidPczt(format!(
            "invalid {pool} bundle value balance"
        ))),
    }
}

/// Validates a shielded bundle while collecting its non-dummy display rows.
/// Returns `None` when the bundle contains no displayable actions.
#[cfg(feature = "cypherpunk")]
#[allow(clippy::too_many_arguments)]
fn check_and_parse_shielded_bundle<P: consensus::Parameters>(
    params: &P,
    seed_fingerprint: &[u8; 32],
    account_index: zip32::AccountId,
    ufvk: &UnifiedFullViewingKey,
    keys: &WalletKeys,
    bundle: &orchard::pczt::Bundle,
    pool: ShieldedPool,
    checked_actions: &mut alloc::vec::Vec<ShieldedAction>,
) -> Result<Option<ParsedOrchard>, ZcashError> {
    let fvk = ufvk.orchard().ok_or(ZcashError::InvalidDataError(
        "orchard fvk is not present".to_string(),
    ))?;

    let mut parsed_orchard = ParsedOrchard::new(vec![], vec![]);
    // Validate and decode each action in the canonical order.
    bundle
        .actions()
        .iter()
        .enumerate()
        .try_for_each(|(index, action)| {
            let parsed_to = check_action(
                params,
                seed_fingerprint,
                account_index,
                fvk,
                keys,
                action,
                bundle.flags(),
                pool,
            )?;

            // Add only real spends to the review.
            if let Some(value) = action.spend().value() {
                if value.inner() != 0 {
                    let parsed_from =
                        super::parse::parse_orchard_spend(seed_fingerprint, action.spend())?;
                    parsed_orchard.add_from(parsed_from);
                }
            }

            if !parsed_to.get_is_dummy() {
                parsed_orchard.add_to(parsed_to);
            }

            checked_actions.push(ShieldedAction {
                pool,
                index,
                spend_value: action.spend().value().map(|value| value.inner()),
                spend_has_dummy_sk: action.spend().dummy_sk().is_some(),
                spend_derivation: action
                    .spend()
                    .zip32_derivation()
                    .as_ref()
                    .map(|derivation| {
                        (
                            *derivation.seed_fingerprint(),
                            derivation.derivation_path().clone(),
                        )
                    }),
            });

            Ok::<_, ZcashError>(())
        })?;

    // Recompute the bundle balance from the values just reviewed.
    let calculated_value_balance = bundle
        .actions()
        .iter()
        .map(|action| {
            action.spend().value().expect("present") - action.output().value().expect("present")
        })
        .sum::<Result<ValueSum, _>>();

    match calculated_value_balance {
        Ok(value_balance) if &value_balance == bundle.value_sum() => {
            if parsed_orchard.get_from().is_empty() && parsed_orchard.get_to().is_empty() {
                Ok(None)
            } else {
                Ok(Some(parsed_orchard))
            }
        }
        _ => Err(ZcashError::InvalidPczt(format!(
            "invalid {pool} bundle value balance"
        ))),
    }
}

#[cfg(feature = "cypherpunk")]
// check orchard action
fn check_action<P: consensus::Parameters>(
    params: &P,
    seed_fingerprint: &[u8; 32],
    account_index: zip32::AccountId,
    fvk: &FullViewingKey,
    keys: &WalletKeys,
    action: &orchard::pczt::Action,
    flags: &orchard::bundle::Flags,
    pool: ShieldedPool,
) -> Result<ParsedTo, ZcashError> {
    // Check `cv_net` first so we know that the `value` fields for both the spend and the
    // output are present and correct.
    action
        .verify_cv_net()
        .map_err(|e| ZcashError::InvalidPczt(format!("invalid cv_net in {pool} action: {e:?}")))?;

    check_action_spend(
        params,
        seed_fingerprint,
        account_index,
        fvk,
        action.spend(),
        pool,
    )?;
    check_action_output(params, keys, action, flags, pool)
}

#[cfg(feature = "cypherpunk")]
// check spend nullifier
fn check_action_spend<P: consensus::Parameters>(
    params: &P,
    seed_fingerprint: &[u8; 32],
    account_index: zip32::AccountId,
    fvk: &FullViewingKey,
    spend: &orchard::pczt::Spend,
    pool: ShieldedPool,
) -> Result<(), ZcashError> {
    if let (Some(value), Some(zip32_derivation)) = (spend.value(), spend.zip32_derivation()) {
        if value.inner() != 0 && zip32_derivation.seed_fingerprint() == seed_fingerprint {
            let matched_account = super::matching_seed_supported_orchard_account(
                seed_fingerprint,
                Some(zip32_derivation),
                params.coin_type(),
                pool,
            )?;
            if matched_account != Some(account_index) {
                return Err(ZcashError::PcztNoMyInputs);
            }
        }
    }

    // We can only verify the `nullifier` and `rk` fields of a spend if we know its FVK.
    let can_verify_nf_rk = match (spend.value(), spend.fvk(), spend.zip32_derivation()) {
        // Dummy notes use randomly-generated FVKs, so if one is already present then
        // don't validate using the account's FVK.
        (Some(value), Some(_), _) if value.inner() == 0 => Some(None),
        // If the spend is marked as matching the selected account's FVK, verify with it.
        (Some(value), _, Some(zip32_derivation))
            if value.inner() != 0
                && zip32_derivation.seed_fingerprint() == seed_fingerprint
                && zip32_derivation.derivation_path()
                    == &zip32_account_path(params.coin_type(), account_index) =>
        {
            Some(Some(fvk))
        }
        // Don't verify `nullifier` or `rk` for spends that lack value data.
        _ => None,
    };

    if let Some(expected_fvk) = can_verify_nf_rk {
        spend.verify_nullifier(expected_fvk).map_err(|e| {
            ZcashError::InvalidPczt(format!("invalid {pool} action nullifier: {e:?}"))
        })?;
        spend
            .verify_rk(expected_fvk)
            .map_err(|e| ZcashError::InvalidPczt(format!("invalid {pool} action rk: {e:?}")))?;
    }

    Ok(())
}

#[cfg(feature = "cypherpunk")]
fn check_action_output<P: consensus::Parameters>(
    params: &P,
    keys: &WalletKeys,
    action: &orchard::pczt::Action,
    flags: &orchard::bundle::Flags,
    pool: ShieldedPool,
) -> Result<ParsedTo, ZcashError> {
    action
        .output()
        .verify_note_commitment(action.spend())
        .map_err(|e| ZcashError::InvalidPczt(format!("invalid {pool} action cmx: {e:?}")))?;

    // Decode and validate the recipient, rejecting non-zero outputs the device cannot review.
    let parsed_to = super::parse::parse_orchard_output(params, keys, action, pool)?;
    check_restricted_zero_value_output(keys, action, flags, pool)?;

    Ok(parsed_to)
}

#[cfg(feature = "cypherpunk")]
fn check_restricted_zero_value_output(
    keys: &WalletKeys,
    action: &orchard::pczt::Action,
    flags: &orchard::bundle::Flags,
    pool: ShieldedPool,
) -> Result<(), ZcashError> {
    // A restricted action binds its spend and output to the same expanded receiver.
    // A funded output paired with a zero-valued spend must therefore be ours.
    let is_zero_spend = matches!(action.spend().value(), Some(value) if value.inner() == 0);
    let is_funded_output = matches!(action.output().value(), Some(value) if value.inner() != 0);
    if flags.cross_address_enabled() || !is_zero_spend || !is_funded_output {
        return Ok(());
    }

    let recipient = action.output().recipient().ok_or_else(|| {
        ZcashError::InvalidPczt(format!("missing recipient for funded {} output", pool))
    })?;
    if !super::parse::is_wallet_orchard_address(keys, &recipient)? {
        return Err(ZcashError::InvalidPczt(format!(
            "funded {} output paired with a zero-value spend does not belong to the selected account",
            pool
        )));
    }

    Ok(())
}

#[cfg(all(test, feature = "cypherpunk"))]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;

    #[derive(Serialize, Deserialize)]
    struct PcztWirePrefix {
        global: ::pczt::common::Global,
        transparent: Option<::pczt::transparent::Bundle>,
        sapling: Option<::pczt::sapling::Bundle>,
    }

    #[test]
    fn check_orchard_accepts_pczt_with_transparent_output() {
        let orchard_sample = crate::pczt::test_support::sample_orchard_change_pczt();
        let transparent_sample = crate::pczt::legacy_test_support::legacy_transparent_v6_sample();
        let (mut prefix, orchard_bundles) =
            postcard::take_from_bytes::<PcztWirePrefix>(&orchard_sample.bytes[8..]).unwrap();
        let (transparent_prefix, _) =
            postcard::take_from_bytes::<PcztWirePrefix>(&transparent_sample.bytes[8..]).unwrap();
        prefix.transparent = transparent_prefix.transparent;

        let mut bytes = orchard_sample.bytes[..8].to_vec();
        bytes = postcard::to_extend(&prefix, bytes).unwrap();
        bytes.extend_from_slice(orchard_bundles);
        let pczt = Pczt::parse(&bytes).unwrap();
        let ufvk = UnifiedFullViewingKey::decode(
            &crate::pczt::test_support::Nu6_3Network,
            &orchard_sample.ufvk_text,
        )
        .unwrap();

        check_pczt_orchard(
            &crate::pczt::test_support::Nu6_3Network,
            &orchard_sample.seed_fingerprint,
            zip32::AccountId::ZERO,
            &ufvk,
            &pczt,
        )
        .expect("valid Orchard spend with a transparent output should pass checking");
    }

    /// Asserts the exact `InvalidPczt` message.
    ///
    /// These tests all describe a rule that only holds for one reason, and an
    /// `is_err()` assertion would also be satisfied by failing for an unrelated one —
    /// which is exactly what happened before this check reached the output at all.
    #[cfg(feature = "cypherpunk")]
    fn assert_invalid_pczt<T: core::fmt::Debug>(result: Result<T, ZcashError>, expected: &str) {
        match result {
            Err(ZcashError::InvalidPczt(message)) if message == expected => {}
            other => panic!("expected InvalidPczt({expected:?}), got {other:?}"),
        }
    }

    /// Runs the transparent checks over a sample against a given wallet.
    #[cfg(feature = "cypherpunk")]
    fn check_sample(
        sample: &crate::pczt::multi_sig_test_support::P2shTransparentSample,
        wallet: Option<&crate::multi_sig::MultiSigWallet>,
    ) -> Result<bool, ZcashError> {
        use zcash_vendor::zcash_protocol::consensus::MainNetwork;

        let pczt = Pczt::parse(&sample.bytes).unwrap();
        let ufvk = UnifiedFullViewingKey::decode(&MainNetwork, &sample.ufvk_text).unwrap();
        let xpub = ufvk.transparent().unwrap();
        check_pczt_transparent(
            &MainNetwork,
            &sample.seed_fingerprint,
            zip32::AccountId::ZERO,
            xpub,
            wallet,
            &pczt,
            false,
        )
    }

    /// The device holds one participant of the 2-of-2 wallet the sample spends from.
    #[cfg(feature = "cypherpunk")]
    fn p2sh_sample_and_wallet() -> (
        crate::pczt::multi_sig_test_support::P2shTransparentSample,
        crate::multi_sig::MultiSigWallet,
    ) {
        use crate::pczt::multi_sig_test_support as support;
        (support::p2sh_transparent_sample(), support::sample_wallet())
    }

    #[cfg(feature = "cypherpunk")]
    #[test]
    fn check_accepts_a_p2sh_input_from_our_wallet() {
        use zcash_vendor::zcash_protocol::consensus::MainNetwork;

        let (sample, wallet) = p2sh_sample_and_wallet();
        let pczt = Pczt::parse(&sample.bytes).unwrap();
        let ufvk = UnifiedFullViewingKey::decode(&MainNetwork, &sample.ufvk_text).unwrap();
        let xpub = ufvk.transparent().unwrap();

        let has_my_input = check_pczt_transparent(
            &MainNetwork,
            &sample.seed_fingerprint,
            zip32::AccountId::ZERO,
            xpub,
            Some(&wallet),
            &pczt,
            false,
        )
        .expect("a P2SH input from our own multi-sig wallet should check");
        assert!(
            has_my_input,
            "the P2SH input pays our wallet, so it is ours to spend"
        );
    }

    #[cfg(feature = "cypherpunk")]
    #[test]
    fn check_rejects_a_p2sh_input_without_the_wallet() {
        use zcash_vendor::zcash_protocol::consensus::MainNetwork;

        let (sample, _) = p2sh_sample_and_wallet();
        let pczt = Pczt::parse(&sample.bytes).unwrap();
        let ufvk = UnifiedFullViewingKey::decode(&MainNetwork, &sample.ufvk_text).unwrap();
        let xpub = ufvk.transparent().unwrap();

        // With no wallet imported there is nothing to check the redeem script against,
        // so the input must not be treated as ours.
        let has_my_input = check_pczt_transparent(
            &MainNetwork,
            &sample.seed_fingerprint,
            zip32::AccountId::ZERO,
            xpub,
            None,
            &pczt,
            false,
        )
        .expect("an unrecognized P2SH input is not an error, just not ours");
        assert!(!has_my_input);
    }

    #[cfg(feature = "cypherpunk")]
    #[test]
    fn check_accepts_a_p2sh_change_output_to_our_wallet() {
        use zcash_vendor::zcash_protocol::consensus::MainNetwork;

        let sample = crate::pczt::multi_sig_test_support::p2sh_change_sample();
        let wallet = crate::pczt::multi_sig_test_support::sample_wallet();
        let pczt = Pczt::parse(&sample.bytes).unwrap();
        let ufvk = UnifiedFullViewingKey::decode(&MainNetwork, &sample.ufvk_text).unwrap();
        let xpub = ufvk.transparent().unwrap();

        check_pczt_transparent(
            &MainNetwork,
            &sample.seed_fingerprint,
            zip32::AccountId::ZERO,
            xpub,
            Some(&wallet),
            &pczt,
            false,
        )
        .expect("change back to our own multi-sig wallet should check");
    }

    #[cfg(feature = "cypherpunk")]
    #[test]
    fn check_rejects_a_p2sh_output_the_wallet_did_not_produce() {
        // The input is ours, so the check reaches the output; the output claims our
        // change derivation but pays a different wallet. Treating it as ours would let a
        // coordinator hide a payment to itself behind our own change.
        let sample = crate::pczt::multi_sig_test_support::p2sh_foreign_change_sample();
        let wallet = crate::pczt::multi_sig_test_support::sample_wallet();

        match check_sample(&sample, Some(&wallet)) {
            Err(ZcashError::PcztNotMyMultiSigWallet(field)) if field == "output" => {}
            other => panic!("expected PcztNotMyMultiSigWallet(\"output\"), got {other:?}"),
        }
    }

    /// Signing re-derives rather than trusting the bytes it was handed.
    ///
    /// Nothing in the types ties a "checked PCZT" to the check that produced it, so the
    /// same bytes are offered to `sign` against a wallet that does not derive the input's
    /// script. Before the transparent checks moved into `sign`, this produced a signature:
    /// `p2sh_key_path_from_any_derivation` only asks whether our key appears in the script
    /// the request supplied, which it does.
    #[cfg(feature = "cypherpunk")]
    #[test]
    fn signing_refuses_a_checked_pczt_for_another_wallet() {
        use zcash_vendor::zcash_protocol::consensus::MainNetwork;

        let (sample, wallet) = p2sh_sample_and_wallet();
        let checked = crate::check_pczt_cypherpunk(
            &MainNetwork,
            &sample.bytes,
            &sample.ufvk_text,
            &sample.seed_fingerprint,
            0,
            Some(&wallet),
        )
        .expect("checks against the wallet it was built for");

        let elsewhere = crate::pczt::multi_sig_test_support::wallet_with_other_cosigner();
        let result = crate::sign_checked_pczt(
            &MainNetwork,
            &checked,
            &sample.seed,
            &sample.seed_fingerprint,
            0,
            Some(&elsewhere),
        );
        match result {
            Err(ZcashError::PcztNotMyMultiSigWallet(field)) if field == "input" => {}
            other => panic!("expected PcztNotMyMultiSigWallet(\"input\"), got {other:?}"),
        }
    }

    /// The whole flow a reviewer needs to see work: check the PCZT against the imported
    /// wallet, then sign it, and confirm a signature landed on the P2SH input.
    #[cfg(feature = "cypherpunk")]
    #[test]
    fn a_p2sh_spend_checks_then_signs() {
        use zcash_vendor::zcash_protocol::consensus::MainNetwork;

        let sample = crate::pczt::multi_sig_test_support::p2sh_change_sample();
        let wallet = crate::pczt::multi_sig_test_support::sample_wallet();

        let checked = crate::check_pczt_cypherpunk(
            &MainNetwork,
            &sample.bytes,
            &sample.ufvk_text,
            &sample.seed_fingerprint,
            0,
            Some(&wallet),
        )
        .expect("a P2SH spend from our wallet should check");

        let signed = crate::sign_checked_pczt(
            &MainNetwork,
            &checked,
            &sample.seed,
            &sample.seed_fingerprint,
            0,
            Some(&wallet),
        )
        .expect("and then sign");

        // The device holds one key of a 2-of-2, so it contributes exactly its own
        // signature; the coordinator collects the rest.
        let signed = Pczt::parse(&signed).expect("signed PCZT parses");
        let mut signature_count = 0;
        Verifier::new(signed).unwrap()
            .with_transparent(|bundle| {
                signature_count = bundle.inputs()[0].partial_signatures().len();
                Ok::<_, pczt::roles::verifier::TransparentError<ZcashError>>(())
            })
            .expect("signed PCZT has a transparent bundle");
        assert_eq!(
            signature_count, 1,
            "our participant key should have signed the P2SH input"
        );
    }


    /// A transparent input built by hand, so its sighash type can be anything a
    /// coordinator might put in a PCZT. `InputUpdater` exposes no setter for the field,
    /// so this is the only way to reach the case.
    #[cfg(feature = "cypherpunk")]
    fn input_with_sighash_type(sighash_type: u8) -> transparent::pczt::Input<Zatoshis> {
        use alloc::collections::BTreeMap;

        // OP_HASH160 <20-byte push> OP_EQUAL
        let mut script_pubkey = alloc::vec![0xa9, 0x14];
        script_pubkey.extend_from_slice(&[0x11; 20]);
        script_pubkey.push(0x87);

        transparent::pczt::Input::parse(
            [1u8; 32],
            0,
            None,
            None,
            None,
            None,
            100_000,
            script_pubkey,
            None,
            BTreeMap::new(),
            sighash_type,
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
        )
        .expect("a well-formed P2SH input")
    }

    #[cfg(feature = "cypherpunk")]
    #[test]
    fn a_transparent_input_must_be_sighash_all() {
        use zcash_vendor::pczt_ext::{SIGHASH_ALL, SIGHASH_NONE, SIGHASH_SINGLE};

        check_transparent_sighash_type(&input_with_sighash_type(SIGHASH_ALL))
            .expect("SIGHASH_ALL is the one type the digest implementation covers");

        // Each of these previously reached `transparent_sig_digest`'s assert and panicked.
        for rejected in [SIGHASH_NONE, SIGHASH_SINGLE, SIGHASH_ALL | 0x80] {
            assert_invalid_pczt(
                check_transparent_sighash_type(&input_with_sighash_type(rejected)),
                &alloc::format!(
                    "transparent input sighash type {rejected:#04x} is not SIGHASH_ALL"
                ),
            );
        }
    }

    /// What the review screen reports: how far through a 2-of-2 round the PCZT is.
    #[cfg(feature = "cypherpunk")]
    #[test]
    fn signature_status_counts_what_the_pczt_carries() {
        use zcash_vendor::zcash_protocol::consensus::MainNetwork;

        let sample = crate::pczt::multi_sig_test_support::p2sh_change_sample();
        let wallet = crate::pczt::multi_sig_test_support::sample_wallet();

        let checked = crate::check_pczt_cypherpunk(
            &MainNetwork,
            &sample.bytes,
            &sample.ufvk_text,
            &sample.seed_fingerprint,
            0,
            Some(&wallet),
        )
        .expect("a P2SH spend from our wallet should check");

        assert_eq!(
            crate::multi_sig::signature_status(&checked, &wallet).unwrap(),
            Some((0, 2)),
            "nothing has signed this yet, and the wallet needs two"
        );

        let signed = crate::sign_checked_pczt(
            &MainNetwork,
            &checked,
            &sample.seed,
            &sample.seed_fingerprint,
            0,
            Some(&wallet),
        )
        .expect("and then sign");

        assert_eq!(
            crate::multi_sig::signature_status(&signed, &wallet).unwrap(),
            Some((1, 2)),
            "this device contributes one share, so a co-signer is still owed"
        );
    }

    #[cfg(feature = "cypherpunk")]
    #[test]
    fn check_rejects_a_p2sh_output_claiming_a_legacy_derivation() {
        // The derivation is genuinely ours and derives correctly from the account xpub,
        // but a BIP 44 key says nothing about who can spend a P2SH script. Accepting it
        // would let a coordinator present a payment to itself as our change.
        let sample =
            crate::pczt::multi_sig_test_support::p2sh_output_with_legacy_derivation_sample();
        let wallet = crate::pczt::multi_sig_test_support::sample_wallet();

        assert_invalid_pczt(
            check_sample(&sample, Some(&wallet)),
            "transparent P2SH output bip32 derivation is not a ZIP 48 path",
        );
    }

    #[cfg(feature = "cypherpunk")]
    #[test]
    fn check_accepts_a_p2sh_input_carrying_only_a_co_signer_derivation() {
        use zcash_vendor::zcash_protocol::consensus::MainNetwork;

        // Every participant of a standard ZIP 48 wallet derives the same path, so the
        // co-signer’s derivation names the address as well as ours would.
        let sample = crate::pczt::multi_sig_test_support::p2sh_change_sample_with_co_signer_derivations(
            MainNetwork,
        );
        let wallet = crate::pczt::multi_sig_test_support::sample_wallet();

        match check_sample(&sample, Some(&wallet)) {
            Ok(true) => {}
            other => panic!("expected the input to be ours, got {other:?}"),
        }
    }

    #[cfg(feature = "cypherpunk")]
    #[test]
    fn check_rejects_a_co_signer_derivation_naming_another_address() {
        // The derivation claims external address 1, but the input pays address 0. That
        // is a coordinator mislabelling the input, not an input belonging to someone else.
        let sample = crate::pczt::multi_sig_test_support::p2sh_sample_with_co_signer_derivation_for(1);
        let wallet = crate::pczt::multi_sig_test_support::sample_wallet();

        match check_sample(&sample, Some(&wallet)) {
            Err(ZcashError::PcztNotMyMultiSigWallet(field)) if field == "input" => {}
            other => panic!("expected PcztNotMyMultiSigWallet(\"input\"), got {other:?}"),
        }
    }

    /// The round a real group runs: a testnet spend whose coordinator could attach only
    /// the co-signer’s derivations still checks, and this device adds its own signature.
    #[cfg(feature = "cypherpunk")]
    #[test]
    fn a_testnet_p2sh_spend_with_only_co_signer_derivations_checks_then_signs() {
        use zcash_vendor::zcash_protocol::consensus::TestNetwork;

        use crate::pczt::multi_sig_test_support as support;

        let sample = support::p2sh_change_sample_with_co_signer_derivations(TestNetwork);
        let wallet = support::sample_wallet_for(&TestNetwork);

        let checked = crate::check_pczt_cypherpunk(
            &TestNetwork,
            &sample.bytes,
            &sample.ufvk_text,
            &sample.seed_fingerprint,
            0,
            Some(&wallet),
        )
        .expect("a P2SH spend from our wallet should check");

        let signed = crate::sign_checked_pczt(
            &TestNetwork,
            &checked,
            &sample.seed,
            &sample.seed_fingerprint,
            0,
            Some(&wallet),
        )
        .expect("and then sign");

        let our_pubkey = support::participant_pubkey(
            &TestNetwork,
            &support::OUR_SEED,
            zip32::Scope::External,
            0,
        );
        let signed = Pczt::parse(&signed).expect("signed PCZT parses");
        let mut signers = alloc::vec::Vec::new();
        Verifier::new(signed).unwrap()
            .with_transparent(|bundle| {
                signers = bundle.inputs()[0]
                    .partial_signatures()
                    .keys()
                    .copied()
                    .collect();
                Ok::<_, pczt::roles::verifier::TransparentError<ZcashError>>(())
            })
            .expect("signed PCZT has a transparent bundle");
        assert_eq!(
            signers,
            [our_pubkey],
            "exactly this device’s key should have signed the P2SH input"
        );
    }
}
