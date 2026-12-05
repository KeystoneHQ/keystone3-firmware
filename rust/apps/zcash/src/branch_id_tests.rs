use alloc::{format, vec::Vec};

use bitcoin::secp256k1::{ecdsa::Signature, Message, PublicKey, Secp256k1};
use blake2b_simd::{Hash, Params};
use incrementalmerkletree::Retention;
use keystore::algorithms::zcash::derive_ufvk;
use serde::{Deserialize, Serialize};
use shardtree::{store::memory::MemoryShardStore, ShardTree};
use zcash_primitives::transaction::txid::TxIdDigester;
use zcash_primitives::transaction::{builder::PcztParts, TxVersion};
use zcash_vendor::{
    orchard::primitives::redpallas,
    pczt::{
        common::determine_lock_time,
        roles::{creator::Creator, redactor::Redactor, verifier::Verifier},
    },
    zcash_protocol::{consensus::BranchId, constants},
};

use super::*;
use crate::pczt::test_support::{self, Nu6_3Network, SamplePczt};

const UNKNOWN_IDS: [u32; 2] = [0xdead_beef, 0x1234_5678];

fn branch_ids() -> [u32; 4] {
    for id in UNKNOWN_IDS {
        assert!(BranchId::try_from(id).is_err());
    }
    [
        UNKNOWN_IDS[0],
        UNKNOWN_IDS[1],
        BranchId::Sprout.into(),
        BranchId::Nu6_3.into(),
    ]
}

fn with_header(bytes: &[u8], version: u32, group: u32, branch: u32) -> Vec<u8> {
    let (_, rest) = postcard::take_from_bytes::<(u32, u32, u32)>(&bytes[8..]).unwrap();
    let mut out = postcard::to_extend(&(version, group, branch), bytes[..8].to_vec()).unwrap();
    out.extend_from_slice(rest);
    out
}

fn with_branch(bytes: &[u8], branch: u32) -> Vec<u8> {
    let parsed = Pczt::parse(bytes).unwrap();
    with_header(
        bytes,
        *parsed.global().tx_version(),
        *parsed.global().version_group_id(),
        branch,
    )
}

fn h(personal: &[u8; 16], bytes: &[u8]) -> Hash {
    Params::new().hash_length(32).personal(personal).hash(bytes)
}

/// Independent reference: upstream transaction/bundle digest implementations supply
/// the pool nodes from the original fixture. Only ZIP 244's header, S.2, and root
/// are assembled here, with the opaque ID. No production firmware hasher is used.
fn reference_sighash(original: &Pczt, branch: u32, input: Option<usize>) -> [u8; 32] {
    let tx = original.clone().into_effects().unwrap();
    let nodes = tx.digest(TxIdDigester);
    let lock_time =
        determine_lock_time(original.global(), original.transparent().inputs()).unwrap();
    let mut header = Vec::new();
    for word in [
        *original.global().tx_version() | 0x8000_0000,
        *original.global().version_group_id(),
        branch,
        lock_time,
        *original.global().expiry_height(),
    ] {
        header.extend_from_slice(&word.to_le_bytes());
    }
    let mut root = h(b"ZTxIdHeadersHash", &header).as_bytes().to_vec();
    let t = original.transparent();
    let mut transparent = Vec::new();
    if let Some(digests) = nodes.transparent_digests() {
        if !t.inputs().is_empty() {
            transparent.push(1); // SIGHASH_ALL
            transparent.extend_from_slice(digests.prevouts_digest.as_bytes());
            let amounts: Vec<_> = t
                .inputs()
                .iter()
                .flat_map(|i| i.value().to_le_bytes())
                .collect();
            transparent.extend_from_slice(h(b"ZTxTrAmountsHash", &amounts).as_bytes());
            let mut scripts = Vec::new();
            for i in t.inputs() {
                assert!(i.script_pubkey().len() < 253);
                scripts.push(i.script_pubkey().len() as u8);
                scripts.extend_from_slice(i.script_pubkey());
            }
            transparent.extend_from_slice(h(b"ZTxTrScriptsHash", &scripts).as_bytes());
        } else {
            transparent.extend_from_slice(digests.prevouts_digest.as_bytes());
        }
        transparent.extend_from_slice(digests.sequence_digest.as_bytes());
        transparent.extend_from_slice(digests.outputs_digest.as_bytes());
        if !t.inputs().is_empty() {
            let mut current = Vec::new();
            if let Some(index) = input {
                let i = &t.inputs()[index];
                current.extend_from_slice(i.prevout_txid());
                current.extend_from_slice(&i.prevout_index().to_le_bytes());
                current.extend_from_slice(&i.value().to_le_bytes());
                current.push(i.script_pubkey().len() as u8);
                current.extend_from_slice(i.script_pubkey());
                current.extend_from_slice(&i.sequence().unwrap_or(u32::MAX).to_le_bytes());
            }
            transparent.extend_from_slice(h(b"Zcash___TxInHash", &current).as_bytes());
        }
    }
    root.extend_from_slice(h(b"ZTxIdTranspaHash", &transparent).as_bytes());
    root.extend_from_slice(
        nodes
            .sapling_digest()
            .copied()
            .unwrap_or_else(|| h(b"ZTxIdSaplingHash", &[]))
            .as_bytes(),
    );
    let v6 = pczt::pczt_is_v6(original);
    root.extend_from_slice(
        nodes
            .orchard_digest()
            .copied()
            .unwrap_or_else(|| {
                h(
                    if v6 {
                        b"ZTxIdOrchardH_v6"
                    } else {
                        b"ZTxIdOrchardHash"
                    },
                    &[],
                )
            })
            .as_bytes(),
    );
    if v6 {
        root.extend_from_slice(
            nodes
                .ironwood_digest()
                .copied()
                .unwrap_or_else(|| h(b"ZTxIdIronwd_H_v6", &[]))
                .as_bytes(),
        );
    }
    let mut personal = *b"ZcashTxHash_\0\0\0\0";
    personal[12..].copy_from_slice(&branch.to_le_bytes());
    h(&personal, &root).as_bytes().try_into().unwrap()
}

fn verify_signatures(original: &Pczt, signed: &[u8], branch: u32) {
    let parsed = Pczt::parse(signed).unwrap();
    assert_eq!(*parsed.global().consensus_branch_id(), branch);
    assert_eq!(
        parsed.global().proprietary()["keystone:fw_version"],
        version::KEYSTONE_FW_VERSION.encode(),
    );
    let expected = reference_sighash(original, branch, None);
    let changed = reference_sighash(original, branch ^ 1, None);
    let mut count = 0;
    for action in parsed
        .orchard()
        .actions()
        .iter()
        .chain(parsed.ironwood().actions())
    {
        if let Some(sig) = action.spend().spend_auth_sig() {
            let key =
                redpallas::VerificationKey::<redpallas::SpendAuth>::try_from(*action.spend().rk())
                    .unwrap();
            let sig = redpallas::Signature::from(*sig);
            key.verify(&expected, &sig).unwrap();
            assert!(key.verify(&changed, &sig).is_err());
            count += 1;
        }
    }
    Verifier::new(parsed)
        .with_transparent::<(), _>(|bundle| {
            for (index, input) in bundle.inputs().iter().enumerate() {
                for (key, sig) in input.partial_signatures() {
                    assert_eq!(sig.last(), Some(&1));
                    let sig = Signature::from_der(&sig[..sig.len() - 1]).unwrap();
                    let key = PublicKey::from_slice(key).unwrap();
                    let expected =
                        Message::from_digest(reference_sighash(original, branch, Some(index)));
                    let changed =
                        Message::from_digest(reference_sighash(original, branch ^ 1, Some(index)));
                    let secp = Secp256k1::verification_only();
                    secp.verify_ecdsa(&expected, &sig, &key).unwrap();
                    assert!(secp.verify_ecdsa(&changed, &sig, &key).is_err());
                    count += 1;
                }
            }
            Ok(())
        })
        .unwrap();
    assert!(count > 0);
}

fn exercise_single(sample: &SamplePczt) {
    let original = Pczt::parse(&sample.bytes).unwrap();
    let baseline = parse_pczt_cypherpunk(
        &Nu6_3Network,
        &sample.bytes,
        &sample.ufvk_text,
        &sample.seed_fingerprint,
    )
    .unwrap();
    for encoding in [pczt::PcztEncoding::V1, pczt::PcztEncoding::V2] {
        let Ok(bytes) = encoding.serialize(original.clone()) else {
            continue;
        };
        for branch in branch_ids() {
            let bytes = with_branch(&bytes, branch);
            let normalized = check_pczt_cypherpunk(
                &Nu6_3Network,
                &bytes,
                &sample.ufvk_text,
                &sample.seed_fingerprint,
                0,
            )
            .unwrap();
            assert_eq!(&normalized[..8], &bytes[..8]);
            assert_eq!(
                normalized,
                check_pczt_cypherpunk(
                    &Nu6_3Network,
                    &normalized,
                    &sample.ufvk_text,
                    &sample.seed_fingerprint,
                    0,
                )
                .unwrap()
            );
            let display = parse_pczt_cypherpunk(
                &Nu6_3Network,
                &normalized,
                &sample.ufvk_text,
                &sample.seed_fingerprint,
            )
            .unwrap();
            assert_eq!(format!("{display:?}"), format!("{baseline:?}"));
            for signed in [
                sign_pczt(&normalized, &sample.seed).unwrap(),
                sign_checked_pczt(
                    &Nu6_3Network,
                    &normalized,
                    &sample.seed,
                    &sample.seed_fingerprint,
                    0,
                )
                .unwrap(),
            ] {
                assert_eq!(&signed[..8], &bytes[..8]);
                verify_signatures(&original, &signed, branch);
            }
        }
    }
}

#[test]
fn opaque_ids_single_shielded_and_mixed_formats() {
    for sample in [
        test_support::sample_legacy_transparent_orchard_pczt(),
        test_support::sample_orchard_change_pczt(),
        test_support::sample_migration_pczt(),
        test_support::sample_ironwood_pczt(),
    ] {
        exercise_single(&sample);
        let mut compact = sample;
        compact.bytes = compact_request(Pczt::parse(&compact.bytes).unwrap())
            .serialize()
            .unwrap();
        exercise_single(&compact);
    }
    // A restricted, post-NU6.3 Orchard bundle is also representable in v5.
    let mut later_v5 = test_support::sample_orchard_change_pczt();
    later_v5.bytes = with_header(
        &later_v5.bytes,
        constants::V5_TX_VERSION,
        constants::V5_VERSION_GROUP_ID,
        BranchId::Nu6_3.into(),
    );
    exercise_single(&later_v5);
}

#[test]
fn opaque_ids_cypherpunk_transparent_empty_orchard() {
    for sample in [
        pczt::legacy_test_support::legacy_transparent_sample(),
        pczt::legacy_test_support::legacy_transparent_v6_sample(),
    ] {
        let ufvk_text = derive_ufvk(&Nu6_3Network, &sample.seed, "m/32'/133'/0'").unwrap();
        exercise_single(&SamplePczt {
            bytes: sample.bytes,
            seed: sample.seed,
            seed_fingerprint: sample.seed_fingerprint,
            ufvk_text,
        });
    }
}

#[test]
fn opaque_ids_batches_compact_and_cached_signability() {
    for mut sample in [
        test_support::sample_legacy_transparent_orchard_pczt(),
        test_support::sample_orchard_change_pczt(),
        test_support::sample_migration_pczt(),
        test_support::sample_ironwood_pczt(),
    ] {
        // Batch policy excludes transparent inputs; keep the v5 Orchard fixture.
        let bytes = pczt::PcztEncoding::V2
            .serialize(Pczt::parse(&sample.bytes).unwrap())
            .unwrap();
        let ((global, _), rest) = postcard::take_from_bytes::<(
            ::pczt::common::Global,
            Option<::pczt::transparent::Bundle>,
        )>(&bytes[8..])
        .unwrap();
        sample.bytes = postcard::to_extend(
            &(global, Option::<::pczt::transparent::Bundle>::None),
            bytes[..8].to_vec(),
        )
        .unwrap();
        sample.bytes.extend_from_slice(rest);
        let original = Pczt::parse(&sample.bytes).unwrap();
        let compact = compact_request(original.clone()).serialize().unwrap();
        let cache = SpendAuthCache::new();
        for branch in branch_ids() {
            for bytes in [&sample.bytes, &compact] {
                let bytes = with_branch(bytes, branch);
                let (normalized, display, _, signability) = check_batch_pczt_with_display(
                    &Nu6_3Network,
                    &bytes,
                    &BatchCheckContext::new(&sample.ufvk_text),
                    &sample.seed_fingerprint,
                    0,
                )
                .unwrap();
                let fresh_display = parse_pczt_cypherpunk(
                    &Nu6_3Network,
                    &normalized,
                    &sample.ufvk_text,
                    &sample.seed_fingerprint,
                )
                .unwrap();
                assert_eq!(format!("{display:?}"), format!("{fresh_display:?}"));
                for signed in [
                    sign_checked_batch_pczt_with_cache(
                        &Nu6_3Network,
                        &normalized,
                        &sample.seed,
                        &sample.seed_fingerprint,
                        0,
                        &cache,
                    )
                    .unwrap(),
                    sign_checked_batch_pczt_with_cached_signability(
                        &normalized,
                        &signability,
                        &sample.seed,
                        &cache,
                    )
                    .unwrap(),
                ] {
                    verify_signatures(&original, &signed, branch);
                }
                let tampered = with_branch(&normalized, branch ^ 1);
                assert!(sign_checked_batch_pczt_with_cached_signability(
                    &tampered,
                    &signability,
                    &sample.seed,
                    &cache,
                )
                .is_err());
            }
        }
    }
}

fn compact_request(original: Pczt) -> Pczt {
    let v6 = pczt::pczt_is_v6(&original);
    Redactor::new(original)
        .redact_orchard_with(|mut r| {
            if v6 {
                r.clear_anchor();
            }
            r.redact_actions(|mut a| {
                a.clear_cv_net();
                a.clear_spend_fvk();
                a.replace_enc_ciphertext_with_decrypted_memo_plaintext(
                    orchard::note::NoteVersion::V2,
                );
            });
        })
        .redact_ironwood_with(|mut r| {
            if v6 {
                r.clear_anchor();
            }
            r.redact_actions(|mut a| {
                a.clear_cv_net();
                a.clear_spend_fvk();
                a.replace_enc_ciphertext_with_decrypted_memo_plaintext(
                    orchard::note::NoteVersion::V3,
                );
            });
        })
        .finish()
}

fn compose(
    sample: &SamplePczt,
    ironwood_source: Option<&SamplePczt>,
    sapling: Option<sapling::pczt::Bundle>,
) -> Pczt {
    let original = Pczt::parse(&sample.bytes).unwrap();
    let bytes = pczt::PcztEncoding::V2.serialize(original.clone()).unwrap();
    let (mut prefix, bundles) = postcard::take_from_bytes::<WirePrefix>(&bytes[8..]).unwrap();
    assert!(original.ironwood().actions().is_empty());
    assert_eq!(bundles.last(), Some(&0)); // Absent Ironwood slot.
    let orchard_bytes = &bundles[..bundles.len() - 1];
    let sapling_pczt = Creator::build_from_parts(PcztParts {
        params: Nu6_3Network,
        version: if pczt::pczt_is_v6(&original) {
            TxVersion::V6
        } else {
            TxVersion::V5
        },
        consensus_branch_id: BranchId::try_from(*original.global().consensus_branch_id()).unwrap(),
        lock_time: determine_lock_time(original.global(), original.transparent().inputs()).unwrap(),
        expiry_height: (*original.global().expiry_height()).into(),
        transparent: None,
        sapling,
        orchard: None,
        ironwood: None,
    })
    .unwrap();
    let sapling_bytes = pczt::PcztEncoding::V2.serialize(sapling_pczt).unwrap();
    let (sapling_prefix, _) = postcard::take_from_bytes::<WirePrefix>(&sapling_bytes[8..]).unwrap();
    prefix.sapling = sapling_prefix.sapling;
    let mut combined = postcard::to_extend(&prefix, bytes[..8].to_vec()).unwrap();
    combined.extend_from_slice(orchard_bytes);
    if let Some(source) = ironwood_source {
        let source = Pczt::parse(&source.bytes).unwrap();
        assert!(source.orchard().actions().is_empty());
        let source = pczt::PcztEncoding::V2.serialize(source).unwrap();
        let (_, bundles) = postcard::take_from_bytes::<WirePrefix>(&source[8..]).unwrap();
        assert_eq!(bundles[0], 0); // Absent Orchard slot.
        combined.extend_from_slice(&bundles[1..]);
    } else {
        combined.push(0);
    }
    Pczt::parse(&combined).unwrap()
}

#[derive(Serialize, Deserialize)]
struct WirePrefix {
    global: ::pczt::common::Global,
    transparent: Option<::pczt::transparent::Bundle>,
    sapling: Option<::pczt::sapling::Bundle>,
}

fn sapling_bundle(with_spend: bool) -> sapling::pczt::Bundle {
    let key = sapling::zip32::ExtendedSpendingKey::master(&[8; 32]).unwrap();
    let fvk = sapling::keys::FullViewingKey::from_expanded_spending_key(key.expsk());
    let recipient = key.default_address().1;
    let note = recipient.create_note(
        sapling::value::NoteValue::from_raw(10_000),
        sapling::Rseed::AfterZip212([3; 32]),
    );
    let mut tree =
        ShardTree::<_, 32, 16>::new(MemoryShardStore::<sapling::Node, u32>::empty(), 100);
    let leaf = sapling::Node::from_cmu(&note.cmu());
    tree.append(leaf, Retention::Marked).unwrap();
    tree.checkpoint(0).unwrap();
    let path = tree
        .witness_at_checkpoint_depth(0.into(), 0)
        .unwrap()
        .unwrap();
    let anchor = sapling::Anchor::from(path.root(leaf));
    let mut builder = sapling::builder::Builder::new(
        sapling::note_encryption::Zip212Enforcement::On,
        sapling::builder::BundleType::DEFAULT,
        anchor,
    );
    if with_spend {
        builder.add_spend(fvk, note, path).unwrap();
    }
    builder
        .add_output(
            None,
            recipient,
            sapling::value::NoteValue::from_raw(5_000),
            [0; 512],
        )
        .unwrap();
    builder.build_for_pczt(crate::rng::DeviceRng).unwrap().0
}

#[test]
fn opaque_ids_sapling_shapes_and_both_pool_spends() {
    for with_spend in [false, true] {
        let mut sample = test_support::sample_legacy_transparent_orchard_pczt();
        sample.bytes = compose(&sample, None, Some(sapling_bundle(with_spend)))
            .serialize()
            .unwrap();
        exercise_single(&sample);
        for branch in branch_ids() {
            assert!(check_batch_pczt_cypherpunk(
                &Nu6_3Network,
                &with_branch(&sample.bytes, branch),
                &sample.ufvk_text,
                &sample.seed_fingerprint,
                0,
            )
            .is_err());
        }
    }
    let mut sample = test_support::sample_orchard_change_pczt();
    sample.bytes = compose(&sample, None, Some(sapling_bundle(false)))
        .serialize()
        .unwrap();
    exercise_single(&sample);
    let ironwood = test_support::sample_ironwood_pczt();
    let mut mixed = test_support::sample_orchard_change_pczt();
    mixed.bytes = compose(&mixed, Some(&ironwood), None).serialize().unwrap();
    exercise_single(&mixed);
    for branch in branch_ids() {
        let normalized = check_batch_pczt_cypherpunk(
            &Nu6_3Network,
            &with_branch(&mixed.bytes, branch),
            &mixed.ufvk_text,
            &mixed.seed_fingerprint,
            0,
        )
        .unwrap();
        let signed = sign_checked_batch_pczt(
            &Nu6_3Network,
            &normalized,
            &mixed.seed,
            &mixed.seed_fingerprint,
            0,
        )
        .unwrap();
        let parsed = Pczt::parse(&signed).unwrap();
        assert!(parsed
            .orchard()
            .actions()
            .iter()
            .any(|a| a.spend().spend_auth_sig().is_some()));
        assert!(parsed
            .ironwood()
            .actions()
            .iter()
            .any(|a| a.spend().spend_auth_sig().is_some()));
        verify_signatures(&Pczt::parse(&mixed.bytes).unwrap(), &signed, branch);
    }
}

#[test]
fn opaque_ids_do_not_bypass_format_bundle_or_account_checks() {
    for sample in [
        test_support::sample_orchard_change_pczt(),
        test_support::sample_ironwood_pczt(),
    ] {
        for branch in branch_ids() {
            let bytes = with_branch(&sample.bytes, branch);
            assert!(check_pczt_cypherpunk(
                &Nu6_3Network,
                &bytes,
                &sample.ufvk_text,
                &sample.seed_fingerprint,
                1,
            )
            .is_err());
            assert!(sign_checked_pczt(
                &Nu6_3Network,
                &bytes,
                &sample.seed,
                &sample.seed_fingerprint,
                1,
            )
            .is_err());
            let invalid_format = with_header(&bytes, 7, constants::V6_VERSION_GROUP_ID, branch);
            assert!(parse_pczt_cypherpunk(
                &Nu6_3Network,
                &invalid_format,
                &sample.ufvk_text,
                &sample.seed_fingerprint,
            )
            .is_err());
            assert!(sign_pczt(&invalid_format, &sample.seed).is_err());
            let parsed = Pczt::parse(&bytes).unwrap();
            let first = parsed
                .orchard()
                .actions()
                .iter()
                .chain(parsed.ironwood().actions())
                .next()
                .unwrap();
            let original = first.cv_net().unwrap();
            let mut invalid_bundle = bytes.clone();
            let positions: Vec<_> = bytes
                .windows(32)
                .enumerate()
                .filter_map(|(i, b)| (b == original).then_some(i))
                .collect();
            assert_eq!(positions.len(), 1);
            invalid_bundle[positions[0]..positions[0] + 32].fill(0xff);
            for malformed in [&invalid_format, &invalid_bundle] {
                assert!(check_pczt_cypherpunk(
                    &Nu6_3Network,
                    malformed,
                    &sample.ufvk_text,
                    &sample.seed_fingerprint,
                    0,
                )
                .is_err());
                assert!(check_batch_pczt_with_display(
                    &Nu6_3Network,
                    malformed,
                    &BatchCheckContext::new(&sample.ufvk_text),
                    &sample.seed_fingerprint,
                    0,
                )
                .is_err());
            }
        }
    }
    let foreign = test_support::sample_orchard_foreign_change_pczt();
    for branch in branch_ids() {
        assert!(check_pczt_cypherpunk(
            &Nu6_3Network,
            &with_branch(&foreign.bytes, branch),
            &foreign.ufvk_text,
            &foreign.seed_fingerprint,
            0,
        )
        .is_err());
    }
}

#[test]
fn opaque_ids_reference_vectors() {
    let sample = test_support::sample_legacy_transparent_orchard_pczt();
    let original = Pczt::parse(&sample.bytes).unwrap();
    // Fixed v1 fixture; independently assembled from upstream ZIP 244 pool nodes.
    for (branch, shielded, transparent) in [
        (
            UNKNOWN_IDS[0],
            "b6c1ba5a520309379dbaa85cbbc7f4f4a7bf2b0230e8e05d0419e01166109451",
            "62bbabc243baf752e7b06dccb3f8ebfb93a841f26e3d140b2e34884cb47e4263",
        ),
        (
            UNKNOWN_IDS[1],
            "0e3468475fd2d2336588cde902d23306ac0abf45747003aa9b935f2b6929d542",
            "047d51420a730a3e1a86832d048caefa7dead74f07e7162c7c750683d3dc91bd",
        ),
    ] {
        assert_eq!(
            hex::encode(reference_sighash(&original, branch, None)),
            shielded
        );
        assert_eq!(
            hex::encode(reference_sighash(&original, branch, Some(0))),
            transparent
        );
        let pczt = Pczt::parse(&with_branch(&sample.bytes, branch)).unwrap();
        let lock_time = determine_lock_time(pczt.global(), pczt.transparent().inputs()).unwrap();
        assert_eq!(
            hex::encode(
                zcash_vendor::pczt_ext::shielded_sig_commitment(&pczt, lock_time, None,).as_bytes()
            ),
            shielded
        );
        Verifier::new(pczt.clone())
            .with_transparent::<(), _>(|b| {
                b.inputs()[0]
                    .with_signable_input(0, |input| {
                        assert_eq!(
                            hex::encode(
                                zcash_vendor::pczt_ext::shielded_sig_commitment(
                                    &pczt,
                                    lock_time,
                                    Some(input),
                                )
                                .as_bytes()
                            ),
                            transparent
                        );
                    })
                    .unwrap();
                Ok(())
            })
            .unwrap();
    }
}
