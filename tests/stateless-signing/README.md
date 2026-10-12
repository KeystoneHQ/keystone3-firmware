# Stateless ZIP 48 signing, end to end

`run.sh` drives the simulator through the whole of the flow `docs/ZCASH_MULTISIG.md` describes under "Signing without importing the wallet": it provisions a device, unlocks it, shows it a PCZT carrying its own ZIP 48 descriptor, and signs it -- with no wallet imported at any point.

```bash
SIM=$(nix build --no-link --print-out-paths .#cypherpunk-keystone-simulator)/bin/cypherpunk-keystone-simulator
VERIFY=$(nix build --no-link --print-out-paths .#stateless-reply)/bin/stateless_reply
nix shell nixpkgs#xvfb-run nixpkgs#xdotool nixpkgs#imagemagick nixpkgs#zbar nixpkgs#python3 -c \
  xvfb-run -s "-screen 0 600x900x24" bash tests/stateless-signing/run.sh
```

`nix flake check` runs the same thing, and builds both of those itself.

It needs no display: the simulator's QR source is selected at run time by `KEYSTONE_SIMULATOR_QR_FILE`, so the fragments come from a file rather than from a camera or the host's screen.

## What it establishes

That the device reaches its review screen for a wallet it has never been told about, and signs for it. The PCZT names the policy; the device rebuilds every script from the descriptor and finds its own key among the participants.

The assertions are on what the device logged, on what came back off its screen, and on what that reply contains. The screenshots it leaves behind are for a person to look at, not asserted against; `03-review.png` is the one worth opening, since the policy and address on it are the whole point.

Reading the log only establishes that the device answered, which a device signing with the wrong key also does. So the reply is decoded and checked, by `rust/stateless_reply` -- combined with the spend the device was shown, as a coordinator would, then established to be under the same descriptor, to carry exactly one signature, and for that signature to be under the key this device's seed derives at the input's path. `run.sh` refuses to run without it, for the same reason.

## The fixtures

`spend-fragments.txt` is the PCZT the device is shown, as UR fragments. It comes from `zcash-devtool`:

```bash
cargo test --features pczt-qr print_simulator_vector -- --ignored --nocapture
```

That generator builds a 2-of-3 account whose **first participant is the seed `plant_account.py` plants**, so the device under test is a real cosigner rather than an onlooker. Take the `UR ` lines, strip the prefix, and replace this file. The generator is deterministic, so regenerating it without changing anything produces the same bytes.

`plant_account.py` writes an account straight into the simulator's mock secure element. The simulator keeps what the secure element would hold as plain JSON and hands the seed back without re-deriving it from a mnemonic, which is what lets the device's half of the wallet be a seed we choose. It is also what gets past the setup flow -- the device goes to its PIN screen as soon as a secret file with a `password` exists.

After a run, `signed-fragments.txt` in the output directory is the device's reply. `zcash-devtool`'s own `the_simulator_signed_with_its_own_key` keeps a recorded copy of one, which is worth refreshing when the device side changes -- it checks the same thing from the coordinator's side, with the coordinator's crates.

## If it breaks

- **Taps do nothing.** LVGL samples the pointer on a timer, so a press and release in the same instant is never observed as pressed. Every tap here holds the button down across several samples; anything new must do the same.
- **The device dies on unlock with a stack smash.** `GetJsonArrayData` ignores the length it is given and writes as many bytes as the JSON array holds, so a `param` array longer than `sizeof(AccountInfo_t)` overruns `ReadCurrentAccountInfo`'s buffer. Keep that array exactly 32 bytes.
- **Coordinates drift.** They are read off screenshots at 480x800 and will not survive a layout change. The screenshots from the failing run show where the taps landed.
