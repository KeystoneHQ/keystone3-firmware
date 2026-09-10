# -*- coding: utf-8 -*-
"""Refuse to produce a firmware image that can permanently damage the device.

Run from the build, not from the packaging, so that it holds however the
firmware was built — build.py, build.sh, Docker or a bare cmake invocation.

Two kinds of check:

  * the image asks to be written only where it belongs. mh1903b.ld puts FLASH
    at 0x01081000, the first byte above the boot area, and nothing else
    enforces that — a segment below it means someone edited the linker script.

  * on a ForgeBox, none of the functions that can permanently alter the device
    is present, and no bootloader is staged inside the app image.

Absence of a symbol is a stronger claim than any runtime check: it proves the
code cannot execute, where a runtime guard proves only that it did not on the
paths somebody exercised.
"""

import argparse
import re
import subprocess
import sys

BOOT_AREA_END = 0x01080FFF
BOOT_PAYLOAD_MAGIC = b"mh1903bootupdate"

# Reachable from a ForgeBox build only by way of a guard someone removed.
FORBIDDEN = [
    "Atecc608bWriteConfigGen2",
    "Atecc608bTest",
    "DS28S60_WriteSecret",
    "DS28S60_Test",
    "UpdateBootFromFlash",
    "QspiFlashEraseAndWrite",
]

# Held rather than forbidden: it comes back when the hardware is verified.
HELD = ["TamperEraseInfo"]


def fail(message):
    print("check_image: %s" % message, file=sys.stderr)
    sys.exit(1)


def load_addresses(elf, readelf):
    out = subprocess.run([readelf, "-l", elf], check=True,
                         stdout=subprocess.PIPE).stdout.decode()
    # Type Offset VirtAddr PhysAddr ... — PhysAddr is where it is stored, and
    # the second segment lives in SRAM but is stored in flash above the code.
    return [int(m.group(1), 16)
            for m in re.finditer(r"^\s*LOAD\s+\S+\s+\S+\s+(0x[0-9a-fA-F]+)",
                                 out, re.MULTILINE)]


def symbols(elf, nm):
    out = subprocess.run([nm, elf], check=True, stdout=subprocess.PIPE).stdout.decode()
    return {line.split()[-1] for line in out.splitlines() if line.strip()}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--elf")
    p.add_argument("--image", help="the padded image, checked for a staged bootloader")
    p.add_argument("--forgebox", action="store_true")
    p.add_argument("--unverified-hardware", action="store_true")
    p.add_argument("--nm", default="arm-none-eabi-nm")
    p.add_argument("--readelf", default="arm-none-eabi-readelf")
    args = p.parse_args()

    if args.elf:
        for addr in load_addresses(args.elf, args.readelf):
            if addr <= BOOT_AREA_END:
                fail("image loads at 0x%08x, inside the boot area 0x01000000-0x%08x"
                     % (addr, BOOT_AREA_END))

        present = symbols(args.elf, args.nm)
        banned = FORBIDDEN + (HELD if args.unverified_hardware else [])
        if args.forgebox:
            for name in banned:
                if name in present:
                    fail("ForgeBox image contains %s, which can permanently "
                         "damage the device" % name)
        else:
            # The converse, so the check cannot quietly decay into looking for
            # something that no longer exists under either name and passing.
            for name in banned:
                if name not in present:
                    fail("Keystone image is missing %s; the ForgeBox check is "
                         "testing nothing" % name)

    if args.image and args.forgebox:
        with open(args.image, "rb") as f:
            if f.read().find(BOOT_PAYLOAD_MAGIC) != -1:
                fail("ForgeBox image carries a staged bootloader payload")

    return 0


if __name__ == "__main__":
    sys.exit(main())
