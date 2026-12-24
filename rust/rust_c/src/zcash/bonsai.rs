//! Bonsai payments and key requests travel in a `zcash-pczt` UR, so they use the
//! cypherpunk Zcash review and signing screens. The check, parse and sign calls hand a
//! payload that starts with [`Request::MAGIC`] or [`KeyRequest::MAGIC`] to these helpers,
//! which decode it again at each step.

use super::structs::DisplayPczt;
use super::ZcashAddressVerification;
use crate::common::{
    structs::SimpleResponse,
    types::{PtrBytes, PtrString},
    utils::{check_recover_c_char_lossy, convert_c_char},
};
use crate::extract_array;
use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use app_zcash::{
    errors::ZcashError,
    pczt::parse::ShieldedViewingKeys,
    pczt::structs::{ParsedFrom, ParsedOrchard, ParsedPczt, ParsedTo, ParsedTransparent},
};
use app_zcash_bonsai::{
    check_vault_address, derive_regular_key, Error, KeyRequest, LegacyKeys, Network, Request,
    Review, Reviewed, ReviewedCoin, ReviewedPool, Vault, VaultCheck, REPLY_CAPACITY,
};
use bitcoin::secp256k1::{Message, Secp256k1};
use cty::c_char;
use keystore::algorithms::secp256k1::{get_private_key_by_seed, get_public_key_by_seed};
use zcash_vendor::{
    orchard::Address, zcash_keys::keys::UnifiedFullViewingKey,
    zcash_protocol::consensus::Network as ChainNetwork,
};

/// Whether a `zcash-pczt` payload is a Bonsai request rather than a PCZT.
pub(super) fn handles(data: &[u8]) -> bool {
    data.starts_with(Request::MAGIC) || data.starts_with(KeyRequest::MAGIC)
}

fn shielded_pool(
    pool: &ReviewedPool,
    keys: Option<&ShieldedViewingKeys>,
    total: &mut u64,
) -> Result<Option<ParsedOrchard>, ZcashError> {
    if pool.inputs.is_empty() && pool.outputs.is_empty() {
        return Ok(None);
    }
    let from = pool
        .inputs
        .iter()
        .map(|&value| ParsedFrom::new(None, zec(value), value, false))
        .collect();
    let mut to = Vec::with_capacity(pool.outputs.len());
    for output in &pool.outputs {
        let scope = if let Some(keys) = keys {
            let receiver = output
                .shielded_receiver
                .as_deref()
                .and_then(|raw| Option::<Address>::from(Address::from_raw_address_bytes(raw)))
                .ok_or_else(|| ZcashError::InvalidPczt("Invalid shielded receiver".into()))?;
            keys.scope(&receiver)
        } else {
            None
        };
        let parsed = ParsedTo::shielded(
            scope,
            || output.address.clone(),
            zec(output.amount_zat),
            output.amount_zat,
            false,
            output.memo.clone(),
        );
        if parsed.get_is_change() {
            *total = total
                .checked_sub(output.amount_zat)
                .ok_or_else(|| ZcashError::InvalidPczt("Change exceeds output total".into()))?;
        }
        to.push(parsed);
    }
    Ok(Some(ParsedOrchard::new(from, to)))
}

fn check_request_policy(
    data: &[u8],
    over_usb: bool,
    short_seed: bool,
    passphrase_wallet: bool,
) -> Result<(), ZcashError> {
    by_qr(over_usb)?;
    full_seed(short_seed)?;
    if passphrase_wallet && data.starts_with(KeyRequest::MAGIC) {
        return Err(ZcashError::BonsaiPassphraseKeyRequest);
    }
    Ok(())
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
    passphrase_wallet: bool,
) -> Result<(), ZcashError> {
    check_request_policy(data, over_usb, short_seed, passphrase_wallet)?;
    if data.starts_with(KeyRequest::MAGIC) {
        key_request(data, wallet, account).map(|_| ())
    } else {
        review(data, wallet, account).map(|_| ())
    }
}

/// The request in the form of the Zcash transaction screen, under its network. A payment
/// lists the coins it spends under "From" and every output under "To". It uses the
/// the device's vault. A key request names the receivers whose keys it shares.
pub(super) fn display(
    data: &[u8],
    wallet: &[u8; 32],
    account: u32,
    mainnet_ufvk: &str,
    vault_key: Option<&str>,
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
            false,
        ));
        display.bonsai_network = convert_c_char(network_name(request.network).into());
        display.bonsai_keys = convert_c_char(format!(
            "Share the public keys of receivers {} to {last} of account {} with the wallet.",
            request.start, request.account
        ));
        return Ok(display);
    }
    let mut reviewed = review(data, wallet, account)?;
    if let Some(vault) = vault_key.and_then(|key| vault(key).ok()) {
        reviewed.mark_vault(&vault);
    }
    if reviewed.review().network == Network::Main {
        let key = core::cell::OnceCell::new();
        reviewed.mark_legacy_outputs(|scope, index| {
            use zcash_vendor::transparent::keys::{NonHardenedChildIndex, TransparentKeyScope};
            let account = key
                .get_or_init(|| {
                    UnifiedFullViewingKey::decode(&ChainNetwork::MainNetwork, mainnet_ufvk)
                        .ok()?
                        .p2pkh()
                        .cloned()
                })
                .as_ref()?;
            account
                .derive_address_pubkey(
                    TransparentKeyScope::custom(scope)?,
                    NonHardenedChildIndex::from_index(index)?,
                )
                .ok()
                .map(|key| key.serialize())
        });
    }
    display_payment(reviewed.review(), mainnet_ufvk)
}

fn display_payment(review: &Review, mainnet_ufvk: &str) -> Result<DisplayPczt, ZcashError> {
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
    let transparent = (!review.inputs.is_empty() || !review.outputs.is_empty()).then(|| {
        let outputs = review
            .outputs
            .iter()
            .map(|output| {
                ParsedTo::new(
                    output.address.clone(),
                    zec(output.amount_zat),
                    output.amount_zat,
                    output.change,
                    false,
                    output.memo.clone(),
                    output.mine,
                )
            })
            .collect();
        ParsedTransparent::new(from, outputs)
    });
    let mut total = review.total_zat;
    let keys = if review.network == Network::Main
        && (!review.orchard.outputs.is_empty() || !review.ironwood.outputs.is_empty())
    {
        let ufvk = UnifiedFullViewingKey::decode(&ChainNetwork::MainNetwork, mainnet_ufvk)
            .map_err(|_| ZcashError::InvalidDataError("Invalid Zcash viewing key".into()))?;
        let fvk = ufvk
            .orchard()
            .ok_or_else(|| ZcashError::InvalidDataError("Missing Orchard viewing key".into()))?;
        Some(ShieldedViewingKeys::new(fvk))
    } else {
        None
    };
    let orchard = shielded_pool(&review.orchard, keys.as_ref(), &mut total)?;
    let ironwood = shielded_pool(&review.ironwood, keys.as_ref(), &mut total)?;
    let mut display = DisplayPczt::from(&ParsedPczt::new(
        transparent,
        orchard,
        ironwood,
        zec(total),
        zec(review.fee_zat),
        false,
        review.unknown_upgrade,
    ));
    display.bonsai_network = convert_c_char(network_name(review.network).into());
    Ok(display)
}

/// Checks the request again and answers it with `seed`: a signed PCZT for a payment, or
/// the public keys for a key request. Like [`check`], it refuses a request over USB or from
/// a short seed.
pub(super) fn sign(
    data: &[u8],
    wallet: &[u8; 32],
    account: u32,
    seed: &[u8],
    over_usb: bool,
    short_seed: bool,
    passphrase_wallet: bool,
) -> Result<Vec<u8>, ZcashError> {
    check_request_policy(data, over_usb, short_seed, passphrase_wallet)?;
    if data.starts_with(KeyRequest::MAGIC) {
        return key_request(data, wallet, account)?
            .derive(seed)
            .map_err(refused);
    }
    review(data, wallet, account)?
        .sign(seed, &mut SeedKeys(seed), &mut app_zcash::DeviceRng)
        .map_err(refused)
}

/// Derives the public key of the vault, Bonsai receiver 0 of account 0 on Mainnet, and
/// returns its hex. The device stores it with the account's public info, only for a seed
/// with 256 bits of entropy, to show and check the vault without the seed. A wiped
/// (all-zero) seed is refused.
#[no_mangle]
pub unsafe extern "C" fn derive_zcash_bonsai_vault_key(
    seed: PtrBytes,
    seed_len: u32,
) -> *mut SimpleResponse<c_char> {
    let seed = extract_array!(seed, u8, seed_len as usize);
    let key = if seed.iter().all(|b| *b == 0) {
        Err(ZcashError::InvalidDataError("the seed was wiped".into()))
    } else {
        derive_regular_key(seed, Network::Main, 0, 0).map_err(refused)
    };
    match key {
        Ok(key) => {
            SimpleResponse::success(convert_c_char(hex::encode(key.public_key()))).simple_c_ptr()
        }
        Err(e) => SimpleResponse::from(e).simple_c_ptr(),
    }
}

/// The Mainnet vault whose key is `key_hex`, the hex public key the device stores.
fn vault(key_hex: &str) -> Result<Vault, ZcashError> {
    let key = hex::decode(key_hex)
        .map_err(|_| ZcashError::InvalidDataError("the vault key isn't hex".into()))?;
    Vault::new(Network::Main, &key).map_err(refused)
}

/// The vault address for `vault_key`, the hex public key the device stores for the vault.
#[no_mangle]
pub unsafe extern "C" fn zcash_bonsai_vault_address(
    vault_key: PtrString,
) -> *mut SimpleResponse<c_char> {
    let (_, key) = check_recover_c_char_lossy(vault_key);
    match vault(&key) {
        Ok(vault) => SimpleResponse::success(convert_c_char(vault.address())).simple_c_ptr(),
        Err(e) => SimpleResponse::from(e).simple_c_ptr(),
    }
}

/// Checks `text`, a scanned Mainnet PQ address, against the vault whose stored key is
/// `vault_key`, if the device has one.
pub(super) fn verify_vault(vault_key: Option<&str>, text: &str) -> ZcashAddressVerification {
    use ZcashAddressVerification::*;
    let vault = vault_key.and_then(|key| vault(key).ok());
    match check_vault_address(Network::Main, vault.as_ref(), text) {
        VaultCheck::Owned => ZcashVaultOwned,
        VaultCheck::NotOwned => ZcashVaultNotOwned,
        VaultCheck::Unsupported => ZcashAddressUnsupported,
        VaultCheck::Unavailable => ZcashVaultUnavailable,
        VaultCheck::Invalid => ZcashAddressInvalid,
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

/// Refuses a request from a seed with under 256 bits of entropy. See [`check`] for why.
fn full_seed(short_seed: bool) -> Result<(), ZcashError> {
    if short_seed {
        return Err(ZcashError::BonsaiInsufficientEntropy);
    }
    Ok(())
}

fn review(data: &[u8], wallet: &[u8; 32], account: u32) -> Result<Reviewed, ZcashError> {
    let request = Request::decode(data).map_err(refused)?;
    if request.account != account {
        return Err(refused(Error::Key));
    }
    let reviewed = request.review(wallet, REPLY_CAPACITY).map_err(refused)?;
    if height(reviewed.review()) > MAX_HEIGHT {
        return Err(ZcashError::InvalidPczt(
            "Bonsai request refused: its review is too long for the screen".into(),
        ));
    }
    Ok(reviewed)
}

/// The tallest review, in pixels, that the screen lays out in full. The review stacks its
/// rows in one container, and LVGL, built without `LV_USE_LARGE_COORD`, reads a position
/// or height above `LV_COORD_MAX` as a special value, so rows past it overlap or vanish.
const MAX_HEIGHT: usize = 8191;
/// The line height of the review font in the interface language with the tallest one.
const LINE: usize = 30;
/// The width that the review wraps an address, memo or item value at.
const ROW_WIDTH: usize = 360;
/// The unknown upgrade notice and the gap below it, at the six lines its longest translation
/// wraps to.
const NOTICE: usize = 92 + 6 * LINE + 16;

/// An upper bound on the height of `review` in pixels, as `GuiZcashOverviewWithDataAndHeight`
/// lays it out in any interface language. The network, amount and fee items are 62 px each,
/// plus their value's lines when it wraps under the title, and 16 px apart. Each pool's
/// section follows. An output's row wraps its address and then its memo, and a shielded
/// input's shows `<shielded>` on one line. An unknown upgrade puts its notice on top.
fn height(review: &Review) -> usize {
    let items: usize = [
        network_name(review.network).into(),
        zec(review.total_zat),
        zec(review.fee_zat),
    ]
    .iter()
    .map(|value| 16 + 62 + LINE * lines(value))
    .sum();
    let output = |coin: &ReviewedCoin| {
        let memo = coin.memo.as_ref();
        lines(&coin.address) + memo.map_or(0, |memo| lines(&format!("Memo: {memo}")))
    };
    let transparent = review.inputs.iter().map(|coin| lines(&coin.address));
    let shielded = |pool: &ReviewedPool| {
        let inputs = pool.inputs.iter().map(|_| 1);
        section(inputs.chain(pool.outputs.iter().map(output)))
    };
    let notice = if review.unknown_upgrade { NOTICE } else { 0 };
    notice
        + items
        + section(transparent.chain(review.outputs.iter().map(output)))
        + shielded(&review.orchard)
        + shielded(&review.ironwood)
}

/// An upper bound on the height of a pool's section whose rows wrap to `rows` lines each, or
/// 0 without rows, since the screen then leaves the pool out. Its label sits 24 px below the
/// item before it, then the From and To lists, each 24 px below with 16 px padding above and
/// below and a 30 px title. A row is a 16 px margin and a 30 px line for its index and
/// amount, above its wrapped text.
fn section(rows: impl Iterator<Item = usize>) -> usize {
    let rows: usize = rows.map(|lines| 16 + 30 + LINE * lines).sum();
    if rows == 0 {
        return 0;
    }
    24 + LINE + 2 * (24 + 16 + 30 + 16) + rows
}

/// An upper bound on the lines a review label wraps `text` into. LVGL starts a line at each
/// `\n` or `\r`, and otherwise when the next glyph or word doesn't fit the row. So a line it
/// breaks inside a word is wider than the row less one glyph, as every line of an address
/// is, since it has no break characters. A line it breaks before a word can be shorter, but
/// the next line starts with that word, so any two lines in a row are together that wide.
fn lines(text: &str) -> usize {
    text.split(['\n', '\r'])
        .map(|line| {
            let width: usize = line.chars().map(glyph_width).sum();
            let filled = ROW_WIDTH - line.chars().map(glyph_width).max().unwrap_or(0);
            let lines_per_fill = if line.bytes().all(|b| b.is_ascii_alphanumeric()) {
                1
            } else {
                2
            };
            1 + lines_per_fill * (width / filled)
        })
        .sum()
}

/// The widest the review font draws `c`, in pixels, in any interface language. Every glyph,
/// with kerning, and the placeholder for a missing one is at most 22 px, except the icons
/// that the English font draws at U+1F00 to U+1F09.
fn glyph_width(c: char) -> usize {
    if ('\u{1F00}'..='\u{1F09}').contains(&c) {
        103
    } else {
        22
    }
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
        let mut key = get_private_key_by_seed(self.0, &path.to_string()).ok()?;
        let signature = Secp256k1::signing_only().sign_ecdsa(&Message::from_digest(digest), &key);
        // secp256k1's `SecretKey` has no `Zeroize`, so wipe this copy by hand.
        key.non_secure_erase();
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
    use crate::common::{errors::ErrorCodes, free::Free, utils::recover_c_char};
    use app_zcash_bonsai::KeyReply;
    use keystore::algorithms::zcash::calculate_seed_fingerprint;
    use zcash_vendor::zip32::Scope;

    /// The vault key is the key a key request gets for receiver 0 of account 0 on Mainnet,
    /// so the stored key matches what the device signs for. A wiped seed gets none.
    #[test]
    fn derives_the_vault_key() {
        let seed = [42; 32];
        let response = unsafe { derive_zcash_bonsai_vault_key(seed.as_ptr() as _, 32) };
        let key = hex::decode(unsafe { recover_c_char((*response).data) }).unwrap();
        let request = KeyRequest {
            seed_fingerprint: calculate_seed_fingerprint(&seed).unwrap(),
            network: Network::Main,
            account: 0,
            start: 0,
            count: 1,
        };
        let reply = KeyReply::decode(&request.derive(&seed).unwrap()).unwrap();
        assert_eq!(reply.public_keys, vec![key]);
        let wiped = [0u8; 64];
        let refused = unsafe { derive_zcash_bonsai_vault_key(wiped.as_ptr() as _, 64) };
        assert!(unsafe { (*refused).data.is_null() });
    }

    /// The stored key gives the software wallet's vault address, which verifies as the
    /// vault. Another key's address doesn't, and without a key nothing does.
    #[test]
    fn shows_and_verifies_the_vault() {
        let seed = [42; 32];
        let key = unsafe { derive_zcash_bonsai_vault_key(seed.as_ptr() as _, 32) };
        let key = unsafe { recover_c_char((*key).data) };
        let address = unsafe { zcash_bonsai_vault_address(convert_c_char(key.clone())) };
        let address = unsafe { recover_c_char((*address).data) };
        let expected = Vault::new(
            Network::Main,
            &derive_regular_key(&seed, Network::Main, 0, 0)
                .unwrap()
                .public_key(),
        )
        .unwrap()
        .address();
        assert_eq!(address, expected);
        assert!(matches!(
            verify_vault(Some(&key), &address),
            ZcashAddressVerification::ZcashVaultOwned
        ));
        let other = Vault::new(
            Network::Main,
            &derive_regular_key(&seed, Network::Main, 0, 1)
                .unwrap()
                .public_key(),
        )
        .unwrap()
        .address();
        assert!(matches!(
            verify_vault(Some(&key), &other),
            ZcashAddressVerification::ZcashVaultNotOwned
        ));
        assert!(matches!(
            verify_vault(None, &address),
            ZcashAddressVerification::ZcashVaultUnavailable
        ));
    }

    /// A key request for the device's account shows its network and range, and is answered
    /// with that many keys. One for another account, over USB or from a short seed is
    /// refused.
    #[test]
    fn passphrase_wallet_refuses_scanned_keys_but_allows_payments() {
        let seed = [42; 32];
        let wallet = calculate_seed_fingerprint(&seed).unwrap();
        for network in [Network::Main, Network::Test] {
            let request = KeyRequest {
                seed_fingerprint: wallet,
                network,
                account: 0,
                start: 0,
                count: 1,
            }
            .encode();
            assert_eq!(
                check(&request, &wallet, 0, false, false, true),
                Err(ZcashError::BonsaiPassphraseKeyRequest)
            );
            assert_eq!(
                sign(&request, &wallet, 0, &seed, false, false, true),
                Err(ZcashError::BonsaiPassphraseKeyRequest)
            );
        }
        assert!(check_request_policy(Request::MAGIC, false, false, true).is_ok());
    }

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
        let display = display(&request, &wallet, 0, "", None).unwrap();
        unsafe {
            assert_eq!(recover_c_char(display.bonsai_network), "Mainnet");
            assert_eq!(
                recover_c_char(display.bonsai_keys),
                "Share the public keys of receivers 3 to 4 of account 0 with the wallet."
            );
            display.free();
        }
        let reply =
            KeyReply::decode(&sign(&request, &wallet, 0, &seed, false, false, false).unwrap())
                .unwrap();
        assert_eq!((reply.network, reply.start), (Network::Main, 3));
        assert_eq!(reply.public_keys.len(), 2);
        assert!(sign(&request, &wallet, 0, &seed, true, false, false).is_err());
        assert!(sign(&request, &wallet, 0, &seed, false, true, false).is_err());
        assert!(check(&request, &wallet, 0, false, false, false).is_ok());
        assert!(check(&request, &wallet, 0, true, false, false).is_err());
        let error = check(&request, &wallet, 0, false, true, false).unwrap_err();
        assert_eq!(error, ZcashError::BonsaiInsufficientEntropy);
        assert_eq!(
            ErrorCodes::from(&error) as u32,
            ErrorCodes::ZcashBonsaiInsufficientEntropy as u32
        );
        assert!(check(&request, &wallet, 1, false, false, false).is_err());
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
    /// Its signature leaves in the reply, and a short seed can't sign it.
    #[test]
    fn shows_and_signs_a_payment() {
        let (seed, wallet) = payment_seed();
        let envelope = include_bytes!("../../../apps/zcash_bonsai/tests/fixtures/one_coin.pczt");
        let request = payment(envelope, 1, wallet);
        assert!(handles(&request));
        let display = display(&request, &wallet, 0, "", None).unwrap();
        unsafe {
            assert_eq!(recover_c_char(display.bonsai_network), "Testnet");
            assert_eq!(recover_c_char(display.total_transfer_value), "0.001 ZEC");
            assert_eq!(recover_c_char(display.fee_value), "0.0005 ZEC");
            let transparent = &*display.transparent;
            assert_eq!((*transparent.from).size, 1);
            assert_eq!(
                recover_c_char((*(*transparent.from).data).value),
                "0.04 ZEC"
            );
            assert_eq!((*transparent.to).size, 2);
            assert!(!(*(*transparent.to).data).is_mine);
            let change = &*(*transparent.to).data.add(1);
            assert!(change.is_mine && change.is_change);
            assert_eq!(
                recover_c_char(change.address),
                recover_c_char((*(*transparent.from).data).address)
            );
            display.free();
        }
        let reply = sign(&request, &wallet, 0, &seed, false, false, false).unwrap();
        assert!(reply.len() > envelope.len());
        assert!(check(&request, &wallet, 1, false, false, false).is_err());
        assert_eq!(
            check(&request, &wallet, 0, false, true, false).unwrap_err(),
            ZcashError::BonsaiInsufficientEntropy
        );
        assert_eq!(
            sign(&request, &wallet, 0, &seed, false, true, false).unwrap_err(),
            ZcashError::BonsaiInsufficientEntropy
        );
    }

    #[test]
    fn shows_and_signs_a_migration() {
        let (seed, wallet) = payment_seed();
        let envelope =
            include_bytes!("../../../apps/zcash_bonsai/tests/fixtures/orchard_to_ironwood.pczt");
        let request = payment(envelope, 0, wallet);
        assert!(check(&request, &wallet, 0, true, false, false).is_err());
        check(&request, &wallet, 0, false, false, false).unwrap();
        let display = display(&request, &wallet, 0, "", None).unwrap();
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
        let reply = sign(&request, &wallet, 0, &seed, false, false, false).unwrap();
        assert!(reply.len() > envelope.len());
    }

    #[test]
    fn mainnet_ironwood_hides_only_verified_internal_receivers() {
        let (seed, _) = payment_seed();
        let main = ChainNetwork::MainNetwork;
        let key = super::super::derive_ufvk(&main, &seed, "m/32'/133'/0'").unwrap();
        let ufvk = UnifiedFullViewingKey::decode(&main, &key).unwrap();
        let fvk = ufvk.orchard().unwrap();
        let coin = |scope, address: &str| ReviewedCoin {
            shielded_receiver: Some(alloc::boxed::Box::new(
                fvk.address_at(7u32, scope).to_raw_address_bytes(),
            )),
            address: address.into(),
            amount_zat: 800_000,
            memo: None,
            mine: false,
            change: false,
        };
        let review = Review {
            network: Network::Main,
            account: 0,
            inputs: vec![],
            outputs: vec![],
            orchard: ReviewedPool::default(),
            ironwood: ReviewedPool {
                inputs: vec![1_610_000],
                outputs: vec![
                    coin(Scope::Internal, "change"),
                    coin(Scope::External, "external"),
                ],
            },
            total_zat: 1_600_000,
            fee_zat: 10_000,
            unknown_upgrade: true,
        };
        let display = display_payment(&review, &key).unwrap();
        unsafe {
            assert_eq!(recover_c_char(display.bonsai_network), "Mainnet");
            assert_eq!(recover_c_char(display.total_transfer_value), "0.008 ZEC");
            assert!(display.unknown_upgrade);
            let outputs = &*(*display.ironwood).to;
            assert_eq!(outputs.size, 2);
            let change = &*outputs.data;
            assert_eq!(recover_c_char(change.address), "<internal-address>");
            assert!(change.is_change && change.is_mine);
            let external = &*outputs.data.add(1);
            assert_eq!(recover_c_char(external.address), "external");
            assert!(!external.is_change && external.is_mine);
            display.free();
        }

        let other = super::super::derive_ufvk(&main, &seed, "m/32'/133'/1'").unwrap();
        let display = display_payment(&review, &other).unwrap();
        unsafe {
            assert_eq!(recover_c_char(display.total_transfer_value), "0.016 ZEC");
            let output = &*(*(*display.ironwood).to).data;
            assert_eq!(recover_c_char(output.address), "change");
            assert!(!output.is_change && !output.is_mine);
            display.free();
        }
    }

    /// The screen lays out a review of 33 Mainnet PQ coins, and refuses one more. A line
    /// break in a label's text starts a line, so a memo of 300 of them is refused too.
    #[test]
    fn refuses_a_review_too_long_for_the_screen() {
        let address = "tu1pdfndpydh8ld7a4jvaezadqzuwp9ggculldx35d5acr6anp2jh9yd8v9e5hqweswa7mmzv5jllz55mx5gshj42wq";
        let coin = |memo: Option<String>| ReviewedCoin {
            shielded_receiver: None,
            address: address.into(),
            amount_zat: 1,
            memo,
            mine: false,
            change: false,
        };
        let review = |outputs: Vec<ReviewedCoin>, ironwood: Vec<ReviewedCoin>| Review {
            network: Network::Main,
            account: 0,
            inputs: vec![],
            total_zat: (outputs.len() + ironwood.len()) as u64,
            outputs,
            orchard: ReviewedPool::default(),
            ironwood: ReviewedPool {
                inputs: vec![],
                outputs: ironwood,
            },
            fee_zat: 10_000,
            unknown_upgrade: false,
        };
        let coins = |count| (0..count).map(|_| coin(None)).collect();
        assert!(height(&review(coins(33), vec![])) <= MAX_HEIGHT);
        assert!(height(&review(coins(34), vec![])) > MAX_HEIGHT);
        let mut with_notice = review(coins(33), vec![]);
        with_notice.unknown_upgrade = true;
        assert!(height(&with_notice) > MAX_HEIGHT);
        assert_eq!(lines("a\n\rb\n"), 4);
        let memo = |text: String| review(vec![], vec![coin(Some(text))]);
        assert!(height(&memo("a ".repeat(256))) <= MAX_HEIGHT);
        assert!(height(&memo("\n".repeat(300))) > MAX_HEIGHT);
    }

    #[test]
    fn formats_zatoshis_exactly() {
        assert_eq!(zec(0), "0 ZEC");
        assert_eq!(zec(53_000), "0.00053 ZEC");
        assert_eq!(zec(3_847_000), "0.03847 ZEC");
        assert_eq!(zec(2_100_000_000_000_001), "21000000.00000001 ZEC");
    }
}
