#ifdef CYPHERPUNK_VERSION
#ifndef _GUI_ZCASH_MULTISIG_KEY_WIDGETS_H
#define _GUI_ZCASH_MULTISIG_KEY_WIDGETS_H

#include "gui_model.h"

void GuiZcashMultisigKeyWidgetsInit(void);
void GuiZcashMultisigKeyWidgetsDeInit(void);
void GuiZcashMultisigKeyVerifyPasswordSuccess(void);
void GuiZcashMultisigKeyPasswordErrorCount(void *param);

#endif /* _GUI_ZCASH_MULTISIG_KEY_WIDGETS_H */
#endif /* CYPHERPUNK_VERSION */
