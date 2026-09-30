#ifndef _GUI_ZCASH_H
#define _GUI_ZCASH_H
#include "rust.h"
#include "gui.h"

void GuiSetZcashUrData(URParseResult *urResult, URParseMultiResult *urMultiResult, bool multi);
void *GuiGetZcashGUIData(void);
void GuiZcashOverviewWithDataAndHeight(lv_obj_t *parent, DisplayPczt *data, lv_coord_t height);
void GuiZcashOverview(lv_obj_t *parent, void *totalData);
/// Whether the review just built had to leave outputs off the page, which is what the
/// transaction screen consults before it lets the transaction be signed.
bool GuiZcashReviewOverflowed(void);
PtrT_TransactionCheckResult GuiGetZcashCheckResult(bool overUsb);
NetworkType GetZcashNetworkType(void);
#ifdef CYPHERPUNK_VERSION
/// Selects the Zcash network and drops the state that was bound to the old one.
void GuiZcashSetNetwork(NetworkType network);
/// Whether the scanned PCZT looks like a spend from a ZIP 48 multi-sig wallet.
///
/// What the refusal screen needs in order to offer a descriptor scan only when one could
/// help: a PCZT holding no key of ours and a transaction belonging to another seed
/// entirely are refused with the same error.
bool GuiZcashPcztWantsMultiSigWallet(void);
#endif
#ifdef CYPHERPUNK_VERSION
typedef UREncodeResult *(*ZcashCypherpunkSignFunc)(void *data,
    PtrBytes seedFingerprint,
    uint32_t accountIndex,
    bool disabled,
    bool shortSeed,
    bool passphraseWallet,
    PtrBytes seed,
    uint32_t seedLen);
UREncodeResult *GuiSignZcashCypherpunkWithSeed(void *data,
    bool unlimited,
    ZcashCypherpunkSignFunc signFunc,
    ZcashCypherpunkSignFunc unlimitedSignFunc);
#endif
UREncodeResult *GuiGetZcashSignQrCodeData(void);
UREncodeResult *GuiGetZcashSignUrDataUnlimited(void);
void FreeZcashMemory(void);


#endif
