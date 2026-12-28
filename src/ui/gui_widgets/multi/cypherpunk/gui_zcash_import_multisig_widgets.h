#ifdef CYPHERPUNK_VERSION
#ifndef _GUI_ZCASH_IMPORT_MULTISIG_WIDGETS_H
#define _GUI_ZCASH_IMPORT_MULTISIG_WIDGETS_H

#include "gui_model.h"
#include "librust_c.h"

void GuiZcashImportMultisigWidgetsInit(void);
void GuiZcashImportMultisigWidgetsDeInit(void);

/// Hands the scanned bytes to the import screen. The descriptor is plain text, so it
/// arrives as `ur:bytes` rather than a registry type of its own.
void GuiSetZcashMultisigWalletDataByQRCode(URParseResult *urResult,
        URParseMultiResult *urMultiResult, bool multi);

void GuiZcashImportMultisigVerifyPasswordSuccess(void);
void GuiZcashImportMultisigPasswordErrorCount(void *param);

#endif /* _GUI_ZCASH_IMPORT_MULTISIG_WIDGETS_H */
#endif /* CYPHERPUNK_VERSION */
