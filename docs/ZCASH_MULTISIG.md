# Testing Zcash multi-sig in the simulator

This walks through a complete transparent (P2SH) multi-sig spend on testnet with the
cypherpunk simulator: build a wallet with two participants, import it, check the address
the device derives against the coordinator’s, then sign a spend with both and broadcast it.

`zd` below is [`zcash-devtool`] built with `--features pczt-qr`; it can also be
`cargo run --release --features pczt-qr --` from that repo.

[`zcash-devtool`]: https://github.com/zcash/zcash-devtool

## 1. Build and run the simulator

```bash
python3 build.py -t cypherpunk -o simulator && ./build/simulator
```

That needs SDL2, `cbindgen` and the pinned toolchain — and, on macOS, a self-signed
Keychain **Code Signing** certificate named exactly `keystone simulator`.

The review screens read their layouts from `ui_simulator/assets/page_*.json`, which the
repository does not contain; without `page_zcash.json` a transaction review is blank. Its
content is the `REMAPVIEW_ZCASH` string in
`src/ui/gui_analyze/multi/cypherpunk/gui_cypherpunk_analyze.h`, unescaped.

Create or import a wallet with a 24-word phrase (or a 33-word Shamir share — Zcash needs
at least 256 bits of entropy), then switch to testnet under **Receive → ⋯ → Network**. The
status bar shows a testnet badge.

### Scanning QR codes

- **macOS** — the simulator reads QR codes off the first display, which needs Screen
  Recording permission. macOS asks on behalf of the terminal that launched the simulator,
  so allow that terminal and restart it. Show codes as black-on-white images; a QR drawn in
  a terminal is often inverted or low-contrast, and does not scan.
- **Linux/Windows** — comment out `#define GET_QR_DATA_FROM_SCREEN` in
  `ui_simulator/simulator_model.c`, then put the UR string in
  `ui_simulator/assets/qrcode_data.txt` (one fragment per line, no blank lines).

Press **Scan** on the home page to read one.

## 2. Build a 2-of-2 wallet

Each participant derives a [ZIP 48] account key at
`m/48'/<coin_type>'/<account>'/133000'` and publishes it as a [BIP 388] `KEY_INFO`
expression. One of them must be the device’s own seed: the import refuses a wallet it holds
no key for, since it could never sign for one.

```bash
alias zz="zd zip48 --wallet-dir zip48-wallet"
zz init --identity zip48-wallet/key.txt --new --network test
zz derive-account --identity zip48-wallet/key.txt > zip48-wallet/key-A.txt
```

The device gives its own expression under **Receive → ⋯ → Multi-Signature**, as a
`ur:bytes` QR code and as text, after asking for your password. On testnet it starts
`[<fingerprint>/48'/1'/0'/133000']tpub`. Save it as `zip48-wallet/key-B.txt`.

The device imports the [BIP 389] multipath descriptor built from the participants’
expressions, with an optional [BIP 380] checksum:

```bash
cat zip48-wallet/key-A.txt zip48-wallet/key-B.txt > zip48-wallet/kiv.txt
echo "sh(sortedmulti(2,$(cat zip48-wallet/key-A.txt)/<0;1>/*,$(cat zip48-wallet/key-B.txt)/<0;1>/*))"
```

That descriptor *is* the wallet as far as the device is concerned: it carries the threshold
and every participant’s key, derivation and network.

[ZIP 48]: https://zips.z.cash/zip-0048
[BIP 380]: https://github.com/bitcoin/bips/blob/master/bip-0380.mediawiki#checksum
[BIP 388]: https://github.com/bitcoin/bips/blob/master/bip-0388.mediawiki
[BIP 389]: https://github.com/bitcoin/bips/blob/master/bip-0389.mediawiki

## 3. Import it and check the address

Encode the descriptor text as a `ur:bytes` QR code (a CBOR byte string under the `bytes` UR
type) and scan it. The device shows the wallet’s policy and its **first receive address**,
asks for your password — it needs the seed to tell whether the wallet is one of yours — and
stores it.

That address must match the coordinator’s:

```bash
zz derive-address --key-info zip48-wallet/kiv.txt --required 2 --address-index 0
```

If they differ, stop: the device and the coordinator disagree about the wallet, and any
spend built against it would be unsignable. The same command prints the address’s
`script_pubkey` and redeem script, which the spend needs.

## 4. Fund it and build a spend

Send testnet ZEC to the address; a testnet faucet that pays transparent addresses will do.
Then build a PCZT spending that coin. `create-manual` takes the input directly, and has no
change output, so it pays the whole input less the fee to `--address`:

```bash
zd pczt --wallet-dir zip48-wallet create-manual --network test \
  --coins '[{"txid":"<txid>","out_index":0,"value":<zatoshis>,
            "script_pubkey":"<script_pubkey>","redeem_script":"<redeem script>"}]' \
  --address <recipient> --output unsigned.pczt
zd pczt --wallet-dir zip48-wallet update-with-derivation --identity zip48-wallet/key.txt \
  transparent "m/48'/1'/0'/133000'/0/0" unsigned.pczt --output derived.pczt
zd pczt --wallet-dir zip48-wallet sign --identity zip48-wallet/key.txt \
  derived.pczt --output signed-A.pczt
```

For the input it spends, the device requires the **redeem script** and a ZIP 48
**derivation** for the address — from any participant, since they all share the path. A
P2SH scriptPubKey commits only to a hash of the redeem script, so the device checks that
the imported wallet reproduces both the address and the script before treating the input
as its own.

Render `signed-A.pczt` as a `ur:zcash-pczt` QR code: `zd pczt to-qr` does, in the terminal.

## 5. Approve and sign

Scan the PCZT. The review screen should show:

- the input marked as **yours**;
- outputs as payments, including one paying back to the wallet — it is marked as **change**
  only when it carries its own ZIP 48 derivation and redeem script, which `create-manual`
  does not add;
- the wallet’s policy, how many signatures the PCZT already carries, and the wallet’s
  first receive address — e.g. `2-of-2  1/2` above `t2QnWScQ…`. The count is what
  arrived, before this device signs. The address is there to be compared against the one
  the group published: it is the only thing on the screen that says *which* wallet is
  being spent from without taking the transaction’s word for it. A wallet whose name
  differs from its policy shows the name too.

Approve and enter your password. The device shows the signed PCZT as an animated QR code;
`zd pczt from-qr` reads it with a camera. Recording the screen and decoding its frames
works as well.

## 6. Combine and broadcast

The device leaves the redeem script and derivations out of what it returns, so combine its
PCZT with your own rather than using it on its own:

```bash
zd pczt combine --input signed-A.pczt --input signed-device.pczt --output combined.pczt
zd pczt --wallet-dir zip48-wallet inspect combined.pczt
zd pczt --wallet-dir zip48-wallet send-without-storing combined.pczt
```

`inspect` should report **2** signatures on the input. `send-without-storing` is the send
for a PCZT from `create-manual`, whose coins the devtool wallet does not track.

## Signing without importing the wallet

A PCZT can carry the wallet itself, in two proprietary fields: `zip48:descriptor`
globally, and `zip48:path` on each transparent input and each change output. A device that
holds only its seed can then check the spend, so there is nothing to import and nothing
stored afterwards. The flow above still works unchanged; this is an alternative to step 3,
not a replacement for it.

Neither field is taken on trust. The device re-derives each script from the descriptor at
the path the PCZT claims and compares it against what is being spent, so a path pointing
somewhere else fails rather than relabelling the transaction. What makes that worth
anything is the [ZIP 244] signature digest, which commits to every input’s scriptPubKey:
the coins being spent pin the policy, and a descriptor that does not derive them cannot be
the one the signature authorises.

[ZIP 244]: https://zips.z.cash/zip-0244

### Prerequisite: the crates

This repository patches its `zcash` crates in `rust/Cargo.toml` to a revision of
`zcash/librustzcash`, because the ZIP 48 support is upstream but unreleased. The fields
themselves it still reads against a copy of the encoding in `multi_sig::zip48_fields`.

The coordinator writes the fields: `attach-zip48` uses `pczt::zip48`, unreleased for the
same reason, so `zcash-devtool` patches its own `zcash` crates to a revision carrying it.
Both sides take that from the canonical repository over HTTPS, so building either one
needs no access to a private fork.

That the two encodings agree is checked rather than assumed, but the check is only as
fresh as the vector, and the two directions are not symmetric. `attach-zip48` emits the
PCZT that `multi_sig::zip48_fields`'s tests read, and those tests assert that the
descriptor this repository parses out of it re-encodes to the byte-identical string
`zcash-devtool` wrote. A change to *this* copy therefore fails here immediately. A change
to `pczt::zip48` does not: the stale bytes keep passing until somebody refreshes them, so
refreshing is a step in changing that module rather than a tidy-up afterwards.

To refresh, from a `zcash-devtool` checkout on the branch carrying the fields:

```bash
cargo test commands::pczt::attach_zip48::tests::print_shared_vector -- --ignored --nocapture
```

It prints `BARE` and `ATTACHED`; those go over `BARE_PCZT` and `STATELESS_PCZT`. The whole
chain for an encoding change is the librustzcash commit, then `zcash-devtool`'s pinned
`rev`, then the regenerated vector, then these constants – in that order, with nothing
automated to catch a step left out.

### What changes

Build the wallet as in step 2: the key information vector is what names the participants,
and `attach-zip48` reads the same `zip48-wallet/kiv.txt` the descriptor was built from.

Then **skip step 3 entirely** – no descriptor is scanned and nothing is imported. Build
the spend as in step 4, inserting one command between `update-with-derivation` and `sign`:

```bash
zd pczt --wallet-dir zip48-wallet attach-zip48 \
  --key-info zip48-wallet/kiv.txt --required 2 \
  derived.pczt --output stateless.pczt
zd pczt --wallet-dir zip48-wallet sign --identity zip48-wallet/key.txt \
  stateless.pczt --output signed-A.pczt
```

Attaching before signing keeps the question of whether it disturbs a signature from
arising. It should not – proprietary fields are PCZT metadata and no part of the
transaction, so the signature digest does not cover them – but that has not been checked,
and nothing needs it to be.

A PCZT names the scripts it spends and pays, not where in the account they came from, so
the paths are recovered by deriving each address and comparing. `--gap-limit` bounds that
search and defaults to 20 on each branch; raise it for an account that has run further
ahead. An input matching nothing in range is refused rather than attached, and an output
is given a path only when it matches on the internal branch – one paying the wallet’s own
*receive* address is a payment, since the funds leave this spend’s change and have to be
rediscovered by syncing.

`update-with-derivation` is still wanted for *your* signature: `zd pczt sign` finds its key
through the input’s BIP 32 derivation. It is the **device** that no longer needs one, which
is the point – a coordinator knowing the wallet only from its key information vector has no
seed fingerprint of the device’s to attach.

Steps 5 and 6 are otherwise as written. The review screen shows the policy, the signature
count and the wallet’s first receive address exactly as it does for an imported wallet. The
one difference is the name: there is no stored wallet to take one from, so the address is
the only thing identifying *which* wallet is being spent from, and it is what you compare
against the one the group published.

### What the device enforces

On a PCZT carrying a descriptor, signing requires all of:

1. every transparent input is P2SH, its redeem script hashes to its scriptPubKey, and that
   redeem script is the one the descriptor derives at the input’s `zip48:path`;
2. the descriptor holds a key this seed derives, and the signature is made with the child
   key at that input’s path;
3. an output is change only if it carries a `zip48:path` on the internal branch whose
   derived address it pays – everything else is shown as a payment;
4. every input signs with `SIGHASH_ALL`.

The argument in the second paragraph needs the signature digest to be the [ZIP 244] one,
which exists only from v5. That is structural rather than checked: the device computes
that digest whatever version the PCZT claims, so a signature it makes over an older format
is not one any node accepts – there is no weaker digest for it to be tricked into.

These run inside `sign`, not only in `check`, because nothing in the types ties a checked
PCZT to the check that produced it. Rule 2 is settled only at signing: `check` runs before
the password is entered and is given a seed fingerprint rather than the seed, so a spend
for a wallet this device is not part of reaches the review screen and is refused when
signing. The address on that screen is what tells the two apart beforehand.

### Notes

- The fields are not small, and the descriptor grows with the number of participants:
  each one contributes a `KEY_INFO` expression of roughly 160 bytes, an xpub and its key
  origin. On a 2-of-3 they add **521 bytes to a 419-byte PCZT**, so expect a little over
  half that for the 2-of-2 above. At the default 200-byte UR fragment this is the
  difference between about three fragments and about five.
- A PCZT without `zip48:descriptor` keeps the behavior of steps 3 to 6 exactly: the device
  falls back to its imported wallets. A PCZT that carries a descriptor it does *not* match
  is refused outright rather than falling back, because the fallback would check the same
  inputs against a wallet the user chose instead of the one the coordinator named.

> **The simulator half is not yet exercised.** A PCZT that `attach-zip48` produced does go
> through the firmware's own check and signing code, in
> `rust/apps/zcash/src/multi_sig/zip48_fields.rs` – those tests read a vector `zcash-devtool`
> generates, so the two sides are pinned to one another and a drift in either fails a test.
> What has not been run is the simulator itself: the review screen with no wallet imported,
> and the scanner at this PCZT length. Expect those parts of this section to need
> correcting.

## Managing wallets

**Receive → ⋯ → MultiSig Wallet** lists what the device holds. A wallet’s details show its
policy and first receive address, **Verify** pages through its external addresses to
compare more than the first against the coordinator, and **Delete** removes it after asking
for your password.

Which wallet is “current” only decides what a scanned PCZT is tried against *first* — the
device tries them all, so a spend from any imported wallet signs without selecting it
beforehand.

A passphrase changes the seed, so wallets imported with one in effect are kept apart from
those imported without: each session sees and signs for only its own. Wallets are also
listed only for the network they were imported on.

## What is deliberately not here yet

- Importing from a microSD card.
- Renaming a wallet: an imported wallet is named after its policy, e.g. `2-of-2`.
- Shielded multi-sig. ZIP 48 is transparent-only, and there is no threshold signing for
  Orchard in the pinned crates, so a combined transparent-and-shielded multi-sig account
  waits on ZIP 316 rev 2.
