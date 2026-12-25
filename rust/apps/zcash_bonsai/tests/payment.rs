//! The wallet builder made these v7 PCZTs from test keys and Regtest parameters.
//! Regtest shares Testnet's coin type, so the device reviews them as Testnet.
//! `one_coin.pczt` is the wallet's live Regtest payment, which the node mined once the
//! device had signed it. `two_coins_final.pczt` and `legacy_and_pq_final.pczt` are
//! `two_coins.pczt` and `legacy_and_pq.pczt` with the device's signatures, finalized by
//! the wallet. The seed starts with 110 as a little-endian u32,
//! followed by 28 bytes of 42.

use app_zcash_bonsai::{
    derive_regular_key, Error, LegacyKey, LegacyKeys, Network, Request, Reviewed, Vault,
    REPLY_CAPACITY,
};
use bitcoin::{
    bip32::{DerivationPath, Xpriv},
    secp256k1::{Message, Secp256k1, SecretKey},
    NetworkKind,
};
use core::convert::Infallible;
use protocol::consensus::{BranchId, NetworkType};
use rand_chacha::ChaCha20Rng;
use rand_core::SeedableRng;
use std::sync::OnceLock;
use transparent::pq::{output::PqOutput, single_key, ParameterSet};
use wallet_pczt::v3::Pczt;
use zcash_script::script::Code;
use zip32::fingerprint::SeedFingerprint;

const ONE_COIN: &[u8] = include_bytes!("fixtures/one_coin.pczt");
const TWO_COINS: &[u8] = include_bytes!("fixtures/two_coins.pczt");
const TWO_COINS_FINAL: &[u8] = include_bytes!("fixtures/two_coins_final.pczt");
/// The fixture's PQ coin and a coin of the legacy key at `m/44'/1'/0'/1/4`.
const LEGACY_AND_PQ: &[u8] = include_bytes!("fixtures/legacy_and_pq.pczt");
const LEGACY_AND_PQ_FINAL: &[u8] = include_bytes!("fixtures/legacy_and_pq_final.pczt");
const TWO_COINS_AND_LEGACY: &[u8] = include_bytes!("fixtures/two_coins_and_legacy.pczt");

/// A reproducible source of signature randomness for the public test keys.
fn rng() -> ChaCha20Rng {
    ChaCha20Rng::seed_from_u64(27)
}

fn seed() -> [u8; 32] {
    let mut seed = [42; 32];
    seed[..4].copy_from_slice(&110u32.to_le_bytes());
    seed
}

fn wallet() -> [u8; 32] {
    SeedFingerprint::from_seed(&seed()).unwrap().to_bytes()
}

/// A request that spends `pq_coins` coins of key 0, and the legacy coin with `legacy`.
fn request(envelope: &[u8], pq_coins: usize, legacy: bool) -> Request {
    Request {
        envelope: envelope.to_vec(),
        network: Network::Test,
        seed_fingerprint: wallet(),
        account: 0,
        legacy_keys: legacy
            .then_some(LegacyKey {
                internal: true,
                index: 4,
            })
            .into_iter()
            .collect(),
        pq_keys: vec![0; pq_coins],
    }
}

fn payment() -> Request {
    request(ONE_COIN, 1, false)
}

/// The seed's BIP 32 key at `path`.
fn legacy_key(path: &str) -> Option<SecretKey> {
    let path: DerivationPath = path.parse().ok()?;
    let master = Xpriv::new_master(NetworkKind::Test, &seed()).ok()?;
    Some(
        master
            .derive_priv(&Secp256k1::new(), &path)
            .ok()?
            .private_key,
    )
}

/// The firmware's legacy keys: BIP 32 keys of the seed, as its keystore derives them.
struct SeedKeys;
impl LegacyKeys for SeedKeys {
    fn public_key(&mut self, path: &str) -> Option<[u8; 33]> {
        Some(legacy_key(path)?.public_key(&Secp256k1::new()).serialize())
    }
    fn sign(&mut self, path: &str, digest: [u8; 32]) -> Option<Vec<u8>> {
        let signature =
            Secp256k1::new().sign_ecdsa(&Message::from_digest(digest), &legacy_key(path)?);
        Some(signature.serialize_der().to_vec())
    }
}

/// Sends the request over its wire format, as the wallet does, then reviews and signs it.
fn sign(request: &Request, capacity: usize) -> Result<Vec<u8>, Error> {
    Request::decode(&request.encode())?
        .review(&wallet(), capacity)?
        .sign(&seed(), &mut SeedKeys, &mut rng())
}

/// The two-coin payment and the device's reply, which signs both inputs. A signature
/// takes seconds in a debug build, so the tests share one reply.
fn two_coins_signed() -> &'static (Request, Vec<u8>) {
    static SIGNED: OnceLock<(Request, Vec<u8>)> = OnceLock::new();
    SIGNED.get_or_init(|| {
        let request = request(TWO_COINS, 2, false);
        let reply = sign(&request, 1 << 20).unwrap();
        (request, reply)
    })
}

/// The payment of the fixture's PQ coin and the legacy coin, and the device's reply.
fn legacy_and_pq_signed() -> &'static (Request, Vec<u8>) {
    static SIGNED: OnceLock<(Request, Vec<u8>)> = OnceLock::new();
    SIGNED.get_or_init(|| {
        let request = request(LEGACY_AND_PQ, 1, true);
        let reply = sign(&request, 1 << 20).unwrap();
        (request, reply)
    })
}

fn parse(envelope: &[u8]) -> Pczt {
    Pczt::parse_on_device(envelope, NetworkType::Test).unwrap()
}

/// The one signature that PQ input `index` of `pczt` carries.
fn signature(pczt: &Pczt, index: usize) -> Vec<u8> {
    let input = &pczt.pq_transparent().inputs()[index];
    input.partial_signatures().values().next().unwrap().clone()
}

/// `envelope` with the signatures that `reply` holds for the PQ inputs `keep` selects.
fn with_signatures(envelope: &[u8], reply: &[u8], keep: impl Fn(usize) -> bool) -> Vec<u8> {
    let reply = parse(reply);
    let mut pczt = parse(envelope);
    pczt.sign_bonsai(|request| {
        let index = request.pq_input();
        Ok::<_, Infallible>(keep(index).then(|| signature(&reply, index)))
    })
    .unwrap();
    pczt.serialize()
}

/// `envelope` with one bit flipped in the middle of `field`, which occurs in it once.
fn corrupt(envelope: &[u8], field: &[u8]) -> Vec<u8> {
    let at = envelope
        .windows(field.len())
        .position(|bytes| bytes == field)
        .unwrap();
    let mut corrupted = envelope.to_vec();
    corrupted[at + field.len() / 2] ^= 1;
    corrupted
}

/// `envelope`, the unsigned two-coin payment, with the coin of PQ input `index` replaced by
/// one of the same value that commits to the script `OP_1`, which no key signs.
fn spend_op_true(envelope: &[u8], index: usize) -> Vec<u8> {
    let pczt = parse(envelope);
    let input = &pczt.pq_transparent().inputs()[index];
    // The commitment is followed by the body.
    let field = |commitment: &[u8], body: &[u8]| {
        [commitment, &postcard::to_allocvec(&Some(body)).unwrap()].concat()
    };
    let old = field(input.coin().commitment(), input.body().unwrap());
    let body = Code(vec![0x51]);
    let op_true = PqOutput::committing_to(ParameterSet::Bonsai, &body).unwrap();
    let new = field(op_true.commitment(), &body.0);
    let at = envelope
        .windows(old.len())
        .enumerate()
        .filter(|(_, bytes)| *bytes == old)
        .nth(index)
        .unwrap()
        .0;
    [&envelope[..at], &new, &envelope[at + old.len()..]].concat()
}

/// The device shows the coins the payment spends, its outputs and its fee, and signs it.
/// The wallet's change to key 0 shows as change, out of the total, because it pays the
/// coin the device signs with that key. The signature verifies when the reply comes back
/// as a retry, which is then returned unchanged and no longer marks the change, since the
/// device doesn't sign that coin again.
#[test]
fn signs_the_displayed_payment() {
    let reviewed = payment().review(&wallet(), 16384).unwrap();
    let review = reviewed.review();
    assert_eq!(review.network, Network::Test);
    assert_eq!(review.account, 0);
    assert_eq!(review.fee_zat, 50_000);
    assert_eq!(review.outputs.len(), 2);
    assert_eq!(
        review.outputs[0].address,
        "tmLPctKo9j49rtCSKpwEBpLBeykiTGomGQs"
    );
    assert_eq!(review.outputs[0].amount_zat, 100_000);
    assert!(!review.outputs[0].mine);
    let key = derive_regular_key(&seed(), Network::Test, 0, 0).unwrap();
    let commitment = single_key::commitment(ParameterSet::Bonsai, &key.public_key()).unwrap();
    let receiver = address::unified::pq_lookup::encode(
        NetworkType::Test,
        address::unified::PqReceiver::new(address::unified::PqScheme::Bonsai, commitment),
    );
    assert_eq!(review.outputs[1].address, receiver);
    assert_eq!(review.outputs[1].amount_zat, 3_850_000);
    assert!(review.outputs[1].mine && review.outputs[1].change);
    assert_eq!(review.total_zat, 100_000);
    assert_eq!(review.inputs.len(), 1);
    assert_eq!(review.inputs[0].address, receiver);
    assert_eq!(review.inputs[0].amount_zat, 4_000_000);
    let signed = reviewed.sign(&seed(), &mut SeedKeys, &mut rng()).unwrap();
    let retry = Request {
        envelope: signed.clone(),
        ..payment()
    };
    let retried = retry.clone().review(&wallet(), signed.len()).unwrap();
    assert!(!retried.review().outputs[1].mine && !retried.review().outputs[1].change);
    assert_eq!(retried.review().total_zat, 3_950_000);
    assert_eq!(sign(&retry, signed.len()), Ok(signed));
}

/// A PQ output to another receiver isn't marked as the user's own or as change, even beside
/// a coin the device signs, and a payment whose coins are already final marks nothing.
/// ZIP 333's initial restrictions send PQ change to key 0 only, so an output to a coin the
/// wallet says is at another key shows as the user's own, not as change, and counts in the
/// total.
#[test]
fn marks_only_outputs_to_a_coin_the_device_signs() {
    let commitment = *parse(ONE_COIN).pq_transparent().outputs()[0]
        .txout()
        .commitment();
    let at = ONE_COIN
        .windows(commitment.len())
        .rposition(|bytes| bytes == commitment)
        .unwrap();
    let mut to_another = ONE_COIN.to_vec();
    to_another[at] ^= 1;
    let reviewed = request(&to_another, 1, false)
        .review(&wallet(), REPLY_CAPACITY)
        .unwrap();
    let review = reviewed.review();
    assert_ne!(review.outputs[1].address, review.inputs[0].address);
    assert!(!review.outputs[1].mine && !review.outputs[1].change);
    let finalized = request(TWO_COINS_FINAL, 2, false)
        .review(&wallet(), REPLY_CAPACITY)
        .unwrap();
    assert!(!finalized.review().outputs[0].mine && !finalized.review().outputs[0].change);
    let at_key_3 = Request {
        pq_keys: vec![3],
        ..payment()
    }
    .review(&wallet(), REPLY_CAPACITY)
    .unwrap();
    assert!(at_key_3.review().outputs[1].mine && !at_key_3.review().outputs[1].change);
    assert_eq!(at_key_3.review().total_zat, 3_950_000);
}

/// An output to the device's vault shows as the user's own even when the payment spends
/// no PQ coin, as when shielded coins move into the vault, and the total stays the same. A
/// vault on another network marks nothing.
#[test]
fn marks_a_deposit_into_the_vault() {
    let key = derive_regular_key(&seed(), Network::Test, 0, 0)
        .unwrap()
        .public_key();
    let mut reviewed = request(include_bytes!("fixtures/ironwood_to_pq.pczt"), 0, false)
        .review(&wallet(), REPLY_CAPACITY)
        .unwrap();
    let total = reviewed.review().total_zat;
    assert!(!reviewed.review().outputs[0].mine);
    reviewed.mark_vault(&Vault::new(Network::Main, &key).unwrap());
    assert!(!reviewed.review().outputs[0].mine);
    reviewed.mark_vault(&Vault::new(Network::Test, &key).unwrap());
    assert!(reviewed.review().outputs[0].mine);
    assert_eq!(reviewed.review().total_zat, total);
}

/// `own_legacy_outputs.pczt` spends a legacy coin at `m/44'/1'/0'/0/3`. Each of its legacy
/// outputs carries a derivation for the wallet's seed: to its keys at `m/44'/1'/0'/0/0` and
/// `m/44'/1'/0'/1/5`, to another key that claims `m/44'/1'/0'/0/1`, and to the spent key.
/// The account's keys confirm all but the third, which show as the user's. The internal key
/// and the spent one are change and leave the amount. Nothing is marked when the device has
/// no key for the network. The derivations don't change what the device signs.
#[test]
fn marks_legacy_outputs_to_the_account_keys() {
    let payment = || Request {
        legacy_keys: vec![LegacyKey {
            internal: false,
            index: 3,
        }],
        ..request(include_bytes!("fixtures/own_legacy_outputs.pczt"), 0, false)
    };
    let review = || payment().review(&wallet(), REPLY_CAPACITY).unwrap();
    let marks = |reviewed: &Reviewed| {
        let outputs = &reviewed.review().outputs;
        outputs
            .iter()
            .map(|o| (o.mine, o.change))
            .collect::<Vec<_>>()
    };
    let mut reviewed = review();
    let total = reviewed.review().total_zat;
    reviewed.mark_legacy_outputs(|scope, index| {
        SeedKeys.public_key(&format!("m/44'/1'/0'/{scope}/{index}"))
    });
    assert_eq!(
        marks(&reviewed),
        [
            (true, false),
            (true, true),
            (false, false),
            (true, true),
            (false, false)
        ]
    );
    assert_eq!(reviewed.review().total_zat, total - 250_000);
    let mut unconfirmed = review();
    unconfirmed.mark_legacy_outputs(|_, _| None);
    assert_eq!(marks(&unconfirmed), [(false, false); 5]);
    assert_eq!(unconfirmed.review().total_zat, total);
    sign(&payment(), REPLY_CAPACITY).unwrap();
}

/// The device signs a legacy coin through the firmware's keys beside a PQ coin, and
/// refuses a key that doesn't match its input.
#[test]
fn signs_a_legacy_input_with_the_firmware_keys() {
    let (request, signed) = legacy_and_pq_signed();
    let signed = parse(signed);
    let key = SeedKeys.public_key("m/44'/1'/0'/1/4").unwrap();
    assert!(signed.transparent().inputs()[0]
        .partial_signatures()
        .contains_key(&key));
    let wrong_key = Request {
        legacy_keys: vec![LegacyKey {
            internal: false,
            index: 4,
        }],
        ..request.clone()
    };
    assert_eq!(sign(&wrong_key, 1 << 20), Err(Error::Key));
}

#[test]
fn refuses_invalid_requests_and_another_seed() {
    let other_seed = [7; 32];
    let other_wallet = SeedFingerprint::from_seed(&other_seed).unwrap().to_bytes();
    assert!(matches!(
        payment().review(&other_wallet, 16384),
        Err(Error::Wallet)
    ));
    let reviewed = Request {
        seed_fingerprint: other_wallet,
        ..payment()
    }
    .review(&other_wallet, 16384)
    .unwrap();
    assert_eq!(
        reviewed.sign(&seed(), &mut SeedKeys, &mut rng()),
        Err(Error::Wallet)
    );
    assert_eq!(sign(&payment(), 4096), Err(Error::Capacity));
    // The PCZT's coin type is Testnet's, so a request that names Mainnet doesn't parse.
    let mainnet = Request {
        network: Network::Main,
        ..payment()
    };
    assert_eq!(sign(&mainnet, 16384), Err(Error::Envelope));
    let mut trailing = payment().encode();
    trailing.push(0);
    assert!(matches!(Request::decode(&trailing), Err(Error::Envelope)));
    let mut changed = payment();
    changed.pq_keys = vec![3];
    assert_eq!(sign(&changed, 16384), Err(Error::Key));
}

/// The device refuses before review a payment that breaks the v7 transaction rules. The
/// wallet's builder won't make one, so `no_outputs.pczt` is a legacy payment with its only
/// output removed from the encoding and that value added to the fee.
#[test]
fn refuses_a_payment_that_breaks_v7_rules() {
    let payment = request(include_bytes!("fixtures/no_outputs.pczt"), 0, true);
    assert!(matches!(
        payment.review(&wallet(), 1 << 20),
        Err(Error::Envelope)
    ));
}

// Generated by zakura-pczt's write_signer_requests test with PCZT_FIXTURES set
// to this crate's tests/fixtures directory. The host has signed the padding.
const IRONWOOD: &[u8] = include_bytes!("fixtures/ironwood_only.pczt");
const MIGRATION: &[u8] = include_bytes!("fixtures/orchard_to_ironwood.pczt");
const LEGACY_IRONWOOD: &[u8] = include_bytes!("fixtures/legacy_ironwood.pczt");

/// Review both halves of the payment, then verify every shielded signature on the reply.
#[test]
fn signs_shielded_and_mixed_payments() {
    use address::unified::{Address, Encoding, Receiver};
    use orchard::keys::{FullViewingKey, Scope, SpendingKey};
    let sk = SpendingKey::from_zip32_seed(&seed(), 1, 0u32.try_into().unwrap()).unwrap();
    let own = FullViewingKey::from(&sk).address_at(0u32, Scope::External);
    for (payment, spent, fee, shielded, transparent) in [
        (request(IRONWOOD, 0, false), 700_000, 10_000, 690_000, 0),
        (request(MIGRATION, 0, false), 0, 20_000, 580_000, 0),
        (
            request(include_bytes!("fixtures/into_ironwood.pczt"), 1, false),
            0,
            260_000,
            740_000,
            0,
        ),
        (
            request(include_bytes!("fixtures/ironwood_to_pq.pczt"), 0, false),
            700_000,
            20_000,
            0,
            680_000,
        ),
        (
            request(LEGACY_IRONWOOD, 0, true),
            700_000,
            15_000,
            1_685_000,
            0,
        ),
    ] {
        let reviewed = payment.clone().review(&wallet(), REPLY_CAPACITY).unwrap();
        let review = reviewed.review();
        assert_eq!(review.fee_zat, fee);
        assert_eq!(review.ironwood.inputs.iter().sum::<u64>(), spent);
        assert_eq!(
            review.outputs.iter().map(|c| c.amount_zat).sum::<u64>(),
            transparent
        );
        assert_eq!(review.ironwood.outputs.len(), usize::from(shielded != 0));
        if let Some(to) = review.ironwood.outputs.first() {
            assert_eq!(to.amount_zat, shielded);
            assert_eq!(to.memo.as_deref(), Some("v7 payment"));
            let (network, _, address) = Address::decode(&to.address).unwrap();
            assert_eq!(network, NetworkType::Test);
            if !payment.pq_keys.is_empty() {
                assert!(address.contains_receiver(&Receiver::Orchard(own.to_raw_address_bytes())));
            }
        }
        let orchard = if payment.envelope == MIGRATION {
            assert_eq!(review.orchard.inputs, [700_000]);
            assert_eq!(review.orchard.outputs[0].amount_zat, 100_000);
            100_000
        } else {
            0
        };
        assert_eq!(review.total_zat, shielded + transparent + orchard);
        let reply = reviewed.sign(&seed(), &mut SeedKeys, &mut rng()).unwrap();
        let signed = parse(&reply);
        assert_eq!(signed.tx_modifiable(), 0);
        let checked = signed.review_shielded().unwrap();
        assert!(checked
            .orchard
            .iter()
            .chain(&checked.ironwood)
            .all(|a| a.alpha.is_none()));
        if !payment.legacy_keys.is_empty() {
            assert_eq!(
                signed.transparent().inputs()[0].partial_signatures().len(),
                1
            );
        }
        if !payment.pq_keys.is_empty() {
            assert_eq!(
                signed.pq_transparent().inputs()[0]
                    .partial_signatures()
                    .len(),
                1
            );
            assert_eq!(
                sign(
                    &Request {
                        envelope: reply.clone(),
                        ..payment
                    },
                    REPLY_CAPACITY
                ),
                Ok(reply)
            );
        }
    }
}

/// A migration signs the funded spend and a zero spend for Orchard change.
/// Neither the existing padding signatures nor a retry need more space.
#[test]
fn reserves_only_missing_action_signatures_and_checks_retries() {
    let mut payment = request(MIGRATION, 0, false);
    let bound = MIGRATION.len() + 2 * 64;
    assert!(matches!(
        payment.clone().review(&wallet(), bound - 1),
        Err(Error::Capacity)
    ));
    let reply = sign(&payment, bound).unwrap();
    assert_eq!(reply.len(), bound);
    payment.envelope = reply.clone();
    let mut other_rng = ChaCha20Rng::seed_from_u64(1);
    assert_eq!(
        payment.clone().review(&wallet(), bound).unwrap().sign(
            &seed(),
            &mut SeedKeys,
            &mut other_rng
        ),
        Ok(reply.clone())
    );
    let sig_at = reply
        .iter()
        .zip(MIGRATION)
        .position(|(a, b)| a != b)
        .unwrap();
    payment.envelope[sig_at + 1] ^= 1;
    assert!(matches!(
        payment.review(&wallet(), bound),
        Err(Error::Envelope)
    ));
}

/// A missing ZIP 32 hint cannot make a spend belong to a different account.
#[test]
fn checks_the_shielded_account_without_a_derivation_hint() {
    let mut payment = request(IRONWOOD, 0, false);
    payment.account = 1;
    let reviewed = payment.review(&wallet(), REPLY_CAPACITY).unwrap();
    assert_eq!(
        reviewed.sign(&seed(), &mut SeedKeys, &mut rng()),
        Err(Error::Key)
    );
}

/// Even a Sapling bundle containing only an anchor is outside device policy.
#[test]
fn refuses_sapling_and_value_removal() {
    let mut sapling = payment();
    let offset = sapling.envelope.len() - 3;
    assert_eq!(&sapling.envelope[offset..], &[0; 3]);
    let bundle = Some((0u8, 0u8, 0i128, Some([0u8; 32]), None::<[u8; 32]>));
    sapling
        .envelope
        .splice(offset..=offset, postcard::to_allocvec(&bundle).unwrap());
    assert!(parse(&sapling.envelope).has_sapling());
    let mut burn = payment();
    // Move one zatoshi from the explicit fee to ZIP 233, leaving the total unchanged.
    let fee = postcard::to_allocvec(&(50_000u64, 0u64)).unwrap();
    let at = burn
        .envelope
        .windows(fee.len())
        .position(|b| b == fee)
        .unwrap();
    burn.envelope[at..at + fee.len()]
        .copy_from_slice(&postcard::to_allocvec(&(49_999u64, 1u64)).unwrap());
    for request in [sapling, burn] {
        assert!(matches!(
            request.review(&wallet(), REPLY_CAPACITY),
            Err(Error::Output)
        ));
    }
}

/// A threshold coin that names the device's key and already carries a cosigner's signature
/// still waits for the device's. The device signs single keys only, so it refuses the
/// request even when an ordinary coin of the same key has it derive that key.
#[test]
fn refuses_a_partly_signed_threshold_coin() {
    let request = request(
        include_bytes!("fixtures/threshold_partly_signed.pczt"),
        2,
        false,
    );
    assert_eq!(sign(&request, 1 << 20), Err(Error::Key));
}

/// The device verifies each signature and final script that a request already carries
/// before review, and refuses a request with one that doesn't verify, naming the input. It
/// then signs no other input of a transaction that the network rejects.
#[test]
fn refuses_existing_signatures_and_final_scripts_that_do_not_verify() {
    let (request, reply) = two_coins_signed();
    let signed = parse(reply);
    let script = parse(TWO_COINS_FINAL).pq_transparent().inputs()[0]
        .input_script()
        .unwrap()
        .0
         .0
        .clone();
    let request_with = |envelope| Request {
        envelope,
        ..request.clone()
    };

    // Valid signatures and final scripts need no new signature.
    for envelope in [
        with_signatures(&request.envelope, reply, |index| index == 1),
        reply.clone(),
        TWO_COINS_FINAL.to_vec(),
    ] {
        assert!(request_with(envelope).review(&wallet(), 1 << 20).is_ok());
    }

    let first_only = with_signatures(&request.envelope, reply, |index| index == 0);
    for (envelope, refusal) in [
        // Input 0 carries a corrupt signature, and input 1 waits for one.
        (
            corrupt(&first_only, &signature(&signed, 0)),
            Error::InvalidSignature(0),
        ),
        // Both carry signatures, and that of input 1 is corrupt.
        (
            corrupt(reply, &signature(&signed, 1)),
            Error::InvalidSignature(1),
        ),
        // Both are final, and the script of input 0 holds a corrupt signature.
        (
            corrupt(TWO_COINS_FINAL, &script),
            Error::InvalidSignature(0),
        ),
    ] {
        assert_eq!(
            request_with(envelope)
                .review(&wallet(), 1 << 20)
                .map(|_| ()),
            Err(refusal)
        );
    }
}

/// The digest of a PQ input also commits to the legacy coins. A retry that carries the
/// device's PQ signature beside a legacy input passes the check, and the device signs the
/// legacy input again to the same reply. The retry with a corrupt PQ signature is refused,
/// and so is a finalized one, whose legacy input Common's signer would sign again, and one
/// whose legacy input carries a signature by a key its script doesn't name.
#[test]
fn verifies_existing_signatures_beside_a_legacy_input() {
    let (request, reply) = legacy_and_pq_signed();
    let retry = |envelope| Request {
        envelope,
        ..request.clone()
    };
    assert_eq!(sign(&retry(reply.clone()), 1 << 20).as_ref(), Ok(reply));
    assert_eq!(
        sign(
            &retry(corrupt(reply, &signature(&parse(reply), 0))),
            1 << 20
        ),
        Err(Error::InvalidSignature(0))
    );
    assert_eq!(
        sign(&retry(LEGACY_AND_PQ_FINAL.to_vec()), 1 << 20),
        Err(Error::Key)
    );
    let key = *parse(reply).transparent().inputs()[0]
        .partial_signatures()
        .keys()
        .next()
        .unwrap();
    assert_eq!(sign(&retry(corrupt(reply, &key)), 1 << 20), Err(Error::Key));
}

/// The device reserves reply space for exactly the signatures it adds. A two-coin request
/// fits at the size of the device's reply, and is refused before review one byte below it:
/// with no input signed, with either or both signed, and with both final. Signed at that
/// size, a request comes back as that reply, byte for byte.
#[test]
fn reserves_the_exact_reply_size_for_unsigned_inputs() {
    let (request, reply) = two_coins_signed();
    let request_with = |envelope| Request {
        envelope,
        ..request.clone()
    };
    let partial = |signed| with_signatures(&request.envelope, reply, |index| index == signed);
    let finalized = TWO_COINS_FINAL.to_vec();
    let cases = [
        (request.envelope.clone(), reply),
        (partial(0), reply),
        (partial(1), reply),
        (reply.clone(), reply),
        (finalized.clone(), &finalized),
    ];
    for (envelope, reply) in &cases {
        let review = |capacity| {
            request_with(envelope.clone())
                .review(&wallet(), capacity)
                .map(|_| ())
        };
        assert_eq!(review(reply.len()), Ok(()));
        assert_eq!(review(reply.len() - 1), Err(Error::Capacity));
    }
    // Signing the first case made the shared reply.
    for (envelope, reply) in &cases[1..] {
        assert_eq!(
            sign(&request_with(envelope.clone()), reply.len()).as_ref(),
            Ok(*reply)
        );
    }
}

/// A legacy input is signed again on each request. Its reservation, 112 bytes, bounds what
/// a compressed public key and a DER signature add, so a payment of a PQ coin and a legacy
/// coin fits within the bound, and the device never signs a reply it then refuses.
#[test]
fn reserves_an_upper_bound_for_legacy_signatures() {
    let (request, reply) = legacy_and_pq_signed();
    let bonsai = ParameterSet::Bonsai.public_key_bytes() + ParameterSet::Bonsai.signature_bytes();
    let bound = request.envelope.len() + bonsai + 112;
    assert!(reply.len() <= bound, "{} > {bound}", reply.len());
    let review = |capacity| request.clone().review(&wallet(), capacity).map(|_| ());
    assert_eq!(review(bound), Ok(()));
    assert_eq!(review(bound - 1), Err(Error::Capacity));
}

/// The firmware's reply capacity holds a payment of 8 PQ coins and refuses one of 9.
#[test]
fn reply_capacity_fits_eight_pq_coins() {
    let review = |envelope: &[u8], coins| {
        request(envelope, coins, false)
            .review(&wallet(), REPLY_CAPACITY)
            .map(|_| ())
    };
    assert_eq!(
        review(include_bytes!("fixtures/eight_coins.pczt"), 8),
        Ok(())
    );
    assert_eq!(
        review(include_bytes!("fixtures/nine_coins.pczt"), 9),
        Err(Error::Capacity)
    );
}

/// The firmware's keys, counting the signatures they make.
#[derive(Default)]
struct CountingKeys {
    signatures: usize,
}
impl LegacyKeys for CountingKeys {
    fn public_key(&mut self, path: &str) -> Option<[u8; 33]> {
        SeedKeys.public_key(path)
    }
    fn sign(&mut self, path: &str, digest: [u8; 32]) -> Option<Vec<u8>> {
        self.signatures += 1;
        SeedKeys.sign(path, digest)
    }
}

/// The device checks every input that waits for a signature before it signs any. A coin
/// that no key signs is refused at review, at either position. A key that does not match
/// its input, at either position, or that the device cannot derive, is refused before the
/// device signs any input, legacy or PQ.
#[test]
fn checks_every_input_before_the_first_signature() {
    for index in 0..2 {
        let request = request(&spend_op_true(TWO_COINS, index), 2, false);
        assert_eq!(
            request.review(&wallet(), 1 << 20).map(|_| ()),
            Err(Error::Key)
        );
    }
    for pq_keys in [vec![0, 3], vec![3, 0], vec![0, u32::MAX]] {
        let request = Request {
            pq_keys,
            ..request(TWO_COINS_AND_LEGACY, 2, true)
        };
        let mut keys = CountingKeys::default();
        let signed = Request::decode(&request.encode())
            .unwrap()
            .review(&wallet(), 1 << 20)
            .unwrap()
            .sign(&seed(), &mut keys, &mut rng());
        assert_eq!((signed, keys.signatures), (Err(Error::Key), 0));
    }
}

/// Replaces only the branch ID in the ZIP 374 global header, keeping the rest of the
/// fixture byte for byte.
fn replace_branch(envelope: &[u8], branch: u32) -> Vec<u8> {
    let (header, body) = envelope.split_at(8);
    let ((version, group, _), rest) = postcard::take_from_bytes::<(u32, u32, u32)>(body).unwrap();
    let fields = postcard::to_allocvec(&(version, group, branch)).unwrap();
    [header, fields.as_slice(), rest].concat()
}

#[test]
fn reviews_signs_and_rechecks_the_exact_v7_branch() {
    let mut req = payment();
    let id = 0x12345678;
    let unknown_upgrade = |req: &Request| {
        let reviewed = req.clone().review(&wallet(), REPLY_CAPACITY).unwrap();
        reviewed.review().unknown_upgrade
    };
    assert!(!unknown_upgrade(&req));
    req.envelope = replace_branch(&req.envelope, id);
    assert!(unknown_upgrade(&req));
    assert!(Pczt::parse_on_device(&req.envelope, NetworkType::Test).is_err());
    let reply = sign(&req, REPLY_CAPACITY).unwrap();
    let signed = Pczt::parse_on_device_with_branch(
        &reply,
        NetworkType::Test,
        primitives::transaction::TransactionBranch::compatible_nu8,
    )
    .unwrap();
    assert_eq!(signed.transaction_branch().raw(), id);
    req.envelope = reply;
    assert_eq!(sign(&req, REPLY_CAPACITY).unwrap(), req.envelope);

    req.envelope = replace_branch(&req.envelope, id + 1);
    assert!(matches!(
        req.review(&wallet(), REPLY_CAPACITY),
        Err(Error::InvalidSignature(0))
    ));
}

#[test]
fn rejects_v7_on_a_known_older_branch() {
    let mut req = payment();
    req.envelope = replace_branch(&req.envelope, BranchId::Nu7.into());
    assert!(matches!(
        req.review(&wallet(), REPLY_CAPACITY),
        Err(Error::Envelope)
    ));
}
