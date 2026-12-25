#include "gui.h"
#include "gui_obj.h"
#include "gui_views.h"
#include "gui_enter_passcode.h"
#include "gui_status_bar.h"
#include "gui_model.h"
#include "gui_transaction_detail_widgets.h"
#include "gui_status_bar.h"
#include "gui_hintbox.h"
#include "gui_analyze.h"
#include "gui_button.h"
#include "gui_qr_code.h"
#include "secret_cache.h"
#include "qrdecode_task.h"
#include "gui_chain.h"
#include "assert.h"
#include "gui_web_auth_widgets.h"
#include "gui_qr_hintbox.h"
#include "motor_manager.h"
#include "gui_lock_widgets.h"
#include "screen_manager.h"
#include "fingerprint_process.h"
#include "gui_fullscreen_mode.h"
#include "gui_keyboard_hintbox.h"
#include "gui_page.h"
#include "account_manager.h"
#include "gui_pending_hintbox.h"
#include "general/eapdu_services/service_resolve_ur.h"
#ifdef WEB3_VERSION
#include "gui_eth.h"
#include "gui_sui.h"
#include "gui_ton.h"
#include "gui_ar.h"
#endif
#ifndef COMPILE_SIMULATOR
#include "keystore.h"

#else
#define FP_SUCCESS_CODE 0
#define RECOGNIZE_UNLOCK 0
#define RECOGNIZE_OPEN_SIGN 1
#define RECOGNIZE_SIGN 2

#define NO_ENCRYPTION 0
#define AES_KEY_ENCRYPTION 1
#define RESET_AES_KEY_ENCRYPTION 2
#define FINGERPRINT_EN_SING_ERR_TIMES (5)
#define FINGERPRINT_RESPONSE_MSG_LEN (23)
#define FINGERPRINT_RESPONSE_DEFAULT_TIMEOUT (0xFF)
#define FINGERPRINT_SING_ERR_TIMES (3)
#define FINGERPRINT_SING_DISABLE_ERR_TIMES (15)
#endif

#define QRCODE_CONFIRM_SIGN_PROCESS 66
#define FINGER_SIGN_MAX_COUNT 5

static ViewType g_viewType;
static uint8_t g_chainType = CHAIN_BUTT;
static PageWidget_t *g_pageWidget;
static KeyboardWidget_t *g_keyboardWidget = NULL;

static lv_obj_t *g_fingerSingContainer = NULL;
static lv_obj_t *g_fpErrorImg = NULL;
static lv_obj_t *g_fpErrorLabel = NULL;
static uint32_t g_fingerSignCount = FINGER_SIGN_MAX_COUNT;
static uint32_t g_fingerSignErrCount = 0;
static lv_timer_t *g_fpRecognizeTimer;
static lv_obj_t *g_parseErrorHintBox = NULL;
static bool g_needSign = true;
static lv_obj_t *g_signSlider = NULL;
#ifndef BTC_ONLY
// Set once this review sends its reply over USB. The send releases the request, and the pullout
// signal comes 200 ms after the cable is pulled, so the request alone can't say to lock.
static bool g_usbReplySent = false;
static lv_timer_t *g_usbReplyTimer = NULL;
#endif

typedef enum {
    TRANSACTION_MODE_QR_CODE = 0,
    TRANSACTION_MODE_USB,
} TransactionMode;

static TransactionType g_transactionType = TRANSACTION_TYPE_NORMAL;
static void GuiTransactionDetailNavBarInit();
static void CheckSliderProcessHandler(lv_event_t *e);
static void SignByPasswordCb(bool cancel);
static void SignByPasswordCbHandler(lv_event_t *e);
static void CloseContHandler(lv_event_t *e);
static void SignByFinger(void);
static void RecognizeFailHandler(lv_timer_t *timer);
static bool GuiCheckIsTransactionSign(void);
static void TransactionGoToHomeViewHandler(lv_event_t *e);
static void ThrowError(int32_t errorCode);

#ifndef BTC_ONLY
static TransactionMode GetCurrentTransactionMode(void);
static TransactionMode GetCurrentTransactionMode(void)
{
    uint16_t requestID = GetCurrentUSParsingRequestID();
    if (requestID != 0xFFFF) {
        return TRANSACTION_MODE_USB;
    }
    return TRANSACTION_MODE_QR_CODE;
}

void GuiTransactionUsbPullout(void)
{
    if (g_usbReplySent || GetCurrentTransactionMode() == TRANSACTION_MODE_USB) {
        GuiDeleteKeyboardWidget(g_keyboardWidget);
        ClearUSBRequestId();
        static uint16_t signal = SIG_LOCK_VIEW_VERIFY_PIN;
        GuiCloseToTargetView(&g_homeView);
        GuiLockScreenUpdatePurpose(LOCK_SCREEN_PURPOSE_UNLOCK);
        GuiEmitSignal(SIG_LOCK_VIEW_SCREEN_ON_VERIFY, &signal, sizeof(signal));
        if (GuiNeedFpRecognize()) {
            FpRecognize(RECOGNIZE_UNLOCK);
        }
    }
}

/// Stops the USB reply's timer and pending box, and lets the device lock again.
static void StopUsbReply(void)
{
    if (g_usbReplyTimer != NULL) {
        lv_timer_del(g_usbReplyTimer);
        g_usbReplyTimer = NULL;
        GuiPendingHintBoxRemove();
    }
    SetPageLockScreen(true);
}

/// Handles the end of the USB reply. If USB went down, it locks as the pullout handler does,
/// since a full UI queue can drop the pullout signal.
static void EndUsbReply(URResultSendState_t state)
{
    StopUsbReply();
    if (state == UR_RESULT_SEND_USB_LOST) {
        GuiTransactionUsbPullout();
    }
}

/// Drops the USB reply and closes the review behind the lock screen. Locking that started just
/// before the reply held it off still sleeps and closes USB, so the reply can't finish.
static void DropUsbReplyUnderLock(void)
{
    StopUsbReply();
    CancelURResultSend();
    ClearUSBRequestId();
    GuiCloseToTargetView(&g_homeView);
}

/// Sends the next frames of the USB reply.
static void UsbReplyTimerHandler(lv_timer_t *timer)
{
    if (GuiLockScreenIsTop()) {
        DropUsbReplyUnderLock();
        return;
    }
    URResultSendState_t state = StepURResultSend();
    if (state != UR_RESULT_SEND_RUNNING) {
        EndUsbReply(state);
    }
}

/// Sends a USB reply from this task through a timer, so the task keeps handling its queue during
/// the seconds a large reply takes.
static void StartUsbReply(const char *data, StatusEnum status)
{
    g_usbReplySent = true;
    // Locking would sleep mid-send and drop the reply, so hold it off until the send ends.
    SetPageLockScreen(false);
    if (GuiLockScreenIsTop()) {
        DropUsbReplyUnderLock();
        return;
    }
    URResultSendState_t state = StartURResultSend(data, strlen(data), GetCurrentUSParsingRequestID(), status);
    if (state != UR_RESULT_SEND_RUNNING) {
        EndUsbReply(state);
        return;
    }
    GuiPendingHintBoxOpen(_("Pending"), NULL);
    g_usbReplyTimer = lv_timer_create(UsbReplyTimerHandler, EAPDU_FRAME_INTERVAL_MS, NULL);
}
#endif

static void TransactionGoToHomeViewHandler(lv_event_t *e)
{
#ifndef BTC_ONLY
    if (GetCurrentTransactionMode() == TRANSACTION_MODE_USB) {
        const char *data = "UR parsing rejected";
        HandleURResultViaUSBAsyncFunc(data, strlen(data), GetCurrentUSParsingRequestID(), PRS_PARSING_REJECTED);
    }
#endif
    CloseQRTimer();
    GuiCloseToTargetView(&g_homeView);
}

void GuiSetCurrentTransactionType(TransactionType t)
{
    g_transactionType = t;
}

TransactionType GuiGetCurrentTransactionType()
{
    return g_transactionType;
}

void GuiSetCurrentTransactionNeedSign(bool flag)
{
    g_needSign = flag;
}

bool GuiGetCurrentTransactionNeedSign()
{
    return g_needSign;
}

static void GuiBroadcastBtnHandler(lv_event_t *e)
{
    GuiTransactionDetailVerifyPasswordSuccess();
}

void *GuiCreateBroadcastBtn(lv_obj_t *parent, lv_event_cb_t cb)
{
    lv_obj_t *btn = GuiCreateTextBtn(parent, _("Export Signed Transaction"));
    lv_obj_set_size(btn, 408, 66);
    lv_obj_align(btn, LV_ALIGN_BOTTOM_MID, 0, -24);
    lv_obj_add_event_cb(btn, GuiBroadcastBtnHandler, LV_EVENT_CLICKED, NULL);
    return btn;
}

void GuiTransactionDetailInit(uint8_t viewType)
{
    //assume the transaction is a normal one.
    //btc multisig will change g_transactionType when parsing transaction;
    g_transactionType = TRANSACTION_TYPE_NORMAL;
    g_viewType = viewType;
    g_chainType = ViewTypeToChainTypeSwitch(g_viewType);
    g_pageWidget = CreatePageWidget();
    g_needSign = true;
#ifndef BTC_ONLY
    g_usbReplySent = false;
#endif
    GuiTransactionDetailNavBarInit();
    g_signSlider = GuiCreateConfirmSlider(g_pageWidget->contentZone, CheckSliderProcessHandler);
    // A transaction must never be signable before parsing completes.
    lv_obj_add_state(g_signSlider, LV_STATE_DISABLED);
    lv_obj_set_style_bg_img_src(g_signSlider, &imgDenySign, LV_PART_KNOB);
    ParseTransaction(g_viewType);
    g_fingerSignCount = 0;
    GuiPendingHintBoxMoveToTargetParent(lv_scr_act());
}

void GuiTransactionDetailDeInit()
{
#ifdef WEB3_VERSION
    if (g_viewType == ArweaveTx || g_viewType == ArweaveMessage) {
        GuiArSetMessageAddress(NULL);
    }
#endif
    // for learn more hintbox in eth contract data block;
    if (GuiQRHintBoxIsActive()) {
        GuiQRHintBoxRemove();
    }
    GUI_DEL_OBJ(g_fingerSingContainer)
    GuiDeleteKeyboardWidget(g_keyboardWidget);
#ifndef BTC_ONLY
    if (g_usbReplyTimer != NULL) {
        StopUsbReply();
        CancelURResultSend();
    }
#endif
    if (g_pageWidget != NULL) {
        g_signSlider = NULL;
        DestroyPageWidget(g_pageWidget);
        g_pageWidget = NULL;
    }
    GuiTemplateClosePage();
}

//should get error cod here
void GuiTransactionParseFailed()
{
    g_needSign = false;
    if (g_signSlider != NULL) {
        lv_obj_add_state(g_signSlider, LV_STATE_DISABLED);
        lv_obj_set_style_bg_img_src(g_signSlider, &imgDenySign, LV_PART_KNOB);
    }
#ifndef BTC_ONLY
    if (GetCurrentTransactionMode() == TRANSACTION_MODE_USB) {
        const char *data = "UR parsing failed";
        HandleURResultViaUSBFunc(data, strlen(data), GetCurrentUSParsingRequestID(), PRS_PARSING_ERROR);
        return;
    }
#endif
    ThrowError(ERR_INVALID_QRCODE);
}

void GuiTransactionDetailRefresh(bool resumedFromLock)
{
#ifdef FEATURE_MONERO
    if (resumedFromLock && (g_viewType == XmrTxUnsigned || g_viewType == XmrOutput)) {
        GuiCloseToTargetView(&g_homeView);
        return;
    }
#else
    (void)resumedFromLock;
#endif

    // PassWordPinHintRefresh(g_keyboardWidget);
    GUI_DEL_OBJ(g_fingerSingContainer)
}

static void ThrowError(int32_t errorCode)
{
    g_parseErrorHintBox = GuiCreateErrorCodeWindow(
                              errorCode,
                              &g_parseErrorHintBox,
                              (ErrorWindowCallback)GuiCloseCurrentWorkingView);
}

void GuiTransactionDetailParseSuccess(void *param)
{
    SetParseTransactionResult(param);
#ifdef WEB3_VERSION
    if (g_viewType == IotaTx) {
        PtrT_TransactionParseResult_DisplayIotaIntentData result =
            (PtrT_TransactionParseResult_DisplayIotaIntentData)param;
        if (result != NULL && result->data != NULL &&
                GetIotaIsMessage(NULL, result->data)) {
            SetCoinWallet(g_pageWidget->navBarWidget, g_chainType,
                          _("transaction_parse_confirm_message"));
        }
    } else if (g_viewType == AptosTx) {
        PtrT_TransactionParseResult_DisplayAptosTx result =
            (PtrT_TransactionParseResult_DisplayAptosTx)param;
        if (result->data == NULL || result->data->detail == NULL || result->data->detail[0] == '\0') {
            GuiTransactionParseFailed();
            return;
        }
        if (result->data->is_msg) {
            SetCoinWallet(g_pageWidget->navBarWidget, g_chainType,
                          _("transaction_parse_confirm_message"));
        }
    }
#endif
    void *detailPage = GuiTemplateReload(g_pageWidget->contentZone, g_viewType);
#ifdef WEB3_VERSION
    if ((g_viewType == AptosTx || g_viewType == SuiSignMessageHash || g_viewType == IotaSignMessageHash ||
         g_viewType == TonTx || g_viewType == TonSignProof) && detailPage == NULL) {
        GuiTransactionParseFailed();
        return;
    }
#else
    (void)detailPage;
#endif
    if (g_signSlider == NULL) {
        return;
    }
    if (!g_needSign) {
        lv_obj_add_state(g_signSlider, LV_STATE_DISABLED);
        lv_obj_add_flag(lv_obj_get_parent(g_signSlider), LV_OBJ_FLAG_HIDDEN);
        lv_obj_t *notice = GuiCreateIllustrateLabel(g_pageWidget->contentZone, "Nothing to sign");
        lv_obj_align(notice, LV_ALIGN_BOTTOM_MID, 0, -42);
        return;
    }
    bool isCanSign = GuiCheckIsTransactionSign();
    if (!isCanSign) {
        lv_obj_add_state(g_signSlider, LV_STATE_DISABLED);
        lv_obj_set_style_bg_img_src(g_signSlider, &imgDenySign, LV_PART_KNOB);
    } else {
        lv_obj_clear_state(g_signSlider, LV_STATE_DISABLED);
        lv_obj_set_style_bg_img_src(g_signSlider, &imgConfirmSlider, LV_PART_KNOB);
    }
}

void GuiTransactionDetailVerifyPasswordSuccess(void)
{
#ifdef WEB3_VERSION
    if ((g_viewType == SuiSignMessageHash && !GuiSuiHashReviewReady()) ||
            (g_viewType == IotaSignMessageHash && !GuiIotaHashReviewReady()) ||
            ((g_viewType == TonTx || g_viewType == TonSignProof) && !GuiTonReviewCanSign())) {
        return;
    }
#endif
    if (!g_needSign) {
        return;
    }
    GUI_DEL_OBJ(g_fingerSingContainer)
    GuiDeleteKeyboardWidget(g_keyboardWidget);
#ifdef BTC_ONLY
    if (g_transactionType == TRANSACTION_TYPE_BTC_MULTISIG) {
        printf("transaction type is btc multisig\r\n");
        GuiFrameOpenView(&g_multisigTransactionSignatureView);
    }
#else
    if (GetCurrentTransactionMode() == TRANSACTION_MODE_USB) {
        // A second approval while the reply is still sending would sign and send again.
        if (g_usbReplyTimer != NULL) {
            return;
        }
        GenerateUR func = GetSingleUrGenerator(g_viewType);
        if (func == NULL) {
            return;
        }
        UREncodeResult *urResult = func();
        if (urResult == NULL) {
            const char *data = "Signing failed";
            HandleURResultViaUSBFunc(data, strlen(data), GetCurrentUSParsingRequestID(), PRS_PARSING_ERROR);
            return;
        }
        // A signed PCZT needs far more than the 48 packets the USB driver queues, and only the
        // USB task frees them, so the USB task can't wait for room. Send it from this task.
        if (g_viewType == ZcashTx) {
            bool isSigned = urResult->error_code == 0;
            StartUsbReply(isSigned ? urResult->data : urResult->error_message, isSigned ? RSP_SUCCESS_CODE : PRS_PARSING_ERROR);
        } else if (urResult->error_code == 0) {
            HandleURResultViaUSBAsyncFunc(urResult->data, strlen(urResult->data), GetCurrentUSParsingRequestID(), RSP_SUCCESS_CODE);
        } else {
            HandleURResultViaUSBAsyncFunc(urResult->error_message, strlen(urResult->error_message), GetCurrentUSParsingRequestID(), PRS_PARSING_ERROR);
        }
        free_ur_encode_result(urResult);
        return;
    }
#endif
    if (g_transactionType == TRANSACTION_TYPE_NORMAL) {
        GuiFrameOpenViewWithParam(&g_transactionSignatureView, &g_viewType, sizeof(g_viewType));
    }
}

void GuiSignVerifyPasswordErrorCount(void *param)
{
    PasswordVerifyResult_t *passwordVerifyResult = (PasswordVerifyResult_t *)param;
    if (passwordVerifyResult->errorCount == MAX_CURRENT_PASSWORD_ERROR_COUNT_SHOW_HINTBOX) {
#ifndef BTC_ONLY
        if (GetCurrentTransactionMode() == TRANSACTION_MODE_USB) {
            const char *data = "Please try again after unlocking";
            HandleURResultViaUSBAsyncFunc(data, strlen(data), GetCurrentUSParsingRequestID(), PRS_PARSING_VERIFY_PASSWORD_ERROR);
        }
#endif
    }
    GuiShowErrorNumber(g_keyboardWidget, passwordVerifyResult);
}

void GuiSignDealFingerRecognize(void *param)
{
    uint8_t errCode = *(uint8_t *)param;
    static uint16_t passCodeType = SIG_SIGN_TRANSACTION_WITH_PASSWORD;
    if (g_fingerSingContainer == NULL) {
        return;
    }
    if (errCode == FP_SUCCESS_CODE) {
        lv_img_set_src(g_fpErrorImg, &imgYellowFinger);
        GuiModelVerifyAccountPassWord(&passCodeType);
        g_fingerSignErrCount = 0;
    } else {
        g_fingerSignErrCount++;
        g_fingerSignCount++;
        if (g_fpErrorLabel != NULL && lv_obj_has_flag(g_fpErrorLabel, LV_OBJ_FLAG_HIDDEN)) {
            lv_obj_clear_flag(g_fpErrorLabel, LV_OBJ_FLAG_HIDDEN);
        }
        lv_img_set_src(g_fpErrorImg, &imgRedFinger);
        printf("g_fingerSingCount is %d\n", (int)g_fingerSignCount);
        if (g_fingerSignCount < FINGERPRINT_SING_ERR_TIMES) {
            FpRecognize(RECOGNIZE_SIGN);
            g_fpRecognizeTimer = lv_timer_create(RecognizeFailHandler, 1000, NULL);
        } else {
            SignByPasswordCb(false);
        }
        printf("g_fingerSignErrCount.... = %d\n", (int)g_fingerSignErrCount);
        if (g_fingerSignErrCount >= FINGERPRINT_SING_DISABLE_ERR_TIMES) {
            for (int i = 0; i < 3; i++) {
                UpdateFingerSignFlag(i, false);
            }
        }
    }
}

void GuiClearQrcodeSignCnt(void)
{
    g_fingerSignErrCount = 0;
}

static void GuiTransactionDetailNavBarInit()
{
    SetNavBarLeftBtn(g_pageWidget->navBarWidget, NVS_BAR_RETURN, TransactionGoToHomeViewHandler, NULL);
#ifdef WEB3_VERSION
    if (IsMessageType(g_viewType)) {
        SetCoinWallet(g_pageWidget->navBarWidget, g_chainType, _("transaction_parse_confirm_message"));
    } else if (isTonSignProof(g_viewType)) {
        SetCoinWallet(g_pageWidget->navBarWidget, g_chainType, _("ton_sign_proof_title"));
    } else if (isCatalystVotingRegistration(g_viewType)) {
        SetCoinWallet(g_pageWidget->navBarWidget, g_chainType, _("catalyst_voting_registration"));
    } else if (g_viewType == SuiSignMessageHash || g_viewType == IotaSignMessageHash) {
        SetCoinWallet(g_pageWidget->navBarWidget, g_chainType, _("confirm_transaction_hash"));
    } else if (g_viewType == CardanoSignTxHash) {
        SetCoinWallet(g_pageWidget->navBarWidget, g_chainType, _("confirm_transaction_hash"));
#ifdef FEATURE_MONERO
    }  else if (g_viewType == XmrOutput) {
        SetCoinWallet(g_pageWidget->navBarWidget, g_chainType, _("confirm_txo_signing"));
#endif
    } else {
#endif
        SetCoinWallet(g_pageWidget->navBarWidget, g_chainType, NULL);
#ifdef WEB3_VERSION
    }
#endif
}

static void CheckSliderProcessHandler(lv_event_t *e)
{
    lv_event_code_t code = lv_event_get_code(e);
    if (code == LV_EVENT_RELEASED) {
        if (!g_needSign) {
            lv_slider_set_value(lv_event_get_target(e), 0, LV_ANIM_OFF);
            return;
        }
        int32_t value = lv_slider_get_value(lv_event_get_target(e));
        if (value >= QRCODE_CONFIRM_SIGN_PROCESS) {
            if ((GetCurrentAccountIndex() < 3) && GetFingerSignFlag() && g_fingerSignCount < 3) {
                SignByFinger();
            } else {
                SignByPasswordCb(false);
            }
            lv_slider_set_value(lv_event_get_target(e), 0, LV_ANIM_OFF);
        } else {
            lv_slider_set_value(lv_event_get_target(e), 0, LV_ANIM_ON);
        }
    }
}

static void SignByPasswordCb(bool cancel)
{
    GUI_DEL_OBJ(g_fingerSingContainer)
    if (cancel) {
        FpCancelCurOperate();
    }
    g_keyboardWidget = GuiCreateKeyboardWidget(g_pageWidget->contentZone);
    SetKeyboardWidgetSelf(g_keyboardWidget, &g_keyboardWidget);
    static uint16_t sig = SIG_SIGN_TRANSACTION_WITH_PASSWORD;
    SetKeyboardWidgetSig(g_keyboardWidget, &sig);
}

static void SignByPasswordCbHandler(lv_event_t *e)
{
    SignByPasswordCb(true);
}

static void CloseContHandler(lv_event_t *e)
{
    GUI_DEL_OBJ(g_fingerSingContainer)
}

static void SignByFinger(void)
{
    GUI_DEL_OBJ(g_fingerSingContainer)

    g_fingerSingContainer = GuiCreateHintBox(428);
    lv_obj_t *cont = g_fingerSingContainer;
    lv_obj_t *label = GuiCreateNoticeLabel(cont, _("scan_qr_code_sign_fingerprint_verify_fingerprint"));
    lv_obj_align(label, LV_ALIGN_DEFAULT, 36, 402);

    lv_obj_t *button = GuiCreateImgButton(cont, &imgClose, 64, CloseContHandler, cont);
    lv_obj_align(button, LV_ALIGN_DEFAULT, 384, 394);

    g_fpErrorImg = GuiCreateImg(cont, &imgYellowFinger);
    lv_obj_align(g_fpErrorImg, LV_ALIGN_BOTTOM_MID, 0, -178);

    lv_obj_t *arc = GuiCreateArc(cont);
    lv_obj_set_style_arc_opa(arc, LV_OPA_10, LV_PART_MAIN);
    lv_obj_align(arc, LV_ALIGN_BOTTOM_MID, 0, -154);

    g_fpErrorLabel = GuiCreateIllustrateLabel(cont, _("scan_qr_code_sign_unsigned_content_fingerprint_failed_desc"));
    lv_obj_set_style_text_color(g_fpErrorLabel, RED_COLOR, LV_PART_MAIN);
    lv_obj_align(g_fpErrorLabel, LV_ALIGN_BOTTOM_MID, 0, -100);
    lv_obj_add_flag(g_fpErrorLabel, LV_OBJ_FLAG_HIDDEN);

    button = GuiCreateImgLabelAdaptButton(cont, _("enter_passcode"), &imgLockedLock, SignByPasswordCbHandler, cont);
    lv_obj_align(button, LV_ALIGN_BOTTOM_MID, 0, -27);
    FpRecognize(RECOGNIZE_SIGN);
}

static void RecognizeFailHandler(lv_timer_t *timer)
{
    if (g_fingerSingContainer != NULL) {
        lv_img_set_src(g_fpErrorImg, &imgYellowFinger);
        lv_obj_add_flag(g_fpErrorLabel, LV_OBJ_FLAG_HIDDEN);
    }
    lv_timer_del(timer);
    g_fpRecognizeTimer = NULL;
}

static bool GuiCheckIsTransactionSign(void)
{
#ifdef WEB3_VERSION
    if (g_viewType == SuiSignMessageHash) {
        return GuiSuiHashReviewReady();
    }
    if (g_viewType == IotaSignMessageHash) {
        return GuiIotaHashReviewReady();
    }
    if (g_viewType == TonTx || g_viewType == TonSignProof) {
        return GuiTonReviewCanSign();
    }
    if (GetEthPermitCantSign(NULL, NULL)) {
        return false;
    }
#endif
    return true;
}

bool supportBlindSigning(uint8_t viewType)
{
#ifdef WEB3_VERSION
    return viewType == SuiSignMessageHash || viewType == IotaSignMessageHash || viewType == CardanoSignTxHash;
#else
    return false;
#endif
}
