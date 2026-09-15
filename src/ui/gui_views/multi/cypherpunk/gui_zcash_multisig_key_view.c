#ifdef CYPHERPUNK_VERSION

#include "gui_animating_qrcode.h"
#include "gui_obj.h"
#include "gui_resource.h"
#include "gui_views.h"
#include "gui_status_bar.h"
#include "gui_lock_widgets.h"
#include "gui_model.h"
#include "gui_zcash_multisig_key_widgets.h"

int32_t GuiZcashMultisigKeyViewEventProcess(void *self, uint16_t usEvent, void *param,
        uint16_t usLen)
{
    GUI_ASSERT(g_zcashMultisigKeyView.isActive);

    switch (usEvent) {
    case GUI_EVENT_OBJ_INIT:
        GuiZcashMultisigKeyWidgetsInit();
        break;
    case GUI_EVENT_OBJ_DEINIT:
        GuiZcashMultisigKeyWidgetsDeInit();
        break;
    case SIG_VERIFY_PASSWORD_PASS:
        if (param != NULL) {
            uint16_t sig = *(uint16_t *)param;
            if (sig == SIG_LOCK_VIEW_SCREEN_GO_HOME_PASS) {
                GuiLockScreenToHome();
                return SUCCESS_CODE;
            }
        }
        GuiZcashMultisigKeyVerifyPasswordSuccess();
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
        GuiZcashMultisigKeyPasswordErrorCount(param);
        break;
    case SIG_BACKGROUND_UR_GENERATE_SUCCESS:
        GuiAnimantingQRCodeFirstUpdate((char *)param, usLen);
        break;
    case SIG_BACKGROUND_UR_UPDATE:
        GuiAnimatingQRCodeUpdate((char *)param, usLen);
        break;
    default:
        return ERR_GUI_UNHANDLED;
    }
    return SUCCESS_CODE;
}

GUI_VIEW g_zcashMultisigKeyView = {
    .id = SCREEN_ZCASH_MULTISIG_KEY,
    .previous = NULL,
    .isActive = false,
    .optimization = false,
    .pEvtHandler = GuiZcashMultisigKeyViewEventProcess,
};

#endif /* CYPHERPUNK_VERSION */
