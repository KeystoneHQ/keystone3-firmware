use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use cty::c_char;
use ur_registry::crypto_key_path::CryptoKeyPath;
use ur_registry::sui::sui_sign_hash_request::SuiSignHashRequest;
use ur_registry::sui::sui_sign_request::SuiSignRequest;
use ur_registry::sui::sui_signature::SuiSignature;
use ur_registry::traits::RegistryItem;

use crate::common::errors::RustCError;
use crate::common::structs::{
    ExtendedPublicKey, SimpleResponse, TransactionCheckResult, TransactionParseResult,
};
use crate::common::types::{PtrBytes, PtrString, PtrT, PtrUR};
use crate::common::ur::{UREncodeResult, FRAGMENT_MAX_LENGTH_DEFAULT};
use crate::common::utils::{convert_c_char, recover_c_char};
use crate::{extract_array, extract_array_mut, extract_ptr_with_type};
use app_sui::errors::SuiError;
use app_utils::normalize_path;
use structs::DisplaySuiIntentMessage;
use structs::DisplaySuiSignMessageHash;
use zeroize::Zeroize;

pub mod structs;

pub fn get_public_key(seed: &[u8], path: &String) -> Result<Vec<u8>, SuiError> {
    let path = normalize_path(path);
    let public_key =
        match keystore::algorithms::ed25519::slip10_ed25519::get_public_key_by_seed(seed, &path) {
            Ok(pub_key) => pub_key,
            Err(e) => {
                return Err(SuiError::SignFailure(format!(
                    "derive public key failed {e:?}"
                )))
            }
        };
    Ok(public_key.to_vec())
}

fn sui_signing_path(paths: &[CryptoKeyPath]) -> Result<String, RustCError> {
    let raw = paths
        .first()
        .and_then(CryptoKeyPath::get_path)
        .ok_or(RustCError::InvalidHDPath)?;
    let path = normalize_path(&raw);
    app_sui::HashSigningChain::Sui
        .validate_path(&path)
        .map_err(|_| RustCError::InvalidHDPath)?;
    Ok(path)
}

#[no_mangle]
pub unsafe extern "C" fn sui_check_request(
    ptr: PtrUR,
    master_fingerprint: PtrBytes,
    length: u32,
) -> PtrT<TransactionCheckResult> {
    if length != 4 {
        return TransactionCheckResult::from(RustCError::InvalidMasterFingerprint).c_ptr();
    }
    let mfp = extract_array!(master_fingerprint, u8, 4);
    let sign_request = extract_ptr_with_type!(ptr, SuiSignRequest);

    let paths = sign_request.get_derivation_paths();
    if let Err(e) = sui_signing_path(&paths) {
        return TransactionCheckResult::from(e).c_ptr();
    }

    // According to SDK convention, index 0 is the signing path
    let ur_mfp = paths[0].get_source_fingerprint();

    if let Ok(mfp) = mfp.try_into() as Result<[u8; 4], _> {
        if let Some(ur_mfp) = ur_mfp {
            return if mfp == ur_mfp {
                TransactionCheckResult::new().c_ptr()
            } else {
                TransactionCheckResult::from(RustCError::MasterFingerprintMismatch).c_ptr()
            };
        }
        TransactionCheckResult::from(RustCError::MasterFingerprintMismatch).c_ptr()
    } else {
        TransactionCheckResult::from(RustCError::InvalidMasterFingerprint).c_ptr()
    }
}

struct HashRequest {
    path: String,
    digest: [u8; 32],
}

impl HashRequest {
    fn parse(request: &SuiSignHashRequest, fingerprint: [u8; 4]) -> Result<Self, RustCError> {
        let paths = request.get_derivation_paths();
        let signing_path = paths.first().ok_or(RustCError::InvalidHDPath)?;
        if signing_path.get_source_fingerprint() != Some(fingerprint) {
            return Err(RustCError::MasterFingerprintMismatch);
        }
        let path = sui_signing_path(&paths)?;
        let mut digest = [0; 32];
        hex::decode_to_slice(request.get_message_hash(), &mut digest).map_err(|_| {
            RustCError::InvalidData("Expected a 32-byte hexadecimal digest".to_string())
        })?;
        Ok(Self { path, digest })
    }
}

fn verified_address(request: &SuiSignHashRequest, pubkey: &str) -> Result<String, RustCError> {
    let address =
        app_sui::generate_address(pubkey).map_err(|e| RustCError::InvalidData(e.to_string()))?;
    if let Some(addresses) = request.get_addresses() {
        let supplied = addresses
            .first()
            .filter(|a| a.len() == 32)
            .ok_or_else(|| RustCError::InvalidData("Invalid Sui address".to_string()))?;
        if hex::encode(supplied) != address[2..] {
            return Err(RustCError::InvalidData(
                "Sui address does not match device key".to_string(),
            ));
        }
    }
    Ok(address)
}

unsafe fn review_hash_request(
    ptr: PtrUR,
    fingerprint: *const [u8; 4],
    keys: PtrT<ExtendedPublicKey>,
    keys_len: u32,
) -> Result<(HashRequest, String), RustCError> {
    let request = (ptr as *const SuiSignHashRequest)
        .as_ref()
        .ok_or_else(|| RustCError::InvalidData("Missing Sui request".to_string()))?;
    let fingerprint = fingerprint
        .as_ref()
        .ok_or(RustCError::InvalidMasterFingerprint)?;
    let hash = HashRequest::parse(request, *fingerprint)?;
    if keys.is_null() {
        return Err(RustCError::InvalidHDPath);
    }
    let key = extract_array!(keys, ExtendedPublicKey, keys_len)
        .iter()
        .find(|key| {
            !key.path.is_null()
                && !key.xpub.is_null()
                && normalize_path(&recover_c_char(key.path)) == hash.path
        })
        .ok_or(RustCError::InvalidHDPath)?;
    let address = verified_address(request, &recover_c_char(key.xpub))?;
    Ok((hash, address))
}

#[no_mangle]
pub unsafe extern "C" fn sui_check_sign_hash_request(
    ptr: PtrUR,
    fingerprint: *const [u8; 4],
    keys: PtrT<ExtendedPublicKey>,
    keys_len: u32,
) -> PtrT<TransactionCheckResult> {
    match review_hash_request(ptr, fingerprint, keys, keys_len) {
        Ok(_) => TransactionCheckResult::new().c_ptr(),
        Err(e) => TransactionCheckResult::from(e).c_ptr(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn sui_generate_address(pub_key: PtrString) -> *mut SimpleResponse<c_char> {
    let pub_key = recover_c_char(pub_key);
    let address = app_sui::generate_address(&pub_key);
    match address {
        Ok(result) => SimpleResponse::success(convert_c_char(result) as *mut c_char).simple_c_ptr(),
        Err(e) => SimpleResponse::from(e).simple_c_ptr(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn sui_parse_intent(
    ptr: PtrUR,
) -> PtrT<TransactionParseResult<DisplaySuiIntentMessage>> {
    let sign_request = extract_ptr_with_type!(ptr, SuiSignRequest);
    let sign_data = sign_request.get_intent_message();
    match app_sui::parse_intent(&sign_data) {
        Ok(v) => TransactionParseResult::success(DisplaySuiIntentMessage::from(v).c_ptr()).c_ptr(),
        Err(e) => TransactionParseResult::from(e).c_ptr(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn sui_parse_sign_message_hash(
    ptr: PtrUR,
    fingerprint: *const [u8; 4],
    keys: PtrT<ExtendedPublicKey>,
    keys_len: u32,
) -> PtrT<TransactionParseResult<DisplaySuiSignMessageHash>> {
    match review_hash_request(ptr, fingerprint, keys, keys_len) {
        Ok((hash, address)) => TransactionParseResult::success(
            DisplaySuiSignMessageHash::new(
                "Sui".to_string(),
                hash.path,
                hex::encode(hash.digest),
                address,
            )
            .c_ptr(),
        )
        .c_ptr(),
        Err(e) => TransactionParseResult::from(e).c_ptr(),
    }
}

unsafe fn sui_sign_internal<F>(
    seed: &mut [u8],
    path: &str,
    sign_fn: F,
) -> Result<([u8; 64], Vec<u8>), UREncodeResult>
where
    F: FnOnce(&[u8], &str) -> Result<[u8; 64], SuiError>,
{
    let signature = sign_fn(seed, path).map_err(|e| {
        seed.zeroize();
        UREncodeResult::from(e)
    })?;

    let pub_key = get_public_key(seed, &path.to_string()).map_err(|e| {
        seed.zeroize();
        UREncodeResult::from(e)
    })?;

    Ok((signature, pub_key))
}

unsafe fn build_sui_signature_result(
    seed: &mut [u8],
    request_id: Option<Vec<u8>>,
    signature: [u8; 64],
    pub_key: Vec<u8>,
) -> PtrT<UREncodeResult> {
    let sig = SuiSignature::new(request_id, signature.to_vec(), Some(pub_key));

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
        SuiSignature::get_registry_type().get_type(),
        FRAGMENT_MAX_LENGTH_DEFAULT,
    )
    .c_ptr()
}

unsafe fn sign_reviewed_hash(
    request: &SuiSignHashRequest,
    seed: &[u8],
    review: &DisplaySuiSignMessageHash,
) -> Result<([u8; 64], Vec<u8>), RustCError> {
    let fingerprint = keystore::algorithms::secp256k1::get_master_fingerprint_by_seed(seed)
        .map_err(|_| RustCError::InvalidMasterFingerprint)?;
    let hash = HashRequest::parse(request, fingerprint.to_bytes())?;
    let pubkey =
        get_public_key(seed, &hash.path).map_err(|e| RustCError::InvalidData(e.to_string()))?;
    let address = verified_address(request, &hex::encode(&pubkey))?;
    if review.path.is_null()
        || review.message.is_null()
        || review.from_address.is_null()
        || hash.path != recover_c_char(review.path)
        || hex::encode(hash.digest) != recover_c_char(review.message)
        || address != recover_c_char(review.from_address)
    {
        return Err(RustCError::InvalidData(
            "Signing request differs from reviewed data".to_string(),
        ));
    }
    let signature = app_sui::sign_hash(seed, &hash.path, &hash.digest)
        .map_err(|e| RustCError::InvalidData(e.to_string()))?;
    Ok((signature, pubkey))
}

#[no_mangle]
pub unsafe extern "C" fn sui_sign_hash(
    ptr: PtrUR,
    seed: PtrBytes,
    seed_len: u32,
    review: *const DisplaySuiSignMessageHash,
) -> PtrT<UREncodeResult> {
    if seed.is_null() {
        return UREncodeResult::from(RustCError::InvalidData("Missing signing seed".to_string()))
            .c_ptr();
    }
    let seed = extract_array_mut!(seed, u8, seed_len);
    let (Some(request), Some(review)) =
        ((ptr as *const SuiSignHashRequest).as_ref(), review.as_ref())
    else {
        seed.zeroize();
        return UREncodeResult::from(RustCError::InvalidData(
            "Missing reviewed Sui request".to_string(),
        ))
        .c_ptr();
    };
    match sign_reviewed_hash(request, seed, review) {
        Ok((signature, pubkey)) => {
            build_sui_signature_result(seed, request.get_request_id(), signature, pubkey)
        }
        Err(e) => {
            seed.zeroize();
            UREncodeResult::from(e).c_ptr()
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn sui_sign_intent(
    ptr: PtrUR,
    seed: PtrBytes,
    seed_len: u32,
) -> PtrT<UREncodeResult> {
    let mut seed = extract_array_mut!(seed, u8, seed_len as usize);
    let sign_request = extract_ptr_with_type!(ptr, SuiSignRequest);

    let path = match sui_signing_path(&sign_request.get_derivation_paths()) {
        Ok(path) => path,
        Err(e) => {
            seed.zeroize();
            return UREncodeResult::from(e).c_ptr();
        }
    };

    let sign_data = sign_request.get_intent_message();

    let (signature, pub_key) = match sui_sign_internal(seed, &path, |s, p| {
        app_sui::sign_intent(s, &p.to_string(), &sign_data.to_vec())
    }) {
        Ok(result) => result,
        Err(err) => return err.c_ptr(),
    };

    build_sui_signature_result(seed, sign_request.get_request_id(), signature, pub_key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::free::Free;
    use alloc::vec;
    use ur_registry::crypto_key_path::CryptoKeyPath;

    const PATH: &str = "m/44'/784'/1'/0'/0'";
    const FINGERPRINT: [u8; 4] = [0x73, 0xc5, 0xda, 0x0a];

    fn wallet_seed() -> Vec<u8> {
        hex::decode("5eb00bbddcf069084889a8ab9155568165f5c453ccb85e70811aaed6f6da5fc19a5ac40b389cd370d086206dec8aa6c43daea6690f20ad3d8d48b2d2ce9e38e4").unwrap()
    }

    fn request(path: &str, fingerprint: Option<[u8; 4]>) -> SuiSignHashRequest {
        SuiSignHashRequest::new(
            None,
            "AB".repeat(32),
            vec![CryptoKeyPath::from_path(path.to_string(), fingerprint).unwrap()],
            None,
            None,
        )
    }

    #[test]
    fn ordinary_request_checks_path_at_scan_and_signing() {
        for (path, accepted) in [
            (PATH, true),
            ("m/44'/4218'/1'/0'/0'", false),
            ("m/44'/784'/1'/0'/0", false),
        ] {
            let key_path = CryptoKeyPath::from_path(path.to_string(), Some(FINGERPRINT)).unwrap();
            let mut req =
                SuiSignRequest::new(None, vec![3, 0, 0, 1, 65], vec![key_path], None, None);
            let ptr = (&mut req as *mut SuiSignRequest).cast();
            let mut fingerprint = FINGERPRINT;
            let mut seed = wallet_seed();
            unsafe {
                let checked = sui_check_request(ptr, fingerprint.as_mut_ptr(), 4);
                assert_eq!(*(checked as *const u32) == 0, accepted);
                crate::common::structs::free_TransactionCheckResult(checked);

                let result = alloc::boxed::Box::from_raw(sui_sign_intent(
                    ptr,
                    seed.as_mut_ptr(),
                    seed.len() as u32,
                ));
                assert_eq!(!result.data.is_null(), accepted);
                result.free();
            }
            assert!(seed.iter().all(|&b| b == 0));
        }
    }

    #[test]
    fn reject_invalid_digest_or_fingerprint() {
        let mut req = request(PATH, Some(FINGERPRINT));
        for digest in [
            "".to_string(),
            "aa".repeat(31),
            "aa".repeat(33),
            "zz".repeat(32),
        ] {
            req.set_message_hash(digest);
            assert!(HashRequest::parse(&req, FINGERPRINT).is_err());
        }
        for fingerprint in [None, Some([0; 4])] {
            assert!(HashRequest::parse(&request(PATH, fingerprint), FINGERPRINT).is_err());
        }
        req.set_derivation_paths(vec![]);
        assert!(matches!(
            HashRequest::parse(&req, FINGERPRINT),
            Err(RustCError::InvalidHDPath)
        ));
    }

    #[test]
    fn review_and_sign_with_device_key() {
        let seed = wallet_seed();
        let pubkey = get_public_key(&seed, &PATH.to_string()).unwrap();
        let mut key = ExtendedPublicKey {
            path: convert_c_char(PATH.to_uppercase()),
            xpub: convert_c_char(hex::encode(&pubkey)),
        };
        let qr = "ur:sui-sign-hash-request/oeaoksfzdydydyehdyeydyeodyeedyecdyendyemdyetdyesdyhsdyiddyiadyiedyihdyiyehdyeheheheyeheoeheeehecehenehemehetehesehhsehidehiaehieehihehiyaxlytaaddyoeadlecsdwykcfaxbeykadykaeykaeykaocyjksktnbketmsdtle";
        let mut req = SuiSignHashRequest::try_from(ur::decode(qr).unwrap().1).unwrap();
        unsafe {
            let (hash, address) = review_hash_request(
                (&mut req as *mut SuiSignHashRequest).cast(),
                &FINGERPRINT,
                &mut key,
                1,
            )
            .unwrap();
            assert_eq!(hash.path, PATH);
            assert_eq!(hash.digest, core::array::from_fn(|i| i as u8));
            let local_address = app_sui::generate_address(&hex::encode(&pubkey)).unwrap();
            assert_eq!(address, local_address);
            assert_eq!(
                address,
                "0x082d099250999ab8450a9ef3a962edf9e2449e1045be32ba5a0f2c6117ff7167"
            );
            req.set_addresses(Some(vec![hex::decode(&address[2..]).unwrap()]));
            let review = DisplaySuiSignMessageHash::new(
                "Sui".into(),
                hash.path,
                hex::encode(hash.digest),
                address,
            );
            let (signature, signer) = sign_reviewed_hash(&req, &seed, &review).unwrap();
            assert_eq!(signer, pubkey);
            assert!(cryptoxide::ed25519::verify(
                &hash.digest,
                &signer.try_into().unwrap(),
                &signature
            ));

            req.set_addresses(Some(vec![vec![0; 32]]));
            assert!(review_hash_request(
                (&mut req as *mut SuiSignHashRequest).cast(),
                &FINGERPRINT,
                &mut key,
                1
            )
            .is_err());
            assert!(sign_reviewed_hash(&req, &seed, &review).is_err());
            req.set_addresses(None);
            req.set_message_hash("cd".repeat(32));
            assert!(sign_reviewed_hash(&req, &seed, &review).is_err());
            req = request("m/44'/784'/0'/0'/0'", Some(FINGERPRINT));
            assert!(review_hash_request(
                (&mut req as *mut SuiSignHashRequest).cast(),
                &FINGERPRINT,
                &mut key,
                1
            )
            .is_err());
            assert!(sign_reviewed_hash(&req, &seed, &review).is_err());

            let stale = DisplaySuiSignMessageHash::new(
                "Sui".into(),
                "m/44'/784'/0'/0'/0'".into(),
                "ab".repeat(32),
                local_address,
            );
            assert!(sign_reviewed_hash(&req, &seed, &stale).is_err());
            stale.free();
            review.free();
            key.free();
        }
    }
}
