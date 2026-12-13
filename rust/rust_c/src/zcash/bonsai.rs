//! Bonsai key requests travel in a `zcash-pczt` UR, so they use the cypherpunk Zcash
//! review and signing screens. The check, parse and sign calls hand a payload that starts
//! with [`KeyRequest::MAGIC`] to these helpers, which decode it again at each step.

use super::structs::DisplayPczt;
use crate::common::{
    errors::RustCError,
    structs::SimpleResponse,
    types::{PtrBytes, PtrString},
    utils::{convert_c_char, recover_c_char},
};
use crate::extract_array;
use alloc::{format, string::String, vec::Vec};
use app_zcash::{errors::ZcashError, pczt::structs::ParsedPczt};
use app_zcash_bonsai::{Error, KeyReply, KeyRequest, Network};
use cty::c_char;

/// Whether a `zcash-pczt` payload is a Bonsai request rather than a PCZT.
pub(super) fn handles(data: &[u8]) -> bool {
    data.starts_with(KeyRequest::MAGIC)
}

/// Checks the request against the device's Zcash account, whose seed fingerprint is
/// `wallet`, without the seed. Bonsai requests come by QR only: over USB the device checks
/// and signs on tasks with smaller stacks than the Bonsai code needs. ZIP 333 keys also
/// need a seed with 256 bits of entropy, so a `short_seed` is refused.
pub(super) fn check(
    data: &[u8],
    wallet: &[u8; 32],
    account: u32,
    over_usb: bool,
    short_seed: bool,
) -> Result<(), ZcashError> {
    by_qr(over_usb)?;
    if short_seed {
        return Err(ZcashError::InvalidDataError(
            "Bonsai needs a seed with 256 bits of entropy, such as a 24-word mnemonic".into(),
        ));
    }
    key_request(data, wallet, account).map(|_| ())
}

/// The request in the form of the Zcash transaction screen: its network and the receivers
/// whose keys it shares.
pub(super) fn display(
    data: &[u8],
    wallet: &[u8; 32],
    account: u32,
) -> Result<DisplayPczt, ZcashError> {
    let request = key_request(data, wallet, account)?;
    let last = request.start + request.count - 1;
    let mut display = DisplayPczt::from(&ParsedPczt::new(
        None,
        None,
        None,
        String::new(),
        String::new(),
        false,
    ));
    display.bonsai_network = convert_c_char(network_name(request.network).into());
    display.bonsai_keys = convert_c_char(format!(
        "Share the public keys of receivers {} to {last} of account {} with the wallet.",
        request.start, request.account
    ));
    Ok(display)
}

/// Checks the request again and answers it with the public keys that `seed` derives.
/// Like [`check`], it refuses a request over USB.
pub(super) fn sign(
    data: &[u8],
    wallet: &[u8; 32],
    account: u32,
    seed: &[u8],
    over_usb: bool,
) -> Result<Vec<u8>, ZcashError> {
    by_qr(over_usb)?;
    key_request(data, wallet, account)?
        .derive(seed)
        .map_err(refused)
}

/// Derives the keys the connect QR carries, receivers 0 and 1 of the device's account 0
/// on Mainnet or Testnet, and returns the hex of their `ZBKR` key reply.
#[no_mangle]
pub unsafe extern "C" fn derive_zcash_bonsai_connect_keys(
    seed: PtrBytes,
    seed_len: u32,
    testnet: bool,
) -> *mut SimpleResponse<c_char> {
    let seed = extract_array!(seed, u8, seed_len as usize);
    let network = if testnet {
        Network::Test
    } else {
        Network::Main
    };
    match KeyReply::derive_connect_keys(seed, network, 0) {
        Ok(reply) => SimpleResponse::success(convert_c_char(hex::encode(reply))).simple_c_ptr(),
        Err(e) => SimpleResponse::from(refused(e)).simple_c_ptr(),
    }
}

/// Decrypts the Mainnet connect keys that the device stored with
/// `rust_encrypt_ufvk_blob_v3`, and returns their hex once they check out as receivers 0
/// and 1 of account 0 of the wallet whose seed fingerprint is `seed_fingerprint`.
#[no_mangle]
pub unsafe extern "C" fn rust_decrypt_zcash_bonsai_connect_keys(
    blob: PtrString,
    key: PtrBytes,
    key_len: u32,
    seed_fingerprint: PtrBytes,
) -> *mut SimpleResponse<c_char> {
    let blob = unsafe { recover_c_char(blob) };
    let key = extract_array!(key, u8, key_len as usize);
    let wallet: [u8; 32] = extract_array!(seed_fingerprint, u8, 32).try_into().unwrap();
    let keys = super::decrypt_ufvk_blob_with_magic(blob.as_bytes(), key, b"z3").and_then(|keys| {
        let reply = hex::decode(&keys)
            .map_err(|_| Error::Envelope)
            .and_then(|bytes| KeyReply::decode(&bytes))
            .and_then(|reply| reply.check_connect_keys(&wallet, Network::Main, 0));
        match reply {
            Ok(()) => Ok(keys),
            Err(e) => Err(RustCError::InvalidData(format!(
                "stored Bonsai keys: {e:?}"
            ))),
        }
    });
    match keys {
        Ok(keys) => SimpleResponse::success(convert_c_char(keys)).simple_c_ptr(),
        Err(e) => SimpleResponse::from(e).simple_c_ptr(),
    }
}

/// Refuses a Bonsai request over USB. See [`check`] for why.
fn by_qr(over_usb: bool) -> Result<(), ZcashError> {
    if over_usb {
        return Err(ZcashError::InvalidDataError(
            "Bonsai requests are only supported over QR".into(),
        ));
    }
    Ok(())
}

/// Decodes a key request and checks it for `account`.
fn key_request(data: &[u8], wallet: &[u8; 32], account: u32) -> Result<KeyRequest, ZcashError> {
    let request = KeyRequest::decode(data).map_err(refused)?;
    if request.account != account {
        return Err(refused(Error::Key));
    }
    request.check(wallet).map_err(refused)?;
    Ok(request)
}

/// The name the screen shows for `network`.
fn network_name(network: Network) -> &'static str {
    match network {
        Network::Main => "Mainnet",
        Network::Test => "Testnet",
    }
}

/// Reports a refused request through the screens' error path.
fn refused(error: Error) -> ZcashError {
    ZcashError::InvalidPczt(format!("Bonsai request refused: {error:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::{free::Free, utils::recover_c_char};
    use app_zcash_bonsai::KeyReply;
    use keystore::algorithms::zcash::calculate_seed_fingerprint;

    /// A key request for the device's account shows its network and range, and is answered
    /// with that many keys. One for another account, over USB or from a short seed is
    /// refused.
    #[test]
    fn answers_a_key_request_for_the_device_account() {
        let seed = [42; 32];
        let wallet = calculate_seed_fingerprint(&seed).unwrap();
        let request = KeyRequest {
            seed_fingerprint: wallet,
            network: Network::Main,
            account: 0,
            start: 3,
            count: 2,
        }
        .encode();
        assert!(handles(&request));
        let display = display(&request, &wallet, 0).unwrap();
        unsafe {
            assert_eq!(recover_c_char(display.bonsai_network), "Mainnet");
            assert_eq!(
                recover_c_char(display.bonsai_keys),
                "Share the public keys of receivers 3 to 4 of account 0 with the wallet."
            );
            display.free();
        }
        let reply = KeyReply::decode(&sign(&request, &wallet, 0, &seed, false).unwrap()).unwrap();
        assert_eq!((reply.network, reply.start), (Network::Main, 3));
        assert_eq!(reply.public_keys.len(), 2);
        assert!(sign(&request, &wallet, 0, &seed, true).is_err());
        assert!(check(&request, &wallet, 0, false, false).is_ok());
        assert!(check(&request, &wallet, 0, true, false).is_err());
        assert!(check(&request, &wallet, 0, false, true).is_err());
        assert!(check(&request, &wallet, 1, false, false).is_err());
    }

    /// The stored Mainnet connect keys decrypt only for the wallet they belong to.
    #[test]
    fn decrypts_stored_connect_keys_for_their_wallet() {
        let seed = [42; 32];
        let mut wallet = calculate_seed_fingerprint(&seed).unwrap();
        let cache_key = [9; 32];
        let derived = unsafe { derive_zcash_bonsai_connect_keys(seed.as_ptr() as _, 32, false) };
        let keys = unsafe { recover_c_char((*derived).data) };
        let blob =
            super::super::encrypt_ufvk_blob_with_magic(keys.as_bytes(), &cache_key, &[3; 16], "z3");
        let blob = convert_c_char(blob);
        let decrypted = unsafe {
            rust_decrypt_zcash_bonsai_connect_keys(
                blob,
                cache_key.as_ptr() as _,
                32,
                wallet.as_mut_ptr(),
            )
        };
        assert_eq!(unsafe { recover_c_char((*decrypted).data) }, keys);
        let reply = KeyReply::decode(&hex::decode(&keys).unwrap()).unwrap();
        assert_eq!(
            (reply.network, reply.start, reply.public_keys.len()),
            (Network::Main, 0, 2)
        );
        let mut other = [7; 32];
        let refused = unsafe {
            rust_decrypt_zcash_bonsai_connect_keys(
                blob,
                cache_key.as_ptr() as _,
                32,
                other.as_mut_ptr(),
            )
        };
        assert!(unsafe { (*refused).data.is_null() });
    }
}
