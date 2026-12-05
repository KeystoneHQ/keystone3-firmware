use crate::{Pczt, common::AnchorRequirement};

impl super::Verifier {
    /// Parses the Orchard bundle and then verifies it in the given closure.
    pub fn with_orchard<E, F>(self, f: F) -> Result<Self, OrchardError<E>>
    where
        F: FnOnce(&orchard::pczt::Bundle) -> Result<(), OrchardError<E>>,
    {
        let bundle_version = crate::orchard::orchard_bundle_version(&self.pczt.global)
            .ok_or(OrchardError::UnsupportedConsensusBranchId)?;
        self.with_orchard_bundle_version(bundle_version, f)
    }

    /// Parses and verifies Orchard using an explicitly selected bundle version.
    ///
    /// Does not interpret or modify the consensus branch ID. The caller selects
    /// the supported protocol semantics; this does not validate network activation.
    /// Anchor requirements still follow the transaction format.
    ///
    /// Returns [`OrchardError::IncorrectValuePool`] for an Ironwood bundle version,
    /// [`OrchardError::Parse`] for invalid bundle data, or the closure's error.
    pub fn with_orchard_bundle_version<E, F>(
        self,
        bundle_version: orchard::bundle::BundleVersion,
        f: F,
    ) -> Result<Self, OrchardError<E>>
    where
        F: FnOnce(&orchard::pczt::Bundle) -> Result<(), OrchardError<E>>,
    {
        if bundle_version.value_pool() != orchard::ValuePool::Orchard {
            return Err(OrchardError::IncorrectValuePool);
        }
        let Pczt {
            global,
            transparent,
            sapling,
            orchard,
            ironwood,
        } = self.pczt;
        let anchor_requirement = AnchorRequirement::for_pre_authorization(global.tx_version);

        let parsed = orchard
            .into_parsed_with_version(bundle_version, anchor_requirement)
            .map_err(OrchardError::Parse)?;

        f(&parsed.bundle)?;

        Ok(Self {
            pczt: Pczt {
                global,
                transparent,
                sapling,
                orchard: parsed.reserialize(),
                ironwood,
            },
        })
    }

    /// Parses the Ironwood bundle and then verifies it in the given closure.
    pub fn with_ironwood<E, F>(self, f: F) -> Result<Self, OrchardError<E>>
    where
        F: FnOnce(&orchard::pczt::Bundle) -> Result<(), OrchardError<E>>,
    {
        let Pczt {
            global,
            transparent,
            sapling,
            orchard,
            ironwood,
        } = self.pczt;
        let anchor_requirement = AnchorRequirement::for_pre_authorization(global.tx_version);

        let parsed = ironwood
            .into_ironwood_parsed(anchor_requirement)
            .map_err(OrchardError::Parse)?;

        f(&parsed.bundle)?;

        Ok(Self {
            pczt: Pczt {
                global,
                transparent,
                sapling,
                orchard,
                ironwood: parsed.reserialize(),
            },
        })
    }
}

/// Errors that can occur while verifying the Orchard bundle of a PCZT.
#[derive(Debug)]
pub enum OrchardError<E> {
    Parse(crate::orchard::ParseError),
    /// An explicit bundle version belongs to a pool other than Orchard.
    IncorrectValuePool,
    /// The PCZT's consensus branch ID is unrecognized, or predates NU5 (under which
    /// the Orchard protocol is not supported).
    UnsupportedConsensusBranchId,
    Verify(orchard::pczt::VerifyError),
    Custom(E),
}

impl<E> From<orchard::pczt::VerifyError> for OrchardError<E> {
    fn from(e: orchard::pczt::VerifyError) -> Self {
        OrchardError::Verify(e)
    }
}

#[cfg(all(test, feature = "signer", feature = "io-finalizer"))]
mod tests {
    use alloc::vec;

    use orchard::bundle::BundleVersion;
    use zcash_protocol::{
        consensus::BranchId,
        constants::{V5_TX_VERSION, V5_VERSION_GROUP_ID, V6_TX_VERSION, V6_VERSION_GROUP_ID},
    };

    use crate::{
        Pczt,
        orchard::testing::dummy_action,
        roles::{creator::Creator, low_level_signer, verifier::Verifier},
    };

    use super::OrchardError;

    /// Opaque branch identifiers not present in the protocol crate.
    const UNKNOWN_IDS: [u32; 2] = [0xdead_beef, 0x1234_5678];
    /// Mainnet's BIP 44 coin type, used only to initialize the test PCZT.
    const COIN_TYPE: u32 = 133;
    /// An arbitrary expiry height for structurally valid test data.
    const EXPIRY_HEIGHT: u32 = 10;
    /// An invalid reserved flag, independent of Orchard protocol revision.
    const RESERVED_FLAG: u8 = 0x80;

    fn fixture() -> Pczt {
        let mut pczt = Creator::new(BranchId::Nu6.into(), EXPIRY_HEIGHT, COIN_TYPE, None, None)
            .unwrap()
            .build()
            .unwrap();
        pczt.orchard.actions = vec![dummy_action()];
        pczt.orchard.anchor = Some(crate::orchard::DEFAULT_ANCHOR);
        pczt
    }

    #[test]
    fn explicit_orchard_version_preserves_opaque_branch_and_bundle() {
        for id in UNKNOWN_IDS {
            assert!(BranchId::try_from(id).is_err());
        }
        for branch in [UNKNOWN_IDS[0], UNKNOWN_IDS[1], BranchId::Sprout.into()] {
            for (tx_version, group_id) in [
                (V5_TX_VERSION, V5_VERSION_GROUP_ID),
                (V6_TX_VERSION, V6_VERSION_GROUP_ID),
            ] {
                for bundle_version in [
                    BundleVersion::orchard_insecure_v1(),
                    BundleVersion::orchard_v2(),
                    BundleVersion::orchard_v3(),
                ] {
                    let mut pczt = fixture();
                    pczt.global.consensus_branch_id = branch;
                    pczt.global.tx_version = tx_version;
                    pczt.global.version_group_id = group_id;
                    let verified = Verifier::new(pczt.clone())
                        .with_orchard_bundle_version::<(), _>(bundle_version, |b| {
                            assert_eq!(*b.bundle_version(), bundle_version);
                            Ok(())
                        })
                        .unwrap()
                        .finish();
                    let expected = pczt.clone().serialize().unwrap();
                    assert_eq!(verified.clone().serialize().unwrap(), expected);
                    let signed = low_level_signer::Signer::new(verified)
                        .sign_orchard_with_bundle_version::<low_level_signer::OrchardParseError, _>(
                            bundle_version,
                            |p, b, _| {
                                assert_eq!(*p.global().consensus_branch_id(), branch);
                                assert_eq!(*b.bundle_version(), bundle_version);
                                Ok(())
                            },
                        )
                        .unwrap()
                        .finish();
                    assert_eq!(signed.serialize().unwrap(), expected);
                    assert!(matches!(
                        Verifier::new(pczt.clone()).with_orchard::<(), _>(|_| Ok(())),
                        Err(OrchardError::UnsupportedConsensusBranchId)
                    ));
                    assert!(matches!(
                        low_level_signer::Signer::new(pczt)
                            .sign_orchard_with::<low_level_signer::OrchardParseError, _>(
                                |_, _, _| Ok(())
                            ),
                        Err(low_level_signer::OrchardParseError::UnsupportedConsensusBranchId)
                    ));
                }
            }
        }
    }

    #[test]
    fn explicit_orchard_version_retains_parse_and_pool_checks() {
        let mut pczt = fixture();
        pczt.global.consensus_branch_id = UNKNOWN_IDS[0];
        let version = BundleVersion::orchard_v2();
        assert!(matches!(
            Verifier::new(pczt.clone())
                .with_orchard_bundle_version::<(), _>(BundleVersion::ironwood_v3(), |_| panic!(
                    "wrong pool"
                )),
            Err(OrchardError::IncorrectValuePool)
        ));
        assert!(matches!(
            low_level_signer::Signer::new(pczt.clone())
                .sign_orchard_with_bundle_version::<low_level_signer::OrchardParseError, _>(
                    BundleVersion::ironwood_v3(),
                    |_, _, _| panic!("wrong pool")
                ),
            Err(low_level_signer::OrchardParseError::IncorrectValuePool)
        ));
        for missing_anchor in [false, true] {
            let mut malformed = pczt.clone();
            if missing_anchor {
                malformed.orchard.anchor = None;
            } else {
                malformed.orchard.flags = RESERVED_FLAG;
            }
            assert!(matches!(
                Verifier::new(malformed.clone())
                    .with_orchard_bundle_version::<(), _>(version, |_| panic!("malformed bundle")),
                Err(OrchardError::Parse(_))
            ));
            assert!(matches!(
                low_level_signer::Signer::new(malformed)
                    .sign_orchard_with_bundle_version::<low_level_signer::OrchardParseError, _>(
                        version,
                        |_, _, _| panic!("malformed bundle")
                    ),
                Err(low_level_signer::OrchardParseError::Parse(_))
            ));
        }
    }
}
