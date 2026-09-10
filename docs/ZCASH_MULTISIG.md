# Testing Zcash multi-sig in the simulator

This walks through a complete transparent (P2SH) multi-sig spend on the cypherpunk
simulator: build a wallet with two participants, import it, check the address the device
derives against the coordinator’s, then approve and sign a spend from it.

`zd` below is [`zcash-devtool`]; it can also be `cargo run --release --` from that repo.

[`zcash-devtool`]: https://github.com/zcash/zcash-devtool

## 1. Build and run the simulator

```bash
nix run .#cypherpunk-simulator
```

That supplies SDL2, the pinned Rust nightly from `rust-toolchain` and the Python
environment from `requirements.txt`, so nothing has to be installed by hand. Without Nix:

```bash
python3 build.py -t cypherpunk -o simulator && ./build/simulator
```

which needs SDL2, `cbindgen` and the pinned toolchain yourself — and, on macOS, a
self-signed Keychain **Code Signing** certificate named exactly `keystone simulator`.

Set up a wallet in the simulator first (create or import a seed phrase). Zcash needs at
least 256 bits of entropy, so use a 24-word phrase or a 33-word Shamir share.

## 2. Build a 2-of-2 wallet

Each participant derives a [ZIP 48] account key at
`m/48'/<coin_type>'/<account>'/133000'` and publishes it as a [BIP 388] `KEY_INFO`
expression. One of them must be the device’s own seed — the import refuses a wallet it
holds no key for, since it could never sign for one.

```bash
mkdir -p ../zip48-wallet
alias zz="zd zip48 --wallet-dir ../zip48-wallet"
zz init --identity ../zip48-wallet/dev-key.txt --new
zz derive-account --identity ../zip48-wallet/dev-key.txt
```

The device gives you its own expression under **Receive → ⋯ → Multi-Signature**, as a
`ur:bytes` QR code and as text. That screen asks for your password, because the key is
derived from the seed. On real hardware it is the only way to get this device's key, since
the seed cannot leave it.

Collect every participant’s `KEY_INFO` expression and assemble the wallet. What you want
out of it is the [BIP 389] multipath descriptor:

```
sh(sortedmulti(2,[<fingerprint>/48'/133'/0'/133000']xpub…/<0;1>/*,[…]xpub…/<0;1>/*))
```

That descriptor *is* the wallet as far as the device is concerned: it carries the
threshold and every participant’s key, derivation and network. There is no separate
wallet file, verification code or key list to keep in step with it.

[ZIP 48]: https://zips.z.cash/zip-0048
[BIP 388]: https://github.com/bitcoin/bips/blob/master/bip-0388.mediawiki
[BIP 389]: https://github.com/bitcoin/bips/blob/master/bip-0389.mediawiki

## 3. Import it

The descriptor is plain text, so it travels as a `ur:bytes` QR code. Feed it to the
simulator’s scanner:

- **macOS** — the simulator reads QR codes off the screen. Display the QR anywhere on
  screen and press `Scan` on the device’s home page.
- **Linux/Windows** — comment out `#define GET_QR_DATA_FROM_SCREEN` in
  `ui_simulator/simulator_model.c`, then paste the UR string into
  `ui_simulator/assets/qrcode_data.txt` (one fragment per line, no blank lines) and press
  `Scan`.

The device shows the wallet’s policy and its **first receive address**, asks for your
password — it needs the seed to tell whether the wallet is one of yours — and stores it.

## 4. Check the address

The address on that screen must match what the coordinator derives for the same wallet at
external index 0:

```bash
zz derive-address --identity ../zip48-wallet/dev-key.txt
```

If these differ, stop: the device and the coordinator disagree about the wallet, and any
spend built against it would be unsignable.

## 5. Build a spend

Fund the multisig address, then build a PCZT that spends from it. `create-manual` is the
one to use, because it takes the transparent inputs directly:

```bash
zd pczt create-manual --help
zd pczt update-with-derivation   # attach each participant's BIP 32 derivation
zd pczt to-qr                    # render it for the simulator
```

The PCZT must carry, for the input being spent, both the **redeem script** and a
**BIP 32 derivation** naming a ZIP 48 path. The device requires both: a P2SH scriptPubKey
commits only to a hash of the redeem script, so a derivation alone proves nothing about
who can spend it, and the device will not treat such an input as its own.

## 6. Approve and sign

Scan the PCZT the same way as the descriptor. The review screen should show:

- the input marked as **yours**, because the wallet reproduces its address and redeem
  script;
- any output paying back to the wallet marked as **change**;
- every other output as a payment;
- the wallet’s name and how many signatures the PCZT already carries, e.g. `2-of-2  0/2`
  for one nobody has signed yet. The count is what arrived, before this device signs.

Approve, enter your password, and the device returns a signed PCZT as a QR code.

## 7. Verify

```bash
zd pczt inspect
```

The input should carry exactly **one** partial signature — the device holds one key of
the wallet and contributes only its share. Collect the remaining signatures from the
other participants, then combine and broadcast:

```bash
zd pczt combine
zd pczt send
```

## Managing wallets

**Receive → ⋯ → MultiSig Wallet** lists what the device holds. A wallet’s details show
its policy and first receive address, **Verify** pages through its external addresses to
compare more than the first against the coordinator, and **Delete** removes it after
asking for your password.

Which wallet is “current” only decides what a scanned PCZT is tried against *first* — the
device tries them all, so a spend from any imported wallet signs without selecting it
beforehand.

A passphrase changes the seed, so wallets imported with one in effect are kept apart from
those imported without: each session sees and signs for only its own.

## What is deliberately not here yet

- Importing from a microSD card. Files for the simulated card go in
  `ui_simulator/assets/sd/` when that lands.
- Renaming a wallet: an imported wallet is named after its policy, e.g. `2-of-2`.
- Shielded multi-sig. ZIP 48 is transparent-only, and there is no threshold signing for
  Orchard in the pinned crates, so a combined transparent-and-shielded multi-sig account
  waits on ZIP 316 rev 2.
