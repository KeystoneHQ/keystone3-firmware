use zcash_vendor::zcash_protocol::value::Zatoshis;
use alloc::{
    format,
    string::{String, ToString},
    vec,
};
#[cfg(feature = "cypherpunk")]
use zcash_note_encryption::{try_output_recovery_with_ovk, try_output_recovery_with_pkd_esk};
use zcash_vendor::{
    pczt::{self, roles::verifier::Verifier, Pczt},
    ripemd::{Digest, Ripemd160},
    sha2::Sha256,
    transparent::{self, address::TransparentAddress},
    zcash_address::{ToAddress, ZcashAddress},
    zcash_protocol::{
        consensus::{self},
        value::ZatBalance,
    },
};

#[cfg(feature = "cypherpunk")]
use zcash_note_encryption::Domain;
#[cfg(feature = "cypherpunk")]
use zcash_vendor::orchard::{
    self,
    keys::OutgoingViewingKey,
    note::Note,
    note_encryption::{IronwoodDomain, OrchardDomain},
    Address,
};
#[cfg(feature = "cypherpunk")]
use zcash_vendor::{
    zcash_address::{
        unified::{self, Encoding, Receiver, Revision, Uitem},
        ConversionError, TryFromAddress,
    },
    zcash_keys::keys::UnifiedFullViewingKey,
    zip32::Scope,
};

#[cfg(feature = "cypherpunk")]
use super::structs::ParsedOrchard;
use super::structs::{ParsedFrom, ParsedPczt, ParsedTo, ParsedTransparent};

#[cfg(feature = "cypherpunk")]
use super::ShieldedPool;
use crate::errors::ZcashError;
use crate::multi_sig::MultiSigWallet;

const ZEC_DIVIDER: u32 = 100_000_000;

#[cfg(feature = "cypherpunk")]
struct NetworkCheckedUnifiedAddress;

#[cfg(feature = "cypherpunk")]
impl TryFromAddress for NetworkCheckedUnifiedAddress {
    type Error = core::convert::Infallible;

    fn try_from_unified(
        net: consensus::NetworkType,
        data: unified::Address,
    ) -> Result<Self, ConversionError<Self::Error>> {
        let _ = (net, data);
        Ok(Self)
    }
}

#[cfg(feature = "cypherpunk")]
fn map_orchard_verifier_error(
    error: pczt::roles::verifier::OrchardError<ZcashError>,
) -> ZcashError {
    match error {
        pczt::roles::verifier::OrchardError::Custom(error) => error,
        error => ZcashError::InvalidDataError(format!("{error:?}")),
    }
}

fn map_transparent_verifier_error(
    error: pczt::roles::verifier::TransparentError<ZcashError>,
) -> ZcashError {
    match error {
        pczt::roles::verifier::TransparentError::Custom(error) => error,
        error => ZcashError::InvalidDataError(format!("{error:?}")),
    }
}

pub(crate) fn format_zec_value(value: f64) -> String {
    let zec_value = format!("{:.8}", value / ZEC_DIVIDER as f64);
    let zec_value = zec_value
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string();
    format!("{zec_value} ZEC")
}

#[derive(Default)]
struct DisplayTotals {
    input: u64,
    output: u64,
    change: u64,
}

impl DisplayTotals {
    fn add_pool(
        &mut self,
        from: impl IntoIterator<Item = ParsedFrom>,
        to: impl IntoIterator<Item = ParsedTo>,
    ) -> Result<(), ZcashError> {
        for from in from {
            Self::checked_add(&mut self.input, from.get_amount(), "input")?;
        }
        for to in to {
            Self::checked_add(&mut self.output, to.get_amount(), "output")?;
            if to.get_is_change() {
                Self::checked_add(&mut self.change, to.get_amount(), "change")?;
            }
        }
        Ok(())
    }

    fn add_sapling_value_sum(&mut self, value_sum: i64) -> Result<(), ZcashError> {
        if value_sum < 0 {
            Self::checked_add(&mut self.output, value_sum.unsigned_abs(), "output")
        } else {
            Self::checked_add(&mut self.input, value_sum as u64, "input")
        }
    }

    fn formatted_values(self) -> Result<(String, String), ZcashError> {
        let transfer = self.output.checked_sub(self.change).ok_or_else(|| {
            ZcashError::InvalidPczt("display change total exceeds output total".to_string())
        })?;
        let fee = self.input.checked_sub(self.output).ok_or_else(|| {
            ZcashError::InvalidPczt("display output total exceeds input total".to_string())
        })?;

        Ok((
            format_zec_value(transfer as f64),
            format_zec_value(fee as f64),
        ))
    }

    fn checked_add(total: &mut u64, amount: u64, label: &str) -> Result<(), ZcashError> {
        *total = total
            .checked_add(amount)
            .ok_or_else(|| ZcashError::InvalidPczt(format!("display {label} total overflow")))?;
        Ok(())
    }
}

fn sapling_value_sum(pczt: &Pczt) -> Result<i64, ZcashError> {
    let value_balance = (*pczt.sapling().value_sum())
        .try_into()
        .ok()
        .and_then(|value| ZatBalance::from_i64(value).ok())
        .ok_or_else(|| ZcashError::InvalidPczt("sapling value_sum is invalid".to_string()))?;

    Ok(value_balance.into())
}

/// Attempts to decrypt the output with the given `ovk`, or (if `None`) directly via the
/// PCZT's fields.
///
/// Returns:
/// - `Ok(Some(_))` if the output can be decrypted.
/// - `Ok(None)` if the output cannot be decrypted.
/// - `Err(_)` if `ovk` is `None` and the PCZT is missing fields needed to directly
///   decrypt the output.
///
/// `pool` selects the note-encryption domain used for recovery.
#[cfg(feature = "cypherpunk")]
pub(crate) fn decode_output_enc_ciphertext(
    action: &orchard::pczt::Action,
    ovk: Option<&OutgoingViewingKey>,
    pool: ShieldedPool,
) -> Result<Option<(Note, Address, [u8; 512])>, ZcashError> {
    if let Some(ovk) = ovk {
        let out_ciphertext = &action.output().encrypted_note().out_ciphertext;
        Ok(match pool {
            ShieldedPool::Orchard => try_output_recovery_with_ovk(
                &OrchardDomain::for_pczt_action(action),
                ovk,
                action,
                action.cv_net(),
                out_ciphertext,
            ),
            ShieldedPool::Ironwood => try_output_recovery_with_ovk(
                &IronwoodDomain::for_pczt_action(action),
                ovk,
                action,
                action.cv_net(),
                out_ciphertext,
            ),
        })
    } else {
        // If we reached here, none of our OVKs matched; recover directly as the fallback.
        let recipient = action.output().recipient().ok_or_else(|| {
            ZcashError::InvalidPczt(format!("Missing recipient field for {pool} action"))
        })?;
        let value = action.output().value().ok_or_else(|| {
            ZcashError::InvalidPczt(format!("Missing value field for {pool} action"))
        })?;
        let rho = orchard::note::Rho::from_bytes(&action.spend().nullifier().to_bytes())
            .into_option()
            .ok_or_else(|| {
                ZcashError::InvalidPczt(format!("Missing rho field for {pool} action"))
            })?;
        let rseed = action.output().rseed().ok_or_else(|| {
            ZcashError::InvalidPczt(format!("Missing rseed field for {pool} action"))
        })?;

        let note = orchard::Note::from_parts(
            recipient,
            value,
            rho,
            rseed,
            (*action.output().note_version()).into(),
        )
        .into_option()
        .ok_or_else(|| ZcashError::InvalidPczt(format!("{pool} action contains invalid note")))?;

        Ok(match pool {
            ShieldedPool::Orchard => {
                let pk_d = OrchardDomain::get_pk_d(&note);
                let esk = OrchardDomain::derive_esk(&note)
                    .expect("Orchard-shaped notes are post-ZIP 212");
                try_output_recovery_with_pkd_esk(
                    &OrchardDomain::for_pczt_action(action),
                    pk_d,
                    esk,
                    action,
                )
            }
            ShieldedPool::Ironwood => {
                let pk_d = IronwoodDomain::get_pk_d(&note);
                let esk = IronwoodDomain::derive_esk(&note)
                    .expect("Orchard-shaped notes are post-ZIP 212");
                try_output_recovery_with_pkd_esk(
                    &IronwoodDomain::for_pczt_action(action),
                    pk_d,
                    esk,
                    action,
                )
            }
        })
    }
}

/// Parses a PCZT (Partially Created Zcash Transaction) into a structured format
///
/// This function analyzes the transaction and extracts information about inputs, outputs,
/// values, and fees across supported Zcash pools.
///
/// # Parameters
/// * `params` - Network consensus parameters
/// * `seed_fingerprint` - Fingerprint of the seed used to identify owned addresses
/// * `ufvk` - Unified Full Viewing Key used to decrypt transaction details
/// * `pczt` - The Partially Created Zcash Transaction to parse
///
/// # Returns
/// * `Result<ParsedPczt, ZcashError>` - A structured representation of the transaction or an error
///
/// # Details
/// The function:
/// 1. Parses Orchard and transparent components of the transaction
/// 2. Calculates total input, output, and change values
/// 3. Handles Sapling pool interactions (though full Sapling decoding is not supported)
/// 4. Computes transfer values and fees
/// 5. Returns a structured representation of the transaction
#[cfg(feature = "cypherpunk")]
pub fn parse_pczt_cypherpunk<P: consensus::Parameters>(
    params: &P,
    seed_fingerprint: &[u8; 32],
    ufvk: &UnifiedFullViewingKey,
    multi_sig: Option<&MultiSigWallet>,
    pczt: &Pczt,
) -> Result<ParsedPczt, ZcashError> {
    super::validate_supported_pczt(pczt)?;
    // A PCZT carrying its own ZIP 48 descriptor names the policy its signature commits
    // to, so the review screen reads ownership from that rather than from a stored wallet
    // the PCZT never named.
    let embedded = crate::multi_sig::zip48_fields::embedded_wallet(params, pczt)?;
    let multi_sig = embedded.as_ref().or(multi_sig);
    let keys = WalletKeys::derive(ufvk)?;
    let mut parsed_orchard = None;
    let mut parsed_ironwood = None;
    let should_process_ironwood = super::pczt_should_process_ironwood(pczt);
    let mut parsed_transparent = None;

    let verifier = Verifier::new(pczt.clone())?
        .with_orchard(|bundle| {
            parsed_orchard = parse_orchard(
                params,
                seed_fingerprint,
                &keys,
                bundle,
                ShieldedPool::Orchard,
            )
            .map_err(pczt::roles::verifier::OrchardError::Custom)?;
            Ok(())
        })
        .map_err(map_orchard_verifier_error)?;
    let verifier = if should_process_ironwood {
        verifier
            .with_ironwood(|bundle| {
                parsed_ironwood = parse_orchard(
                    params,
                    seed_fingerprint,
                    &keys,
                    bundle,
                    ShieldedPool::Ironwood,
                )
                .map_err(pczt::roles::verifier::OrchardError::Custom)?;
                Ok(())
            })
            .map_err(map_orchard_verifier_error)?
    } else {
        verifier
    };
    verifier
        .with_transparent(|bundle| {
            parsed_transparent = parse_transparent(params, seed_fingerprint, multi_sig, bundle)
                .map_err(pczt::roles::verifier::TransparentError::Custom)?;
            Ok(())
        })
        .map_err(map_transparent_verifier_error)?;

    assemble_parsed_pczt(pczt, parsed_transparent, parsed_orchard, parsed_ironwood)
}

/// Parses the transparent bundle and combines it with the supplied shielded
/// display rows.
#[cfg(feature = "cypherpunk")]
pub(crate) fn parse_pczt_cypherpunk_with_checked_shielded<P: consensus::Parameters>(
    params: &P,
    seed_fingerprint: &[u8; 32],
    multi_sig: Option<&MultiSigWallet>,
    pczt: &Pczt,
    parsed_orchard: Option<ParsedOrchard>,
    parsed_ironwood: Option<ParsedOrchard>,
) -> Result<ParsedPczt, ZcashError> {
    super::validate_supported_pczt(pczt)?;
    // A PCZT carrying its own ZIP 48 descriptor names the policy its signature commits
    // to, so the review screen reads ownership from that rather than from a stored wallet
    // the PCZT never named.
    let embedded = crate::multi_sig::zip48_fields::embedded_wallet(params, pczt)?;
    let multi_sig = embedded.as_ref().or(multi_sig);
    let mut parsed_transparent = None;

    // Parse the remaining transparent rows.
    Verifier::new(pczt.clone())?
        .with_transparent(|bundle| {
            parsed_transparent = parse_transparent(params, seed_fingerprint, multi_sig, bundle)
                .map_err(pczt::roles::verifier::TransparentError::Custom)?;
            Ok(())
        })
        .map_err(map_transparent_verifier_error)?;

    // Combine all checked rows and calculate the display totals.
    assemble_parsed_pczt(pczt, parsed_transparent, parsed_orchard, parsed_ironwood)
}

/// Assembles the per-pool parse results into the final [`ParsedPczt`],
/// computing the transfer, change, and fee totals.
#[cfg(feature = "cypherpunk")]
fn assemble_parsed_pczt(
    pczt: &Pczt,
    parsed_transparent: Option<ParsedTransparent>,
    parsed_orchard: Option<ParsedOrchard>,
    parsed_ironwood: Option<ParsedOrchard>,
) -> Result<ParsedPczt, ZcashError> {
    let mut totals = DisplayTotals::default();

    // Fold each decoded pool into the display totals.
    if let Some(orchard) = &parsed_orchard {
        totals.add_pool(orchard.get_from(), orchard.get_to())?;
    }
    if let Some(ironwood) = &parsed_ironwood {
        totals.add_pool(ironwood.get_from(), ironwood.get_to())?;
    }

    if let Some(transparent) = &parsed_transparent {
        totals.add_pool(transparent.get_from(), transparent.get_to())?;
    }

    // Apply the Sapling net value balance because Sapling rows are not decoded.
    totals.add_sapling_value_sum(sapling_value_sum(pczt)?)?;

    let (total_transfer_value, fee_value) = totals.formatted_values()?;

    let has_sapling = !pczt.sapling().spends().is_empty() || !pczt.sapling().outputs().is_empty();

    Ok(ParsedPczt::new(
        parsed_transparent,
        parsed_orchard,
        parsed_ironwood,
        total_transfer_value,
        fee_value,
        has_sapling,
    ))
}
#[cfg(feature = "multi_coins")]
pub fn parse_pczt_multi_coins<P: consensus::Parameters>(
    params: &P,
    seed_fingerprint: &[u8; 32],
    pczt: &Pczt,
) -> Result<ParsedPczt, ZcashError> {
    reject_unsupported_pczt(pczt)?;
    super::validate_supported_pczt(pczt)?;

    let mut parsed_transparent = None;

    Verifier::new(pczt.clone())?
        .with_transparent(|bundle| {
            parsed_transparent = parse_transparent(params, seed_fingerprint, None, bundle)
                .map_err(pczt::roles::verifier::TransparentError::Custom)?;
            Ok(())
        })
        .map_err(map_transparent_verifier_error)?;

    let mut totals = DisplayTotals::default();

    if let Some(transparent) = &parsed_transparent {
        totals.add_pool(transparent.get_from(), transparent.get_to())?;
    }

    totals.add_sapling_value_sum(sapling_value_sum(pczt)?)?;

    let (total_transfer_value, fee_value) = totals.formatted_values()?;

    let has_sapling = !pczt.sapling().spends().is_empty() || !pczt.sapling().outputs().is_empty();

    Ok(ParsedPczt::new(
        parsed_transparent,
        None,
        None,
        total_transfer_value,
        fee_value,
        has_sapling,
    ))
}

#[cfg(feature = "multi_coins")]
fn reject_unsupported_pczt(pczt: &Pczt) -> Result<(), ZcashError> {
    {
        // The multi-coins parser only displays transparent data. Reject shielded
        // content and unknown transaction formats instead of showing an incomplete
        // transaction review.
        if super::pczt_is_unsupported_by_transparent_only(pczt) {
            return Err(ZcashError::InvalidPczt(
                "PCZT is not supported by transparent-only parsing".to_string(),
            ));
        }
    }
    Ok(())
}

fn parse_transparent<P: consensus::Parameters>(
    params: &P,
    seed_fingerprint: &[u8; 32],
    multi_sig: Option<&MultiSigWallet>,
    transparent: &transparent::pczt::Bundle<Zatoshis>,
) -> Result<Option<ParsedTransparent>, ZcashError> {
    let mut parsed_transparent = ParsedTransparent::new(vec![], vec![]);
    // Whether any P2SH input is one the wallet can spend. Collected from the inputs
    // before the outputs are parsed, because it is what licenses calling one change.
    let mut has_my_p2sh_input = false;
    transparent.inputs().iter().try_for_each(|input| {
        let (parsed_from, is_my_p2sh_input) =
            parse_transparent_input(params, seed_fingerprint, multi_sig, input)?;
        has_my_p2sh_input |= is_my_p2sh_input;
        parsed_transparent.add_from(parsed_from);
        Ok::<_, ZcashError>(())
    })?;
    transparent.outputs().iter().try_for_each(|output| {
        let parsed_to = parse_transparent_output(
            params,
            seed_fingerprint,
            multi_sig,
            has_my_p2sh_input,
            output,
        )?;
        parsed_transparent.add_to(parsed_to);
        Ok::<_, ZcashError>(())
    })?;
    if parsed_transparent.get_from().is_empty() && parsed_transparent.get_to().is_empty() {
        Ok(None)
    } else {
        Ok(Some(parsed_transparent))
    }
}

/// Parses one transparent input, and says whether it is a P2SH input the wallet can
/// spend.
///
/// That second verdict is separate from `ParsedFrom::is_mine`, which a P2PKH input of
/// ours also sets: only a P2SH input pins the multi-sig wallet, so only it can license
/// treating an output as change.
fn parse_transparent_input<P: consensus::Parameters>(
    params: &P,
    seed_fingerprint: &[u8; 32],
    multi_sig: Option<&MultiSigWallet>,
    input: &transparent::pczt::Input<Zatoshis>,
) -> Result<(ParsedFrom, bool), ZcashError> {
    let script = input.script_pubkey().clone();
    match TransparentAddress::from_script_from_chain(&script) {
        Some(TransparentAddress::PublicKeyHash(hash)) => {
            //find the pubkey in the derivation path
            let pubkey = input
                .bip32_derivation()
                .keys()
                .find(|pubkey| hash[..] == Ripemd160::digest(Sha256::digest(pubkey))[..]);
            let ta = ZcashAddress::from_transparent_p2pkh(params.network_type(), hash).encode();

            let zec_value = format_zec_value(input.value().into_u64() as f64);

            let is_mine = match pubkey {
                Some(pubkey) => match input.bip32_derivation().get(pubkey) {
                    Some(bip32_derivation) => {
                        seed_fingerprint == bip32_derivation.seed_fingerprint()
                    }
                    None => false,
                },
                None => false,
            };
            Ok((
                ParsedFrom::new(Some(ta), zec_value, input.value().into_u64(), is_mine),
                false,
            ))
        }
        Some(TransparentAddress::ScriptHash(hash)) => {
            let ta = ZcashAddress::from_transparent_p2sh(params.network_type(), hash).encode();
            // Ownership is decided by the same rule the check enforces, so the review
            // screen cannot disagree with what was validated.
            let is_mine = crate::pczt::check::p2sh_input_is_ours(
                seed_fingerprint,
                multi_sig,
                input,
                &hash,
            )
            .unwrap_or(false);
            Ok((
                ParsedFrom::new(
                    Some(ta),
                    format_zec_value(input.value().into_u64() as f64),
                    input.value().into_u64(),
                    is_mine,
                ),
                is_mine,
            ))
        }
        None => Err(ZcashError::InvalidPczt(
            "transparent input script pubkey mismatch".to_string(),
        )),
    }
}

fn parse_transparent_output<P: consensus::Parameters>(
    _params: &P,
    seed_fingerprint: &[u8; 32],
    multi_sig: Option<&MultiSigWallet>,
    has_my_p2sh_input: bool,
    output: &transparent::pczt::Output<Zatoshis>,
) -> Result<ParsedTo, ZcashError> {
    let script = output.script_pubkey().clone();
    match TransparentAddress::from_script_pubkey(&script) {
        Some(TransparentAddress::PublicKeyHash(hash)) => {
            let pubkey = output
                .bip32_derivation()
                .keys()
                .find(|pubkey| hash[..] == Ripemd160::digest(Sha256::digest(pubkey))[..]);

            //this is checked in crate::pczt::check
            let address = output.user_address().clone().ok_or_else(|| {
                ZcashError::InvalidPczt("missing user address for transparent output".into())
            })?;

            let zec_value = format_zec_value(output.value().into_u64() as f64);
            let origin = pubkey
                .and_then(|key| output.bip32_derivation().get(key))
                .filter(|d| seed_fingerprint == d.seed_fingerprint());
            #[cfg(feature = "cypherpunk")]
            let (is_mine, is_change) = match origin.map(|d| d.derivation_path().as_slice()) {
                Some([_, _, _, scope, index]) if scope.0 <= 2 && !index.is_hardened() => {
                    (true, scope.0 != 0)
                }
                _ => (false, false),
            };
            #[cfg(not(feature = "cypherpunk"))]
            let (is_mine, is_change) = (origin.is_some(), origin.is_some());
            Ok(ParsedTo::new(
                address,
                zec_value,
                output.value().into_u64(),
                is_change,
                false,
                None,
                is_mine,
            ))
        }
        Some(TransparentAddress::ScriptHash(hash)) => {
            let address = output.user_address().clone().ok_or_else(|| {
                ZcashError::InvalidPczt("missing user address for transparent output".into())
            })?;
            let zec_value = format_zec_value(output.value().into_u64() as f64);
            // Change only when the wallet would have produced this exact script — the
            // same rule the check enforces, so the review screen cannot call something
            // change that the check treated as a payment.
            //
            // And only when a P2SH input of ours is present. The input's script hash is
            // fixed by the UTXO, so it is the one thing here the coordinator does not
            // choose: with an input to reproduce, only the real wallet matches, while
            // without one the wallet is the sole evidence and a policy holding our key
            // beside somebody else's would mark their output as our change. Showing it
            // as a payment is the safe direction — a payment from the shielded pool to
            // this wallet's transparent address is one.
            let is_change = has_my_p2sh_input
                && crate::pczt::check::p2sh_output_is_ours(
                    seed_fingerprint,
                    multi_sig,
                    output,
                    &hash,
                )
                .unwrap_or(false);
            Ok(ParsedTo::new(
                address,
                zec_value,
                output.value().into_u64(),
                is_change,
                false,
                None,
                is_change,
            ))
        }
        _ => Err(ZcashError::InvalidPczt(
            "transparent output script pubkey mismatch".to_string(),
        )),
    }
}

#[cfg(feature = "cypherpunk")]
fn parse_orchard<P: consensus::Parameters>(
    params: &P,
    seed_fingerprint: &[u8; 32],
    keys: &WalletKeys,
    orchard: &orchard::pczt::Bundle,
    pool: ShieldedPool,
) -> Result<Option<ParsedOrchard>, ZcashError> {
    let mut parsed_orchard = ParsedOrchard::new(vec![], vec![]);
    orchard.actions().iter().try_for_each(|action| {
        let spend = action.spend();

        if let Some(value) = spend.value() {
            //only adds non-dummy spend
            if value.inner() != 0 {
                let parsed_from = parse_orchard_spend(seed_fingerprint, spend)?;
                parsed_orchard.add_from(parsed_from);
            }
        }
        let parsed_to = parse_orchard_output(params, keys, action, pool)?;
        if !parsed_to.get_is_dummy() {
            parsed_orchard.add_to(parsed_to);
        }

        Ok::<_, ZcashError>(())
    })?;

    if parsed_orchard.get_from().is_empty() && parsed_orchard.get_to().is_empty() {
        Ok(None)
    } else {
        Ok(Some(parsed_orchard))
    }
}

#[cfg(feature = "cypherpunk")]
pub(crate) fn parse_orchard_spend(
    seed_fingerprint: &[u8; 32],
    spend: &orchard::pczt::Spend,
) -> Result<ParsedFrom, ZcashError> {
    let value = spend
        .value()
        .ok_or(ZcashError::InvalidPczt("value is not present".to_string()))?
        .inner();
    let zec_value = format_zec_value(value as f64);

    let zip32_derivation = spend.zip32_derivation();

    let is_mine = match zip32_derivation {
        Some(zip32_derivation) => seed_fingerprint == zip32_derivation.seed_fingerprint(),
        None => false,
    };

    Ok(ParsedFrom::new(None, zec_value, value, is_mine))
}

#[cfg(feature = "cypherpunk")]
pub(crate) fn is_wallet_orchard_address(
    keys: &WalletKeys,
    address: &Address,
) -> Result<bool, ZcashError> {
    Ok(keys.incoming.scope(address).is_some())
}

#[cfg(feature = "cypherpunk")]
pub struct ShieldedViewingKeys {
    external: orchard::keys::IncomingViewingKey,
    internal: orchard::keys::IncomingViewingKey,
}

#[cfg(feature = "cypherpunk")]
impl ShieldedViewingKeys {
    pub fn new(fvk: &orchard::keys::FullViewingKey) -> Self {
        Self {
            external: fvk.to_ivk(Scope::External),
            internal: fvk.to_ivk(Scope::Internal),
        }
    }

    pub fn scope(&self, address: &Address) -> Option<Scope> {
        if self.internal.diversifier_index(address).is_some() {
            Some(Scope::Internal)
        } else if self.external.diversifier_index(address).is_some() {
            Some(Scope::External)
        } else {
            None
        }
    }
}

#[cfg(feature = "cypherpunk")]
impl ParsedTo {
    pub fn shielded(
        scope: Option<Scope>,
        address: impl FnOnce() -> String,
        value: String,
        amount: u64,
        is_dummy: bool,
        memo: Option<String>,
    ) -> Self {
        let change = scope == Some(Scope::Internal);
        Self::new(
            if change {
                "<internal-address>".into()
            } else {
                address()
            },
            value,
            amount,
            change,
            is_dummy,
            memo,
            scope.is_some(),
        )
    }
}

#[cfg(feature = "cypherpunk")]
pub(crate) struct WalletKeys {
    incoming: ShieldedViewingKeys,
    external_ovk: OutgoingViewingKey,
    internal_ovk: OutgoingViewingKey,
    transparent_internal_ovk: Option<OutgoingViewingKey>,
}

#[cfg(feature = "cypherpunk")]
impl WalletKeys {
    /// Derives every per-UFVK viewing key needed by the parse/check paths, once.
    /// Produces the "orchard is not present in ufvk" error for a UFVK without
    /// an Orchard component (the same error the per-call helpers used to raise).
    pub(crate) fn derive(ufvk: &UnifiedFullViewingKey) -> Result<Self, ZcashError> {
        let fvk = ufvk.orchard().ok_or(ZcashError::InvalidDataError(
            "orchard is not present in ufvk".to_string(),
        ))?;
        let external_ovk = fvk.to_ovk(zcash_vendor::zip32::Scope::External).clone();
        let internal_ovk = fvk.to_ovk(zcash_vendor::zip32::Scope::Internal).clone();
        let transparent_internal_ovk = ufvk
            .p2pkh()
            .map(|k| orchard::keys::OutgoingViewingKey::from(k.internal_ovk().as_bytes()));
        Ok(Self {
            incoming: ShieldedViewingKeys::new(fvk),
            external_ovk,
            internal_ovk,
            transparent_internal_ovk,
        })
    }
}

/// A user address as an error message can carry it: whole when short, otherwise its two
/// ends. The string comes from the PCZT, so its length is not ours to trust, and the
/// message is read off a small screen.
#[cfg(feature = "cypherpunk")]
fn address_for_message(user_address: &str) -> String {
    const HEAD: usize = 24;
    const TAIL: usize = 8;
    let length = user_address.chars().count();
    if length <= HEAD + TAIL {
        return user_address.to_string();
    }
    let head: String = user_address.chars().take(HEAD).collect();
    let tail: String = user_address.chars().skip(length - TAIL).collect();
    format!("{head}...{tail}")
}

#[cfg(feature = "cypherpunk")]
pub(crate) fn validate_orchard_user_address<P: consensus::Parameters>(
    params: &P,
    user_address: &str,
    address: &Address,
) -> Result<(), ZcashError> {
    let za = ZcashAddress::try_from_encoded(user_address)
        .map_err(|e| {
            ZcashError::InvalidPczt(format!(
                "user address is invalid: {e:?} ({})",
                address_for_message(user_address)
            ))
        })?;
    za.clone()
        .convert_if_network::<NetworkCheckedUnifiedAddress>(params.network_type())
        .map_err(|e| {
            ZcashError::InvalidPczt(format!(
                "user address network mismatch: {e:?} ({})",
                address_for_message(user_address)
            ))
        })?;
    let receiver = Receiver::Orchard(address.to_raw_address_bytes());
    if !za.matches_receiver(&receiver) {
        return Err(ZcashError::InvalidPczt(format!(
            "user address is not match with address in decoded note ({})",
            address_for_message(user_address)
        )));
    }
    Ok(())
}

/// Decodes one action's output into its [`ParsedTo`] display row, trying the
/// wallet OVKs and then direct decryption. Every non-zero output must be
/// recoverable.
#[cfg(feature = "cypherpunk")]
pub(crate) fn parse_orchard_output<P: consensus::Parameters>(
    params: &P,
    keys: &WalletKeys,
    action: &orchard::pczt::Action,
    pool: ShieldedPool,
) -> Result<ParsedTo, ZcashError> {
    let output = action.output();

    // we should verify the cv_net in checking phrase, the transaction checking should failed if the net value is not correct
    // so the value should be trustable
    let value = output
        .value()
        .ok_or(ZcashError::InvalidPczt("value is not present".to_string()))?
        .inner();

    let decode_output = |vk: Option<OutgoingViewingKey>, is_internal_ovk: bool| {
        match decode_output_enc_ciphertext(action, vk.as_ref(), pool)? {
            Some((note, address, memo)) => {
                let zec_value = format_zec_value(note.value().inner() as f64);
                let memo = decode_memo(memo)?;

                // Check output recipient with decoded address here to save CPU
                // if the address is not match, return error
                let recipient = action.output().recipient().ok_or(ZcashError::InvalidPczt(
                    "recipient is not present".to_string(),
                ))?;
                if recipient != address {
                    return Err(ZcashError::InvalidPczt(
                        "recipient is not match with address in decoded note".to_string(),
                    ));
                }
                let ua = unified::Address::try_from_items(
                    Revision::R0,
                    vec![Uitem::Data(Receiver::Orchard(
                        address.to_raw_address_bytes(),
                    ))],
                )
                .unwrap()
                .encode(&params.network_type());
                let user_address = action.output().user_address();
                if let Some(user_address) = user_address {
                    validate_orchard_user_address(params, user_address, &address)?;
                }

                let scope = keys.incoming.scope(&address);
                if is_internal_ovk && scope.is_none() {
                    return Err(ZcashError::InvalidPczt(alloc::format!(
                        "{pool} output was recoverable with an internal OVK but does not belong to this wallet"
                    )));
                }
                let is_dummy = match vk {
                    Some(_) => false,
                    None => matches!((action.output().user_address(), value), (None, 0)),
                };

                Ok(Some(ParsedTo::shielded(
                    scope,
                    || user_address.clone().unwrap_or(ua),
                    zec_value,
                    note.value().inner(),
                    is_dummy,
                    memo,
                )))
            }
            // We couldn't decrypt.
            None => match (vk, output.value()) {
                // We couldn't decrypt with this OVK; try the next key.
                (Some(_), _) => Ok(None),
                // This will only occur on the last iteration, because `keys` below uses
                // `vk.is_none()` as a fallback. We require that non-trivial outputs are
                // visible to the Keystone device.
                (None, Some(value)) if value.inner() != 0 => Err(ZcashError::InvalidPczt(
                    alloc::format!("enc_ciphertext field for {pool} action is undecryptable"),
                )),
                // We couldn't directly decrypt a zero-valued note. This is okay because
                // it is checked elsewhere that the direct details in the PCZT are valid,
                // and thus the output definitely has zero value and thus can't adversely
                // affect balance. The decryption failure means that the `enc_ciphertext`
                // contains no in-band data (as is the case for e.g. dummy outputs).
                (None, _) => Ok(None),
            },
        }
    };

    let mut trial_ovks = vec![
        (Some(keys.external_ovk.clone()), false),
        (Some(keys.internal_ovk.clone()), true),
    ];

    if let Some(ovk) = &keys.transparent_internal_ovk {
        trial_ovks.push((Some(ovk.clone()), true));
    }

    // Require that we can view all non-zero-valued outputs by falling back on direct
    // decryption.
    trial_ovks.push((None, false));

    let mut parsed_to = None;

    for key in trial_ovks {
        // TODO: Should this be a soft error ("catch" the decryption failure error here
        // and store it in `ParsedTo` to inform the user that an output of their
        // transaction is unreadable, but still give them the option to sign), or a hard
        // error (throw via `?` and cause the entire transaction to be unsignable)? The
        // answer will likely depend on what checks are performed on the PCZT prior to
        // here. For now we've chosen the latter (hard error).
        let output = decode_output(key.0, key.1)?;
        match output {
            Some(output) => {
                parsed_to = Some(output);
                break;
            }
            None => continue,
        }
    }

    match parsed_to {
        None => {
            let (address, is_dummy) = match (output.user_address(), value) {
                (Some(addr), _) => {
                    if let Some(recipient) = output.recipient() {
                        validate_orchard_user_address(params, addr, recipient)?;
                    }
                    Ok((addr.clone(), false))
                }
                (None, 0) => Ok(("Dummy output".into(), true)),
                (None, _) => Err(ZcashError::InvalidPczt(alloc::format!(
                    "missing user address for {pool} output"
                ))),
            }?;
            let is_mine = match output.recipient() {
                Some(recipient) => is_wallet_orchard_address(keys, recipient)?,
                None => false,
            };
            Ok(ParsedTo::new(
                address,
                format_zec_value(value as f64),
                value,
                false,
                is_dummy,
                None,
                is_mine,
            ))
        }
        Some(x) => Ok(x),
    }
}

#[cfg(test)]
mod display_accounting_tests {
    use super::*;
    use alloc::{string::String, vec};

    extern crate std;

    fn from(amount: u64) -> ParsedFrom {
        ParsedFrom::new(None, String::new(), amount, false)
    }

    fn to(amount: u64, is_change: bool) -> ParsedTo {
        ParsedTo::new(
            String::new(),
            String::new(),
            amount,
            is_change,
            false,
            None,
            is_change,
        )
    }

    fn assert_invalid_pczt_message<T: core::fmt::Debug>(
        result: Result<T, ZcashError>,
        expected: &str,
    ) {
        match result {
            Err(ZcashError::InvalidPczt(message)) if message == expected => {}
            other => panic!("unexpected result: {other:?}"),
        }
    }

    #[test]
    fn display_totals_format_balanced_amounts() {
        let mut totals = DisplayTotals::default();
        totals
            .add_pool(
                vec![from(1_000_000)],
                vec![to(100_000, true), to(890_000, false)],
            )
            .unwrap();

        assert_eq!(
            totals.formatted_values().unwrap(),
            ("0.0089 ZEC".to_string(), "0.0001 ZEC".to_string())
        );
    }

    #[test]
    fn display_totals_reject_input_overflow() {
        let mut totals = DisplayTotals::default();

        assert_invalid_pczt_message(
            totals.add_pool(vec![from(u64::MAX), from(1)], vec![]),
            "display input total overflow",
        );
    }

    #[test]
    fn display_totals_reject_output_overflow() {
        let mut totals = DisplayTotals::default();

        assert_invalid_pczt_message(
            totals.add_pool(vec![], vec![to(u64::MAX, false), to(1, false)]),
            "display output total overflow",
        );
    }

    #[test]
    fn display_totals_reject_change_overflow() {
        let mut change = u64::MAX;

        assert_invalid_pczt_message(
            DisplayTotals::checked_add(&mut change, 1, "change"),
            "display change total overflow",
        );
    }

    #[test]
    fn display_totals_reject_positive_sapling_overflow() {
        let mut totals = DisplayTotals {
            input: u64::MAX,
            ..Default::default()
        };

        assert_invalid_pczt_message(
            totals.add_sapling_value_sum(1),
            "display input total overflow",
        );
    }

    #[test]
    fn display_totals_reject_sapling_overflow() {
        let mut totals = DisplayTotals {
            output: u64::MAX,
            ..Default::default()
        };

        assert_invalid_pczt_message(
            totals.add_sapling_value_sum(-1),
            "display output total overflow",
        );
    }

    #[test]
    fn display_totals_reject_change_greater_than_output() {
        assert_invalid_pczt_message(
            DisplayTotals {
                input: 10,
                output: 5,
                change: 6,
            }
            .formatted_values(),
            "display change total exceeds output total",
        );
    }

    #[test]
    fn display_totals_reject_outputs_greater_than_inputs() {
        assert_invalid_pczt_message(
            DisplayTotals {
                input: 5,
                output: 6,
                change: 0,
            }
            .formatted_values(),
            "display output total exceeds input total",
        );
    }
}

#[cfg(all(test, feature = "multi_coins", not(feature = "cypherpunk")))]
mod legacy_tests {
    use super::*;
    use zcash_vendor::zcash_protocol::consensus::MainNetwork;

    #[test]
    fn legacy_parse_accepts_transparent_only_v6_pczt() {
        let sample = super::super::legacy_test_support::legacy_transparent_v6_sample();
        let pczt = Pczt::parse(&sample.bytes).unwrap();

        let parsed = parse_pczt_multi_coins(&MainNetwork, &sample.seed_fingerprint, &pczt)
            .expect("transparent-only v6 PCZT should parse");

        assert!(parsed
            .get_transparent()
            .unwrap()
            .get_from()
            .first()
            .unwrap()
            .get_is_mine());
    }
}

#[cfg(feature = "cypherpunk")]
fn decode_memo(memo_bytes: [u8; 512]) -> Result<Option<String>, ZcashError> {
    let first = memo_bytes[0];

    if first <= 0xF4 {
        let end = memo_bytes
            .iter()
            .rposition(|&b| b != 0)
            .map_or(0, |i| i + 1);
        let text = &memo_bytes[..end];
        if text.contains(&0) {
            return Err(ZcashError::InvalidPczt(
                "text memo contains a NUL byte".to_string(),
            ));
        }

        return String::from_utf8(text.to_vec())
            .map(Some)
            .map_err(|_| ZcashError::InvalidPczt("text memo is not valid UTF-8".to_string()));
    }

    if first == 0xF6 {
        let temp_memo = memo_bytes.to_vec();
        let result = temp_memo[1..].iter().find(|&&v| v != 0);
        match result {
            Some(_v) => return Ok(Some(hex::encode(memo_bytes))),
            None => {
                return Ok(None);
            }
        }
    }

    Ok(Some(hex::encode(memo_bytes)))
}

#[cfg(feature = "cypherpunk")]
#[cfg(test)]
mod tests {
    use super::*;
    use alloc::collections::BTreeMap;
    use zcash_vendor::{
        transparent::pczt,
        zcash_address::ZcashAddress,
        zcash_protocol::consensus::{Parameters, MAIN_NETWORK},
    };

    extern crate std;

    #[test]
    fn test_decode_memo_rejects_invalid_utf8() {
        let mut memo = [0u8; 512];
        memo[0] = 0xC3; // start of a 2-byte UTF-8 sequence...
        memo[1] = 0x28; // ...followed by an invalid continuation byte

        assert!(matches!(
            decode_memo(memo),
            Err(ZcashError::InvalidPczt(msg)) if msg == "text memo is not valid UTF-8"
        ));
    }

    fn p2sh_output_with_matching_seed_fingerprint(
        seed_fingerprint: [u8; 32],
    ) -> transparent::pczt::Output<Zatoshis> {
        let hash = [0x11; 20];
        let script_pubkey = {
            let mut script = vec![0xa9, 0x14];
            script.extend_from_slice(&hash);
            script.push(0x87);
            script
        };
        let user_address =
            ZcashAddress::from_transparent_p2sh(MAIN_NETWORK.network_type(), hash).encode();
        let mut bip32_derivation = BTreeMap::new();
        bip32_derivation.insert(
            [0x02; 33],
            pczt::Bip32Derivation::parse(seed_fingerprint, vec![0]).unwrap(),
        );

        pczt::Output::parse(
            42_000,
            script_pubkey,
            Some(vec![0x51]),
            bip32_derivation,
            Some(user_address),
            BTreeMap::new(),
        )
        .unwrap()
    }

    #[test]
    fn test_format_zec_value() {
        let value = 10000;
        let zec_value = format_zec_value(value as f64);
        assert_eq!(zec_value, "0.0001 ZEC");
    }

    #[test]
    fn test_decode_memo() {
        {
            let mut memo = [0u8; 512];
            memo[0] = 0xF6;
            let result = decode_memo(memo).unwrap();
            assert_eq!(result, None);
        }
        {
            let memo = hex::decode("74657374206b657973746f6e65206d656d6f0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000").unwrap().try_into().unwrap();
            let result = decode_memo(memo).unwrap();
            assert!(result.is_some());
            assert_eq!(result.unwrap(), "test keystone memo");
        }
    }

    #[test]
    fn test_validate_orchard_user_address_rejects_invalid_address() {
        let sk = orchard::keys::SpendingKey::from_bytes([2; 32]).unwrap();
        let fvk = orchard::keys::FullViewingKey::from(&sk);
        let address = fvk.address_at(0u32, orchard::keys::Scope::External);

        let result = validate_orchard_user_address(&MAIN_NETWORK, "not-a-zcash-address", &address);

        assert!(matches!(
            result,
            Err(ZcashError::InvalidPczt(msg)) if msg.contains("user address is invalid")
        ));
    }

    #[test]
    fn test_validate_orchard_user_address_names_the_address() {
        let sk = orchard::keys::SpendingKey::from_bytes([2; 32]).unwrap();
        let fvk = orchard::keys::FullViewingKey::from(&sk);
        let address = fvk.address_at(0u32, orchard::keys::Scope::External);
        let long = "zutest1e89rexmxweshqnewvhqfxq0tshsxn443gwzcfx0qsz33q4408mp5yvj02t7hf87r5xr";

        for (user_address, shown) in [
            ("not-a-zcash-address", "not-a-zcash-address"),
            (long, "zutest1e89rexmxweshqnewv...hf87r5xr"),
        ] {
            let result = validate_orchard_user_address(&MAIN_NETWORK, user_address, &address);

            assert!(matches!(
                result,
                Err(ZcashError::InvalidPczt(msg)) if msg.ends_with(&format!("({shown})"))
            ));
        }
    }

    #[test]
    fn test_parse_p2sh_output_is_not_change_without_a_wallet() {
        let seed_fingerprint = [0x22; 32];
        let output = p2sh_output_with_matching_seed_fingerprint(seed_fingerprint);

        // A matching seed fingerprint is not enough on its own: with no imported wallet
        // there is nothing to prove the script is ours, so it is shown as a payment.
        let parsed =
            parse_transparent_output(&MAIN_NETWORK, &seed_fingerprint, None, false, &output)
                .unwrap();

        assert!(!parsed.get_is_change());
    }

    #[test]
    fn test_parse_marks_wallet_p2sh_change_as_change() {
        use crate::pczt::multi_sig_test_support as support;
        use zcash_vendor::zcash_keys::keys::UnifiedFullViewingKey;

        let sample = support::p2sh_change_sample();
        let wallet = support::sample_wallet();
        let pczt = crate::pczt::parse_pczt(&sample.bytes).unwrap();
        let ufvk = UnifiedFullViewingKey::decode(&MAIN_NETWORK, &sample.ufvk_text).unwrap();

        let parsed = parse_pczt_cypherpunk(
            &MAIN_NETWORK,
            &sample.seed_fingerprint,
            &ufvk,
            Some(&wallet),
            &pczt,
        )
        .unwrap();

        let to = parsed.get_transparent().unwrap();
        let to = to.get_to();
        assert_eq!(to.len(), 2, "one payment and one change output");
        assert!(
            to.iter().filter(|o| o.get_is_change()).count() == 1,
            "exactly the output paying our own wallet is change"
        );
    }

    #[test]
    fn test_parse_p2sh_output_is_not_change_without_a_p2sh_input_of_ours() {
        use crate::pczt::multi_sig_test_support as support;
        use zcash_vendor::zcash_keys::keys::UnifiedFullViewingKey;

        // A P2SH input of ours pins the wallet: its script hash is fixed by the UTXO, so
        // only the real wallet reproduces it. With no such input, the wallet is the sole
        // evidence that the output is ours — so a wallet the user did not verify against
        // the coordinator could present a payment to somebody else as our change, which
        // is exactly what hiding it from the user achieves.
        let sample = support::p2sh_change_sample_without_our_input();
        let wallet = support::sample_wallet();
        let pczt = crate::pczt::parse_pczt(&sample.bytes).unwrap();
        let ufvk = UnifiedFullViewingKey::decode(&MAIN_NETWORK, &sample.ufvk_text).unwrap();

        let parsed = parse_pczt_cypherpunk(
            &MAIN_NETWORK,
            &sample.seed_fingerprint,
            &ufvk,
            Some(&wallet),
            &pczt,
        )
        .unwrap();

        let transparent = parsed.get_transparent().unwrap();
        assert!(
            transparent.get_from().iter().all(|input| !input.get_is_mine()),
            "the input pays a wallet we are not party to"
        );
        assert_eq!(
            transparent
                .get_to()
                .iter()
                .filter(|output| output.get_is_change())
                .count(),
            0,
            "with no input of ours, both outputs are shown as payments"
        );
    }

    #[test]
    fn test_parse_orchard_spend_does_not_make_a_p2sh_output_change() {
        use crate::pczt::multi_sig_test_support as support;
        use zcash_vendor::zcash_keys::keys::UnifiedFullViewingKey;

        // The reachable shape. The shielded spend is what makes the transaction
        // signable, so the check accepts it with no transparent input at all — and then
        // nothing on chain constrains which wallet the P2SH output is judged against.
        let sample = support::orchard_spend_with_p2sh_output_sample();
        let wallet = support::sample_wallet();

        let checked = crate::check_pczt_cypherpunk(
            &MAIN_NETWORK,
            &sample.bytes,
            &sample.ufvk_text,
            &sample.seed_fingerprint,
            0,
            Some(&wallet),
        )
        .expect("a signable Orchard spend is accepted with no transparent input");

        let pczt = crate::pczt::parse_pczt(&checked).unwrap();
        let ufvk = UnifiedFullViewingKey::decode(&MAIN_NETWORK, &sample.ufvk_text).unwrap();
        let parsed = parse_pczt_cypherpunk(
            &MAIN_NETWORK,
            &sample.seed_fingerprint,
            &ufvk,
            Some(&wallet),
            &pczt,
        )
        .unwrap();

        let transparent = parsed.get_transparent().unwrap();
        assert!(
            transparent.get_from().is_empty(),
            "the spend is shielded, so there is no transparent input to pin the wallet"
        );
        assert_eq!(
            transparent
                .get_to()
                .iter()
                .filter(|output| output.get_is_change())
                .count(),
            0,
            "an output the wallet derives is still a payment without an input of ours"
        );
    }

    #[test]
    fn test_parse_uses_a_co_signer_derivation_for_ownership() {
        use crate::pczt::multi_sig_test_support as support;
        use zcash_vendor::zcash_keys::keys::UnifiedFullViewingKey;

        // What a coordinator that knows only the key information vector sends: the review
        // screen must reach the same verdict as with our own derivation attached.
        let sample = support::p2sh_change_sample_with_co_signer_derivations(MAIN_NETWORK);
        let wallet = support::sample_wallet();
        let pczt = crate::pczt::parse_pczt(&sample.bytes).unwrap();
        let ufvk = UnifiedFullViewingKey::decode(&MAIN_NETWORK, &sample.ufvk_text).unwrap();

        let parsed = parse_pczt_cypherpunk(
            &MAIN_NETWORK,
            &sample.seed_fingerprint,
            &ufvk,
            Some(&wallet),
            &pczt,
        )
        .unwrap();

        let transparent = parsed.get_transparent().unwrap();
        assert!(
            transparent.get_from().iter().all(|input| input.get_is_mine()),
            "the input pays our wallet"
        );
        assert_eq!(
            transparent
                .get_to()
                .iter()
                .filter(|output| output.get_is_change())
                .count(),
            1,
            "exactly the output paying our own wallet is change"
        );
    }

    fn p2pkh_output_to_external_recipient(value: u64) -> transparent::pczt::Output<Zatoshis> {
        let hash = [0x11; 20];
        let script_pubkey = {
            // OP_DUP OP_HASH160 <20-byte push> OP_EQUALVERIFY OP_CHECKSIG
            let mut script = vec![0x76, 0xa9, 0x14];
            script.extend_from_slice(&hash);
            script.push(0x88);
            script.push(0xac);
            script
        };
        let user_address =
            ZcashAddress::from_transparent_p2pkh(MAIN_NETWORK.network_type(), hash).encode();
        // No bip32_derivation: this output goes to an address we don't control.
        pczt::Output::parse(
            value,
            script_pubkey,
            None,
            BTreeMap::new(),
            Some(user_address),
            BTreeMap::new(),
        )
        .unwrap()
    }

    #[test]
    fn test_parse_p2pkh_output_decodes_recipient_address_and_value() {
        let seed_fingerprint = [0x22; 32];
        let output = p2pkh_output_to_external_recipient(100_000);

        let parsed =
            parse_transparent_output(&MAIN_NETWORK, &seed_fingerprint, None, false, &output)
                .unwrap();

        assert!(parsed.get_address().starts_with("t1"));
        assert_eq!(parsed.get_value(), "0.001 ZEC");
        // A p2pkh output to an address we don't control is a recipient, not change.
        assert!(!parsed.get_is_change());
    }

    #[test]
    fn test_decode_memo_with_hex_content() {
        {
            let mut memo = [0u8; 512];
            memo[0] = 0xF6;
            memo[1] = 0x01;
            let result = decode_memo(memo).unwrap();
            assert!(result.is_some());
            let hex_str = result.unwrap();
            assert!(hex_str.starts_with("f6"));
        }
        {
            let mut memo = [0u8; 512];
            memo[0] = 0xF5;
            let result = decode_memo(memo).unwrap();
            assert!(result.is_some());
        }
    }

    #[test]
    fn test_format_zec_value_with_different_amounts() {
        let test_cases = vec![
            (0, "0 ZEC"),
            (1, "0.00000001 ZEC"),
            (100_000_000, "1 ZEC"),
            (150_000_000, "1.5 ZEC"),
            (10_000, "0.0001 ZEC"),
            (123_456_789, "1.23456789 ZEC"),
            (1, "0.00000001 ZEC"),
            (10, "0.0000001 ZEC"),
        ];

        for (input, expected) in test_cases {
            assert_eq!(format_zec_value(input as f64), expected);
        }
    }

    #[test]
    fn test_format_zec_value_rounding() {
        // Test trailing zero removal
        let value = 100_000_000; // 1.00000000 ZEC
        let result = format_zec_value(value as f64);
        assert_eq!(result, "1 ZEC");

        let value = 150_000_000; // 1.50000000 ZEC
        let result = format_zec_value(value as f64);
        assert_eq!(result, "1.5 ZEC");
    }

    #[test]
    fn test_format_zec_value_edge_cases() {
        // Test very large values
        let value = u64::MAX as f64;
        let result = format_zec_value(value);
        assert!(result.ends_with(" ZEC"));

        // Test max realistic ZEC value (21 million ZEC = 2.1e15 zatoshis)
        let max_zec = 2_100_000_000_000_000_u64;
        let result = format_zec_value(max_zec as f64);
        assert_eq!(result, "21000000 ZEC");
    }

    #[test]
    fn test_decode_memo_empty() {
        let memo = [0u8; 512];
        let result = decode_memo(memo).unwrap();
        assert!(result.is_some());
        let decoded = result.unwrap();
        assert!(decoded.is_empty());
    }

    #[test]
    fn test_decode_memo_full_text() {
        let memo = [b'A'; 512];
        let result = decode_memo(memo).unwrap();
        assert!(result.is_some());
        let decoded = result.unwrap();
        assert_eq!(decoded.len(), 512);
    }

    #[test]
    fn test_decode_memo_with_padding() {
        let mut memo = [0u8; 512];
        let text = b"Hello World";
        memo[..text.len()].copy_from_slice(text);
        let result = decode_memo(memo).unwrap();
        assert!(result.is_some());
        assert_eq!(result.unwrap(), "Hello World");
    }

    #[test]
    fn test_decode_memo_utf8_with_multibyte() {
        let mut memo = [0u8; 512];
        let text = "测试中文".as_bytes();
        memo[..text.len()].copy_from_slice(text);
        let result = decode_memo(memo).unwrap();
        assert!(result.is_some());
        assert_eq!(result.unwrap(), "测试中文");
    }

    #[test]
    fn test_decode_memo_boundary_cases() {
        // Test with first byte <= 0xF4 (UTF-8 decoding path) - simple ASCII
        let mut memo = [0u8; 512];
        memo[0] = b'A';
        memo[1] = b'B';
        memo[2] = b'C';
        let result = decode_memo(memo).unwrap();
        assert!(result.is_some());
        assert_eq!(result.unwrap(), "ABC");

        // Test with 0xF5 (should use hex encoding)
        let mut memo = [0u8; 512];
        memo[0] = 0xF5;
        let result = decode_memo(memo).unwrap();
        assert!(result.is_some());
        let hex_str = result.unwrap();
        assert!(hex_str.starts_with("f5"));
    }

    #[test]
    fn test_decode_memo_f6_marker_with_zeros() {
        // Test 0xF6 marker with all zeros after it (should return None)
        let mut memo = [0u8; 512];
        memo[0] = 0xF6;
        let result = decode_memo(memo).unwrap();
        assert_eq!(result, None);
    }

    #[test]
    fn test_decode_memo_f6_marker_with_data() {
        // Test 0xF6 marker with non-zero data after it
        let mut memo = [0u8; 512];
        memo[0] = 0xF6;
        memo[1] = 0xFF;
        memo[2] = 0xAB;
        let result = decode_memo(memo).unwrap();
        assert!(result.is_some());
        let hex_str = result.unwrap();
        assert!(hex_str.starts_with("f6ff"));
    }

    #[test]
    fn test_decode_memo_special_characters() {
        let mut memo = [0u8; 512];
        let text = b"Test!@#$%^&*()_+-=[]{}|;:',.<>?/`~";
        memo[..text.len()].copy_from_slice(text);
        let result = decode_memo(memo).unwrap();
        assert!(result.is_some());
        assert_eq!(result.unwrap(), "Test!@#$%^&*()_+-=[]{}|;:',.<>?/`~");
    }

    #[test]
    fn test_format_zec_value_precision() {
        // Test that we maintain proper precision
        let value = 12345678; // 0.12345678 ZEC
        let result = format_zec_value(value as f64);
        assert_eq!(result, "0.12345678 ZEC");

        // Test single zatoshi
        let value = 1;
        let result = format_zec_value(value as f64);
        assert_eq!(result, "0.00000001 ZEC");
    }

    #[test]
    fn test_format_zec_value_no_fractional() {
        // Test whole number amounts
        let test_cases = vec![
            (100_000_000u64, "1 ZEC"),
            (200_000_000u64, "2 ZEC"),
            (1_000_000_000u64, "10 ZEC"),
            (10_000_000_000u64, "100 ZEC"),
        ];

        for (input, expected) in test_cases {
            assert_eq!(format_zec_value(input as f64), expected);
        }
    }

    #[test]
    fn test_decode_memo_newlines_and_tabs() {
        let mut memo = [0u8; 512];
        let text = b"Line1\nLine2\tTabbed";
        memo[..text.len()].copy_from_slice(text);
        let result = decode_memo(memo).unwrap();
        assert!(result.is_some());
        assert_eq!(result.unwrap(), "Line1\nLine2\tTabbed");
    }

    #[test]
    fn test_decode_memo_all_printable_ascii() {
        let mut memo = [0u8; 512];
        // Test all printable ASCII characters (32-126)
        for i in 32..=126 {
            memo[i - 32] = i as u8;
        }
        let result = decode_memo(memo).unwrap();
        assert!(result.is_some());
        let decoded = result.unwrap();
        // Should decode all printable ASCII
        assert!(decoded.len() <= 512);
    }

    #[test]
    fn test_format_zec_value_fractional_cents() {
        // Test values that should show as fractional cents
        let value = 1000; // 0.00001 ZEC
        let result = format_zec_value(value as f64);
        assert_eq!(result, "0.00001 ZEC");

        let value = 500; // 0.000005 ZEC
        let result = format_zec_value(value as f64);
        assert_eq!(result, "0.000005 ZEC");
    }

    #[test]
    fn test_decode_memo_mixed_content() {
        let mut memo = [0u8; 512];
        let text = b"Test123!@# ZEC Payment";
        memo[..text.len()].copy_from_slice(text);
        let result = decode_memo(memo).unwrap();
        assert!(result.is_some());
        assert_eq!(result.unwrap(), "Test123!@# ZEC Payment");
    }

    #[test]
    fn test_format_zec_value_typical_transaction_amounts() {
        // Test common transaction amounts
        let test_cases = vec![
            (10_000_000u64, "0.1 ZEC"),     // 0.1 ZEC
            (50_000_000u64, "0.5 ZEC"),     // 0.5 ZEC
            (100_000_000u64, "1 ZEC"),      // 1 ZEC
            (250_000_000u64, "2.5 ZEC"),    // 2.5 ZEC
            (1_000_000_000u64, "10 ZEC"),   // 10 ZEC
            (10_000_000_000u64, "100 ZEC"), // 100 ZEC
        ];

        for (input, expected) in test_cases {
            assert_eq!(format_zec_value(input as f64), expected);
        }
    }

    #[test]
    fn parse_shows_a_p2sh_input_from_our_wallet_as_ours() {
        use crate::pczt::multi_sig_test_support as support;
        use zcash_vendor::zcash_keys::keys::UnifiedFullViewingKey;

        let sample = support::p2sh_transparent_sample();
        let wallet = support::sample_wallet();
        let pczt = crate::pczt::parse_pczt(&sample.bytes).unwrap();
        let ufvk = UnifiedFullViewingKey::decode(&MAIN_NETWORK, &sample.ufvk_text).unwrap();

        let parsed = parse_pczt_cypherpunk(
            &MAIN_NETWORK,
            &sample.seed_fingerprint,
            &ufvk,
            Some(&wallet),
            &pczt,
        )
        .expect("a P2SH spend from our own wallet should parse");

        let from = parsed.get_transparent().expect("a transparent bundle");
        let from = from.get_from();
        let input = from.first().expect("the P2SH input");
        assert!(
            input.get_is_mine(),
            "the review screen must show this input as ours, or the user cannot tell \
             whose funds are being spent"
        );
    }
}
