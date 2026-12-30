//! Bonsai receiver keys and v7 payments over the Zcash QR flow. Keys use ZIP 333.
//! Payments use ZIP 374 PCZT v3 and can include legacy transparent, Bonsai,
//! Orchard and Ironwood inputs and outputs.
#![no_std]

extern crate alloc;

mod keys;
mod payment;
mod vault;

pub use bonsai::PUBLIC_KEY_BYTES;
pub use keys::{KeyReply, KeyRequest};
pub use payment::{
    LegacyKey, LegacyKeys, Request, Review, Reviewed, ReviewedCoin, ReviewedPool, REPLY_CAPACITY,
};
pub use vault::{check_vault_address, Vault, VaultCheck};

use alloc::vec::Vec;
use bonsai::{params::N, KeyMode, SigningKey};
use protocol::consensus::NetworkType;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;
use zip32::{
    registered::{self, PathElement},
    ChildIndex,
};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// The bytes aren't the message they claim to be.
    Envelope,
    /// The request was made for another seed.
    Wallet,
    /// The request names a key the device doesn't derive, or a coin it can't sign.
    Key,
    /// The signed reply wouldn't fit the transport.
    Capacity,
    /// The payment has an output or a value flow that the screen can't show.
    Output,
    /// A key failed to sign.
    Signing,
    /// The PQ input at this index already carries a signature or a final script that
    /// does not verify.
    InvalidSignature(usize),
}

/// The network a request is for. Testnet and Regtest share keys, but the device answers
/// only Mainnet and Testnet requests. The wallet's wire format also has a Regtest variant
/// after these two, which fails to decode here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Network {
    Main,
    Test,
}

impl From<Network> for NetworkType {
    fn from(network: Network) -> Self {
        match network {
            Network::Main => NetworkType::Main,
            Network::Test => NetworkType::Test,
        }
    }
}

impl Network {
    /// The coin type that keys on this network are derived under.
    pub fn coin_type(self) -> u32 {
        match self {
            Network::Main => 133,
            Network::Test => 1,
        }
    }
}

/// Checks the account and receiver index before the seed is unlocked.
pub fn check_key_origin(account: u32, index: u32) -> Result<(), Error> {
    if account >= (1 << 31) || index >= (1 << 31) {
        return Err(Error::Key);
    }
    Ok(())
}

/// Derives the device's regular Bonsai key as the wallet does: ZIP 32 registered key
/// derivation with context `Zcash PQ transparent keys` and ZIP number 333, at
/// `coin_type' / account' / scope' / index'`, in the external scope 0, with the last
/// element tagged `[scheme 1, profile 0]`. The first 60 bytes of the result are the
/// Bonsai secret, then its public seed.
pub fn derive_regular_key(
    seed: &[u8],
    network: Network,
    account: u32,
    index: u32,
) -> Result<SigningKey, Error> {
    check_key_origin(account, index)?;
    let path = [
        PathElement::new(ChildIndex::hardened(network.coin_type()), &[]),
        PathElement::new(ChildIndex::hardened(account), &[]),
        PathElement::new(ChildIndex::hardened(0), &[]),
        PathElement::new(ChildIndex::hardened(index), &[1, 0]),
    ];
    let mut material = Zeroizing::new(
        registered::cryptovalue_from_subpath(b"Zcash PQ transparent keys", seed, 333, &path)
            .map_err(|_| Error::Key)?,
    );
    let (secret, public_seed) = material[..3 * N].split_at_mut(2 * N);
    Ok(SigningKey::from_seed(
        KeyMode::Regular,
        secret.try_into().expect("the first 2 * N bytes"),
        public_seed.try_into().expect("the next N bytes"),
    ))
}

/// Reads `magic` followed by the postcard encoding of a message, refusing trailing bytes.
fn decode<T: for<'a> Deserialize<'a>>(bytes: &[u8], magic: &[u8]) -> Result<T, Error> {
    let body = bytes.strip_prefix(magic).ok_or(Error::Envelope)?;
    match postcard::take_from_bytes(body) {
        Ok((message, [])) => Ok(message),
        _ => Err(Error::Envelope),
    }
}

/// Writes `magic` followed by the postcard encoding of a message.
fn encode(message: &impl Serialize, magic: &[u8]) -> Vec<u8> {
    let mut bytes = magic.to_vec();
    bytes.extend(postcard::to_allocvec(message).expect("a message always encodes"));
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use address::unified::{pq_lookup, PqReceiver, PqScheme};
    use alloc::vec::Vec;
    use transparent::pq::{single_key, ParameterSet};

    /// The device restores the wallet's receivers from the same seed, on every network.
    #[test]
    fn matches_the_software_wallet_recovery_vectors() {
        let seed: [u8; 32] = core::array::from_fn(|i| i as u8);
        for row in include_str!("recovery_vectors.txt")
            .lines()
            .filter(|row| !row.starts_with('#'))
        {
            let fields: Vec<_> = row.split_whitespace().collect();
            let (network, network_type) = match fields[0] {
                "main" => (Network::Main, NetworkType::Main),
                "test" => (Network::Test, NetworkType::Test),
                "regtest" => (Network::Test, NetworkType::Regtest),
                other => panic!("unknown network {other}"),
            };
            let key = derive_regular_key(
                &seed,
                network,
                fields[1].parse().unwrap(),
                fields[2].parse().unwrap(),
            )
            .unwrap();
            let public_key = key.public_key();
            let commitment = single_key::commitment(ParameterSet::Bonsai, &public_key).unwrap();
            let address =
                pq_lookup::encode(network_type, PqReceiver::new(PqScheme::Bonsai, commitment));
            assert_eq!(hex::encode(public_key), fields[3]);
            assert_eq!(hex::encode(commitment), fields[4]);
            assert_eq!(address, fields[5]);
        }
    }
}
