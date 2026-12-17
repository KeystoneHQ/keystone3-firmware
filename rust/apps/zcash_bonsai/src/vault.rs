//! The account's vault. Under ZIP 333's initial restrictions an account gives out a single
//! PQ receiver, the Bonsai receiver of external key 0, which wallets call its vault.

use crate::{Error, Network};
use address::unified::{
    pq_lookup::{self, PqLookupError},
    PqReceiver, PqScheme,
};
use alloc::string::String;
use transparent::pq::{single_key, ParameterSet};

/// The vault of account 0 on one network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vault {
    network: Network,
    receiver: PqReceiver,
}

impl Vault {
    /// The vault whose external key 0 has the Bonsai public key `public_key`, on `network`.
    pub fn new(network: Network, public_key: &[u8]) -> Result<Self, Error> {
        if public_key.len() != bonsai::PUBLIC_KEY_BYTES {
            return Err(Error::Key);
        }
        let commitment =
            single_key::commitment(ParameterSet::Bonsai, public_key).map_err(|_| Error::Key)?;
        Ok(Self {
            network,
            receiver: PqReceiver::new(PqScheme::Bonsai, commitment),
        })
    }

    /// The network the vault is on.
    pub fn network(&self) -> Network {
        self.network
    }

    /// The commitment that an output paying the vault carries.
    pub fn commitment(&self) -> &[u8; 32] {
        self.receiver.commitment()
    }

    /// The address wallets show for the vault: a Revision 2 Unified Address that holds only
    /// its Bonsai receiver, in lowercase.
    pub fn address(&self) -> String {
        pq_lookup::encode(self.network.into(), self.receiver)
    }
}

/// What a scanned PQ address is to the device's vault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VaultCheck {
    /// The address is the vault's.
    Owned,
    /// The address names another receiver.
    NotOwned,
    /// The address names the vault's receiver with metadata, or holds more than one receiver,
    /// so the device can't vouch for all of it.
    Unsupported,
    /// The address is valid, but the device has no vault key to check it against.
    Unavailable,
    /// The text isn't a PQ address on the network.
    Invalid,
}

/// Checks `text`, a scanned PQ address, against `vault`, the device's vault on `network` if it
/// has one there. Uppercase is accepted, as QR codes often carry it, and mixed case is not.
pub fn check_vault_address(network: Network, vault: Option<&Vault>, text: &str) -> VaultCheck {
    let lookup = match pq_lookup::parse(text, network.into()) {
        Ok(lookup) => lookup,
        Err(PqLookupError::NotSinglePqReceiver) => return VaultCheck::Unsupported,
        Err(_) => return VaultCheck::Invalid,
    };
    let Some(vault) = vault.filter(|vault| vault.network == network) else {
        return VaultCheck::Unavailable;
    };
    if lookup.receiver() != vault.receiver {
        VaultCheck::NotOwned
    } else if !text.eq_ignore_ascii_case(lookup.canonical()) {
        VaultCheck::Unsupported
    } else {
        VaultCheck::Owned
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::derive_regular_key;
    use address::unified::{Address, Encoding, MetadataItem, Receiver, Revision, Uitem};
    use alloc::vec;

    fn vault() -> Vault {
        let seed: [u8; 32] = core::array::from_fn(|i| i as u8);
        let key = derive_regular_key(&seed, Network::Main, 0, 0).unwrap();
        Vault::new(Network::Main, &key.public_key()).unwrap()
    }

    /// The vault's address is the one the software wallet gives out for key 0, from the
    /// recovery vectors.
    #[test]
    fn shows_the_software_wallets_address() {
        let row = include_str!("recovery_vectors.txt")
            .lines()
            .find(|row| row.starts_with("main 0 0 "))
            .unwrap();
        let address = row.split_whitespace().nth(5).unwrap();
        assert_eq!(vault().address(), address);
        assert_eq!(
            check_vault_address(Network::Main, Some(&vault()), address),
            VaultCheck::Owned
        );
        assert_eq!(
            check_vault_address(Network::Main, Some(&vault()), &address.to_uppercase()),
            VaultCheck::Owned
        );
    }

    /// Another key's address, another network's, a damaged one and one with metadata are
    /// not reported as the vault.
    #[test]
    fn refuses_what_is_not_the_vault() {
        let seed: [u8; 32] = core::array::from_fn(|i| i as u8);
        let vault = vault();
        let other = derive_regular_key(&seed, Network::Main, 0, 1).unwrap();
        let other = Vault::new(Network::Main, &other.public_key()).unwrap();
        assert_eq!(
            check_vault_address(Network::Main, Some(&vault), &other.address()),
            VaultCheck::NotOwned
        );
        let test = Vault::new(
            Network::Test,
            &derive_regular_key(&seed, Network::Test, 0, 0)
                .unwrap()
                .public_key(),
        )
        .unwrap();
        assert_eq!(
            check_vault_address(Network::Main, Some(&vault), &test.address()),
            VaultCheck::Invalid
        );
        let mut damaged = vault.address();
        let last = if damaged.ends_with('q') { "p" } else { "q" };
        damaged.replace_range(damaged.len() - 1.., last);
        assert_eq!(
            check_vault_address(Network::Main, Some(&vault), &damaged),
            VaultCheck::Invalid
        );
        let mut mixed = vault.address();
        mixed.replace_range(..2, "TU");
        assert_eq!(
            check_vault_address(Network::Main, Some(&vault), &mixed),
            VaultCheck::Invalid
        );
        let with_expiry = Address::try_from_items(
            Revision::R2,
            vec![
                Uitem::Data(Receiver::PqTransparent(vault.receiver)),
                Uitem::Metadata(MetadataItem::ExpiryHeight(5_000_000)),
            ],
        )
        .unwrap()
        .encode(&Network::Main.into());
        assert_eq!(
            check_vault_address(Network::Main, Some(&vault), &with_expiry),
            VaultCheck::Unsupported
        );
        assert_eq!(
            check_vault_address(Network::Main, None, &vault.address()),
            VaultCheck::Unavailable
        );
    }

    /// The key is a Bonsai public key, or the device has no vault.
    #[test]
    fn needs_a_whole_public_key() {
        assert_eq!(Vault::new(Network::Main, &[7; 39]), Err(Error::Key));
    }
}
