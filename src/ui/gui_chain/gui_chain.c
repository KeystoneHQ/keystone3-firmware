#include "gui_chain.h"

#include "define.h"
#include "keystore.h"
#include "user_memory.h"
#ifdef COMPILE_SIMULATOR
#include "simulator_model.h"
#endif

typedef TransactionCheckResult *(*CheckUrResultHandler)(void);

typedef struct {
    ViewType type;
    GenerateUR handler;
    GenerateUR unlimitHandler;
    CheckUrResultHandler checkHandler;
    GuiChainCoinType coinType;
    GuiRemapViewType remapType;
} ViewHandlerEntry;

bool CheckViewTypeIsAllow(uint8_t viewType)
{
#ifdef WEB3_VERSION
    switch (ViewTypeReMap(viewType)) {
    case REMAPVIEW_ETH:
    case REMAPVIEW_ETH_PERSONAL_MESSAGE:
    case REMAPVIEW_ETH_TYPEDDATA:
    case REMAPVIEW_SOL:
    case REMAPVIEW_SOL_MESSAGE:
    case REMAPVIEW_BTC:
    case REMAPVIEW_BTC_MESSAGE:
    case REMAPVIEW_COSMOS:
    case REMAPVIEW_SUI_SIGN_MESSAGE_HASH:
    case REMAPVIEW_ADA_SIGN_TX_HASH:
    case REMAPVIEW_ADA:
    case REMAPVIEW_ADA_SIGN_DATA:
    case REMAPVIEW_ADA_CATALYST:
    case REMAPVIEW_APT:
    case REMAPVIEW_NEAR:
    case REMAPVIEW_AVAX:
    case REMAPVIEW_TRX:
    case REMAPVIEW_TRX_PERSONAL_MESSAGE:
        return true;
    default:
        return false;
    }
#endif
#ifdef CYPHERPUNK_VERSION
    GuiRemapViewType remapType = ViewTypeReMap(viewType);
    return remapType == REMAPVIEW_BTC ||
           remapType == REMAPVIEW_BTC_MESSAGE ||
           remapType == REMAPVIEW_ZCASH ||
           remapType == REMAPVIEW_ZCASH_BATCH_TX;
#endif
    return false;
}

static const ViewHandlerEntry g_viewHandlerMap[] = {
    {BtcNativeSegwitTx, GuiGetBtcSignQrCodeData, GuiGetBtcSignUrDataUnlimited, GuiGetPsbtCheckResult, CHAIN_BTC, REMAPVIEW_BTC},
    {BtcSegwitTx, GuiGetBtcSignQrCodeData, GuiGetBtcSignUrDataUnlimited, GuiGetPsbtCheckResult, CHAIN_BTC, REMAPVIEW_BTC},
    {BtcLegacyTx, GuiGetBtcSignQrCodeData, GuiGetBtcSignUrDataUnlimited, GuiGetPsbtCheckResult, CHAIN_BTC, REMAPVIEW_BTC},
    {BtcTx, GuiGetBtcSignQrCodeData, GuiGetBtcSignUrDataUnlimited, GuiGetPsbtCheckResult, CHAIN_BTC, REMAPVIEW_BTC},
    {BtcMsg, GuiGetBtcSignQrCodeData, GuiGetBtcSignUrDataUnlimited, GuiGetPsbtCheckResult, CHAIN_BTC, REMAPVIEW_BTC_MESSAGE},

#ifdef WEB3_VERSION
    {LtcTx, GuiGetBtcSignQrCodeData, GuiGetBtcSignUrDataUnlimited, GuiGetPsbtCheckResult, CHAIN_LTC, REMAPVIEW_BTC},
    {DogeTx, GuiGetBtcSignQrCodeData, GuiGetBtcSignUrDataUnlimited, GuiGetPsbtCheckResult, CHAIN_DOGE, REMAPVIEW_BTC},
    {DashTx, GuiGetBtcSignQrCodeData, GuiGetBtcSignUrDataUnlimited, GuiGetPsbtCheckResult, CHAIN_DASH, REMAPVIEW_BTC},
    {BchTx, GuiGetBtcSignQrCodeData, GuiGetBtcSignUrDataUnlimited, GuiGetPsbtCheckResult, CHAIN_BCH, REMAPVIEW_BTC},
    {EthTx, GuiGetEthSignQrCodeData, GuiGetEthSignUrDataUnlimited, GuiGetEthCheckResult, CHAIN_ETH, REMAPVIEW_ETH},
    {EthPersonalMessage, GuiGetEthSignQrCodeData, GuiGetEthSignUrDataUnlimited, GuiGetEthCheckResult, CHAIN_ETH, REMAPVIEW_ETH_PERSONAL_MESSAGE},
    {EthTypedData, GuiGetEthSignQrCodeData, GuiGetEthSignUrDataUnlimited, GuiGetEthTypedDataCheckResult, CHAIN_ETH, REMAPVIEW_ETH_TYPEDDATA},
    {TronTx, GuiGetTrxSignQrCodeData, GuiGetTrxSignUrDataUnlimited, GuiGetTrxCheckResult, CHAIN_TRX, REMAPVIEW_TRX},
    {TronPersonalMessage, GuiGetTrxSignQrCodeData, GuiGetTrxSignUrDataUnlimited, GuiGetTrxCheckResult, CHAIN_TRX, REMAPVIEW_TRX_PERSONAL_MESSAGE},
    {TronSwapTx, GuiGetTrxSignQrCodeData, GuiGetTrxSignUrDataUnlimited, GuiGetTrxCheckResult, CHAIN_TRX, REMAPVIEW_TRX_SWAP},

    // avax
    {AvaxTx, GuiGetAvaxSignQrCodeData, GuiGetAvaxSignUrDataUnlimited, GuiGetAvaxCheckResult, CHAIN_AVAX, REMAPVIEW_AVAX},

    // must get from GuiGetCosmosTxChain
    {CosmosTx, GuiGetCosmosSignQrCodeData, GuiGetCosmosSignQrCodeData, GuiGetCosmosCheckResult, CHAIN_ATOM, REMAPVIEW_COSMOS},
    {CosmosEvmTx, GuiGetCosmosSignQrCodeData, GuiGetCosmosSignQrCodeData, GuiGetCosmosCheckResult, CHAIN_ATOM, REMAPVIEW_COSMOS},

    {SuiTx, GuiGetSuiSignQrCodeData, NULL, GuiGetSuiCheckResult, CHAIN_SUI, REMAPVIEW_SUI},
    {SuiSignMessageHash, GuiGetSuiSignHashQrCodeData, GuiGetSuiSignHashQrCodeData, GuiGetSuiSignHashCheckResult, CHAIN_SUI, REMAPVIEW_SUI_SIGN_MESSAGE_HASH},

    {IotaTx, GuiGetIotaSignQrCodeData, NULL, GuiGetIotaCheckResult, CHAIN_IOTA, REMAPVIEW_IOTA},
    {IotaSignMessageHash, GuiGetIotaSignHashQrCodeData, GuiGetIotaSignHashQrCodeData, GuiGetIotaSignHashCheckResult, CHAIN_IOTA, REMAPVIEW_IOTA_SIGN_MESSAGE_HASH},

    {SolanaTx, GuiGetSolSignQrCodeData, GuiGetSolSignQrCodeData, GuiGetSolCheckResult, CHAIN_SOL, REMAPVIEW_SOL},
    {SolanaMessage, GuiGetSolSignQrCodeData, GuiGetSolSignQrCodeData, GuiGetSolCheckResult, CHAIN_SOL, REMAPVIEW_SOL_MESSAGE},

    {AptosTx, GuiGetAptosSignQrCodeData, NULL, GuiGetAptosCheckResult, CHAIN_APT, REMAPVIEW_APT},

    {NearTx, GuiGetNearSignQrCodeData, NULL, GuiGetNearCheckResult, CHAIN_NEAR, REMAPVIEW_NEAR},

    {CardanoSignTxHash, GuiGetAdaSignTxHashQrCodeData, GuiGetAdaSignTxHashQrCodeData, GuiGetAdaSignTxHashCheckResult, CHAIN_ADA, REMAPVIEW_ADA_SIGN_TX_HASH},
    {CardanoSignData, GuiGetAdaSignSignDataQrCodeData, GuiGetAdaSignSignDataQrCodeData, GuiGetAdaSignDataCheckResult, CHAIN_ADA, REMAPVIEW_ADA_SIGN_DATA},
    {CardanoSignCip8Data, GuiGetAdaSignSignCip8DataQrCodeData, GuiGetAdaSignSignCip8DataQrCodeData, GuiGetAdaSignCip8DataCheckResult, CHAIN_ADA, REMAPVIEW_ADA_SIGN_DATA},
    {CardanoCatalystVotingRegistration, GuiGetAdaSignCatalystVotingRegistrationQrCodeData, GuiGetAdaSignCatalystVotingRegistrationQrCodeData, GuiGetAdaCatalystCheckResult, CHAIN_ADA, REMAPVIEW_ADA_CATALYST},
    {CardanoTx, GuiGetAdaSignQrCodeData, GuiGetAdaSignUrDataUnlimited, GuiGetAdaCheckResult, CHAIN_ADA, REMAPVIEW_ADA},

    {XRPTx, GuiGetXrpSignQrCodeData, NULL, GuiGetXrpCheckResult, CHAIN_XRP, REMAPVIEW_XRP},

    {ArweaveTx, GuiGetArweaveSignQrCodeData, NULL, GuiGetArCheckResult, CHAIN_ARWEAVE, REMAPVIEW_AR},
    {ArweaveMessage, GuiGetArweaveSignQrCodeData, NULL, GuiGetArCheckResult, CHAIN_ARWEAVE, REMAPVIEW_AR_MESSAGE},
    {ArweaveDataItem, GuiGetArweaveSignQrCodeData, NULL, GuiGetArCheckResult, CHAIN_ARWEAVE, REMAPVIEW_AR_DATAITEM},

    {StellarTx, GuiGetStellarSignQrCodeData, NULL, GuiGetStellarCheckResult, CHAIN_STELLAR, REMAPVIEW_STELLAR},
    {StellarHash, GuiGetStellarSignQrCodeData, NULL, GuiGetStellarCheckResult, CHAIN_STELLAR, REMAPVIEW_STELLAR_HASH},

    {TonTx, GuiGetTonSignQrCodeData, NULL, GuiGetTonCheckResult, CHAIN_TON, REMAPVIEW_TON},
    {TonSignProof, GuiGetTonProofSignQrCodeData, NULL, GuiGetTonCheckResult, CHAIN_TON, REMAPVIEW_TON_SIGNPROOF},
    {ZcashTx, GuiGetZcashSignQrCodeData, NULL, NULL, CHAIN_ZCASH, REMAPVIEW_ZCASH},
#endif

#ifdef CYPHERPUNK_VERSION
    {ZcashTx, GuiGetZcashSignQrCodeData, GuiGetZcashSignUrDataUnlimited, NULL, CHAIN_ZCASH, REMAPVIEW_ZCASH},
    {ZcashBatchTx, GuiGetZcashBatchSignQrCodeData, GuiGetZcashBatchSignUrDataUnlimited, GuiGetZcashBatchCheckResult, CHAIN_ZCASH, REMAPVIEW_ZCASH_BATCH_TX},
    {XmrOutput, GuiGetMoneroKeyimagesQrCodeData, NULL, GuiGetMoneroOutputCheckResult, CHAIN_XMR, REMAPVIEW_XMR_OUTPUT},
    {XmrTxUnsigned, GuiGetMoneroSignedTransactionQrCodeData, NULL, GuiGetMoneroUnsignedTxCheckResult, CHAIN_XMR, REMAPVIEW_XMR_UNSIGNED},
#endif
};

static const ViewHandlerEntry *GetViewHandlerEntry(ViewType viewType);

/// Checks a parsed request. `overUsb` says whether it came over USB rather than QR.
PtrT_TransactionCheckResult CheckUrResult(uint8_t viewType, bool overUsb)
{
#ifndef BTC_ONLY
    // Only the Zcash check depends on the transport: it refuses Bonsai requests over USB.
    if (viewType == ZcashTx) {
        return GuiGetZcashCheckResult(overUsb);
    }
#endif
    (void)overUsb;
    const ViewHandlerEntry *entry = GetViewHandlerEntry(viewType);
    if (entry != NULL && entry->checkHandler != NULL) {
        return entry->checkHandler();
    }
    return NULL;
}

GuiChainCoinType ViewTypeToChainTypeSwitch(uint8_t viewType)
{
#ifdef WEB3_VERSION
    if (viewType == CosmosTx || viewType == CosmosEvmTx) {
        return GuiGetCosmosTxChain();
    }
#endif

    const ViewHandlerEntry *entry = GetViewHandlerEntry(viewType);
    if (entry != NULL) {
        return entry->coinType;
    }
    return CHAIN_BUTT;
}

#ifdef WEB3_VERSION
bool IsMessageType(uint8_t type)
{
    return type == EthPersonalMessage || type == EthTypedData || type == TronPersonalMessage ||
           IsCosmosMsg(type) || type == SolanaMessage || IsAptosMsg(type) ||
           IsIotaMsg(type) || type == BtcMsg || type == ArweaveMessage || type == CardanoSignData || type == CardanoSignCip8Data;
}

bool isCatalystVotingRegistration(uint8_t type)
{
    return type == CardanoCatalystVotingRegistration;
}

bool isTonSignProof(uint8_t type)
{
    return type == TonSignProof;
}
#endif

static GenerateUR UrGenerator(ViewType viewType, bool isMulti)
{
    const ViewHandlerEntry *entry = GetViewHandlerEntry(viewType);
    if (entry != NULL) {
        return isMulti ? entry->handler : entry->unlimitHandler;
    }
    return NULL;
}

GuiRemapViewType ViewTypeReMap(uint8_t viewType)
{
    const ViewHandlerEntry *entry = GetViewHandlerEntry(viewType);
    if (entry != NULL) {
        return entry->remapType;
    }
    return REMAPVIEW_BUTT;
}

GenerateUR GetUrGenerator(ViewType viewType)
{
    return UrGenerator(viewType, true);
}

GenerateUR GetSingleUrGenerator(ViewType viewType)
{
    return UrGenerator(viewType, false);
}

static const ViewHandlerEntry *GetViewHandlerEntry(ViewType viewType)
{
    for (size_t i = 0; i < NUMBER_OF_ARRAYS(g_viewHandlerMap); i++) {
        if (g_viewHandlerMap[i].type == viewType) {
            return &g_viewHandlerMap[i];
        }
    }
    return NULL;
}

UREncodeResult *SignInternal(SignFn sign_func, void *data)
{
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    UREncodeResult *encodeResult = NULL;
    uint8_t seed[SEED_LEN] = {0};
    int ret = 0;

    do {
        ret = GetAccountSeed(GetCurrentAccountIndex(), seed, SecretCacheGetPassword());
        if (ret != 0) {
            break;
        }

        int len = GetMnemonicType() == MNEMONIC_TYPE_BIP39 ? sizeof(seed) : GetCurrentAccountEntropyLen();
        encodeResult = sign_func(data, seed, len);
        CHECK_CHAIN_BREAK(encodeResult);
    } while (0);

    memset_s(seed, sizeof(seed), 0, sizeof(seed));
    ClearSecretCache();
    SetLockScreen(enable);

    return encodeResult;
}
