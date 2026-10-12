#!/usr/bin/env python3
"""Write a provisioned account straight into the simulator's mock secure element.

The simulator keeps what the secure element would hold as plain JSON in
`user1_secret.json`, and `GetAccountSeed` hands those bytes back without
re-deriving them from any mnemonic -- so the seed can be any value we like, and
is the device's half of the multisig wallet. Planting it is also what gets the
device past its setup flow: `SimulatorGetAccountNum` counts secret files that
carry a `password`, and a non-zero count sends the boot straight to the PIN
screen.
"""

import json
import pathlib
import sys

WALLET_NAME_MAX_LEN = 16  # src/managers/account_manager.h
ACCOUNT_INFO_LEN = 32  # sizeof(AccountInfo_t), and ReadCurrentAccountInfo's buffer


def account_info(entropy_len: int, wallet_name: str) -> list[int]:
    """`AccountInfo_t` as the mock secure element's PAGE_INDEX_PARAM page.

    The field order is fixed by the struct and must not be rearranged. Note that
    `GetJsonArrayData` ignores the length it is passed and writes as many bytes
    as the array holds, straight into `ReadCurrentAccountInfo`'s 32-byte stack
    buffer -- so this has to be exactly `ACCOUNT_INFO_LEN` or the device dies on
    unlock with a stack smash.
    """
    name = wallet_name.encode()[:WALLET_NAME_MAX_LEN]
    info = bytes(
        [
            entropy_len,
            # passcodeType PIN, not slip39, no passphrase, not TON.
            0,
            *(0, 0),  # slip39Id
            # mfp: the Zcash signing path never reads it, so it is left zero
            # rather than derived. Other coins' key export would want it real.
            *(0, 0, 0, 0),
            0,  # slip39IeEb
            *(0,) * 5,  # reserved2
            0,  # iconIndex
        ]
    ) + name.ljust(WALLET_NAME_MAX_LEN + 1, b"\0")
    assert len(info) == ACCOUNT_INFO_LEN, len(info)
    return list(info)


def main() -> None:
    state = pathlib.Path(sys.argv[1])  # .../ui_simulator
    pin = sys.argv[2] if len(sys.argv) > 2 else "111111"
    seed = bytes((i + 1) & 0xFF for i in range(64))

    secret = {
        "entropy": [0] * 32,
        "seed": list(seed),
        # The same seed as the secure element pages the device reads it through.
        "seed_h32": list(seed[:32]),
        "seed_l32": list(seed[32:]),
        "slip39_ems": [0] * 32,
        "reserved_data": [0] * 32,
        "param": account_info(entropy_len=32, wallet_name="Stateless"),
        "password": pin,
    }

    assets = state / "assets"
    assets.mkdir(parents=True, exist_ok=True)
    (assets / "user1_secret.json").write_text(json.dumps(secret))
    print(f"planted {assets / 'user1_secret.json'}")
    print(f"seed {seed.hex()}")
    print(f"pin  {pin}")


if __name__ == "__main__":
    main()
