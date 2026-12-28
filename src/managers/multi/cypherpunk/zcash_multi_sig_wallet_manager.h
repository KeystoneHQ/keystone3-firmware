#ifdef CYPHERPUNK_VERSION
#ifndef ZCASH_MULTI_SIG_WALLET_MANAGER_H
#define ZCASH_MULTI_SIG_WALLET_MANAGER_H

#include <stdbool.h>
#include <stdint.h>

#include "librust_c.h"

#define MAX_ZCASH_MULTI_SIG_WALLET_NUMBER   (5)
/// A ZIP 48 multipath descriptor for 15 participants — the most a standard wallet
/// admits — is comfortably under this.
#define ZCASH_MULTI_SIG_DESCRIPTOR_MAX_LEN  (3 * 1024)
#define ZCASH_MULTI_SIG_NAME_MAX_LEN        (64)

/// One imported multi-sig wallet, as the device stores it.
///
/// A BIP 389 multipath descriptor *is* the wallet: it carries the threshold and every
/// participant’s key, derivation and network. So unlike the Bitcoin item there is no
/// separate format, verification code or key list to keep in step with it.
typedef struct ZcashMultiSigWalletItem {
    /// Position in the wallet list, stable across reboots.
    int order;
    char *name;
    char *descriptor;
    /// `MainNet` or `TestNet`, as the descriptor’s keys encode.
    NetworkType network;
    /// Whether a passphrase was in effect when this wallet was imported.
    ///
    /// A passphrase changes the seed, so the two sessions hold different ZIP 48 keys and
    /// neither can sign for the other’s wallets — but they share this list, because they
    /// share an account index. Recorded so each session shows only its own, as the
    /// Bitcoin manager does.
    bool passphrase;
} ZcashMultiSigWalletItem_t;

/// Reads this account’s wallets from flash. Call once per unlock.
int32_t ZcashMultiSigWalletLoad(uint8_t accountIndex);

/// Stores a wallet and persists the list. Returns NULL when the descriptor does not
/// parse, names a wallet already stored, or there is no room for it.
///
/// `error` (may be NULL) says which: `ERR_MULTISIG_WALLET_CONFIG_INVALID`,
/// `ERR_MULTISIG_WALLET_EXIST`, or `ERR_MULTISIG_WALLET_NO_ROOM` — the last covering
/// both the count limit and a list too long for its flash region.
ZcashMultiSigWalletItem_t *ZcashMultiSigWalletAdd(const char *name, const char *descriptor,
        NetworkType network, int32_t *error);

/// Removes a wallet by descriptor and persists the list. False when no wallet matched,
/// or when the removal could not be persisted and so will not survive a reboot.
bool ZcashMultiSigWalletDelete(const char *descriptor);

/// Every wallet stored for this account, whichever session imported it. This is what the
/// flash region has to hold, so it is what the import limit counts.
int ZcashMultiSigWalletCount(void);
ZcashMultiSigWalletItem_t *ZcashMultiSigWalletByIndex(int index);
/// As `ZcashMultiSigWalletByIndex`, but NULL for a wallet belonging to the other side of
/// the passphrase. Callers that walk the list for something the user acts on — showing
/// it, or checking a PCZT against it — want this one.
ZcashMultiSigWalletItem_t *ZcashMultiSigWalletUsableByIndex(int index);
ZcashMultiSigWalletItem_t *ZcashMultiSigWalletByDescriptor(const char *descriptor);

/// The wallet currently selected on the Zcash home screen, or NULL if none is.
ZcashMultiSigWalletItem_t *ZcashMultiSigWalletCurrent(void);
void ZcashMultiSigWalletSetCurrent(int index);
/// Which wallet `ZcashMultiSigWalletCurrent` returns, or -1 for none. For callers that
/// try each wallet in turn and want to put the selection back afterwards.
int ZcashMultiSigWalletCurrentIndex(void);

/// Borrows the parsed wallet for the current selection, for the FFI calls that take one.
/// NULL when no wallet is selected. Owned by the manager; do not free.
ZcashMultiSigWallet *ZcashMultiSigWalletCurrentHandle(void);

/// Releases every wallet and its parsed handle. Call on lock or account switch.
void ZcashMultiSigWalletFree(void);

#endif /* ZCASH_MULTI_SIG_WALLET_MANAGER_H */
#endif /* CYPHERPUNK_VERSION */
