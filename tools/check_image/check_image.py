# -*- coding: utf-8 -*-
"""Refuse to produce a firmware image that can permanently damage the device.

Run from the build, not from the packaging, so that it holds however the
firmware was built — build.py, build.sh, Docker or a bare cmake invocation.

Three kinds of check:

  * the image asks to be written only where it belongs. mh1903b.ld puts FLASH
    at 0x01081000, the first byte above the boot area, and nothing else
    enforces that — a segment below it means someone edited the linker script.

  * `.bss` stays below the address mh1903b.ld pins `.data_parser_section` to.
    The link does not catch this: SRAM runs to 0x20100000, so `.bss` has room
    to grow past that address before the region itself overflows, and the
    section it would collide with is presently empty — so an overrun links
    clean and silently takes the memory the region was reserving.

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
]

# The same, but in translation units that are `#ifdef BUILD_PRODUCTION` in full:
# src/boot_update.c and src/driver/drv_qspi_flash.c. Forbidden on a ForgeBox whatever
# the environment, but only *expected* on a Keystone built for production — a debug
# image legitimately has neither.
FORBIDDEN_PRODUCTION = [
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
    """Every symbol, mapped to its address — None for the undefined ones, whose
    `nm` line carries no value."""
    out = subprocess.run([nm, elf], check=True, stdout=subprocess.PIPE).stdout.decode()
    table = {}
    for line in out.splitlines():
        fields = line.split()
        if not fields:
            continue
        # "200fa140 B _ebss", or "         U memcpy" for an undefined one.
        value = None
        if len(fields) >= 3:
            try:
                value = int(fields[0], 16)
            except ValueError:
                value = None
        table[fields[-1]] = value
    return table


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--elf")
    p.add_argument("--image", help="the padded image, checked for a staged bootloader")
    p.add_argument("--forgebox", action="store_true")
    p.add_argument("--unverified-hardware", action="store_true")
    p.add_argument("--production", action="store_true",
                   help="the image was built with BUILD_PRODUCTION, so the symbols "
                        "in production-only translation units are expected present")
    p.add_argument("--max-ebss", type=lambda v: int(v, 0),
                   help="address `_ebss` must stay below; derive it from "
                        "mh1903b.ld rather than writing it out twice")
    p.add_argument("--nm", default="arm-none-eabi-nm")
    p.add_argument("--readelf", default="arm-none-eabi-readelf")
    args = p.parse_args()

    if args.elf:
        for addr in load_addresses(args.elf, args.readelf):
            if addr <= BOOT_AREA_END:
                fail("image loads at 0x%08x, inside the boot area 0x01000000-0x%08x"
                     % (addr, BOOT_AREA_END))

        present = symbols(args.elf, args.nm)

        if args.max_ebss is not None:
            if "_ebss" not in present or present["_ebss"] is None:
                fail("no _ebss address in the image; the RAM ceiling is unchecked")
            ebss = present["_ebss"]
            if ebss >= args.max_ebss:
                fail("_ebss is 0x%08x, at or above the 0x%08x ceiling: .bss has "
                     "grown into the region reserved above it, which the link "
                     "does not refuse" % (ebss, args.max_ebss))

        banned = (FORBIDDEN + FORBIDDEN_PRODUCTION
                  + (HELD if args.unverified_hardware else []))
        if args.forgebox:
            for name in banned:
                if name in present:
                    fail("ForgeBox image contains %s, which can permanently "
                         "damage the device" % name)
        else:
            # The converse, so the check cannot quietly decay into looking for
            # something that no longer exists under either name and passing.
            # `FORBIDDEN_PRODUCTION` only where production put it there.
            expected = FORBIDDEN + (HELD if args.unverified_hardware else [])
            if args.production:
                expected += FORBIDDEN_PRODUCTION
            for name in expected:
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
