pub mod structs;

#[cfg(feature = "cypherpunk")]
mod bonsai;

use crate::common::{
    errors::RustCError,
    free::Free,
    structs::{SimpleResponse, TransactionCheckResult, TransactionParseResult},
    types::{Ptr, PtrBytes, PtrString, PtrT, PtrUR},
    ur::{UREncodeResult, FRAGMENT_MAX_LENGTH_DEFAULT, FRAGMENT_UNLIMITED_LENGTH},
    utils::{convert_c_char, recover_c_char},
};
use crate::{extract_array, extract_array_mut};
use crate::{extract_ptr_with_type, make_free_method};
use alloc::{boxed::Box, format, string::String, string::ToString, vec::Vec};
use app_zcash::get_address;
#[cfg(feature = "cypherpunk")]
use app_zcash::pczt::{sign::SpendAuthCache, structs::ParsedPczt};
#[cfg(feature = "cypherpunk")]
use app_zcash::version::KEYSTONE_FW_VERSION;
use core::slice;
use cryptoxide::hashing::sha256;
use cty::c_char;
use keystore::algorithms::{
    ed25519::slip10_ed25519::get_private_key_by_seed,
    zcash::{calculate_seed_fingerprint, derive_ufvk},
};
#[cfg(feature = "cypherpunk")]
use structs::BatchDisplayCache;
use structs::DisplayPczt;
use structs::DisplayZcashBatch;
use structs::ZcashCheckedPczt;
use ur_registry::traits::RegistryItem;
use ur_registry::zcash::zcash_batch_sig_result::ZcashBatchSigResult;
use ur_registry::zcash::zcash_pczt::ZcashPczt;
use ur_registry::zcash::zcash_sign_batch::ZcashSignBatch;
#[cfg(feature = "cypherpunk")]
use zcash_vendor::pczt::roles::signer::batch::{BatchSignRequest, BatchSignResponse};
#[cfg(feature = "cypherpunk")]
use zcash_vendor::zcash_protocol::consensus::{Network, TestNetwork};
use zcash_vendor::{pczt::Pczt, zcash_protocol::consensus::MainNetwork};
use zeroize::Zeroize;

// Cap both per-PCZT overhead and variable-size payload data to leave headroom
// in shared device memory while processing a batch.
#[cfg(feature = "cypherpunk")]
const ZCASH_BATCH_MAX_PCZTS: usize = 40;
#[cfg(feature = "cypherpunk")]
const ZCASH_BATCH_MAX_TOTAL_BYTES: usize = 512 * 1024;
#[cfg(feature = "cypherpunk")]
const ZCASH_BATCH_REQUEST_HEADER_LEN: usize = 12;

#[no_mangle]
pub unsafe extern "C" fn derive_zcash_ufvk(
    seed: PtrBytes,
    seed_len: u32,
    account_path: PtrString,
) -> *mut SimpleResponse<c_char> {
    let seed = extract_array!(seed, u8, seed_len as usize);
    let account_path = unsafe { recover_c_char(account_path) };
    let ufvk_text = derive_ufvk(&MainNetwork, seed, &account_path);
    let result = match ufvk_text {
        Ok(text) => SimpleResponse::success(convert_c_char(text)).simple_c_ptr(),
        Err(e) => SimpleResponse::from(e).simple_c_ptr(),
    };
    result
}

/// Derives the Testnet UFVK at `account_path`, which must be
/// `m/32'/1'/account'`. The firmware keeps this key in RAM only.
#[cfg(feature = "cypherpunk")]
#[no_mangle]
pub unsafe extern "C" fn derive_zcash_testnet_ufvk(
    seed: PtrBytes,
    seed_len: u32,
    account_path: PtrString,
) -> *mut SimpleResponse<c_char> {
    let seed = extract_array!(seed, u8, seed_len as usize);
    let account_path = unsafe { recover_c_char(account_path) };
    match derive_ufvk(&TestNetwork, seed, &account_path) {
        Ok(text) => SimpleResponse::success(convert_c_char(text)).simple_c_ptr(),
        Err(e) => SimpleResponse::from(e).simple_c_ptr(),
    }
}

/// Reads the optional Testnet UFVK the C side passes. Null means Testnet is
/// off for this session.
#[cfg(feature = "cypherpunk")]
unsafe fn recover_testnet_ufvk(testnet_ufvk: PtrString) -> Option<String> {
    (!testnet_ufvk.is_null()).then(|| recover_c_char(testnet_ufvk))
}

#[no_mangle]
pub unsafe extern "C" fn calculate_zcash_seed_fingerprint(
    seed: PtrBytes,
    seed_len: u32,
) -> *mut SimpleResponse<u8> {
    let mut seed = extract_array_mut!(seed, u8, seed_len as usize);
    let sfp = calculate_seed_fingerprint(seed);
    let result = match sfp {
        Ok(bytes) => {
            SimpleResponse::success(Box::into_raw(Box::new(bytes)) as *mut u8).simple_c_ptr()
        }
        Err(e) => SimpleResponse::from(e).simple_c_ptr(),
    };
    seed.zeroize();
    result
}

#[no_mangle]
pub unsafe extern "C" fn generate_zcash_default_address(
    ufvk_text: PtrString,
) -> *mut SimpleResponse<c_char> {
    let ufvk_text = unsafe { recover_c_char(ufvk_text) };
    let address = get_address(&MainNetwork, &ufvk_text);
    match address {
        Ok(text) => SimpleResponse::success(convert_c_char(text)).simple_c_ptr(),
        Err(e) => SimpleResponse::from(e).simple_c_ptr(),
    }
}

/// The legacy transparent address at external `index` of `ufvk_text`'s transparent key.
#[no_mangle]
#[cfg(feature = "cypherpunk")]
pub unsafe extern "C" fn generate_zcash_transparent_address(
    ufvk_text: PtrString,
    index: u32,
) -> *mut SimpleResponse<c_char> {
    let ufvk_text = unsafe { recover_c_char(ufvk_text) };
    match app_zcash::get_transparent_address(&MainNetwork, &ufvk_text, index) {
        Ok(text) => SimpleResponse::success(convert_c_char(text)).simple_c_ptr(),
        Err(e) => SimpleResponse::from(e).simple_c_ptr(),
    }
}

#[no_mangle]
#[cfg(feature = "cypherpunk")]
pub unsafe extern "C" fn check_zcash_tx_cypherpunk(
    tx: PtrUR,
    ufvk: PtrString,
    testnet_ufvk: PtrString,
    seed_fingerprint: PtrBytes,
    account_index: u32,
    disabled: bool,
    over_usb: bool,
    short_seed: bool,
    checked_pczt: Ptr<Ptr<ZcashCheckedPczt>>,
) -> *mut TransactionCheckResult {
    *checked_pczt = core::ptr::null_mut();
    if disabled {
        return TransactionCheckResult::from(RustCError::UnsupportedTransaction(
            "Zcash requires at least 256-bit entropy (use 33-word Shamir shares)".to_string(),
        ))
        .c_ptr();
    }
    let pczt = extract_ptr_with_type!(tx, ZcashPczt);
    let data = pczt.get_data();
    let ufvk_text = unsafe { recover_c_char(ufvk) };
    let testnet_ufvk_text = recover_testnet_ufvk(testnet_ufvk);
    let ufvks = app_zcash::AccountUfvks {
        mainnet: &ufvk_text,
        testnet: testnet_ufvk_text.as_deref(),
    };
    let seed_fingerprint = extract_array!(seed_fingerprint, u8, 32);
    let seed_fingerprint = seed_fingerprint.try_into().unwrap();
    if bonsai::handles(&data) {
        return match bonsai::check(&data, seed_fingerprint, account_index, over_usb, short_seed) {
            Ok(()) => {
                *checked_pczt = ZcashCheckedPczt::new(data).c_ptr();
                TransactionCheckResult::new().c_ptr()
            }
            Err(e) => TransactionCheckResult::from(e).c_ptr(),
        };
    }
    match app_zcash::check_pczt_for_account(&data, &ufvks, seed_fingerprint, account_index) {
        Ok((normalized, network)) => {
            *checked_pczt = ZcashCheckedPczt::new(normalized)
                .with_network(network)
                .c_ptr();
            TransactionCheckResult::new().c_ptr()
        }
        Err(e) => TransactionCheckResult::from(e).c_ptr(),
    }
}

#[cfg(feature = "multi-coins")]
#[no_mangle]
pub unsafe extern "C" fn check_zcash_tx_multi_coins(
    tx: PtrUR,
    xpub: PtrString,
    seed_fingerprint: PtrBytes,
    account_index: u32,
    disabled: bool,
    checked_pczt: Ptr<Ptr<ZcashCheckedPczt>>,
) -> *mut TransactionCheckResult {
    *checked_pczt = core::ptr::null_mut();
    if disabled {
        return TransactionCheckResult::from(RustCError::UnsupportedTransaction(
            "Zcash requires at least 256-bit entropy (use 33-word Shamir shares)".to_string(),
        ))
        .c_ptr();
    }
    let pczt = extract_ptr_with_type!(tx, ZcashPczt);
    let xpub_text = unsafe { recover_c_char(xpub) };
    let seed_fingerprint = extract_array!(seed_fingerprint, u8, 32);
    let seed_fingerprint = seed_fingerprint.try_into().unwrap();
    match app_zcash::check_pczt_multi_coins(
        &MainNetwork,
        &pczt.get_data(),
        &xpub_text,
        seed_fingerprint,
        account_index,
    ) {
        Ok(normalized) => {
            *checked_pczt = ZcashCheckedPczt::new(normalized).c_ptr();
            TransactionCheckResult::new().c_ptr()
        }
        Err(e) => TransactionCheckResult::from(e).c_ptr(),
    }
}

#[cfg(feature = "cypherpunk")]
#[no_mangle]
pub unsafe extern "C" fn parse_zcash_tx_cypherpunk(
    checked_pczt: Ptr<ZcashCheckedPczt>,
    ufvk: PtrString,
    testnet_ufvk: PtrString,
    seed_fingerprint: PtrBytes,
    vault_key: PtrString,
) -> Ptr<TransactionParseResult<DisplayPczt>> {
    if checked_pczt.is_null() {
        return TransactionParseResult::from(RustCError::InvalidData(
            "no checked PCZT available".to_string(),
        ))
        .c_ptr();
    }
    let checked = extract_ptr_with_type!(checked_pczt, ZcashCheckedPczt);
    let bytes = match checked.checked_bytes() {
        Ok(bytes) => bytes,
        Err(e) => return TransactionParseResult::from(e).c_ptr(),
    };
    let ufvk_text = unsafe { recover_c_char(ufvk) };
    let testnet_ufvk_text = recover_testnet_ufvk(testnet_ufvk);
    let network = checked.network();
    let ufvk_text = match (app_zcash::AccountUfvks {
        mainnet: &ufvk_text,
        testnet: testnet_ufvk_text.as_deref(),
    })
    .for_network(network)
    {
        Ok(ufvk_text) => ufvk_text,
        Err(e) => return TransactionParseResult::from(e).c_ptr(),
    };
    let seed_fingerprint = extract_array!(seed_fingerprint, u8, 32);
    let seed_fingerprint = seed_fingerprint.try_into().unwrap();
    // The check bound a Bonsai request to the device's only Zcash account, account 0.
    if bonsai::handles(bytes) {
        let vault_key = (!vault_key.is_null()).then(|| unsafe { recover_c_char(vault_key) });
        return match bonsai::display(bytes, seed_fingerprint, 0, &ufvk_text, vault_key.as_deref()) {
            Ok(display) => TransactionParseResult::success(display.c_ptr()).c_ptr(),
            Err(e) => TransactionParseResult::from(e).c_ptr(),
        };
    }
    match app_zcash::parse_pczt_cypherpunk(&network, bytes, ufvk_text, seed_fingerprint) {
        Ok(pczt) => {
            let mut display = DisplayPczt::from(&pczt);
            display.testnet = checked.testnet;
            TransactionParseResult::success(display.c_ptr()).c_ptr()
        }
        Err(e) => TransactionParseResult::from(e).c_ptr(),
    }
}

#[cfg(feature = "multi-coins")]
#[no_mangle]
pub unsafe extern "C" fn parse_zcash_tx_multi_coins(
    checked_pczt: Ptr<ZcashCheckedPczt>,
    seed_fingerprint: PtrBytes,
) -> Ptr<TransactionParseResult<DisplayPczt>> {
    if checked_pczt.is_null() {
        return TransactionParseResult::from(RustCError::InvalidData(
            "no checked PCZT available".to_string(),
        ))
        .c_ptr();
    }
    let checked = extract_ptr_with_type!(checked_pczt, ZcashCheckedPczt);
    let bytes = match checked.checked_bytes() {
        Ok(bytes) => bytes,
        Err(e) => return TransactionParseResult::from(e).c_ptr(),
    };
    let seed_fingerprint = extract_array!(seed_fingerprint, u8, 32);
    let seed_fingerprint = seed_fingerprint.try_into().unwrap();
    match app_zcash::parse_pczt_multi_coins(&MainNetwork, bytes, seed_fingerprint) {
        Ok(pczt) => TransactionParseResult::success(DisplayPczt::from(&pczt).c_ptr()).c_ptr(),
        Err(e) => TransactionParseResult::from(e).c_ptr(),
    }
}

/// Enforces the count, canonical byte total, and duplicate payload limits.
#[cfg(feature = "cypherpunk")]
fn validate_zcash_batch_payloads(payloads: &[Vec<u8>]) -> Result<(), RustCError> {
    if payloads.is_empty() {
        return Err(RustCError::InvalidData(
            "Zcash batch has no PCZTs".to_string(),
        ));
    }
    if payloads.len() > ZCASH_BATCH_MAX_PCZTS {
        return Err(RustCError::UnsupportedTransaction(format!(
            "Zcash batch supports at most {ZCASH_BATCH_MAX_PCZTS} PCZTs"
        )));
    }

    let mut total_payload_bytes = 0usize;
    let mut payload_digests = Vec::with_capacity(payloads.len());
    for (index, payload) in payloads.iter().enumerate() {
        if payload.is_empty() {
            return Err(RustCError::InvalidData(format!(
                "Zcash batch PCZT {index} has no payload"
            )));
        }
        total_payload_bytes = total_payload_bytes.saturating_add(payload.len());
        if total_payload_bytes > ZCASH_BATCH_MAX_TOTAL_BYTES {
            return Err(RustCError::UnsupportedTransaction(format!(
                "Zcash batch PCZTs exceed {ZCASH_BATCH_MAX_TOTAL_BYTES} bytes"
            )));
        }

        let digest = sha256(payload);
        if payload_digests.contains(&digest) {
            return Err(RustCError::InvalidData(
                "Zcash batch contains duplicate PCZTs".to_string(),
            ));
        }
        payload_digests.push(digest);
    }

    Ok(())
}

/// Serializes one logical batch PCZT into its canonical standalone encoding.
#[cfg(feature = "cypherpunk")]
fn serialize_batch_pczt(pczt: &Pczt) -> Result<Vec<u8>, RustCError> {
    pczt.clone()
        .serialize()
        .map_err(|e| RustCError::InvalidData(format!("encode PCZT in batch request: {e:?}")))
}

/// Applies firmware batch limits to the request body owned by the PCZT crate.
#[cfg(feature = "cypherpunk")]
fn validate_zcash_batch(batch: &BatchSignRequest) -> Result<Vec<Vec<u8>>, RustCError> {
    let payloads = batch
        .pczts()
        .iter()
        .map(serialize_batch_pczt)
        .collect::<Result<Vec<_>, _>>()?;
    validate_zcash_batch_payloads(&payloads)?;
    Ok(payloads)
}

/// Bounds the outer request before parsing or retaining its checked state.
#[cfg(feature = "cypherpunk")]
fn validate_zcash_batch_envelope(request_id: &[u8], data: &[u8]) -> Result<(), RustCError> {
    if request_id.is_empty() {
        return Err(RustCError::InvalidData(
            "Zcash batch request id must not be empty".to_string(),
        ));
    }
    if request_id.len().saturating_add(data.len()) > ZCASH_BATCH_MAX_TOTAL_BYTES {
        return Err(RustCError::UnsupportedTransaction(format!(
            "Zcash batch request exceeds {ZCASH_BATCH_MAX_TOTAL_BYTES} bytes"
        )));
    }
    Ok(())
}

/// Rejects an oversized top-level count before Postcard allocates the PCZT vector.
#[cfg(feature = "cypherpunk")]
fn validate_zcash_batch_request_count(data: &[u8]) -> Result<(), RustCError> {
    let Some(header) = data.get(..ZCASH_BATCH_REQUEST_HEADER_LEN) else {
        return Ok(());
    };

    // Leave malformed or unknown headers to the canonical parser so it retains
    // its existing error. The pinned parser recognizes PCZT versions 1 and 2.
    let pczt_version = u32::from_le_bytes(header[8..12].try_into().unwrap());
    if &header[..8] != b"PCZB\x01\0\0\0" || !matches!(pczt_version, 1 | 2) {
        return Ok(());
    }

    // Decode only the sequence length; malformed bodies remain the canonical
    // parser's responsibility.
    let Ok((pczt_count, _)) =
        postcard::take_from_bytes::<usize>(&data[ZCASH_BATCH_REQUEST_HEADER_LEN..])
    else {
        return Ok(());
    };
    if pczt_count > ZCASH_BATCH_MAX_PCZTS {
        return Err(RustCError::UnsupportedTransaction(format!(
            "Zcash batch supports at most {ZCASH_BATCH_MAX_PCZTS} PCZTs"
        )));
    }

    Ok(())
}

/// Parses the bounded outer registry into the PCZT crate's batch request.
#[cfg(feature = "cypherpunk")]
fn parse_zcash_batch_registry(registry: &ZcashSignBatch) -> Result<BatchSignRequest, RustCError> {
    validate_zcash_batch_envelope(registry.get_request_id(), registry.get_data())?;
    validate_zcash_batch_request_count(registry.get_data())?;
    BatchSignRequest::parse(registry.get_data())
        .map_err(|e| RustCError::InvalidData(format!("invalid PCZT batch request: {e:?}")))
}

/// Reopens the exact normalized envelope retained by the check step.
#[cfg(feature = "cypherpunk")]
fn parse_checked_zcash_batch(data: &[u8]) -> Result<(Vec<u8>, BatchSignRequest), RustCError> {
    let registry = ZcashSignBatch::try_from(data.to_vec()).map_err(|e| {
        RustCError::InvalidData(format!("decode checked Zcash batch envelope: {e:?}"))
    })?;
    let batch = parse_zcash_batch_registry(&registry)?;
    Ok((registry.get_request_id().to_vec(), batch))
}

/// Retains normalized PCZTs and their request id as checked firmware state.
#[cfg(feature = "cypherpunk")]
fn encode_checked_zcash_batch(request_id: &[u8], data: Vec<u8>) -> Result<Vec<u8>, RustCError> {
    validate_zcash_batch_envelope(request_id, &data)?;
    ZcashSignBatch::new(request_id.to_vec(), data)
        .try_into()
        .map_err(|e| {
            RustCError::InvalidData(format!("encode normalized Zcash batch envelope: {e:?}"))
        })
}

/// Wraps the PCZT crate's signature response with its echoed request id and
/// the firmware version that produced the signatures.
#[cfg(feature = "cypherpunk")]
fn encode_zcash_batch_sig_result(
    request_id: Vec<u8>,
    data: Vec<u8>,
) -> Result<Vec<u8>, RustCError> {
    ZcashBatchSigResult::new(request_id, data, KEYSTONE_FW_VERSION.encode())
        .try_into()
        .map_err(|e| RustCError::InvalidData(format!("encode Zcash batch result envelope: {e:?}")))
}

/// Returns the network shared by every PCZT in a batch. A batch that mixes
/// networks is rejected.
#[cfg(feature = "cypherpunk")]
fn batch_network(batch: &BatchSignRequest) -> app_zcash::errors::Result<Network> {
    let mut network = Network::MainNetwork;
    for (index, pczt) in batch.pczts().iter().enumerate() {
        let pczt_network = app_zcash::pczt_network(pczt)?;
        if index > 0 && pczt_network != network {
            return Err(app_zcash::errors::ZcashError::InvalidPczt(
                "Zcash batch mixes Mainnet and Testnet PCZTs".to_string(),
            ));
        }
        network = pczt_network;
    }
    Ok(network)
}

#[cfg(feature = "cypherpunk")]
#[no_mangle]
pub unsafe extern "C" fn check_zcash_batch_tx_cypherpunk(
    tx: PtrUR,
    ufvk: PtrString,
    testnet_ufvk: PtrString,
    seed_fingerprint: PtrBytes,
    account_index: u32,
    disabled: bool,
    checked_batch: Ptr<Ptr<ZcashCheckedPczt>>,
) -> *mut TransactionCheckResult {
    *checked_batch = core::ptr::null_mut();
    if disabled {
        return TransactionCheckResult::from(RustCError::UnsupportedTransaction(
            "Zcash requires at least 256-bit entropy (use 33-word Shamir shares)".to_string(),
        ))
        .c_ptr();
    }
    let registry = extract_ptr_with_type!(tx, ZcashSignBatch);
    let batch = match parse_zcash_batch_registry(registry) {
        Ok(batch) => batch,
        Err(e) => return TransactionCheckResult::from(e).c_ptr(),
    };
    let request_id = registry.get_request_id().to_vec();
    let ufvk_text = unsafe { recover_c_char(ufvk) };
    let testnet_ufvk_text = recover_testnet_ufvk(testnet_ufvk);
    let seed_fingerprint = extract_array!(seed_fingerprint, u8, 32);
    let seed_fingerprint = seed_fingerprint.try_into().unwrap();

    let payloads = match validate_zcash_batch(&batch) {
        Ok(payloads) => payloads,
        Err(e) => return TransactionCheckResult::from(e).c_ptr(),
    };
    let network = match batch_network(&batch) {
        Ok(network) => network,
        Err(e) => return TransactionCheckResult::from(e).c_ptr(),
    };
    let ufvk_text = match (app_zcash::AccountUfvks {
        mainnet: &ufvk_text,
        testnet: testnet_ufvk_text.as_deref(),
    })
    .for_network(network)
    {
        Ok(ufvk_text) => ufvk_text,
        Err(e) => return TransactionCheckResult::from(e).c_ptr(),
    };

    // Each check returns normalized bytes, display rows, an optional compact
    // migration classification, and the bound signability decision from the
    // same shielded action pass.
    let mut checked_pczts = Vec::with_capacity(payloads.len());
    let mut rows: Vec<ParsedPczt> = Vec::with_capacity(payloads.len());
    let mut migration_summaries = Vec::with_capacity(payloads.len());
    let mut signability = Vec::with_capacity(payloads.len());
    // One check context for the whole batch: the UFVK decode and the wallet
    // Orchard key derivation depend only on the device UFVK, so they run once
    // here instead of once per PCZT (see BatchCheckContext).
    let check_ctx = app_zcash::BatchCheckContext::new(ufvk_text);
    for payload in payloads {
        match app_zcash::check_batch_pczt_with_display(
            &network,
            &payload,
            &check_ctx,
            seed_fingerprint,
            account_index,
        ) {
            Ok((normalized, parsed, migration_summary, checked_signability)) => {
                let pczt = match Pczt::parse(&normalized) {
                    Ok(pczt) => pczt,
                    Err(e) => {
                        return TransactionCheckResult::from(RustCError::InvalidData(format!(
                            "parse normalized PCZT in batch request: {e:?}"
                        )))
                        .c_ptr();
                    }
                };
                checked_pczts.push(pczt);
                rows.push(parsed);
                migration_summaries.push(migration_summary);
                signability.push(checked_signability);
            }
            Err(e) => return TransactionCheckResult::from(e).c_ptr(),
        }
    }

    // Compact eligible Orchard-to-Ironwood transfers by content, independent of
    // their PCZT positions. Ambiguous batches retain every ordinary row.
    let display_rows = app_zcash::compact_checked_batch_migration_review(
        rows.into_iter().zip(migration_summaries),
    );
    let display =
        BatchDisplayCache::new(display_rows, signability, *seed_fingerprint, account_index);

    // Rebuild the Postcard request around the normalized PCZTs so parse/sign
    // consume exactly what was checked, then preserve the outer request id for
    // the eventual batch result.
    let normalized_request = match BatchSignRequest::new(checked_pczts).serialize() {
        Ok(bytes) => bytes,
        Err(e) => {
            return TransactionCheckResult::from(RustCError::InvalidData(format!(
                "encode normalized PCZT batch request: {e:?}"
            )))
            .c_ptr();
        }
    };
    let normalized_batch = match encode_checked_zcash_batch(&request_id, normalized_request) {
        Ok(bytes) => bytes,
        Err(e) => return TransactionCheckResult::from(e).c_ptr(),
    };
    *checked_batch = ZcashCheckedPczt::new_with_display(normalized_batch, display)
        .with_network(network)
        .c_ptr();
    TransactionCheckResult::new().c_ptr()
}

#[cfg(feature = "cypherpunk")]
#[no_mangle]
pub unsafe extern "C" fn parse_zcash_batch_tx_cypherpunk(
    checked_batch: Ptr<ZcashCheckedPczt>,
    ufvk: PtrString,
    seed_fingerprint: PtrBytes,
    disabled: bool,
) -> Ptr<TransactionParseResult<DisplayZcashBatch>> {
    if disabled {
        return TransactionParseResult::from(RustCError::UnsupportedTransaction(
            "Zcash requires at least 256-bit entropy (use 33-word Shamir shares)".to_string(),
        ))
        .c_ptr();
    }
    if checked_batch.is_null() {
        return TransactionParseResult::from(RustCError::InvalidData(
            "no checked Zcash batch available".to_string(),
        ))
        .c_ptr();
    }
    // `ufvk` and `seed_fingerprint` are retained for ABI/signature stability but
    // unused now that parse converts the display rows the check pass cached
    // instead of re-decrypting every output.
    let _ = (ufvk, seed_fingerprint);
    let checked = extract_ptr_with_type!(checked_batch, ZcashCheckedPczt);
    if let Err(e) = checked.checked_bytes() {
        return TransactionParseResult::from(e).c_ptr();
    }
    if checked.display.is_null() {
        // Can't happen for a batch checked container (the batch check always
        // stores a cache), but fail closed rather than silently re-deriving.
        return TransactionParseResult::from(RustCError::InvalidData(
            "no checked Zcash batch display available".to_string(),
        ))
        .c_ptr();
    }
    // Convert the cached rows into fresh owned FFI structs. There is no fallible
    // step after the first `DisplayPczt` is built, so the "materialize only after
    // all fallible steps" leak-safety is trivially preserved.
    let display_items = batch_display_items(&*checked.display, checked.testnet);

    TransactionParseResult::success(DisplayZcashBatch::from(display_items).c_ptr()).c_ptr()
}

/// Converts the cached review rows into fresh FFI display structs. The cache
/// already contains either the compacted review or all ordinary PCZT rows.
#[cfg(feature = "cypherpunk")]
fn batch_display_items(cache: &BatchDisplayCache, testnet: bool) -> Vec<DisplayPczt> {
    cache
        .rows()
        .iter()
        .map(|row| {
            let mut display = DisplayPczt::from(row);
            display.testnet = testnet;
            display
        })
        .collect()
}

#[cfg(feature = "cypherpunk")]
unsafe fn sign_zcash_batch_tx_cypherpunk_dynamic(
    checked_batch: Ptr<ZcashCheckedPczt>,
    seed_fingerprint: PtrBytes,
    account_index: u32,
    disabled: bool,
    seed: PtrBytes,
    seed_len: u32,
    max_fragment_length: usize,
    allow_multipart: bool,
) -> *mut UREncodeResult {
    if disabled {
        return UREncodeResult::from(RustCError::UnsupportedTransaction(
            "Zcash requires at least 256-bit entropy (use 33-word Shamir shares)".to_string(),
        ))
        .c_ptr();
    }
    if checked_batch.is_null() {
        return UREncodeResult::from(RustCError::InvalidData(
            "no checked Zcash batch available for signing".to_string(),
        ))
        .c_ptr();
    }
    let checked = extract_ptr_with_type!(checked_batch, ZcashCheckedPczt);
    if checked.display.is_null() {
        return UREncodeResult::from(RustCError::InvalidData(
            "no checked Zcash batch signability available".to_string(),
        ))
        .c_ptr();
    }
    let expected_seed_fingerprint = extract_array!(seed_fingerprint, u8, 32);
    let expected_seed_fingerprint: &[u8; 32] = expected_seed_fingerprint.try_into().unwrap();
    let checked_signability =
        match (&*checked.display).signability(expected_seed_fingerprint, account_index) {
            Some(signability) => signability,
            None => {
                return UREncodeResult::from(RustCError::InvalidData(
                    "checked Zcash batch signing context mismatch".to_string(),
                ))
                .c_ptr();
            }
        };
    let mut seed = extract_array_mut!(seed, u8, seed_len as usize);

    let result = match checked.checked_bytes() {
        Ok(bytes) => match parse_checked_zcash_batch(bytes) {
            Ok((request_id, batch)) => match calculate_seed_fingerprint(seed) {
                Ok(seed_fingerprint) => {
                    if &seed_fingerprint != expected_seed_fingerprint {
                        seed.zeroize();
                        return UREncodeResult::from(RustCError::MasterFingerprintMismatch).c_ptr();
                    }
                    if checked_signability.len() != batch.pczts().len() {
                        seed.zeroize();
                        return UREncodeResult::from(RustCError::InvalidData(
                            "checked Zcash batch signability count mismatch".to_string(),
                        ))
                        .c_ptr();
                    }

                    let mut results = Vec::new();
                    let mut error = None;
                    // One scrubbed spend-auth slot for the whole request. The
                    // selected account key stays cached across every batch PCZT.
                    let ask_cache = SpendAuthCache::new();
                    // Preserve request order and emit nothing unless every PCZT signs.
                    for (pczt, checked_signability) in batch.pczts().iter().zip(checked_signability)
                    {
                        let payload = match serialize_batch_pczt(pczt) {
                            Ok(payload) => payload,
                            Err(e) => {
                                error = Some(UREncodeResult::from(e).c_ptr());
                                break;
                            }
                        };
                        match app_zcash::sign_checked_batch_pczt_with_cached_signability(
                            &payload,
                            checked_signability,
                            seed,
                            &ask_cache,
                        ) {
                            Ok(payload) => {
                                match app_zcash::extract_compact_sigs_from_signed_pczt(&payload) {
                                    Ok(compact_sigs) => {
                                        results.push(compact_sigs);
                                    }
                                    Err(e) => {
                                        error = Some(UREncodeResult::from(e).c_ptr());
                                        break;
                                    }
                                }
                            }
                            Err(e) => {
                                error = Some(UREncodeResult::from(e).c_ptr());
                                break;
                            }
                        }
                    }
                    // End the secret's lifetime before response serialization
                    // and UR encoding, while retaining it across every PCZT.
                    drop(ask_cache);

                    if let Some(error) = error {
                        error
                    } else {
                        let response = BatchSignResponse::new(results);
                        match response.serialize() {
                            Ok(bytes) => {
                                let registry_type =
                                    ZcashBatchSigResult::get_registry_type().get_type();
                                match encode_zcash_batch_sig_result(request_id, bytes) {
                                    Ok(cbor) => {
                                        if allow_multipart {
                                            UREncodeResult::encode(
                                                cbor,
                                                registry_type,
                                                max_fragment_length,
                                            )
                                            .c_ptr()
                                        } else {
                                            UREncodeResult::encode_full_response(
                                                cbor,
                                                registry_type,
                                            )
                                            .c_ptr()
                                        }
                                    }
                                    Err(e) => UREncodeResult::from(e).c_ptr(),
                                }
                            }
                            Err(e) => UREncodeResult::from(RustCError::InvalidData(format!(
                                "encode PCZT batch response: {e:?}"
                            )))
                            .c_ptr(),
                        }
                    }
                }
                Err(e) => UREncodeResult::from(e).c_ptr(),
            },
            Err(e) => UREncodeResult::from(e).c_ptr(),
        },
        Err(e) => UREncodeResult::from(e).c_ptr(),
    };
    seed.zeroize();
    result
}

#[cfg(feature = "cypherpunk")]
#[no_mangle]
pub unsafe extern "C" fn sign_zcash_batch_tx_cypherpunk(
    checked_batch: Ptr<ZcashCheckedPczt>,
    seed_fingerprint: PtrBytes,
    account_index: u32,
    disabled: bool,
    // Batches carry no Bonsai requests, so the Bonsai seed rule doesn't apply.
    _short_seed: bool,
    seed: PtrBytes,
    seed_len: u32,
) -> *mut UREncodeResult {
    sign_zcash_batch_tx_cypherpunk_dynamic(
        checked_batch,
        seed_fingerprint,
        account_index,
        disabled,
        seed,
        seed_len,
        FRAGMENT_MAX_LENGTH_DEFAULT,
        true,
    )
}

#[cfg(feature = "cypherpunk")]
#[no_mangle]
pub unsafe extern "C" fn sign_zcash_batch_tx_cypherpunk_unlimited(
    checked_batch: Ptr<ZcashCheckedPczt>,
    seed_fingerprint: PtrBytes,
    account_index: u32,
    disabled: bool,
    // Batches carry no Bonsai requests, so the Bonsai seed rule doesn't apply.
    _short_seed: bool,
    seed: PtrBytes,
    seed_len: u32,
) -> *mut UREncodeResult {
    sign_zcash_batch_tx_cypherpunk_dynamic(
        checked_batch,
        seed_fingerprint,
        account_index,
        disabled,
        seed,
        seed_len,
        FRAGMENT_UNLIMITED_LENGTH,
        false,
    )
}

#[no_mangle]
pub unsafe extern "C" fn sign_zcash_tx(
    checked_pczt: Ptr<ZcashCheckedPczt>,
    seed: PtrBytes,
    seed_len: u32,
) -> *mut UREncodeResult {
    sign_zcash_tx_dynamic(checked_pczt, seed, seed_len, FRAGMENT_MAX_LENGTH_DEFAULT)
}

#[no_mangle]
pub unsafe extern "C" fn sign_zcash_tx_unlimited(
    checked_pczt: Ptr<ZcashCheckedPczt>,
    seed: PtrBytes,
    seed_len: u32,
) -> *mut UREncodeResult {
    sign_zcash_tx_dynamic(checked_pczt, seed, seed_len, FRAGMENT_UNLIMITED_LENGTH)
}

unsafe fn sign_zcash_tx_dynamic(
    checked_pczt: Ptr<ZcashCheckedPczt>,
    seed: PtrBytes,
    seed_len: u32,
    max_fragment_length: usize,
) -> *mut UREncodeResult {
    if checked_pczt.is_null() {
        return UREncodeResult::from(RustCError::InvalidData(
            "no checked PCZT available for signing".to_string(),
        ))
        .c_ptr();
    }
    let checked = extract_ptr_with_type!(checked_pczt, ZcashCheckedPczt);
    let mut seed = extract_array_mut!(seed, u8, seed_len as usize);
    let result = match checked.checked_bytes() {
        Ok(bytes) => match app_zcash::sign_pczt(bytes, seed) {
            Ok(pczt) => match ZcashPczt::new(pczt).try_into() {
                Err(e) => UREncodeResult::from(e).c_ptr(),
                Ok(v) => UREncodeResult::encode(
                    v,
                    ZcashPczt::get_registry_type().get_type(),
                    max_fragment_length,
                )
                .c_ptr(),
            },
            Err(e) => UREncodeResult::from(e).c_ptr(),
        },
        Err(e) => UREncodeResult::from(e).c_ptr(),
    };
    seed.zeroize();
    result
}

#[cfg(feature = "cypherpunk")]
unsafe fn sign_zcash_tx_cypherpunk_dynamic(
    checked_pczt: Ptr<ZcashCheckedPczt>,
    seed_fingerprint: PtrBytes,
    account_index: u32,
    disabled: bool,
    short_seed: bool,
    seed: PtrBytes,
    seed_len: u32,
    max_fragment_length: usize,
    over_usb: bool,
) -> *mut UREncodeResult {
    if disabled {
        return UREncodeResult::from(RustCError::UnsupportedTransaction(
            "Zcash requires at least 256-bit entropy (use 33-word Shamir shares)".to_string(),
        ))
        .c_ptr();
    }
    if checked_pczt.is_null() {
        return UREncodeResult::from(RustCError::InvalidData(
            "no checked PCZT available for signing".to_string(),
        ))
        .c_ptr();
    }
    let checked = extract_ptr_with_type!(checked_pczt, ZcashCheckedPczt);
    let expected_seed_fingerprint = extract_array!(seed_fingerprint, u8, 32);
    let expected_seed_fingerprint: &[u8; 32] = expected_seed_fingerprint.try_into().unwrap();
    let mut seed = extract_array_mut!(seed, u8, seed_len as usize);

    let result = match checked.checked_bytes() {
        Ok(pczt_bytes) => match calculate_seed_fingerprint(seed) {
            Ok(seed_fingerprint) => {
                if &seed_fingerprint != expected_seed_fingerprint {
                    seed.zeroize();
                    return UREncodeResult::from(RustCError::MasterFingerprintMismatch).c_ptr();
                }
                let signed = 'sign: {
                    if bonsai::handles(pczt_bytes) {
                        break 'sign bonsai::sign(
                            pczt_bytes,
                            &seed_fingerprint,
                            account_index,
                            seed,
                            over_usb,
                            short_seed,
                        );
                    }
                    app_zcash::sign_checked_pczt(
                        &checked.network(),
                        pczt_bytes,
                        seed,
                        &seed_fingerprint,
                        account_index,
                    )
                };
                match signed {
                    Ok(signed_pczt) => match ZcashPczt::new(signed_pczt).try_into() {
                        Err(e) => UREncodeResult::from(e).c_ptr(),
                        Ok(v) => UREncodeResult::encode(
                            v,
                            ZcashPczt::get_registry_type().get_type(),
                            max_fragment_length,
                        )
                        .c_ptr(),
                    },
                    Err(e) => UREncodeResult::from(e).c_ptr(),
                }
            }
            Err(e) => UREncodeResult::from(e).c_ptr(),
        },
        Err(e) => UREncodeResult::from(e).c_ptr(),
    };
    seed.zeroize();
    result
}

#[cfg(feature = "cypherpunk")]
#[no_mangle]
pub unsafe extern "C" fn sign_zcash_tx_cypherpunk(
    checked_pczt: Ptr<ZcashCheckedPczt>,
    seed_fingerprint: PtrBytes,
    account_index: u32,
    disabled: bool,
    short_seed: bool,
    seed: PtrBytes,
    seed_len: u32,
) -> *mut UREncodeResult {
    sign_zcash_tx_cypherpunk_dynamic(
        checked_pczt,
        seed_fingerprint,
        account_index,
        disabled,
        short_seed,
        seed,
        seed_len,
        FRAGMENT_MAX_LENGTH_DEFAULT,
        false,
    )
}

#[cfg(feature = "cypherpunk")]
#[no_mangle]
pub unsafe extern "C" fn sign_zcash_tx_cypherpunk_unlimited(
    checked_pczt: Ptr<ZcashCheckedPczt>,
    seed_fingerprint: PtrBytes,
    account_index: u32,
    disabled: bool,
    short_seed: bool,
    seed: PtrBytes,
    seed_len: u32,
) -> *mut UREncodeResult {
    sign_zcash_tx_cypherpunk_dynamic(
        checked_pczt,
        seed_fingerprint,
        account_index,
        disabled,
        short_seed,
        seed,
        seed_len,
        FRAGMENT_UNLIMITED_LENGTH,
        true,
    )
}

make_free_method!(TransactionParseResult<DisplayPczt>);
make_free_method!(TransactionParseResult<DisplayZcashBatch>);

/// Frees a `ZcashCheckedPczt` previously returned through a check FFI out-param.
#[no_mangle]
pub unsafe extern "C" fn free_zcash_checked_pczt(ptr: PtrT<ZcashCheckedPczt>) {
    if ptr.is_null() {
        return;
    }
    let checked = alloc::boxed::Box::from_raw(ptr);
    checked.free();
}

use aes::cipher::block_padding::Pkcs7;
use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};

type Aes256CbcEnc = cbc::Encryptor<aes::Aes256>;
type Aes256CbcDec = cbc::Decryptor<aes::Aes256>;

fn encrypt_ufvk_blob_with_magic(data: &[u8], key: &[u8], iv: &[u8], magic: &str) -> String {
    let iv_generic = GenericArray::from_slice(iv);
    let key = GenericArray::from_slice(key);
    let ct = Aes256CbcEnc::new(key, iv_generic).encrypt_padded_vec_mut::<Pkcs7>(data);
    format!("{}{}{}", magic, hex::encode(iv), hex::encode(ct))
}

fn decrypt_ufvk_blob_with_magic(
    blob: &[u8],
    key: &[u8],
    magic: &[u8],
) -> Result<String, RustCError> {
    if !blob.starts_with(magic) {
        return Err(RustCError::InvalidHex("invalid blob magic".to_string()));
    }
    let payload = &blob[magic.len()..];
    if payload.len() < 2 * 16 {
        return Err(RustCError::InvalidHex("invalid blob".to_string()));
    }
    let (iv_hex, ct_hex) = payload.split_at(2 * 16);
    let iv = hex::decode(iv_hex).map_err(|_| RustCError::InvalidHex("invalid iv".to_string()))?;
    let mut data = hex::decode(ct_hex)
        .map_err(|_| RustCError::InvalidHex("invalid ciphertext".to_string()))?;
    let iv = GenericArray::from_slice(&iv);
    let key = GenericArray::from_slice(key);
    let result = Aes256CbcDec::new(key, iv)
        .decrypt_padded_vec_mut::<Pkcs7>(&data)
        .map_err(|_| RustCError::InvalidHex("decrypt failed".to_string()))
        .and_then(|mut plaintext| {
            let result = core::str::from_utf8(&plaintext)
                .map(|value| value.to_string())
                .map_err(|_| RustCError::InvalidHex("invalid plaintext".to_string()));
            plaintext.zeroize();
            result
        });
    data.zeroize();
    result
}

/// Derives an AES-256 key from the wallet seed at a dedicated BIP32 path.
/// The UFVK itself is seed-derived, so keying the ciphertext with the seed loses no security
/// property and removes the weak `sha256(login password)` key derivation (see security review).
#[no_mangle]
pub unsafe extern "C" fn rust_derive_key_from_seed(
    seed: PtrBytes,
    seed_len: u32,
) -> *mut SimpleResponse<u8> {
    let seed = extract_array!(seed, u8, seed_len as usize);
    // Dedicated path, distinct from the legacy fixed-IV path m/44'/1557192335'/0'/2'/0'.
    let key_path = "m/44'/1557192335'/0'/3'/0'".to_string();
    let key = match get_private_key_by_seed(seed, &key_path) {
        Ok(key) => key,
        Err(e) => return SimpleResponse::from(e).simple_c_ptr(),
    };
    SimpleResponse::success(Box::into_raw(Box::new(key)) as *mut u8).simple_c_ptr()
}

/// Raw AES-256-CBC encrypt (pure crypto, no blob layout). Returns hex(ciphertext).
#[no_mangle]
pub unsafe extern "C" fn rust_aes256_cbc_encrypt(
    data: PtrString,
    key: PtrBytes,
    key_len: u32,
    iv: PtrBytes,
    iv_len: u32,
) -> *mut SimpleResponse<c_char> {
    let data = unsafe { recover_c_char(data) };
    let data = data.as_bytes();
    let key = extract_array!(key, u8, key_len as usize);
    let iv = extract_array!(iv, u8, iv_len as usize);
    let iv_generic = GenericArray::from_slice(iv);
    let key = GenericArray::from_slice(&key);
    let ct = Aes256CbcEnc::new(key, iv_generic).encrypt_padded_vec_mut::<Pkcs7>(data);
    SimpleResponse::success(convert_c_char(hex::encode(ct))).simple_c_ptr()
}

/// Raw AES-256-CBC decrypt (pure crypto, no blob layout). Input is hex(ciphertext).
#[no_mangle]
pub unsafe extern "C" fn rust_aes256_cbc_decrypt(
    hex_data: PtrString,
    key: PtrBytes,
    key_len: u32,
    iv: PtrBytes,
    iv_len: u32,
) -> *mut SimpleResponse<c_char> {
    let hex_data = unsafe { recover_c_char(hex_data) };
    let data = match hex::decode(hex_data) {
        Ok(data) => data,
        Err(_) => {
            return SimpleResponse::from(RustCError::InvalidHex("invalid ciphertext".to_string()))
                .simple_c_ptr()
        }
    };
    let key = extract_array!(key, u8, key_len as usize);
    let iv = extract_array!(iv, u8, iv_len as usize);
    let iv = GenericArray::from_slice(iv);
    let key = GenericArray::from_slice(&key);

    match Aes256CbcDec::new(key, iv).decrypt_padded_vec_mut::<Pkcs7>(&data) {
        Ok(pt) => match String::from_utf8(pt) {
            Ok(pt_str) => SimpleResponse::success(convert_c_char(pt_str)).simple_c_ptr(),
            Err(_) => SimpleResponse::from(RustCError::InvalidHex("invalid plaintext".to_string()))
                .simple_c_ptr(),
        },
        Err(_e) => SimpleResponse::from(RustCError::InvalidHex("decrypt failed".to_string()))
            .simple_c_ptr(),
    }
}

/// Storage layout for the UFVK blob: hex(IV_16) || hex(ciphertext). The fresh random IV
/// travels with the blob so the same plaintext+key never produces comparable ciphertext
/// (see security review). Encryption side: pack the caller-provided random IV ahead of ct.
#[no_mangle]
pub unsafe extern "C" fn rust_encrypt_ufvk_blob(
    data: PtrString,
    key: PtrBytes,
    key_len: u32,
    iv: PtrBytes,
    iv_len: u32,
) -> *mut SimpleResponse<c_char> {
    let mut data = unsafe { recover_c_char(data) };
    let key = extract_array!(key, u8, key_len as usize);
    let iv = extract_array!(iv, u8, iv_len as usize);
    // Storage format: "z2" || hex(IV_16) || hex(ciphertext). The magic prefix distinguishes the
    // new layout from legacy pure-hex ciphertext; the fresh random IV travels with the blob so
    // the same plaintext+key never produces comparable ciphertext (see security review).
    let value = encrypt_ufvk_blob_with_magic(data.as_bytes(), key, iv, "z2");
    data.zeroize();
    SimpleResponse::success(convert_c_char(value)).simple_c_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn rust_encrypt_ufvk_blob_v3(
    data: PtrString,
    key: PtrBytes,
    key_len: u32,
    iv: PtrBytes,
    iv_len: u32,
) -> *mut SimpleResponse<c_char> {
    let mut data = unsafe { recover_c_char(data) };
    let key = extract_array!(key, u8, key_len as usize);
    let iv = extract_array!(iv, u8, iv_len as usize);
    let value = encrypt_ufvk_blob_with_magic(data.as_bytes(), key, iv, "z3");
    data.zeroize();
    SimpleResponse::success(convert_c_char(value)).simple_c_ptr()
}

/// Storage layout for the UFVK blob: hex(IV_16) || hex(ciphertext). Decryption side:
/// split off the leading IV, then decrypt the rest.
#[no_mangle]
pub unsafe extern "C" fn rust_decrypt_ufvk_blob(
    blob: PtrString,
    key: PtrBytes,
    key_len: u32,
) -> *mut SimpleResponse<c_char> {
    let blob = unsafe { recover_c_char(blob) };
    let key = extract_array!(key, u8, key_len as usize);
    match decrypt_ufvk_blob_with_magic(blob.as_bytes(), key, b"z2") {
        Ok(mut plaintext) => {
            let result = convert_c_char(plaintext.clone());
            plaintext.zeroize();
            SimpleResponse::success(result).simple_c_ptr()
        }
        Err(error) => SimpleResponse::from(error).simple_c_ptr(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn rust_decrypt_ufvk_blob_v3(
    blob: PtrString,
    key: PtrBytes,
    key_len: u32,
) -> *mut SimpleResponse<c_char> {
    let blob = unsafe { recover_c_char(blob) };
    let key = extract_array!(key, u8, key_len as usize);
    match decrypt_ufvk_blob_with_magic(blob.as_bytes(), key, b"z3") {
        Ok(mut plaintext) => {
            let result = convert_c_char(plaintext.clone());
            plaintext.zeroize();
            SimpleResponse::success(result).simple_c_ptr()
        }
        Err(error) => SimpleResponse::from(error).simple_c_ptr(),
    }
}

#[cfg(test)]
mod tests {
    use alloc::{format, string::String, vec, vec::Vec};

    use super::*;

    #[cfg(feature = "cypherpunk")]
    fn test_zcash_payloads(count: usize) -> Vec<Vec<u8>> {
        (0..count)
            .map(|index| format!("pczt-{index}").into_bytes())
            .collect()
    }

    #[cfg(feature = "cypherpunk")]
    #[test]
    fn test_validate_zcash_batch_accepts_valid_payloads() {
        let payloads = test_zcash_payloads(2);

        validate_zcash_batch_payloads(&payloads).unwrap();
    }

    #[cfg(feature = "cypherpunk")]
    #[test]
    fn test_validate_zcash_batch_accepts_max_pczts() {
        let payloads = test_zcash_payloads(ZCASH_BATCH_MAX_PCZTS);

        validate_zcash_batch_payloads(&payloads).unwrap();
    }

    #[cfg(feature = "cypherpunk")]
    #[test]
    fn test_validate_zcash_batch_rejects_oversized_total_payload() {
        // Three PCZTs whose summed payloads cross the byte bound: the count cap
        // alone no longer bounds RAM, so the byte bound must reject this.
        let big = vec![0xAB; ZCASH_BATCH_MAX_TOTAL_BYTES / 2];
        let payloads = vec![big.clone(), [big.as_slice(), &[0x01]].concat(), vec![0x02]];

        let error = validate_zcash_batch_payloads(&payloads).unwrap_err();
        assert!(matches!(
            error,
            RustCError::UnsupportedTransaction(message)
                if message.contains("PCZTs exceed")
        ));
    }

    #[cfg(feature = "cypherpunk")]
    #[test]
    fn test_validate_zcash_batch_rejects_empty_batch_and_payload() {
        assert_eq!(
            validate_zcash_batch_payloads(&[]).unwrap_err(),
            RustCError::InvalidData("Zcash batch has no PCZTs".to_string())
        );

        assert_eq!(
            validate_zcash_batch_payloads(&[vec![]]).unwrap_err(),
            RustCError::InvalidData("Zcash batch PCZT 0 has no payload".to_string())
        );
    }

    #[cfg(feature = "cypherpunk")]
    #[test]
    fn test_validate_zcash_batch_rejects_too_many_pczts() {
        let payloads = test_zcash_payloads(ZCASH_BATCH_MAX_PCZTS + 1);

        assert!(matches!(
            validate_zcash_batch_payloads(&payloads),
            Err(RustCError::UnsupportedTransaction(message))
                if message.contains("supports at most")
        ));
    }

    #[cfg(feature = "cypherpunk")]
    #[test]
    fn test_validate_zcash_batch_rejects_duplicate_pczts() {
        let duplicate_payloads = vec![b"pczt".to_vec(), b"pczt".to_vec()];
        assert_eq!(
            validate_zcash_batch_payloads(&duplicate_payloads).unwrap_err(),
            RustCError::InvalidData("Zcash batch contains duplicate PCZTs".to_string())
        );
    }

    #[cfg(feature = "cypherpunk")]
    #[test]
    fn test_batch_network_rejects_mixed_networks() {
        use zcash_vendor::pczt::roles::creator::Creator;
        use zcash_vendor::zcash_protocol::consensus::BranchId;
        let pczt = |coin_type| {
            Creator::new(BranchId::Nu6.into(), 10, coin_type, None, None)
                .unwrap()
                .build()
                .unwrap()
        };
        assert_eq!(
            batch_network(&BatchSignRequest::new(vec![pczt(1), pczt(1)])),
            Ok(Network::TestNetwork)
        );
        assert!(batch_network(&BatchSignRequest::new(vec![pczt(133), pczt(1)])).is_err());
    }

    #[cfg(feature = "cypherpunk")]
    fn empty_batch_request() -> Vec<u8> {
        BatchSignRequest::new(vec![]).serialize().unwrap()
    }

    #[cfg(feature = "cypherpunk")]
    #[test]
    fn test_checked_zcash_batch_preserves_request_id() {
        let request_id = vec![0xaa, 0xbb];
        let checked = encode_checked_zcash_batch(&request_id, empty_batch_request()).unwrap();

        let (decoded_request_id, batch) = parse_checked_zcash_batch(&checked).unwrap();

        assert_eq!(decoded_request_id, request_id);
        assert!(batch.pczts().is_empty());
    }

    #[cfg(feature = "cypherpunk")]
    #[test]
    fn test_zcash_batch_rejects_invalid_envelope_bounds() {
        let registry = ZcashSignBatch::new(vec![], empty_batch_request());

        assert_eq!(
            parse_zcash_batch_registry(&registry).unwrap_err(),
            RustCError::InvalidData("Zcash batch request id must not be empty".to_string())
        );

        let oversized = ZcashSignBatch::new(vec![0xaa], vec![0; ZCASH_BATCH_MAX_TOTAL_BYTES]);
        assert!(matches!(
            parse_zcash_batch_registry(&oversized),
            Err(RustCError::UnsupportedTransaction(message))
                if message.contains("batch request exceeds")
        ));
    }

    #[cfg(feature = "cypherpunk")]
    #[test]
    fn test_zcash_batch_rejects_count_before_parse() {
        let mut request = empty_batch_request();
        request[ZCASH_BATCH_REQUEST_HEADER_LEN] = ZCASH_BATCH_MAX_PCZTS as u8;
        validate_zcash_batch_request_count(&request).unwrap();

        let mut overlong_small_count = empty_batch_request();
        overlong_small_count[ZCASH_BATCH_REQUEST_HEADER_LEN] = 0x81;
        overlong_small_count.push(0);
        validate_zcash_batch_request_count(&overlong_small_count).unwrap();

        // The body declares 41 PCZTs but omits them. Reaching the count error
        // proves the limit is enforced before the full request is parsed.
        request[ZCASH_BATCH_REQUEST_HEADER_LEN] += 1;
        let registry = ZcashSignBatch::new(vec![0xaa], request);
        assert_eq!(
            parse_zcash_batch_registry(&registry).unwrap_err(),
            RustCError::UnsupportedTransaction(format!(
                "Zcash batch supports at most {ZCASH_BATCH_MAX_PCZTS} PCZTs"
            ))
        );
    }

    #[cfg(feature = "cypherpunk")]
    #[test]
    fn test_encode_zcash_batch_sig_result_wraps_response_with_firmware_version() {
        use zcash_vendor::{orchard::ValuePool, pczt::roles::signer::SpendAuthSignature};

        let request_id = vec![0xaa, 0xbb];
        let response = BatchSignResponse::new(vec![
            vec![SpendAuthSignature::from_parts(
                ValuePool::Orchard,
                0,
                [0x11; 64],
            )],
            vec![SpendAuthSignature::from_parts(
                ValuePool::Ironwood,
                3,
                [0x22; 64],
            )],
        ]);
        let response_bytes = response.serialize().unwrap();

        let cbor =
            encode_zcash_batch_sig_result(request_id.clone(), response_bytes.clone()).unwrap();
        let decoded = ZcashBatchSigResult::try_from(cbor).unwrap();

        assert_eq!(decoded.get_request_id(), request_id);
        assert_eq!(decoded.get_data(), response_bytes);
        assert_eq!(
            decoded.get_firmware_version(),
            &KEYSTONE_FW_VERSION.encode()
        );
        assert_eq!(
            BatchSignResponse::parse(decoded.get_data()).unwrap(),
            response
        );
    }

    /// The batch signer fails closed: with no checked batch stored (a null
    /// container) it refuses and produces no signature UR.
    #[cfg(feature = "cypherpunk")]
    #[test]
    fn test_sign_zcash_batch_refuses_without_checked_batch() {
        for unlimited in [false, true] {
            let result = unsafe {
                if unlimited {
                    sign_zcash_batch_tx_cypherpunk_unlimited(
                        core::ptr::null_mut(),
                        core::ptr::null_mut(),
                        0,
                        false,
                        false,
                        core::ptr::null_mut(),
                        0,
                    )
                } else {
                    sign_zcash_batch_tx_cypherpunk(
                        core::ptr::null_mut(),
                        core::ptr::null_mut(),
                        0,
                        false,
                        false,
                        core::ptr::null_mut(),
                        0,
                    )
                }
            };
            assert!(!result.is_null());
            assert!(
                unsafe { (*result).data.is_null() },
                "signing without a checked batch must not produce a signature UR"
            );
            unsafe { Box::from_raw(result).free() };
        }
    }

    #[test]
    fn test_aes256_cbc_encrypt() {
        let mut data = convert_c_char("hello world".to_string());
        let mut seed = hex::decode("5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4").unwrap();
        let key_resp = unsafe { rust_derive_key_from_seed(seed.as_mut_ptr(), 64) };
        let mut key = unsafe { slice::from_raw_parts_mut((*key_resp).data, 32) };
        let mut iv_bytes = [0u8; 16];
        iv_bytes.copy_from_slice(&hex::decode("73e6ca87d5cd5622cdc747367905efe7").unwrap());
        let ct = unsafe {
            rust_aes256_cbc_encrypt(data, key.as_mut_ptr(), 32, iv_bytes.as_mut_ptr(), 16)
        };
        assert!(!ct.is_null());
        let ct_vec = unsafe { (*ct).data };
        let value = unsafe { recover_c_char(ct_vec) };
        // Pure ciphertext only: "hello world" -> 16-byte block -> 32 hex chars, no IV prefix.
        assert_eq!(value.len(), 32);
        assert!(hex::decode(value).is_ok());
    }

    #[test]
    fn test_aes256_ufvk_blob() {
        let mut data = convert_c_char("hello world".to_string());
        let mut seed = hex::decode("5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4").unwrap();
        let key_resp = unsafe { rust_derive_key_from_seed(seed.as_mut_ptr(), 64) };
        let mut key = unsafe { slice::from_raw_parts_mut((*key_resp).data, 32) };
        let mut iv_bytes = [0u8; 16];
        iv_bytes.copy_from_slice(&hex::decode("73e6ca87d5cd5622cdc747367905efe7").unwrap());
        // Blob encrypt packs magic + hex(IV) || hex(ciphertext).
        let blob_resp = unsafe {
            rust_encrypt_ufvk_blob(data, key.as_mut_ptr(), 32, iv_bytes.as_mut_ptr(), 16)
        };
        assert!(!blob_resp.is_null());
        let blob = unsafe { recover_c_char((*blob_resp).data) };
        assert_eq!(blob.len(), 2 + 32 + 32); // magic + IV prefix + one-block ciphertext
        assert!(blob.starts_with("z2"));
        assert!(blob[2..].starts_with("73e6ca87d5cd5622cdc747367905efe7"));

        // Blob decrypt splits magic+IV off and recovers the plaintext.
        let blob_input = convert_c_char(blob);
        let pt_resp = unsafe { rust_decrypt_ufvk_blob(blob_input, key.as_mut_ptr(), 32) };
        assert!(!pt_resp.is_null());
        let pt = unsafe { recover_c_char((*pt_resp).data) };
        assert_eq!(pt, "hello world");
    }

    #[test]
    fn test_aes256_ufvk_blob_v3_round_trip() {
        let data = convert_c_char("hello world".to_string());
        let mut key = [0x42u8; 32];
        let mut iv = [0x24u8; 16];

        let encrypted = unsafe {
            rust_encrypt_ufvk_blob_v3(
                data,
                key.as_mut_ptr(),
                key.len() as u32,
                iv.as_mut_ptr(),
                iv.len() as u32,
            )
        };
        assert!(!encrypted.is_null());
        assert!(!unsafe { (*encrypted).data.is_null() });
        let blob = unsafe { recover_c_char((*encrypted).data) };
        assert!(blob.starts_with("z3"));

        let blob_input = convert_c_char(blob);
        let decrypted =
            unsafe { rust_decrypt_ufvk_blob_v3(blob_input, key.as_mut_ptr(), key.len() as u32) };
        assert!(!decrypted.is_null());
        assert!(!unsafe { (*decrypted).data.is_null() });
        assert_eq!(unsafe { recover_c_char((*decrypted).data) }, "hello world");
    }

    #[test]
    fn test_aes256_ufvk_blob_v3_rejects_wrong_key_and_z2_blob() {
        let data = convert_c_char("hello world".to_string());
        let mut key = [0x42u8; 32];
        let mut wrong_key = [0x43u8; 32];
        let mut iv = [0x24u8; 16];

        let encrypted = unsafe {
            rust_encrypt_ufvk_blob_v3(
                data,
                key.as_mut_ptr(),
                key.len() as u32,
                iv.as_mut_ptr(),
                iv.len() as u32,
            )
        };
        let blob = unsafe { recover_c_char((*encrypted).data) };
        let wrong_key_input = convert_c_char(blob);
        let wrong_key_result = unsafe {
            rust_decrypt_ufvk_blob_v3(
                wrong_key_input,
                wrong_key.as_mut_ptr(),
                wrong_key.len() as u32,
            )
        };
        assert!(!wrong_key_result.is_null());
        assert!(unsafe { (*wrong_key_result).data.is_null() });

        let z2_input = convert_c_char(
            "z22424242424242424242424242424242400112233445566778899aabbccddeeff".to_string(),
        );
        let z2_result =
            unsafe { rust_decrypt_ufvk_blob_v3(z2_input, key.as_mut_ptr(), key.len() as u32) };
        assert!(!z2_result.is_null());
        assert!(unsafe { (*z2_result).data.is_null() });
    }

    #[test]
    fn test_aes256_ufvk_blob_rejects_legacy_or_garbage() {
        let mut seed = hex::decode("5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4").unwrap();
        let key_resp = unsafe { rust_derive_key_from_seed(seed.as_mut_ptr(), 64) };
        let mut key = unsafe { slice::from_raw_parts_mut((*key_resp).data, 32) };

        // Legacy blob: pure hex ciphertext without the magic prefix must be rejected
        // (so the caller regenerates) instead of being misparsed or panicking.
        let legacy = convert_c_char(
            "73e6ca87d5cd5622cdc747367905efe700000000000000000000000000000000".to_string(),
        );
        let r1 = unsafe { rust_decrypt_ufvk_blob(legacy, key.as_mut_ptr(), 32) };
        assert!(!r1.is_null());
        assert!(unsafe { (*r1).data.is_null() });

        // Truncated blob (magic but too short) must be rejected, not panic.
        let truncated = convert_c_char("z273e6ca87d5cd56".to_string());
        let r2 = unsafe { rust_decrypt_ufvk_blob(truncated, key.as_mut_ptr(), 32) };
        assert!(!r2.is_null());
        assert!(unsafe { (*r2).data.is_null() });
    }

    #[test]
    fn test_aes256_cbc_decrypt() {
        let mut seed = hex::decode("5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4").unwrap();
        let mut iv_bytes = [0u8; 16];
        iv_bytes.copy_from_slice(&hex::decode("73e6ca87d5cd5622cdc747367905efe7").unwrap());
        // Encrypt to get pure ciphertext under the seed-derived key.
        let enc_data = convert_c_char("hello world".to_string());
        let key_resp = unsafe { rust_derive_key_from_seed(seed.as_mut_ptr(), 64) };
        let mut key = unsafe { slice::from_raw_parts_mut((*key_resp).data, 32) };
        let ct = unsafe {
            rust_aes256_cbc_encrypt(enc_data, key.as_mut_ptr(), 32, iv_bytes.as_mut_ptr(), 16)
        };
        let ct_hex = unsafe { recover_c_char((*ct).data) };

        // Decrypt back with the same IV.
        let data = convert_c_char(ct_hex);
        let key_resp = unsafe { rust_derive_key_from_seed(seed.as_mut_ptr(), 64) };
        let mut key = unsafe { slice::from_raw_parts_mut((*key_resp).data, 32) };
        let pt = unsafe {
            rust_aes256_cbc_decrypt(data, key.as_mut_ptr(), 32, iv_bytes.as_mut_ptr(), 16)
        };
        assert!(!pt.is_null());
        let ct_vec = unsafe { (*pt).data };
        let value = unsafe { recover_c_char(ct_vec) };
        assert_eq!(value, "hello world");
    }

    #[test]
    fn test_dep_aes256() {
        let mut data = b"hello world";
        let seed = hex::decode("5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4").unwrap();
        // AES key derived from the seed at the dedicated path.
        let key_bytes =
            get_private_key_by_seed(&seed, &"m/44'/1557192335'/0'/3'/0'".to_string()).unwrap();
        let mut iv_bytes = [0u8; 16];
        iv_bytes.copy_from_slice(&hex::decode("73e6ca87d5cd5622cdc747367905efe7").unwrap());
        let iv = GenericArray::from_slice(&iv_bytes);
        let key = GenericArray::from_slice(&key_bytes);

        let encrypter = Aes256CbcEnc::new(key, iv);
        let decrypter = Aes256CbcDec::new(key, iv);

        let ct = encrypter.encrypt_padded_vec_mut::<Pkcs7>(data);
        let pt = decrypter.decrypt_padded_vec_mut::<Pkcs7>(&ct).unwrap();

        assert_eq!(String::from_utf8(pt).unwrap(), "hello world");
    }

    /// A minimal display row; the real content parity is covered by the app-level
    /// tests, so this only exercises the rust_c cache plumbing.
    #[cfg(feature = "cypherpunk")]
    fn sample_parsed_pczt() -> ParsedPczt {
        ParsedPczt::new(
            None,
            None,
            None,
            "1 ZEC".to_string(),
            "0.0001 ZEC".to_string(),
            false,
        )
    }

    /// The batch parse FFI reads the display cache the check stored and returns one
    /// display per cached row without re-deriving anything. The item count is
    /// asserted through the conversion helper (`TransactionParseResult::data` is
    /// private), then the full FFI is driven end-to-end for the no-crash path.
    #[cfg(feature = "cypherpunk")]
    #[test]
    fn test_parse_zcash_batch_reads_display_cache() {
        let items = batch_display_items(
            &BatchDisplayCache::new(
                vec![
                    sample_parsed_pczt(),
                    sample_parsed_pczt(),
                    sample_parsed_pczt(),
                ],
                Vec::new(),
                [0; 32],
                0,
            ),
            false,
        );
        assert_eq!(
            items.len(),
            3,
            "the cache must yield one display per review row"
        );
        for item in &items {
            unsafe { item.free() };
        }

        let cache = BatchDisplayCache::new(
            vec![sample_parsed_pczt(), sample_parsed_pczt()],
            Vec::new(),
            [0; 32],
            0,
        );
        let checked_ptr =
            ZcashCheckedPczt::new_with_display(b"normalized-batch-bytes".to_vec(), cache).c_ptr();
        let result = unsafe {
            parse_zcash_batch_tx_cypherpunk(
                checked_ptr,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                false,
            )
        };
        assert!(
            !result.is_null(),
            "parse must produce a result for a cache-bearing container"
        );
        unsafe {
            Box::from_raw(result).free();
            free_zcash_checked_pczt(checked_ptr);
        }
    }

    /// Freeing a checked container that carries a display cache must free both the
    /// bytes and the cache exactly once (reaching the end without an allocator
    /// abort is the assertion).
    #[cfg(feature = "cypherpunk")]
    #[test]
    fn test_free_cache_bearing_container_is_clean() {
        let cache = BatchDisplayCache::new(
            vec![sample_parsed_pczt(), sample_parsed_pczt()],
            Vec::new(),
            [0; 32],
            0,
        );
        let checked_ptr =
            ZcashCheckedPczt::new_with_display(b"normalized-batch-bytes".to_vec(), cache).c_ptr();
        unsafe { free_zcash_checked_pczt(checked_ptr) };
    }
}

#[cfg(feature = "cypherpunk")]
#[repr(C)]
pub enum ZcashAddressVerification {
    ZcashAddressOwned,
    ZcashAddressNotOwned,
    ZcashAddressInvalid,
    ZcashAddressUnsupported,
    ZcashAddressKeyUnavailable,
    ZcashVaultOwned,
    ZcashVaultNotOwned,
    ZcashVaultUnavailable,
}

#[cfg(feature = "cypherpunk")]
#[no_mangle]
pub unsafe extern "C" fn zcash_address_qr_text(data: PtrUR) -> *const c_char {
    if data.is_null() {
        return core::ptr::null();
    }
    (&*(data as *const cstr_core::CString)).as_ptr()
}

/// Checks a scanned Mainnet address against the account. A Unified Address is checked
/// against `ufvk`. A PQ address, which starts with `tu`, is checked against the vault whose
/// stored key is `vault_key`, which may be null.
#[cfg(feature = "cypherpunk")]
#[no_mangle]
pub unsafe extern "C" fn verify_zcash_address(
    ufvk: PtrString,
    vault_key: PtrString,
    address: PtrString,
) -> ZcashAddressVerification {
    use app_zcash::address_verification::VerificationResult;
    use ZcashAddressVerification::*;
    if ufvk.is_null() {
        return ZcashAddressKeyUnavailable;
    }
    if address.is_null() {
        return ZcashAddressInvalid;
    }
    let (key_ok, key) = crate::common::utils::check_recover_c_char_lossy(ufvk);
    let (address_ok, text) = crate::common::utils::check_recover_c_char_lossy(address);
    if !key_ok {
        return ZcashAddressKeyUnavailable;
    }
    if !address_ok {
        return ZcashAddressInvalid;
    }
    if text
        .get(..2)
        .is_some_and(|head| head.eq_ignore_ascii_case("tu"))
    {
        let vault_key = (!vault_key.is_null())
            .then(|| crate::common::utils::check_recover_c_char_lossy(vault_key))
            .and_then(|(ok, key)| ok.then_some(key));
        return bonsai::verify_vault(vault_key.as_deref(), &text);
    }
    match app_zcash::address_verification::verify(&MainNetwork, &key, &text) {
        VerificationResult::Owned => ZcashAddressOwned,
        VerificationResult::NotOwned => ZcashAddressNotOwned,
        VerificationResult::InvalidAddress => ZcashAddressInvalid,
        VerificationResult::UnsupportedReceiver => ZcashAddressUnsupported,
        VerificationResult::KeyUnavailable => ZcashAddressKeyUnavailable,
    }
}
