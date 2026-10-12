//! C entry points for Zcash transparent (P2SH) multi-sig wallets.
//!
//! The wallet is opaque to C, which only ever holds the pointer and hands it back to the
//! check and parse calls. That keeps `MultiSigWallet`’s ZIP 48 innards — participant keys,
//! thresholds, descriptors — on the Rust side, where they are already validated.

use alloc::{
    boxed::Box,
    string::{String, ToString},
};

use app_zcash::multi_sig::{address, wallet, MultiSigWallet};
use cty::c_char;
use zcash_vendor::{zcash_protocol::consensus::Network, zip32::Scope};

use super::structs::{NetworkType, ZcashCheckedPczt};
use ur_registry::{bytes::Bytes, traits::RegistryItem};

use crate::common::{
    errors::RustCError,
    free::Free,
    structs::SimpleResponse,
    types::{Ptr, PtrBytes, PtrString, PtrUR},
    ur::{UREncodeResult, FRAGMENT_MAX_LENGTH_DEFAULT},
    utils::{convert_c_char, recover_c_char},
};
use crate::{extract_array, extract_ptr_with_type};

/// An imported multi-sig wallet, opaque to C.
pub struct ZcashMultiSigWallet {
    inner: MultiSigWallet,
}

impl ZcashMultiSigWallet {
    pub(crate) fn wallet(&self) -> &MultiSigWallet {
        &self.inner
    }
}

impl Free for ZcashMultiSigWallet {
    unsafe fn free(&self) {}
}

/// Reads a wallet from the BIP 389 multipath descriptor a coordinator exported.
///
/// Returns null when the descriptor is not a wallet for this network; use
/// [`is_zcash_multi_sig_wallet_descriptor`] first if the caller wants to distinguish
/// “not a wallet” from “not imported yet”. The caller owns the result and frees it with
/// [`free_zcash_multi_sig_wallet`].
///
/// Deliberately not a `SimpleResponse`: C has no use for the error beyond “that is not a
/// wallet”, and wrapping it would need a bespoke free function and a second ownership
/// transfer for the pointer inside.
#[no_mangle]
pub unsafe extern "C" fn import_zcash_multi_sig_wallet(
    descriptor: PtrString,
    name: PtrString,
    creator: PtrString,
    network: NetworkType,
) -> *mut ZcashMultiSigWallet {
    let descriptor = recover_c_char(descriptor);
    let name = recover_c_char(name);
    let creator = recover_c_char(creator);
    match wallet::import_wallet_from_descriptor(&Network::from(network), name, creator, &descriptor)
    {
        Ok(inner) => Box::into_raw(Box::new(ZcashMultiSigWallet { inner })),
        Err(_) => core::ptr::null_mut(),
    }
}

/// This device's own participant key, as a BIP 388 `KEY_INFO` expression.
///
/// What a user hands a coordinator so it can build a wallet that includes this device.
/// Takes the seed because ZIP 48 keys live under `m/48'`, outside anything the Zcash UFVK
/// covers.
#[no_mangle]
pub unsafe extern "C" fn zcash_multi_sig_key_info(
    seed: PtrBytes,
    seed_len: u32,
    account: u32,
    network: NetworkType,
) -> *mut SimpleResponse<c_char> {
    let seed = extract_array!(seed, u8, seed_len as usize);
    match app_zcash::multi_sig::key_info_expression(&Network::from(network), seed, account) {
        Ok(text) => SimpleResponse::success(convert_c_char(text)).simple_c_ptr(),
        Err(e) => SimpleResponse::from(e).simple_c_ptr(),
    }
}

/// The same `KEY_INFO` expression as [`zcash_multi_sig_key_info`], as a `ur:bytes`.
///
/// The text alone leaves a coordinator sniffing the QR's contents to work out what it
/// scanned, and a static QR cannot fragment if the expression outgrows one code. Import
/// already travels as `ur:bytes` — a descriptor being plain text — so this makes the two
/// directions symmetric without inventing a registry type, which would mean forking the
/// pinned `ur-registry` crate.
#[no_mangle]
pub unsafe extern "C" fn zcash_multi_sig_key_info_by_ur(
    seed: PtrBytes,
    seed_len: u32,
    account: u32,
    network: NetworkType,
) -> *mut UREncodeResult {
    let seed = extract_array!(seed, u8, seed_len as usize);
    let text =
        match app_zcash::multi_sig::key_info_expression(&Network::from(network), seed, account) {
            Ok(text) => text,
            Err(e) => return UREncodeResult::from(e).c_ptr(),
        };
    match Bytes::new(text.into_bytes()).try_into() {
        Ok(data) => UREncodeResult::encode(
            data,
            Bytes::get_registry_type().get_type(),
            FRAGMENT_MAX_LENGTH_DEFAULT,
        )
        .c_ptr(),
        Err(e) => UREncodeResult::from(e).c_ptr(),
    }
}

/// How many signatures the checked PCZT’s transparent inputs carry, and how many the
/// wallet needs, so the review screen can say where a signing round has got to.
///
/// False when there is no wallet, no checked PCZT, or nothing transparent to count —
/// leave the row off rather than showing zeroes.
#[no_mangle]
pub unsafe extern "C" fn zcash_multi_sig_signature_status(
    checked_pczt: Ptr<ZcashCheckedPczt>,
    wallet: Ptr<ZcashMultiSigWallet>,
    present: *mut u32,
    required: *mut u32,
) -> bool {
    let (Some(checked), Some(wallet)) = (checked_pczt.as_ref(), wallet.as_ref()) else {
        return false;
    };
    if present.is_null() || required.is_null() {
        return false;
    }
    let Some(data) = checked.data.as_ref() else {
        return false;
    };
    let bytes = core::slice::from_raw_parts(data.data, data.size);
    match app_zcash::multi_sig::signature_status(bytes, &wallet.inner) {
        Ok(Some((held, threshold))) => {
            *present = held;
            *required = threshold;
            true
        }
        _ => false,
    }
}

/// The wallet a checked PCZT carries its own ZIP 48 descriptor for, if it carries one.
///
/// Null when the PCZT has no descriptor, which is the ordinary case and means the imported
/// wallets apply as they always have. Also null when the descriptor is unusable; the check
/// has already refused such a PCZT, so a screen reaching here has nothing to show.
///
/// The result is the same opaque wallet an import produces, so every other call here works
/// on it unchanged, and it is freed with [`free_zcash_multi_sig_wallet`].
///
/// The network comes from the checked PCZT rather than from C, so the policy cannot be read
/// against a different network than the check ran on.
#[no_mangle]
pub unsafe extern "C" fn zcash_pczt_embedded_multi_sig_wallet(
    checked_pczt: Ptr<ZcashCheckedPczt>,
) -> *mut ZcashMultiSigWallet {
    let Some(checked) = checked_pczt.as_ref() else {
        return core::ptr::null_mut();
    };
    let Some(data) = checked.data.as_ref() else {
        return core::ptr::null_mut();
    };
    let bytes = core::slice::from_raw_parts(data.data, data.size);
    let Ok(pczt) = zcash_vendor::pczt::Pczt::parse(bytes) else {
        return core::ptr::null_mut();
    };

    match app_zcash::multi_sig::zip48_fields::embedded_wallet(
        &Network::from(checked.network),
        &pczt,
    ) {
        Ok(Some(inner)) => Box::into_raw(Box::new(ZcashMultiSigWallet { inner })),
        _ => core::ptr::null_mut(),
    }
}

/// Reads a wallet from a scanned `ur:bytes` carrying the descriptor.
///
/// The registry `Bytes` type is not exported to C, so the UR pointer comes back here
/// rather than C reaching inside it.
#[no_mangle]
pub unsafe extern "C" fn import_zcash_multi_sig_wallet_by_ur(
    ur: PtrUR,
    network: NetworkType,
) -> *mut ZcashMultiSigWallet {
    let bytes = extract_ptr_with_type!(ur, Bytes);
    let Ok(descriptor) = alloc::string::String::from_utf8(bytes.get_bytes()) else {
        return core::ptr::null_mut();
    };
    match wallet::import_wallet_from_descriptor(
        &Network::from(network),
        String::new(),
        String::new(),
        &descriptor,
    ) {
        Ok(inner) => Box::into_raw(Box::new(ZcashMultiSigWallet { inner })),
        Err(_) => core::ptr::null_mut(),
    }
}

/// Whether a scanned or read file is a Zcash multi-sig wallet descriptor for this network.
///
/// Used to recognize an import without committing to it.
#[no_mangle]
pub unsafe extern "C" fn is_zcash_multi_sig_wallet_descriptor(
    descriptor: PtrString,
    network: NetworkType,
) -> bool {
    let descriptor = recover_c_char(descriptor);
    wallet::is_valid_wallet_descriptor(&Network::from(network), &descriptor)
}

/// The wallet’s own BIP 389 descriptor, for showing or exporting it again.
#[no_mangle]
pub unsafe extern "C" fn zcash_multi_sig_wallet_descriptor(
    wallet: Ptr<ZcashMultiSigWallet>,
    network: NetworkType,
) -> *mut SimpleResponse<c_char> {
    let Some(wallet) = wallet.as_ref() else {
        return SimpleResponse::from(RustCError::InvalidData("no multi-sig wallet".to_string()))
            .simple_c_ptr();
    };
    SimpleResponse::success(convert_c_char(
        wallet.inner.descriptor(&Network::from(network)),
    ))
    .simple_c_ptr()
}

/// One of the wallet’s addresses.
///
/// `change` selects the internal (change) chain rather than the external (receive) one.
#[no_mangle]
pub unsafe extern "C" fn zcash_multi_sig_wallet_address(
    wallet: Ptr<ZcashMultiSigWallet>,
    change: bool,
    index: u32,
    network: NetworkType,
) -> *mut SimpleResponse<c_char> {
    let Some(wallet) = wallet.as_ref() else {
        return SimpleResponse::from(RustCError::InvalidData("no multi-sig wallet".to_string()))
            .simple_c_ptr();
    };
    let scope = if change {
        Scope::Internal
    } else {
        Scope::External
    };
    match address::derive_encoded_address(&Network::from(network), &wallet.inner, scope, index) {
        Ok(text) => SimpleResponse::success(convert_c_char(text)).simple_c_ptr(),
        Err(e) => SimpleResponse::from(e).simple_c_ptr(),
    }
}

/// How many signatures the wallet requires, and of how many participants.
#[no_mangle]
pub unsafe extern "C" fn zcash_multi_sig_wallet_policy(
    wallet: Ptr<ZcashMultiSigWallet>,
    threshold: *mut u8,
    total: *mut u8,
) -> bool {
    let Some(wallet) = wallet.as_ref() else {
        return false;
    };
    if threshold.is_null() || total.is_null() {
        return false;
    }
    *threshold = wallet.inner.threshold();
    *total = wallet.inner.total().min(u8::MAX as usize) as u8;
    true
}

/// Whether the seed holds one of the wallet’s participant keys.
///
/// A wallet the device is not part of could never be signed for, so the import screen
/// asks this before storing one rather than letting the user find out when signing fails.
#[no_mangle]
pub unsafe extern "C" fn zcash_multi_sig_wallet_contains_seed(
    wallet: Ptr<ZcashMultiSigWallet>,
    seed: PtrBytes,
    seed_len: u32,
) -> bool {
    let Some(wallet) = wallet.as_ref() else {
        return false;
    };
    let seed = extract_array!(seed, u8, seed_len as usize);
    wallet.inner.contains_seed(seed).unwrap_or(false)
}

#[no_mangle]
pub unsafe extern "C" fn free_zcash_multi_sig_wallet(wallet: *mut ZcashMultiSigWallet) {
    if !wallet.is_null() {
        drop(Box::from_raw(wallet));
    }
}

/// Borrows the wallet behind a nullable C pointer, for the check and parse entry points.
pub(crate) unsafe fn borrow_wallet<'a>(
    wallet: Ptr<ZcashMultiSigWallet>,
) -> Option<&'a MultiSigWallet> {
    if wallet.is_null() {
        None
    } else {
        Some((*wallet).wallet())
    }
}
