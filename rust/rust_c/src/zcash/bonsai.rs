//! Bonsai payments and key requests travel in a `zcash-pczt` UR, so they use the
//! cypherpunk Zcash review and signing screens. The check, parse and sign calls hand a
//! payload that starts with [`Request::MAGIC`] or [`KeyRequest::MAGIC`] to these helpers,
//! which decode it again at each step.

use super::structs::DisplayPczt;
use crate::common::utils::convert_c_char;
use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use app_zcash::{
    errors::ZcashError,
    pczt::structs::{ParsedFrom, ParsedOrchard, ParsedPczt, ParsedTo, ParsedTransparent},
};
use app_zcash_bonsai::{
    Error, KeyRequest, LegacyKeys, Network, Request, Reviewed, ReviewedCoin, ReviewedPool,
    REPLY_CAPACITY,
};
use bitcoin::secp256k1::{Message, Secp256k1};
use keystore::algorithms::secp256k1::{get_private_key_by_seed, get_public_key_by_seed};

/// Whether a `zcash-pczt` payload is a Bonsai request rather than a PCZT.
pub(super) fn handles(data: &[u8]) -> bool {
    data.starts_with(Request::MAGIC) || data.starts_with(KeyRequest::MAGIC)
}

/// Checks the request against the device's Zcash account, whose seed fingerprint is
/// `wallet`, without the seed. Bonsai requests come by QR only: over USB the device checks
/// and signs on tasks with smaller stacks than the Bonsai code needs.
pub(super) fn check(
    data: &[u8],
    wallet: &[u8; 32],
    account: u32,
    over_usb: bool,
) -> Result<(), ZcashError> {
    by_qr(over_usb)?;
    if data.starts_with(KeyRequest::MAGIC) {
        key_request(data, wallet, account).map(|_| ())
    } else {
        review(data, wallet, account).map(|_| ())
    }
}

/// The request in the form of the Zcash transaction screen, under its network. A payment
/// lists the coins it spends under "From" and every output under "To". A key request names
/// the receivers whose keys it shares.
pub(super) fn display(
    data: &[u8],
    wallet: &[u8; 32],
    account: u32,
) -> Result<DisplayPczt, ZcashError> {
    if data.starts_with(KeyRequest::MAGIC) {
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
        return Ok(display);
    }
    let reviewed = review(data, wallet, account)?;
    let review = reviewed.review();
    let from = review
        .inputs
        .iter()
        .map(|input| {
            ParsedFrom::new(
                Some(input.address.clone()),
                zec(input.amount_zat),
                input.amount_zat,
                false,
            )
        })
        .collect();
    let to = |output: &ReviewedCoin| {
        ParsedTo::new(
            output.address.clone(),
            zec(output.amount_zat),
            output.amount_zat,
            false,
            false,
            output.memo.clone(),
            false,
        )
    };
    let transparent = (!review.inputs.is_empty() || !review.outputs.is_empty())
        .then(|| ParsedTransparent::new(from, review.outputs.iter().map(to).collect()));
    let shielded = |pool: &ReviewedPool| {
        (!pool.inputs.is_empty() || !pool.outputs.is_empty()).then(|| {
            let from = pool
                .inputs
                .iter()
                .map(|&value| ParsedFrom::new(None, zec(value), value, false))
                .collect();
            ParsedOrchard::new(from, pool.outputs.iter().map(to).collect())
        })
    };
    let mut display = DisplayPczt::from(&ParsedPczt::new(
        transparent,
        shielded(&review.orchard),
        shielded(&review.ironwood),
        zec(review.total_zat),
        zec(review.fee_zat),
        false,
    ));
    display.bonsai_network = convert_c_char(network_name(review.network).into());
    Ok(display)
}

/// Checks the request again and answers it with `seed`: a signed PCZT for a payment, or
/// the public keys for a key request. Like [`check`], it refuses a request over USB.
pub(super) fn sign(
    data: &[u8],
    wallet: &[u8; 32],
    account: u32,
    seed: &[u8],
    over_usb: bool,
) -> Result<Vec<u8>, ZcashError> {
    by_qr(over_usb)?;
    if data.starts_with(KeyRequest::MAGIC) {
        return key_request(data, wallet, account)?
            .derive(seed)
            .map_err(refused);
    }
    review(data, wallet, account)?
        .sign(seed, &mut SeedKeys(seed), &mut app_zcash::DeviceRng)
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

/// Decodes a payment and reviews it for `account`.
fn review(data: &[u8], wallet: &[u8; 32], account: u32) -> Result<Reviewed, ZcashError> {
    let request = Request::decode(data).map_err(refused)?;
    if request.account != account {
        return Err(refused(Error::Key));
    }
    request.review(wallet, REPLY_CAPACITY).map_err(refused)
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

/// Legacy keys derived by the keystore, which owns the firmware's secp256k1.
struct SeedKeys<'a>(&'a [u8]);

impl LegacyKeys for SeedKeys<'_> {
    fn public_key(&mut self, path: &str) -> Option<[u8; 33]> {
        get_public_key_by_seed(self.0, &path.to_string())
            .ok()
            .map(|key| key.serialize())
    }

    fn sign(&mut self, path: &str, digest: [u8; 32]) -> Option<Vec<u8>> {
        let key = get_private_key_by_seed(self.0, &path.to_string()).ok()?;
        let signature = Secp256k1::signing_only().sign_ecdsa(&Message::from_digest(digest), &key);
        Some(signature.serialize_der().to_vec())
    }
}

/// Formats zatoshis as ZEC without rounding, dropping trailing zeros.
fn zec(zat: u64) -> String {
    let fraction = format!("{:08}", zat % 100_000_000);
    let fraction = fraction.trim_end_matches('0');
    if fraction.is_empty() {
        format!("{} ZEC", zat / 100_000_000)
    } else {
        format!("{}.{fraction} ZEC", zat / 100_000_000)
    }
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
    /// with that many keys. One for another account or over USB is refused.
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
        assert!(check(&request, &wallet, 0, false).is_ok());
        assert!(check(&request, &wallet, 0, true).is_err());
        assert!(check(&request, &wallet, 1, false).is_err());
    }

    /// The seed and wallet fingerprint the payment fixtures were built for.
    fn payment_seed() -> ([u8; 32], [u8; 32]) {
        let mut seed = [42; 32];
        seed[..4].copy_from_slice(&110u32.to_le_bytes());
        (seed, calculate_seed_fingerprint(&seed).unwrap())
    }

    /// A request to sign `envelope`, which spends `coins` coins of the device's key 0.
    fn payment(envelope: &[u8], coins: usize, wallet: [u8; 32]) -> Vec<u8> {
        Request {
            envelope: envelope.to_vec(),
            network: Network::Test,
            seed_fingerprint: wallet,
            account: 0,
            legacy_keys: vec![],
            pq_keys: vec![0; coins],
        }
        .encode()
    }

    /// A payment shows its network, the amount it sends, the fee, the coin it spends and
    /// each output. Its signature leaves in the reply.
    #[test]
    fn shows_and_signs_a_payment() {
        let (seed, wallet) = payment_seed();
        let envelope = include_bytes!("../../../apps/zcash_bonsai/tests/fixtures/one_coin.pczt");
        let request = payment(envelope, 1, wallet);
        assert!(handles(&request));
        let display = display(&request, &wallet, 0).unwrap();
        unsafe {
            assert_eq!(recover_c_char(display.bonsai_network), "Testnet");
            assert_eq!(recover_c_char(display.total_transfer_value), "0.0395 ZEC");
            assert_eq!(recover_c_char(display.fee_value), "0.0005 ZEC");
            let transparent = &*display.transparent;
            assert_eq!((*transparent.from).size, 1);
            assert_eq!(
                recover_c_char((*(*transparent.from).data).value),
                "0.04 ZEC"
            );
            assert_eq!((*transparent.to).size, 2);
            display.free();
        }
        let reply = sign(&request, &wallet, 0, &seed, false).unwrap();
        assert!(reply.len() > envelope.len());
        assert!(check(&request, &wallet, 1, false).is_err());
    }

    /// The QR review keeps the two shielded pools separate, including Orchard change.
    #[test]
    fn shows_and_signs_a_migration() {
        let (seed, wallet) = payment_seed();
        let envelope =
            include_bytes!("../../../apps/zcash_bonsai/tests/fixtures/orchard_to_ironwood.pczt");
        let request = payment(envelope, 0, wallet);
        assert!(check(&request, &wallet, 0, true).is_err());
        check(&request, &wallet, 0, false).unwrap();
        let display = display(&request, &wallet, 0).unwrap();
        unsafe {
            assert_eq!(recover_c_char(display.bonsai_network), "Testnet");
            assert_eq!(recover_c_char(display.total_transfer_value), "0.0068 ZEC");
            assert_eq!(recover_c_char(display.fee_value), "0.0002 ZEC");
            assert!(display.transparent.is_null());
            let orchard = &*display.orchard;
            assert_eq!((*orchard.from).size, 1);
            assert_eq!(recover_c_char((*(*orchard.from).data).value), "0.007 ZEC");
            assert_eq!((*orchard.to).size, 1);
            assert_eq!(recover_c_char((*(*orchard.to).data).value), "0.001 ZEC");
            let ironwood = &*display.ironwood;
            assert_eq!((*ironwood.from).size, 0);
            assert_eq!((*ironwood.to).size, 1);
            let output = &*(*ironwood.to).data;
            assert_eq!(recover_c_char(output.value), "0.0058 ZEC");
            assert_eq!(recover_c_char(output.memo), "v7 payment");
            assert!(!output.is_change && !output.is_mine);
            display.free();
        }
        let reply = sign(&request, &wallet, 0, &seed, false).unwrap();
        assert!(reply.len() > envelope.len());
    }

    #[test]
    fn formats_zatoshis_exactly() {
        assert_eq!(zec(0), "0 ZEC");
        assert_eq!(zec(53_000), "0.00053 ZEC");
        assert_eq!(zec(3_847_000), "0.03847 ZEC");
        assert_eq!(zec(2_100_000_000_000_001), "21000000.00000001 ZEC");
    }
}
