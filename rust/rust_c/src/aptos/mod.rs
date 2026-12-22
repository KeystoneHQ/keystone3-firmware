use crate::common::errors::RustCError;
use crate::common::structs::{SimpleResponse, TransactionCheckResult, TransactionParseResult};
use crate::common::types::{PtrBytes, PtrString, PtrT, PtrUR};
use crate::common::ur::{UREncodeResult, FRAGMENT_MAX_LENGTH_DEFAULT};
use crate::common::utils::{convert_c_char, recover_c_char};
use crate::extract_array;
use crate::extract_ptr_with_type;
use alloc::format;
use alloc::string::ToString;
use alloc::vec::Vec;

use app_aptos::errors::AptosError;
use app_aptos::parser::AptosTx;
use app_aptos::AptosPayloadType;
use cty::c_char;

use hex::FromHex;
use structs::DisplayAptosTx;
use ur_registry::aptos::aptos_sign_request::{AptosSignRequest, SignType};
use ur_registry::aptos::aptos_signature::AptosSignature;
use ur_registry::traits::RegistryItem;

pub mod structs;

enum ValidatedAptosPayload {
    Transaction(AptosTx),
    Message,
}

fn validated_payload(
    sign_request: &AptosSignRequest,
) -> app_aptos::errors::Result<ValidatedAptosPayload> {
    let sign_data = sign_request.get_sign_data();
    let payload_type = app_aptos::classify_payload(sign_data.as_slice());
    match sign_request.get_sign_type() {
        SignType::Multi => Err(AptosError::ParseTxError("not support".to_string())),
        SignType::Message => match payload_type {
            AptosPayloadType::RawTransaction | AptosPayloadType::RawTransactionWithData => {
                Err(AptosError::InvalidData(
                    "transaction payload cannot be signed as message".to_string(),
                ))
            }
            AptosPayloadType::Message => Ok(ValidatedAptosPayload::Message),
        },
        SignType::Single => match payload_type {
            AptosPayloadType::RawTransaction | AptosPayloadType::RawTransactionWithData => {
                let tx = app_aptos::parse_signing_tx(sign_data.as_slice())?;
                Ok(ValidatedAptosPayload::Transaction(tx))
            }
            AptosPayloadType::Message => Ok(ValidatedAptosPayload::Message),
        },
    }
}

unsafe fn build_sign_result(
    ptr: PtrUR,
    seed: &[u8],
    pub_key: PtrString,
) -> app_aptos::errors::Result<AptosSignature> {
    let sign_request = extract_ptr_with_type!(ptr, AptosSignRequest);
    validated_payload(sign_request)?;
    let pub_key = recover_c_char(pub_key);
    let paths = sign_request.get_authentication_key_derivation_paths();
    let mut path = match paths.iter().find_map(|dp| dp.get_path()) {
        Some(p) => p,
        None => {
            return Err(AptosError::InvalidData(
                "empty or missing derivation path".to_string(),
            ))
        }
    };
    if !path.starts_with("m/") {
        path = format!("m/{path}");
    }
    let signature = app_aptos::sign(sign_request.get_sign_data().to_vec(), &path, seed)?;
    Ok(AptosSignature::new(
        sign_request.get_request_id(),
        signature.to_vec(),
        hex::decode(pub_key)?,
    ))
}

#[no_mangle]
pub unsafe extern "C" fn aptos_generate_address(pub_key: PtrString) -> *mut SimpleResponse<c_char> {
    let pub_key = recover_c_char(pub_key);
    let address = app_aptos::generate_address(&pub_key);
    match address {
        Ok(result) => SimpleResponse::success(convert_c_char(result) as *mut c_char).simple_c_ptr(),
        Err(e) => SimpleResponse::from(e).simple_c_ptr(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn aptos_check_request(
    ptr: PtrUR,
    master_fingerprint: PtrBytes,
    length: u32,
) -> PtrT<TransactionCheckResult> {
    if length != 4 {
        return TransactionCheckResult::from(RustCError::InvalidMasterFingerprint).c_ptr();
    }
    let mfp = extract_array!(master_fingerprint, u8, 4);
    let sign_request = extract_ptr_with_type!(ptr, AptosSignRequest);
    let ur_mfp = match sign_request
        .get_authentication_key_derivation_paths()
        .iter()
        .find_map(|dp| dp.get_source_fingerprint())
    {
        Some(mfp) => mfp,
        None => return TransactionCheckResult::from(RustCError::InvalidHDPath).c_ptr(),
    };

    if let Ok(mfp) = mfp.try_into() as Result<[u8; 4], _> {
        if mfp != ur_mfp {
            return TransactionCheckResult::from(RustCError::MasterFingerprintMismatch).c_ptr();
        }
    } else {
        return TransactionCheckResult::from(RustCError::InvalidMasterFingerprint).c_ptr();
    }

    match validated_payload(sign_request) {
        Ok(_) => TransactionCheckResult::new().c_ptr(),
        Err(e) => TransactionCheckResult::from(e).c_ptr(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn aptos_parse(ptr: PtrUR) -> PtrT<TransactionParseResult<DisplayAptosTx>> {
    let sign_request: &mut AptosSignRequest = extract_ptr_with_type!(ptr, AptosSignRequest);
    match validated_payload(sign_request) {
        Ok(ValidatedAptosPayload::Transaction(v)) => {
            TransactionParseResult::success(DisplayAptosTx::from(v).c_ptr()).c_ptr()
        }
        Ok(ValidatedAptosPayload::Message) => {
            let sign_data = sign_request.get_sign_data();
            match app_aptos::parse_msg(sign_data.as_slice()) {
                Ok(v) => TransactionParseResult::success(DisplayAptosTx::from(v).c_ptr()).c_ptr(),
                Err(e) => TransactionParseResult::from(e).c_ptr(),
            }
        }
        Err(e) => TransactionParseResult::from(e).c_ptr(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn aptos_sign_tx(
    ptr: PtrUR,
    seed: PtrBytes,
    seed_len: u32,
    pub_key: PtrString,
) -> PtrT<UREncodeResult> {
    let seed = extract_array!(seed, u8, seed_len as usize);
    build_sign_result(ptr, seed, pub_key)
        .map(|v| v.try_into())
        .map_or_else(
            |e| UREncodeResult::from(e).c_ptr(),
            |v| {
                v.map_or_else(
                    |e| UREncodeResult::from(e).c_ptr(),
                    |data| {
                        UREncodeResult::encode(
                            data,
                            AptosSignature::get_registry_type().get_type(),
                            FRAGMENT_MAX_LENGTH_DEFAULT,
                        )
                        .c_ptr()
                    },
                )
            },
        )
}

#[no_mangle]
pub unsafe extern "C" fn aptos_get_path(ptr: PtrUR) -> PtrString {
    let aptos_sign_request = extract_ptr_with_type!(ptr, AptosSignRequest);
    let derivation_path = &aptos_sign_request.get_authentication_key_derivation_paths()[0];
    if let Some(path) = derivation_path.get_path() {
        return convert_c_char(path);
    }
    convert_c_char("".to_string())
}

#[no_mangle]
pub unsafe extern "C" fn test_aptos_parse() -> *mut SimpleResponse<c_char> {
    let data = "8bbbb70ae8b90a8686b2a27f10e21e44f2fb64ffffcaa4bb0242e9f1ea698659010000000000000002000000000000000000000000000000000000000000000000000000000000000104636f696e087472616e73666572010700000000000000000000000000000000000000000000000000000000000000010a6170746f735f636f696e094170746f73436f696e000220834f4b75dcaacbd7c549a993cdd3140676e172d1fee0609bf6876c74aaa7116008400d0300000000009a0e0000000000006400000000000000b6b747630000000021";
    let buf_message = Vec::from_hex(data).unwrap();
    match app_aptos::parse_tx(&buf_message) {
        Ok(result) => {
            SimpleResponse::success(convert_c_char(result.get_result().unwrap()) as *mut c_char)
                .simple_c_ptr()
        }
        Err(e) => SimpleResponse::from(e).simple_c_ptr(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::free::Free;
    use cryptoxide::hashing::sha3::Sha3_256;
    use ur_registry::crypto_key_path::CryptoKeyPath;

    fn make_request(sign_data: Vec<u8>, sign_type: SignType, mfp: [u8; 4]) -> AptosSignRequest {
        AptosSignRequest::new(
            alloc::vec![0u8; 16],
            sign_data,
            alloc::vec![
                CryptoKeyPath::from_path("m/44'/637'/0'/0'/0'".to_string(), Some(mfp)).unwrap()
            ],
            None,
            None,
            sign_type,
        )
    }

    fn raw_tx_bytes() -> Vec<u8> {
        hex::decode("8bbbb70ae8b90a8686b2a27f10e21e44f2fb64ffffcaa4bb0242e9f1ea698659010000000000000002000000000000000000000000000000000000000000000000000000000000000104636f696e087472616e73666572010700000000000000000000000000000000000000000000000000000000000000010a6170746f735f636f696e094170746f73436f696e000220834f4b75dcaacbd7c549a993cdd3140676e172d1fee0609bf6876c74aaa7116008400d0300000000009a0e0000000000006400000000000000b6b747630000000021").unwrap()
    }

    fn prefixed_raw_tx() -> Vec<u8> {
        let mut data = Sha3_256::new()
            .update(b"APTOS::RawTransaction")
            .finalize()
            .to_vec();
        data.extend_from_slice(&raw_tx_bytes());
        data
    }

    fn prefixed_fee_payer_tx() -> Vec<u8> {
        let mut data = Sha3_256::new()
            .update(b"APTOS::RawTransactionWithData")
            .finalize()
            .to_vec();
        data.push(0x01);
        data.extend_from_slice(&raw_tx_bytes());
        data.push(0x00);
        data.extend_from_slice(&[0x33; 32]);
        data
    }

    #[test]
    fn rejects_transaction_payloads_labelled_as_message() {
        let seed = hex::decode("5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4").unwrap();
        let mut mfp = [0x73, 0xc5, 0xda, 0x0a];
        let pubkey = cstr_core::CString::new("00".repeat(32)).unwrap();

        for tx_bytes in [prefixed_raw_tx(), prefixed_fee_payer_tx()] {
            let mut req = make_request(tx_bytes, SignType::Message, mfp);
            unsafe {
                let ptr = &mut req as *mut _ as PtrUR;
                let check =
                    alloc::boxed::Box::from_raw(aptos_check_request(ptr, mfp.as_mut_ptr(), 4));
                assert_ne!(
                    *(check.as_ref() as *const TransactionCheckResult as *const u32),
                    0
                );
                check.free();

                let parsed = alloc::boxed::Box::from_raw(aptos_parse(ptr));
                assert!(
                    (*(parsed.as_ref() as *const TransactionParseResult<DisplayAptosTx>
                        as *const *mut DisplayAptosTx))
                        .is_null()
                );
                parsed.free();

                assert!(build_sign_result(ptr, &seed, pubkey.as_ptr() as PtrString).is_err());
            }
        }
    }

    #[test]
    fn decodes_raw_tx_and_rejects_fee_payer_and_malformed_tx() {
        let seed = hex::decode("5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4").unwrap();
        let mut mfp = [0x73, 0xc5, 0xda, 0x0a];
        let pubkey = cstr_core::CString::new("00".repeat(32)).unwrap();

        let mut req = make_request(prefixed_raw_tx(), SignType::Single, mfp);
        unsafe {
            let ptr = &mut req as *mut _ as PtrUR;
            let check = alloc::boxed::Box::from_raw(aptos_check_request(ptr, mfp.as_mut_ptr(), 4));
            assert_eq!(
                *(check.as_ref() as *const TransactionCheckResult as *const u32),
                0
            );
            check.free();

            let parsed = alloc::boxed::Box::from_raw(aptos_parse(ptr));
            let display = *(parsed.as_ref() as *const TransactionParseResult<DisplayAptosTx>
                as *const *mut DisplayAptosTx);
            assert!(!display.is_null());
            assert!(!(*display).is_msg);
            parsed.free();

            assert!(build_sign_result(ptr, &seed, pubkey.as_ptr() as PtrString).is_ok());
        }

        let mut fee_payer_req = make_request(prefixed_fee_payer_tx(), SignType::Single, mfp);
        unsafe {
            let ptr = &mut fee_payer_req as *mut _ as PtrUR;
            let check = alloc::boxed::Box::from_raw(aptos_check_request(ptr, mfp.as_mut_ptr(), 4));
            assert_ne!(
                *(check.as_ref() as *const TransactionCheckResult as *const u32),
                0
            );
            check.free();

            let parsed = alloc::boxed::Box::from_raw(aptos_parse(ptr));
            assert!(
                (*(parsed.as_ref() as *const TransactionParseResult<DisplayAptosTx>
                    as *const *mut DisplayAptosTx))
                    .is_null()
            );
            parsed.free();

            assert!(build_sign_result(ptr, &seed, pubkey.as_ptr() as PtrString).is_err());
        }

        let mut truncated = prefixed_raw_tx();
        truncated.truncate(40);
        for sign_type in [SignType::Single, SignType::Message, SignType::Multi] {
            let mut req = make_request(truncated.clone(), sign_type, mfp);
            unsafe {
                let ptr = &mut req as *mut _ as PtrUR;
                let check =
                    alloc::boxed::Box::from_raw(aptos_check_request(ptr, mfp.as_mut_ptr(), 4));
                assert_ne!(
                    *(check.as_ref() as *const TransactionCheckResult as *const u32),
                    0
                );
                check.free();

                let parsed = alloc::boxed::Box::from_raw(aptos_parse(ptr));
                assert!(
                    (*(parsed.as_ref() as *const TransactionParseResult<DisplayAptosTx>
                        as *const *mut DisplayAptosTx))
                        .is_null()
                );
                parsed.free();

                assert!(build_sign_result(ptr, &seed, pubkey.as_ptr() as PtrString).is_err());
            }
        }
    }

    #[test]
    fn allows_legitimate_messages_and_rejects_multi_sign_type() {
        let seed = hex::decode("5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4").unwrap();
        let mut mfp = [0x73, 0xc5, 0xda, 0x0a];
        let pubkey = cstr_core::CString::new("00".repeat(32)).unwrap();
        let msg = b"APTOS\nmessage: hello\nnonce: 12345".to_vec();

        for sign_type in [SignType::Message, SignType::Single] {
            let mut req = make_request(msg.clone(), sign_type, mfp);
            unsafe {
                let ptr = &mut req as *mut _ as PtrUR;
                let check =
                    alloc::boxed::Box::from_raw(aptos_check_request(ptr, mfp.as_mut_ptr(), 4));
                assert_eq!(
                    *(check.as_ref() as *const TransactionCheckResult as *const u32),
                    0
                );
                check.free();

                let parsed = alloc::boxed::Box::from_raw(aptos_parse(ptr));
                let display = *(parsed.as_ref() as *const TransactionParseResult<DisplayAptosTx>
                    as *const *mut DisplayAptosTx);
                assert!(!display.is_null());
                assert!((*display).is_msg);
                parsed.free();

                assert!(build_sign_result(ptr, &seed, pubkey.as_ptr() as PtrString).is_ok());
            }
        }

        let mut multi_req = make_request(msg, SignType::Multi, mfp);
        unsafe {
            let ptr = &mut multi_req as *mut _ as PtrUR;
            let check = alloc::boxed::Box::from_raw(aptos_check_request(ptr, mfp.as_mut_ptr(), 4));
            assert_ne!(
                *(check.as_ref() as *const TransactionCheckResult as *const u32),
                0
            );
            check.free();

            let parsed = alloc::boxed::Box::from_raw(aptos_parse(ptr));
            assert!(
                (*(parsed.as_ref() as *const TransactionParseResult<DisplayAptosTx>
                    as *const *mut DisplayAptosTx))
                    .is_null()
            );
            parsed.free();

            assert!(build_sign_result(ptr, &seed, pubkey.as_ptr() as PtrString).is_err());
        }
    }

    #[test]
    fn verifies_all_case_lab_urs_end_to_end() {
        #[repr(C)]
        struct RawURParseResult {
            is_multi_part: bool,
            progress: u32,
            t: u32,
            ur_type: u32,
            data: PtrUR,
            decoder: *mut cty::c_void,
            error_code: u32,
            error_message: PtrString,
        }

        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        enum Expect {
            Reject,
            DecodeTx(&'static str),
            DecodeMsg(&'static str),
        }

        let cases = [
            (
                "case1",
                "UR:APTOS-SIGN-REQUEST/OXADTPDAGDFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWAOHDWFREWLKIPFLBNBRYBAGOMKPKENFXPTRFJLIYMURYUOCYNEWPNNIOGEFGCKPKAEPAMULURKRLBKVSRHBKLNLNPROELBBEVOCKFYWZZOIEZMZMSGOXRKAOFWWLWNWDINLNHKADAEAEAEAEAEAEAEAOAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEADAAIAJLINJTAYJYJPHSJTJKIYIHJPADATAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEADBKHSJOJYJLJKHEIAJLINJTASFPJOJYJLJKFXJLINJTAEAOCXLSGWGRKPUOPKSBTSSKGAPTMUSNTEBBAMKOVYJPTTZEVTHNNDYNLTJZJYPKOSBYHNAYFZBTAXAEAEAEAEAENYBAAEAEAEAEAEAEIEAEAEAEAEAEAEAERPRLFLIAAEAEAEAECLAXLYTAADDYOEADLECSDWYKCFAOKIYKAEYKAEYKAEYKAOCYGMJYFLAXAMAXLOWKCLAE",
                Expect::Reject,
            ),
            (
                "case2",
                "UR:APTOS-SIGN-REQUEST/OXADTPDAGDFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWAOHKADBZHYZSFNGWAOYAFTBSGRDPINZTMDSWATSFAOLFHHSSVDRNGUJTWTNLDPWTGDTAVAKEADLURKRLBKVSRHBKLNLNPROELBBEVOCKFYWZZOIEZMZMSGOXRKAOFWWLWNWDINLNHKADAEAEAEAEAEAEAEAOAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEADAAIAJLINJTAYJYJPHSJTJKIYIHJPADATAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEADBKHSJOJYJLJKHEIAJLINJTASFPJOJYJLJKFXJLINJTAEAOCXLSGWGRKPUOPKSBTSSKGAPTMUSNTEBBAMKOVYJPTTZEVTHNNDYNLTJZJYPKOSBYHNAYFZBTAXAEAEAEAEAENYBAAEAEAEAEAEAEIEAEAEAEAEAEAEAERPRLFLIAAEAEAEAECLAEEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOAXLYTAADDYOEADLECSDWYKCFAOKIYKAEYKAEYKAEYKAOCYGMJYFLAXAMAXYNETSEAX",
                Expect::Reject,
            ),
            (
                "case3a",
                "UR:APTOS-SIGN-REQUEST/OXADTPDAGDFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWAOHKADBZHYZSFNGWAOYAFTBSGRDPINZTMDSWATSFAOLFHHSSVDRNGUJTWTNLDPWTGDTAVAKEADLURKRLBKVSRHBKLNLNPROELBBEVOCKFYWZZOIEZMZMSGOXRKAOFWWLWNWDINLNHKADAEAEAEAEAEAEAEAOAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEADAAIAJLINJTAYJYJPHSJTJKIYIHJPADATAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEADBKHSJOJYJLJKHEIAJLINJTASFPJOJYJLJKFXJLINJTAEAOCXLSGWGRKPUOPKSBTSSKGAPTMUSNTEBBAMKOVYJPTTZEVTHNNDYNLTJZJYPKOSBYHNAYFZBTAXAEAEAEAEAENYBAAEAEAEAEAEAEIEAEAEAEAEAEAEAERPRLFLIAAEAEAEAECLAEEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOEOAXLYTAADDYOEADLECSDWYKCFAOKIYKAEYKAEYKAEYKAOCYGMJYFLAXAMADCSENNBDL",
                Expect::Reject,
            ),
            (
                "case3b",
                "UR:APTOS-SIGN-REQUEST/OXADTPDAGDFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWAOHKADBZHYZSFNGWAOYAFTBSGRDPINZTMDSWATSFAOLFHHSSVDRNGUJTWTNLDPWTGDTAVAKEAELURKRLBKVSRHBKLNLNPROELBBEVOCKFYWZZOIEZMZMSGOXRKAOFWWLWNWDINLNHKADAEAEAEAEAEAEAEAOAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEADAAIAJLINJTAYJYJPHSJTJKIYIHJPADATAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEADBKHSJOJYJLJKHEIAJLINJTASFPJOJYJLJKFXJLINJTAEAOCXLSGWGRKPUOPKSBTSSKGAPTMUSNTEBBAMKOVYJPTTZEVTHNNDYNLTJZJYPKOSBYHNAYFZBTAXAEAEAEAEAENYBAAEAEAEAEAEAEIEAEAEAEAEAEAEAERPRLFLIAAEAEAEAECLADBYBYBYBYBYBYBYBYBYBYBYBYBYBYBYBYBYBYBYBYBYBYBYBYBYBYBYBYBYBYBYBYAXLYTAADDYOEADLECSDWYKCFAOKIYKAEYKAEYKAEYKAOCYGMJYFLAXAMADRFMTBAKN",
                Expect::Reject,
            ),
            (
                "case4a",
                "UR:APTOS-SIGN-REQUEST/OXADTPDAGDFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWAOHDDEREWLKIPFLBNBRYBAGOMKPKENFXPTRFJLIYMURYUOCYNEWPNNIOGEFGCKPKAEPAMULURKRLBKVSRHBKLNAXLYTAADDYOEADLECSDWYKCFAOKIYKAEYKAEYKAEYKAOCYGMJYFLAXAMADIDKBBKGL",
                Expect::Reject,
            ),
            (
                "case4b",
                "UR:APTOS-SIGN-REQUEST/OXADTPDAGDFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWAOHDCXREWLKIPFLBNBRYBAGOMKPKENFXPTRFJLIYMURYUOCYNEWPNNIOGEFGCKPKAEPAMUAXLYTAADDYOEADLECSDWYKCFAOKIYKAEYKAEYKAEYKAOCYGMJYFLAXAMADAXJEWKLU",
                Expect::Reject,
            ),
            (
                "case4c",
                "UR:APTOS-SIGN-REQUEST/OXADTPDAGDFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWAOHDWKREWLKIPFLBNBRYBAGOMKPKENFXPTRFJLIYMURYUOCYNEWPNNIOGEFGCKPKAEPAMULURKRLBKVSRHBKLNLNPROELBBEVOCKFYWZZOIEZMZMSGOXRKAOFWWLWNWDINLNHKADAEAEAEAEAEAEAEAOAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEADAAIAJLINJTAYJYJPHSJTJKIYIHJPADATAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEADBKHSJOJYJLJKHEIAJLINJTASFPJOJYJLJKFXJLINJTAEAOCXLSGWGRKPUOPKSBTSSKGAPTMUSNTEBBAMKOVYJPTTZEVTHNNDYNLTJZJYPKOSBYHNAYFZBTAXAEAEAEAEAENYBAAEAEAEAEAEAEIEAEAEAEAEAEAEAERPRLFLIAAEAEAEAECLAEAXLYTAADDYOEADLECSDWYKCFAOKIYKAEYKAEYKAEYKAOCYGMJYFLAXAMADLUSGPRBE",
                Expect::Reject,
            ),
            (
                "case5",
                "UR:APTOS-SIGN-REQUEST/OXADTPDAGDFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWAOHDWFREWLKIPFLBNBRYBAGOMKPKENFXPTRFJLIYMURYUOCYNEWPNNIOGEFGCKPKAEPAMULURKRLBKVSRHBKLNLNPROELBBEVOCKFYWZZOIEZMZMSGOXRKAOFWWLWNWDINLNHKADAEAEAEAEAEAEAEAOAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEADAAIAJLINJTAYJYJPHSJTJKIYIHJPADATAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEAEADBKHSJOJYJLJKHEIAJLINJTASFPJOJYJLJKFXJLINJTAEAOCXLSGWGRKPUOPKSBTSSKGAPTMUSNTEBBAMKOVYJPTTZEVTHNNDYNLTJZJYPKOSBYHNAYFZBTAXAEAEAEAEAENYBAAEAEAEAEAEAEIEAEAEAEAEAEAEAERPRLFLIAAEAEAEAECLAXLYTAADDYOEADLECSDWYKCFAOKIYKAEYKAEYKAEYKAOCYGMJYFLAXAMADIYZSFZDW",
                Expect::DecodeTx("\"sender\""),
            ),
            (
                "case6a",
                "UR:APTOS-SIGN-REQUEST/OXADTPDAGDFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWAOHDFRFPGDGHGWGUBKJNIHJKJKHSIOIHFTCXGUINIOJTCXINJTCXJYJLCXGRIHKKJKJYJLJTIHCXGHIHJKJYCXGSHSIDBKJTJLJTIAIHFTCXECEYEMEEEEEMDYEOAXLYTAADDYOEADLECSDWYKCFAOKIYKAEYKAEYKAEYKAOCYGMJYFLAXAMAXAYIHCHCL",
                Expect::DecodeMsg("Sign in to Keystone Test Lab"),
            ),
            (
                "case6b",
                "UR:APTOS-SIGN-REQUEST/OXADTPDAGDFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWAOHDCFFDIHJZJZJLCXFPJOJYJLJKCXIYJPJLJNCXGRIHKKJKJYJLJTIHAXLYTAADDYOEADLECSDWYKCFAOKIYKAEYKAEYKAEYKAOCYGMJYFLAXAMADWLJLTSCX",
                Expect::DecodeMsg("Hello Aptos from Keystone"),
            ),
            (
                "case7",
                "UR:APTOS-SIGN-REQUEST/OXADTPDAGDFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWFWAOHDCPFPGDGHGWGUBKJNIHJKJKHSIOIHFTCXJNKPJZJYINCXJYIHJKJYBKJTJLJTIAIHFTCXEHAXLYTAADDYOEADLECSDWYKCFAOKIYKAEYKAEYKAEYKAOCYGMJYFLAXAMAOGODSSNQD",
                Expect::Reject,
            ),
        ];

        let mut mfp = [0x52, 0x74, 0x47, 0x03];
        for (name, ur, expected) in cases {
            let res = crate::common::ur::decode_ur(ur.to_string());
            unsafe {
                let raw: &RawURParseResult = &*(&res as *const _ as *const RawURParseResult);
                assert_eq!(raw.error_code, 0, "{name}: decode_ur failed");

                let check =
                    alloc::boxed::Box::from_raw(aptos_check_request(raw.data, mfp.as_mut_ptr(), 4));
                let check_code = *(check.as_ref() as *const TransactionCheckResult as *const u32);
                check.free();

                let parsed = alloc::boxed::Box::from_raw(aptos_parse(raw.data));
                let display = *(parsed.as_ref() as *const TransactionParseResult<DisplayAptosTx>
                    as *const *mut DisplayAptosTx);

                match expected {
                    Expect::Reject => {
                        assert_ne!(check_code, 0, "{name}: expected check rejection");
                        assert!(display.is_null(), "{name}: expected parse rejection");
                    }
                    Expect::DecodeTx(needle) => {
                        assert_eq!(check_code, 0, "{name}: check failed with {check_code}");
                        assert!(!display.is_null(), "{name}: parse returned null");
                        assert!(!(*display).is_msg, "{name}: expected tx, got msg");
                        let detail = recover_c_char((*display).detail);
                        assert!(detail.contains(needle), "{name}: detail={detail}");
                    }
                    Expect::DecodeMsg(needle) => {
                        assert_eq!(check_code, 0, "{name}: check failed with {check_code}");
                        assert!(!display.is_null(), "{name}: parse returned null");
                        assert!((*display).is_msg, "{name}: expected msg, got tx");
                        let detail = recover_c_char((*display).detail);
                        assert!(detail.contains(needle), "{name}: detail={detail}");
                    }
                }
                parsed.free();
                res.free();
            }
        }
    }
}
