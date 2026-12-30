pub mod structs;
use crate::{
    common::{
        errors::RustCError,
        structs::{SimpleResponse, TransactionCheckResult, TransactionParseResult},
        types::{PtrBytes, PtrString, PtrT, PtrUR},
        ur::{UREncodeResult, FRAGMENT_MAX_LENGTH_DEFAULT},
        utils::recover_c_char,
    },
    extract_array_mut,
};
use alloc::string::{String, ToString};
use app_ton::{errors::TonError, structs::TonProof};
use sha2::{Digest, Sha256};

use crate::{extract_ptr_with_type, impl_c_ptr};
use cty::c_char;
use keystore::algorithms::ed25519;
use rust_tools::convert_c_char;
use structs::{DisplayTonProof, DisplayTonTransaction};
use {
    hex,
    ur_registry::{
        ton::{
            ton_sign_request::{DataType, TonSignRequest},
            ton_signature::TonSignature,
        },
        traits::RegistryItem,
    },
};

use zeroize::{Zeroize, Zeroizing};

#[repr(C)]
pub struct DisplayTon {
    text: PtrString,
}

impl_c_ptr!(DisplayTon);

const TON_ACCOUNT_PATH: &str = "44'/607'/0'";

fn check_path(request: &TonSignRequest, fingerprint: &[u8; 4]) -> Result<(), RustCError> {
    if let Some(path) = request.get_derivation_path() {
        if path.get_path().as_deref() != Some(TON_ACCOUNT_PATH)
            || path.get_depth().is_some_and(|depth| depth != 3)
        {
            return Err(RustCError::InvalidHDPath);
        }
        if path
            .get_source_fingerprint()
            .is_some_and(|source| source != *fingerprint)
        {
            return Err(RustCError::MasterFingerprintMismatch);
        }
    }
    Ok(())
}

fn verified_address(request: &TonSignRequest, public_key: [u8; 32]) -> Result<String, RustCError> {
    app_ton::ton_verified_address(public_key.to_vec(), &request.get_address())
        .ok_or(RustCError::MasterFingerprintMismatch)
}

unsafe fn review_account(
    request: &TonSignRequest,
    public_key: PtrString,
    fingerprint: *const [u8; 4],
) -> Result<String, RustCError> {
    check_path(
        request,
        fingerprint
            .as_ref()
            .ok_or(RustCError::InvalidMasterFingerprint)?,
    )?;
    if public_key.is_null() {
        return Err(RustCError::InvalidXPub);
    }
    let mut key = [0; 32];
    hex::decode_to_slice(recover_c_char(public_key), &mut key)
        .map_err(|_| RustCError::InvalidXPub)?;
    verified_address(request, key)
}

fn account_proof(serial: &[u8], account: &str) -> Result<TonProof, TonError> {
    let proof = app_ton::transaction::parse_proof(serial)?;
    if proof.address != account {
        return Err(TonError::InvalidProof(
            "proof address does not match signing account".into(),
        ));
    }
    Ok(proof)
}

#[no_mangle]
pub unsafe extern "C" fn ton_parse_transaction(
    ptr: PtrUR,
    public_key: PtrString,
    fingerprint: *const [u8; 4],
) -> PtrT<TransactionParseResult<DisplayTonTransaction>> {
    let tx = extract_ptr_with_type!(ptr, TonSignRequest);
    let from = match review_account(tx, public_key, fingerprint) {
        Ok(from) => from,
        Err(e) => return TransactionParseResult::from(e).c_ptr(),
    };
    match app_ton::transaction::parse_transaction(&tx.get_sign_data()) {
        Ok(tx) => {
            TransactionParseResult::success(DisplayTonTransaction::new(tx, from).c_ptr()).c_ptr()
        }
        Err(e) => TransactionParseResult::from(e).c_ptr(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn ton_parse_proof(
    ptr: PtrUR,
    public_key: PtrString,
    fingerprint: *const [u8; 4],
) -> PtrT<TransactionParseResult<DisplayTonProof>> {
    let tx = extract_ptr_with_type!(ptr, TonSignRequest);
    let account = match review_account(tx, public_key, fingerprint) {
        Ok(account) => account,
        Err(e) => return TransactionParseResult::from(e).c_ptr(),
    };
    let serial = tx.get_sign_data();
    match account_proof(&serial, &account) {
        Ok(proof) => TransactionParseResult::success(
            DisplayTonProof::new(&proof, Sha256::digest(&serial).into()).c_ptr(),
        )
        .c_ptr(),
        Err(e) => TransactionParseResult::from(e).c_ptr(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn ton_check_transaction(
    ptr: PtrUR,
    public_key: PtrString,
    fingerprint: *const [u8; 4],
) -> PtrT<TransactionCheckResult> {
    let tx = extract_ptr_with_type!(ptr, TonSignRequest);
    let account = match review_account(tx, public_key, fingerprint) {
        Ok(account) => account,
        Err(e) => return TransactionCheckResult::from(e).c_ptr(),
    };
    let serial = tx.get_sign_data();
    let result = match tx.get_data_type() {
        DataType::Transaction => app_ton::transaction::buffer_to_sign(&serial).map(|_| ()),
        DataType::SignProof => account_proof(&serial, &account).map(|_| ()),
    };
    match result {
        Ok(()) => TransactionCheckResult::new().c_ptr(),
        Err(e) => TransactionCheckResult::from(e).c_ptr(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn ton_not_supported_error() -> PtrT<TransactionCheckResult> {
    TransactionCheckResult::from(RustCError::UnsupportedTransaction(
        "ton transaction".to_string(),
    ))
    .c_ptr()
}

fn sign_reviewed(
    tx: &TonSignRequest,
    seed: &[u8],
    kind: DataType,
    address: &str,
    reviewed_hash: &[u8; 32],
) -> Result<[u8; 64], RustCError> {
    if tx.get_data_type() != kind {
        return Err(RustCError::InvalidData(
            "TON request type changed after review".into(),
        ));
    }
    let fingerprint = keystore::algorithms::secp256k1::get_master_fingerprint_by_seed(seed)
        .map_err(|_| RustCError::InvalidMasterFingerprint)?;
    check_path(tx, &fingerprint.to_bytes())?;
    let sk = Zeroizing::new(
        ed25519::slip10_ed25519::get_private_key_by_seed(seed, &TON_ACCOUNT_PATH.to_string())
            .map_err(|e| RustCError::InvalidData(e.to_string()))?,
    );
    let (mut expanded, pk) = cryptoxide::ed25519::keypair(&sk);
    expanded.zeroize();
    if verified_address(tx, pk)? != address {
        return Err(RustCError::InvalidData(
            "TON signing account changed after review".into(),
        ));
    }
    let serial = tx.get_sign_data();
    match kind {
        DataType::Transaction => {
            app_ton::transaction::sign_reviewed_transaction(&serial, *sk, reviewed_hash)
        }
        DataType::SignProof => {
            if Sha256::digest(&serial).as_slice() != reviewed_hash {
                return Err(RustCError::InvalidData(
                    "TON proof changed after review".into(),
                ));
            }
            account_proof(&serial, address).map_err(|e| RustCError::InvalidData(e.to_string()))?;
            app_ton::transaction::sign_proof(&serial, *sk)
        }
    }
    .map_err(|e| RustCError::InvalidData(e.to_string()))
}

#[no_mangle]
pub unsafe extern "C" fn ton_sign_reviewed_request(
    ptr: PtrUR,
    seed: PtrBytes,
    seed_len: u32,
    reviewed_address: PtrString,
    reviewed_hash: *const [u8; 32],
    is_proof: bool,
) -> PtrT<UREncodeResult> {
    if seed.is_null() {
        return UREncodeResult::from(RustCError::InvalidData("Missing TON seed".into())).c_ptr();
    }
    let seed = extract_array_mut!(seed, u8, seed_len as usize);
    let Some(tx) = (ptr as *const TonSignRequest).as_ref() else {
        seed.zeroize();
        return UREncodeResult::from(RustCError::InvalidData("Missing TON request".into())).c_ptr();
    };
    let result = match reviewed_hash.as_ref() {
        Some(hash) if !reviewed_address.is_null() => {
            let kind = if is_proof {
                DataType::SignProof
            } else {
                DataType::Transaction
            };
            sign_reviewed(tx, seed, kind, &recover_c_char(reviewed_address), hash)
        }
        _ => Err(RustCError::InvalidData("Missing TON review".into())),
    };
    seed.zeroize();
    let sig = match result {
        Ok(sig) => sig,
        Err(e) => return UREncodeResult::from(e).c_ptr(),
    };
    let signature = TonSignature::new(
        tx.get_request_id(),
        sig.to_vec(),
        Some("Keystone".to_string()),
    );
    match signature.try_into() {
        Err(e) => UREncodeResult::from(e).c_ptr(),
        Ok(v) => UREncodeResult::encode(
            v,
            TonSignature::get_registry_type().get_type(),
            FRAGMENT_MAX_LENGTH_DEFAULT,
        )
        .c_ptr(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn ton_get_address(public_key: PtrString) -> *mut SimpleResponse<c_char> {
    let pk = recover_c_char(public_key);
    match hex::decode(pk) {
        Ok(pk) => match app_ton::ton_public_key_to_address(pk) {
            Ok(address) => SimpleResponse::success(convert_c_char(address)).simple_c_ptr(),
            Err(e) => SimpleResponse::from(e).simple_c_ptr(),
        },
        Err(e) => {
            SimpleResponse::from(crate::common::errors::RustCError::InvalidHex(e.to_string()))
                .simple_c_ptr()
        }
    }
}

#[cfg(test)]
mod tests;
