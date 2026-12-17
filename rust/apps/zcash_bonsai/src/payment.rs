use crate::{check_key_origin, decode, derive_regular_key, encode, Error, Network, Vault};
use address::{
    unified::{
        self, pq_lookup, Container, Encoding, PqReceiver, PqScheme, Receiver, Revision, Uitem,
    },
    ToAddress, ZcashAddress,
};
use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use core::convert::Infallible;
use ff::PrimeField;
use orchard::{
    keys::{FullViewingKey, IncomingViewingKey, Scope, SpendAuthorizingKey, SpendingKey},
    Address, ValuePool,
};
use pasta_curves::pallas;
use primitives::transaction::pq::pczt::{self as section, SignerError};
use protocol::{consensus::NetworkType, memo::Memo};
use rand_core::CryptoRng;
use serde::{Deserialize, Serialize};
use transparent::{address::TransparentAddress, pq::ParameterSet, util::hash160};
use wallet_pczt::v3::{BonsaiSigningError, LegacySigningError, Pczt};
use zip32::{fingerprint::SeedFingerprint, ChildIndex};

/// The reply capacity the firmware passes to [`Request::review`]. A signed reply leaves
/// the device as an animated QR, so only its scan time bounds it, unlike a request, which
/// arrives under the device's 32 KiB scan budget for a `zcash-pczt` UR. 64 KiB fits a
/// payment of 8 PQ coins.
pub const REPLY_CAPACITY: usize = 64 * 1024;

/// Public child locators in transparent input order. Signing checks each key against its
/// input's script.
#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct LegacyKey {
    pub internal: bool,
    pub index: u32,
}

/// The legacy transparent keys of the device's seed, which the firmware derives and
/// signs with itself.
pub trait LegacyKeys {
    /// The compressed public key at a BIP 44 path such as `m/44'/1'/0'/0/3`.
    fn public_key(&mut self, path: &str) -> Option<[u8; 33]>;
    /// A DER ECDSA signature over `digest` by the key at `path`.
    fn sign(&mut self, path: &str, digest: [u8; 32]) -> Option<Vec<u8>>;
}

/// A wallet's request to sign one payment. On the wire it is [`Request::MAGIC`] followed
/// by the postcard encoding of these fields.
#[derive(Clone, Serialize, Deserialize)]
pub struct Request {
    /// The ZIP 374 PCZT v3 to sign.
    pub envelope: Vec<u8>,
    /// The network the payment is on. The PCZT names only its coin type, which Testnet and
    /// Regtest share.
    pub network: Network,
    /// The ZIP 32 fingerprint of the seed the wallet built this payment for.
    pub seed_fingerprint: [u8; 32],
    pub account: u32,
    pub legacy_keys: Vec<LegacyKey>,
    pub pq_keys: Vec<u32>,
}

/// A coin that the payment spends or creates, as the screen shows it.
pub struct ReviewedCoin {
    pub address: String,
    pub amount_zat: u64,
    pub memo: Option<String>,
    /// Whether this output is the user's own. A PQ output is when it pays the same Bonsai
    /// receiver as a PQ input that the device signs or the device's vault (see
    /// [`Reviewed::mark_vault`]). Signing checks each such input's key
    /// against the seed before it signs anything, so a payment that shows this wrongly
    /// can't be signed. A shielded output is when it pays an address of the account's
    /// viewing key. Always false for an input.
    pub mine: bool,
    /// Whether this output is the wallet's change, which [`Review::total_zat`] leaves out. A
    /// shielded output is when it pays an internal address of the account's viewing key. A
    /// PQ output is when it pays the same Bonsai receiver as a PQ input at external key 0
    /// that the device signs, since ZIP 333's initial restrictions send PQ change to key 0
    /// of an account the payment spends from. As with [`ReviewedCoin::mine`], signing checks
    /// that input's key against the seed first.
    pub change: bool,
}

/// The funded spends and visible outputs of one shielded pool.
#[derive(Default)]
pub struct ReviewedPool {
    pub inputs: Vec<u64>,
    pub outputs: Vec<ReviewedCoin>,
}

/// An unsigned action at its original index, including wallet-controlled zero spends.
struct PendingSpend {
    pool: ValuePool,
    index: usize,
    alpha: pallas::Scalar,
    sighash: [u8; 32],
}

/// What the device screen shows. Amounts and addresses come from the parsed coins.
pub struct Review {
    pub network: Network,
    pub account: u32,
    pub inputs: Vec<ReviewedCoin>,
    pub outputs: Vec<ReviewedCoin>,
    pub orchard: ReviewedPool,
    pub ironwood: ReviewedPool,
    /// The value of the outputs, less change.
    pub total_zat: u64,
    pub fee_zat: u64,
}

/// A checked request waiting for the user's approval. It holds everything signing needs
/// except the seed.
pub struct Reviewed {
    pczt: Pczt,
    spend_fvk: Option<[u8; 96]>,
    pending: Vec<PendingSpend>,
    seed_fingerprint: [u8; 32],
    account: u32,
    legacy_keys: Vec<LegacyKey>,
    pq_keys: Vec<u32>,
    transport_capacity: usize,
    review: Review,
}

impl Request {
    /// Marks a signing request, so the device can tell it apart from a PCZT in the same
    /// UR type. The last byte is the format version.
    pub const MAGIC: &'static [u8] = b"ZBRQ\x01";

    /// Reads a request written by [`Request::encode`], refusing trailing bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        decode(bytes, Self::MAGIC)
    }

    /// Writes the request in its wire format.
    pub fn encode(&self) -> Vec<u8> {
        encode(self, Self::MAGIC)
    }

    /// Checks the request against the device's wallet and computes what the screen shows,
    /// without the seed. `wallet` is the fingerprint of the device's seed. It verifies
    /// each PQ signature and final script that the request already carries, and refuses a
    /// PQ input without a final script unless its coin commits to a single key, and a
    /// legacy input that isn't P2PKH, is already final or carries another key's signature.
    /// Ownership of the inputs is checked when signing.
    /// Shielded spends must disclose their viewing key and note data. The device checks
    /// commitments and signatures offline. It cannot check chain membership.
    /// `ufvk` is the account's unified full viewing key, which the device stores. Only the
    /// screen needs it, to mark shielded outputs to its Orchard addresses. A key for another
    /// network marks nothing.
    pub fn review(
        self,
        wallet: &[u8; 32],
        ufvk: Option<&str>,
        transport_capacity: usize,
    ) -> Result<Reviewed, Error> {
        if self.seed_fingerprint != *wallet {
            return Err(Error::Wallet);
        }
        check_key_origin(self.account, 0)?;
        let network = self.network.into();
        let pczt = Pczt::parse_on_device(&self.envelope, network).map_err(|_| Error::Envelope)?;
        let pq = pczt.pq_transparent();
        let legacy = pczt.transparent();
        if self.legacy_keys.len() != legacy.inputs().len()
            || self.pq_keys.len() != pq.inputs().len()
        {
            return Err(Error::Key);
        }
        // Common's legacy signer signs an input again even once it's final, and can't check
        // its final script, so the device refuses a finished legacy input. It signs P2PKH
        // coins only, whose finalizer takes one signature, by the key the script names. So an
        // input may carry no signature by another key: a retry carries the device's own,
        // which signing replaces.
        for input in legacy.inputs() {
            let Some(TransparentAddress::PublicKeyHash(hash)) =
                TransparentAddress::from_script_from_chain(input.script_pubkey())
            else {
                return Err(Error::Key);
            };
            if input.script_sig().is_some()
                || input
                    .partial_signatures()
                    .keys()
                    .any(|key| hash160::hash(key) != hash)
            {
                return Err(Error::Key);
            }
        }
        if pczt.has_sapling() || pczt.global().zip233_amount() != 0 {
            return Err(Error::Output);
        }
        let shielded = pczt.review_shielded().map_err(|_| Error::Envelope)?;
        let mut orchard = ReviewedPool::default();
        let mut ironwood = ReviewedPool::default();
        let mut pending = Vec::new();
        let mut spend_fvk = None;
        // Deriving the keys takes four Sinsemilla commitments, which a payment without
        // shielded actions doesn't need.
        let own = ufvk
            .filter(|_| !shielded.orchard.is_empty() || !shielded.ironwood.is_empty())
            .and_then(|ufvk| orchard_key(ufvk, network))
            .map(|fvk| (fvk.to_ivk(Scope::External), fvk.to_ivk(Scope::Internal)));
        for (pool, actions, rows) in [
            (ValuePool::Orchard, shielded.orchard, &mut orchard),
            (ValuePool::Ironwood, shielded.ironwood, &mut ironwood),
        ] {
            for (index, action) in actions.into_iter().enumerate() {
                if let Some(fvk) = action.spend_fvk {
                    if spend_fvk.get_or_insert(*fvk) != fvk {
                        return Err(Error::Key);
                    }
                    if let Some((fingerprint, path)) = action.derivation {
                        let expected = [32, self.network.coin_type(), self.account]
                            .map(|i| ChildIndex::hardened(i).index());
                        if fingerprint != wallet || path != expected {
                            return Err(Error::Key);
                        }
                    }
                }
                if let Some(alpha) = action.alpha {
                    pending.push(PendingSpend {
                        pool,
                        index,
                        alpha: pallas::Scalar::from_repr(alpha)
                            .into_option()
                            .ok_or(Error::Key)?,
                        sighash: action.sighash,
                    });
                }
                if !action.spend_value.is_zero() {
                    rows.inputs.push(action.spend_value.into_u64());
                }
                let memo = match action.memo {
                    None => None,
                    Some(memo) => shown_memo(memo.as_stripped_bytes())?,
                };
                if action.output_value.is_zero() && memo.is_none() && action.user_address.is_none()
                {
                    continue;
                }
                let owns = |ivk: &IncomingViewingKey| {
                    Option::from(Address::from_raw_address_bytes(&action.recipient))
                        .is_some_and(|address| ivk.diversifier_index(&address).is_some())
                };
                let (external, change) =
                    own.as_ref().map_or((false, false), |(external, internal)| {
                        (owns(external), owns(internal))
                    });
                rows.outputs.push(ReviewedCoin {
                    address: shown_address(action.user_address, action.recipient, network)?,
                    amount_zat: action.output_value.into_u64(),
                    memo,
                    mine: external || change,
                    change,
                });
            }
        }
        // Each shielded signature fills a fixed-size option whose tag is already present.
        // Common's PQ signer skips an input that already has a signature or a final
        // script, so only the others need reply space: exactly what their signatures add
        // to the reply's encoding. Legacy inputs are signed again, and each entry holds a
        // compressed public key, a DER signature and their length prefixes.
        let pq_signatures = pq
            .inputs()
            .iter()
            .filter(|input| waits(input))
            .try_fold(0usize, |n, input| {
                n.checked_add(signature_reply_bytes(input.coin().parameters()))
            })
            .ok_or(Error::Capacity)?;
        let reply_bound = self
            .legacy_keys
            .len()
            .checked_mul(112)
            .and_then(|n| n.checked_add(pq_signatures))
            .and_then(|n| n.checked_add(pending.len().checked_mul(64)?))
            .and_then(|n| n.checked_add(pczt.serialize().len()))
            .ok_or(Error::Capacity)?;
        if reply_bound > transport_capacity {
            return Err(Error::Capacity);
        }
        // The device holds single keys only, so it refuses before review a coin that needs
        // another kind of spend. A threshold coin that already carries a cosigner's
        // signature still waits for more, so only a final script exempts an input.
        if pq
            .inputs()
            .iter()
            .any(|input| input.input_script().is_none() && input.single_key_public_key().is_none())
        {
            return Err(Error::Key);
        }
        // `review_shielded` checked the request and the v7 transaction rules. Common's PQ
        // signer also verifies every signature and final script that the request carries
        // before it signs. A dry run that holds no key does that before review. Only a retry
        // carries any.
        if pq.inputs().iter().any(|input| !waits(input)) {
            Pczt::parse_on_device(&self.envelope, network)
                .map_err(|_| Error::Envelope)?
                .sign_bonsai(|_| Ok::<_, Infallible>(None))
                .map_err(|e| match e {
                    BonsaiSigningError::Signing(SignerError::InvalidExistingSignature(index)) => {
                        Error::InvalidSignature(index)
                    }
                    _ => Error::Envelope,
                })?;
        }
        let legacy_address = |address| {
            match address {
                TransparentAddress::PublicKeyHash(hash) => {
                    ZcashAddress::from_transparent_p2pkh(network, hash)
                }
                TransparentAddress::ScriptHash(hash) => {
                    ZcashAddress::from_transparent_p2sh(network, hash)
                }
            }
            .to_string()
        };
        let pq_address = |commitment: &[u8; 32]| {
            pq_lookup::encode(network, PqReceiver::new(PqScheme::Bonsai, *commitment))
        };
        let mut inputs = Vec::new();
        for input in legacy.inputs() {
            inputs.push(ReviewedCoin {
                memo: None,
                address: legacy_address(
                    TransparentAddress::from_script_from_chain(input.script_pubkey())
                        .ok_or(Error::Key)?,
                ),
                amount_zat: input.value().into_u64(),
                mine: false,
                change: false,
            });
        }
        for input in pq.inputs() {
            inputs.push(ReviewedCoin {
                memo: None,
                address: pq_address(input.coin().commitment()),
                amount_zat: input.coin().value().into_u64(),
                mine: false,
                change: false,
            });
        }
        let signed_receivers: Vec<(&[u8; 32], u32)> = pq
            .inputs()
            .iter()
            .zip(&self.pq_keys)
            .filter(|(input, _)| waits(input))
            .map(|(input, &index)| (input.coin().commitment(), index))
            .collect();
        let mut outputs = Vec::new();
        for out in legacy.outputs() {
            outputs.push(ReviewedCoin {
                memo: None,
                address: legacy_address(
                    TransparentAddress::from_script_pubkey(out.script_pubkey())
                        .ok_or(Error::Output)?,
                ),
                amount_zat: out.value().into_u64(),
                mine: false,
                change: false,
            });
        }
        for output in pq.outputs() {
            let coin = output.txout();
            if coin.format() != 0 || coin.scheme() != 1 {
                return Err(Error::Output);
            }
            // The key indices of the waiting inputs that spend this output's receiver.
            let spent_keys = || {
                signed_receivers
                    .iter()
                    .filter(|(receiver, _)| *receiver == coin.commitment())
                    .map(|&(_, index)| index)
            };
            outputs.push(ReviewedCoin {
                memo: None,
                address: pq_address(coin.commitment()),
                amount_zat: coin.value().into_u64(),
                mine: spent_keys().next().is_some(),
                change: spent_keys().any(|index| index == 0),
            });
        }
        let total_zat = outputs
            .iter()
            .chain(&orchard.outputs)
            .chain(&ironwood.outputs)
            .filter(|coin| !coin.change)
            .try_fold(0u64, |sum, coin| sum.checked_add(coin.amount_zat))
            .ok_or(Error::Output)?;
        let review = Review {
            network: self.network,
            account: self.account,
            inputs,
            outputs,
            orchard,
            ironwood,
            total_zat,
            fee_zat: pczt.fee().map_err(|_| Error::Envelope)?.into_u64(),
        };
        Ok(Reviewed {
            pczt,
            spend_fvk,
            pending,
            seed_fingerprint: self.seed_fingerprint,
            account: self.account,
            legacy_keys: self.legacy_keys,
            pq_keys: self.pq_keys,
            transport_capacity,
            review,
        })
    }
}

impl Reviewed {
    /// Marks the outputs that pay `vault` as the user's own, so a deposit into the vault
    /// shows as one even when the payment spends no PQ coin. The vault is account 0's on
    /// one network, so a request for another account or network is left alone. The amounts
    /// and the total don't change.
    pub fn mark_vault(&mut self, vault: &Vault) {
        if self.review.account != 0 || self.review.network != vault.network() {
            return;
        }
        let address = vault.address();
        for output in &mut self.review.outputs {
            output.mine |= output.address == address;
        }
    }

    /// What the screen shows before the user approves.
    pub fn review(&self) -> &Review {
        &self.review
    }

    /// Signs the approved payment once the seed is unlocked, and returns the signed
    /// request. Refuses, without signing anything, unless the seed is the one the wallet
    /// named and controls every reviewed shielded spend and waiting PQ input.
    /// Each legacy input is checked against its key as it is signed.
    pub fn sign(
        mut self,
        seed: &[u8],
        legacy: &mut impl LegacyKeys,
        rng: &mut impl CryptoRng,
    ) -> Result<Vec<u8>, Error> {
        if SeedFingerprint::from_seed(seed).map(|f| f.to_bytes()) != Some(self.seed_fingerprint) {
            return Err(Error::Wallet);
        }
        let network = self.review.network;
        // Common's PQ signer asks for one input's signature at a time, so a key that did not
        // match a later input would show only after the inputs before it were signed. The
        // device derives each key once and checks every input that waits for a signature
        // first.
        let mut keys = Vec::new();
        let pq = self.pczt.pq_transparent();
        for (input, &index) in pq.inputs().iter().zip(&self.pq_keys) {
            if !waits(input) {
                continue;
            }
            let at = match keys.iter().position(|(derived, _)| *derived == index) {
                Some(at) => at,
                None => {
                    keys.push((
                        index,
                        derive_regular_key(seed, network, self.account, index)?,
                    ));
                    keys.len() - 1
                }
            };
            if input.single_key_public_key() != Some(&keys[at].1.public_key()[..]) {
                return Err(Error::Key);
            }
        }
        let coin_type = network.coin_type();
        if let Some(expected) = self.spend_fvk {
            let account = self.account.try_into().map_err(|_| Error::Key)?;
            let sk =
                SpendingKey::from_zip32_seed(seed, coin_type, account).map_err(|_| Error::Key)?;
            if FullViewingKey::from(&sk).to_bytes() != expected {
                return Err(Error::Key);
            }
            let ask = SpendAuthorizingKey::from(&sk);
            for spend in &self.pending {
                let key = ask.randomize(&spend.alpha);
                let sig = (&key.sign(&mut *rng, &spend.sighash)).into();
                match spend.pool {
                    ValuePool::Orchard => self.pczt.apply_orchard_signature(spend.index, sig),
                    ValuePool::Ironwood => self.pczt.apply_ironwood_signature(spend.index, sig),
                }
                .map_err(|_| Error::Signing)?;
            }
        }
        if !self.legacy_keys.is_empty() {
            let paths: Vec<String> = self
                .legacy_keys
                .iter()
                .map(|key| {
                    format!(
                        "m/44'/{coin_type}'/{}'/{}/{}",
                        self.account,
                        u32::from(key.internal),
                        key.index
                    )
                })
                .collect();
            let public_keys = paths
                .iter()
                .map(|path| legacy.public_key(path).ok_or(Error::Key))
                .collect::<Result<Vec<_>, _>>()?;
            self.pczt
                .sign_legacy_external(public_keys.into_iter().enumerate(), |index, digest| {
                    legacy.sign(&paths[index], digest).ok_or(Error::Signing)
                })
                .map_err(|e| match e {
                    LegacySigningError::Signer(e) => e,
                    LegacySigningError::Proposal(_) => Error::Key,
                })?;
        }
        if !self.pq_keys.is_empty() {
            let pq_keys = &self.pq_keys;
            self.pczt
                .sign_bonsai(|request| {
                    let index = *pq_keys.get(request.pq_input()).ok_or(Error::Key)?;
                    let (_, key) = keys
                        .iter()
                        .find(|(derived, _)| *derived == index)
                        .ok_or(Error::Key)?;
                    // Parsing checked that this public key commits to the coin being spent.
                    if request.public_key() != key.public_key() {
                        return Err(Error::Key);
                    }
                    // Borrow to keep just one copy of the 7.8 KB signature on the 44 KiB signing stack.
                    match &key.sign(request.digest(), request.signing_context()) {
                        Ok(signature) => Ok(Some(signature.to_vec())),
                        Err(_) => Err(Error::Signing),
                    }
                })
                .map_err(|e| match e {
                    BonsaiSigningError::Signing(SignerError::Signer(e)) => e,
                    _ => Error::Signing,
                })?;
        }
        let reply = self.pczt.serialize();
        if reply.len() > self.transport_capacity {
            return Err(Error::Capacity);
        }
        Ok(reply)
    }
}

/// The Orchard key of a unified full viewing key for `network`, which also views
/// Ironwood. Raw Orchard addresses don't name a network, so the key must.
fn orchard_key(ufvk: &str, network: NetworkType) -> Option<FullViewingKey> {
    let (on, _, ufvk) = unified::Ufvk::decode(ufvk).ok()?;
    if on != network {
        return None;
    }
    ufvk.items().into_iter().find_map(|item| match item {
        unified::Fvk::Orchard(bytes) => FullViewingKey::from_bytes(&bytes),
        _ => None,
    })
}

/// What the screen shows for a shielded output's address: the address the wallet gave, or
/// else a Unified Address of `recipient` alone. The receiver check parsed the wallet's
/// address, which trims any whitespace around it, so the screen shows that parse's encoding
/// rather than the string the wallet sent.
fn shown_address(
    user_address: Option<&str>,
    recipient: [u8; 43],
    network: NetworkType,
) -> Result<String, Error> {
    Ok(match user_address {
        Some(address) => ZcashAddress::try_from_encoded(address)
            .map_err(|_| Error::Output)?
            .encode(),
        None => unified::Address::try_from_items(
            Revision::R0,
            vec![Uitem::Data(Receiver::Orchard(recipient))],
        )
        .map_err(|_| Error::Output)?
        .encode(&network),
    })
}

/// What the screen shows for a memo, given its bytes without the trailing zeros: its text, or
/// `None` when it's empty. Refuses a memo that isn't text, since the screen could only show
/// its bytes, which would look like text. Refuses text with anything but printable ASCII and
/// line feeds too: the screen draws other controls as nothing and the review fonts draw
/// almost every other character as the same placeholder box.
fn shown_memo(stripped: &[u8]) -> Result<Option<String>, Error> {
    match Memo::from_bytes(stripped).map_err(|_| Error::Output)? {
        Memo::Empty => Ok(None),
        Memo::Text(text) if text.is_empty() => Ok(None),
        Memo::Text(text) if text.bytes().all(|b| matches!(b, b'\n' | b' '..=b'~')) => {
            Ok(Some(text.into()))
        }
        _ => Err(Error::Output),
    }
}

/// Whether `input` waits for a signature: it carries neither a signature nor a final
/// script. The device signs single keys only, so one signature completes an input.
fn waits(input: &section::Input) -> bool {
    input.input_script().is_none() && input.partial_signatures().is_empty()
}

/// What a signature under `parameters` adds to its PQ input in the reply. The wire input
/// maps each public key to its signature as fixed-size arrays, and the map's one-byte
/// length stays one byte, so a signature adds a public key and a signature.
fn signature_reply_bytes(parameters: ParameterSet) -> usize {
    parameters.public_key_bytes() + parameters.signature_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Text shows as itself. A memo that isn't text, or holds a character the review screen
    /// can't draw, is refused.
    #[test]
    fn shows_only_text_memos() {
        assert_eq!(shown_memo(b""), Ok(None));
        assert_eq!(shown_memo(&[0xF6]), Ok(None));
        assert_eq!(
            shown_memo(b"say \"hi\"\nto Bob"),
            Ok(Some("say \"hi\"\nto Bob".into()))
        );
        assert_eq!(shown_memo(&[0xFF, 1, 2]), Err(Error::Output));
        for text in [
            "pay\0 Bob",
            "pay\tBob",
            "pay\r\nBob",
            "pay\u{7F}",
            "caf\u{E9}",
            "pay\u{200B}Bob",
            "\u{1F600}",
        ] {
            assert_eq!(shown_memo(text.as_bytes()), Err(Error::Output), "{text:?}");
        }
    }

    /// The wallet's address shows as the receiver check parsed it, without the whitespace
    /// the parse trims.
    #[test]
    fn shows_the_parsed_address() {
        let ua = shown_address(None, [7; 43], NetworkType::Main).unwrap();
        let padded = format!(" \n{ua}\t\n");
        assert_eq!(
            shown_address(Some(&padded), [7; 43], NetworkType::Main),
            Ok(ua)
        );
    }
}
