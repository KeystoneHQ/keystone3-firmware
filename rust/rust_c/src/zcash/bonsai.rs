//! Bonsai key requests travel in a `zcash-pczt` UR, so they use the cypherpunk Zcash
//! review and signing screens. The check, parse and sign calls hand a payload that starts
//! with [`KeyRequest::MAGIC`] to these helpers, which decode it again at each step.

use super::structs::DisplayPczt;
use crate::common::utils::convert_c_char;
use alloc::{format, string::String, vec::Vec};
use app_zcash::{errors::ZcashError, pczt::structs::ParsedPczt};
use app_zcash_bonsai::{Error, KeyRequest, Network};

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
    full_seed(short_seed)?;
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
/// Like [`check`], it refuses a request over USB or from a short seed.
pub(super) fn sign(
    data: &[u8],
    wallet: &[u8; 32],
    account: u32,
    seed: &[u8],
    over_usb: bool,
    short_seed: bool,
) -> Result<Vec<u8>, ZcashError> {
    by_qr(over_usb)?;
    full_seed(short_seed)?;
    key_request(data, wallet, account)?
        .derive(seed)
        .map_err(refused)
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

/// Refuses a request from a seed with under 256 bits of entropy. See [`check`] for why.
fn full_seed(short_seed: bool) -> Result<(), ZcashError> {
    if short_seed {
        return Err(ZcashError::InvalidDataError(
            "Bonsai needs a seed with 256 bits of entropy, such as a 24-word mnemonic".into(),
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
        let reply =
            KeyReply::decode(&sign(&request, &wallet, 0, &seed, false, false).unwrap()).unwrap();
        assert_eq!((reply.network, reply.start), (Network::Main, 3));
        assert_eq!(reply.public_keys.len(), 2);
        assert!(sign(&request, &wallet, 0, &seed, true, false).is_err());
        assert!(sign(&request, &wallet, 0, &seed, false, true).is_err());
        assert!(check(&request, &wallet, 0, false, false).is_ok());
        assert!(check(&request, &wallet, 0, true, false).is_err());
        assert!(check(&request, &wallet, 0, false, true).is_err());
        assert!(check(&request, &wallet, 1, false, false).is_err());
    }
}
