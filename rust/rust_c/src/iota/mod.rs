use crate::common::errors::RustCError;
use crate::common::structs::{ExtendedPublicKey, SimpleResponse};
use crate::common::structs::{TransactionCheckResult, TransactionParseResult};
use crate::common::types::{PtrBytes, PtrString, PtrT, PtrUR};
use crate::common::ur::{UREncodeResult, FRAGMENT_MAX_LENGTH_DEFAULT};
use crate::common::utils::{convert_c_char, recover_c_char};
use crate::extract_ptr_with_type;
use crate::sui::get_public_key;
use crate::{extract_array, extract_array_mut};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use app_sui::errors::SuiError;
use app_sui::types::intent::{IntentMessage, PersonalMessage};
use app_sui::IotaIntent as Intent;
use app_utils::normalize_path;
use cty::c_char;
use hex::FromHex;
use structs::DisplayIotaIntentData;
use structs::DisplayIotaSignMessageHash;
use ur_registry::crypto_key_path::CryptoKeyPath;
use ur_registry::iota::iota_signature::IotaSignature;
use ur_registry::iota::{
    iota_sign_hash_request::IotaSignHashRequest, iota_sign_request::IotaSignRequest,
};
use ur_registry::traits::RegistryItem;
use zeroize::Zeroize;

pub mod structs;

fn extract_personal_message_bytes(intent: &[u8]) -> Result<Vec<u8>, SuiError> {
    if intent.get(..3) != Some(&[3, 0, 0]) {
        return Err(SuiError::InvalidData(
            "Invalid personal message intent".to_string(),
        ));
    }
    bcs::from_bytes::<IntentMessage<PersonalMessage>>(intent)
        .map(|message| message.value.message)
        .map_err(SuiError::from)
}

fn signing_path(paths: &[CryptoKeyPath]) -> Result<String, SuiError> {
    let path = paths
        .first()
        .filter(|path| path.get_depth().is_none_or(|depth| depth == 5))
        .and_then(|path| path.get_path())
        .map(|path| normalize_path(&path))
        .ok_or_else(|| SuiError::InvalidData("Invalid signing path".to_string()))?;
    app_sui::HashSigningChain::Iota.validate_path(&path)?;
    Ok(path)
}

fn verified_address(addresses: Option<Vec<Vec<u8>>>, pubkey: &str) -> Result<String, SuiError> {
    let address = app_iota::address::get_address_from_pubkey(pubkey.to_string())
        .map_err(|e| SuiError::InvalidData(e.to_string()))?;
    if let Some(addresses) = addresses {
        let supplied = addresses
            .first()
            .filter(|address| address.len() == 32)
            .ok_or_else(|| SuiError::InvalidData("Invalid signing address".to_string()))?;
        if hex::encode(supplied) != address[2..] {
            return Err(SuiError::InvalidData(
                "Signing address does not match device key".to_string(),
            ));
        }
    }
    Ok(address)
}

unsafe fn device_pubkey(keys: &[ExtendedPublicKey], path: &str) -> Result<String, SuiError> {
    keys.iter()
        .find(|key| {
            !key.path.is_null()
                && !key.xpub.is_null()
                && normalize_path(&recover_c_char(key.path)) == path
        })
        .map(|key| recover_c_char(key.xpub))
        .ok_or_else(|| {
            SuiError::InvalidData("Missing device key for IOTA signing path".to_string())
        })
}

#[no_mangle]
pub unsafe extern "C" fn iota_get_address_from_pubkey(
    xpub: PtrString,
) -> *mut SimpleResponse<c_char> {
    let xpub = recover_c_char(xpub);
    match app_iota::address::get_address_from_pubkey(xpub) {
        Ok(result) => SimpleResponse::success(convert_c_char(result)).simple_c_ptr(),
        Err(e) => SimpleResponse::from(e).simple_c_ptr(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn iota_parse_intent(
    ptr: PtrUR,
    keys: PtrT<ExtendedPublicKey>,
    keys_len: u32,
) -> PtrT<TransactionParseResult<DisplayIotaIntentData>> {
    let sign_request = extract_ptr_with_type!(ptr, IotaSignRequest);
    let keys = if keys.is_null() || keys_len == 0 {
        &[]
    } else {
        extract_array!(keys, ExtendedPublicKey, keys_len)
    };
    match parse_iota_request(sign_request, keys) {
        Ok(data) => TransactionParseResult::success(data.c_ptr()).c_ptr(),
        Err(e) => TransactionParseResult::from(e).c_ptr(),
    }
}

unsafe fn parse_iota_request(
    sign_request: &IotaSignRequest,
    keys: &[ExtendedPublicKey],
) -> Result<DisplayIotaIntentData, SuiError> {
    let sign_data = sign_request.get_intent_message();
    let path = signing_path(&sign_request.get_derivation_paths())?;
    let address = verified_address(sign_request.get_addresses(), &device_pubkey(keys, &path)?)?;

    if sign_data.first() == Some(&3) {
        let message = extract_personal_message_bytes(&sign_data)?;
        return Ok(DisplayIotaIntentData::personal_message(&message, address));
    }
    Ok(DisplayIotaIntentData::from(verified_transaction(
        &sign_data, &address,
    )?))
}

fn verified_transaction(bytes: &[u8], address: &str) -> Result<Intent, SuiError> {
    let intent = app_sui::parse_iota_intent(bytes)?;
    let Intent::TransactionData(transaction) = &intent else {
        return Err(SuiError::InvalidData(
            "Invalid transaction intent".to_string(),
        ));
    };
    let sender = hex::encode(transaction.value.sender().as_slice());
    if address.strip_prefix("0x") != Some(sender.as_str()) {
        return Err(SuiError::InvalidData(
            "Transaction sender does not match signing path".to_string(),
        ));
    }
    Ok(intent)
}

fn validate_signing_intent(intent: &[u8], address: &str) -> Result<(), SuiError> {
    if intent.first() == Some(&3) {
        extract_personal_message_bytes(intent)?;
    } else {
        verified_transaction(intent, address)?;
    }
    Ok(())
}

#[no_mangle]
pub unsafe extern "C" fn iota_check_request(
    ptr: PtrUR,
    master_fingerprint: PtrBytes,
    length: u32,
    keys: PtrT<ExtendedPublicKey>,
    keys_len: u32,
) -> PtrT<TransactionCheckResult> {
    let Some(request) = (ptr as *const IotaSignRequest).as_ref() else {
        return TransactionCheckResult::from(RustCError::InvalidData(
            "Missing IOTA request".to_string(),
        ))
        .c_ptr();
    };
    let result = check_request_address(
        &request.get_derivation_paths(),
        request.get_addresses(),
        master_fingerprint,
        length,
        keys,
        keys_len,
    )
    .and_then(|address| {
        validate_signing_intent(&request.get_intent_message(), &address)
            .map_err(|e| RustCError::InvalidData(e.to_string()))
    });
    match result {
        Ok(()) => TransactionCheckResult::new(),
        Err(e) => TransactionCheckResult::from(e),
    }
    .c_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn iota_check_sign_hash_request(
    ptr: PtrUR,
    master_fingerprint: PtrBytes,
    length: u32,
    keys: PtrT<ExtendedPublicKey>,
    keys_len: u32,
) -> PtrT<TransactionCheckResult> {
    let Some(request) = (ptr as *const IotaSignHashRequest).as_ref() else {
        return TransactionCheckResult::from(RustCError::InvalidData(
            "Missing IOTA request".to_string(),
        ))
        .c_ptr();
    };
    if let Err(e) = hash_digest(request) {
        return TransactionCheckResult::from(e).c_ptr();
    }
    match check_request_address(
        &request.get_derivation_paths(),
        hash_addresses(request),
        master_fingerprint,
        length,
        keys,
        keys_len,
    ) {
        Ok(_) => TransactionCheckResult::new(),
        Err(e) => TransactionCheckResult::from(e),
    }
    .c_ptr()
}

unsafe fn check_request_address(
    paths: &[CryptoKeyPath],
    addresses: Option<Vec<Vec<u8>>>,
    master_fingerprint: PtrBytes,
    length: u32,
    keys: PtrT<ExtendedPublicKey>,
    keys_len: u32,
) -> Result<String, RustCError> {
    if master_fingerprint.is_null() || length != 4 {
        return Err(RustCError::InvalidMasterFingerprint);
    }
    let path = paths.first().ok_or(RustCError::InvalidHDPath)?;
    if path
        .get_source_fingerprint()
        .as_ref()
        .map(|fp| fp.as_slice())
        != Some(extract_array!(master_fingerprint, u8, 4))
    {
        return Err(RustCError::MasterFingerprintMismatch);
    }
    let path = signing_path(paths).map_err(|_| RustCError::InvalidHDPath)?;
    device_signing_address(addresses, &path, keys, keys_len)
        .map_err(|e| RustCError::InvalidData(e.to_string()))
}

unsafe fn device_signing_address(
    addresses: Option<Vec<Vec<u8>>>,
    path: &str,
    keys: PtrT<ExtendedPublicKey>,
    keys_len: u32,
) -> Result<String, SuiError> {
    let keys = if keys.is_null() || keys_len == 0 {
        &[]
    } else {
        extract_array!(keys, ExtendedPublicKey, keys_len)
    };
    verified_address(addresses, &device_pubkey(keys, path)?)
}

#[no_mangle]
pub unsafe extern "C" fn iota_parse_sign_message_hash(
    ptr: PtrUR,
    keys: PtrT<ExtendedPublicKey>,
    keys_len: u32,
) -> PtrT<TransactionParseResult<DisplayIotaSignMessageHash>> {
    let sign_hash_request = extract_ptr_with_type!(ptr, IotaSignHashRequest);
    let digest = match hash_digest(sign_hash_request) {
        Ok(digest) => digest,
        Err(e) => return TransactionParseResult::from(e).c_ptr(),
    };
    let Ok(path) = signing_path(&sign_hash_request.get_derivation_paths()) else {
        return TransactionParseResult::from(RustCError::InvalidHDPath).c_ptr();
    };

    let address =
        match device_signing_address(hash_addresses(sign_hash_request), &path, keys, keys_len) {
            Ok(address) => address,
            Err(e) => return TransactionParseResult::from(e).c_ptr(),
        };

    TransactionParseResult::success(
        DisplayIotaSignMessageHash::new("IOTA".to_string(), path, hex::encode(digest), address)
            .c_ptr(),
    )
    .c_ptr()
}

fn hash_digest(request: &IotaSignHashRequest) -> Result<[u8; 32], RustCError> {
    <[u8; 32]>::from_hex(request.get_message_hash())
        .map_err(|_| RustCError::InvalidData("Expected a 32-byte hexadecimal digest".to_string()))
}

fn hash_addresses(request: &IotaSignHashRequest) -> Option<Vec<Vec<u8>>> {
    request
        .get_addresses()
        .filter(|addresses| !addresses.is_empty())
}

fn iota_sign_internal<F>(
    seed: &mut [u8],
    paths: &[CryptoKeyPath],
    addresses: Option<Vec<Vec<u8>>>,
    sign_fn: F,
) -> Result<([u8; 64], Vec<u8>), UREncodeResult>
where
    F: FnOnce(&[u8], &String, &str) -> Result<[u8; 64], SuiError>,
{
    let path = signing_path(paths).map_err(|_| {
        seed.zeroize();
        UREncodeResult::from(RustCError::InvalidHDPath)
    })?;
    let sign = || -> Result<_, SuiError> {
        let pub_key = get_public_key(seed, &path)?;
        let address = verified_address(addresses, &hex::encode(&pub_key))?;
        let signature = sign_fn(seed, &path, &address)?;
        Ok((signature, pub_key))
    };
    sign().map_err(|e| {
        seed.zeroize();
        UREncodeResult::from(e)
    })
}

unsafe fn build_iota_signature_result(
    seed: &mut [u8],
    request_id: Option<Vec<u8>>,
    signature: [u8; 64],
    pub_key: Vec<u8>,
) -> PtrT<UREncodeResult> {
    let sig = IotaSignature::new(request_id, signature.to_vec(), Some(pub_key));

    let sig_data: Vec<u8> = match sig.try_into() {
        Ok(v) => v,
        Err(e) => {
            seed.zeroize();
            return UREncodeResult::from(e).c_ptr();
        }
    };

    seed.zeroize();

    UREncodeResult::encode(
        sig_data,
        IotaSignature::get_registry_type().get_type(),
        FRAGMENT_MAX_LENGTH_DEFAULT,
    )
    .c_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn iota_sign_hash(
    ptr: PtrUR,
    seed: PtrBytes,
    seed_len: u32,
    review: *const DisplayIotaSignMessageHash,
) -> PtrT<UREncodeResult> {
    let seed = extract_array_mut!(seed, u8, seed_len as usize);
    let sign_request = extract_ptr_with_type!(ptr, IotaSignHashRequest);

    let digest = match hash_digest(sign_request) {
        Ok(digest) => digest,
        Err(e) => {
            seed.zeroize();
            return UREncodeResult::from(e).c_ptr();
        }
    };
    let Some(review) = review.as_ref() else {
        seed.zeroize();
        return UREncodeResult::from(RustCError::InvalidData(
            "Missing IOTA hash review".to_string(),
        ))
        .c_ptr();
    };

    let (signature, pub_key) = match iota_sign_internal(
        seed,
        &sign_request.get_derivation_paths(),
        hash_addresses(sign_request),
        |seed, path, address| {
            if review.path.is_null()
                || review.from_address.is_null()
                || review.message.is_null()
                || *path != recover_c_char(review.path)
                || address != recover_c_char(review.from_address)
                || hex::encode(digest) != recover_c_char(review.message)
            {
                return Err(SuiError::InvalidData(
                    "IOTA signing request differs from review".to_string(),
                ));
            }
            app_sui::HashSigningChain::Iota.sign_digest(seed, path, &digest)
        },
    ) {
        Ok(result) => result,
        Err(err) => return err.c_ptr(),
    };

    build_iota_signature_result(seed, sign_request.get_request_id(), signature, pub_key)
}

#[no_mangle]
pub unsafe extern "C" fn iota_sign_intent(
    ptr: PtrUR,
    seed: PtrBytes,
    seed_len: u32,
) -> PtrT<UREncodeResult> {
    let seed = extract_array_mut!(seed, u8, seed_len as usize);
    let sign_request = extract_ptr_with_type!(ptr, IotaSignRequest);

    let sign_data = sign_request.get_intent_message();

    let (signature, pub_key) = match iota_sign_internal(
        seed,
        &sign_request.get_derivation_paths(),
        sign_request.get_addresses(),
        |s, p, address| {
            validate_signing_intent(&sign_data, address)?;
            app_sui::sign_intent(s, p, &sign_data)
        },
    ) {
        Ok(result) => result,
        Err(err) => return err.c_ptr(),
    };

    build_iota_signature_result(seed, sign_request.get_request_id(), signature, pub_key)
}
