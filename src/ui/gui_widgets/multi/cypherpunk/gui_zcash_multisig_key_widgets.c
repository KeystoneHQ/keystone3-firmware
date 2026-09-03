#ifdef CYPHERPUNK_VERSION

#include "gui_zcash_multisig_key_widgets.h"

#include <stdint.h>

#include "account_manager.h"
#include "gui.h"
#include "gui_button.h"
#include "gui_fullscreen_mode.h"
#include "gui_hintbox.h"
#include "gui_keyboard.h"
#include "gui_keyboard_hintbox.h"
#include "gui_page.h"
#include "gui_status_bar.h"
#include "gui_views.h"
#include "gui_zcash.h"
#include "keystore.h"
#include "librust_c.h"
#include "secret_cache.h"
#include "user_memory.h"

static PageWidget_t *g_pageWidget = NULL;
static KeyboardWidget_t *g_keyboardWidget = NULL;
static lv_obj_t *g_noticeWindow = NULL;
static char *g_keyInfo = NULL;

static void ShowKeyInfo(void);

/// Builds the fullscreen copy of the QR when it is tapped.
static lv_obj_t *CreateKeyInfoQRCode(lv_obj_t *parent, uint16_t w, uint16_t h)
{
    lv_obj_t *qrcode = lv_qrcode_create(parent, w, BLACK_COLOR, WHITE_COLOR);
    lv_qrcode_update(qrcode, g_keyInfo, g_keyInfo == NULL ? 0 : strnlen_s(g_keyInfo, 512));
    return qrcode;
}

void GuiZcashMultisigKeyWidgetsInit(void)
{
    g_pageWidget = CreatePageWidget();
    SetMidBtnLabel(g_pageWidget->navBarWidget, NVS_BAR_MID_LABEL, _("multi_signature_title"));
    SetNavBarLeftBtn(g_pageWidget->navBarWidget, NVS_BAR_RETURN, CloseCurrentViewHandler, NULL);

    // The expression is derived from the seed, because ZIP 48 keys live under `m/48'` —
    // outside anything the Zcash UFVK covers — so this needs the password before it can
    // show anything.
    g_keyboardWidget = GuiCreateKeyboardWidget(g_pageWidget->contentZone);
    SetKeyboardWidgetSelf(g_keyboardWidget, &g_keyboardWidget);
    static uint16_t sig = SIG_MULTISIG_WALLET_IMPORT_VERIFY_PASSWORD;
    SetKeyboardWidgetSig(g_keyboardWidget, &sig);
}

void GuiZcashMultisigKeyWidgetsDeInit(void)
{
    GuiFullscreenModeCleanUp();
    if (g_keyboardWidget != NULL) {
        GuiDeleteKeyboardWidget(g_keyboardWidget);
        g_keyboardWidget = NULL;
    }
    GUI_DEL_OBJ(g_noticeWindow);
    if (g_pageWidget != NULL) {
        DestroyPageWidget(g_pageWidget);
        g_pageWidget = NULL;
    }
    if (g_keyInfo != NULL) {
        SRAM_FREE(g_keyInfo);
        g_keyInfo = NULL;
    }
    ClearSecretCache();
}

void GuiZcashMultisigKeyVerifyPasswordSuccess(void)
{
    uint8_t seed[64] = {0};
    int len = GetCurrentAccountSeedLen();
    // A failed read leaves `seed` zeroed; deriving from it would show a key nobody holds.
    SimpleResponse_c_char *response = NULL;
    if (GetAccountSeed(GetCurrentAccountIndex(), seed, SecretCacheGetPassword()) == SUCCESS_CODE) {
        response = zcash_multi_sig_key_info(seed, len, 0, GetZcashNetworkType());
    }
    memset_s(seed, sizeof(seed), 0, sizeof(seed));
    ClearSecretCache();

    GuiDeleteKeyboardWidget(g_keyboardWidget);

    if (response == NULL || response->error_code != 0) {
        if (response != NULL) {
            free_simple_response_c_char(response);
        }
        g_noticeWindow = GuiCreateErrorCodeWindow(ERR_MULTISIG_WALLET_CONFIG_INVALID,
                         &g_noticeWindow, (ErrorWindowCallback)GuiCloseCurrentWorkingView);
        return;
    }

    size_t keyLen = strnlen_s(response->data, 512) + 1;
    g_keyInfo = SRAM_MALLOC(keyLen);
    strcpy_s(g_keyInfo, keyLen, response->data);
    free_simple_response_c_char(response);

    ShowKeyInfo();
}

static void ShowKeyInfo(void)
{
    lv_obj_t *parent = g_pageWidget->contentZone;

    lv_obj_t *qrCont = GuiCreateContainerWithParent(parent, 408, 408);
    lv_obj_align(qrCont, LV_ALIGN_TOP_MID, 0, 0);
    lv_obj_set_style_bg_color(qrCont, WHITE_COLOR, LV_PART_MAIN);
    lv_obj_set_style_bg_opa(qrCont, LV_OPA_10 + LV_OPA_2, LV_PART_MAIN);
    lv_obj_set_style_radius(qrCont, 24, LV_PART_MAIN);

    lv_obj_t *qrCode = lv_qrcode_create(qrCont, 336, BLACK_COLOR, WHITE_COLOR);
    lv_obj_align(qrCode, LV_ALIGN_CENTER, 0, 0);
    lv_qrcode_update(qrCode, g_keyInfo, strnlen_s(g_keyInfo, 512));
    lv_obj_add_flag(qrCode, LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_event_cb(qrCode, GuiFullscreenModeHandler, LV_EVENT_CLICKED, NULL);
    GuiFullscreenModeInit(480, 800, WHITE_COLOR);
    GuiFullscreenModeCreateObject(CreateKeyInfoQRCode, 420, 420);

    // The text as well as the QR: a coordinator may want it pasted rather than scanned.
    lv_obj_t *label = GuiCreateIllustrateLabel(parent, g_keyInfo);
    lv_obj_set_width(label, 408);
    lv_label_set_long_mode(label, LV_LABEL_LONG_WRAP);
    lv_obj_align(label, LV_ALIGN_TOP_MID, 0, 424);
}

void GuiZcashMultisigKeyPasswordErrorCount(void *param)
{
    PasswordVerifyResult_t *passwordVerifyResult = (PasswordVerifyResult_t *)param;
    GuiShowErrorNumber(g_keyboardWidget, passwordVerifyResult);
}

#endif /* CYPHERPUNK_VERSION */
