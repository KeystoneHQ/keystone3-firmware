## Keystone Zcash UR Registries

This protocol is based on the [Uniform Resources](https://github.com/BlockchainCommons/Research/blob/master/papers/bcr-2020-005-ur.md). It describes the data schemas (UR Registries) used in Zcash integrations.

### Introduction

Keystone's QR workflow involves two main steps: linking the wallet and signing data, broken down into three sub-steps:

1. **Wallet Linking:** Keystone generates a QR code with public key info for the Watch-Only wallet to scan and import.
2. **Transaction Creation:** The Watch-Only wallet creates a transaction and generates a QR code for Keystone to scan, parse, and display.
3. **Signing Authorization:** Keystone signs the transaction, displays the result as a QR code for the Watch-Only wallet to scan and broadcast.

The following UR registries support these steps and use the Partially Created Zcash Transaction structure.

### Zcash Accounts

#### Unified Full Viewing Key (UFVK)

UFVK is a standard account expression format in Zcash as per [ZIP-316](https://zips.z.cash/zip-0316). It consists of:

1. Transparent
2. Sprout
3. Sapling
4. Orchard

This protocol focuses on the Transparent, Orchard, and Ironwood components.

#### CDDL for Zcash Accounts

The specification uses CDDL;

```cddl
zcash-accounts = {
    seed-fingerprint: bytes.32, ; the seed fingerprint specified by ZIP-32 to identify the wallet
    accounts: [+ zcash-ufvk],
    ? device-version: text, ; key 3, the firmware version
    ? bonsai-keys: [+ bytes], ; key 4, one Bonsai ZBKR key reply per account, in account order
}

zcash-ufvk = {
    ufvk: text, ; the standard UFVK expression, it may includes transparent, orchard and sapling FVK or not;
    index: uint32, ; the account index
    ? name: text,
}

```

`zcash-ufvk` describes the UFVK of a Zcash account. Each seed has multiple accounts with different indexes. For index 0, `zcash-ufvk` should contain a BIP32 extended public key with path `M/44'/133'/0'` (transparent) and an Orchard FVK with path `M_orchard/32'/133'/0'` (Orchard).

Decoders before ur-registry `sdk-0.2.6` (Keystone SDK 0.9.0) skip only one unknown key at the end of the map, so they reject an export with both `device-version` and `bonsai-keys`. For a seed with 256 bits of entropy, the Zodl and Vizor exports carry `bonsai-keys` with the Mainnet key of receiver 0, so a wallet needs no key request before it shows a Quantum-Safe address. The device derives that key when the wallet is set up, or at the first unlock of an older wallet, and keeps it with the account's public keys. The Testnet export carries the Testnet key instead, which the device derives when Testnet is turned on. A passphrase wallet's export leaves it out on both networks.

#### CDDL for Zcash PCZT

```cddl
zcash-pczt {
    data: bytes, ; Zcash PCZT, signatures inserted after signing.
}
```

### Zcash Batch Signing

`zcash-sign-batch` wraps multiple PCZTs into one Keystone approval.
The outer UR registry envelope carries a request id for response correlation and
an opaque `data` field containing the PCZT-owned batch request. The matching
compact response uses `zcash-batch-sig-result`, echoes the request id, and
carries the PCZT-owned response in its own opaque `data` field. It also reports
the signing firmware version once for the entire response.

Batch version 1 is supported by cypherpunk firmware and currently accepts up to
40 PCZTs. The encoded batch data and request id together, and the canonical PCZT
payloads after decoding, must each fit within 512 KiB. The operation is atomic.
If any PCZT is invalid or cannot be signed, Keystone returns an error instead of
a partial result. PCZT entries with identical canonical encodings are rejected.
Every spend must be fully Keystone-owned and use a supported shielded pool,
currently Orchard or Ironwood. Transparent inputs and Sapling spends or outputs
are rejected.

#### Outer UR/CBOR envelopes

Both registry types use definite-length CBOR maps. Firmware requires
`request-id` to be non-empty. Key `1` follows `zcash-pczt` by carrying opaque
transaction data, and key `2` follows `zcash-sign-result` by carrying the
request id. The result's required key `3` is the raw three-byte firmware build
version `[major, minor, build]` that produced the signatures. It comes from the
same compile-time version constants used by firmware updates; UI-only display
offsets are not applied to the wire value.

```cddl
zcash-sign-batch = {
    1: bytes, ; BatchSignRequest::serialize output
    2: bytes, ; request-id
}

zcash-batch-sig-result = {
    1: bytes, ; BatchSignResponse::serialize output
    2: bytes, ; echoed request-id
    3: bytes, ; raw firmware build version [major, minor, build]
}
```

#### PCZT batch request

The request `data` encoding is
`"PCZB" || batch_version_le || pczt_version_le || postcard_body`. Its Postcard
body contains the PCZTs in request order. Both version fields are four-byte
little-endian integers. Current encoders emit batch version 1 and PCZT version
2. The shared PCZT version applies to every headerless PCZT wire value in the
body.

```rust
struct BatchSignRequestBody {
    pczts: Vec<PcztV2Wire>,
}
```

The exact PCZT wire value is owned by the pinned
[`pczt::roles::signer::batch`](https://github.com/zcash/librustzcash/blob/878db2074ae8ac2682d3e6c61c00f7018b6adc0c/pczt/src/roles/signer/batch.rs)
implementation. There are no request or message ids in the inner payload. PCZT
entries are correlated by position and must be unique within the request.

#### PCZT batch signature response

The response `data` encoding is `"PCZS" || batch_version_le || postcard_body`.
Entry `i` contains the signatures produced for PCZT `i` in the request.

```rust
struct BatchSignResponseBody {
    signatures: Vec<Vec<SpendAuthSignature>>,
}

struct SpendAuthSignature {
    value_pool: ValuePool,
    action_index: u32,
    signature: [u8; 64],
}

enum ValuePool {
    Orchard,
    Ironwood,
}
```

Postcard encodes integer fields inside each body as varints; `ValuePool` uses
the enum indexes Orchard = 0 and Ironwood = 1. Response entry `i` contains the
signatures for request PCZT `i`. Each signature selects an action by value pool
and action index, so the client can apply it to the corresponding unsigned PCZT
without transporting another full PCZT. The outer response echoes the request
id so the application can correlate it with the outstanding batch.

### Bonsai Receiver Keys

A cypherpunk build gives a wallet the public keys of its Bonsai post-quantum transparent
receivers, derived under ZIP 333.
The request and reply travel as the `data` of a `zcash-pczt`, so they use the Zcash scan
and review screens. A magic prefix tells them apart from a PCZT, and its last byte is the
format version. Bonsai requests come by QR only, and the device refuses one over USB. As
ZIP 333 requires, it also refuses them for a seed with under 256 bits of entropy, checking
again before it derives any key. So a 24-word mnemonic or 33-word Shamir shares get Bonsai
keys, and a 12- or 18-word mnemonic gets only the Zcash account.

The request `data` is `"ZBKQ" || 0x01 || postcard_body`, and the reply `data` is
`"ZBKR" || 0x01 || postcard_body`.

```rust
struct KeyRequest {
    seed_fingerprint: [u8; 32], // ZIP 32 seed fingerprint the wallet expects
    network: Network,
    account: u32,
    start: u32, // first receiver index
    count: u32, // 1 to 10 receivers
}

struct KeyReply {
    seed_fingerprint: [u8; 32],
    network: Network,
    account: u32,
    start: u32,
    public_keys: Vec<Vec<u8>>, // one 40-byte Bonsai public key per receiver, in order
}

enum Network {
    Main,
    Test,
}
```

Postcard encodes the integers as varints and `Network` by its index, Main = 0 and
Test = 1. Testnet and Regtest share keys, and the device refuses any other network. Before
the seed is unlocked, the device checks the fingerprint, the account and the range, and
shows the network and the receivers it will share. It then derives each key with ZIP 32
registered key derivation, context `Zcash PQ transparent keys` and ZIP number 333, at
`coin_type' / account' / 0' / index'`, with the last element tagged `[1, 0]`.

### V7 payments

A cypherpunk build signs ZIP 248 v7 payments by QR only. A payment can
combine legacy transparent P2PKH and Bonsai inputs with Orchard and Ironwood actions.
Either transparent key list can be empty. Even a fully shielded payment uses the same
`zcash-pczt` request data, `"ZBRQ" || 0x01 || postcard_body`. The reply data is the signed
ZIP 374 PCZT v3, with Orchard and Ironwood actions in the ZIP 374 encoding. Both ZIPs are
drafts.

```rust
struct Request {
    envelope: Vec<u8>, // the ZIP 374 PCZT v3 to sign
    network: Network,  // the PCZT names only a coin type, which Testnet and Regtest share
    seed_fingerprint: [u8; 32],
    account: u32,
    legacy_keys: Vec<LegacyKey>, // one per legacy transparent input, in order
    pq_keys: Vec<u32>,           // the receiver index of each PQ input, in order
}

struct LegacyKey {
    internal: bool, // signs with m/44'/coin_type'/account'/internal/index
    index: u32,
}
```

The wallet must finalize the inputs and outputs before sending the PCZT. Sign dummy
spends and remove dummy spending keys. Keep the data needed to check each action's net
value commitment and output note, even for zero values. Include the spend note, full
viewing key and randomizer for each funded or unsigned spend, including any zero spend
the account must authorize for Orchard change. Any ZIP 32 spend hint for that account
must match the fingerprint and `m/32'/coin_type'/account'`.

Before unlock the device checks the network, fingerprint, account, v7 transaction rules,
fee, pool balances, commitments, recipient addresses and existing shielded signatures.
It checks that funded notes decrypt to the disclosed outputs. A fabricated zero output
need not decrypt. It refuses Sapling bundles, ZIP 233 value removal, leftover dummy
keys, finalized legacy inputs, invalid PQ signatures or final scripts, and unfinished PQ
inputs that require more than a single Bonsai key. The signed reply must fit 64 KiB,
including 64 bytes for each missing shielded signature.

The screen shows the network, fee and total of all outputs except change, including
other payments back to the wallet. It groups spends and outputs by pool.
Shielded outputs show the checked user address or a unified address for the receiver,
and any recovered memo. The device refuses a memo unless it's text of printable ASCII
and line feeds, since the review fonts can't draw other characters. Zero outputs without
a memo or user address are hidden. The device doesn't infer change from wallet labels.
It checks each shielded output's receiver against the account's stored viewing key, and
shows one to an internal address as change and one to any of its addresses as the
user's own. It tags a PQ output "Mine" when it pays the same Bonsai receiver as a PQ
input that waits for the device's signature, since signing checks that input's key
against the seed. When that input is at external key 0, where ZIP 333's initial
restrictions send PQ change, the output is tagged change instead, keeps its address and
stays out of the total. Offline review doesn't verify proofs or chain
membership.

After unlock the device matches the shielded viewing key and each waiting PQ key to
the seed and account. It signs each missing Orchard and Ironwood spend authorization
over its pool and action digest, each legacy input with its BIP 44 key and each waiting
PQ input with its Bonsai key. A retry preserves existing shielded and PQ signatures
and PQ final scripts. Legacy signatures are deterministic.
