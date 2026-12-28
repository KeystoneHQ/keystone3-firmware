#ifdef CYPHERPUNK_VERSION

#include "gui_obj.h"
#include "gui_resource.h"
#include "gui_views.h"
#include "gui_status_bar.h"
#include "gui_lock_widgets.h"
#include "gui_model.h"
#include "gui_zcash_import_multisig_widgets.h"

int32_t GuiZcashImportMultisigViewEventProcess(void *self, uint16_t usEvent, void *param,
        uint16_t usLen)
{
    GUI_ASSERT(g_zcashImportMultisigView.isActive);

    switch (usEvent) {
    case GUI_EVENT_OBJ_INIT:
        GuiZcashImportMultisigWidgetsInit();
        break;
    case GUI_EVENT_OBJ_DEINIT:
        GuiZcashImportMultisigWidgetsDeInit();
        break;
    case SIG_VERIFY_PASSWORD_PASS:
        if (param != NULL) {
            uint16_t sig = *(uint16_t *)param;
            if (sig == SIG_LOCK_VIEW_SCREEN_GO_HOME_PASS) {
                GuiLockScreenToHome();
                return SUCCESS_CODE;
            }
        }
        GuiZcashImportMultisigVerifyPasswordSuccess();
        break;
    case SIG_VERIFY_PASSWORD_FAIL:
        if (param == NULL) {
            return ERR_GUI_ERROR;
        }
        // A wrong password entered on the lock screen shown above this view comes back
        // with the GO_HOME_PASS purpose; show the attempts there rather than on this
        // view's hidden keyboard, which would leave the lock screen stuck on
        // "Verifying". Mirrors the PASS case above.
        if (*(uint16_t *)((PasswordVerifyResult_t *)param)->signal == SIG_LOCK_VIEW_SCREEN_GO_HOME_PASS) {
            GuiLockScreenPassCode(false);
            GuiLockScreenErrorCount(param);
            break;
        }
        GuiZcashImportMultisigPasswordErrorCount(param);
        break;
    default:
        return ERR_GUI_UNHANDLED;
    }
    return SUCCESS_CODE;
}

GUI_VIEW g_zcashImportMultisigView = {
    .id = SCREEN_ZCASH_IMPORT_MULTISIG,
    .previous = NULL,
    .isActive = false,
    .optimization = false,
    .pEvtHandler = GuiZcashImportMultisigViewEventProcess,
};

#endif /* CYPHERPUNK_VERSION */
