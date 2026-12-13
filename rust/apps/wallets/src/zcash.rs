use alloc::string::{String, ToString};

use alloc::vec;
use alloc::vec::Vec;

use app_utils::impl_public_struct;
use ur_registry::{
    error::URResult,
    zcash::{
        zcash_accounts::ZcashAccounts, zcash_unified_full_viewing_key::ZcashUnifiedFullViewingKey,
    },
};

impl_public_struct!(UFVKInfo {
    key_text: String,
    key_name: String,
    index: u32
});

/// Builds the `zcash-accounts` export. `bonsai_keys`, when given, is the account's
/// `ZBKR` key reply, which moves the device version into the extensions map.
pub fn generate_sync_ur(
    key_infos: Vec<UFVKInfo>,
    seed_fingerprint: [u8; 32],
    device_version: Option<&str>,
    bonsai_keys: Option<Vec<u8>>,
) -> URResult<ZcashAccounts> {
    let keys = key_infos
        .iter()
        .map(|info| {
            Ok(ZcashUnifiedFullViewingKey::new(
                info.key_text.clone(),
                info.index,
                Some(info.key_name.clone()),
            ))
        })
        .collect::<URResult<Vec<ZcashUnifiedFullViewingKey>>>()?;
    let mut accounts = ZcashAccounts::new(seed_fingerprint.to_vec(), keys);
    if let Some(version) = device_version {
        accounts.set_device_version(version.to_string());
    }
    if let Some(keys) = bonsai_keys {
        accounts.set_bonsai_keys(vec![keys]);
    }
    Ok(accounts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;
    use alloc::vec;

    #[test]
    fn test_generate_sync_ur_preserves_device_version() {
        let seed_fingerprint = [1u8; 32];
        let key_infos = vec![
            UFVKInfo {
                key_text: "uview1vmle95235860km865468566554".to_string(),
                key_name: "Account 0".to_string(),
                index: 0,
            },
            UFVKInfo {
                key_text: "uview1vmle95235860km865468566555".to_string(),
                key_name: "Account 1".to_string(),
                index: 1,
            },
        ];

        let result = generate_sync_ur(key_infos, seed_fingerprint, Some("1.2.3"), None);
        assert!(result.is_ok());

        let accounts = result.unwrap();
        let cbor: Vec<u8> = accounts.try_into().unwrap();
        let decoded = ZcashAccounts::try_from(cbor).unwrap();

        assert_eq!(decoded.get_device_version(), Some("1.2.3".to_string()));
    }

    #[test]
    fn test_generate_sync_ur_carries_bonsai_keys() {
        let key_infos = vec![UFVKInfo {
            key_text: "uview1vmle95235860km865468566554".to_string(),
            key_name: "Account 0".to_string(),
            index: 0,
        }];

        let accounts =
            generate_sync_ur(key_infos, [1u8; 32], Some("1.2.3"), Some(vec![0xaa])).unwrap();
        let cbor: Vec<u8> = accounts.try_into().unwrap();
        let decoded = ZcashAccounts::try_from(cbor).unwrap();

        assert_eq!(decoded.get_device_version(), Some("1.2.3".to_string()));
        assert_eq!(decoded.get_bonsai_keys(), vec![vec![0xaa]]);
    }
}
