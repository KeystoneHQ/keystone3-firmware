//! Address and redeem-script derivation for ZIP 48 multi-sig wallets.
//!
//! Everything here delegates to [`zip48::FullViewingKey::derive_address`], which builds
//! the sorted-multisig redeem script, wraps it in `sh(...)` and extracts the P2SH
//! address. Deriving the two together matters: validating a P2SH input means checking the
//! redeem script the PCZT supplies against the one the wallet would have produced, not
//! just the address.

use alloc::string::ToString;

use zcash_vendor::{
    transparent::address::TransparentAddress,
    zcash_address::ZcashAddress,
    zcash_keys::address::Receiver,
    zcash_keys::keys::transparent::NonHardenedChildIndex,
    zcash_protocol::consensus::{self},
    zcash_script::script,
    zip32::Scope,
};

use crate::{multi_sig::MultiSigWallet, ZcashError};

/// Derives the P2SH address and redeem script for one address of a multi-sig wallet.
///
/// `scope` selects the external (receive) or internal (change) chain and `index` the
/// address within it, so distinct `(scope, index)` pairs give distinct addresses.
pub fn derive_address(
    wallet: &MultiSigWallet,
    scope: Scope,
    index: u32,
) -> Result<(TransparentAddress, script::Redeem), ZcashError> {
    let index = NonHardenedChildIndex::from_index(index).ok_or_else(|| {
        ZcashError::MultiSigWalletAddressCalError(alloc::format!(
            "address index {index} is hardened"
        ))
    })?;
    Ok(wallet.fvk().derive_address(scope, index))
}

/// The encoded P2SH address for one address of a multi-sig wallet.
pub fn derive_encoded_address<P: consensus::Parameters>(
    params: &P,
    wallet: &MultiSigWallet,
    scope: Scope,
    index: u32,
) -> Result<alloc::string::String, ZcashError> {
    let (address, _) = derive_address(wallet, scope, index)?;
    Ok(Receiver::Transparent(address)
        .to_zcash_address(params.network_type())
        .encode())
}

/// Whether `address` is one this wallet controls at `(scope, index)`.
///
/// Used to recognize our own change outputs; a caller that also has a redeem script
/// should compare that too, via [`derive_address`].
pub fn is_wallet_address<P: consensus::Parameters>(
    params: &P,
    wallet: &MultiSigWallet,
    scope: Scope,
    index: u32,
    address: &ZcashAddress,
) -> Result<bool, ZcashError> {
    Ok(derive_encoded_address(params, wallet, scope, index)? == address.encode().to_string())
}

#[cfg(test)]
mod tests {
    extern crate std;

    use alloc::{string::String, vec::Vec};

    use zcash_vendor::{
        zcash_keys::keys::transparent::zip48,
        zcash_protocol::consensus::{MainNetwork, Parameters, TestNetwork},
        zip32::{self, Scope},
    };

    use super::*;
    use crate::multi_sig::MultiSigWallet;

    /// Two participants derived from fixed seeds, as BIP 388 `KEY_INFO` expressions.
    fn key_info<P: consensus::Parameters>(params: &P, seeds: &[[u8; 32]]) -> Vec<String> {
        seeds
            .iter()
            .map(|seed| {
                zip48::AccountPrivKey::from_seed(params, seed, zip32::AccountId::ZERO)
                    .expect("valid ZIP 48 seed")
                    .to_account_pubkey()
                    .key_info_expression(params)
            })
            .collect()
    }

    fn wallet_2_of_2<P: consensus::Parameters>(params: &P) -> MultiSigWallet {
        MultiSigWallet::from_key_info_expressions(
            params,
            "test".into(),
            "keystone".into(),
            2,
            &key_info(params, &[[7u8; 32], [9u8; 32]]),
        )
        .expect("2-of-2 is a valid policy")
    }

    #[test]
    fn distinct_scope_and_index_give_distinct_addresses() {
        let params = MainNetwork;
        let wallet = wallet_2_of_2(&params);

        let receive_0 = derive_encoded_address(&params, &wallet, Scope::External, 0).unwrap();
        let receive_1 = derive_encoded_address(&params, &wallet, Scope::External, 1).unwrap();
        let change_0 = derive_encoded_address(&params, &wallet, Scope::Internal, 0).unwrap();

        assert_ne!(receive_0, receive_1);
        assert_ne!(receive_0, change_0);
        assert_ne!(receive_1, change_0);
    }

    #[test]
    fn addresses_are_p2sh() {
        let params = MainNetwork;
        let wallet = wallet_2_of_2(&params);
        let (address, _) = derive_address(&wallet, Scope::External, 0).unwrap();
        assert!(matches!(address, TransparentAddress::ScriptHash(_)));
    }

    #[test]
    fn redeem_script_is_derived_with_the_address() {
        let params = MainNetwork;
        let wallet = wallet_2_of_2(&params);
        let (_, receive_0) = derive_address(&wallet, Scope::External, 0).unwrap();
        let (_, receive_1) = derive_address(&wallet, Scope::External, 1).unwrap();
        // Each address commits to its own redeem script, which is what makes checking a
        // P2SH input against the wallet meaningful.
        assert_ne!(receive_0, receive_1);
    }

    #[test]
    fn mainnet_and_testnet_addresses_differ() {
        let main = derive_encoded_address(
            &MainNetwork,
            &wallet_2_of_2(&MainNetwork),
            Scope::External,
            0,
        )
        .unwrap();
        let test = derive_encoded_address(
            &TestNetwork,
            &wallet_2_of_2(&TestNetwork),
            Scope::External,
            0,
        )
        .unwrap();
        assert_ne!(main, test);
    }

    #[test]
    fn is_wallet_address_recognizes_only_its_own() {
        let params = MainNetwork;
        let wallet = wallet_2_of_2(&params);
        let (address, _) = derive_address(&wallet, Scope::External, 0).unwrap();
        let address = Receiver::Transparent(address).to_zcash_address(params.network_type());

        assert!(is_wallet_address(&params, &wallet, Scope::External, 0, &address).unwrap());
        assert!(!is_wallet_address(&params, &wallet, Scope::External, 1, &address).unwrap());
        assert!(!is_wallet_address(&params, &wallet, Scope::Internal, 0, &address).unwrap());
    }

    #[test]
    fn only_p2sh_is_a_supported_format() {
        use crate::multi_sig::MultiSigFormat;
        assert_eq!(MultiSigFormat::from("P2SH").unwrap(), MultiSigFormat::P2sh);
        // Bitcoin also has these; Zcash has no segwit, so they must be rejected by name
        // rather than quietly treated as P2SH.
        for unsupported in ["P2WSH", "P2WSH-P2SH"] {
            assert!(MultiSigFormat::from(unsupported).is_err());
        }
    }

    #[test]
    fn a_threshold_above_the_participant_count_is_rejected() {
        let params = MainNetwork;
        assert!(MultiSigWallet::from_key_info_expressions(
            &params,
            "test".into(),
            "keystone".into(),
            3,
            &key_info(&params, &[[7u8; 32], [9u8; 32]]),
        )
        .is_err());
    }

    #[test]
    fn a_zero_threshold_is_rejected() {
        let params = MainNetwork;
        assert!(MultiSigWallet::from_key_info_expressions(
            &params,
            "test".into(),
            "keystone".into(),
            0,
            &key_info(&params, &[[7u8; 32], [9u8; 32]]),
        )
        .is_err());
    }

    #[test]
    fn keys_for_another_network_are_rejected() {
        // The expressions encode their network in the xpub prefix and coin type, so a
        // testnet participant cannot end up in a mainnet wallet.
        assert!(MultiSigWallet::from_key_info_expressions(
            &MainNetwork,
            "test".into(),
            "keystone".into(),
            2,
            &key_info(&TestNetwork, &[[7u8; 32], [9u8; 32]]),
        )
        .is_err());
    }

    #[test]
    fn our_key_info_expression_is_what_the_wallet_is_built_from() {
        use crate::multi_sig::key_info_expression;

        let params = MainNetwork;
        // A wallet assembled from the expression this device publishes must be one it can
        // then recognize as its own — otherwise a user could never join a wallet.
        let ours = key_info_expression(&params, &[7u8; 32], 0).unwrap();
        let theirs = key_info_expression(&params, &[9u8; 32], 0).unwrap();
        let wallet = MultiSigWallet::from_key_info_expressions(
            &params,
            "test".into(),
            "keystone".into(),
            2,
            &[ours, theirs],
        )
        .unwrap();
        assert!(wallet.contains_seed(&[7u8; 32]).unwrap());
    }

    #[test]
    fn key_info_expressions_differ_by_network_and_account() {
        use crate::multi_sig::key_info_expression;

        let main = key_info_expression(&MainNetwork, &[7u8; 32], 0).unwrap();
        assert_ne!(
            main,
            key_info_expression(&TestNetwork, &[7u8; 32], 0).unwrap()
        );
        assert_ne!(
            main,
            key_info_expression(&MainNetwork, &[7u8; 32], 1).unwrap()
        );
    }

    /// A seed buffer the keystore never filled is all zeros. Handing out a key for it
    /// would give a coordinator a participant nobody can sign for.
    #[test]
    fn no_key_info_for_a_trivial_seed() {
        use crate::multi_sig::key_info_expression;

        assert!(key_info_expression(&MainNetwork, &[0u8; 64], 0).is_err());
        assert!(key_info_expression(&TestNetwork, &[0xffu8; 64], 0).is_err());
    }

    #[test]
    fn a_wallet_recognizes_a_participant_seed() {
        let params = MainNetwork;
        let wallet = wallet_2_of_2(&params);
        assert!(wallet.contains_seed(&[7u8; 32]).unwrap());
        assert!(wallet.contains_seed(&[9u8; 32]).unwrap());
    }

    #[test]
    fn a_wallet_refuses_a_seed_it_was_not_built_from() {
        let params = MainNetwork;
        let wallet = wallet_2_of_2(&params);
        // Importing a wallet we hold no key for would leave the user to discover that
        // only when signing fails.
        assert!(!wallet.contains_seed(&[11u8; 32]).unwrap());
    }

    #[test]
    fn no_participants_is_rejected() {
        assert!(MultiSigWallet::from_key_info_expressions(
            &MainNetwork,
            "test".into(),
            "keystone".into(),
            1,
            &[],
        )
        .is_err());
    }
}
