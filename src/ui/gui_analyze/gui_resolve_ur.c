#include "gui_analyze.h"
#include "gui_web_auth_result_widgets.h"
#include "assert.h"
#include "ui_display_task.h"
#include "librust_c.h"
#include "qrdecode_task.h"
#include "gui_resolve_ur.h"
#include "user_delay.h"
#include "gui_api.h"
#include "gui_views.h"
#include "gui_chain.h"

#ifdef BTC_ONLY
#include "gui_import_multisig_wallet_info_widgets.h"
#include "gui_create_multisig_wallet_widgets.h"
#endif

#ifdef WEB3_VERSION
#include "gui_key_derivation_request_widgets.h"
#include "gui_derive_context_hash_request_widgets.h"
#endif
#ifdef CYPHERPUNK_VERSION
#include "gui_zcash_batch_widgets.h"
#include "gui_scan_widgets.h"
#include "gui_zcash_import_multisig_widgets.h"
#endif

// The order of the enumeration must be guaranteed
static SetChainData_t g_chainViewArray[] = {
    {REMAPVIEW_BTC, (SetChainDataFunc)GuiSetPsbtUrData},
    {REMAPVIEW_BTC_MESSAGE, (SetChainDataFunc)GuiSetPsbtUrData},
#ifdef CYPHERPUNK_VERSION
    {REMAPVIEW_ZCASH, (SetChainDataFunc)GuiSetZcashUrData},
    {REMAPVIEW_ZCASH_BATCH_TX, (SetChainDataFunc)GuiSetZcashBatchUrData},
    {REMAPVIEW_XMR_OUTPUT, (SetChainDataFunc)GuiSetMoneroUrData},
    {REMAPVIEW_XMR_UNSIGNED, (SetChainDataFunc)GuiSetMoneroUrData},
#endif

#ifdef WEB3_VERSION
    {REMAPVIEW_ETH, (SetChainDataFunc)GuiSetEthUrData},
    {REMAPVIEW_ETH_PERSONAL_MESSAGE, (SetChainDataFunc)GuiSetEthUrData},
    {REMAPVIEW_ETH_TYPEDDATA, (SetChainDataFunc)GuiSetEthUrData},
    {REMAPVIEW_TRX, (SetChainDataFunc)GuiSetTrxUrData},
    {REMAPVIEW_TRX_PERSONAL_MESSAGE, (SetChainDataFunc)GuiSetTrxUrData},
    {REMAPVIEW_TRX_SWAP, (SetChainDataFunc)GuiSetTrxUrData},
    {REMAPVIEW_COSMOS, (SetChainDataFunc)GuiSetCosmosUrData},
    {REMAPVIEW_SUI, (SetChainDataFunc)GuiSetSuiUrData},
    {REMAPVIEW_SUI_SIGN_MESSAGE_HASH, (SetChainDataFunc)GuiSetSuiUrData},
    {REMAPVIEW_SOL, (SetChainDataFunc)GuiSetSolUrData},
    {REMAPVIEW_SOL_MESSAGE, (SetChainDataFunc)GuiSetSolUrData},
    {REMAPVIEW_APT, (SetChainDataFunc)GuiSetAptosUrData},
    {REMAPVIEW_ADA, (SetChainDataFunc)GuiSetupAdaUrData},
    {REMAPVIEW_ADA_SIGN_TX_HASH, (SetChainDataFunc)GuiSetupAdaUrData},
    {REMAPVIEW_ADA_SIGN_DATA, (SetChainDataFunc)GuiSetupAdaUrData},
    {REMAPVIEW_ADA_CATALYST, (SetChainDataFunc)GuiSetupAdaUrData},
    {REMAPVIEW_XRP, (SetChainDataFunc)GuiSetXrpUrData},
    {REMAPVIEW_AR, (SetChainDataFunc)GuiSetArUrData},
    {REMAPVIEW_AR_MESSAGE, (SetChainDataFunc)GuiSetArUrData},
    {REMAPVIEW_AR_DATAITEM, (SetChainDataFunc)GuiSetArUrData},
    {REMAPVIEW_STELLAR, (SetChainDataFunc)GuiSetStellarUrData},
    {REMAPVIEW_STELLAR_HASH, (SetChainDataFunc)GuiSetStellarUrData},
    {REMAPVIEW_TON, (SetChainDataFunc)GuiSetTonUrData},
    {REMAPVIEW_TON_SIGNPROOF, (SetChainDataFunc)GuiSetTonUrData},
    {REMAPVIEW_AVAX, (SetChainDataFunc)GuiSetAvaxUrData},
    {REMAPVIEW_IOTA, (SetChainDataFunc)GuiSetIotaUrData},
    {REMAPVIEW_IOTA_SIGN_MESSAGE_HASH, (SetChainDataFunc)GuiSetIotaUrData},
    {REMAPVIEW_ZCASH, (SetChainDataFunc)GuiSetZcashUrData},
#endif
};

void HandleDefaultViewType(URParseResult *urResult, URParseMultiResult *urMultiResult, UrViewType_t urViewType, bool is_multi)
{
    GuiRemapViewType viewType = ViewTypeReMap(urViewType.viewType);
    for (int i = 0; i < NUMBER_OF_ARRAYS(g_chainViewArray); i++) {
        if (g_chainViewArray[i].chain == viewType) {
            g_chainViewArray[i].func(urResult, urMultiResult, is_multi);
            break;
        }
    }
}

void handleURResult(URParseResult *urResult, URParseMultiResult *urMultiResult, UrViewType_t urViewType, bool is_multi)
{
    GuiRemapViewType viewType = ViewTypeReMap(urViewType.viewType);
    switch (urViewType.viewType) {
    case WebAuthResult:
        GuiSetWebAuthResultData(urResult, urMultiResult, is_multi);
        break;
#ifdef WEB3_VERSION
    case KeyDerivationRequest:
        GuiSetKeyDerivationRequestData(urResult, urMultiResult, is_multi);
        break;
    case DeriveContextHashRequest:
        GuiSetDeriveContextHashRequestData(urResult, urMultiResult, is_multi);
        break;
#endif
#ifdef CYPHERPUNK_VERSION
    case ZcashAddressCheck: {
        ZcashAddressScanResult_t message = {.viewType = urViewType};
        const char *address = zcash_address_qr_text(urResult->data);
        if (address == NULL || strcpy_s(message.address, sizeof(message.address), address) != EOK) {
            free_ur_parse_result(urResult);
            return;
        }
        free_ur_parse_result(urResult);
        if (GuiApiEmitSignal(SIG_QRCODE_VIEW_SCAN_PASS, &message, sizeof(message)) == SUCCESS_CODE) {
            StopQrDecode();
        }
        return;
    }
    case ZcashBatchTx:
        GuiSetZcashBatchUrData(urResult, urMultiResult, is_multi);
        break;
    case ZcashMultisigWalletImport:
        GuiSetZcashMultisigWalletDataByQRCode(urResult, urMultiResult, is_multi);
        break;
#endif
#ifdef BTC_ONLY
    case MultisigWalletImport:
        GuiSetMultisigImportWalletDataByQRCode(urResult, urMultiResult, is_multi);
        break;
    case MultisigCryptoImportXpub:
    case MultisigBytesImportXpub:
        GuiSetMultisigImportXpubByQRCode(urResult);
        break;
#endif
    default:
        HandleDefaultViewType(urResult, urMultiResult, urViewType, is_multi);
        break;
    }

    if (urViewType.viewType == WebAuthResult
#ifdef WEB3_VERSION
            || urViewType.viewType == KeyDerivationRequest
            || urViewType.viewType == DeriveContextHashRequest
#endif
#ifdef CYPHERPUNK_VERSION
            || urViewType.viewType == ZcashBatchTx
            || urViewType.viewType == ZcashMultisigWalletImport
#endif
#ifdef BTC_ONLY
            || urViewType.viewType == MultisigWalletImport
            || urViewType.viewType == MultisigBytesImportXpub
            || urViewType.viewType == MultisigCryptoImportXpub
#endif
            || viewType != REMAPVIEW_BUTT) {
        StopQrDecode();
        UserDelay(500);
        GuiApiEmitSignal(SIG_QRCODE_VIEW_SCAN_PASS, &urViewType, sizeof(urViewType));
    } else {
        printf("unhandled viewType=%d\r\n", urViewType.viewType);
#ifndef BTC_ONLY
        if (urViewType.viewType == KeyDerivationRequest) {
            StopQrDecode();
            UserDelay(500);
            GuiApiEmitSignal(SIG_QRCODE_VIEW_SCAN_FAIL, &urViewType, sizeof(urViewType));
        }
#endif
    }
}
