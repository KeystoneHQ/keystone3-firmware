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
then asks for your password — it needs the seed to tell whether the wallet is one of yours.

**Confirm** stores the wallet; **Use Once** keeps it only until the device is next locked,
taking none of the five stored slots. Both ask for the password, so either way a wallet
this seed holds no key for is refused here. Use Once is for a signer who will never receive
into the wallet — deriving a deposit address to compare against the coordinator is the one
thing a wallet has to be stored for.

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
  does not add, *and* the spend takes a P2SH input from the wallet. The input’s script hash
  is fixed on chain, so it is the one thing here a coordinator does not choose; without it
  the wallet is the only evidence the output is ours, and a policy pairing our key with
  somebody else’s would have their output shown as our change;
- the wallet’s name and how many signatures the PCZT already carries, e.g. `2-of-2  1/2`.
  The count is what arrived, before this device signs.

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

## Managing wallets

**Receive → ⋯ → MultiSig Wallet** lists what the device holds. A wallet’s details show its
policy and first receive address, **Verify** pages through its external addresses to
compare more than the first against the coordinator, and **Delete** removes it after asking
for your password.

A wallet taken with **Use Once** is listed as **Not Saved**. Its details offer **Save**,
which stores it and needs no password, and **Discard** in place of Delete — nothing was
written, so there is nothing for a password to authorise. It is gone at the next unlock
either way.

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
