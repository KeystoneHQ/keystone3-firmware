# Running this firmware on a ForgeBox

[ForgeBox] is Keystone 3 hardware sold as an open platform: you register your own
public key once, sign firmware with it, and load it over SD card. Its
documentation warns that the Keystone 3 firmware is “provided only as a
reference; it is not a drop-in ForgeBox firmware”, and names two regions that
must not be written — the boot area `0x01000000 ~ 0x01080FFF`, and DS28S60
`PAGE_PF_AES_KEY = 82`.

This describes what the fork does about that, and — more usefully — what it has
*not* been able to establish. If you are about to flash a ForgeBox, the open
questions are the part to read.

[ForgeBox]: https://forgebox.tech

## Two flags, deliberately not one

`FORGEBOX` says what the device **is**, and never comes back:

- its bootloader is not ours to write, so nothing reaches the boot area;
- page 82 holds its fingerprint key, so the key is never provisioned;
- its update file is `forgebox.bin` and its version starts at 1.0.0;
- we do not provision or lock a secure element in hardware we did not make.

`UNVERIFIED_HARDWARE` is a **hold**. Each behavior it covers is wanted, and is
off only because we could not confirm it is safe on this board. It is on by
default whenever `FORGEBOX` is, because being wrong costs a device that cannot be
repaired. Build with `-o forgebox,verified-hardware` to lift it.

The split exists so that reading the code cannot leave you thinking we decided a
ForgeBox does without a security feature. We decided no such thing.

## Building one

```bash
python3 build.py -t cypherpunk -o forgebox
```

`-t` picks the variant, as it does for any build here — `btc_only`, `cypherpunk`
or `general`. What comes out that a ForgeBox can take is `build/mh1903_full.bin`,
the padded image: `forgebox-cli` signs that, and the signed package is what the
device accepts. A `keystone3.bin` beside it, if your checkout produces one, is
the Keystone update format and is no use here.

Add `verified-hardware` to lift the hold, and `probe` for a build that reports
what the hardware is and stops:

```bash
python3 build.py -t cypherpunk -o forgebox,verified-hardware
python3 build.py -t cypherpunk -o forgebox,probe
```

`tools/check_image` runs over the result either way; see [what is checked
mechanically](#what-is-checked-mechanically) for what it refuses.

## Signing and flashing

Sign `mh1903_full.bin` with `forgebox-cli`, using the key you registered with the
device, and copy the signed package to an SD card.

Loading it from recovery — hold the power button for 12 seconds — is the route
known to work here, and it is the fallback whatever else you try. Whether the
device installs from the card by itself is [not
established](#whether-the-in-firmware-update-channel-works); the first flash of a
session is worth doing from recovery for that reason.

## Held pending verification

### The tamper self-destruct

`src/hardware_interface/anti_tamper.c`. `TamperStartup` and the background
handler normally erase both secure elements and write a permanent tamper mark,
after which the device reports itself destroyed forever. That is the correct
response to a real tamper and is wanted here. What is missing is evidence that a
*false* reading is not routine on this board.

Under the hold they record the reading and carry on, and `TamperEraseInfo` is
not compiled at all — so its absence from the image is checkable rather than a
claim about which paths somebody exercised. `ForgeBoxReportSeAndHalt` prints the
reading, but only while the hold is on: with it lifted, a device that read as
tampered has already erased itself and never reaches the report.

**To lift it:** read `tamper` on a device known to be intact. The probe build
already reports `ok` on the device we have, which is the evidence — it has simply
not been acted on.

### The wipe inferred from a blank page 88

`src/driver/power_on_self_check.c`. Wiping after ten failed passcode attempts is
a feature worth having. But the counter is `loginPasswordErrorCount >= 10` read
from secure-element page 88, and an unwritten page reads `0xFF` — 255 — so on a
board whose page 88 we have not established, the first boot wipes the secure
element and all 16 MB of SPI flash before any UI exists, then reboots into the
same check.

Under the hold only an explicit `DEVICE_WIPE_FLAG_MAGIC_NUM` triggers the wipe.
A wipe the user asks for still happens; only the inference is held.

**To lift it:** read page 88 on real hardware and confirm the counter byte is a
plausible count rather than erased flash.

## Unverified, and *not* held

These are live. Nothing stops them; they are here because nobody has established
what they do on a ForgeBox.

### Whether the in-firmware update channel works

The firmware's whole part in an SD-card update is `ModelCopySdCardOta` in
`src/ui/gui_model/gui_model.c`: copy `0:/forgebox.bin` to `1:/forgebox.bin` — the
internal SPI-flash volume, `src/user_fatfs.c` — and call `NVIC_SystemReset()`. It
writes no flash region and verifies no signature; the SHA-256 pass only shows a
checksum for you to compare by eye. Everything that installs an image belongs to
the bootloader, which is not in this repo. ForgeBox's own documentation says only
to copy the signed package to an SD card and load it onto the device, without
saying by which route.

So we do not know whether this channel installs anything on a ForgeBox, and two
things follow that you will notice either way:

- Because `OTA_BIN_FILE_NAME` is `forgebox.bin` here (`src/config/version.h`), the
  device reacts to the card you flash **with**. Inserting it raises an update
  prompt, and About and Settings show an orange “Firmware Update”.
- If the bootloader ignores `1:/`, taking that prompt copies ~4.6 MB and reboots
  to no effect.

**To settle it:** build an image with a visibly different version, sign it, take
the prompt, and see whether the version changes afterwards. Recovery-mode
flashing is the fallback and is known to work, so this is cheap to try. If it
works it is a feature worth keeping — upgrading without recovery mode — which is
why nothing here disables it.

### The salt and AES OTP

Both read blank on the device we have. The salt burns on the first passcode and
the AES key on the first wallet, and both are permanent. This is the one
irreversible step no guard covers, because it is what ordinary use does rather
than something going wrong. `ForgeBoxReportSeAndHalt` reports which OTP regions
are already set, which is the difference between a reversible experiment and an
irreversible one.

## What is checked mechanically

`tools/check_image` runs from the link and again from `build.py` once the padded
image exists — not from Nix, so it holds however the firmware was built, which
`python3 build.py`, `build.sh` and the Docker flow all are. It refuses an image
that:

- carries any of six symbols that can permanently alter the device
  (`Atecc608bWriteConfigGen2`, `Atecc608bTest`, `DS28S60_WriteSecret`,
  `DS28S60_Test`, `UpdateBootFromFlash`, `QspiFlashEraseAndWrite`);
- carries `TamperEraseInfo` while the hold is on — held rather than forbidden,
  since it must come back when the hold lifts;
- loads any segment below `0x01081000`, the first byte above the boot area;
- has a bootloader payload staged inside the app image;
- runs `.bss` past the address `mh1903b.ld` pins `.data_parser_section` to. The
  link does not catch this on its own.

It asserts the converse on a Keystone build: those symbols must be *present*
there, or a rename would leave the ForgeBox check looking for something that
exists nowhere and passing forever.

The page-88 wipe has no symbol of its own — it is a condition inside
`PowerOnSelfCheck`, and `SE_WipeAll` is shared with the wipe a user asks for — so
the check does not cover it.

## Recovery

Holding the power button reaches recovery at 12 seconds, through the AW32001's
hardware reset rather than anything in the firmware, and below the firmware's own
threshold. A hung image is therefore always recoverable, and flashing from
recovery has been done repeatedly on this device.

That is the reason the open questions above are worth answering by experiment
rather than by argument.
