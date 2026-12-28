#ifdef CYPHERPUNK_VERSION

#include "gui_zcash_multisig_key_widgets.h"

#include <stdint.h>

#include "account_manager.h"
#include "gui.h"
#include "gui_animating_qrcode.h"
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
    // Also releases the encoder the QR is animating from, so leaving the screen does not
    // leave a timer pumping fragments at a destroyed object.
    GuiAnimatingQRCodeDestroyTimer();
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
    // The password stays cached until `GuiGetZcashMultisigKeyUrData` has run: the UR is
    // built on the model thread, after this returns, and it needs the seed too.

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

/// Builds the `ur:bytes` carrying this device's `KEY_INFO` expression.
///
/// Runs on the model thread, which is why the password is still cached when it does. The
/// seed is re-derived here rather than held in a static between the two: the cached
/// password is what every other signing screen keeps alive, and a raw seed is not.
static UREncodeResult *GuiGetZcashMultisigKeyUrData(void)
{
    uint8_t seed[64] = {0};
    int len = GetCurrentAccountSeedLen();
    // NULL on a failed read, as `gui_btc.c` returns; the QR then reports a failure.
    UREncodeResult *result = NULL;
    if (GetAccountSeed(GetCurrentAccountIndex(), seed, SecretCacheGetPassword()) == SUCCESS_CODE) {
        result = zcash_multi_sig_key_info_by_ur(seed, len, 0, GetZcashNetworkType());
    }
    memset_s(seed, sizeof(seed), 0, sizeof(seed));
    ClearSecretCache();
    return result;
}

static void ShowKeyInfo(void)
{
    lv_obj_t *parent = g_pageWidget->contentZone;

    lv_obj_t *qrCont = GuiCreateContainerWithParent(parent, 408, 408);
    lv_obj_align(qrCont, LV_ALIGN_TOP_MID, 0, 0);
    lv_obj_set_style_bg_color(qrCont, WHITE_COLOR, LV_PART_MAIN);
    lv_obj_set_style_bg_opa(qrCont, LV_OPA_10 + LV_OPA_2, LV_PART_MAIN);
    lv_obj_set_style_radius(qrCont, 24, LV_PART_MAIN);

    // An animated UR rather than a bare string in a static QR: it is what the import
    // direction already speaks, so a coordinator can dispatch on the type instead of
    // guessing from the contents, and it survives an expression too long for one code.
    lv_obj_t *qrCodeCont = GuiCreateContainerWithParent(qrCont, 336, 336);
    lv_obj_align(qrCodeCont, LV_ALIGN_CENTER, 0, 0);
    GuiAnimatingQRCodeInitWithCustomSize(qrCodeCont, GuiGetZcashMultisigKeyUrData, true,
                                         336, 336, NULL);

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
