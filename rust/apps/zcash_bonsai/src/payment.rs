use crate::{decode, derive_regular_key, encode, Error, Network};
use address::{
    unified::{pq_lookup, PqReceiver, PqScheme},
    ToAddress, ZcashAddress,
};
use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};
use core::convert::Infallible;
use primitives::transaction::pq::pczt::{self as section, SignerError};
use protocol::value::ZatBalance;
use serde::{Deserialize, Serialize};
use transparent::{address::TransparentAddress, pq::ParameterSet, util::hash160};
use wallet_pczt::v3::{BonsaiSigningError, LegacySigningError, Pczt};
use zip32::fingerprint::SeedFingerprint;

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
    /// Whether this output pays the same Bonsai receiver as a PQ input that the device
    /// signs. Signing checks each such input's key against the seed before it signs
    /// anything, so a payment that shows this wrongly can't be signed. Always false for an
    /// input.
    pub mine: bool,
}

/// What the device screen shows. Amounts and addresses come from the parsed coins. ZIP 374
/// lets a signer show a Bonsai output as change only for a ZIP 333 change key, which
/// ZIP 333 doesn't derive yet, so the wallet's change shows as an ordinary output, marked
/// as the user's own when [`ReviewedCoin::mine`] holds.
pub struct Review {
    pub network: Network,
    pub account: u32,
    pub inputs: Vec<ReviewedCoin>,
    pub outputs: Vec<ReviewedCoin>,
    pub fee_zat: u64,
}

/// A checked request waiting for the user's approval. It holds everything signing needs
/// except the seed.
pub struct Reviewed {
    pczt: Pczt,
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
    /// The device doesn't check the spent coins: every v7 digest commits to them, so a
    /// signature over a misstated coin doesn't verify.
    pub fn review(self, wallet: &[u8; 32], transport_capacity: usize) -> Result<Reviewed, Error> {
        if self.seed_fingerprint != *wallet {
            return Err(Error::Wallet);
        }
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
        // The reply is the device's own encoding of the PCZT, which writes out in full any
        // Ironwood field the request left for the device to derive, plus the signatures.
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
            .and_then(|n| n.checked_add(pczt.serialize().len()))
            .ok_or(Error::Capacity)?;
        if reply_bound > transport_capacity {
            return Err(Error::Capacity);
        }
        // The review shows the transparent outputs and the fee, which must balance every
        // pool's value. A request that moves value into or out of a shielded pool, or
        // removes it from circulation (ZIP 233), would spend more than the screen shows.
        // `parse_on_device` checks the balance only once `tx_modifiable` is zero, so it is
        // checked here before the screen shows the fee. No request from the wallet carries a
        // Sapling or an Orchard bundle, so one is refused even when its value nets to zero.
        pczt.check_value_balance().map_err(|_| Error::Envelope)?;
        if pczt.has_sapling_or_orchard()
            || moves_ironwood(&pczt)
            || pczt.global().zip233_amount() != 0
        {
            return Err(Error::Output);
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
        // Before it signs, Common's PQ signer checks the request and the v7 transaction
        // rules, and verifies every signature and final script that the request carries. A
        // dry run that holds no key does that before review.
        Pczt::parse_on_device(&self.envelope, network)
            .map_err(|_| Error::Envelope)?
            .sign_bonsai(|_| Ok::<_, Infallible>(None))
            .map_err(|e| match e {
                BonsaiSigningError::Signing(SignerError::InvalidExistingSignature(index)) => {
                    Error::InvalidSignature(index)
                }
                _ => Error::Envelope,
            })?;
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
                address: legacy_address(
                    TransparentAddress::from_script_from_chain(input.script_pubkey())
                        .ok_or(Error::Key)?,
                ),
                amount_zat: input.value().into_u64(),
                mine: false,
            });
        }
        for input in pq.inputs() {
            inputs.push(ReviewedCoin {
                address: pq_address(input.coin().commitment()),
                amount_zat: input.coin().value().into_u64(),
                mine: false,
            });
        }
        let signed_receivers: Vec<&[u8; 32]> = pq
            .inputs()
            .iter()
            .filter(|input| waits(input))
            .map(|input| input.coin().commitment())
            .collect();
        let mut outputs = Vec::new();
        for out in legacy.outputs() {
            outputs.push(ReviewedCoin {
                address: legacy_address(
                    TransparentAddress::from_script_pubkey(out.script_pubkey())
                        .ok_or(Error::Output)?,
                ),
                amount_zat: out.value().into_u64(),
                mine: false,
            });
        }
        for output in pq.outputs() {
            let coin = output.txout();
            if coin.format() != 0 || coin.scheme() != 1 {
                return Err(Error::Output);
            }
            outputs.push(ReviewedCoin {
                address: pq_address(coin.commitment()),
                amount_zat: coin.value().into_u64(),
                mine: signed_receivers.contains(&coin.commitment()),
            });
        }
        let review = Review {
            network: self.network,
            account: self.account,
            inputs,
            outputs,
            fee_zat: pczt.fee().map_err(|_| Error::Envelope)?.into_u64(),
        };
        Ok(Reviewed {
            pczt,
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
    /// What the screen shows before the user approves.
    pub fn review(&self) -> &Review {
        &self.review
    }

    /// Signs the approved payment once the seed is unlocked, and returns the signed
    /// request. Refuses, without signing anything, unless the seed is the one the wallet
    /// named and holds the key of each PQ input that waits for a signature. Each legacy
    /// input is checked against its key as it is signed.
    pub fn sign(mut self, seed: &[u8], legacy: &mut impl LegacyKeys) -> Result<Vec<u8>, Error> {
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
        let reply = self.pczt.serialize();
        if reply.len() > self.transport_capacity {
            return Err(Error::Capacity);
        }
        Ok(reply)
    }
}

/// Whether `pczt` moves value through Ironwood. The review shows no Ironwood action, so the
/// device refuses a funded one even when the spends and outputs net to zero. Zero-value
/// padding moves nothing and passes. The declared balance could hide a funded spend, so
/// each spend and output is also checked against its value commitment.
fn moves_ironwood(pczt: &Pczt) -> bool {
    pczt.ironwood_value_balance()
        .map_or(true, |balance| balance != ZatBalance::zero())
        || pczt.spends_ironwood_notes().unwrap_or(true)
        || pczt
            .ironwood_outputs()
            .map_or(true, |outputs| !outputs.is_empty())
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
