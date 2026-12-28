#include "gui.h"
#include "gui_obj.h"
#include "gui_views.h"
#include "gui_enter_passcode.h"
#include "gui_status_bar.h"
#include "gui_model.h"
#include "gui_scan_widgets.h"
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
#include "gui_btc.h"
#include "gui_pending_hintbox.h"
#ifdef WEB3_VERSION
#include "gui_ar.h"
#endif
#ifdef BTC_ONLY
#include "gui_multisig_read_sdcard_widgets.h"
#endif

static void GuiScanNavBarInit();
static void GuiSetScanCorner(void);
static void ThrowError(int32_t errorCode);
static void GuiScanStart();
static void GuiScanResumeAfterError();

#if defined(BTC_ONLY) || defined(CYPHERPUNK_VERSION)
static bool IsViewTypeSupported(ViewType viewType, ViewType *viewTypeFilter, size_t filterSize)
{
    for (size_t i = 0; i < filterSize; i++) {
        if (viewType == viewTypeFilter[i]) {
            return true;
        }
    }
    return false;
}
#endif

#ifdef BTC_ONLY
static lv_obj_t *g_noticeWindow;
#endif

#ifdef CYPHERPUNK_VERSION
#define IsSlip39WalletNotSupported(viewType) (viewType == CHAIN_XMR)
#endif

static PageWidget_t *g_pageWidget;
static lv_obj_t *g_scanErrorHintBox = NULL;
static ViewType g_qrcodeViewType;
static uint8_t g_chainType = CHAIN_BUTT;
static ViewType g_viewTypeFilter[2] = {0xFF, 0xFF};

#ifdef CYPHERPUNK_VERSION
/// The next scan is the descriptor for a PCZT this view is still holding, and the check
/// resumes once it has been imported.
static bool g_zcashDescriptorPending = false;
/// Whether the descriptor offer has already been made for the PCZT in hand. Without it a
/// canceled import returns here, the check fails again, and the device asks forever.
static bool g_zcashDescriptorOffered = false;

static void ZcashScanDescriptorHandler(lv_event_t *e);
static bool ZcashOfferDescriptorScan(int32_t errorCode);
#endif

void GuiScanInit(void *param, uint16_t len)
{
    for (int i = 0; i < NUMBER_OF_ARRAYS(g_viewTypeFilter); i++) {
        g_viewTypeFilter[i] = 0xFF;
    }
    if (param != NULL) {
        uint16_t copyLen = len > (uint16_t)sizeof(g_viewTypeFilter) ? (uint16_t)sizeof(g_viewTypeFilter) : len;
        memcpy_s(g_viewTypeFilter, sizeof(g_viewTypeFilter), param, copyLen);
        for (int i = 0; i < NUMBER_OF_ARRAYS(g_viewTypeFilter); i++) {
            printf("g_viewTypeFilter %d = %d\n", i, g_viewTypeFilter[i]);
        }
    }
    if (g_pageWidget != NULL) {
        DestroyPageWidget(g_pageWidget);
        g_pageWidget = NULL;
    }
    g_pageWidget = CreatePageWidget();
    GuiScanNavBarInit();
}

void GuiScanDeInit()
{
    for (int i = 0; i < NUMBER_OF_ARRAYS(g_viewTypeFilter); i++) {
        g_viewTypeFilter[i] = 0xFF;
    }
    if (g_pageWidget != NULL) {
        DestroyPageWidget(g_pageWidget);
        g_pageWidget = NULL;
    }
#ifdef BTC_ONLY
    GUI_DEL_OBJ(g_noticeWindow);
#endif

    SetPageLockScreen(true);
}

void GuiScanRefresh()
{
    SetPageLockScreen(false);
#ifdef CYPHERPUNK_VERSION
    // Reached by popping the descriptor import, not by arriving at the scanner. The PCZT
    // is still held in `gui_zcash.c`, so re-run the check against it rather than asking
    // the user to scan a transaction they have already scanned.
    if (g_zcashDescriptorPending) {
        g_zcashDescriptorPending = false;
        GuiModelCheckTransaction(g_qrcodeViewType);
        return;
    }
#endif
    GuiScanStart();
}

void GuiScanResult(bool result, void *param)
{
    if (result) {
        UrViewType_t urViewType = *(UrViewType_t *)param;
        g_qrcodeViewType = urViewType.viewType;
#ifdef CYPHERPUNK_VERSION
        if (g_qrcodeViewType == ZcashAddressCheck &&
                (g_pageWidget == NULL || !GuiCheckIfTopView(&g_scanView) || GuiLockScreenIsTop())) {
            return;
        }
        if (g_viewTypeFilter[0] != 0xFF &&
                !IsViewTypeSupported(g_qrcodeViewType, g_viewTypeFilter, NUMBER_OF_ARRAYS(g_viewTypeFilter))) {
            ThrowError(ERR_INVALID_QRCODE);
            return;
        }
        if (g_qrcodeViewType == ZcashAddressCheck) {
            GuiCloseCurrentWorkingView();
            const ZcashAddressScanResult_t *scanResult = param;
            GuiFrameOpenViewWithParam(&g_zcashVerifyResultView, (void *)scanResult->address,
                                      sizeof(scanResult->address));
            return;
        }
#endif
#ifdef BTC_ONLY
        if (g_viewTypeFilter[0] != 0xFF) {
            if (!IsViewTypeSupported(g_qrcodeViewType, g_viewTypeFilter, NUMBER_OF_ARRAYS(g_viewTypeFilter))) {
                g_scanErrorHintBox = GuiCreateErrorCodeWindow(ERR_MULTISIG_WALLET_CONFIG_INVALID, &g_scanErrorHintBox, GuiScanResumeAfterError);
                return;
            }
        }
#endif
#ifdef CYPHERPUNK_VERSION
        // While a PCZT waits for its descriptor, nothing else is any use here, and a
        // second transaction would displace the one being signed. `g_viewTypeFilter` is
        // set from `GuiScanInit`'s parameter, which this view is past, so the constraint
        // has to be applied directly.
        if (g_zcashDescriptorPending && g_qrcodeViewType != ZcashMultisigWalletImport) {
            g_scanErrorHintBox = GuiCreateErrorCodeWindow(ERR_MULTISIG_WALLET_CONFIG_INVALID,
                                 &g_scanErrorHintBox, GuiScanResumeAfterError);
            return;
        }
        // A newly scanned transaction has not been offered a descriptor, whatever was
        // offered for the last one.
        if (g_qrcodeViewType == ZcashTx) {
            g_zcashDescriptorOffered = false;
        }
#endif
        g_chainType = ViewTypeToChainTypeSwitch(g_qrcodeViewType);
#ifdef CYPHERPUNK_VERSION
        // Not a chain based transaction, e.g. WebAuth
        if (GetMnemonicType() == MNEMONIC_TYPE_SLIP39) {
            //we don't support ADA & XMR in Slip39 Wallet;
            if (IsSlip39WalletNotSupported(g_chainType)) {
                ThrowError(ERR_INVALID_QRCODE);
                return;
            }
        }
#endif
        if (g_chainType == CHAIN_BUTT) {
            if (g_qrcodeViewType == WebAuthResult) {
                GuiCloseCurrentWorkingView();
                GuiFrameOpenView(&g_webAuthResultView);
            }
#ifdef WEB3_VERSION
            if (g_qrcodeViewType == KeyDerivationRequest) {
                if (!GuiCheckIfTopView(&g_homeView)) {
                    GuiCloseCurrentWorkingView();
                }
                GuiFrameOpenViewWithParam(&g_keyDerivationRequestView, NULL, 0);
            }
            if (g_qrcodeViewType == DeriveContextHashRequest) {
                if (!GuiCheckIfTopView(&g_homeView)) {
                    GuiCloseCurrentWorkingView();
                }
                GuiFrameOpenViewWithParam(&g_deriveContextHashRequestView, NULL, 0);
            }
#endif

#ifdef CYPHERPUNK_VERSION
            if (g_qrcodeViewType == ZcashMultisigWalletImport) {
                // With a PCZT waiting, the scan view has to stay on the stack: the
                // import's own exits all pop back to whoever opened it, and this view's
                // refresh is what resumes the check.
                if (!g_zcashDescriptorPending) {
                    GuiCloseCurrentWorkingView();
                }
                GuiFrameOpenView(&g_zcashImportMultisigView);
                return;
            }
#endif

#ifdef BTC_ONLY
            if (g_qrcodeViewType == MultisigWalletImport) {
                GuiCloseCurrentWorkingView();
                GuiFrameOpenView(&g_importMultisigWalletInfoView);
            }

            if (g_qrcodeViewType == MultisigCryptoImportXpub ||
                    g_qrcodeViewType ==  MultisigBytesImportXpub) {
                GuiCloseCurrentWorkingView();
            }
#endif
            return;
        }
        uint8_t accountNum = 0;
        GetExistAccountNum(&accountNum);
        if (accountNum <= 0) {
            ThrowError(ERR_INVALID_QRCODE);
            return;
        }
#ifdef CYPHERPUNK_VERSION
        if (g_qrcodeViewType == ZcashBatchTx) {
            if (!GuiCheckIfTopView(&g_homeView)) {
                GuiCloseCurrentWorkingView();
            }
            GuiFrameOpenView(&g_zcashBatchView);
            return;
        }
#endif
        GuiModelCheckTransaction(g_qrcodeViewType);
    } else {
        UrViewType_t *urViewType = (UrViewType_t *)param;
        if (urViewType->viewType == NotSupportURTypeError) {
            g_scanErrorHintBox = GuiCreateRustErrorWindow(NotSupportURTypeError, NULL, &g_scanErrorHintBox, GuiScanResumeAfterError);
        } else if (urViewType->viewType == InvalidMessage) {
            ThrowError(ERR_SIGN_MESSAGE_INVALID_CHARACTERS);
        } else {
            ThrowError(ERR_INVALID_QRCODE);
        }
    }
}

void GuiTransactionCheckPass(void)
{
    GuiModelTransactionCheckResultClear();
    SetPageLockScreen(true);
    GuiCloseCurrentWorkingView();
#ifdef WEB3_VERSION
    if (g_chainType == CHAIN_ARWEAVE) {
        if (GetIsTempAccount()) {
            ThrowError(ERR_INVALID_QRCODE);
            return;
        }
        GuiPendingHintBoxRemove();
        GoToHomeViewHandler(NULL);
        bool allowGenerate = false;
        GuiEmitSignal(SIG_SETUP_RSA_PRIVATE_KEY_PARSER_CONFIRM, &allowGenerate, sizeof(allowGenerate));
        return;
    }
#endif
    GuiFrameOpenViewWithParam(&g_transactionDetailView, &g_qrcodeViewType, sizeof(g_qrcodeViewType));
}

#ifdef WEB3_VERSION
void GuiArTransactionReady(const char *address)
{
    if (g_chainType != CHAIN_ARWEAVE || address == NULL || strnlen_s(address, 44) != 43 || GetIsTempAccount()) {
        ThrowError(ERR_INVALID_QRCODE);
        return;
    }
    GuiArSetMessageAddress(address);
    GuiFrameOpenViewWithParam(&g_transactionDetailView, &g_qrcodeViewType, sizeof(g_qrcodeViewType));
}
#endif

#ifdef CYPHERPUNK_VERSION
static void ZcashScanDescriptorHandler(lv_event_t *e)
{
    GUI_DEL_OBJ(g_scanErrorHintBox);
    g_zcashDescriptorPending = true;
    GuiScanStart();
}

/// Offers to scan the wallet's descriptor, returning whether the offer was made.
///
/// `ZcashPcztNotMyMultiSigWallet` is raised only after the redeem script and derivation
/// have been checked against a stored wallet, so it always means "not one of these".
/// `MasterFingerprintMismatch` is the same refusal a transaction for another seed gets,
/// because with no wallet stored the check has nothing to compare a script against — so
/// that one needs the PCZT to show it carries P2SH evidence before the offer can help.
static bool ZcashOfferDescriptorScan(int32_t errorCode)
{
    if (g_zcashDescriptorOffered || g_qrcodeViewType != ZcashTx) {
        return false;
    }
    if (errorCode != ZcashPcztNotMyMultiSigWallet
            && !(errorCode == MasterFingerprintMismatch
                 && GuiZcashPcztWantsMultiSigWallet())) {
        return false;
    }

    g_zcashDescriptorOffered = true;
    g_scanErrorHintBox = GuiCreateGeneralHintBox(&imgWarn, _("Wallet Not Imported"),
                         _("This transaction spends from a multi-sig wallet this device "
                           "has not imported. Scan the wallet's descriptor to review and "
                           "sign it."),
                         NULL, _("Cancel"), WHITE_COLOR_OPA20,
                         _("Scan Descriptor"), ORANGE_COLOR);
    lv_obj_add_event_cb(GuiGetHintBoxLeftBtn(g_scanErrorHintBox), CloseHintBoxHandler,
                        LV_EVENT_CLICKED, &g_scanErrorHintBox);
    lv_obj_add_event_cb(GuiGetHintBoxRightBtn(g_scanErrorHintBox),
                        ZcashScanDescriptorHandler, LV_EVENT_CLICKED, NULL);
    return true;
}
#endif

//Here return the error code and error message so that we can distinguish the error type later.
void GuiTransactionCheckFailed(PtrT_TransactionCheckResult result)
{
#ifdef CYPHERPUNK_VERSION
    // Before the refusal: a PCZT whose wallet is merely missing is something the user can
    // act on, and saying so beats a message they can only dismiss.
    if (ZcashOfferDescriptorScan(result->error_code)) {
        GuiModelTransactionCheckResultClear();
        return;
    }
#endif
    switch (result->error_code) {
    case BitcoinNoMyInputs:
    case BitcoinWalletTypeError:
    case MasterFingerprintMismatch:
    case UnsupportedTransaction:
#ifdef CYPHERPUNK_VERSION
    case ZcashUnsupportedMnemonic:
    case ZcashBonsaiInsufficientEntropy:
    case ZcashBonsaiPassphraseKeyRequest:
    // A well-formed PCZT for a wallet this device has not imported. Without this it fell
    // to the default below and read as a corrupt QR code, which invites rescanning the
    // one thing that will never help.
    case ZcashPcztNotMyMultiSigWallet:
    // Likewise a PCZT the device can read but cannot work with — most often one a
    // co-signer passed on as the device returned it, without combining it back into the
    // coordinator's copy, so the redeem scripts the next signer needs are missing. The
    // reason says which field is absent; "invalid QR code" would send the user back to
    // the scanner instead of to the coordinator.
    case ZcashInvalidPczt:
#endif
        GuiCreateRustErrorWindow(result->error_code, result->error_message, NULL, GuiScanResumeAfterError);
        break;
    default:
        ThrowError(ERR_INVALID_QRCODE);
        break;
    }
    GuiModelTransactionCheckResultClear();
#if BTC_ONLY
    FreePsbtUxtoMemory();
#endif
}

static void GuiScanNavBarInit()
{
    SetNavBarLeftBtn(g_pageWidget->navBarWidget, NVS_BAR_RETURN, CloseTimerCurrentViewHandler, NULL);
}

static void GuiSetScanCorner(void)
{
    UpdatePageContentZone(g_pageWidget);

    lv_obj_t *cont = g_pageWidget->contentZone;
    static lv_point_t topLinePoints[2] = {{0, 0}, {322, 0}};
    static lv_point_t bottomLinePoints[2] = {{0, 0}, {322, 0}};
    static lv_point_t leftLinePoints[2] = {{0, 0}, {0, 322}};
    static lv_point_t rightLinePoints[2] = {{0, 0}, {0, 322}};
    lv_obj_t *line = GuiCreateLine(cont, topLinePoints, 2);
    lv_obj_align(line, LV_ALIGN_DEFAULT, 80, 224 - GUI_MAIN_AREA_OFFSET);

    line = GuiCreateLine(cont, bottomLinePoints, 2);
    lv_obj_align(line, LV_ALIGN_BOTTOM_LEFT, 80, -254);
    line = GuiCreateLine(cont, leftLinePoints, 2);
    lv_obj_align(line, LV_ALIGN_DEFAULT, 80, 224 - GUI_MAIN_AREA_OFFSET);

    line = GuiCreateLine(cont, rightLinePoints, 2);
    lv_obj_align(line, LV_ALIGN_BOTTOM_RIGHT, -78, -254);

    lv_obj_t *img = GuiCreateImg(cont, &imgLTCorner);
    lv_obj_align(img, LV_ALIGN_DEFAULT, 80, 223 - GUI_MAIN_AREA_OFFSET);

    img = GuiCreateImg(cont, &imgLTCorner);
    lv_obj_align(img, LV_ALIGN_TOP_RIGHT, -77 + 28, 223 - GUI_MAIN_AREA_OFFSET - 1);
    lv_img_set_angle(img, 900);
    lv_img_set_pivot(img, 0, 0);

    img = GuiCreateImg(cont, &imgLTCorner);
    lv_obj_align(img, LV_ALIGN_BOTTOM_LEFT, 79, -254 + 28 + 1);
    lv_img_set_angle(img, -900);
    lv_img_set_pivot(img, 0, 0);

    img = GuiCreateImg(cont, &imgLTCorner);
    lv_obj_align(img, LV_ALIGN_BOTTOM_RIGHT, -77 + 28, -254 + 28 + 1);
    lv_img_set_angle(img, 1800);
    lv_img_set_pivot(img, 0, 0);

#ifdef BTC_ONLY
    if (IsViewTypeSupported(MultisigWalletImport, g_viewTypeFilter, NUMBER_OF_ARRAYS(g_viewTypeFilter))) {
        lv_obj_t *label = GuiCreateNoticeLabel(cont, _("multisig_scan_multisig_notice"));
        lv_obj_set_style_text_align(label, LV_TEXT_ALIGN_CENTER, LV_PART_MAIN);
        lv_obj_align(label, LV_ALIGN_TOP_MID, 0, 526);
    }
#endif
}

static void ThrowError(int32_t errorCode)
{
    if (g_pageWidget != NULL) {
        GuiSetScanCorner();
    }
    g_scanErrorHintBox = GuiCreateErrorCodeWindow(errorCode, &g_scanErrorHintBox, GuiScanResumeAfterError);
}

static void GuiScanStart()
{
    GuiSetScanCorner();
    GuiModeControlQrDecode(true);
}

static void GuiScanResumeAfterError()
{
#ifndef COMPILE_SIMULATOR
    if (GuiCheckIfTopView(&g_scanView)) {
        GuiScanStart();
    }
#endif
}
