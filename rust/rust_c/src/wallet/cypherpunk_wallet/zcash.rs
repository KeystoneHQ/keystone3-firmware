use crate::common::ffi::CSliceFFI;
use crate::common::structs::ZcashKey;
use crate::common::types::{Ptr, PtrBytes, PtrString};
use crate::common::ur::{UREncodeResult, FRAGMENT_MAX_LENGTH_DEFAULT};
use crate::common::utils::{recover_c_array, recover_c_char};
use crate::extract_array;
use alloc::string::ToString;
use alloc::vec::Vec;
use alloc::{format, slice, vec};
use app_wallets::zcash::{generate_sync_ur, UFVKInfo};
use app_zcash_bonsai::{KeyReply, Network, PUBLIC_KEY_BYTES};
use ur_registry::bytes::Bytes;
use ur_registry::error::URError;
use ur_registry::traits::RegistryItem;
use ur_registry::zcash::zcash_accounts::ZcashAccounts;

/// Encodes the Zodl/Vizor connect QR. `bonsai_key`, when not null, is the hex of the
/// account's Bonsai connect key on Testnet when `testnet` is set and on Mainnet otherwise,
/// sent in a `ZBKR` key reply next to the device version.
#[no_mangle]
pub unsafe extern "C" fn get_connect_zcash_wallet_ur(
    seed_fingerprint: PtrBytes,
    seed_fingerprint_len: u32,
    zcash_keys: Ptr<CSliceFFI<ZcashKey>>,
    device_version: PtrString,
    bonsai_key: PtrString,
    testnet: bool,
) -> *mut UREncodeResult {
    if seed_fingerprint_len != 32 {
        return UREncodeResult::from(URError::UrEncodeError(format!(
            "zip-32 seed fingerprint length must be 32, current is {seed_fingerprint_len}"
        )))
        .c_ptr();
    }
    let seed_fingerprint = extract_array!(seed_fingerprint, u8, seed_fingerprint_len);
    let seed_fingerprint = match <[u8; 32]>::try_from(seed_fingerprint) {
        Ok(seed_fingerprint) => seed_fingerprint,
        Err(e) => return UREncodeResult::from(URError::UrEncodeError(e.to_string())).c_ptr(),
    };
    let keys = recover_c_array(zcash_keys);
    let ufvks: Vec<UFVKInfo> = keys
        .iter()
        .map(|v| {
            UFVKInfo::new(
                recover_c_char(v.key_text),
                recover_c_char(v.key_name),
                v.index,
            )
        })
        .collect();
    let version = if device_version.is_null() {
        None
    } else {
        Some(recover_c_char(device_version))
    };
    let bonsai_key = if bonsai_key.is_null() {
        None
    } else {
        let network = if testnet {
            Network::Test
        } else {
            Network::Main
        };
        match bonsai_connect_reply(seed_fingerprint, network, &recover_c_char(bonsai_key)) {
            Ok(reply) => Some(reply),
            Err(e) => return UREncodeResult::from(e).c_ptr(),
        }
    };
    let result = generate_sync_ur(ufvks, seed_fingerprint, version.as_deref(), bonsai_key);
    match result.map(|v| v.try_into()) {
        Ok(v) => match v {
            Ok(data) => UREncodeResult::encode(
                data,
                ZcashAccounts::get_registry_type().get_type(),
                FRAGMENT_MAX_LENGTH_DEFAULT,
            )
            .c_ptr(),
            Err(e) => UREncodeResult::from(e).c_ptr(),
        },
        Err(e) => UREncodeResult::from(e).c_ptr(),
    }
}

/// The `ZBKR` key reply for `key_hex`, the public key of Bonsai receiver 0 of account 0 on
/// `network` for this seed.
fn bonsai_connect_reply(
    seed_fingerprint: [u8; 32],
    network: Network,
    key_hex: &str,
) -> Result<Vec<u8>, URError> {
    match hex::decode(key_hex) {
        Ok(key) if key.len() == PUBLIC_KEY_BYTES => Ok(KeyReply {
            seed_fingerprint,
            network,
            account: 0,
            start: 0,
            public_keys: vec![key],
        }
        .encode()),
        _ => Err(URError::UrEncodeError("invalid Bonsai key".to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The reply names the seed, the network, account 0 and receiver 0 with the key. A key of
    /// the wrong length is refused.
    #[test]
    fn wraps_the_stored_key_in_a_key_reply() {
        let key = [7u8; PUBLIC_KEY_BYTES];
        for network in [Network::Main, Network::Test] {
            let reply = bonsai_connect_reply([1; 32], network, &hex::encode(key)).unwrap();
            let reply = KeyReply::decode(&reply).unwrap();
            assert_eq!(
                (
                    reply.seed_fingerprint,
                    reply.network,
                    reply.account,
                    reply.start
                ),
                ([1; 32], network, 0, 0)
            );
            assert_eq!(reply.public_keys, vec![key.to_vec()]);
        }
        assert!(bonsai_connect_reply([1; 32], Network::Main, &hex::encode(&key[1..])).is_err());
    }
}
