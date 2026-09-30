#ifdef CYPHERPUNK_VERSION

#include "gui_zcash_import_multisig_widgets.h"

#include <stdint.h>
#include <stdio.h>

#include "account_manager.h"
#include "account_public_info.h"
#include "err_code.h"
#include "gui.h"
#include "gui_button.h"
#include "gui_hintbox.h"
#include "gui_keyboard.h"
#include "gui_keyboard_hintbox.h"
#include "gui_model.h"
#include "gui_page.h"
#include "gui_status_bar.h"
#include "gui_views.h"
#include "gui_zcash.h"
#include "keystore.h"
#include "librust_c.h"
#include "secret_cache.h"
#include "user_memory.h"
#include "zcash_multi_sig_wallet_manager.h"

static PageWidget_t *g_pageWidget = NULL;
static KeyboardWidget_t *g_keyboardWidget = NULL;
static lv_obj_t *g_noticeWindow = NULL;

/// The scanned wallet, alive only for this screen. The descriptor it is stored under is
/// re-emitted from the wallet rather than kept from the scan, so what the device holds is
/// the canonical form.
static ZcashMultiSigWallet *g_wallet = NULL;

/// Whether the wallet the user is confirming is to be written to flash, or held for
/// this session alone. Set by whichever button was pressed, and read once the password
/// has been entered — both routes need the seed, so both go through the keyboard.
static bool g_storeWallet = true;

static void GuiContent(lv_obj_t *parent);
static void GuiConfirmHandler(lv_event_t *e);
static void GuiUseOnceHandler(lv_event_t *e);
static void AskForPassword(void);
static void CloseWarningAndCurrentPageHandler(lv_event_t *e);

/// A descriptor carries no name, so give the wallet one from its policy. The user can
/// tell two wallets apart by their addresses until renaming exists.
static void DefaultWalletName(char *out, size_t outLen)
{
    uint8_t threshold = 0;
    uint8_t total = 0;
    if (zcash_multi_sig_wallet_policy(g_wallet, &threshold, &total)) {
        snprintf_s(out, outLen, "%u-of-%u", threshold, total);
    } else {
        snprintf_s(out, outLen, "%s", "Zcash multisig");
    }
}

void GuiSetZcashMultisigWalletDataByQRCode(URParseResult *urResult,
        URParseMultiResult *urMultiResult, bool multi)
{
    void *data = multi ? urMultiResult->data : urResult->data;
    g_wallet = import_zcash_multi_sig_wallet_by_ur(data, GetZcashNetworkType());
    CHECK_FREE_UR_RESULT(urResult, false);
    CHECK_FREE_UR_RESULT(urMultiResult, true);
}

/// The wallet's canonical descriptor. Caller frees with `free_simple_response_c_char`.
static SimpleResponse_c_char *WalletDescriptor(void)
{
    return zcash_multi_sig_wallet_descriptor(g_wallet, GetZcashNetworkType());
}

void GuiZcashImportMultisigWidgetsInit(void)
{
    g_pageWidget = CreatePageWidget();

    if (g_wallet == NULL) {
        g_noticeWindow = GuiCreateConfirmHintBox(&imgFailed,
                                                 _("scan_qr_code_error_invalid_qrcode"),
                                                 _("scan_qr_code_error_invalid_qrcode_desc"),
                                                 NULL, _("OK"), WHITE_COLOR_OPA20);
        lv_obj_add_event_cb(GuiGetHintBoxRightBtn(g_noticeWindow),
                            CloseWarningAndCurrentPageHandler, LV_EVENT_CLICKED, NULL);
        return;
    }

    GuiContent(g_pageWidget->contentZone);
    SetMidBtnLabel(g_pageWidget->navBarWidget, NVS_BAR_MID_LABEL,
                   _("import_multi_wallet_info_title"));
    SetNavBarLeftBtn(g_pageWidget->navBarWidget, NVS_BAR_RETURN, CloseCurrentViewHandler, NULL);
}

void GuiZcashImportMultisigWidgetsDeInit(void)
{
    if (g_pageWidget != NULL) {
        DestroyPageWidget(g_pageWidget);
        g_pageWidget = NULL;
    }
    if (g_keyboardWidget != NULL) {
        GuiDeleteKeyboardWidget(g_keyboardWidget);
        g_keyboardWidget = NULL;
    }
    GUI_DEL_OBJ(g_noticeWindow);
    if (g_wallet != NULL) {
        free_zcash_multi_sig_wallet(g_wallet);
        g_wallet = NULL;
    }
    ClearSecretCache();
}

static lv_obj_t *CreateField(lv_obj_t *parent, const char *label, const char *value,
                             lv_coord_t y)
{
    lv_obj_t *cont = GuiCreateContainerWithParent(parent, 408, 100);
    lv_obj_set_style_radius(cont, 24, LV_PART_MAIN);
    lv_obj_set_style_bg_color(cont, WHITE_COLOR_OPA12, LV_PART_MAIN);
    lv_obj_align(cont, LV_ALIGN_DEFAULT, 36, y);

    lv_obj_t *title = GuiCreateNoticeLabel(cont, label);
    lv_obj_align(title, LV_ALIGN_DEFAULT, 24, 16);
    lv_obj_t *body = GuiCreateIllustrateLabel(cont, (char *)value);
    lv_obj_set_width(body, 360);
    lv_obj_align(body, LV_ALIGN_DEFAULT, 24, 54);
    return cont;
}

static void GuiContent(lv_obj_t *parent)
{
    lv_obj_t *bgCont = GuiCreateContainerWithParent(parent, 480, 542);
    GuiAddObjFlag(bgCont, LV_OBJ_FLAG_SCROLLABLE | LV_OBJ_FLAG_CLICKABLE);

    uint8_t threshold = 0;
    uint8_t total = 0;
    char policy[32] = {0};
    if (zcash_multi_sig_wallet_policy(g_wallet, &threshold, &total)) {
        snprintf_s(policy, sizeof(policy), "%u of %u", threshold, total);
    }
    CreateField(bgCont, _("Policy"), policy, 0);

    // The first receive address is what a user can actually compare against the
    // coordinator, so it is the useful thing to show alongside the policy.
    SimpleResponse_c_char *address =
        zcash_multi_sig_wallet_address(g_wallet, false, 0, GetZcashNetworkType());
    CreateField(bgCont, _("Address"),
                address != NULL && address->error_code == 0 ? address->data : "", 116);
    if (address != NULL) {
        free_simple_response_c_char(address);
    }

    // Saving is the primary action, so it keeps the bottom position the single button
    // had. Using the wallet once sits above it: a signer who will not receive into this
    // wallet has no reason to spend a slot on it.
    lv_obj_t *btn = GuiCreateTextBtn(parent, _("Confirm"));
    lv_obj_add_event_cb(btn, GuiConfirmHandler, LV_EVENT_CLICKED, NULL);
    lv_obj_align(btn, LV_ALIGN_BOTTOM_MID, 0, -24);
    lv_obj_set_size(btn, 408, 66);

    lv_obj_t *useOnce = GuiCreateTextBtn(parent, _("Use Once"));
    lv_obj_set_style_bg_color(useOnce, WHITE_COLOR_OPA20, LV_PART_MAIN);
    lv_obj_add_event_cb(useOnce, GuiUseOnceHandler, LV_EVENT_CLICKED, NULL);
    lv_obj_align(useOnce, LV_ALIGN_BOTTOM_MID, 0, -102);
    lv_obj_set_size(useOnce, 408, 66);
}

static void CloseWarningAndCurrentPageHandler(lv_event_t *e)
{
    GUI_DEL_OBJ(g_noticeWindow);
    GuiCloseCurrentWorkingView();
}

/// The seed is needed to tell whether we hold one of the wallet's keys, so neither route
/// gets as far as accepting the wallet without the password.
static void AskForPassword(void)
{
    SimpleResponse_c_char *descriptor = WalletDescriptor();
    bool exists = descriptor != NULL && descriptor->error_code == 0 &&
                  ZcashMultiSigWalletByDescriptor(descriptor->data) != NULL;
    if (descriptor != NULL) {
        free_simple_response_c_char(descriptor);
    }
    if (exists) {
        g_noticeWindow = GuiCreateErrorCodeWindow(ERR_MULTISIG_WALLET_EXIST, &g_noticeWindow,
                         (ErrorWindowCallback)GuiCloseCurrentWorkingView);
        return;
    }
    g_keyboardWidget = GuiCreateKeyboardWidget(g_pageWidget->contentZone);
    SetKeyboardWidgetSelf(g_keyboardWidget, &g_keyboardWidget);
    static uint16_t sig = SIG_MULTISIG_WALLET_IMPORT_VERIFY_PASSWORD;
    SetKeyboardWidgetSig(g_keyboardWidget, &sig);
}

static void GuiConfirmHandler(lv_event_t *e)
{
    g_storeWallet = true;
    AskForPassword();
}

static void GuiUseOnceHandler(lv_event_t *e)
{
    g_storeWallet = false;
    AskForPassword();
}

void GuiZcashImportMultisigVerifyPasswordSuccess(void)
{
    uint8_t seed[64] = {0};
    int len = GetCurrentAccountSeedLen();
    GetAccountSeed(GetCurrentAccountIndex(), seed, SecretCacheGetPassword());

    // A wallet we hold no key for could never be signed for; refusing it here beats
    // letting the user discover that on the signing screen.
    bool ours = zcash_multi_sig_wallet_contains_seed(g_wallet, seed, len);
    memset_s(seed, sizeof(seed), 0, sizeof(seed));
    ClearSecretCache();

    if (!ours) {
        GuiDeleteKeyboardWidget(g_keyboardWidget);
        g_noticeWindow = GuiCreateErrorCodeWindow(ERR_MULTISIG_WALLET_NOT_MY_WALLET,
                         &g_noticeWindow, (ErrorWindowCallback)GuiCloseCurrentWorkingView);
        return;
    }

    char name[ZCASH_MULTI_SIG_NAME_MAX_LEN] = {0};
    DefaultWalletName(name, sizeof(name));
    SimpleResponse_c_char *descriptor = WalletDescriptor();
    int32_t addError = ERR_MULTISIG_WALLET_CONFIG_INVALID;
    bool accepted = descriptor != NULL && descriptor->error_code == 0;
    if (accepted) {
        // The wallet count bounds the flash region, so it bounds storing and not
        // holding: a wallet the device is only signing for costs no slot, and `Add`
        // reports `ERR_MULTISIG_WALLET_NO_ROOM` here when the list is full.
        accepted = (g_storeWallet
                    ? ZcashMultiSigWalletAdd(name, descriptor->data, GetZcashNetworkType(),
                                             &addError)
                    : ZcashMultiSigWalletAddForSession(name, descriptor->data,
                            GetZcashNetworkType(), &addError))
                   != NULL;
    }
    if (descriptor != NULL) {
        free_simple_response_c_char(descriptor);
    }
    if (!accepted) {
        GuiDeleteKeyboardWidget(g_keyboardWidget);
        g_noticeWindow = GuiCreateErrorCodeWindow(addError, &g_noticeWindow,
                         (ErrorWindowCallback)GuiCloseCurrentWorkingView);
        return;
    }

    GuiDeleteKeyboardWidget(g_keyboardWidget);
    GuiCloseCurrentWorkingView();
}

void GuiZcashImportMultisigPasswordErrorCount(void *param)
{
    PasswordVerifyResult_t *passwordVerifyResult = (PasswordVerifyResult_t *)param;
    GuiShowErrorNumber(g_keyboardWidget, passwordVerifyResult);
}

#endif /* CYPHERPUNK_VERSION */
