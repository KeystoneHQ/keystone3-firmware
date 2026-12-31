#include <stdio.h>
#include <string.h>
#include "gui_analyze.h"
#include "user_memory.h"
#include "rust.h"
#include "account_public_info.h"
#include "keystore.h"
#include "version.h"
#include "secret_cache.h"
#include "screen_manager.h"
#include "account_manager.h"
#include "gui_chain_components.h"
#include "gui_qr_hintbox.h"
#include "gui_home_widgets.h"
#include "gui_transaction_detail_widgets.h"
#include "err_code.h"
#ifdef BTC_ONLY
#include "gui_multisig_transaction_signature_widgets.h"
#endif

#define CHECK_FREE_PARSE_RESULT(result)                       \
    if (result != NULL)                                       \
    {                                                         \
        free_TransactionParseResult_DisplayTx(g_parseResult); \
        g_parseResult = NULL;                                 \
    }

#define CHECK_FREE_PARSE_MSG_RESULT(result)                          \
    if (result != NULL)                                              \
    {                                                                \
        free_TransactionParseResult_DisplayBtcMsg(g_parseMsgResult); \
        g_parseMsgResult = NULL;                                     \
    }

#define MAX_WALLET_CONFIG_LEN           3000
#define MAX_VERIFY_CODE_LEN             12
#define INPUT_ADDRESS_UNAVAILABLE       "No address for this script"

#ifndef BTC_ONLY
typedef struct UtxoViewToChain {
    ViewType viewType;
    ChainType chainType;
    char *hdPath;
} UtxoViewToChain_t;

static UtxoViewToChain_t g_UtxoViewToChainMap[] = {
    {BtcNativeSegwitTx, XPUB_TYPE_BTC_NATIVE_SEGWIT, "m/84'/0'/0'"},
    {BtcSegwitTx, XPUB_TYPE_BTC, "m/49'/0'/0'"},
    {BtcLegacyTx, XPUB_TYPE_BTC_LEGACY, "m/44'/0'/0'"},
#ifdef WEB3_VERSION
    {LtcTx, XPUB_TYPE_LTC, "m/49'/2'/0'"},
    {DashTx, XPUB_TYPE_DASH, "m/44'/5'/0'"},
    {BchTx, XPUB_TYPE_BCH, "m/44'/145'/0'"},
    {DogeTx, XPUB_TYPE_DOGE, "m/44'/3'/0'"},
#endif
};

#ifdef WEB3_VERSION
#define CHECK_UR_TYPE() (urType == KeystoneSignRequest)
#else
#define CHECK_UR_TYPE() (false)
#endif
#endif

static bool g_isMulti = false;
static URParseResult *g_urResult = NULL;
static URParseMultiResult *g_urMultiResult = NULL;
static uint8_t *g_psbtBytes = NULL;
static uint32_t g_psbtBytesLen = 0;
static TransactionParseResult_DisplayTx *g_parseResult = NULL;
static TransactionParseResult_DisplayBtcMsg *g_parseMsgResult = NULL;
static bool IsMultiSigTx(DisplayTx *data);
static bool NeedShowCheckInputValueHint(DisplayTx *data);
static bool NeedShowSighashWarning(DisplayTx *data);
static const char *GetSighashWarningText(DisplayTx *data);
static const char *GetSighashDisplayText(const char *sighashType);
static void OpenInputRefQrCode(lv_event_t *e);
static void FormatFeeText(char *out, size_t outLen, const char *feeText, bool isLowerBound, bool isUnknown);
static UREncodeResult *GetBtcSignDataDynamic(bool unLimit);
static void PreparePublicKeys(PtrT_CSliceFFI_ExtendedPublicKey public_keys, ExtendedPublicKey *keys);

void GuiSetPsbtUrData(URParseResult *urResult, URParseMultiResult *urMultiResult, bool multi)
{
    g_urResult = urResult;
    g_urMultiResult = urMultiResult;
    g_isMulti = multi;
}

void GuiSetPsbtStrData(uint8_t *psbtBytes, uint32_t psbtBytesLen)
{
    g_psbtBytes = psbtBytes;
    g_psbtBytesLen = psbtBytesLen;
}

#ifndef BTC_ONLY
static int32_t GuiGetUtxoPubKeyAndHdPath(ViewType viewType, char **xPub, char **hdPath)
{
    int32_t ret = 0;
    uint32_t i = 0;
    for (i = 0; i < NUMBER_OF_ARRAYS(g_UtxoViewToChainMap); i++) {
        if (viewType == g_UtxoViewToChainMap[i].viewType) {
            *hdPath = g_UtxoViewToChainMap[i].hdPath;
            *xPub = GetCurrentAccountPublicKey(g_UtxoViewToChainMap[i].chainType);
            break;
        }
    }
    if (i == NUMBER_OF_ARRAYS(g_UtxoViewToChainMap)) {
        *xPub = NULL;
    }
    if (*xPub == NULL) {
        printf("error When GuiGetSignQrCodeData. xPub is NULL, viewType = %d\r\n", viewType);
        ret = -1;
    }
    return ret;
}
#endif

static const DisplayTx *ReviewedPsbt(void)
{
    return g_parseResult != NULL ? g_parseResult->data : NULL;
}

#ifdef BTC_ONLY
static UREncodeResult *GuiGetSignPsbtBytesCodeData(uint8_t *seed)
{
    UREncodeResult *encodeResult = NULL;
    if (!GuiGetCurrentTransactionNeedSign()) {
        if (GuiGetCurrentTransactionType() == TRANSACTION_TYPE_BTC_MULTISIG) {
            MultisigSignResult *result = btc_export_multisig_psbt_bytes(g_psbtBytes, g_psbtBytesLen);
            encodeResult = result->ur_result;
            GuiMultisigTransactionSignatureSetSignStatus(result->sign_status, result->is_completed, result->psbt_hex, result->psbt_len);
            free_MultisigSignResult(result);
        }
    } else {
        uint8_t mfp[4] = {0};
        GetMasterFingerPrint(mfp);
        int len = GetCurrentAccountSeedLen();
        int ret = GetAccountSeed(GetCurrentAccountIndex(), seed, SecretCacheGetPassword());
        CHECK_ERRCODE_RETURN_NULL(ret);
        MultisigSignResult *result = btc_sign_multisig_psbt_bytes(g_psbtBytes, g_psbtBytesLen, seed, len, mfp, sizeof(mfp), ReviewedPsbt());
        encodeResult = result->ur_result;
        GuiMultisigTransactionSignatureSetSignStatus(result->sign_status, result->is_completed, result->psbt_hex, result->psbt_len);
        free_MultisigSignResult(result);
    }
    return encodeResult;
}
#else
static UREncodeResult *GuiGetSignPsbtBytesCodeData(uint8_t *seed)
{
    (void)seed;
    return NULL;
}
#endif

UREncodeResult *GuiGetBtcSignQrCodeData(void)
{
    return GetBtcSignDataDynamic(false);
}

UREncodeResult *GuiGetBtcSignUrDataUnlimited(void)
{
    return GetBtcSignDataDynamic(true);
}

static UREncodeResult *BtcSignPsbt(void *data, uint8_t *seed, int len, uint8_t *mfp, uint32_t mfpLen, bool unLimit)
{
    UREncodeResult *encodeResult = NULL;
    if (GuiGetCurrentTransactionNeedSign()) {
        if (unLimit) {
            encodeResult = btc_sign_psbt_unlimited(data, seed, len, mfp, mfpLen, ReviewedPsbt());
        } else {
            encodeResult = btc_sign_psbt(data, seed, len, mfp, mfpLen, ReviewedPsbt());
        }
    }
    return encodeResult;
}

static UREncodeResult *BtcSignPsbtMultisig(void *data, uint8_t *seed, int len, uint8_t *mfp, uint32_t mfpLen)
{
#ifdef BTC_ONLY
    UREncodeResult *encodeResult = NULL;
    MultisigSignResult *result = !GuiGetCurrentTransactionNeedSign()
                                 ? btc_export_multisig_psbt(data)
                                 : btc_sign_multisig_psbt(data, seed, len, mfp, mfpLen, ReviewedPsbt());
    if (result) {
        encodeResult = result->ur_result;
        GuiMultisigTransactionSignatureSetSignStatus(result->sign_status, result->is_completed, result->psbt_hex, result->psbt_len);
        free_MultisigSignResult(result);
    }
    return encodeResult;
#else
    return NULL;
#endif
}

static bool SupportSignPsbtFromSDCard(void)
{
#ifdef BTC_ONLY
    return true;
#else
    return false;
#endif
}

static bool SupportSignLegacyKeystoneTransactions(QRCodeType urType)
{
#ifdef WEB3_VERSION
    return (urType == KeystoneSignRequest);
#else
    return false;
#endif
}

static bool SupportSignPsbtExtend(QRCodeType urType)
{
#ifdef WEB3_VERSION
    return (urType == CryptoPSBTExtend);
#else
    return false;
#endif
}

static UREncodeResult *GetBtcUrSignData(bool unLimit, uint8_t *seed)
{
    enum QRCodeType urType = URTypeUnKnown;
    enum ViewType viewType = ViewTypeUnKnown;
    void *data = NULL;
    if (g_isMulti) {
        urType = g_urMultiResult->ur_type;
        viewType = g_urMultiResult->t;
        data = g_urMultiResult->data;
    } else {
        urType = g_urResult->ur_type;
        viewType = g_urResult->t;
        data = g_urResult->data;
    }
    UREncodeResult *encodeResult = NULL;
    uint8_t mfp[4] = {0};
    GetMasterFingerPrint(mfp);
    int len = GetCurrentAccountSeedLen();
    int ret = GetAccountSeed(GetCurrentAccountIndex(), seed, SecretCacheGetPassword());
    CHECK_ERRCODE_RETURN_NULL(ret);

    if (urType == CryptoPSBT) {
        if (GuiGetCurrentTransactionType() == TRANSACTION_TYPE_BTC_MULTISIG) {
            encodeResult = BtcSignPsbtMultisig(data, seed, len, mfp, sizeof(mfp));
        } else {
            encodeResult = BtcSignPsbt(data, seed, len, mfp, sizeof(mfp), unLimit);
        }
    } else if (SupportSignLegacyKeystoneTransactions(urType)) {
        char *hdPath = NULL;
        char *xPub = NULL;
#ifdef WEB3_VERSION
        if (0 != GuiGetUtxoPubKeyAndHdPath(viewType, &xPub, &hdPath)) {
            return NULL;
        }
        encodeResult = utxo_sign_keystone(data, urType, mfp, sizeof(mfp), xPub, SOFTWARE_VERSION, seed, len);
#endif
    } else if (urType == BtcSignRequest) {
        encodeResult = btc_sign_msg(data, seed, len, mfp, sizeof(mfp));
    } else if (urType == SeedSignerMessage) {
        encodeResult = sign_seed_signer_message(data, seed, len);
    } else if (SupportSignPsbtExtend(urType)) {
        encodeResult = utxo_sign_psbt_extend(data, seed, len, mfp, sizeof(mfp), unLimit);
    }
    return encodeResult;
}

static UREncodeResult *GetBtcSignDataDynamic(bool unLimit)
{
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    uint8_t seed[SEED_LEN] = {0};
    UREncodeResult *encodeResult;
    if (SupportSignPsbtFromSDCard() && g_psbtBytes != NULL) {
        encodeResult = GuiGetSignPsbtBytesCodeData(seed);
    } else {
        encodeResult = GetBtcUrSignData(unLimit, seed);
    }
    memset_s(seed, sizeof(seed), 0, sizeof(seed));
    ClearSecretCache();
    SetLockScreen(enable);
    if (encodeResult != NULL) {
        CHECK_CHAIN_PRINT(encodeResult);
    }
    return encodeResult;
}
#ifdef BTC_ONLY
static char *SelectedPsbtWalletConfig(void)
{
    if (GetCurrentWalletIndex() == SINGLE_WALLET) {
        return NULL;
    }
    MultiSigWalletItem_t *item = GetDefaultMultisigWallet();
    return item != NULL && item->walletConfig != NULL ? item->walletConfig : "";
}

static void *GuiGetParsedPsbtStrData(void)
{
    PtrT_CSliceFFI_ExtendedPublicKey public_keys = SRAM_MALLOC(sizeof(CSliceFFI_ExtendedPublicKey));
    ExtendedPublicKey keys[14];
    PreparePublicKeys(public_keys, keys);
    uint8_t mfp[4] = {0};
    GetMasterFingerPrint(mfp);

    g_parseResult = btc_parse_psbt_bytes(g_psbtBytes, g_psbtBytesLen, mfp, sizeof(mfp), public_keys, SelectedPsbtWalletConfig());
    SRAM_FREE(public_keys);
    CHECK_CHAIN_RETURN(g_parseResult);
    GuiSetCurrentTransactionNeedSign(g_parseResult->data->overview->need_sign);
    if (IsMultiSigTx(g_parseResult->data)) {
        GuiSetCurrentTransactionType(TRANSACTION_TYPE_BTC_MULTISIG);
    }
    return g_parseResult;
}
#else
static void *GuiGetParsedPsbtStrData(void)
{
    return NULL;
}

#endif

static void PreparePublicKeys(PtrT_CSliceFFI_ExtendedPublicKey public_keys, ExtendedPublicKey *keys)
{
#ifdef BTC_ONLY
    public_keys->data = keys;
    public_keys->size = 14;
    keys[0].path = "m/84'/0'/0'";
    keys[0].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BTC_NATIVE_SEGWIT);
    keys[1].path = "m/49'/0'/0'";
    keys[1].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BTC);
    keys[2].path = "m/44'/0'/0'";
    keys[2].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BTC_LEGACY);
    keys[3].path = "m/86'/0'/0'";
    keys[3].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BTC_TAPROOT);
    keys[4].path = "m/84'/1'/0'";
    keys[4].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BTC_NATIVE_SEGWIT_TEST);
    keys[5].path = "m/49'/1'/0'";
    keys[5].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BTC_TEST);
    keys[6].path = "m/44'/1'/0'";
    keys[6].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BTC_LEGACY_TEST);
    keys[7].path = "m/86'/1'/0'";
    keys[7].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BTC_TAPROOT_TEST);

    keys[8].path = "m/45'";
    keys[8].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BTC_MULTI_SIG_P2SH);
    keys[9].path = "m/48'/0'/0'/1'";
    keys[9].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BTC_MULTI_SIG_P2WSH_P2SH);
    keys[10].path = "m/48'/0'/0'/2'";
    keys[10].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BTC_MULTI_SIG_P2WSH);
    keys[11].path = "m/45'";
    keys[11].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BTC_MULTI_SIG_P2SH_TEST);
    keys[12].path = "m/48'/1'/0'/1'";
    keys[12].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BTC_MULTI_SIG_P2WSH_P2SH_TEST);
    keys[13].path = "m/48'/1'/0'/2'";
    keys[13].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BTC_MULTI_SIG_P2WSH_TEST);
#else
    public_keys->data = keys;
    public_keys->size = 4;
    keys[0].path = "m/84'/0'/0'";
    keys[0].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BTC_NATIVE_SEGWIT);
    keys[1].path = "m/49'/0'/0'";
    keys[1].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BTC);
    keys[2].path = "m/44'/0'/0'";
    keys[2].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BTC_LEGACY);
    keys[3].path = "m/86'/0'/0'";
    keys[3].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BTC_TAPROOT);
#ifdef WEB3_VERSION
    public_keys->size = 10;
    keys[4].path = "m/44'/60'/0'";
    keys[4].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_AVAX_BIP44_STANDARD);
    keys[5].path = "m/44'/3'/0'";
    keys[5].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_DOGE);
    // ltc、dash、bch
    keys[6].path = "m/49'/2'/0'";
    keys[6].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_LTC);
    keys[7].path = "m/84'/2'/0'";
    keys[7].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_LTC_NATIVE_SEGWIT);
    keys[8].path = "m/44'/5'/0'";
    keys[8].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_DASH);
    keys[9].path = "m/44'/145'/0'";
    keys[9].xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BCH);
#endif
#endif
}

static void *ParsePsbt(void *crypto, uint8_t *mfp, uint32_t mfpLen, PtrT_CSliceFFI_ExtendedPublicKey public_keys)
{
    g_parseResult = NULL;
#ifdef BTC_ONLY
    g_parseResult = btc_parse_psbt(crypto, mfp, mfpLen, public_keys, SelectedPsbtWalletConfig());
#else
    g_parseResult = btc_parse_psbt(crypto, mfp, mfpLen, public_keys, NULL);
#endif
    if (g_parseResult != NULL && g_parseResult->data != NULL) {
        GuiSetCurrentTransactionNeedSign(g_parseResult->data->overview->need_sign);
    }
    return g_parseResult;
}

void *GuiGetParsedQrData(void)
{
    if (SupportSignPsbtFromSDCard() && g_psbtBytes != NULL) {
        return GuiGetParsedPsbtStrData();
    }
    enum QRCodeType urType = URTypeUnKnown;
    enum ViewType viewType = ViewTypeUnKnown;
    void *crypto = NULL;
    if (g_isMulti) {
        crypto = g_urMultiResult->data;
        urType = g_urMultiResult->ur_type;
        viewType = g_urMultiResult->t;
    } else {
        crypto = g_urResult->data;
        urType = g_urResult->ur_type;
        viewType = g_urResult->t;
    }
    uint8_t mfp[4] = {0};
    GetMasterFingerPrint(mfp);
    PtrT_CSliceFFI_ExtendedPublicKey public_keys = SRAM_MALLOC(sizeof(CSliceFFI_ExtendedPublicKey));
    ExtendedPublicKey keys[14];
    PreparePublicKeys(public_keys, keys);
    if (urType == CryptoPSBT) {
        g_parseResult = ParsePsbt(crypto, mfp, sizeof(mfp), public_keys);
        SRAM_FREE(public_keys);
        CHECK_CHAIN_RETURN(g_parseResult);
        if (IsMultiSigTx(g_parseResult->data)) {
            GuiSetCurrentTransactionType(TRANSACTION_TYPE_BTC_MULTISIG);
        }
        return g_parseResult;
    } else if (SupportSignLegacyKeystoneTransactions(urType)) {
        char *hdPath = NULL;
        char *xPub = NULL;
#ifdef WEB3_VERSION
        if (0 != GuiGetUtxoPubKeyAndHdPath(viewType, &xPub, &hdPath)) {
            return NULL;
        }
        g_parseResult = utxo_parse_keystone(crypto, urType, mfp, sizeof(mfp), xPub);
        SRAM_FREE(public_keys);
        CHECK_CHAIN_RETURN(g_parseResult);
#endif
        return g_parseResult;
    } else if (SupportSignPsbtExtend(urType)) {
        g_parseResult = utxo_parse_extend_psbt(crypto, public_keys, mfp, sizeof(mfp));
        SRAM_FREE(public_keys);
        CHECK_CHAIN_RETURN(g_parseResult);
        return g_parseResult;
    } else if (urType == BtcSignRequest) {
        g_parseMsgResult = btc_parse_msg(crypto, public_keys, mfp, sizeof(mfp));
        SRAM_FREE(public_keys);
        CHECK_CHAIN_RETURN(g_parseMsgResult);
        return g_parseMsgResult;
    } else if (urType == SeedSignerMessage) {
        g_parseMsgResult = parse_seed_signer_message(crypto, public_keys);
        SRAM_FREE(public_keys);
        CHECK_CHAIN_RETURN(g_parseMsgResult);
        return g_parseMsgResult;
    }
    return NULL;
}

#ifdef BTC_ONLY
static PtrT_TransactionCheckResult GuiGetPsbtStrCheckResult(void)
{
    PtrT_TransactionCheckResult result = NULL;
    PtrT_CSliceFFI_ExtendedPublicKey public_keys = SRAM_MALLOC(sizeof(CSliceFFI_ExtendedPublicKey));
    ExtendedPublicKey keys[14];
    PreparePublicKeys(public_keys, keys);
    uint8_t mfp[4] = {0};
    GetMasterFingerPrint(mfp);

    char *verify_without_mfp = NULL;
    char *verify_code = NULL;
    char *wallet_config = NULL;
    if (GetCurrentWalletIndex() != SINGLE_WALLET) {
        MultiSigWalletItem_t *item = GetDefaultMultisigWallet();
        if (item != NULL) {
            verify_without_mfp = SRAM_MALLOC(MAX_VERIFY_CODE_LEN);
            memset_s(verify_without_mfp, MAX_VERIFY_CODE_LEN, '\0', MAX_VERIFY_CODE_LEN);
            strncpy_s(verify_without_mfp, MAX_VERIFY_CODE_LEN, item->verifyWithoutMfp, strnlen_s(item->verifyWithoutMfp, MAX_VERIFY_CODE_LEN));
            verify_code = SRAM_MALLOC(MAX_VERIFY_CODE_LEN);
            memset_s(verify_code, MAX_VERIFY_CODE_LEN, '\0', MAX_VERIFY_CODE_LEN);
            strncpy_s(verify_code, MAX_VERIFY_CODE_LEN, item->verifyCode, strnlen_s(item->verifyCode, MAX_VERIFY_CODE_LEN));
            wallet_config = SRAM_MALLOC(MAX_WALLET_CONFIG_LEN);
            memset_s(wallet_config, MAX_WALLET_CONFIG_LEN, '\0', MAX_WALLET_CONFIG_LEN);
            strncpy_s(wallet_config, MAX_WALLET_CONFIG_LEN, item->walletConfig, strnlen_s(item->walletConfig, MAX_WALLET_CONFIG_LEN));
        }
    }

    result = btc_check_psbt_bytes(g_psbtBytes, g_psbtBytesLen, mfp, sizeof(mfp), public_keys, verify_without_mfp, wallet_config);
    if (result != NULL && result->error_code != 0 &&
            verify_without_mfp != NULL &&
            strnlen_s(verify_without_mfp, MAX_VERIFY_CODE_LEN) == 0) {
        free_TransactionCheckResult(result);
        result = btc_check_psbt_bytes(g_psbtBytes, g_psbtBytesLen, mfp, sizeof(mfp), public_keys, verify_code, wallet_config);
    }

    SRAM_FREE(public_keys);
    SRAM_FREE(verify_code);
    SRAM_FREE(verify_without_mfp);
    SRAM_FREE(wallet_config);
    return result;
}
#else
static PtrT_TransactionCheckResult GuiGetPsbtStrCheckResult(void)
{
    return NULL;
}
#endif

static PtrT_TransactionCheckResult CheckPsbt(void *crypto, uint8_t *mfp, uint32_t mfpLen, PtrT_CSliceFFI_ExtendedPublicKey public_keys)
{
    PtrT_TransactionCheckResult result = NULL;
#ifdef BTC_ONLY
    char *verify_without_mfp = NULL;
    char *verify_code = NULL;
    char *wallet_config = NULL;
    if (GetCurrentWalletIndex() != SINGLE_WALLET) {
        MultiSigWalletItem_t *item = GetDefaultMultisigWallet();
        if (item != NULL) {
            verify_without_mfp = SRAM_MALLOC(MAX_VERIFY_CODE_LEN);
            memset_s(verify_without_mfp, MAX_VERIFY_CODE_LEN, '\0', MAX_VERIFY_CODE_LEN);
            strncpy_s(verify_without_mfp, MAX_VERIFY_CODE_LEN, item->verifyWithoutMfp, strnlen_s(item->verifyWithoutMfp, MAX_VERIFY_CODE_LEN));
            verify_code = SRAM_MALLOC(MAX_VERIFY_CODE_LEN);
            memset_s(verify_code, MAX_VERIFY_CODE_LEN, '\0', MAX_VERIFY_CODE_LEN);
            strncpy_s(verify_code, MAX_VERIFY_CODE_LEN, item->verifyCode, strnlen_s(item->verifyCode, MAX_VERIFY_CODE_LEN));
            wallet_config = SRAM_MALLOC(MAX_WALLET_CONFIG_LEN);
            memset_s(wallet_config, MAX_WALLET_CONFIG_LEN, '\0', MAX_WALLET_CONFIG_LEN);
            strncpy_s(wallet_config, MAX_WALLET_CONFIG_LEN, item->walletConfig, strnlen_s(item->walletConfig, MAX_WALLET_CONFIG_LEN));
        }
    }

    result = btc_check_psbt(crypto, mfp, mfpLen, public_keys, verify_without_mfp, wallet_config);
    if (result != NULL && result->error_code != 0 &&
            verify_without_mfp != NULL &&
            strnlen_s(verify_without_mfp, MAX_VERIFY_CODE_LEN) == 0) {
        free_TransactionCheckResult(result);
        result = btc_check_psbt(crypto, mfp, mfpLen, public_keys, verify_code, wallet_config);
    }
    SRAM_FREE(verify_without_mfp);
    SRAM_FREE(verify_code);
    SRAM_FREE(wallet_config);
#else
    result = btc_check_psbt(crypto, mfp, mfpLen, public_keys, NULL, NULL);
#endif
    return result;
}

PtrT_TransactionCheckResult GuiGetPsbtCheckResult(void)
{
    if (SupportSignPsbtFromSDCard() && g_psbtBytes != NULL) {
        return GuiGetPsbtStrCheckResult();
    }
    PtrT_TransactionCheckResult result = NULL;
    enum QRCodeType urType = URTypeUnKnown;
    enum ViewType viewType = ViewTypeUnKnown;
    void *crypto = NULL;
    if (g_isMulti) {
        crypto = g_urMultiResult->data;
        urType = g_urMultiResult->ur_type;
        viewType = g_urMultiResult->t;
    } else {
        crypto = g_urResult->data;
        urType = g_urResult->ur_type;
        viewType = g_urResult->t;
    }
    uint8_t mfp[4] = {0};
    GetMasterFingerPrint(mfp);
    if (urType == CryptoPSBT) {
        PtrT_CSliceFFI_ExtendedPublicKey public_keys = SRAM_MALLOC(sizeof(CSliceFFI_ExtendedPublicKey));
        ExtendedPublicKey keys[14];
        PreparePublicKeys(public_keys, keys);
        result = CheckPsbt(crypto, mfp, sizeof(mfp), public_keys);
        SRAM_FREE(public_keys);
    } else if (SupportSignLegacyKeystoneTransactions(urType)) {
        char *hdPath = NULL;
        char *xPub = NULL;
#ifdef WEB3_VERSION
        if (0 != GuiGetUtxoPubKeyAndHdPath(viewType, &xPub, &hdPath)) {
            return NULL;
        }
        result = utxo_check_keystone(crypto, urType, mfp, sizeof(mfp), xPub);
#endif
    } else if (urType == BtcSignRequest) {
        result = btc_check_msg(crypto, mfp, sizeof(mfp));
    } else if (urType == SeedSignerMessage) {
        result = tx_check_pass();
    } else if (SupportSignPsbtExtend(urType)) {
        PtrT_CSliceFFI_ExtendedPublicKey public_keys = SRAM_MALLOC(sizeof(CSliceFFI_ExtendedPublicKey));
        ExtendedPublicKey keys[14];
        PreparePublicKeys(public_keys, keys);
        result = utxo_check_psbt_extend(crypto, mfp, sizeof(mfp), public_keys, NULL, NULL);
        SRAM_FREE(public_keys);
    }
    return result;
}

void GetPsbtTotalOutAmount(void *indata, void *param, uint32_t maxLen)
{
    DisplayTx *psbt = (DisplayTx *)param;
    strcpy_s((char *)indata, maxLen, psbt->overview->total_output_amount);
}

void GetPsbtFeeAmount(void *indata, void *param, uint32_t maxLen)
{
    DisplayTx *psbt = (DisplayTx *)param;
    char feeText[BUFFER_SIZE_64] = {0};
    FormatFeeText(feeText, sizeof(feeText), psbt->overview->fee_amount,
                  psbt->overview->fee_is_lower_bound, psbt->overview->fee_is_unknown);
    if (psbt->overview->fee_larger_than_amount || psbt->overview->is_large_fee) {
        snprintf_s((char *)indata, maxLen, "#F55831 %s#", feeText);
    } else {
        strcpy_s((char *)indata, maxLen, feeText);
    }
}

void GetPsbtTotalOutSat(void *indata, void *param, uint32_t maxLen)
{
    DisplayTx *psbt = (DisplayTx *)param;
    strcpy_s((char *)indata, maxLen, psbt->overview->total_output_sat);
}

void GetPsbtFeeSat(void *indata, void *param, uint32_t maxLen)
{
    DisplayTx *psbt = (DisplayTx *)param;
    char feeText[BUFFER_SIZE_64] = {0};
    FormatFeeText(feeText, sizeof(feeText), psbt->overview->fee_sat,
                  psbt->overview->fee_is_lower_bound, psbt->overview->fee_is_unknown);
    if (psbt->overview->fee_larger_than_amount || psbt->overview->is_large_fee) {
        snprintf_s((char *)indata, maxLen, "#F55831 %s#", feeText);
    } else {
        strcpy_s((char *)indata, maxLen, feeText);
    }
}

void GetPsbtNetWork(void *indata, void *param, uint32_t maxLen)
{
    DisplayTx *psbt = (DisplayTx *)param;
    strcpy_s((char *)indata, maxLen, psbt->overview->network);
}

void GetPsbtDetailInputValue(void *indata, void *param, uint32_t maxLen)
{
    DisplayTx *psbt = (DisplayTx *)param;
    strcpy_s((char *)indata, maxLen, psbt->detail->total_input_amount);
}

void GetPsbtDetailOutputValue(void *indata, void *param, uint32_t maxLen)
{
    DisplayTx *psbt = (DisplayTx *)param;
    strcpy_s((char *)indata, maxLen, psbt->detail->total_output_amount);
}

void GetPsbtDetailFee(void *indata, void *param, uint32_t maxLen)
{
    DisplayTx *psbt = (DisplayTx *)param;
    FormatFeeText((char *)indata, maxLen, psbt->detail->fee_amount, psbt->detail->fee_is_lower_bound,
                  psbt->detail->fee_is_unknown);
}

void *GetPsbtInputData(uint8_t *row, uint8_t *col, void *param)
{
    DisplayTx *psbt = (DisplayTx *)param;
    *col = 2;
    *row = psbt->overview->from->size;
    int i = 0, j = 0;
    char ***indata = (char ***)SRAM_MALLOC(sizeof(char **) * *col);
    for (i = 0; i < *col; i++) {
        indata[i] = SRAM_MALLOC(sizeof(char *) * *row);
        for (j = 0; j < *row; j++) {
            if (i == 0) {
                indata[i][j] = SRAM_MALLOC(BUFFER_SIZE_64);
                snprintf_s(indata[i][j], BUFFER_SIZE_64, "%d\n", j + 1);
            } else {
                const char *address = psbt->overview->from->data[j].address;
                size_t size = strlen(address) + 1;
                indata[i][j] = SRAM_MALLOC(size);
                strcpy_s(indata[i][j], size, address);
            }
        }
    }
    return (void *)indata;
}

void *GetPsbtOutputData(uint8_t *row, uint8_t *col, void *param)
{
    DisplayTx *psbt = (DisplayTx *)param;
    *col = 2;
    *row = psbt->overview->to->size;
    int i = 0, j = 0;
    char ***indata = (char ***)SRAM_MALLOC(sizeof(char **) * *col);
    for (i = 0; i < *col; i++) {
        indata[i] = SRAM_MALLOC(sizeof(char *) * *row);
        for (j = 0; j < *row; j++) {
            indata[i][j] = SRAM_MALLOC(BUFFER_SIZE_64);
            if (i == 0) {
                snprintf_s(indata[i][j], BUFFER_SIZE_64, "%d\n", j + 1);
            } else {
                strcpy_s(indata[i][j], BUFFER_SIZE_64, psbt->overview->to->data[j].address);
            }
        }
    }
    return (void *)indata;
}

void *GetPsbtInputDetailData(uint8_t *row, uint8_t *col, void *param)
{
    DisplayTx *psbt = (DisplayTx *)param;
    *col = 2;
    *row = psbt->detail->from->size;
    int i = 0, j = 0;
    char ***indata = (char ***)SRAM_MALLOC(sizeof(char **) * *col);
    for (i = 0; i < *col; i++) {
        indata[i] = SRAM_MALLOC(sizeof(char *) * *row);
        for (j = 0; j < *row; j++) {
            if (i == 0) {
                indata[i][j] = SRAM_MALLOC(BUFFER_SIZE_64);
                snprintf_s(indata[i][j], BUFFER_SIZE_64, "%d\n", j + 1);
            } else {
                const char *address = psbt->detail->from->data[j].has_address ? psbt->detail->from->data[j].address : INPUT_ADDRESS_UNAVAILABLE;
                size_t size = strlen(address) + 1;
                indata[i][j] = SRAM_MALLOC(size);
                strcpy_s(indata[i][j], size, address);
            }
        }
    }
    return (void *)indata;
}

void *GetPsbtOutputDetailData(uint8_t *row, uint8_t *col, void *param)
{
    DisplayTx *psbt = (DisplayTx *)param;
    *col = 2;
    *row = psbt->detail->to->size;
    int i = 0, j = 0;
    char ***indata = (char ***)SRAM_MALLOC(sizeof(char **) * *col);
    for (i = 0; i < *col; i++) {
        indata[i] = SRAM_MALLOC(sizeof(char *) * *row);
        for (j = 0; j < *row; j++) {
            indata[i][j] = SRAM_MALLOC(BUFFER_SIZE_64);
            if (i == 0) {
                snprintf_s(indata[i][j], BUFFER_SIZE_64, "%d\n", j + 1);
            } else {
                strcpy_s(indata[i][j], BUFFER_SIZE_64, psbt->detail->to->data[j].address);
            }
        }
    }
    return (void *)indata;
}

void GetPsbtOverviewSize(uint16_t *width, uint16_t *height, void *param)
{
    DisplayTx *psbt = (DisplayTx *)param;
    *width = 408;
    *height = 16 + 30 + 8 + (psbt->overview->from->size - 1) * 8 + psbt->overview->from->size * 60 +
              16 + (psbt->overview->from->size - 1) * 8 + 30 + psbt->overview->to->size * 60 + 16;
}

void GetPsbtDetailSize(uint16_t *width, uint16_t *height, void *param)
{
    DisplayTx *psbt = (DisplayTx *)param;
    *width = 408;
    *height = 16 + 30 + 8 + (psbt->detail->from->size - 1) * 8 + psbt->detail->from->size * 60 +
              16 + (psbt->detail->from->size - 1) * 8 + 30 + psbt->detail->to->size * 60 + 16;
}

void FreePsbtUxtoMemory(void)
{
    CHECK_FREE_UR_RESULT(g_urResult, false);
    CHECK_FREE_UR_RESULT(g_urMultiResult, true);
    CHECK_FREE_PARSE_RESULT(g_parseResult);
    if (g_psbtBytes != NULL) {
        EXT_FREE(g_psbtBytes);
        g_psbtBytes = NULL;
    }
}

void FreeBtcMsgMemory(void)
{
    CHECK_FREE_UR_RESULT(g_urResult, false);
    CHECK_FREE_UR_RESULT(g_urMultiResult, true);
    CHECK_FREE_PARSE_MSG_RESULT(g_parseMsgResult);
}

static bool IsMultiSigTx(DisplayTx *data)
{
    return data->overview->is_multisig;
}

static bool NeedShowCheckInputValueHint(DisplayTx *data)
{
    return data->overview->has_witness_only_inputs;
}

static void OpenInputRefQrCode(lv_event_t *e)
{
    DisplayTxDetailInput *inputData = (DisplayTxDetailInput *)lv_event_get_user_data(e);
    if (inputData == NULL || inputData->input_txid == NULL) {
        return;
    }

    char url[128] = {0};
    char outpoint[160] = {0};
    snprintf_s(url, sizeof(url), "https://mempool.space/tx/%s", inputData->input_txid);
    snprintf_s(outpoint, sizeof(outpoint), "%s:\n%s:%u", "Outpoint", inputData->input_txid,
               (unsigned int)inputData->input_vout);

    GuiQRCodeHintBoxOpenCompact(url, "Input Reference", outpoint);
}

static bool IsAvalancheTx(DisplayTx *data)
{
    return strcmp(data->overview->network, "Avalanche BTC") == 0;
}



static void SetContentLableStyle(lv_obj_t *label)
{
    lv_obj_set_style_text_font(label, g_defIllustrateFont, LV_PART_MAIN);
    lv_obj_set_style_text_color(label, WHITE_COLOR, LV_PART_MAIN);
}

typedef struct ClickParamItem {
    lv_obj_t *amountValue;
    lv_obj_t *feeValue;
    DisplayTxOverview *overviewData;
    bool *isSat;
} ClickParamItem_t;

static void SwitchValueUnit(lv_event_t *e)
{
    ClickParamItem_t *item = (ClickParamItem_t *)lv_event_get_user_data(e);
    if (item != NULL) {
        char feeText[BUFFER_SIZE_64] = {0};
        if (*(item->isSat) == true) {
            lv_label_set_text(item->amountValue, item->overviewData->total_output_amount);
            FormatFeeText(feeText, sizeof(feeText), item->overviewData->fee_amount,
                          item->overviewData->fee_is_lower_bound, item->overviewData->fee_is_unknown);
            lv_label_set_text(item->feeValue, feeText);
        } else {
            lv_label_set_text(item->amountValue, item->overviewData->total_output_sat);
            FormatFeeText(feeText, sizeof(feeText), item->overviewData->fee_sat,
                          item->overviewData->fee_is_lower_bound, item->overviewData->fee_is_unknown);
            lv_label_set_text(item->feeValue, feeText);
        }
        *item->isSat = !(*item->isSat);
    }
}

static ClickParamItem_t clickParam;
static bool isSat = false;

static void FormatFeeText(char *out, size_t outLen, const char *feeText, bool isLowerBound, bool isUnknown)
{
    if (isUnknown) {
        strcpy_s(out, outLen, "Unknown");
    } else if (isLowerBound) {
        snprintf_s(out, outLen, ">= %s", feeText);
    } else {
        strcpy_s(out, outLen, feeText);
    }
}

static lv_obj_t *CreateSignStatusView(lv_obj_t *parent, char *multi_sig_status, lv_obj_t *lastView)
{
    lv_obj_t *signStatusContainer = GuiCreateContainerWithParent(parent, 408, 62);
    if (lastView == NULL) {
        lv_obj_align(signStatusContainer, LV_ALIGN_DEFAULT, 0, 0);
    } else {
        lv_obj_align_to(signStatusContainer, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);
    }
    GuiSetTransactionContainerStyle(signStatusContainer);

    lv_obj_t *label = lv_label_create(signStatusContainer);
    lv_label_set_text(label, "Status");
    lv_obj_align(label, LV_ALIGN_DEFAULT, 24, 16);
    GuiSetTransactionTitleStyle(label);

    lv_obj_t *value = lv_label_create(signStatusContainer);
    lv_label_set_text(value, multi_sig_status);
    lv_obj_align_to(value, label, LV_ALIGN_OUT_RIGHT_MID, 16, 0);
    SetContentLableStyle(value);

    return signStatusContainer;
}

static lv_obj_t *CreateAvalancheNoticeView(lv_obj_t *parent, lv_obj_t *lastView)
{
    lv_obj_t *noticeContainer = GuiCreateContainerWithParent(parent, 408, 182);
    if (lastView == NULL) {
        lv_obj_align(noticeContainer, LV_ALIGN_DEFAULT, 0, 0);
    } else {
        lv_obj_align_to(noticeContainer, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);
    }
    GuiSetTransactionContainerStyle(noticeContainer);

    lv_obj_t *img = GuiCreateImg(noticeContainer, &imgNotice);
    lv_obj_align(img, LV_ALIGN_DEFAULT, 24, 24);

    lv_obj_t *label = GuiCreateIllustrateLabel(noticeContainer, _("Notice"));
    lv_obj_set_style_text_color(label, ORANGE_COLOR, LV_PART_MAIN);
    lv_obj_align_to(label, img, LV_ALIGN_OUT_RIGHT_MID, 8, 0);

    label = GuiCreateIllustrateLabel(noticeContainer, _("btc_avalanche_notice"));
    lv_obj_align(label, LV_ALIGN_DEFAULT, 24, 68);
    lv_obj_set_width(label, 360);

    return noticeContainer;
}

static lv_obj_t *CreateCheckInputValueHintView(lv_obj_t *parent, lv_obj_t *lastView)
{
    lv_obj_t *hintView = CreateNoticeCard(parent, _("btc_check_input_value_hint"));
    if (lastView == NULL) {
        lv_obj_align(hintView, LV_ALIGN_DEFAULT, 0, 0);
    } else {
        lv_obj_align_to(hintView, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);
    }

    return hintView;
}

static lv_obj_t *CreateSighashWarningView(lv_obj_t *parent, lv_obj_t *lastView, const char *warningText)
{
    uint16_t height = 24 + 36 + 8 + 24;
    lv_obj_t *warningView = GuiCreateContainerWithParent(parent, 408, 24);
    lv_obj_set_style_radius(warningView, 24, LV_PART_MAIN | LV_STATE_DEFAULT);
    lv_obj_set_style_bg_color(warningView, RED_COLOR, LV_PART_MAIN | LV_STATE_DEFAULT);
    lv_obj_set_style_bg_opa(warningView, 30, LV_PART_MAIN | LV_STATE_DEFAULT);

    if (lastView == NULL) {
        lv_obj_align(warningView, LV_ALIGN_DEFAULT, 0, 0);
    } else {
        lv_obj_align_to(warningView, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);
    }

    lv_obj_t *warningIcon = GuiCreateImg(warningView, &imgWarningRed);
    lv_obj_align(warningIcon, LV_ALIGN_TOP_LEFT, 24, 24);

    lv_obj_t *titleLabel = GuiCreateTextLabel(warningView, "Warning");
    lv_obj_set_style_text_color(titleLabel, lv_color_hex(0xF55831), LV_PART_MAIN);
    lv_obj_align_to(titleLabel, warningIcon, LV_ALIGN_OUT_RIGHT_MID, 8, 0);

    lv_obj_t *contentLabel = GuiCreateIllustrateLabel(warningView, warningText);
    lv_obj_set_width(contentLabel, 360);
    lv_label_set_long_mode(contentLabel, LV_LABEL_LONG_WRAP);
    lv_obj_update_layout(contentLabel);
    height += lv_obj_get_self_height(contentLabel);
    lv_obj_set_height(warningView, height);
    lv_obj_align(contentLabel, LV_ALIGN_TOP_LEFT, 24, 68);

    return warningView;
}

static lv_obj_t *CreateInputRefView(lv_obj_t *parent, lv_obj_t *lastView, DisplayTxDetailInput *inputData)
{
    lv_obj_t *inputRefContainer = GuiCreateContainerWithParent(parent, 160, 30);
    lv_obj_set_style_bg_opa(inputRefContainer, 0, LV_PART_MAIN | LV_STATE_DEFAULT);
    lv_obj_set_style_border_width(inputRefContainer, 0, LV_PART_MAIN | LV_STATE_DEFAULT);
    lv_obj_set_style_pad_all(inputRefContainer, 0, LV_PART_MAIN | LV_STATE_DEFAULT);
    lv_obj_clear_flag(inputRefContainer, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(inputRefContainer, LV_OBJ_FLAG_CLICKABLE);
    lv_obj_align_to(inputRefContainer, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 12);
    lv_obj_add_event_cb(inputRefContainer, OpenInputRefQrCode, LV_EVENT_CLICKED, inputData);

    lv_obj_t *inputRefLabel = GuiCreateIllustrateLabel(inputRefContainer, "Input Ref");
    lv_obj_set_style_text_color(inputRefLabel, lv_color_hex(0x1BE0C6), LV_PART_MAIN);
    lv_obj_align(inputRefLabel, LV_ALIGN_LEFT_MID, 0, 0);
    lv_obj_clear_flag(inputRefLabel, LV_OBJ_FLAG_CLICKABLE);

    lv_obj_t *inputRefIcon = GuiCreateImg(inputRefContainer, &imgQrcodeTurquoise);
    lv_obj_align_to(inputRefIcon, inputRefLabel, LV_ALIGN_OUT_RIGHT_MID, 12, 0);
    lv_obj_clear_flag(inputRefIcon, LV_OBJ_FLAG_CLICKABLE);

    return inputRefContainer;
}

static lv_obj_t *CreateOverviewAmountView(lv_obj_t *parent, DisplayTxOverview *overviewData, lv_obj_t *lastView)
{
    lv_obj_t *amountContainer = GuiCreateContainerWithParent(parent, 408, 144);
    if (lastView == NULL) {
        lv_obj_align(amountContainer, LV_ALIGN_DEFAULT, 0, 0);
    } else {
        lv_obj_align_to(amountContainer, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);
    }
    GuiSetTransactionContainerStyle(amountContainer);

    lv_obj_t *label = lv_label_create(amountContainer);
    lv_label_set_text(label, "Amount");
    lv_obj_align(label, LV_ALIGN_DEFAULT, 24, 16);
    GuiSetTransactionTitleStyle(label);

    lv_obj_t *amountValue = lv_label_create(amountContainer);
    lv_label_set_text(amountValue, overviewData->total_output_amount);
    lv_obj_align_to(amountValue, label, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 4);

    lv_obj_set_style_text_font(amountValue, &openSansEnLittleTitle, LV_PART_MAIN);
    lv_obj_set_style_text_color(amountValue, lv_color_hex(16090890), LV_PART_MAIN);

    label = lv_label_create(amountContainer);
    lv_label_set_text(label, "Fee");
    lv_obj_align_to(label, amountValue, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 8);
    GuiSetTransactionTitleStyle(label);

    lv_obj_t *feeValue = lv_label_create(amountContainer);
    char feeText[BUFFER_SIZE_64] = {0};
    FormatFeeText(feeText, sizeof(feeText), overviewData->fee_amount,
                  overviewData->fee_is_lower_bound, overviewData->fee_is_unknown);
    lv_label_set_text(feeValue, feeText);
    lv_obj_align_to(feeValue, label, LV_ALIGN_OUT_RIGHT_MID, 16, 0);
    SetContentLableStyle(feeValue);

    if (overviewData->fee_larger_than_amount || overviewData->is_large_fee) {
        lv_obj_set_style_text_color(feeValue, lv_color_hex(0xf55831), LV_PART_MAIN);
    } else {
        lv_obj_set_style_text_color(feeValue, WHITE_COLOR, LV_PART_MAIN);
    }

    // only show switch icon when the network contains "Bitcoin Mainnet" or "Bitcoin Testnet"
    bool showSwitchIcon = (strstr(overviewData->network, "Bitcoin Mainnet") != NULL || strstr(overviewData->network, "Bitcoin Testnet") != NULL);
    if (showSwitchIcon) {
        lv_obj_t *switchIcon = GuiCreateImg(amountContainer, &imgConversion);
        lv_obj_align(switchIcon, LV_ALIGN_RIGHT_MID, -24, 0);
        lv_obj_add_flag(switchIcon, LV_OBJ_FLAG_CLICKABLE);

        clickParam.amountValue = amountValue;
        clickParam.feeValue = feeValue;
        clickParam.overviewData = overviewData;
        clickParam.isSat = &isSat;
        isSat = false;
        lv_obj_add_event_cb(switchIcon, SwitchValueUnit, LV_EVENT_CLICKED, &clickParam);
    }

    return amountContainer;
}

static lv_obj_t *CreateNetworkView(lv_obj_t *parent, char *network, lv_obj_t *lastView)
{
    lv_obj_t *networkContainer = GuiCreateContainerWithParent(parent, 408, 62);
    if (lastView == NULL) {
        lv_obj_align(networkContainer, LV_ALIGN_DEFAULT, 0, 0);
    } else {
        lv_obj_align_to(networkContainer, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);
    }
    GuiSetTransactionContainerStyle(networkContainer);

    lv_obj_t *label = lv_label_create(networkContainer);
    lv_label_set_text(label, "Network");
    lv_obj_align(label, LV_ALIGN_DEFAULT, 24, 16);
    GuiSetTransactionTitleStyle(label);

    lv_obj_t *networkValue = lv_label_create(networkContainer);
    lv_label_set_text(networkValue, network);
    lv_obj_align_to(networkValue, label, LV_ALIGN_OUT_RIGHT_MID, 16, 0);
    SetContentLableStyle(networkValue);
    return networkContainer;
}

static lv_obj_t *CreateSighashView(lv_obj_t *parent, char *sighashType, lv_obj_t *lastView)
{
    if (sighashType == NULL) {
        return lastView;
    }

    char *displayText = (char *)GetSighashDisplayText(sighashType);
    return CreateTransactionItemView(parent, "Sighash", displayText, lastView);
}

static lv_obj_t *CreatePsbtFromHeader(lv_obj_t *parent, const DisplayTx *tx)
{
    lv_obj_t *label = lv_label_create(parent);
    lv_label_set_text(label, "From");
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 16);
    GuiSetTransactionTitleStyle(label);
    if (tx->review == NULL || tx->detail->from->size == 0) {
        return label;
    }

    const VecFFI_DisplayTxDetailInput *inputs = tx->detail->from;
    unsigned pending = 0;
    unsigned signedCount = 0;
    for (size_t i = 0; i < inputs->size; ++i) {
        pending += inputs->data[i].need_sign;
        signedCount += inputs->data[i].wallet_signed;
    }

    lv_obj_t *count = lv_label_create(parent);
    GuiSetTransactionTitleStyle(count);
    if (pending > 0) {
        lv_label_set_text_fmt(count, "Will sign %u of %u", pending, (unsigned)inputs->size);
    } else if (signedCount > 0) {
        lv_label_set_text_fmt(count, "Signed %u of %u", signedCount, (unsigned)inputs->size);
    } else {
        lv_label_set_text(count, "Nothing to sign");
    }
    lv_obj_align(count, LV_ALIGN_TOP_RIGHT, -24, 16);
    return label;
}

static lv_obj_t *CreateOverviewFromView(lv_obj_t *parent, DisplayTx *txData, lv_obj_t *lastView)
{
    lv_obj_t *formContainer = GuiCreateContainerWithParent(parent, 408, 0);
    GuiSetTransactionContainerStyle(formContainer);
    lv_obj_align_to(formContainer, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);

    lastView = CreatePsbtFromHeader(formContainer, txData);

    PtrT_VecFFI_DisplayTxOverviewInput from = txData->overview->from;

    lv_obj_t *formInnerContainer;
    int fromContainerHeight = 78;
    bool hasMultiFromAddress = (from->size > 1);
    lv_obj_t *orderLabel;
    for (int i = 0; i < from->size; i++) {
        formInnerContainer = GuiCreateContainerWithParent(formContainer, 360, 0);
        lv_obj_set_style_bg_opa(formInnerContainer, 0, LV_PART_MAIN | LV_STATE_DEFAULT);

        if (hasMultiFromAddress) {
            orderLabel = lv_label_create(formInnerContainer);
            char str[BUFFER_SIZE_16] = {0};
            snprintf(str, sizeof(str), "%d", (i + 1));
            lv_label_set_text(orderLabel, str);
            lv_obj_align(orderLabel, LV_ALIGN_DEFAULT, 0, 0);
            GuiSetTransactionTitleStyle(orderLabel);
        }

        lv_obj_t *addressLabel = lv_label_create(formInnerContainer);
        lv_obj_set_width(addressLabel, 332);
        lv_label_set_long_mode(addressLabel, LV_LABEL_LONG_WRAP);
        lv_label_set_text(addressLabel, from->data[i].address != NULL ? from->data[i].address : INPUT_ADDRESS_UNAVAILABLE);
        SetContentLableStyle(addressLabel);

        if (hasMultiFromAddress) {
            lv_obj_align_to(addressLabel, orderLabel, LV_ALIGN_OUT_RIGHT_TOP, 16, 0);
        } else {
            lv_obj_align(addressLabel, LV_ALIGN_DEFAULT, 0, 0);
            lv_obj_update_layout(addressLabel);
        }

        int addressLabelHeight = lv_obj_get_y2(addressLabel);

        lv_obj_set_height(formInnerContainer, addressLabelHeight);

        lv_obj_align_to(formInnerContainer, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 8);

        fromContainerHeight += (addressLabelHeight + 8);
        lastView = formInnerContainer;
    }

    lv_obj_set_height(formContainer, fromContainerHeight);

    return formContainer;
}

// Bitcoin Cash only: the tokens in this input or output, below its address.
static lv_obj_t *CreateTokenView(lv_obj_t *parent, const char *token, lv_obj_t *lastView)
{
    if (token == NULL) {
        return lastView;
    }
    // The height of the lines is limited in cashtokens.rs, which counts on this width.
    lv_obj_t *label = lv_label_create(parent);
    lv_obj_set_width(label, 320);
    lv_label_set_long_mode(label, LV_LABEL_LONG_WRAP);
    lv_label_set_text(label, token);
    SetContentLableStyle(label);
    lv_obj_set_style_text_color(label, lv_color_hex(0xf5870a), LV_PART_MAIN);
    lv_obj_align_to(label, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 4);
    lv_obj_update_layout(label);
    return label;
}

static lv_obj_t *CreateOverviewToView(lv_obj_t *parent, DisplayTxOverview *overviewData, lv_obj_t *lastView)
{
    bool showChange = true;
#ifndef BTC_ONLY
    enum QRCodeType urType = URTypeUnKnown;
    if (g_isMulti) {
        urType = g_urMultiResult->ur_type;
    } else {
        urType = g_urResult->ur_type;
    }

    showChange = !CHECK_UR_TYPE();
#endif
    lv_obj_t *toContainer = GuiCreateContainerWithParent(parent, 408, 62);
    GuiSetTransactionContainerStyle(toContainer);
    lv_obj_align_to(toContainer, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);

    lv_obj_t *label = lv_label_create(toContainer);
    lv_label_set_text(label, "To");
    lv_obj_align(label, LV_ALIGN_DEFAULT, 24, 16);
    GuiSetTransactionTitleStyle(label);

    lastView = label;

    PtrT_VecFFI_DisplayTxOverviewOutput to = overviewData->to;

    lv_obj_t *toInnerContainer;
    int toContainerHeight = 78;
    bool hasMultiToAddress = (to->size > 1);
    lv_obj_t *toOrderLabel;

    for (int i = 0; i < to->size; i++) {
        toInnerContainer = GuiCreateContainerWithParent(toContainer, 360, 0);
        lv_obj_set_style_bg_opa(toInnerContainer, 0, LV_PART_MAIN | LV_STATE_DEFAULT);

        if (hasMultiToAddress) {
            toOrderLabel = lv_label_create(toInnerContainer);
            char str[BUFFER_SIZE_16] = {0};
            snprintf(str, sizeof(str), "%d", (i + 1));
            lv_label_set_text(toOrderLabel, str);
            lv_obj_align(toOrderLabel, LV_ALIGN_DEFAULT, 0, 0);
            GuiSetTransactionTitleStyle(toOrderLabel);
        }

        lv_obj_t *addressLabel = lv_label_create(toInnerContainer);
        lv_obj_set_width(addressLabel, 332);
        lv_label_set_long_mode(addressLabel, LV_LABEL_LONG_WRAP);
        lv_label_set_text(addressLabel, to->data[i].address);
        SetContentLableStyle(addressLabel);

        if (hasMultiToAddress) {
            lv_obj_align_to(addressLabel, toOrderLabel, LV_ALIGN_OUT_RIGHT_TOP, 16, 0);
        } else {
            lv_obj_align(addressLabel, LV_ALIGN_DEFAULT, 0, 0);
            lv_obj_update_layout(addressLabel);
        }

        int addressLabelHeight = lv_obj_get_y2(CreateTokenView(toInnerContainer, to->data[i].token, addressLabel));
        toContainerHeight += (addressLabelHeight);

        lv_obj_set_height(toInnerContainer, addressLabelHeight);
        if (to->data[i].is_mine && showChange) {
            lv_obj_t *changeContainer = GuiCreateContainerWithParent(toInnerContainer, 87, 30);
            lv_obj_set_style_radius(changeContainer, 16, LV_PART_MAIN | LV_STATE_DEFAULT);
            lv_obj_set_style_bg_color(changeContainer, WHITE_COLOR, LV_PART_MAIN | LV_STATE_DEFAULT);
            lv_obj_set_style_bg_opa(changeContainer, 30, LV_PART_MAIN | LV_STATE_DEFAULT);
            lv_obj_t *changeLabel = lv_label_create(changeContainer);
            // show change or receive label in the detail page view
            if (to->data[i].is_external) {
                lv_label_set_text(changeLabel, "Receive");
            } else {
                lv_label_set_text(changeLabel, "Change");
            }
            lv_obj_set_style_text_font(changeLabel, g_defIllustrateFont, LV_PART_MAIN);
            lv_obj_set_style_text_color(changeLabel, WHITE_COLOR, LV_PART_MAIN);
            lv_obj_set_style_text_opa(changeLabel, 163, LV_PART_MAIN);
            lv_obj_align(changeLabel, LV_ALIGN_CENTER, 0, 0);
            lv_obj_update_layout(changeContainer);
            int changeContainerHeight = lv_obj_get_y2(changeContainer);
            toContainerHeight += changeContainerHeight;

            lv_obj_set_height(toInnerContainer, addressLabelHeight + changeContainerHeight);

            lv_obj_update_layout(toInnerContainer);

            lv_obj_align(changeContainer, LV_ALIGN_BOTTOM_LEFT, 24, 0);
        }

        toContainerHeight += 8;

        lv_obj_align_to(toInnerContainer, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 8);

        lastView = toInnerContainer;
    }

    lv_obj_set_height(toContainer, toContainerHeight);

    return toContainer;
}

static lv_obj_t *CreateDetailAmountView(lv_obj_t *parent, DisplayTxDetail *detailData, lv_obj_t *lastView)
{
    lv_obj_t *amountContainer = GuiCreateContainerWithParent(parent, 408, 138);
    lv_obj_align_to(amountContainer, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);
    GuiSetTransactionContainerStyle(amountContainer);

    lv_obj_t *label = lv_label_create(amountContainer);
    lv_label_set_text(label, "Input Value");
    lv_obj_align(label, LV_ALIGN_DEFAULT, 24, 16);
    GuiSetTransactionTitleStyle(label);

    lv_obj_t *inputValue = lv_label_create(amountContainer);
    lv_label_set_text(inputValue, detailData->total_input_amount);
    lv_obj_align_to(inputValue, label, LV_ALIGN_OUT_RIGHT_MID, 16, 0);
    SetContentLableStyle(inputValue);

    lastView = label;
    label = lv_label_create(amountContainer);
    lv_label_set_text(label, "Output Value");
    lv_obj_align_to(label, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 8);
    GuiSetTransactionTitleStyle(label);

    lv_obj_t *outputValue = lv_label_create(amountContainer);
    lv_label_set_text(outputValue, detailData->total_output_amount);
    lv_obj_align_to(outputValue, label, LV_ALIGN_OUT_RIGHT_MID, 16, 0);
    SetContentLableStyle(outputValue);

    lastView = label;
    label = lv_label_create(amountContainer);
    lv_label_set_text(label, "Fee");
    lv_obj_align_to(label, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 8);
    GuiSetTransactionTitleStyle(label);

    lv_obj_t *feeValue = lv_label_create(amountContainer);
    char feeText[BUFFER_SIZE_64] = {0};
    FormatFeeText(feeText, sizeof(feeText), detailData->fee_amount,
                  detailData->fee_is_lower_bound, detailData->fee_is_unknown);
    lv_label_set_text(feeValue, feeText);
    lv_obj_align_to(feeValue, label, LV_ALIGN_OUT_RIGHT_MID, 16, 0);
    SetContentLableStyle(feeValue);

    return amountContainer;
}

static lv_obj_t *CreateDetailFromView(lv_obj_t *parent, DisplayTx *txData, lv_obj_t *lastView)
{
    const lv_coord_t dividerGap = 12;
    bool showChange = true;
#ifndef BTC_ONLY
    if (txData->review == NULL) {
        enum QRCodeType urType = g_isMulti ? g_urMultiResult->ur_type : g_urResult->ur_type;
        showChange = !CHECK_UR_TYPE();
    }
#endif

    lv_obj_t *formContainer = GuiCreateContainerWithParent(parent, 408, 0);
    GuiSetTransactionContainerStyle(formContainer);
    lv_obj_align_to(formContainer, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);

    lastView = CreatePsbtFromHeader(formContainer, txData);

    PtrT_VecFFI_DisplayTxDetailInput from = txData->detail->from;

    lv_obj_t *formInnerContainer;
    int fromContainerHeight = 78;
    lv_obj_t *orderLabel;
    for (int i = 0; i < from->size; i++) {
        formInnerContainer = GuiCreateContainerWithParent(formContainer, 360, 0);
        lv_obj_set_style_bg_opa(formInnerContainer, 0, LV_PART_MAIN | LV_STATE_DEFAULT);

        orderLabel = lv_label_create(formInnerContainer);
        char str[BUFFER_SIZE_16] = {0};
        snprintf(str, sizeof(str), "%d", (i + 1));
        lv_label_set_text(orderLabel, str);
        lv_obj_align(orderLabel, LV_ALIGN_DEFAULT, 0, 0);
        GuiSetTransactionTitleStyle(orderLabel);

        lv_obj_t *valueLabel = lv_label_create(formInnerContainer);
        lv_label_set_text(valueLabel, from->data[i].amount);
        lv_obj_set_style_text_font(valueLabel, &openSansEnIllustrate, LV_PART_MAIN);
        lv_obj_set_style_text_color(valueLabel, lv_color_hex(0xf5870a), LV_PART_MAIN);
        lv_obj_align_to(valueLabel, orderLabel, LV_ALIGN_OUT_RIGHT_TOP, 16, 0);
        DisplayTxDetailInput *input = &from->data[i];
        lv_coord_t headerHeight = lv_obj_get_height(valueLabel);
        if (txData->review != NULL && from->size > 1) {
            lv_obj_t *badge = lv_label_create(formInnerContainer);
            const char *status = input->need_sign ? "Will sign"
                                 : (input->wallet_signed ? "Signed" : "Will skip");
            lv_label_set_text(badge, status);
            lv_obj_set_style_text_font(badge, &openSansEnIllustrate, LV_PART_MAIN);
            lv_obj_set_style_text_color(badge, input->need_sign ? lv_color_hex(0xf5870a) : WHITE_COLOR, LV_PART_MAIN);
            lv_obj_set_style_text_opa(badge, input->need_sign ? LV_OPA_COVER : 163, LV_PART_MAIN);
            lv_obj_set_style_bg_color(badge, input->need_sign ? lv_color_hex(0xf5870a) : WHITE_COLOR, LV_PART_MAIN);
            lv_obj_set_style_bg_opa(badge, LV_OPA_10, LV_PART_MAIN);
            lv_obj_set_style_radius(badge, 16, LV_PART_MAIN);
            lv_obj_set_style_pad_hor(badge, 10, LV_PART_MAIN);
            lv_obj_set_style_pad_top(badge, 2, LV_PART_MAIN);
            lv_obj_update_layout(badge);
            lv_coord_t x = lv_obj_get_content_width(formInnerContainer) - lv_obj_get_width(badge);
            lv_coord_t badgeHeight = lv_obj_get_height(badge);
            if (lv_obj_get_x2(valueLabel) + 8 > x) {
                lv_obj_set_pos(badge, x, headerHeight + 4);
                headerHeight += 4 + badgeHeight;
            } else {
                lv_coord_t amountY = (badgeHeight - headerHeight) / 2 + 3;
                lv_obj_set_y(orderLabel, amountY);
                lv_obj_set_y(valueLabel, amountY);
                lv_obj_set_pos(badge, x, 0);
                headerHeight = LV_MAX(amountY + headerHeight, badgeHeight);
            }
        }

        lv_obj_t *addressLabel = lv_label_create(formInnerContainer);
        lv_obj_set_width(addressLabel, 332);
        lv_label_set_long_mode(addressLabel, LV_LABEL_LONG_WRAP);
        lv_label_set_text(addressLabel, from->data[i].has_address ? from->data[i].address : INPUT_ADDRESS_UNAVAILABLE);
        SetContentLableStyle(addressLabel);
        lv_obj_set_pos(addressLabel, 0, headerHeight + 4);
        lv_obj_update_layout(addressLabel);

        lv_obj_t *inputRefAnchor = CreateTokenView(formInnerContainer, input->token, addressLabel);
        const char *path = from->data[i].path;
        if (path != NULL && path[0] != '\0') {
            lv_obj_t *pathLabel = lv_label_create(formInnerContainer);
            lv_obj_set_width(pathLabel, 332);
            lv_label_set_long_mode(pathLabel, LV_LABEL_LONG_WRAP);
            if (input->is_mine && showChange) {
                lv_label_set_text_fmt(pathLabel, "%s · %s", input->is_external ? "Receive" : "Change", path);
            } else {
                lv_label_set_text(pathLabel, path);
            }
            GuiSetTransactionTitleStyle(pathLabel);
            lv_obj_align_to(pathLabel, inputRefAnchor, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 4);
            lv_obj_update_layout(pathLabel);
            inputRefAnchor = pathLabel;
        }

        const char *signingNote = NULL;
        if (txData->review != NULL) {
            if (!input->is_mine && !input->need_sign) {
                signingNote = "This input doesn't belong to the current wallet.";
            } else if (input->need_sign && input->has_required_signatures) {
                signingNote = "Enough signatures collected. This wallet will also sign.";
            }
        }
        if (signingNote != NULL) {
            lv_obj_t *reason = lv_label_create(formInnerContainer);
            lv_obj_set_style_text_font(reason, &openSansEnIllustrate, LV_PART_MAIN);
            lv_obj_set_style_text_color(reason, lv_color_hex(0xbdbbc0), LV_PART_MAIN);
            lv_obj_set_width(reason, 360);
            lv_label_set_long_mode(reason, LV_LABEL_LONG_WRAP);
            lv_label_set_text(reason, signingNote);
            lv_obj_align_to(reason, inputRefAnchor, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 4);
            inputRefAnchor = reason;
        }

        lv_obj_t *inputRefLabel = CreateInputRefView(formInnerContainer, inputRefAnchor, &from->data[i]);
        int inputHeight = lv_obj_get_y2(inputRefLabel);
        lv_obj_set_height(formInnerContainer, inputHeight);

        lv_coord_t rowGap = i == 0 ? 8 : dividerGap;
        lv_obj_align_to(formInnerContainer, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, rowGap);

        fromContainerHeight += inputHeight + rowGap;
        lastView = formInnerContainer;
        if (i + 1 < from->size) {
            lv_obj_t *divider = lv_obj_create(formContainer);
            lv_obj_remove_style_all(divider);
            lv_obj_set_size(divider, 360, 1);
            lv_obj_set_style_bg_color(divider, WHITE_COLOR, LV_PART_MAIN);
            lv_obj_set_style_bg_opa(divider, LV_OPA_10, LV_PART_MAIN);
            lv_obj_align_to(divider, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, dividerGap);
            lastView = divider;
            fromContainerHeight += dividerGap + 1;
        }
    }

    lv_obj_set_height(formContainer, fromContainerHeight);

    return formContainer;
}

static lv_obj_t *CreateDetailToView(lv_obj_t *parent, DisplayTxDetail *detailData, lv_obj_t *lastView)
{
    lv_obj_t *toContainer = GuiCreateContainerWithParent(parent, 408, 0);
    GuiSetTransactionContainerStyle(toContainer);
    lv_obj_align_to(toContainer, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);

    lv_obj_t *label = lv_label_create(toContainer);
    lv_label_set_text(label, "To");
    lv_obj_align(label, LV_ALIGN_DEFAULT, 24, 16);
    GuiSetTransactionTitleStyle(label);

    lastView = label;

    PtrT_VecFFI_DisplayTxDetailOutput to = detailData->to;

    lv_obj_t *toInnerContainer;
    int toContainerHeight = 78;
    lv_obj_t *orderLabel;
    for (int i = 0; i < to->size; i++) {
        toInnerContainer = GuiCreateContainerWithParent(toContainer, 360, 0);
        lv_obj_set_style_bg_opa(toInnerContainer, 0, LV_PART_MAIN | LV_STATE_DEFAULT);

        orderLabel = lv_label_create(toInnerContainer);
        char str[BUFFER_SIZE_16] = {0};
        snprintf(str, sizeof(str), "%d", (i + 1));
        lv_label_set_text(orderLabel, str);
        lv_obj_align(orderLabel, LV_ALIGN_DEFAULT, 0, 0);
        GuiSetTransactionTitleStyle(orderLabel);

        lv_obj_t *valueLabel = lv_label_create(toInnerContainer);
        lv_label_set_text(valueLabel, to->data[i].amount);
        lv_obj_set_style_text_font(valueLabel, &openSansEnIllustrate, LV_PART_MAIN);
        lv_obj_set_style_text_color(valueLabel, lv_color_hex(0xf5870a), LV_PART_MAIN);
        lv_obj_align_to(valueLabel, orderLabel, LV_ALIGN_OUT_RIGHT_TOP, 16, 0);
        // only show switch icon when the network contains "Bitcoin Mainnet" or "Bitcoin Testnet"
        bool showLabelIcon = (strstr(detailData->network, "Bitcoin Mainnet") != NULL || strstr(detailData->network, "Bitcoin Testnet") != NULL);
        if (to->data[i].is_mine && showLabelIcon) {
            lv_obj_t *changeContainer = GuiCreateContainerWithParent(toInnerContainer, 87, 30);
            lv_obj_set_style_radius(changeContainer, 16, LV_PART_MAIN | LV_STATE_DEFAULT);
            lv_obj_set_style_bg_color(changeContainer, WHITE_COLOR, LV_PART_MAIN | LV_STATE_DEFAULT);
            lv_obj_set_style_bg_opa(changeContainer, 30, LV_PART_MAIN | LV_STATE_DEFAULT);
            lv_obj_t *changeLabel = lv_label_create(changeContainer);
            if (to->data[i].is_external) {
                lv_label_set_text(changeLabel, "Receive");
            } else {
                lv_label_set_text(changeLabel, "Change");
            }
            lv_obj_set_style_text_font(changeLabel, g_defIllustrateFont, LV_PART_MAIN);
            lv_obj_set_style_text_color(changeLabel, WHITE_COLOR, LV_PART_MAIN);
            lv_obj_set_style_text_opa(changeLabel, 163, LV_PART_MAIN);
            lv_obj_align(changeLabel, LV_ALIGN_CENTER, 0, 0);

            lv_obj_align_to(changeContainer, valueLabel, LV_ALIGN_OUT_RIGHT_MID, 16, 0);

        }

        lv_obj_t *addressLabel = lv_label_create(toInnerContainer);
        lv_obj_set_width(addressLabel, 332);
        lv_label_set_long_mode(addressLabel, LV_LABEL_LONG_WRAP);
        lv_label_set_text(addressLabel, to->data[i].address);
        SetContentLableStyle(addressLabel);
        lv_obj_align_to(addressLabel, orderLabel, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 4);
        lv_obj_update_layout(addressLabel);

        int bottom = lv_obj_get_y2(CreateTokenView(toInnerContainer, to->data[i].token, addressLabel));

        lv_obj_set_height(toInnerContainer, bottom);
        lv_obj_align_to(toInnerContainer, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 8);

        toContainerHeight += (bottom + 8);
        lastView = toInnerContainer;
    }

    lv_obj_set_height(toContainer, toContainerHeight);

    return toContainer;
}

void GuiBtcTxOverview(lv_obj_t *parent, void *totalData)
{
    DisplayTx *txData = (DisplayTx *)totalData;
    DisplayTxOverview *overviewData = txData->overview;

    lv_obj_set_size(parent, 408, 444);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_CLICKABLE);

    lv_obj_t *lastView = NULL;

    if (NeedShowSighashWarning(txData)) {
        lastView = CreateSighashWarningView(parent, lastView, GetSighashWarningText(txData));
    }

    if (overviewData->is_large_fee) {
        lastView = CreateSighashWarningView(parent, lastView, _("utxo_large_fee_warning"));
    }

    if (NeedShowCheckInputValueHint(txData)) {
        lastView = CreateCheckInputValueHintView(parent, lastView);
    }

    if (IsMultiSigTx(txData)) {
        lastView = CreateSignStatusView(parent, overviewData->sign_status, lastView);
    }

    if (IsAvalancheTx(txData)) {
        lastView = CreateAvalancheNoticeView(parent, lastView);
    }
    lastView = CreateOverviewAmountView(parent, overviewData, lastView);
    lastView = CreateNetworkView(parent, overviewData->network, lastView);
    lastView = CreateOverviewFromView(parent, txData, lastView);
    CreateOverviewToView(parent, overviewData, lastView);
}

void GuiBtcTxDetail(lv_obj_t *parent, void *totalData)
{

    DisplayTx *txData = (DisplayTx *)totalData;
    DisplayTxDetail *detailData = txData->detail;

    lv_obj_set_size(parent, 408, 444);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_CLICKABLE);

    lv_obj_t *lastView = NULL;
    if (IsMultiSigTx(txData)) {
        lastView = CreateSignStatusView(parent, detailData->sign_status, lastView);
    }
    lastView = CreateNetworkView(parent, detailData->network, lastView);
    lastView = CreateSighashView(parent, txData->overview->sighash_type, lastView);
    lastView = CreateDetailAmountView(parent, detailData, lastView);
    lastView = CreateDetailFromView(parent, txData, lastView);
    CreateDetailToView(parent, detailData, lastView);
}

static bool NeedShowSighashWarning(DisplayTx *data)
{
    if (data == NULL || data->overview == NULL) {
        return false;
    }

    return data->overview->is_sighash_single || data->overview->is_sighash_none;
}

static const char *GetSighashWarningText(DisplayTx *data)
{
    if (data == NULL || data->overview == NULL) {
        return NULL;
    }

    if (data->overview->is_sighash_single) {
        return _("btc_sighash_single_warning");
    }

    if (data->overview->is_sighash_none) {
        return _("btc_sighash_none_warning");
    }

    return NULL;
}

static const char *GetSighashDisplayText(const char *sighashType)
{
    if (sighashType == NULL) {
        return "";
    }

    if (!strcmp(sighashType, "ALL")) {
        return "All";
    }
    if (!strcmp(sighashType, "NONE")) {
        return "None";
    }
    if (!strcmp(sighashType, "SINGLE")) {
        return "Single";
    }
    if (!strcmp(sighashType, "ALL|ANYONE_CAN_PAY")) {
        return "All | Anyone Can Pay";
    }
    if (!strcmp(sighashType, "NONE|ANYONE_CAN_PAY")) {
        return "None | Anyone Can Pay";
    }
    if (!strcmp(sighashType, "SINGLE|ANYONE_CAN_PAY")) {
        return "Single | Anyone Can Pay";
    }

    return sighashType;
}

void GuiBtcMsg(lv_obj_t *parent, void *totalData)
{
    DisplayBtcMsg *msgData = (DisplayBtcMsg *)totalData;
    lv_obj_set_size(parent, 408, 444);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_CLICKABLE);

    lv_obj_t *lastView = NULL;
    if (msgData->address != NULL) {
        lastView = CreateTransactionItemViewWithHint(parent, _("Address"), msgData->address, lastView, _("sign_message_check_address"));
    }
    lastView = CreateTransactionItemView(parent, _("Message"), msgData->detail, lastView);
}
