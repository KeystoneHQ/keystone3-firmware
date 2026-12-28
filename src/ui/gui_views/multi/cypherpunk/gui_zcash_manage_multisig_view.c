#ifdef CYPHERPUNK_VERSION

#include "gui_obj.h"
#include "gui_resource.h"
#include "gui_views.h"
#include "gui_status_bar.h"
#include "gui_lock_widgets.h"
#include "gui_model.h"
#include "gui_zcash_manage_multisig_widgets.h"

int32_t GuiZcashManageMultisigViewEventProcess(void *self, uint16_t usEvent, void *param,
        uint16_t usLen)
{
    GUI_ASSERT(g_zcashManageMultisigView.isActive);

    switch (usEvent) {
    case GUI_EVENT_OBJ_INIT:
        GuiZcashManageMultisigWidgetsInit();
        break;
    case GUI_EVENT_OBJ_DEINIT:
        GuiZcashManageMultisigWidgetsDeInit();
        break;
    case GUI_EVENT_REFRESH:
        GuiZcashManageMultisigWidgetsRefresh();
        break;
    // Deleting a wallet asks for the password, because losing one is not something a
    // passer-by should be able to do to an unlocked device.
    case SIG_VERIFY_PASSWORD_PASS:
        if (param != NULL) {
            uint16_t sig = *(uint16_t *)param;
            if (sig == SIG_LOCK_VIEW_SCREEN_GO_HOME_PASS) {
                GuiLockScreenToHome();
                return SUCCESS_CODE;
            }
        }
        GuiZcashManageMultisigVerifyPasswordSuccess();
        break;
    case SIG_VERIFY_PASSWORD_FAIL:
        if (param == NULL) {
            return ERR_GUI_ERROR;
        }
        if (*(uint16_t *)((PasswordVerifyResult_t *)param)->signal == SIG_LOCK_VIEW_SCREEN_GO_HOME_PASS) {
            GuiLockScreenPassCode(false);
            GuiLockScreenErrorCount(param);
            break;
        }
        GuiZcashManageMultisigPasswordErrorCount(param);
        break;
    default:
        return ERR_GUI_UNHANDLED;
    }
    return SUCCESS_CODE;
}

GUI_VIEW g_zcashManageMultisigView = {
    .id = SCREEN_ZCASH_MANAGE_MULTISIG,
    .previous = NULL,
    .isActive = false,
    .optimization = false,
    .pEvtHandler = GuiZcashManageMultisigViewEventProcess,
};

#endif /* CYPHERPUNK_VERSION */
