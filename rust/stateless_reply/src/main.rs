//! Checks what a device sent back after signing a stateless ZIP 48 spend.
//!
//! The integration test under `tests/stateless-signing` drives the simulator through the
//! flow and collects the UR fragments from its screen, which establishes that the device
//! answered -- not that it answered correctly. This reads that reply and establishes the
//! rest: that it is the spend the device was shown, under the policy that spend named,
//! carrying one signature, made with the key the device's own seed derives at the path
//! the input spends from.
//!
//! It is deliberately built from the firmware's own crates. A signature checked by the
//! same code that produced it would prove nothing, but these are the parts a coordinator
//! would use, and having them here means the check needs nothing outside this repository.
//!
//! ```text
//! stateless_reply <shown.ur> <reply.ur> <seed-hex>
//! ```
//!
//! Both files hold one UR fragment per line, as the simulator reads and writes them.

use std::{env, fs, process::ExitCode};

use app_zcash::multi_sig::{zip48_fields, MultiSigWallet};
use ur_parse_lib::keystone_ur_decoder::{probe_decode, MultiURParseResult, URParseResult};
use ur_registry::zcash::zcash_pczt::ZcashPczt;
use zcash_vendor::{
    pczt::{roles::combiner::Combiner, Pczt},
    transparent,
    zcash_keys::keys::transparent::NonHardenedChildIndex,
    zcash_protocol::consensus::MAIN_NETWORK,
    zip32,
};

/// Reassembles the PCZT a file of UR fragments carries.
///
/// The fragments are a fountain code, so there is no telling in advance which ones are
/// needed; feed them in until the decoder says it has enough.
fn decode_pczt(path: &str) -> Result<Pczt, String> {
    let body = fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let mut fragments = body
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| line.to_lowercase());

    let first = fragments.next().ok_or_else(|| format!("{path} is empty"))?;
    let probe: URParseResult<ZcashPczt> =
        probe_decode(first).map_err(|e| format!("{path}: {e:?}"))?;

    let data = if probe.is_multi_part {
        let mut decoder = probe
            .decoder
            .ok_or_else(|| format!("{path}: multi-part with no decoder"))?;
        loop {
            let fragment = fragments
                .next()
                .ok_or_else(|| format!("{path}: ran out of fragments before decoding"))?;
            let part: MultiURParseResult<ZcashPczt> = decoder
                .parse_ur(fragment)
                .map_err(|e| format!("{path}: {e:?}"))?;
            if part.is_complete {
                break part
                    .data
                    .ok_or_else(|| format!("{path}: complete but empty"))?;
            }
        }
    } else {
        probe
            .data
            .ok_or_else(|| format!("{path}: single part but empty"))?
    };

    Pczt::parse(&data.get_data()).map_err(|e| format!("{path}: not a PCZT: {e:?}"))
}

/// The key `wallet` expects to sign at `(scope, index)` for the holder of `seed`.
fn device_pubkey(
    wallet: &MultiSigWallet,
    seed: &[u8],
    scope: zip32::Scope,
    index: u32,
) -> Result<[u8; 33], String> {
    let index = NonHardenedChildIndex::from_index(index)
        .ok_or_else(|| format!("address index {index} is hardened"))?;
    let account = wallet
        .fvk()
        .derive_matching_account_priv_key(seed)
        .map_err(|e| format!("deriving from the seed: {e:?}"))?
        .ok_or_else(|| "the seed derives none of the wallet's participant keys".to_string())?;
    // The released `zcash_transparent` has no public-key form of this derivation, so
    // take the signing key the device would use and ask for its public half -- which is
    // the same key, and is what a signature is checked against anyway.
    let signing_key = account.derive_signing_key(scope, index);
    Ok(signing_key.public_key().serialize())
}

fn check(shown: &str, reply: &str, seed: &[u8]) -> Result<String, String> {
    // The device redacts what it sends back, so its reply does not stand alone: a
    // coordinator combines it with the copy it still holds, and so do we.
    let combined = Combiner::new(vec![decode_pczt(shown)?, decode_pczt(reply)?])
        .combine()
        .map_err(|e| format!("the reply does not combine with the spend shown: {e:?}"))?;

    // Signing must have disturbed neither the descriptor nor the paths, or the signature
    // is over something other than what was reviewed.
    let wallet = zip48_fields::embedded_wallet(&MAIN_NETWORK, &combined)
        .map_err(|e| format!("reading the policy back: {e:?}"))?
        .ok_or_else(|| "the combined PCZT carries no ZIP 48 descriptor".to_string())?;

    let bundle = combined.transparent();
    let input = bundle
        .inputs()
        .first()
        .ok_or_else(|| "the spend has no transparent input".to_string())?;
    let path = input
        .proprietary()
        .get(zip48_fields::PROPRIETARY_PATH)
        .ok_or_else(|| "the input carries no zip48:path".to_string())?;
    let path = zip48_fields::Zip48Path::from_bytes(path).map_err(|e| format!("{e:?}"))?;

    let expected = device_pubkey(&wallet, seed, path.scope(), path.index())?;

    // Through the verifier, so the inputs are the parsed transparent type: the
    // serialization one keeps its signatures to itself.
    let mut signatures = Vec::new();
    zcash_vendor::pczt::roles::verifier::Verifier::new(combined.clone())
        .map_err(|e| format!("the combined PCZT does not validate: {e:?}"))?
        .with_transparent(|bundle| {
            signatures = bundle
                .inputs()
                .first()
                .map(|input| input.partial_signatures().keys().copied().collect())
                .unwrap_or_default();
            Ok::<_, zcash_vendor::pczt::roles::verifier::TransparentError<core::convert::Infallible>>(
                (),
            )
        })
        .map_err(|e| format!("parsing the transparent bundle: {e:?}"))?;

    if signatures.len() != 1 {
        return Err(format!(
            "expected exactly the device's signature, found {}",
            signatures.len(),
        ));
    }
    if signatures[0] != expected {
        return Err(format!(
            "signed under {}, but this device's key at {:?}/{} is {}",
            hex::encode(signatures[0]),
            path.scope(),
            path.index(),
            hex::encode(expected),
        ));
    }

    Ok(format!(
        "{}-of-{} at {:?}/{}, signed by {}",
        wallet.threshold(),
        wallet.total(),
        path.scope(),
        path.index(),
        hex::encode(expected),
    ))
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    let [_, shown, reply, seed] = args.as_slice() else {
        eprintln!("usage: stateless_reply <shown.ur> <reply.ur> <seed-hex>");
        return ExitCode::FAILURE;
    };

    let seed = match hex::decode(seed) {
        Ok(seed) => seed,
        Err(e) => {
            eprintln!("the seed is not hex: {e}");
            return ExitCode::FAILURE;
        }
    };

    match check(shown, reply, &seed) {
        Ok(summary) => {
            println!("the device's reply checks out: {summary}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("the device's reply is wrong: {e}");
            ExitCode::FAILURE
        }
    }
}
