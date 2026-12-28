#ifdef CYPHERPUNK_VERSION
#ifndef _GUI_ZCASH_MANAGE_MULTISIG_WIDGETS_H
#define _GUI_ZCASH_MANAGE_MULTISIG_WIDGETS_H

#include "gui_model.h"

void GuiZcashManageMultisigWidgetsInit(void);
void GuiZcashManageMultisigWidgetsDeInit(void);
void GuiZcashManageMultisigWidgetsRefresh(void);
void GuiZcashManageMultisigVerifyPasswordSuccess(void);
void GuiZcashManageMultisigPasswordErrorCount(void *param);

#endif /* _GUI_ZCASH_MANAGE_MULTISIG_WIDGETS_H */
#endif /* CYPHERPUNK_VERSION */
