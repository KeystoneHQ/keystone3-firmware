use crate::{check_key_origin, decode, derive_regular_key, encode, Error, Network};

/// The length of a Bonsai public key.
const PUBLIC_KEY_LEN: usize = 40;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};
use zip32::fingerprint::SeedFingerprint;

/// A wallet's request for the public keys of a run of the device's Bonsai receivers. On
/// the wire it is [`KeyRequest::MAGIC`] followed by the postcard encoding of these fields.
#[derive(Clone, Serialize, Deserialize)]
pub struct KeyRequest {
    /// The ZIP 32 fingerprint of the seed the wallet expects.
    pub seed_fingerprint: [u8; 32],
    pub network: Network,
    pub account: u32,
    /// The first receiver index.
    pub start: u32,
    pub count: u32,
}

/// The device's reply to a [`KeyRequest`]: the request's seed, network, account and start,
/// with the 40-byte public key of each receiver in order. On the wire it is
/// [`KeyReply::MAGIC`] followed by the postcard encoding of these fields.
#[derive(Clone, Serialize, Deserialize)]
pub struct KeyReply {
    pub seed_fingerprint: [u8; 32],
    pub network: Network,
    pub account: u32,
    pub start: u32,
    pub public_keys: Vec<Vec<u8>>,
}

impl KeyRequest {
    /// Marks a key request, so the device can tell it apart from a PCZT in the same UR
    /// type. The last byte is the format version.
    pub const MAGIC: &'static [u8] = b"ZBKQ\x01";
    /// A request covers at most one recoverable key window of the wallet.
    pub const MAX_KEYS: u32 = 10;

    /// Reads a request written by [`KeyRequest::encode`], refusing trailing bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        decode(bytes, Self::MAGIC)
    }

    /// Writes the request in its wire format.
    pub fn encode(&self) -> Vec<u8> {
        encode(self, Self::MAGIC)
    }

    /// Checks the wallet fingerprint and the requested receiver range without the seed.
    pub fn check(&self, wallet: &[u8; 32]) -> Result<(), Error> {
        if self.seed_fingerprint != *wallet {
            return Err(Error::Wallet);
        }
        if !(1..=Self::MAX_KEYS).contains(&self.count) {
            return Err(Error::Key);
        }
        let last = self.start.checked_add(self.count - 1).ok_or(Error::Key)?;
        check_key_origin(self.account, last)
    }

    /// Derives the requested public keys once the seed is unlocked, and returns the
    /// encoded reply.
    pub fn derive(&self, seed: &[u8]) -> Result<Vec<u8>, Error> {
        let wallet = SeedFingerprint::from_seed(seed)
            .ok_or(Error::Wallet)?
            .to_bytes();
        self.check(&wallet)?;
        let public_keys = (self.start..self.start + self.count)
            .map(|index| {
                derive_regular_key(seed, self.network, self.account, index)
                    .map(|key| key.public_key().to_vec())
            })
            .collect::<Result<_, _>>()?;
        let reply = KeyReply {
            seed_fingerprint: wallet,
            network: self.network,
            account: self.account,
            start: self.start,
            public_keys,
        };
        Ok(reply.encode())
    }
}

impl KeyReply {
    /// Marks a key reply. The last byte is the format version.
    pub const MAGIC: &'static [u8] = b"ZBKR\x01";
    /// The receivers a connect QR carries. The wallet issues receiver 0 until a payment to
    /// it settles and only then moves to 1, so these two cover nearly every account
    /// without a separate key request.
    pub const CONNECT_KEYS: u32 = 2;

    /// Derives the encoded reply for the first [`Self::CONNECT_KEYS`] receivers of
    /// `account`, for the connect QR.
    pub fn derive_connect_keys(
        seed: &[u8],
        network: Network,
        account: u32,
    ) -> Result<Vec<u8>, Error> {
        KeyRequest {
            seed_fingerprint: SeedFingerprint::from_seed(seed)
                .ok_or(Error::Wallet)?
                .to_bytes(),
            network,
            account,
            start: 0,
            count: Self::CONNECT_KEYS,
        }
        .derive(seed)
    }

    /// Checks that a reply is the connect keys of `wallet`'s `account` on `network`.
    pub fn check_connect_keys(
        &self,
        wallet: &[u8; 32],
        network: Network,
        account: u32,
    ) -> Result<(), Error> {
        if self.seed_fingerprint != *wallet {
            return Err(Error::Wallet);
        }
        let keys_ok = self.public_keys.len() == Self::CONNECT_KEYS as usize
            && self
                .public_keys
                .iter()
                .all(|key| key.len() == PUBLIC_KEY_LEN);
        if self.network != network || self.account != account || self.start != 0 || !keys_ok {
            return Err(Error::Key);
        }
        Ok(())
    }

    /// Reads a reply written by [`KeyReply::encode`], refusing trailing bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        decode(bytes, Self::MAGIC)
    }

    /// Writes the reply in its wire format.
    pub fn encode(&self) -> Vec<u8> {
        encode(self, Self::MAGIC)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: [u8; 32] = [42; 32];

    fn request(start: u32, count: u32) -> KeyRequest {
        KeyRequest {
            seed_fingerprint: SeedFingerprint::from_seed(&SEED).unwrap().to_bytes(),
            network: Network::Test,
            account: 0,
            start,
            count,
        }
    }

    #[test]
    fn derives_the_requested_receivers() {
        let request = KeyRequest::decode(&request(3, 2).encode()).unwrap();
        let reply = KeyReply::decode(&request.derive(&SEED).unwrap()).unwrap();
        assert_eq!(reply.seed_fingerprint, request.seed_fingerprint);
        assert_eq!(reply.network, Network::Test);
        assert_eq!((reply.account, reply.start), (0, 3));
        let expected: Vec<Vec<u8>> = (3..5)
            .map(|index| {
                derive_regular_key(&SEED, Network::Test, 0, index)
                    .unwrap()
                    .public_key()
                    .to_vec()
            })
            .collect();
        assert_eq!(reply.public_keys, expected);
    }

    #[test]
    fn refuses_another_seed_and_bad_ranges() {
        assert_eq!(request(0, 1).derive(&[7; 32]).err(), Some(Error::Wallet));
        assert_eq!(request(0, 1).check(&[7; 32]), Err(Error::Wallet));
        let wallet = request(0, 1).seed_fingerprint;
        assert_eq!(request(0, 0).check(&wallet), Err(Error::Key));
        assert_eq!(
            request(0, KeyRequest::MAX_KEYS + 1).check(&wallet),
            Err(Error::Key)
        );
        assert_eq!(request(u32::MAX, 1).check(&wallet), Err(Error::Key));
        let last = (1 << 31) - 1;
        assert_eq!(request(last, 1).check(&wallet), Ok(()));
        assert_eq!(request(last, 2).check(&wallet), Err(Error::Key));
    }

    /// The connect keys are receivers 0 and 1, as a key request for them derives, and the
    /// check refuses them for another seed, network or account.
    #[test]
    fn derives_and_checks_the_connect_keys() {
        let bytes = KeyReply::derive_connect_keys(&SEED, Network::Test, 0).unwrap();
        assert_eq!(bytes, request(0, 2).derive(&SEED).unwrap());
        let reply = KeyReply::decode(&bytes).unwrap();
        let wallet = request(0, 1).seed_fingerprint;
        assert_eq!(reply.check_connect_keys(&wallet, Network::Test, 0), Ok(()));
        assert_eq!(
            reply.check_connect_keys(&[7; 32], Network::Test, 0),
            Err(Error::Wallet)
        );
        assert_eq!(
            reply.check_connect_keys(&wallet, Network::Main, 0),
            Err(Error::Key)
        );
        assert_eq!(
            reply.check_connect_keys(&wallet, Network::Test, 1),
            Err(Error::Key)
        );
    }

    /// A Regtest request, which the wallet encodes as the network after Testnet, and a
    /// request with trailing bytes don't decode.
    #[test]
    fn refuses_regtest_and_trailing_bytes() {
        let mut regtest = request(0, 1).encode();
        let network = KeyRequest::MAGIC.len() + 32;
        assert_eq!(regtest[network], 1);
        regtest[network] = 2;
        assert!(KeyRequest::decode(&regtest).is_err());
        let mut trailing = request(0, 1).encode();
        trailing.push(0);
        assert!(KeyRequest::decode(&trailing).is_err());
    }
}
