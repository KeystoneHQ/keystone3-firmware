use alloc::string::{String, ToString};
use alloc::vec::Vec;
use alloc::{format, slice};

use app_ethereum::batch_tx_rules::rule_swap;
use app_ethereum::erc20::{parse_erc20_approval, parse_erc20_transfer};
use app_ethereum::errors::EthereumError;
use app_ethereum::{
    parse_fee_market_tx, parse_legacy_tx, parse_personal_message, parse_typed_data_message,
};

use keystore::algorithms::secp256k1::derive_public_key;
use ur_registry::ethereum::eth_batch_sign_requests::EthBatchSignRequest;
use ur_registry::ethereum::eth_batch_signature::EthBatchSignature;
use ur_registry::ethereum::eth_sign_request::EthSignRequest;
use ur_registry::ethereum::eth_signature::EthSignature;
use ur_registry::traits::RegistryItem;

use crate::common::errors::RustCError;
use crate::common::structs::{Response, TransactionCheckResult, TransactionParseResult};
use crate::common::types::{PtrBytes, PtrString, PtrT, PtrUR};
use crate::common::ur::{UREncodeResult, FRAGMENT_MAX_LENGTH_DEFAULT, FRAGMENT_UNLIMITED_LENGTH};
use crate::common::utils::{convert_c_char, recover_c_char};
use crate::common::KEYSTONE;
use crate::{extract_array, extract_array_mut, extract_ptr_with_type};
use structs::{
    DisplayETH, DisplayETHBatchTx, DisplayETHPersonalMessage, DisplayETHTypedData,
    EthParsedErc20Approval, EthParsedErc20Transaction, TransactionType,
};
use zeroize::Zeroize;

mod abi;
pub mod address;
pub mod structs;
pub(crate) mod util;

#[cfg(all(not(test), not(feature = "simulator")))]
unsafe extern "C" {
    fn MpuSandboxValidateEip712Json(
        input: *const u8,
        input_length: usize,
        validation_status: *mut u32,
    ) -> bool;
}

fn validate_eip712_json_in_sandbox(input: &[u8]) -> Result<(), EthereumError> {
    #[cfg(all(not(test), not(feature = "simulator")))]
    let status = {
        let mut status = sandbox_parser::ValidationStatus::InvalidInput as u32;
        let available =
            unsafe { MpuSandboxValidateEip712Json(input.as_ptr(), input.len(), &mut status) };
        if !available {
            return Err(EthereumError::InvalidTypedData(
                "sandbox JSON validation unavailable".to_string(),
                String::new(),
            ));
        }
        status
    };

    #[cfg(any(test, feature = "simulator"))]
    let status = {
        let mut input = input.to_vec();
        sandbox_parser::validate_eip712_json(&mut input) as u32
    };

    if status == sandbox_parser::ValidationStatus::Ok as u32 {
        Ok(())
    } else {
        Err(EthereumError::InvalidTypedData(
            format!("sandbox rejected EIP-712 JSON with status {status}"),
            String::new(),
        ))
    }
}

#[no_mangle]
pub unsafe extern "C" fn eth_check(
    ptr: PtrUR,
    master_fingerprint: PtrBytes,
    length: u32,
) -> PtrT<TransactionCheckResult> {
    if length != 4 {
        return TransactionCheckResult::from(RustCError::InvalidMasterFingerprint).c_ptr();
    }
    let eth_sign_request = extract_ptr_with_type!(ptr, EthSignRequest);
    let mfp = extract_array!(master_fingerprint, u8, 4);
    let mfp: [u8; 4] = match mfp.try_into() {
        Ok(mfp) => mfp,
        Err(_) => {
            return TransactionCheckResult::from(RustCError::InvalidMasterFingerprint).c_ptr();
        }
    };
    let derivation_path: ur_registry::crypto_key_path::CryptoKeyPath =
        eth_sign_request.get_derivation_path();
    let ur_mfp: [u8; 4] = match derivation_path
        .get_source_fingerprint()
        .ok_or(RustCError::InvalidMasterFingerprint)
    {
        Ok(ur_mfp) => ur_mfp,
        Err(e) => {
            return TransactionCheckResult::from(e).c_ptr();
        }
    };
    if ur_mfp != mfp {
        return TransactionCheckResult::from(RustCError::MasterFingerprintMismatch).c_ptr();
    }
    if matches!(
        TransactionType::from(eth_sign_request.get_data_type()),
        TransactionType::TypedData
    ) {
        let input = eth_sign_request.get_sign_data();
        if let Err(e) = validate_eip712_json_in_sandbox(&input)
            .and_then(|_| app_ethereum::validate_typed_data_message(&input))
        {
            return TransactionCheckResult::from(e).c_ptr();
        }
    }
    TransactionCheckResult::new().c_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn eth_get_root_path(ptr: PtrUR) -> PtrString {
    let eth_sign_request = extract_ptr_with_type!(ptr, EthSignRequest);
    let derivation_path: ur_registry::crypto_key_path::CryptoKeyPath =
        eth_sign_request.get_derivation_path();
    if let Some(path) = derivation_path.get_path() {
        if let Some(root_path) = parse_eth_root_path(path) {
            return convert_c_char(root_path);
        }
    }
    convert_c_char("".to_string())
}

fn parse_eth_root_path(path: String) -> Option<String> {
    let root_path = "44'/60'/";
    match path.strip_prefix(root_path) {
        Some(path) => {
            if let Some(index) = path.find('/') {
                let sub_path = &path[..index];
                Some(format!("{root_path}{sub_path}"))
            } else {
                None
            }
        }
        None => None,
    }
}

fn parse_eth_sub_path(path: String) -> Option<String> {
    let root_path = "44'/60'/";
    match path.strip_prefix(root_path) {
        Some(path) => path.find('/').map(|index| path[index + 1..].to_string()),
        None => None,
    }
}

fn try_get_eth_public_key(
    xpub: String,
    eth_sign_request: &EthSignRequest,
) -> Result<bitcoin::secp256k1::PublicKey, RustCError> {
    match eth_sign_request.get_derivation_path().get_path() {
        None => Err(RustCError::InvalidHDPath),
        Some(path) => {
            if let Some(sub_path) = parse_eth_sub_path(path.clone()) {
                derive_public_key(&xpub, &format!("m/{sub_path}")).map_err(|_e| {
                    RustCError::UnexpectedError("unable to derive pubkey".to_string())
                })
            } else {
                Err(RustCError::InvalidHDPath)
            }
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn eth_parse(
    ptr: PtrUR,
    xpub: PtrString,
) -> PtrT<TransactionParseResult<DisplayETH>> {
    let crypto_eth = extract_ptr_with_type!(ptr, EthSignRequest);
    let unsigned_data = crypto_eth.get_sign_data();
    let xpub = recover_c_char(xpub);
    let pubkey = try_get_eth_public_key(xpub, crypto_eth).ok();
    let transaction_type = TransactionType::from(crypto_eth.get_data_type());
    match transaction_type {
        TransactionType::Legacy => {
            let tx = parse_legacy_tx(&unsigned_data, pubkey);
            match tx {
                Ok(t) => TransactionParseResult::success(DisplayETH::from(t).c_ptr()).c_ptr(),
                Err(e) => TransactionParseResult::from(e).c_ptr(),
            }
        }
        TransactionType::TypedTransaction => {
            match unsigned_data.first() {
                Some(0x02) => {
                    //remove envelop
                    let payload = &unsigned_data[1..];
                    let tx = parse_fee_market_tx(payload, pubkey);
                    match tx {
                        Ok(t) => {
                            TransactionParseResult::success(DisplayETH::from(t).c_ptr()).c_ptr()
                        }
                        Err(e) => TransactionParseResult::from(e).c_ptr(),
                    }
                }
                Some(x) => TransactionParseResult::from(RustCError::UnsupportedTransaction(
                    format!("ethereum tx type:{x}"),
                ))
                .c_ptr(),
                None => TransactionParseResult::from(EthereumError::InvalidTransaction).c_ptr(),
            }
        }
        _ => TransactionParseResult::from(RustCError::UnsupportedTransaction(
            "PersonalMessage or TypedData".to_string(),
        ))
        .c_ptr(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn eth_parse_personal_message(
    ptr: PtrUR,
    xpub: PtrString,
) -> PtrT<TransactionParseResult<DisplayETHPersonalMessage>> {
    let crypto_eth = extract_ptr_with_type!(ptr, EthSignRequest);
    let xpub = recover_c_char(xpub);
    let pubkey = try_get_eth_public_key(xpub, crypto_eth).ok();
    let transaction_type = TransactionType::from(crypto_eth.get_data_type());

    match transaction_type {
        TransactionType::PersonalMessage => {
            match parse_personal_message(&crypto_eth.get_sign_data(), pubkey) {
                Ok(tx) => {
                    TransactionParseResult::success(DisplayETHPersonalMessage::from(tx).c_ptr())
                        .c_ptr()
                }
                Err(e) => TransactionParseResult::from(e).c_ptr(),
            }
        }
        _ => TransactionParseResult::from(RustCError::UnsupportedTransaction(
            "Legacy or TypedTransaction or TypedData".to_string(),
        ))
        .c_ptr(),
    }
}

unsafe fn eth_check_batch_tx(
    ptr: PtrUR,
    master_fingerprint: PtrBytes,
    length: u32,
) -> Result<(), RustCError> {
    if length != 4 {
        return Err(RustCError::InvalidMasterFingerprint);
    }
    let batch_transaction = extract_ptr_with_type!(ptr, EthBatchSignRequest);
    let mfp = extract_array!(master_fingerprint, u8, 4);
    let mfp: [u8; 4] = match mfp.try_into() {
        Ok(mfp) => mfp,
        Err(_) => {
            return Err(RustCError::InvalidMasterFingerprint);
        }
    };
    for request in batch_transaction.get_requests() {
        let derivation_path: ur_registry::crypto_key_path::CryptoKeyPath =
            request.get_derivation_path();
        let ur_mfp: [u8; 4] = match derivation_path
            .get_source_fingerprint()
            .ok_or(RustCError::InvalidMasterFingerprint)
        {
            Ok(ur_mfp) => ur_mfp,
            Err(e) => {
                return Err(e);
            }
        };
        if ur_mfp != mfp {
            return Err(RustCError::MasterFingerprintMismatch);
        }
    }

    let mut path = None;
    for request in batch_transaction.get_requests() {
        let derivation_path: ur_registry::crypto_key_path::CryptoKeyPath =
            request.get_derivation_path();
        if let Some(p) = derivation_path.get_path() {
            if let Some(last_path) = path.clone() {
                if last_path != p {
                    return Err(RustCError::InvalidHDPath);
                }
            } else {
                path = Some(p);
            }
        }
    }

    if let Some(p) = path {
        Ok(())
    } else {
        Err(RustCError::InvalidHDPath)
    }
}

#[no_mangle]
pub unsafe extern "C" fn eth_check_then_parse_batch_tx(
    ptr: PtrUR,
    master_fingerprint: PtrBytes,
    mfp_length: u32,
    xpub: PtrString,
) -> PtrT<TransactionParseResult<DisplayETHBatchTx>> {
    let batch_transaction = extract_ptr_with_type!(ptr, EthBatchSignRequest);

    if let Err(e) = eth_check_batch_tx(ptr, master_fingerprint, mfp_length) {
        return TransactionParseResult::from(e).c_ptr();
    }

    let xpub = recover_c_char(xpub);

    let requests = batch_transaction.get_requests();
    let mut result = Vec::new();
    for request in requests {
        let request_type = request.get_data_type();
        let pubkey = match try_get_eth_public_key(xpub.clone(), request) {
            Ok(key) => Some(key),
            Err(e) => return TransactionParseResult::from(e).c_ptr(),
        };
        let transaction_type = TransactionType::from(request_type);
        match transaction_type {
            TransactionType::Legacy => {
                let tx = parse_legacy_tx(&request.get_sign_data(), pubkey);
                match tx {
                    Ok(t) => {
                        result.push(t);
                    }
                    Err(e) => return TransactionParseResult::from(e).c_ptr(),
                }
            }
            TransactionType::TypedTransaction => {
                match request.get_sign_data().first() {
                    Some(0x02) => {
                        //remove envelop
                        let payload = &request.get_sign_data()[1..];
                        let tx = parse_fee_market_tx(payload, pubkey);
                        match tx {
                            Ok(t) => result.push(t),
                            Err(e) => return TransactionParseResult::from(e).c_ptr(),
                        }
                    }
                    Some(x) => {
                        return TransactionParseResult::from(RustCError::UnsupportedTransaction(
                            format!("ethereum tx type:{x}"),
                        ))
                        .c_ptr()
                    }
                    None => {
                        return TransactionParseResult::from(EthereumError::InvalidTransaction)
                            .c_ptr()
                    }
                }
            }
            _ => {
                return TransactionParseResult::from(RustCError::UnsupportedTransaction(
                    "Batch signing Message".to_string(),
                ))
                .c_ptr()
            }
        }
    }

    match rule_swap(result.clone()) {
        Ok(_) => {
            let display_result = result
                .iter()
                .map(|t| DisplayETH::from(t.clone()))
                .collect::<Vec<DisplayETH>>();
            let display_eth_batch_tx = DisplayETHBatchTx::from(display_result);
            TransactionParseResult::success(display_eth_batch_tx.c_ptr()).c_ptr()
        }
        Err(e) => TransactionParseResult::from(e).c_ptr(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn eth_sign_batch_tx(
    ptr: PtrUR,
    seed: PtrBytes,
    seed_len: u32,
) -> PtrT<UREncodeResult> {
    let batch_transaction = extract_ptr_with_type!(ptr, EthBatchSignRequest);
    let mut seed = extract_array_mut!(seed, u8, seed_len as usize);
    let mut result = Vec::new();
    for request in batch_transaction.get_requests() {
        let mut path = match request.get_derivation_path().get_path() {
            Some(v) => v,
            None => return UREncodeResult::from(EthereumError::InvalidTransaction).c_ptr(),
        };
        if !path.starts_with("m/") {
            path = format!("m/{path}");
        }

        let sign_data = request.get_sign_data();
        let signature = match TransactionType::from(request.get_data_type()) {
            TransactionType::Legacy => app_ethereum::sign_legacy_tx(&sign_data, seed, &path),
            TransactionType::TypedTransaction => match sign_data.first() {
                Some(0x02) => app_ethereum::sign_fee_market_tx(&sign_data, seed, &path),
                Some(x) => {
                    return UREncodeResult::from(RustCError::UnsupportedTransaction(format!(
                        "ethereum tx type: {x}"
                    )))
                    .c_ptr();
                }
                None => {
                    return UREncodeResult::from(EthereumError::InvalidTransaction).c_ptr();
                }
            },
            _ => {
                return UREncodeResult::from(RustCError::UnsupportedTransaction(
                    "Batch signing Message".to_string(),
                ))
                .c_ptr()
            }
        };

        match signature {
            Err(e) => return UREncodeResult::from(e).c_ptr(),
            Ok(sig) => {
                let eth_signature = EthSignature::new(
                    request.get_request_id(),
                    sig.serialize(),
                    Some(KEYSTONE.to_string()),
                );
                result.push(eth_signature)
            }
        }
    }
    seed.zeroize();

    let ret = EthBatchSignature::new(result);

    match ret.try_into() {
        Err(e) => UREncodeResult::from(e).c_ptr(),
        Ok(v) => {
            let encode_result = UREncodeResult::encode(
                v,
                EthBatchSignature::get_registry_type().get_type(),
                FRAGMENT_MAX_LENGTH_DEFAULT,
            );
            encode_result.c_ptr()
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn eth_parse_typed_data(
    ptr: PtrUR,
    xpub: PtrString,
) -> PtrT<TransactionParseResult<DisplayETHTypedData>> {
    let crypto_eth = extract_ptr_with_type!(ptr, EthSignRequest);
    let xpub = recover_c_char(xpub);
    let pubkey = try_get_eth_public_key(xpub, crypto_eth).ok();
    let transaction_type = TransactionType::from(crypto_eth.get_data_type());

    match transaction_type {
        TransactionType::TypedData => {
            let sign_data = crypto_eth.get_sign_data();
            let tx = validate_eip712_json_in_sandbox(&sign_data)
                .and_then(|_| parse_typed_data_message(&sign_data, pubkey));
            match tx {
                Ok(t) => match DisplayETHTypedData::try_from(t) {
                    Ok(display) => TransactionParseResult::success(display.c_ptr()).c_ptr(),
                    Err(error) => TransactionParseResult::from(error).c_ptr(),
                },
                Err(e) => TransactionParseResult::from(e).c_ptr(),
            }
        }
        _ => TransactionParseResult::from(RustCError::UnsupportedTransaction(
            "Legacy or TypedTransaction or PersonalMessage".to_string(),
        ))
        .c_ptr(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn eth_sign_tx_dynamic(
    ptr: PtrUR,
    seed: PtrBytes,
    seed_len: u32,
    fragment_length: usize,
) -> PtrT<UREncodeResult> {
    let crypto_eth = extract_ptr_with_type!(ptr, EthSignRequest);
    let mut seed = extract_array_mut!(seed, u8, seed_len as usize);
    let mut path = match crypto_eth.get_derivation_path().get_path() {
        Some(v) => v,
        None => return UREncodeResult::from(EthereumError::InvalidTransaction).c_ptr(),
    };
    if !path.starts_with("m/") {
        path = format!("m/{path}");
    }

    let sign_data = crypto_eth.get_sign_data();
    let signature = match TransactionType::from(crypto_eth.get_data_type()) {
        TransactionType::Legacy => app_ethereum::sign_legacy_tx(&sign_data, seed, &path),
        TransactionType::TypedTransaction => match sign_data.first() {
            Some(0x02) => app_ethereum::sign_fee_market_tx(&sign_data, seed, &path),
            Some(x) => {
                return UREncodeResult::from(RustCError::UnsupportedTransaction(format!(
                    "ethereum tx type: {x}"
                )))
                .c_ptr();
            }
            None => {
                return UREncodeResult::from(EthereumError::InvalidTransaction).c_ptr();
            }
        },
        TransactionType::PersonalMessage => {
            app_ethereum::sign_personal_message(&sign_data, seed, &path)
        }
        TransactionType::TypedData => validate_eip712_json_in_sandbox(&sign_data)
            .and_then(|_| app_ethereum::sign_typed_data_message(&sign_data, seed, &path)),
    };
    seed.zeroize();
    match signature {
        Err(e) => UREncodeResult::from(e).c_ptr(),
        Ok(sig) => {
            let eth_signature = EthSignature::new(
                crypto_eth.get_request_id(),
                sig.serialize(),
                Some(KEYSTONE.to_string()),
            );
            match eth_signature.try_into() {
                Err(e) => UREncodeResult::from(e).c_ptr(),
                Ok(v) => UREncodeResult::encode(
                    v,
                    EthSignature::get_registry_type().get_type(),
                    fragment_length,
                )
                .c_ptr(),
            }
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn eth_sign_tx(
    ptr: PtrUR,
    seed: PtrBytes,
    seed_len: u32,
) -> PtrT<UREncodeResult> {
    eth_sign_tx_dynamic(ptr, seed, seed_len, FRAGMENT_MAX_LENGTH_DEFAULT)
}

// _unlimited
#[no_mangle]
pub unsafe extern "C" fn eth_sign_tx_unlimited(
    ptr: PtrUR,
    seed: PtrBytes,
    seed_len: u32,
) -> PtrT<UREncodeResult> {
    eth_sign_tx_dynamic(ptr, seed, seed_len, FRAGMENT_UNLIMITED_LENGTH)
}

#[no_mangle]
pub unsafe extern "C" fn eth_parse_erc20(
    input: PtrString,
    decimal: u32,
) -> PtrT<TransactionParseResult<EthParsedErc20Transaction>> {
    let input = recover_c_char(input);
    // just support transfer now
    let tx = parse_erc20_transfer(&input, decimal);
    match tx {
        Ok(t) => {
            TransactionParseResult::success(EthParsedErc20Transaction::from(t).c_ptr()).c_ptr()
        }
        Err(_) => TransactionParseResult::from(EthereumError::DecodeContractDataError(
            String::from("invalid input data"),
        ))
        .c_ptr(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn eth_parse_erc20_approval(
    input: PtrString,
    decimal: u32,
) -> PtrT<Response<EthParsedErc20Approval>> {
    let input = recover_c_char(input);
    let tx = parse_erc20_approval(&input, decimal);
    match tx {
        Ok(t) => Response::success(EthParsedErc20Approval::from(t)),
        Err(_) => Response::from(EthereumError::DecodeContractDataError(String::from(
            "invalid input data",
        ))),
    }
    .c_ptr()
}
