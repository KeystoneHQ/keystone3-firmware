#include <stdio.h>
#include <string.h>
#include "define.h"
#include "cjson/cJSON.h"
#include "sha256.h"
#include "flash_address.h"
#include "drv_gd25qxx.h"
#include "drv_trng.h"
#include "keystore.h"
#include "user_memory.h"
#include "account_public_info.h"
#include "account_manager.h"
#include "se_manager.h"
#include "se_interface.h"
#include "user_utils.h"
#include "librust_c.h"
#include "assert.h"
#include "gui.h"
#include "gui_views.h"
#include "gui_api.h"
#include "gui_home_widgets.h"
#include "user_fatfs.h"
#include "multi_sig_wallet_manager.h"
#include "zcash_multi_sig_wallet_manager.h"
#include "log_print.h"
#include "rsa.h"
#include "secret_cache.h"
#include "gui_model.h"

#define PUB_KEY_MAX_LENGTH                  1024 + 1
#define VERSION_MAX_LENGTH                  64
#define INVALID_ACCOUNT_INDEX               255
#ifndef BTC_ONLY
#define ZCASH_SFP_HEX_LEN                   (ZCASH_SFP_LEN * 2)
#define ZCASH_SFP_JSON_KEY                  "zcash_seed_fingerprint"
#endif
#ifdef CYPHERPUNK_VERSION
#define ZCASH_BONSAI_KEY_HEX_LEN            80
// "z3", the hex IV (16 bytes) and the hex ciphertext of the key padded to 96 bytes.
#define ZCASH_BONSAI_KEY_BLOB_LEN           226
#define ZCASH_BONSAI_KEY_JSON_KEY           "zcash_bonsai_main_key"
#endif

typedef struct {
    char *value;
    int32_t current;
} AccountPublicKeyItem_t;

typedef enum {
    ED25519,
    SECP256K1,
    BIP32_ED25519,
    RSA_KEY,
    LEDGER_BITBOX02,
    ZCASH_UFVK_ENCRYPTED,
    EDWARDS_25519,
    MONERO_PVK,
} PublicInfoType_t;

typedef struct {
    ChainType chain;
    PublicInfoType_t cryptoKey;
    char *name;
    char *path;
} ChainItem_t;

static bool GetPublicKeyFromJsonString(const char *string);
static char *GetJsonStringFromPublicKey(void);
static cJSON* ReadAndParseAccountJson(uint32_t *outAddr, uint32_t *outSize);
static void WriteJsonToFlash(uint32_t addr, cJSON *rootJson);
static uint32_t GetTemplateWalletValue(const char* walletName, const char* key, uint32_t defaultValue);
static void SetTemplateWalletValue(const char* walletName, const char* key, uint32_t value);
static void CleanupJson(cJSON* json);
static void FreePublicKeyRam(void);
static int32_t GetChainTableIndex(ChainType chain);
static void PrintInfo(void);
static void SetIsTempAccount(bool isTemp);
static int32_t SaveCurrentPublicInfoToFlash(uint8_t accountIndex, uint32_t addr);
#ifndef BTC_ONLY
static int32_t CalculateAndStoreZcashSFP(uint8_t *seed, int seedLen);
#ifdef CYPHERPUNK_VERSION
static bool IsZcashBonsaiSupportedForCurrentMnemonic(void);
static int32_t CalculateAndStoreZcashBonsaiKey(uint8_t *seed, int seedLen);
static int32_t EncryptZcashBonsaiKey(const uint8_t *cacheKey);
static bool DecryptZcashBonsaiKey(const uint8_t *cacheKey);
#endif
#endif
#ifdef CYPHERPUNK_VERSION
static bool IsValidZcashUfvkBlob(const char *value);
static SimpleResponse_c_char *DeriveEncryptedZcashUFVKV3WithCacheKey(
    uint8_t chain, const uint8_t *seed, int seedLen, const uint8_t *cacheKey,
    char *ufvkOut, uint32_t ufvkOutLen);
static SimpleResponse_c_char *DeriveEncryptedZcashUFVKV3(
    uint8_t accountIndex, uint8_t chain, const uint8_t *seed, int seedLen,
    const char *password, char *ufvkOut, uint32_t ufvkOutLen);
static int32_t ReplaceStoredZcashUFVK(uint8_t accountIndex, uint8_t chain,
                                      const SimpleResponse_c_char *encryptResult);
#endif

#ifdef BTC_ONLY
static void LoadCurrentAccountMultiReceiveIndex(void);
typedef struct {
    char verifyCode[BUFFER_SIZE_16];
    uint32_t index;
} MultiSigReceiveIndex_t;

static MultiSigReceiveIndex_t g_multiSigReceiveIndex[MAX_MULTI_SIG_WALLET_NUMBER];

static void ConvertXPub(char *dest, ChainType chainType);
uint32_t GetAccountMultiReceiveIndexFromFlash(char *verifyCode);

static void LoadCurrentAccountMultiReceiveIndex(void)
{
    for (int i = 0; i < MAX_MULTI_SIG_WALLET_NUMBER; i++) {
        memset_s(&g_multiSigReceiveIndex[i], sizeof(MultiSigReceiveIndex_t), 0, sizeof(MultiSigReceiveIndex_t));
        if (GetCurrenMultisigWalletByIndex(i) == NULL) {
            continue;
        }
        strcpy_s(g_multiSigReceiveIndex[i].verifyCode, BUFFER_SIZE_16, GetCurrenMultisigWalletByIndex(i)->verifyCode);
    }
}

static void replace(char *str, const char *old_str, const char *new_str)
{
    char *pos = strstr(str, old_str);
    if (pos != NULL) {
        size_t old_len = strlen(old_str);
        size_t new_len = strlen(new_str);
        size_t tail_len = strlen(pos + old_len);

        memmove(pos + new_len, pos + old_len, tail_len + 1);
        memcpy(pos, new_str, new_len);

        replace(pos + new_len, old_str, new_str);
    }
}

void ExportMultiSigXpub(ChainType chainType)
{
    ASSERT(chainType >= XPUB_TYPE_BTC_MULTI_SIG_P2SH);
    ASSERT(chainType <= XPUB_TYPE_BTC_MULTI_SIG_P2WSH_TEST);

    uint8_t mfp[4] = {0};
    GetMasterFingerPrint(mfp);
    char mfpHexStr[9] = {0};
    ByteArrayToHexStr(mfp, sizeof(mfp), mfpHexStr);

    char path[64] = {0};
    strncpy_s(path, sizeof(path), GetXPubPath(chainType), sizeof(path) - 1);
    replace(path, "M", "m");

    char xpub[128] = {0};
    ConvertXPub(xpub, chainType);

    char *jsonString = NULL;
    cJSON *rootJson;
    rootJson = cJSON_CreateObject();
    cJSON_AddItemToObject(rootJson, "xfp", cJSON_CreateString(mfpHexStr));
    cJSON_AddItemToObject(rootJson, "xpub", cJSON_CreateString(xpub));
    cJSON_AddItemToObject(rootJson, "path", cJSON_CreateString(path));
    jsonString = cJSON_PrintBuffered(rootJson, 1024, false);
    RemoveFormatChar(jsonString);

    char exportFileName[32] = {0};

    switch (chainType) {
    case XPUB_TYPE_BTC_MULTI_SIG_P2SH:
    case XPUB_TYPE_BTC_MULTI_SIG_P2SH_TEST:
        snprintf_s(exportFileName, sizeof(exportFileName), "0:%s_%s.json", mfpHexStr, "P2SH");
        break;
    case XPUB_TYPE_BTC_MULTI_SIG_P2WSH_P2SH:
    case XPUB_TYPE_BTC_MULTI_SIG_P2WSH_P2SH_TEST:
        snprintf_s(exportFileName, sizeof(exportFileName), "0:%s_%s.json", mfpHexStr, "P2SH-P2WSH");
        break;
    case XPUB_TYPE_BTC_MULTI_SIG_P2WSH:
    case XPUB_TYPE_BTC_MULTI_SIG_P2WSH_TEST:
        snprintf_s(exportFileName, sizeof(exportFileName), "0:%s_%s.json", mfpHexStr, "P2WSH");
        break;
    default:
        break;
    }

    int res = FatfsFileWrite(exportFileName, (uint8_t *)jsonString, strlen(jsonString));

    if (res == RES_OK) {
        printf("multi sig write to sdcard success\r\n");
    } else {
        printf("multi sig write to sdcard fail\r\n");
    }

    cJSON_Delete(rootJson);
    EXT_FREE(jsonString);
}

static void ConvertXPub(char *dest, ChainType chainType)
{
    SimpleResponse_c_char *result;

    char *xpub = GetCurrentAccountPublicKey(chainType);
    char head[] = "xpub";
    switch (chainType) {
    case XPUB_TYPE_BTC_MULTI_SIG_P2SH:
        break;
    case XPUB_TYPE_BTC_MULTI_SIG_P2WSH_P2SH:
        head[0] = 'Y';
        break;
    case XPUB_TYPE_BTC_MULTI_SIG_P2WSH:
        head[0] = 'Z';
        break;
    case XPUB_TYPE_BTC_MULTI_SIG_P2SH_TEST:
        head[0] = 't';
        break;
    case XPUB_TYPE_BTC_MULTI_SIG_P2WSH_P2SH_TEST:
        head[0] = 'U';
        break;
    case XPUB_TYPE_BTC_MULTI_SIG_P2WSH_TEST:
        head[0] = 'V';
        break;
    default:
        break;
    }
    result = xpub_convert_version(xpub, head);
    ASSERT(result);
    snprintf_s(dest, 128, "%s", result->data);
    free_simple_response_c_char(result);
}

void ExportMultiSigWallet(char *verifyCode, uint8_t accountIndex)
{
    ASSERT(accountIndex >= 0);
    ASSERT(accountIndex <= 2);

    MultiSigWalletItem_t *multiSigWalletItem = GetMultisigWalletByVerifyCode(verifyCode);
    if (multiSigWalletItem == NULL) {
        printf("multiSigWalletItem == NULL\r\n");
        return;
    }

    char exportFileName[32] = {0};
    snprintf_s(exportFileName, sizeof(exportFileName), "0:export-%s.txt", multiSigWalletItem->name);
    int res =  FatfsFileWrite(exportFileName, (uint8_t *)multiSigWalletItem->walletConfig, strlen(multiSigWalletItem->walletConfig));

    if (res == RES_OK) {
        printf("multi sig write to sdcard success\r\n");
    } else {
        printf("multi sig write to sdcard fail\r\n");
    }
}

uint32_t GetAccountMultiReceiveIndex(char *verifyCode)
{
    for (int i = 0; i < MAX_MULTI_SIG_WALLET_NUMBER; i++) {
        if (strcmp(g_multiSigReceiveIndex[i].verifyCode, verifyCode) == 0) {
            return g_multiSigReceiveIndex[i].index;
        }
    }
    return 0;
}

uint32_t GetAccountMultiReceiveIndexFromFlash(char *verifyCode)
{
    char key[BUFFER_SIZE_64] = {0};
    snprintf_s(key, sizeof(key), "multiRecvIndex_%s", verifyCode);
    return GetTemplateWalletValue("BTC", key, 0);
}

void SetAccountMultiReceiveIndex(uint32_t index, char *verifyCode)
{
    char key[BUFFER_SIZE_64] = {0};
    snprintf_s(key, sizeof(key), "multiRecvIndex_%s", verifyCode);
    for (int i = 0; i < MAX_MULTI_SIG_WALLET_NUMBER; i++) {
        if (strlen(g_multiSigReceiveIndex[i].verifyCode) == 0) {
            g_multiSigReceiveIndex[i].index = index;
            strcpy_s(g_multiSigReceiveIndex[i].verifyCode, BUFFER_SIZE_16, verifyCode);
            break;
        } else if (strcmp(g_multiSigReceiveIndex[i].verifyCode, verifyCode) == 0) {
            g_multiSigReceiveIndex[i].index = index;
            break;
        }
    }
    SetTemplateWalletValue("BTC", key, index);
}

void DeleteAccountMultiReceiveIndex(const char* chainName, char *verifyCode)
{
    uint32_t addr;
    char key[BUFFER_SIZE_64] = {0};
    snprintf_s(key, sizeof(key), "multiRecvIndex_%s", verifyCode);
    cJSON* rootJson = ReadAndParseAccountJson(&addr, NULL);

    cJSON* item = cJSON_GetObjectItem(rootJson, chainName);
    if (item == NULL) {
        item = cJSON_CreateObject();
        cJSON_AddItemToObject(rootJson, chainName, item);
    }

    cJSON* valueItem = cJSON_GetObjectItem(item, key);
    if (valueItem != NULL) {
        cJSON_DeleteItemFromObject(item, key);
    }

    WriteJsonToFlash(addr, rootJson);
    CleanupJson(rootJson);
    LoadCurrentAccountMultiReceiveIndex();
}

uint32_t GetAccountTestReceiveIndex(const char* chainName)
{
    return GetTemplateWalletValue(chainName, "testRecvIndex", 0);
}

void SetAccountTestReceiveIndex(const char* chainName, uint32_t index)
{
    SetTemplateWalletValue(chainName, "testRecvIndex", index);
}

uint32_t GetAccountTestReceivePath(const char* chainName)
{
    return GetTemplateWalletValue(chainName, "testRecvPath", 0);
}

void SetAccountTestReceivePath(const char* chainName, uint32_t index)
{
    SetTemplateWalletValue(chainName, "testRecvPath", index);
}
#endif

static cJSON *g_tempParsePhraseJson = NULL;
static AccountPublicKeyItem_t g_accountPublicInfo[XPUB_TYPE_NUM] = {0};
static uint8_t g_tempPublicKeyAccountIndex = INVALID_ACCOUNT_INDEX;
static bool g_isTempAccount = false;
#ifndef BTC_ONLY
static uint8_t g_zcashSeedFingerprint[ZCASH_SFP_LEN] = {0};
static bool g_zcashSeedFingerprintValid = false;
#endif
#ifdef CYPHERPUNK_VERSION
// Hex of the public key of the vault, Bonsai receiver 0 of Zcash account 0 on Mainnet, or empty.
// Only set once the stored copy is decrypted at unlock.
static char g_zcashBonsaiKey[ZCASH_BONSAI_KEY_HEX_LEN + 1] = {0};
// The stored copy, encrypted under the Zcash cache key like the UFVK, so the flash of a locked
// device doesn't give the vault address away.
static char g_zcashBonsaiKeyBlob[ZCASH_BONSAI_KEY_BLOB_LEN + 1] = {0};
#endif

// 1.0.1 support slip39 for ada
static const char g_xpubInfoVersion[] = "1.0.2";
static const char g_multiSigInfoVersion[] = "1.0.0";

static const ChainItem_t g_chainTable[] = {
    {XPUB_TYPE_BTC,                   SECP256K1,    "btc",                      "M/49'/0'/0'"       },
    {XPUB_TYPE_BTC_LEGACY,            SECP256K1,    "btc_legacy",               "M/44'/0'/0'"       },
    {XPUB_TYPE_BTC_NATIVE_SEGWIT,     SECP256K1,    "btc_nested_segwit",        "M/84'/0'/0'"       },
    {XPUB_TYPE_BTC_TAPROOT,           SECP256K1,    "btc_taproot",              "M/86'/0'/0'"       },
#ifdef WEB3_VERSION
    {XPUB_TYPE_LTC,                   SECP256K1,    "ltc",                      "M/49'/2'/0'"       },
    {XPUB_TYPE_LTC_NATIVE_SEGWIT,     SECP256K1,    "ltc_native_segwit",        "M/84'/2'/0'"       },
    {XPUB_TYPE_DOGE,                  SECP256K1,    "doge",                     "M/44'/3'/0'"       },
    {XPUB_TYPE_DASH,                  SECP256K1,    "dash",                     "M/44'/5'/0'"       },
    {XPUB_TYPE_BCH,                   SECP256K1,    "bch",                      "M/44'/145'/0'"     },
    {XPUB_TYPE_ETH_BIP44_STANDARD,    SECP256K1,    "eth_bip44_standard",       "M/44'/60'/0'"      },
    {XPUB_TYPE_ETH_LEDGER_LEGACY,     SECP256K1,    "eth_ledger_legacy",        "M/44'/60'/0'"      },
    {XPUB_TYPE_ETH_LEDGER_LIVE_0,     SECP256K1,    "eth_ledger_live_0",        "M/44'/60'/0'"      },
    {XPUB_TYPE_ETH_LEDGER_LIVE_1,     SECP256K1,    "eth_ledger_live_1",        "M/44'/60'/1'"      },
    {XPUB_TYPE_ETH_LEDGER_LIVE_2,     SECP256K1,    "eth_ledger_live_2",        "M/44'/60'/2'"      },
    {XPUB_TYPE_ETH_LEDGER_LIVE_3,     SECP256K1,    "eth_ledger_live_3",        "M/44'/60'/3'"      },
    {XPUB_TYPE_ETH_LEDGER_LIVE_4,     SECP256K1,    "eth_ledger_live_4",        "M/44'/60'/4'"      },
    {XPUB_TYPE_ETH_LEDGER_LIVE_5,     SECP256K1,    "eth_ledger_live_5",        "M/44'/60'/5'"      },
    {XPUB_TYPE_ETH_LEDGER_LIVE_6,     SECP256K1,    "eth_ledger_live_6",        "M/44'/60'/6'"      },
    {XPUB_TYPE_ETH_LEDGER_LIVE_7,     SECP256K1,    "eth_ledger_live_7",        "M/44'/60'/7'"      },
    {XPUB_TYPE_ETH_LEDGER_LIVE_8,     SECP256K1,    "eth_ledger_live_8",        "M/44'/60'/8'"      },
    {XPUB_TYPE_ETH_LEDGER_LIVE_9,     SECP256K1,    "eth_ledger_live_9",        "M/44'/60'/9'"      },
    {XPUB_TYPE_TRX,                   SECP256K1,    "trx",                      "M/44'/195'/0'"     },
    {XPUB_TYPE_COSMOS,                SECP256K1,    "cosmos",                   "M/44'/118'/0'"     },
    {XPUB_TYPE_SCRT,                  SECP256K1,    "scrt",                     "M/44'/529'/0'"     },
    {XPUB_TYPE_CRO,                   SECP256K1,    "cro",                      "M/44'/394'/0'"     },
    {XPUB_TYPE_IOV,                   SECP256K1,    "iov",                      "M/44'/234'/0'"     },
    {XPUB_TYPE_BLD,                   SECP256K1,    "bld",                      "M/44'/564'/0'"     },
    {XPUB_TYPE_KAVA,                  SECP256K1,    "kava",                     "M/44'/459'/0'"     },
    {XPUB_TYPE_TERRA,                 SECP256K1,    "terra",                    "M/44'/330'/0'"     },
    {XPUB_TYPE_XRP,                   SECP256K1,    "xrp",                      "M/44'/144'/0'"     },
    {XPUB_TYPE_THOR,                  SECP256K1,    "thor",                     "M/44'/931'/0'"     },
    {XPUB_TYPE_AVAX_BIP44_STANDARD,   SECP256K1,    "avax_c",                   "M/44'/60'/0'"      },
    {XPUB_TYPE_AVAX_X_P_0,            SECP256K1,    "avax_x_p_0",               "M/44'/9000'/0'"    },
    {XPUB_TYPE_AVAX_X_P_1,            SECP256K1,    "avax_x_p_1",               "M/44'/9000'/1'"    },
    {XPUB_TYPE_AVAX_X_P_2,            SECP256K1,    "avax_x_p_2",               "M/44'/9000'/2'"    },
    {XPUB_TYPE_AVAX_X_P_3,            SECP256K1,    "avax_x_p_3",               "M/44'/9000'/3'"    },
    {XPUB_TYPE_AVAX_X_P_4,            SECP256K1,    "avax_x_p_4",               "M/44'/9000'/4'"    },
    {XPUB_TYPE_AVAX_X_P_5,            SECP256K1,    "avax_x_p_5",               "M/44'/9000'/5'"    },
    {XPUB_TYPE_AVAX_X_P_6,            SECP256K1,    "avax_x_p_6",               "M/44'/9000'/6'"    },
    {XPUB_TYPE_AVAX_X_P_7,            SECP256K1,    "avax_x_p_7",               "M/44'/9000'/7'"    },
    {XPUB_TYPE_AVAX_X_P_8,            SECP256K1,    "avax_x_p_8",               "M/44'/9000'/8'"    },
    {XPUB_TYPE_AVAX_X_P_9,            SECP256K1,    "avax_x_p_9",               "M/44'/9000'/9'"    },
    {XPUB_TYPE_IOTA_0,                ED25519,      "iota_0",                   "M/44'/4218'/0'/0'/0'"},
    {XPUB_TYPE_IOTA_1,                ED25519,      "iota_1",                   "M/44'/4218'/1'/0'/0'"},
    {XPUB_TYPE_IOTA_2,                ED25519,      "iota_2",                   "M/44'/4218'/2'/0'/0'"},
    {XPUB_TYPE_IOTA_3,                ED25519,      "iota_3",                   "M/44'/4218'/3'/0'/0'"},
    {XPUB_TYPE_IOTA_4,                ED25519,      "iota_4",                   "M/44'/4218'/4'/0'/0'"},
    {XPUB_TYPE_IOTA_5,                ED25519,      "iota_5",                   "M/44'/4218'/5'/0'/0'"},
    {XPUB_TYPE_IOTA_6,                ED25519,      "iota_6",                   "M/44'/4218'/6'/0'/0'"},
    {XPUB_TYPE_IOTA_7,                ED25519,      "iota_7",                   "M/44'/4218'/7'/0'/0'"},
    {XPUB_TYPE_IOTA_8,                ED25519,      "iota_8",                   "M/44'/4218'/8'/0'/0'"},
    {XPUB_TYPE_IOTA_9,                ED25519,      "iota_9",                   "M/44'/4218'/9'/0'/0'"},
    {XPUB_TYPE_SOL_BIP44_0,           ED25519,      "sol_bip44_0",              "M/44'/501'/0'"     },
    {XPUB_TYPE_SOL_BIP44_1,           ED25519,      "sol_bip44_1",              "M/44'/501'/1'"     },
    {XPUB_TYPE_SOL_BIP44_2,           ED25519,      "sol_bip44_2",              "M/44'/501'/2'"     },
    {XPUB_TYPE_SOL_BIP44_3,           ED25519,      "sol_bip44_3",              "M/44'/501'/3'"     },
    {XPUB_TYPE_SOL_BIP44_4,           ED25519,      "sol_bip44_4",              "M/44'/501'/4'"     },
    {XPUB_TYPE_SOL_BIP44_5,           ED25519,      "sol_bip44_5",              "M/44'/501'/5'"     },
    {XPUB_TYPE_SOL_BIP44_6,           ED25519,      "sol_bip44_6",              "M/44'/501'/6'"     },
    {XPUB_TYPE_SOL_BIP44_7,           ED25519,      "sol_bip44_7",              "M/44'/501'/7'"     },
    {XPUB_TYPE_SOL_BIP44_8,           ED25519,      "sol_bip44_8",              "M/44'/501'/8'"     },
    {XPUB_TYPE_SOL_BIP44_9,           ED25519,      "sol_bip44_9",              "M/44'/501'/9'"     },
    {XPUB_TYPE_SOL_BIP44_10,          ED25519,      "sol_bip44_10",             "M/44'/501'/10'"    },
    {XPUB_TYPE_SOL_BIP44_11,          ED25519,      "sol_bip44_11",             "M/44'/501'/11'"    },
    {XPUB_TYPE_SOL_BIP44_12,          ED25519,      "sol_bip44_12",             "M/44'/501'/12'"    },
    {XPUB_TYPE_SOL_BIP44_13,          ED25519,      "sol_bip44_13",             "M/44'/501'/13'"    },
    {XPUB_TYPE_SOL_BIP44_14,          ED25519,      "sol_bip44_14",             "M/44'/501'/14'"    },
    {XPUB_TYPE_SOL_BIP44_15,          ED25519,      "sol_bip44_15",             "M/44'/501'/15'"    },
    {XPUB_TYPE_SOL_BIP44_16,          ED25519,      "sol_bip44_16",             "M/44'/501'/16'"    },
    {XPUB_TYPE_SOL_BIP44_17,          ED25519,      "sol_bip44_17",             "M/44'/501'/17'"    },
    {XPUB_TYPE_SOL_BIP44_18,          ED25519,      "sol_bip44_18",             "M/44'/501'/18'"    },
    {XPUB_TYPE_SOL_BIP44_19,          ED25519,      "sol_bip44_19",             "M/44'/501'/19'"    },
    {XPUB_TYPE_SOL_BIP44_20,          ED25519,      "sol_bip44_20",             "M/44'/501'/20'"    },
    {XPUB_TYPE_SOL_BIP44_21,          ED25519,      "sol_bip44_21",             "M/44'/501'/21'"    },
    {XPUB_TYPE_SOL_BIP44_22,          ED25519,      "sol_bip44_22",             "M/44'/501'/22'"    },
    {XPUB_TYPE_SOL_BIP44_23,          ED25519,      "sol_bip44_23",             "M/44'/501'/23'"    },
    {XPUB_TYPE_SOL_BIP44_24,          ED25519,      "sol_bip44_24",             "M/44'/501'/24'"    },
    {XPUB_TYPE_SOL_BIP44_25,          ED25519,      "sol_bip44_25",             "M/44'/501'/25'"    },
    {XPUB_TYPE_SOL_BIP44_26,          ED25519,      "sol_bip44_26",             "M/44'/501'/26'"    },
    {XPUB_TYPE_SOL_BIP44_27,          ED25519,      "sol_bip44_27",             "M/44'/501'/27'"    },
    {XPUB_TYPE_SOL_BIP44_28,          ED25519,      "sol_bip44_28",             "M/44'/501'/28'"    },
    {XPUB_TYPE_SOL_BIP44_29,          ED25519,      "sol_bip44_29",             "M/44'/501'/29'"    },
    {XPUB_TYPE_SOL_BIP44_30,          ED25519,      "sol_bip44_30",             "M/44'/501'/30'"    },
    {XPUB_TYPE_SOL_BIP44_31,          ED25519,      "sol_bip44_31",             "M/44'/501'/31'"    },
    {XPUB_TYPE_SOL_BIP44_32,          ED25519,      "sol_bip44_32",             "M/44'/501'/32'"    },
    {XPUB_TYPE_SOL_BIP44_33,          ED25519,      "sol_bip44_33",             "M/44'/501'/33'"    },
    {XPUB_TYPE_SOL_BIP44_34,          ED25519,      "sol_bip44_34",             "M/44'/501'/34'"    },
    {XPUB_TYPE_SOL_BIP44_35,          ED25519,      "sol_bip44_35",             "M/44'/501'/35'"    },
    {XPUB_TYPE_SOL_BIP44_36,          ED25519,      "sol_bip44_36",             "M/44'/501'/36'"    },
    {XPUB_TYPE_SOL_BIP44_37,          ED25519,      "sol_bip44_37",             "M/44'/501'/37'"    },
    {XPUB_TYPE_SOL_BIP44_38,          ED25519,      "sol_bip44_38",             "M/44'/501'/38'"    },
    {XPUB_TYPE_SOL_BIP44_39,          ED25519,      "sol_bip44_39",             "M/44'/501'/39'"    },
    {XPUB_TYPE_SOL_BIP44_40,          ED25519,      "sol_bip44_40",             "M/44'/501'/40'"    },
    {XPUB_TYPE_SOL_BIP44_41,          ED25519,      "sol_bip44_41",             "M/44'/501'/41'"    },
    {XPUB_TYPE_SOL_BIP44_42,          ED25519,      "sol_bip44_42",             "M/44'/501'/42'"    },
    {XPUB_TYPE_SOL_BIP44_43,          ED25519,      "sol_bip44_43",             "M/44'/501'/43'"    },
    {XPUB_TYPE_SOL_BIP44_44,          ED25519,      "sol_bip44_44",             "M/44'/501'/44'"    },
    {XPUB_TYPE_SOL_BIP44_45,          ED25519,      "sol_bip44_45",             "M/44'/501'/45'"    },
    {XPUB_TYPE_SOL_BIP44_46,          ED25519,      "sol_bip44_46",             "M/44'/501'/46'"    },
    {XPUB_TYPE_SOL_BIP44_47,          ED25519,      "sol_bip44_47",             "M/44'/501'/47'"    },
    {XPUB_TYPE_SOL_BIP44_48,          ED25519,      "sol_bip44_48",             "M/44'/501'/48'"    },
    {XPUB_TYPE_SOL_BIP44_49,          ED25519,      "sol_bip44_49",             "M/44'/501'/49'"    },
    {XPUB_TYPE_SOL_BIP44_ROOT,        ED25519,      "sol_bip44_root",           "M/44'/501'"        },
    {XPUB_TYPE_SOL_BIP44_CHANGE_0,    ED25519,      "sol_bip44_change_0",       "M/44'/501'/0'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_1,    ED25519,      "sol_bip44_change_1",       "M/44'/501'/1'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_2,    ED25519,      "sol_bip44_change_2",       "M/44'/501'/2'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_3,    ED25519,      "sol_bip44_change_3",       "M/44'/501'/3'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_4,    ED25519,      "sol_bip44_change_4",       "M/44'/501'/4'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_5,    ED25519,      "sol_bip44_change_5",       "M/44'/501'/5'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_6,    ED25519,      "sol_bip44_change_6",       "M/44'/501'/6'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_7,    ED25519,      "sol_bip44_change_7",       "M/44'/501'/7'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_8,    ED25519,      "sol_bip44_change_8",       "M/44'/501'/8'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_9,    ED25519,      "sol_bip44_change_9",       "M/44'/501'/9'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_10,   ED25519,      "sol_bip44_change_10",      "M/44'/501'/10'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_11,   ED25519,      "sol_bip44_change_11",      "M/44'/501'/11'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_12,   ED25519,      "sol_bip44_change_12",      "M/44'/501'/12'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_13,   ED25519,      "sol_bip44_change_13",      "M/44'/501'/13'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_14,   ED25519,      "sol_bip44_change_14",      "M/44'/501'/14'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_15,   ED25519,      "sol_bip44_change_15",      "M/44'/501'/15'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_16,   ED25519,      "sol_bip44_change_16",      "M/44'/501'/16'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_17,   ED25519,      "sol_bip44_change_17",      "M/44'/501'/17'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_18,   ED25519,      "sol_bip44_change_18",      "M/44'/501'/18'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_19,   ED25519,      "sol_bip44_change_19",      "M/44'/501'/19'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_20,   ED25519,      "sol_bip44_change_20",      "M/44'/501'/20'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_21,   ED25519,      "sol_bip44_change_21",      "M/44'/501'/21'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_22,   ED25519,      "sol_bip44_change_22",      "M/44'/501'/22'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_23,   ED25519,      "sol_bip44_change_23",      "M/44'/501'/23'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_24,   ED25519,      "sol_bip44_change_24",      "M/44'/501'/24'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_25,   ED25519,      "sol_bip44_change_25",      "M/44'/501'/25'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_26,   ED25519,      "sol_bip44_change_26",      "M/44'/501'/26'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_27,   ED25519,      "sol_bip44_change_27",      "M/44'/501'/27'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_28,   ED25519,      "sol_bip44_change_28",      "M/44'/501'/28'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_29,   ED25519,      "sol_bip44_change_29",      "M/44'/501'/29'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_30,   ED25519,      "sol_bip44_change_30",      "M/44'/501'/30'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_31,   ED25519,      "sol_bip44_change_31",      "M/44'/501'/31'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_32,   ED25519,      "sol_bip44_change_32",      "M/44'/501'/32'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_33,   ED25519,      "sol_bip44_change_33",      "M/44'/501'/33'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_34,   ED25519,      "sol_bip44_change_34",      "M/44'/501'/34'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_35,   ED25519,      "sol_bip44_change_35",      "M/44'/501'/35'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_36,   ED25519,      "sol_bip44_change_36",      "M/44'/501'/36'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_37,   ED25519,      "sol_bip44_change_37",      "M/44'/501'/37'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_38,   ED25519,      "sol_bip44_change_38",      "M/44'/501'/38'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_39,   ED25519,      "sol_bip44_change_39",      "M/44'/501'/39'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_40,   ED25519,      "sol_bip44_change_40",      "M/44'/501'/40'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_41,   ED25519,      "sol_bip44_change_41",      "M/44'/501'/41'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_42,   ED25519,      "sol_bip44_change_42",      "M/44'/501'/42'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_43,   ED25519,      "sol_bip44_change_43",      "M/44'/501'/43'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_44,   ED25519,      "sol_bip44_change_44",      "M/44'/501'/44'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_45,   ED25519,      "sol_bip44_change_45",      "M/44'/501'/45'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_46,   ED25519,      "sol_bip44_change_46",      "M/44'/501'/46'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_47,   ED25519,      "sol_bip44_change_47",      "M/44'/501'/47'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_48,   ED25519,      "sol_bip44_change_48",      "M/44'/501'/48'/0'"  },
    {XPUB_TYPE_SOL_BIP44_CHANGE_49,   ED25519,      "sol_bip44_change_49",      "M/44'/501'/49'/0'"  },
    {XPUB_TYPE_SUI_0,                 ED25519,      "sui_0",                    "M/44'/784'/0'/0'/0'"},
    {XPUB_TYPE_SUI_1,                 ED25519,      "sui_1",                    "M/44'/784'/1'/0'/0'"},
    {XPUB_TYPE_SUI_2,                 ED25519,      "sui_2",                    "M/44'/784'/2'/0'/0'"},
    {XPUB_TYPE_SUI_3,                 ED25519,      "sui_3",                    "M/44'/784'/3'/0'/0'"},
    {XPUB_TYPE_SUI_4,                 ED25519,      "sui_4",                    "M/44'/784'/4'/0'/0'"},
    {XPUB_TYPE_SUI_5,                 ED25519,      "sui_5",                    "M/44'/784'/5'/0'/0'"},
    {XPUB_TYPE_SUI_6,                 ED25519,      "sui_6",                    "M/44'/784'/6'/0'/0'"},
    {XPUB_TYPE_SUI_7,                 ED25519,      "sui_7",                    "M/44'/784'/7'/0'/0'"},
    {XPUB_TYPE_SUI_8,                 ED25519,      "sui_8",                    "M/44'/784'/8'/0'/0'"},
    {XPUB_TYPE_SUI_9,                 ED25519,      "sui_9",                    "M/44'/784'/9'/0'/0'"},
    {XPUB_TYPE_APT_0,                 ED25519,      "apt_0",                    "M/44'/637'/0'/0'/0'"},
    {XPUB_TYPE_APT_1,                 ED25519,      "apt_1",                    "M/44'/637'/1'/0'/0'"},
    {XPUB_TYPE_APT_2,                 ED25519,      "apt_2",                    "M/44'/637'/2'/0'/0'"},
    {XPUB_TYPE_APT_3,                 ED25519,      "apt_3",                    "M/44'/637'/3'/0'/0'"},
    {XPUB_TYPE_APT_4,                 ED25519,      "apt_4",                    "M/44'/637'/4'/0'/0'"},
    {XPUB_TYPE_APT_5,                 ED25519,      "apt_5",                    "M/44'/637'/5'/0'/0'"},
    {XPUB_TYPE_APT_6,                 ED25519,      "apt_6",                    "M/44'/637'/6'/0'/0'"},
    {XPUB_TYPE_APT_7,                 ED25519,      "apt_7",                    "M/44'/637'/7'/0'/0'"},
    {XPUB_TYPE_APT_8,                 ED25519,      "apt_8",                    "M/44'/637'/8'/0'/0'"},
    {XPUB_TYPE_APT_9,                 ED25519,      "apt_9",                    "M/44'/637'/9'/0'/0'"},
    {XPUB_TYPE_ADA_0,                 BIP32_ED25519, "ada_0",                    "M/1852'/1815'/0'"},
    {XPUB_TYPE_ADA_1,                 BIP32_ED25519, "ada_1",                    "M/1852'/1815'/1'"},
    {XPUB_TYPE_ADA_2,                 BIP32_ED25519, "ada_2",                    "M/1852'/1815'/2'"},
    {XPUB_TYPE_ADA_3,                 BIP32_ED25519, "ada_3",                    "M/1852'/1815'/3'"},
    {XPUB_TYPE_ADA_4,                 BIP32_ED25519, "ada_4",                    "M/1852'/1815'/4'"},
    {XPUB_TYPE_ADA_5,                 BIP32_ED25519, "ada_5",                    "M/1852'/1815'/5'"},
    {XPUB_TYPE_ADA_6,                 BIP32_ED25519, "ada_6",                    "M/1852'/1815'/6'"},
    {XPUB_TYPE_ADA_7,                 BIP32_ED25519, "ada_7",                    "M/1852'/1815'/7'"},
    {XPUB_TYPE_ADA_8,                 BIP32_ED25519, "ada_8",                    "M/1852'/1815'/8'"},
    {XPUB_TYPE_ADA_9,                 BIP32_ED25519, "ada_9",                    "M/1852'/1815'/9'"},
    {XPUB_TYPE_ADA_10,                BIP32_ED25519, "ada_10",                   "M/1852'/1815'/10'"},
    {XPUB_TYPE_ADA_11,                BIP32_ED25519, "ada_11",                   "M/1852'/1815'/11'"},
    {XPUB_TYPE_ADA_12,                BIP32_ED25519, "ada_12",                   "M/1852'/1815'/12'"},
    {XPUB_TYPE_ADA_13,                BIP32_ED25519, "ada_13",                   "M/1852'/1815'/13'"},
    {XPUB_TYPE_ADA_14,                BIP32_ED25519, "ada_14",                   "M/1852'/1815'/14'"},
    {XPUB_TYPE_ADA_15,                BIP32_ED25519, "ada_15",                   "M/1852'/1815'/15'"},
    {XPUB_TYPE_ADA_16,                BIP32_ED25519, "ada_16",                   "M/1852'/1815'/16'"},
    {XPUB_TYPE_ADA_17,                BIP32_ED25519, "ada_17",                   "M/1852'/1815'/17'"},
    {XPUB_TYPE_ADA_18,                BIP32_ED25519, "ada_18",                   "M/1852'/1815'/18'"},
    {XPUB_TYPE_ADA_19,                BIP32_ED25519, "ada_19",                   "M/1852'/1815'/19'"},
    {XPUB_TYPE_ADA_20,                BIP32_ED25519, "ada_20",                   "M/1852'/1815'/20'"},
    {XPUB_TYPE_ADA_21,                BIP32_ED25519, "ada_21",                   "M/1852'/1815'/21'"},
    {XPUB_TYPE_ADA_22,                BIP32_ED25519, "ada_22",                   "M/1852'/1815'/22'"},
    {XPUB_TYPE_ADA_23,                BIP32_ED25519, "ada_23",                   "M/1852'/1815'/23'"},
    {XPUB_TYPE_LEDGER_ADA_0,          LEDGER_BITBOX02, "ada_ledger_0",           "M/1852'/1815'/0'"},
    {XPUB_TYPE_LEDGER_ADA_1,          LEDGER_BITBOX02, "ada_ledger_1",           "M/1852'/1815'/1'"},
    {XPUB_TYPE_LEDGER_ADA_2,          LEDGER_BITBOX02, "ada_ledger_2",           "M/1852'/1815'/2'"},
    {XPUB_TYPE_LEDGER_ADA_3,          LEDGER_BITBOX02, "ada_ledger_3",           "M/1852'/1815'/3'"},
    {XPUB_TYPE_LEDGER_ADA_4,          LEDGER_BITBOX02, "ada_ledger_4",           "M/1852'/1815'/4'"},
    {XPUB_TYPE_LEDGER_ADA_5,          LEDGER_BITBOX02, "ada_ledger_5",           "M/1852'/1815'/5'"},
    {XPUB_TYPE_LEDGER_ADA_6,          LEDGER_BITBOX02, "ada_ledger_6",           "M/1852'/1815'/6'"},
    {XPUB_TYPE_LEDGER_ADA_7,          LEDGER_BITBOX02, "ada_ledger_7",           "M/1852'/1815'/7'"},
    {XPUB_TYPE_LEDGER_ADA_8,          LEDGER_BITBOX02, "ada_ledger_8",           "M/1852'/1815'/8'"},
    {XPUB_TYPE_LEDGER_ADA_9,          LEDGER_BITBOX02, "ada_ledger_9",           "M/1852'/1815'/9'"},
    {XPUB_TYPE_LEDGER_ADA_10,         LEDGER_BITBOX02, "ada_ledger_10",          "M/1852'/1815'/10'"},
    {XPUB_TYPE_LEDGER_ADA_11,         LEDGER_BITBOX02, "ada_ledger_11",          "M/1852'/1815'/11'"},
    {XPUB_TYPE_LEDGER_ADA_12,         LEDGER_BITBOX02, "ada_ledger_12",          "M/1852'/1815'/12'"},
    {XPUB_TYPE_LEDGER_ADA_13,         LEDGER_BITBOX02, "ada_ledger_13",          "M/1852'/1815'/13'"},
    {XPUB_TYPE_LEDGER_ADA_14,         LEDGER_BITBOX02, "ada_ledger_14",          "M/1852'/1815'/14'"},
    {XPUB_TYPE_LEDGER_ADA_15,         LEDGER_BITBOX02, "ada_ledger_15",          "M/1852'/1815'/15'"},
    {XPUB_TYPE_LEDGER_ADA_16,         LEDGER_BITBOX02, "ada_ledger_16",          "M/1852'/1815'/16'"},
    {XPUB_TYPE_LEDGER_ADA_17,         LEDGER_BITBOX02, "ada_ledger_17",          "M/1852'/1815'/17'"},
    {XPUB_TYPE_LEDGER_ADA_18,         LEDGER_BITBOX02, "ada_ledger_18",          "M/1852'/1815'/18'"},
    {XPUB_TYPE_LEDGER_ADA_19,         LEDGER_BITBOX02, "ada_ledger_19",          "M/1852'/1815'/19'"},
    {XPUB_TYPE_LEDGER_ADA_20,         LEDGER_BITBOX02, "ada_ledger_20",          "M/1852'/1815'/20'"},
    {XPUB_TYPE_LEDGER_ADA_21,         LEDGER_BITBOX02, "ada_ledger_21",          "M/1852'/1815'/21'"},
    {XPUB_TYPE_LEDGER_ADA_22,         LEDGER_BITBOX02, "ada_ledger_22",          "M/1852'/1815'/22'"},
    {XPUB_TYPE_LEDGER_ADA_23,         LEDGER_BITBOX02, "ada_ledger_23",          "M/1852'/1815'/23'"},
    {XPUB_TYPE_ARWEAVE,               RSA_KEY,       "ar",                       ""                 },
    {XPUB_TYPE_STELLAR_0,             ED25519,       "stellar_0",                "M/44'/148'/0'"    },
    {XPUB_TYPE_STELLAR_1,             ED25519,       "stellar_1",                "M/44'/148'/1'"    },
    {XPUB_TYPE_STELLAR_2,             ED25519,       "stellar_2",                "M/44'/148'/2'"    },
    {XPUB_TYPE_STELLAR_3,             ED25519,       "stellar_3",                "M/44'/148'/3'"    },
    {XPUB_TYPE_STELLAR_4,             ED25519,       "stellar_4",                "M/44'/148'/4'"    },
    {XPUB_TYPE_TON_BIP39,             ED25519,       "ton_bip39",                "M/44'/607'/0'"    },
    {XPUB_TYPE_ZEC_TRANSPARENT_LEGACY, SECP256K1,     "zec_transparent_legacy",   "M/44'/133'/0'"    },
#endif

#ifdef CYPHERPUNK_VERSION
    //this path is not 100% correct because UFVK is a combination of
    //a k1 key with path M/44'/133'/x'
    //and
    //a redpallas key with path M/32'/133'/x'
    //but we use 32 to identify it for now
    {ZCASH_UFVK_ENCRYPTED_0,          ZCASH_UFVK_ENCRYPTED, "zcash_ufvk_0",      "M/32'/133'/0'"    },
    {ZCASH_UFVK_ENCRYPTED_TEST_0,     ZCASH_UFVK_ENCRYPTED, "zcash_ufvk_test_0", "M/32'/1'/0'"      },
    {XPUB_TYPE_MONERO_0,              EDWARDS_25519,  "monero_0",                "M/44'/128'/0'"    },
    {XPUB_TYPE_MONERO_PVK_0,          MONERO_PVK,     "monero_pvk_0",            ""                 },
#endif

#ifdef BTC_ONLY
    {XPUB_TYPE_BTC_TEST,                SECP256K1,      "btc_nested_segwit_test",   "M/49'/1'/0'"   },
    {XPUB_TYPE_BTC_LEGACY_TEST,         SECP256K1,      "btc_legacy_test",          "M/44'/1'/0'"   },
    {XPUB_TYPE_BTC_NATIVE_SEGWIT_TEST,  SECP256K1,      "btc_native_segwit_test",   "M/84'/1'/0'"   },
    {XPUB_TYPE_BTC_TAPROOT_TEST,        SECP256K1,      "btc_taproot_test",         "M/86'/1'/0'"   },

    {XPUB_TYPE_BTC_MULTI_SIG_P2SH,              SECP256K1,      "btc_multi_sig_p2sh",               "M/45'"   },
    {XPUB_TYPE_BTC_MULTI_SIG_P2WSH_P2SH,        SECP256K1,      "btc_multi_sig_p2wsh_p2sh",         "M/48'/0'/0'/1'"   },
    {XPUB_TYPE_BTC_MULTI_SIG_P2WSH,             SECP256K1,      "btc_multi_sig_p2wsh",              "M/48'/0'/0'/2'"   },

    {XPUB_TYPE_BTC_MULTI_SIG_P2SH_TEST,              SECP256K1,      "btc_multi_sig_p2sh_test",               "M/45'"   },
    {XPUB_TYPE_BTC_MULTI_SIG_P2WSH_P2SH_TEST,        SECP256K1,      "btc_multi_sig_p2wsh_p2sh_test",         "M/48'/1'/0'/1'"   },
    {XPUB_TYPE_BTC_MULTI_SIG_P2WSH_TEST,             SECP256K1,      "btc_multi_sig_p2wsh_test",              "M/48'/1'/0'/2'"   },
#endif
};

static int32_t GetChainTableIndex(ChainType chain)
{
    for (uint32_t i = 0; i < NUMBER_OF_ARRAYS(g_chainTable); i++) {
        if (g_chainTable[i].chain == chain) {
            return i;
        }
    }
    return -1;
}

#ifdef WEB3_VERSION
ChainType CheckSolPathSupport(char *path)
{
    int startIndex = -1;
    int endIndex = -1;
    for (int i = 0; i < NUMBER_OF_ARRAYS(g_chainTable); i++) {
        if (XPUB_TYPE_SOL_BIP44_0 == g_chainTable[i].chain) {
            startIndex = i;
        }
        if (XPUB_TYPE_SOL_BIP44_CHANGE_49 == g_chainTable[i].chain) {
            endIndex = i;
            break;
        }
    }

    if (startIndex == -1 || endIndex == -1) {
        return XPUB_TYPE_NUM;
    }

    for (int i = startIndex; i <= endIndex; i++) {
        // skip the first two characters
        if (!strcmp(path, g_chainTable[i].path + 2)) {
            return g_chainTable[i].chain;
        }
    }
    return XPUB_TYPE_NUM;
}
#endif

static SimpleResponse_c_char *ProcessKeyType(uint8_t *seed, int len, int cryptoKey, const char *path, void *icarusMasterKey, void *ledgerBitbox02MasterKey)
{
    switch (cryptoKey) {
    case SECP256K1:
        return get_extended_pubkey_by_seed(seed, len, (char *)path);
    case ED25519:
        return get_ed25519_pubkey_by_seed(seed, len, (char *)path);
    case BIP32_ED25519:
        ASSERT(icarusMasterKey);
        return derive_bip32_ed25519_extended_pubkey(icarusMasterKey, (char *)path);
    case LEDGER_BITBOX02:
        ASSERT(ledgerBitbox02MasterKey);
        return derive_bip32_ed25519_extended_pubkey(ledgerBitbox02MasterKey, (char *)path);
#ifdef CYPHERPUNK_VERSION
    case EDWARDS_25519:
        return get_extended_monero_pubkeys_by_seed(seed, len, (char *)path);
    case MONERO_PVK:
        return get_monero_pvk_by_seed(seed, len);
#endif
    default:
        return NULL;
    }
}

char *GetXPubPath(uint8_t chain)
{
    int32_t index = GetChainTableIndex(chain);
    if (index < 0) {
        return NULL;
    }
    return g_chainTable[index].path;
}

static uint32_t GetDefaultReceivePath(const char *chainName)
{
    return (!strcmp(chainName, "SOL") || !strcmp(chainName, "HNT")) ? 2 : 0;
}

void AccountPublicHomeCoinGet(WalletState_t *walletList, uint8_t count)
{
    int32_t ret = SUCCESS_CODE;
    uint32_t addr, size, eraseAddr;
    bool needSet = false;
    char *jsonString = NULL;

    uint8_t account = GetCurrentAccountIndex();
    ASSERT(account < 3);
    addr = SPI_FLASH_ADDR_USER1_MUTABLE_DATA + account * SPI_FLASH_ADDR_EACH_SIZE;
    ret = Gd25FlashReadBuffer(addr, (uint8_t *)&size, sizeof(size));
    ASSERT(ret == 4);

    if (size == 0xffffffff || size == 0) {
        needSet = true;
    }

    if (needSet) {
        for (eraseAddr = addr; eraseAddr < addr + SPI_FLASH_SIZE_USER1_MUTABLE_DATA; eraseAddr += GD25QXX_SECTOR_SIZE) {
            Gd25FlashSectorErase(eraseAddr);
        }
        cJSON *rootJson, *jsonItem;
        char *retStr;
        rootJson = cJSON_CreateObject();
        for (int i = 0; i < count; i++) {
            jsonItem = cJSON_CreateObject();
            cJSON_AddItemToObject(jsonItem, "recvIndex", cJSON_CreateNumber(0));
            cJSON_AddItemToObject(jsonItem, "recvPath", cJSON_CreateNumber(GetDefaultReceivePath(walletList[i].name)));
            cJSON_AddItemToObject(jsonItem, "firstRecv", cJSON_CreateBool(false));
            if ((!strcmp(walletList[i].name, "BTC") || !strcmp(walletList[i].name, "ETH"))) {
                cJSON_AddItemToObject(jsonItem, "manage", cJSON_CreateBool(true));
#ifdef CYPHERPUNK_VERSION
            } else if (!strcmp(walletList[i].name, "ZEC")) {
                cJSON_AddItemToObject(jsonItem, "manage",
                                      cJSON_CreateBool(IsZcashSupportedForCurrentMnemonic()));
            } else if (!strcmp(walletList[i].name, "XMR")) {
                cJSON_AddItemToObject(jsonItem, "manage",
                                      cJSON_CreateBool(IsMoneroSupportedForCurrentMnemonic()));
#endif
            } else {
                cJSON_AddItemToObject(jsonItem, "manage", cJSON_CreateBool(false));
            }
#ifdef BTC_ONLY
            cJSON_AddItemToObject(jsonItem, "testNet", cJSON_CreateBool(false));
            cJSON_AddItemToObject(jsonItem, "defaultWallet", cJSON_CreateNumber(SINGLE_WALLET));
            cJSON_AddItemToObject(jsonItem, "defaultPassphraseWallet", cJSON_CreateNumber(SINGLE_WALLET));
#endif
#ifdef CYPHERPUNK_VERSION
            cJSON_AddItemToObject(jsonItem, "network", cJSON_CreateNumber(MainNet));
#endif
            cJSON_AddItemToObject(rootJson, walletList[i].name, jsonItem);
        }
        retStr = cJSON_PrintBuffered(rootJson, SPI_FLASH_SIZE_USER1_MUTABLE_DATA - 4, false);
        cJSON_Delete(rootJson);
        RemoveFormatChar(retStr);
        size = strlen(retStr);
        Gd25FlashWriteBuffer(addr, (uint8_t *)&size, 4);
        Gd25FlashWriteBuffer(addr + 4, (uint8_t *)retStr, size);
        EXT_FREE(retStr);
    }

    jsonString = SRAM_MALLOC(size + 1);
    ret = Gd25FlashReadBuffer(addr + 4, (uint8_t *)jsonString, size);
    ASSERT(ret == size);
    jsonString[size] = 0;

    cJSON *rootJson = cJSON_Parse(jsonString);
    SRAM_FREE(jsonString);
    for (int i = 0; i < count; i++) {
        cJSON *item = cJSON_GetObjectItem(rootJson, walletList[i].name);
        if (item != NULL) {
            walletList[i].state = GetBoolValue(item, "manage", false);
#ifdef BTC_ONLY
            walletList[i].testNet = GetBoolValue(item, "testNet", false);
            walletList[i].defaultWallet = GetIntValue(item, "defaultWallet", SINGLE_WALLET);
            walletList[i].defaultPassphraseWallet = GetIntValue(item, "defaultPassphraseWallet", SINGLE_WALLET);
#endif
#ifdef CYPHERPUNK_VERSION
            walletList[i].network = (NetworkType)GetIntValue(item, "network", MainNet);
#endif
        }
    }
    cJSON_Delete(rootJson);
}

void AccountPublicHomeCoinSet(WalletState_t *walletList, uint8_t count)
{
    cJSON *rootJson;
    bool needUpdate = false;
    int32_t ret = SUCCESS_CODE;
    uint32_t addr, size, eraseAddr;
    char *jsonString = NULL;

    uint8_t account = GetCurrentAccountIndex();
    ASSERT(account < 3);
    addr = SPI_FLASH_ADDR_USER1_MUTABLE_DATA + account * SPI_FLASH_ADDR_EACH_SIZE;
    ret = Gd25FlashReadBuffer(addr, (uint8_t *)&size, sizeof(size));
    ASSERT(ret == 4);
    jsonString = SRAM_MALLOC(size + 1);
    ret = Gd25FlashReadBuffer(addr + 4, (uint8_t *)jsonString, size);
    ASSERT(ret == size);
    jsonString[size] = 0;

    rootJson = cJSON_Parse(jsonString);
    SRAM_FREE(jsonString);
    for (int i = 0; i < count; i++) {
        cJSON *item = cJSON_GetObjectItem(rootJson, walletList[i].name);
        if (item == NULL) {
            item = cJSON_CreateObject();
            cJSON_AddItemToObject(item, "recvIndex", cJSON_CreateNumber(0));
            cJSON_AddItemToObject(item, "recvPath", cJSON_CreateNumber(GetDefaultReceivePath(walletList[i].name)));
            cJSON_AddItemToObject(item, "firstRecv", cJSON_CreateBool(false));
            cJSON_AddItemToObject(item, "manage", cJSON_CreateBool(walletList[i].state));
#ifdef BTC_ONLY
            cJSON_AddItemToObject(item, "testNet", cJSON_CreateBool(walletList[i].testNet));
            cJSON_AddItemToObject(item, "defaultWallet", cJSON_CreateNumber(walletList[i].defaultWallet));
            cJSON_AddItemToObject(item, "defaultPassphraseWallet", cJSON_CreateNumber(walletList[i].defaultPassphraseWallet));
#endif
            cJSON_AddItemToObject(rootJson, walletList[i].name, item);
            needUpdate = true;
        } else {
            if (cJSON_GetObjectItem(item, "manage") == NULL) {
                cJSON_AddItemToObject(item, "manage", cJSON_CreateBool(walletList[i].state));
                needUpdate = true;
            } else if (GetBoolValue(item, "manage", false) != walletList[i].state) {
                cJSON_ReplaceItemInObject(item, "manage", cJSON_CreateBool(walletList[i].state));
                needUpdate = true;
            }
#ifdef BTC_ONLY
            if (cJSON_GetObjectItem(item, "testNet") == NULL) {
                cJSON_AddItemToObject(item, "testNet", cJSON_CreateBool(walletList[i].testNet));
                needUpdate = true;
            } else if (GetBoolValue(item, "testNet", false) != walletList[i].testNet) {
                cJSON_ReplaceItemInObject(item, "testNet", cJSON_CreateBool(walletList[i].testNet));
                needUpdate = true;
            }
            if (cJSON_GetObjectItem(item, "defaultWallet") == NULL) {
                cJSON_AddItemToObject(item, "defaultWallet", cJSON_CreateNumber(walletList[i].defaultWallet));
                needUpdate = true;
            } else if (GetIntValue(item, "defaultWallet", SINGLE_WALLET) != walletList[i].defaultWallet) {
                cJSON_ReplaceItemInObject(item, "defaultWallet", cJSON_CreateNumber(walletList[i].defaultWallet));
                needUpdate = true;
            }
            if (cJSON_GetObjectItem(item, "defaultPassphraseWallet") == NULL) {
                cJSON_AddItemToObject(item, "defaultPassphraseWallet", cJSON_CreateNumber(walletList[i].defaultPassphraseWallet));
                needUpdate = true;
            } else if (GetIntValue(item, "defaultPassphraseWallet", SINGLE_WALLET) != walletList[i].defaultPassphraseWallet) {
                cJSON_ReplaceItemInObject(item, "defaultPassphraseWallet", cJSON_CreateNumber(walletList[i].defaultPassphraseWallet));
                needUpdate = true;
            }
#endif
#ifdef CYPHERPUNK_VERSION
            if (cJSON_GetObjectItem(item, "network") == NULL) {
                cJSON_AddItemToObject(item, "network", cJSON_CreateNumber(walletList[i].network));
                needUpdate = true;
            } else if ((NetworkType)GetIntValue(item, "network", MainNet) != walletList[i].network) {
                cJSON_ReplaceItemInObject(item, "network", cJSON_CreateNumber(walletList[i].network));
                needUpdate = true;
            }
#endif
        }
    }

    if (needUpdate) {
        for (eraseAddr = addr; eraseAddr < addr + SPI_FLASH_SIZE_USER1_MUTABLE_DATA; eraseAddr += GD25QXX_SECTOR_SIZE) {
            Gd25FlashSectorErase(eraseAddr);
        }
        jsonString = cJSON_PrintBuffered(rootJson, SPI_FLASH_SIZE_USER1_MUTABLE_DATA - 4, false);
        RemoveFormatChar(jsonString);
        size = strlen(jsonString);
        ASSERT(Gd25FlashWriteBuffer(addr, (uint8_t *)&size, 4) == 4);
        ASSERT(Gd25FlashWriteBuffer(addr + 4, (uint8_t *)jsonString, size) == size);
        EXT_FREE(jsonString);
    }
    cJSON_Delete(rootJson);
}

int32_t AccountPublicInfoReadFromFlash(uint8_t accountIndex, uint32_t addr)
{
    uint32_t size;
    uint8_t hash[32];
    int32_t ret = SUCCESS_CODE;
    int len = 0;
    char *jsonString;
    len = Gd25FlashReadBuffer(addr, (uint8_t *)&size, sizeof(size));
    ASSERT(len == 4);
    if (size > SPI_FLASH_SIZE_USER1_DATA - 4) {
        printf("pubkey size err,%d\r\n", (int)size);
        return ERR_GENERAL_FAIL;
    }
    jsonString = SRAM_MALLOC(size + 1);
    len = Gd25FlashReadBuffer(addr + 4, (uint8_t *)jsonString, size);
    ASSERT(len == size);
    jsonString[size] = 0;
#ifndef COMPILE_SIMULATOR
    sha256((struct sha256 *)hash, jsonString, size);
    if (!VerifyWalletDataHash(accountIndex, hash)) {
        CLEAR_ARRAY(hash);
        SRAM_FREE(jsonString);
        return ERR_KEYSTORE_EXTEND_PUBLIC_KEY_NOT_MATCH;
    } else {
        ret = SUCCESS_CODE;
    }
#else
    ret = SUCCESS_CODE;
#endif
    CLEAR_ARRAY(hash);
    if (GetPublicKeyFromJsonString(jsonString) == false) {
        printf("GetPublicKeyFromJsonString false, need regenerate\r\n");
        printf("err jsonString=%s\r\n", jsonString);
        ret = ERR_GENERAL_FAIL;
    }

    SRAM_FREE(jsonString);
    return ret;
}

static int32_t VerifySeedMasterFingerprint(const uint8_t *seed, int seedLen)
{
    if (GetMnemonicType() == MNEMONIC_TYPE_TON) {
        return SUCCESS_CODE;
    }
    uint8_t expected[4] = {0};
    uint8_t actual[4] = {0};
    GetMasterFingerPrint(expected);
    SimpleResponse_u8 *response = get_master_fingerprint((PtrBytes)seed, (uint32_t)seedLen);
    bool responseOk = response != NULL && response->error_code == 0 && response->data != NULL;
    if (responseOk) {
        memcpy_s(actual, sizeof(actual), response->data, sizeof(actual));
    }
    if (response != NULL) {
        free_simple_response_u8(response);
    }
    if (!responseOk || timingsafe_bcmp(actual, expected, sizeof(expected)) != 0) {
        printf("seed master fingerprint mismatch\r\n");
#ifdef COMPILE_SIMULATOR
        printf("simulator: recorded mfp=%02x%02x%02x%02x, seed mfp=%02x%02x%02x%02x, continuing\r\n",
               expected[0], expected[1], expected[2], expected[3],
               actual[0], actual[1], actual[2], actual[3]);
        return SUCCESS_CODE;
#else
        return ERR_KEYSTORE_EXTEND_PUBLIC_KEY_NOT_MATCH;
#endif
    }
    return SUCCESS_CODE;
}

int32_t AccountPublicSavePublicInfo(uint8_t accountIndex, const char *password, uint32_t addr)
{
    uint8_t entropyLen = 0;
    uint8_t seed[64] = {0};
    uint8_t entropy[64] = {0};
    int32_t ret = SUCCESS_CODE;
    SimpleResponse_c_char *xPubResult = NULL;
    SimpleResponse_c_char *cip3Response = NULL;
    SimpleResponse_c_char *ledgerBitbox02Response = NULL;
    char *mnemonic = NULL;
    MnemonicType mnemonicType = GetMnemonicType();
    bool isSlip39 = mnemonicType == MNEMONIC_TYPE_SLIP39;
    bool isBip39 = mnemonicType == MNEMONIC_TYPE_BIP39;
    bool generationStarted = false;
    int seedLen = GetCurrentAccountSeedLen();

    do {
        GuiApiEmitSignal(SIG_START_GENERATE_XPUB, NULL, 0);
        generationStarted = true;
        char* icarusMasterKey = NULL;
        char* ledgerBitbox02Key = NULL;
        printf("regenerate pub key!\r\n");
        FreePublicKeyRam();
        ret = GetAccountSeed(accountIndex, seed, password);
        CHECK_ERRCODE_BREAK("get seed", ret);
        ret = VerifySeedMasterFingerprint(seed, seedLen);
        CHECK_ERRCODE_BREAK("verify seed fingerprint", ret);
        ret = GetAccountEntropy(accountIndex, entropy, &entropyLen, password);
        CHECK_ERRCODE_BREAK("get entropy", ret);
        if (isBip39) {
            ret = bip39_mnemonic_from_bytes(NULL, entropy, entropyLen, &mnemonic);
            CHECK_ERRCODE_BREAK("derive mnemonic", ret);
            cip3Response = get_icarus_master_key(entropy, entropyLen, GetPassphrase(accountIndex));
            if (cip3Response == NULL || cip3Response->error_code != 0) {
                ret = cip3Response == NULL ? ERR_GENERAL_FAIL : cip3Response->error_code;
                break;
            }
            ledgerBitbox02Response = get_ledger_bitbox02_master_key(
                                         mnemonic, GetPassphrase(accountIndex));
            if (ledgerBitbox02Response == NULL || ledgerBitbox02Response->error_code != 0) {
                ret = ledgerBitbox02Response == NULL ? ERR_GENERAL_FAIL : ledgerBitbox02Response->error_code;
                break;
            }
            icarusMasterKey = cip3Response->data;
            ledgerBitbox02Key = ledgerBitbox02Response->data;
            ClearSensitiveCString(mnemonic);
            SRAM_FREE(mnemonic);
            mnemonic = NULL;
        }

        for (int i = 0; i < NUMBER_OF_ARRAYS(g_chainTable); i++) {
            // slip39 wallet does not support:
            // ADA
            // Zcash (when entropy < 32 bytes, i.e. 20-word shares)
            if (isSlip39 && (g_chainTable[i].cryptoKey == LEDGER_BITBOX02
#ifndef BTC_ONLY
                             || (g_chainTable[i].cryptoKey == ZCASH_UFVK_ENCRYPTED && !IsZcashSupportedForCurrentMnemonic())
#endif
#ifdef WEB3_VERSION
                             || (g_chainTable[i].chain == XPUB_TYPE_ZEC_TRANSPARENT_LEGACY && !IsZcashSupportedForCurrentMnemonic())
#endif
                            )) {
                continue;
            }
#ifdef CYPHERPUNK_VERSION
            //encrypt zcash ufvk
            if (g_chainTable[i].cryptoKey == ZCASH_UFVK_ENCRYPTED) {
                xPubResult = DeriveEncryptedZcashUFVKV3(accountIndex, g_chainTable[i].chain,
                                                        seed, seedLen, password, NULL, 0);
            } else {
                xPubResult = ProcessKeyType(seed, seedLen, g_chainTable[i].cryptoKey, g_chainTable[i].path, icarusMasterKey, ledgerBitbox02Key);
            }
#endif
#ifdef WEB3_VERSION
            if (g_chainTable[i].cryptoKey == BIP32_ED25519 && isSlip39) {
                xPubResult = cardano_get_pubkey_by_slip23(seed, seedLen, g_chainTable[i].path);
            } else {
                xPubResult = ProcessKeyType(seed, seedLen, g_chainTable[i].cryptoKey, g_chainTable[i].path, icarusMasterKey, ledgerBitbox02Key);
            }
#endif
#ifdef BTC_ONLY
            xPubResult = ProcessKeyType(seed, seedLen, g_chainTable[i].cryptoKey, g_chainTable[i].path, icarusMasterKey, ledgerBitbox02Key);
#endif
            if (g_chainTable[i].cryptoKey == RSA_KEY && xPubResult == NULL) {
                continue;
            }
            if (xPubResult == NULL || xPubResult->error_code != 0) {
                ret = xPubResult == NULL ? ERR_GENERAL_FAIL : xPubResult->error_code;
                if (xPubResult != NULL && xPubResult->error_message != NULL) {
                    printf("get_extended_pubkey error: %s\r\n", xPubResult->error_message);
                }
                break;
            }
            // printf("index=%d,path=%s,pub=%s\r\n", accountIndex, g_chainTable[i].path, xPubResult->data);
            ASSERT(xPubResult->data);
            uint32_t valueLen = strnlen_s(xPubResult->data, SIMPLERESPONSE_C_CHAR_MAX_LEN) + 1;
            g_accountPublicInfo[i].value = SRAM_MALLOC(valueLen);
            if (g_accountPublicInfo[i].value == NULL) {
                ret = ERR_GENERAL_FAIL;
                break;
            }
            strcpy_s(g_accountPublicInfo[i].value, valueLen, xPubResult->data);
            // printf("xPubResult=%s\r\n", xPubResult->data);
            free_simple_response_c_char(xPubResult);
            xPubResult = NULL;
        }
        CHECK_ERRCODE_BREAK("generate account public info", ret);
#ifdef CYPHERPUNK_VERSION
        // Before the SFP, whose FFI wipes `seed`.
        if (IsZcashBonsaiSupportedForCurrentMnemonic()) {
            ret = CalculateAndStoreZcashBonsaiKey(seed, seedLen);
            CHECK_ERRCODE_BREAK("derive zcash bonsai key", ret);
            uint8_t cacheKey[AES_KEY_LEN] = {0};
            ret = VerifyAccountPasswordAndDeriveZcashCacheKey(accountIndex, password, cacheKey);
            if (ret == SUCCESS_CODE) {
                ret = EncryptZcashBonsaiKey(cacheKey);
            }
            CLEAR_ARRAY(cacheKey);
            CHECK_ERRCODE_BREAK("encrypt zcash bonsai key", ret);
        }
#endif
#ifndef BTC_ONLY
        if (ret == SUCCESS_CODE && IsZcashSupportedForCurrentMnemonic()) {
            ret = CalculateAndStoreZcashSFP(seed, seedLen);
            CHECK_ERRCODE_BREAK("calculate zcash sfp", ret);
        }
#endif
        ret = SaveCurrentPublicInfoToFlash(accountIndex, addr);
        CHECK_ERRCODE_BREAK("save account public info", ret);
    } while (0);

    if (xPubResult != NULL) {
        free_simple_response_c_char(xPubResult);
    }
    if (cip3Response != NULL) {
        ClearSensitiveCString(cip3Response->data);
        free_simple_response_c_char(cip3Response);
    }
    if (ledgerBitbox02Response != NULL) {
        ClearSensitiveCString(ledgerBitbox02Response->data);
        free_simple_response_c_char(ledgerBitbox02Response);
    }
    if (mnemonic != NULL) {
        ClearSensitiveCString(mnemonic);
        SRAM_FREE(mnemonic);
    }
    CLEAR_ARRAY(seed);
    CLEAR_ARRAY(entropy);
    if (generationStarted) {
        GuiApiEmitSignal(SIG_END_GENERATE_XPUB, NULL, 0);
    }
    return ret;
}

int32_t AccountPublicInfoSwitch(uint8_t accountIndex, const char *password, bool newKey)
{
    SetIsTempAccount(false);
    uint32_t addr;
    int32_t ret = SUCCESS_CODE;
    bool regeneratePubKey = newKey;

    ASSERT(accountIndex < 3);
    if (GetMnemonicType() == MNEMONIC_TYPE_TON) {
        return ret;
    }

    FreePublicKeyRam();
    //Load Multisig wallet Manager
    addr = SPI_FLASH_ADDR_USER1_DATA + accountIndex * SPI_FLASH_ADDR_EACH_SIZE;
    if (!regeneratePubKey) {
        ret = AccountPublicInfoReadFromFlash(accountIndex, addr);
        if (ret == ERR_KEYSTORE_EXTEND_PUBLIC_KEY_NOT_MATCH) {
            return ret;
        } else if (ret == ERR_GENERAL_FAIL) {
            regeneratePubKey = true;
        }
#ifdef CYPHERPUNK_VERSION
        if (!regeneratePubKey && IsZcashSupportedForCurrentMnemonic()) {
            // Both slots, so an account written before testnet existed — which has
            // only the mainnet one — re-derives rather than failing later with no
            // key for the network the user selects.
            if (!IsValidZcashUfvkBlob(GetCurrentAccountPublicKey(ZCASH_UFVK_ENCRYPTED_0)) ||
                    !IsValidZcashUfvkBlob(GetCurrentAccountPublicKey(ZCASH_UFVK_ENCRYPTED_TEST_0))) {
                regeneratePubKey = true;
            }
        }
#endif
    }

    if (regeneratePubKey) {
        ret = AccountPublicSavePublicInfo(accountIndex, password, addr);
        if (ret != SUCCESS_CODE) {
            FreePublicKeyRam();
            return ret;
        }
    }

#ifdef BTC_ONLY
    initMultiSigWalletManager();
    ret = LoadCurrentAccountMultisigWallet(password);
    CHECK_ERRCODE_RETURN_INT(ret);
    LoadCurrentAccountMultiReceiveIndex();
#endif
#ifdef CYPHERPUNK_VERSION
    ret = ZcashMultiSigWalletLoad(accountIndex);
    CHECK_ERRCODE_RETURN_INT(ret);
#endif
    printf("acount public key info sitch over\r\n");
    //PrintInfo();
    return ret;
}

static void SetIsTempAccount(bool isTemp)
{
    g_isTempAccount = isTemp;
}

bool GetIsTempAccount(void)
{
    return g_isTempAccount;
}

static int32_t SaveCurrentPublicInfoToFlash(uint8_t accountIndex, uint32_t addr)
{
    uint8_t hash[32];
    uint8_t verifyBuffer[256];
    char *jsonString = NULL;
    int32_t ret = SUCCESS_CODE;

    do {
        for (uint32_t eraseAddr = addr; eraseAddr < addr + SPI_FLASH_SIZE_USER1_DATA;
                eraseAddr += GD25QXX_SECTOR_SIZE) {
            ret = Gd25FlashSectorErase(eraseAddr);
            CHECK_ERRCODE_BREAK("erase account public info", ret);
        }
        CHECK_ERRCODE_BREAK("erase account public info", ret);

        jsonString = GetJsonStringFromPublicKey();
        if (jsonString == NULL) {
            ret = ERR_GENERAL_FAIL;
            break;
        }
        uint32_t size = strlen(jsonString);
        if (size == 0 || size > SPI_FLASH_SIZE_USER1_DATA - sizeof(size)) {
            ret = ERR_GENERAL_FAIL;
            break;
        }

        if (Gd25FlashWriteBuffer(addr, (uint8_t *)&size, sizeof(size)) != sizeof(size) ||
                Gd25FlashWriteBuffer(addr + sizeof(size), (uint8_t *)jsonString, size) != size) {
            ret = ERR_GENERAL_FAIL;
            break;
        }

        uint32_t storedSize = 0;
        if (Gd25FlashReadBuffer(addr, (uint8_t *)&storedSize, sizeof(storedSize)) != sizeof(storedSize) ||
                storedSize != size) {
            ret = ERR_GENERAL_FAIL;
            break;
        }
        for (uint32_t offset = 0; offset < size; offset += sizeof(verifyBuffer)) {
            uint32_t remaining = size - offset;
            uint32_t chunkSize = remaining < sizeof(verifyBuffer) ? remaining : sizeof(verifyBuffer);
            if (Gd25FlashReadBuffer(addr + sizeof(size) + offset, verifyBuffer, chunkSize) != chunkSize ||
                    memcmp(verifyBuffer, jsonString + offset, chunkSize) != 0) {
                ret = ERR_GENERAL_FAIL;
                break;
            }
        }
        CHECK_ERRCODE_BREAK("verify account public info", ret);

        sha256((struct sha256 *)hash, jsonString, size);
        ret = SetWalletDataHash(accountIndex, hash);
        CHECK_ERRCODE_BREAK("save account public info hash", ret);
    } while (0);

    if (jsonString != NULL) {
        EXT_FREE(jsonString);
    }
    CLEAR_ARRAY(hash);
    CLEAR_ARRAY(verifyBuffer);
    return ret;
}

#ifdef CYPHERPUNK_VERSION
#define ZCASH_CACHE_V3_DOMAIN_TEXT "zcash-cache-v3"
_Static_assert(sizeof(ZCASH_CACHE_V3_DOMAIN_TEXT) - 1 == ACCOUNT_SUBKEY_DOMAIN_LEN,
               "Zcash z3 domain length must remain byte-compatible");
static const uint8_t ZCASH_CACHE_V3_DOMAIN[ACCOUNT_SUBKEY_DOMAIN_LEN] =
    ZCASH_CACHE_V3_DOMAIN_TEXT;

int32_t FindAccountByPasswordAndDeriveZcashCacheKey(
    uint8_t *matchedAccountIndex, const char *password,
    uint8_t cacheKey[AES_KEY_LEN])
{
    return FindAccountByPasswordAndDeriveSubkey(
               matchedAccountIndex, password, ZCASH_CACHE_V3_DOMAIN, cacheKey);
}

int32_t VerifyAccountPasswordAndDeriveZcashCacheKey(
    uint8_t accountIndex, const char *password,
    uint8_t cacheKey[AES_KEY_LEN])
{
    return VerifyAccountPasswordAndDeriveSubkey(
               accountIndex, password, ZCASH_CACHE_V3_DOMAIN, cacheKey);
}

/// @brief Check a stored Zcash UFVK blob has an acceptable layout.
/// @param[in] value Stored value, may be NULL.
/// @return true if the blob layout is valid.
static bool IsValidZcashUfvkBlob(const char *value)
{
    if (value == NULL) {
        return false;
    }
    if (value[0] == 'z' && (value[1] == '2' || value[1] == '3')) {
        return IsHexStringWithLen(value + 2, 0);
    }
    return IsHexStringWithLen(value, 0);
}

/// @param[in] seed Wallet seed.
/// @param[in] seedLen Seed length.
/// @param[out] ufvkOut Optional, receives the plaintext UFVK. Can be NULL if not needed.
/// @param[in] ufvkOutLen Size of ufvkOut.
///         the derivation/encryption error. Caller frees.
NetworkType ZcashUfvkSlotNetwork(uint8_t chain)
{
    return chain == ZCASH_UFVK_ENCRYPTED_TEST_0 ? TestNet : MainNet;
}

uint8_t ZcashUfvkSlotForNetwork(NetworkType network)
{
    return network == TestNet ? ZCASH_UFVK_ENCRYPTED_TEST_0 : ZCASH_UFVK_ENCRYPTED_0;
}

static SimpleResponse_c_char *DeriveEncryptedZcashUFVKV3WithCacheKey(
    uint8_t chain, const uint8_t *seed, int seedLen, const uint8_t *cacheKey,
    char *ufvkOut, uint32_t ufvkOutLen)
{
    // Each slot is derived under its own coin type, not under whichever network
    // happens to be selected: both are written at account creation.
    SimpleResponse_c_char *ufvkResponse = derive_zcash_ufvk(
            (uint8_t *)seed, seedLen, GetXPubPath(chain), ZcashUfvkSlotNetwork(chain));
    if (ufvkResponse == NULL || ufvkResponse->error_code != 0) {
        return ufvkResponse;
    }

    uint8_t ivBytes[16];
    TrngGet(ivBytes, sizeof(ivBytes));
    SimpleResponse_c_char *encryptResult = rust_encrypt_ufvk_blob_v3(
            ufvkResponse->data, (uint8_t *)cacheKey, AES_KEY_LEN, ivBytes, sizeof(ivBytes));
    CLEAR_ARRAY(ivBytes);
    if (ufvkOut != NULL && encryptResult != NULL && encryptResult->error_code == 0) {
        strcpy_s(ufvkOut, ufvkOutLen, ufvkResponse->data);
    }
    if (ufvkResponse->data != NULL) {
        ClearSensitiveCString(ufvkResponse->data);
    }
    free_simple_response_c_char(ufvkResponse);
    return encryptResult;
}

static SimpleResponse_c_char *DeriveEncryptedZcashUFVKV3(
    uint8_t accountIndex, uint8_t chain, const uint8_t *seed, int seedLen,
    const char *password, char *ufvkOut, uint32_t ufvkOutLen)
{
    uint8_t cacheKey[AES_KEY_LEN] = {0};
    int32_t ret = VerifyAccountPasswordAndDeriveZcashCacheKey(
                      accountIndex, password, cacheKey);
    if (ret != SUCCESS_CODE) {
        CLEAR_ARRAY(cacheKey);
        return NULL;
    }
    SimpleResponse_c_char *encryptResult = DeriveEncryptedZcashUFVKV3WithCacheKey(
            chain, seed, seedLen, cacheKey, ufvkOut, ufvkOutLen);
    CLEAR_ARRAY(cacheKey);
    return encryptResult;
}

static int32_t ReplaceStoredZcashUFVK(uint8_t accountIndex, uint8_t chain,
                                      const SimpleResponse_c_char *encryptResult)
{
    if (encryptResult == NULL) {
        return ERR_GENERAL_FAIL;
    }
    if (encryptResult->error_code != 0) {
        printf("derive/encrypt zcash ufvk error: %s\r\n",
               encryptResult->error_message == NULL ? "unknown" : encryptResult->error_message);
        return encryptResult->error_code;
    }

    uint32_t valueLen = strnlen_s(encryptResult->data, SIMPLERESPONSE_C_CHAR_MAX_LEN) + 1;
    char *newValue = SRAM_MALLOC(valueLen);
    if (newValue == NULL) {
        return ERR_GENERAL_FAIL;
    }
    strcpy_s(newValue, valueLen, encryptResult->data);
    if (g_accountPublicInfo[chain].value != NULL) {
        SRAM_FREE(g_accountPublicInfo[chain].value);
    }
    g_accountPublicInfo[chain].value = newValue;
    if (!GetIsTempAccount()) {
        uint32_t addr = SPI_FLASH_ADDR_USER1_DATA + accountIndex * SPI_FLASH_ADDR_EACH_SIZE;
        return SaveCurrentPublicInfoToFlash(accountIndex, addr);
    }
    return SUCCESS_CODE;
}

int32_t MigrateLegacyZcashPublicInfoToV3(uint8_t accountIndex, uint8_t *seed, int seedLen,
    const uint8_t *cacheKey, char *ufvkOut,
    uint32_t ufvkOutLen)
{
    ASSERT(accountIndex <= 2);
    if (GetIsTempAccount()) {
        return ERR_GENERAL_FAIL;
    }

    // Both slots, because a half-migrated account has one network's key under
    // the v3 scheme and the other still absent.
    const uint8_t slots[] = {ZCASH_UFVK_ENCRYPTED_0, ZCASH_UFVK_ENCRYPTED_TEST_0};
    int32_t ret = CalculateAndStoreZcashSFP(seed, seedLen);
    for (size_t i = 0; i < NUMBER_OF_ARRAYS(slots) && ret == SUCCESS_CODE; i++) {
        // Only the selected network's plaintext is handed back; the other slot is
        // stored and nothing more.
        bool wanted = slots[i] == ZcashUfvkSlotForNetwork(GetNetworkType(HOME_WALLET_CARD_ZEC));
        SimpleResponse_c_char *encryptResult = DeriveEncryptedZcashUFVKV3WithCacheKey(
            slots[i], seed, seedLen, cacheKey,
            wanted ? ufvkOut : NULL, wanted ? ufvkOutLen : 0);
        if (encryptResult != NULL && encryptResult->error_code == 0) {
            ret = ReplaceStoredZcashUFVK(accountIndex, slots[i], encryptResult);
        } else {
            ret = encryptResult != NULL ? encryptResult->error_code : ERR_GENERAL_FAIL;
        }
        if (encryptResult != NULL) {
            free_simple_response_c_char(encryptResult);
        }
    }
    return ret;
}

int32_t RegenerateZcashUFVKV3(uint8_t accountIndex, const uint8_t *seed, int seedLen,
                              const char *password)
{
    ASSERT(accountIndex <= 2);
    if (GetIsTempAccount()) {
        return ERR_GENERAL_FAIL;
    }

    const uint8_t slots[] = {ZCASH_UFVK_ENCRYPTED_0, ZCASH_UFVK_ENCRYPTED_TEST_0};
    uint8_t cacheKey[AES_KEY_LEN] = {0};
    int32_t ret = VerifyAccountPasswordAndDeriveZcashCacheKey(accountIndex, password, cacheKey);
    if (ret == SUCCESS_CODE) {
        // The vault key moves to the new cache key in the same save. If that fails its copy is
        // dropped, and the next unlock derives it again.
        (void)EncryptZcashBonsaiKey(cacheKey);
        // Both slots together. Doing one would leave the other encrypted under a key
        // the seed no longer produces after a password change, which decrypts to
        // nothing at the next login.
        for (size_t i = 0; i < NUMBER_OF_ARRAYS(slots) && ret == SUCCESS_CODE; i++) {
            SimpleResponse_c_char *encryptResult = DeriveEncryptedZcashUFVKV3WithCacheKey(
                slots[i], seed, seedLen, cacheKey, NULL, 0);
            ret = ReplaceStoredZcashUFVK(accountIndex, slots[i], encryptResult);
            if (encryptResult != NULL) {
                free_simple_response_c_char(encryptResult);
            }
        }
    }
    CLEAR_ARRAY(cacheKey);
    return ret;
}
#endif

#ifndef BTC_ONLY
int32_t RegenerateAndStoreCurrentZcashSFP(uint8_t accountIndex, uint8_t *seed, int seedLen)
{
    ASSERT(accountIndex <= 2);
    int32_t ret = CalculateAndStoreZcashSFP(seed, seedLen);
    if (ret != SUCCESS_CODE || GetIsTempAccount()) {
        return ret;
    }
    uint32_t addr = SPI_FLASH_ADDR_USER1_DATA + accountIndex * SPI_FLASH_ADDR_EACH_SIZE;
    return SaveCurrentPublicInfoToFlash(accountIndex, addr);
}
#endif

#ifdef CYPHERPUNK_VERSION
/// Loads the vault's Bonsai key into RAM by decrypting the stored copy with `cacheKey`. Without
/// a readable copy, as for a wallet set up before the device stored one, derives the key and
/// saves it encrypted. Does nothing for a passphrase wallet or a short seed.
int32_t LoadCurrentZcashBonsaiKey(uint8_t accountIndex, const char *password, const uint8_t *cacheKey)
{
    ASSERT(accountIndex <= 2);
    if (GetIsTempAccount() || !IsZcashBonsaiSupportedForCurrentMnemonic() ||
            DecryptZcashBonsaiKey(cacheKey)) {
        return SUCCESS_CODE;
    }

    uint8_t seed[SEED_LEN] = {0};
    int seedLen = GetCurrentAccountSeedLen();
    int32_t ret;
    GuiApiEmitSignal(SIG_START_GENERATE_XPUB, NULL, 0);
    do {
        ret = GetAccountSeed(accountIndex, seed, password);
        CHECK_ERRCODE_BREAK("load seed for zcash bonsai key", ret);
        ret = VerifySeedMasterFingerprint(seed, seedLen);
        CHECK_ERRCODE_BREAK("verify seed fingerprint", ret);
        ret = CalculateAndStoreZcashBonsaiKey(seed, seedLen);
        CHECK_ERRCODE_BREAK("derive zcash bonsai key", ret);
        ret = EncryptZcashBonsaiKey(cacheKey);
        CHECK_ERRCODE_BREAK("encrypt zcash bonsai key", ret);
        uint32_t addr = SPI_FLASH_ADDR_USER1_DATA + accountIndex * SPI_FLASH_ADDR_EACH_SIZE;
        ret = SaveCurrentPublicInfoToFlash(accountIndex, addr);
    } while (0);
    CLEAR_ARRAY(seed);
    GuiApiEmitSignal(SIG_END_GENERATE_XPUB, NULL, 0);
    return ret;
}
#endif

int32_t TempAccountPublicInfo(uint8_t accountIndex, const char *password, bool set)
{
    uint32_t i;
    SimpleResponse_c_char *xPubResult = NULL;
    SimpleResponse_c_char *cip3Response = NULL;
    SimpleResponse_c_char *ledgerBitbox02Response = NULL;
    int32_t ret = SUCCESS_CODE;
    uint8_t seed[64] = {0};
    uint8_t entropy[64] = {0};
    uint8_t entropyLen = 0;
    char *mnemonic = NULL;
    MnemonicType mnemonicType = GetMnemonicType();
    bool isSlip39 = mnemonicType == MNEMONIC_TYPE_SLIP39;
    bool generationStarted = false;

    int seedLen = GetCurrentAccountSeedLen();

    char *passphrase = GetPassphrase(accountIndex);
    SetIsTempAccount(passphrase != NULL && passphrase[0] != 0);
    if (g_tempPublicKeyAccountIndex == accountIndex && set == false) {
        // g_accountPublicInfo stores the current temp public key.
        printf("g_accountPublicInfo stores the current temp public key.\r\n");
    } else {
        do {
            GuiApiEmitSignal(SIG_START_GENERATE_XPUB, NULL, 0);
            generationStarted = true;
            char* icarusMasterKey = NULL;
            char* ledgerBitbox02Key = NULL;
            FreePublicKeyRam();
            ret = GetAccountSeed(accountIndex, seed, password);
            CHECK_ERRCODE_BREAK("get temp account seed", ret);
            ret = VerifySeedMasterFingerprint(seed, seedLen);
            CHECK_ERRCODE_BREAK("verify temp account seed fingerprint", ret);
            ret = GetAccountEntropy(accountIndex, entropy, &entropyLen, password);
            CHECK_ERRCODE_BREAK("get temp account entropy", ret);

            if (!isSlip39) {
                ret = bip39_mnemonic_from_bytes(NULL, entropy, entropyLen, &mnemonic);
                CHECK_ERRCODE_BREAK("derive temp account mnemonic", ret);
                cip3Response = get_icarus_master_key(
                                   entropy, entropyLen, GetPassphrase(accountIndex));
                if (cip3Response == NULL || cip3Response->error_code != 0) {
                    ret = cip3Response == NULL ? ERR_GENERAL_FAIL : cip3Response->error_code;
                    break;
                }
                ledgerBitbox02Response = get_ledger_bitbox02_master_key(
                                             mnemonic, GetPassphrase(accountIndex));
                if (ledgerBitbox02Response == NULL || ledgerBitbox02Response->error_code != 0) {
                    ret = ledgerBitbox02Response == NULL ? ERR_GENERAL_FAIL : ledgerBitbox02Response->error_code;
                    break;
                }
                icarusMasterKey = cip3Response->data;
                ledgerBitbox02Key = ledgerBitbox02Response->data;
                ClearSensitiveCString(mnemonic);
                SRAM_FREE(mnemonic);
                mnemonic = NULL;
            }

            for (i = 0; i < NUMBER_OF_ARRAYS(g_chainTable); i++) {
                if (isSlip39 && (g_chainTable[i].cryptoKey == LEDGER_BITBOX02
#ifndef BTC_ONLY
                                 || (g_chainTable[i].cryptoKey == ZCASH_UFVK_ENCRYPTED && !IsZcashSupportedForCurrentMnemonic())
#endif
#ifdef WEB3_VERSION
                                 || (g_chainTable[i].chain == XPUB_TYPE_ZEC_TRANSPARENT_LEGACY && !IsZcashSupportedForCurrentMnemonic())
#endif
                                )) {
                    continue;
                }
#ifdef CYPHERPUNK_VERSION
                if (g_chainTable[i].cryptoKey == ZCASH_UFVK_ENCRYPTED) {
                    xPubResult = DeriveEncryptedZcashUFVKV3(
                                     accountIndex, g_chainTable[i].chain, seed, seedLen, password,
                                     NULL, 0);
                } else {
                    xPubResult = ProcessKeyType(seed, seedLen, g_chainTable[i].cryptoKey,
                                                g_chainTable[i].path, icarusMasterKey,
                                                ledgerBitbox02Key);
                }
#endif
#ifdef WEB3_VERSION
                if (g_chainTable[i].cryptoKey == BIP32_ED25519 && isSlip39) {
                    // ada slip23
                    xPubResult = cardano_get_pubkey_by_slip23(seed, seedLen, g_chainTable[i].path);
                } else {
                    xPubResult = ProcessKeyType(seed, seedLen, g_chainTable[i].cryptoKey,
                                                g_chainTable[i].path, icarusMasterKey,
                                                ledgerBitbox02Key);
                }
#endif
#ifdef BTC_ONLY
                xPubResult = ProcessKeyType(seed, seedLen, g_chainTable[i].cryptoKey,
                                            g_chainTable[i].path, icarusMasterKey,
                                            ledgerBitbox02Key);
#endif
                if (g_chainTable[i].cryptoKey == RSA_KEY && xPubResult == NULL) {
                    continue;
                }
                if (xPubResult == NULL || xPubResult->error_code != 0) {
                    ret = xPubResult == NULL ? ERR_GENERAL_FAIL : xPubResult->error_code;
                    if (xPubResult != NULL && xPubResult->error_message != NULL) {
                        printf("get_extended_pubkey error: %s\r\n", xPubResult->error_message);
                    }
                    break;
                }
                ASSERT(xPubResult->data);
                uint32_t valueLen = strnlen_s(
                                        xPubResult->data, SIMPLERESPONSE_C_CHAR_MAX_LEN) + 1;
                g_accountPublicInfo[i].value = SRAM_MALLOC(valueLen);
                if (g_accountPublicInfo[i].value == NULL) {
                    ret = ERR_GENERAL_FAIL;
                    break;
                }
                strcpy_s(g_accountPublicInfo[i].value, valueLen, xPubResult->data);
                free_simple_response_c_char(xPubResult);
                xPubResult = NULL;
            }
            CHECK_ERRCODE_BREAK("generate temp account public info", ret);
#ifndef BTC_ONLY
            if (IsZcashSupportedForCurrentMnemonic()) {
                ret = CalculateAndStoreZcashSFP(seed, seedLen);
                CHECK_ERRCODE_BREAK("calculate temp account zcash sfp", ret);
            }
#endif
            g_tempPublicKeyAccountIndex = accountIndex;
            if (g_tempParsePhraseJson != NULL) {
                cJSON_Delete(g_tempParsePhraseJson);
                g_tempParsePhraseJson = NULL;
            }

#ifdef BTC_ONLY
            initMultiSigWalletManager();
            ret = LoadCurrentAccountMultisigWallet(password);
            CHECK_ERRCODE_BREAK("load temp account multisig wallet", ret);
            LoadCurrentAccountMultiReceiveIndex();
#endif
        } while (0);
    }

    if (xPubResult != NULL) {
        free_simple_response_c_char(xPubResult);
    }
    if (cip3Response != NULL) {
        ClearSensitiveCString(cip3Response->data);
        free_simple_response_c_char(cip3Response);
    }
    if (ledgerBitbox02Response != NULL) {
        ClearSensitiveCString(ledgerBitbox02Response->data);
        free_simple_response_c_char(ledgerBitbox02Response);
    }
    if (mnemonic != NULL) {
        ClearSensitiveCString(mnemonic);
        SRAM_FREE(mnemonic);
    }
    CLEAR_ARRAY(seed);
    CLEAR_ARRAY(entropy);
    if (generationStarted) {
        GuiApiEmitSignal(SIG_END_GENERATE_XPUB, NULL, 0);
    }

    return ret;
}

int32_t DeleteAccountPublicInfoFlash(uint8_t accountIndex)
{
    if (accountIndex >= 3) {
        return ERR_GENERAL_FAIL;
    }
    const struct {
        uint32_t address;
        uint32_t size;
    } regions[] = {
        {SPI_FLASH_ADDR_USER1_DATA, SPI_FLASH_SIZE_USER1_DATA},
        {SPI_FLASH_ADDR_USER1_MUTABLE_DATA, SPI_FLASH_SIZE_USER1_MUTABLE_DATA},
        {SPI_FLASH_ADDR_USER1_MULTI_SIG_DATA, SPI_FLASH_SIZE_USER1_MULTI_SIG_DATA},
        {SPI_FLASH_RSA_USER1_DATA, SPI_FLASH_RSA_SIZE_USER1_DATA},
    };
    int32_t result = SUCCESS_CODE;
    for (uint32_t i = 0; i < sizeof(regions) / sizeof(regions[0]); i++) {
        uint32_t start = regions[i].address + accountIndex * SPI_FLASH_ADDR_EACH_SIZE;
        for (uint32_t addr = start; addr < start + regions[i].size; addr += GD25QXX_SECTOR_SIZE) {
            int32_t ret = Gd25FlashSectorErase(addr);
            if (result == SUCCESS_CODE && ret != SUCCESS_CODE) {
                result = ret;
            }
        }
    }
    FreePublicKeyRam();
#ifdef CYPHERPUNK_VERSION
    // Same reason: the region above is erased, but the parsed wallets stay in RAM until
    // the next unlock reloads them, so a deleted account's descriptors would otherwise
    // still be readable — and spendable-looking — from the Zcash screens.
    ZcashMultiSigWalletFree();
#endif
    return result;
}

int32_t DeleteAccountPublicInfo(uint8_t accountIndex)
{
    if (accountIndex >= 3) {
        return ERR_GENERAL_FAIL;
    }
    int32_t ret = DeleteAccountPublicInfoFlash(accountIndex);
    if (ret != SUCCESS_CODE) {
        return ret;
    }
    uint8_t rsaHash[32] = {0};
    ret = SetRsaPrimesHash(accountIndex, rsaHash);
    return ret;
}

char *GetCurrentAccountPath(ChainType chain)
{
    int32_t index = GetChainTableIndex(chain);
    if (index < 0) {
        return NULL;
    }
    return g_chainTable[index].path;
}

char *GetCurrentAccountPublicKey(ChainType chain)
{
#ifdef WEB3_VERSION
    if (chain == XPUB_TYPE_ARWEAVE) {
        return NULL;
    }
#endif
    uint8_t accountIndex;
    int32_t index = GetChainTableIndex(chain);

    accountIndex = GetCurrentAccountIndex();
    if (accountIndex > 2 || index < 0) {
        return NULL;
    }
    return g_accountPublicInfo[index].value;
}

/// @brief Get if the xPub already Exists.
/// @param[in] xPub
/// @return accountIndex, if not exists, return 255.
uint8_t SpecifiedXPubExist(const char *value)
{
    uint32_t addr, index, size;
    int32_t ret;
    cJSON *rootJson, *keyJson, *chainJson;
    char *jsonString = NULL, pubKeyString[PUB_KEY_MAX_LENGTH];
    uint8_t accountIndex = 255;

    for (index = 0; index < 3; index++) {
        addr = SPI_FLASH_ADDR_USER1_DATA + index * SPI_FLASH_ADDR_EACH_SIZE;
        ret = Gd25FlashReadBuffer(addr, (uint8_t *)&size, sizeof(size));
        ASSERT(ret == 4);
        if (size > SPI_FLASH_SIZE_USER1_DATA - 4) {
            continue;
        }

        do {
            jsonString = SRAM_MALLOC(size + 1);
            ret = Gd25FlashReadBuffer(addr + 4, (uint8_t *)jsonString, size);
            ASSERT(ret == size);
            jsonString[size] = 0;
            rootJson = cJSON_Parse(jsonString);
            if (rootJson == NULL) {
                break;
            }
            keyJson = cJSON_GetObjectItem(rootJson, "key");
            if (keyJson == NULL) {
                break;
            }
            chainJson = cJSON_GetObjectItem(keyJson, g_chainTable[0].name);
            if (chainJson == NULL) {
                break;
            }
            GetStringValue(chainJson, "value", pubKeyString, PUB_KEY_MAX_LENGTH);
            if (strcmp(pubKeyString, value) == 0) {
                accountIndex = index;
                break;
            }
        } while (0);
        SRAM_FREE(jsonString);
        cJSON_Delete(rootJson);
        if (accountIndex != 255) {
            break;
        }
    }

    return accountIndex;
}

int32_t FindAccountByXpub(const char *value, uint8_t *accountIndex)
{
    if (value == NULL || accountIndex == NULL) {
        return ERR_GENERAL_FAIL;
    }
    *accountIndex = INVALID_ACCOUNT_INDEX;
    for (uint8_t index = 0; index < 3; index++) {
        uint8_t iv[32] = {0};
        int32_t ret = SE_HmacEncryptRead(iv, index * PAGE_NUM_PER_ACCOUNT + PAGE_INDEX_IV);
        bool exists = CheckEntropy(iv, sizeof(iv));
        CLEAR_ARRAY(iv);
        if (ret != SUCCESS_CODE) {
            return ret;
        }
        if (!exists) {
            continue;
        }

        uint32_t size = 0;
        uint32_t addr = SPI_FLASH_ADDR_USER1_DATA + index * SPI_FLASH_ADDR_EACH_SIZE;
        if (Gd25FlashReadBuffer(addr, (uint8_t *)&size, sizeof(size)) != sizeof(size) ||
                size == 0 || size > SPI_FLASH_SIZE_USER1_DATA - 4) {
            return ERR_GENERAL_FAIL;
        }
        char *json = SRAM_MALLOC(size + 1);
        if (json == NULL) {
            return ERR_GENERAL_FAIL;
        }
        cJSON *root = NULL;
        bool matched = false;
        ret = ERR_GENERAL_FAIL;
        if (Gd25FlashReadBuffer(addr + 4, (uint8_t *)json, size) == size) {
            uint8_t hash[32];
            sha256((struct sha256 *)hash, json, size);
            bool valid = VerifyWalletDataHash(index, hash);
            CLEAR_ARRAY(hash);
            if (!valid) {
                SRAM_FREE(json);
                return ERR_KEYSTORE_EXTEND_PUBLIC_KEY_NOT_MATCH;
            }
            json[size] = '\0';
            root = cJSON_Parse(json);
            cJSON *key = cJSON_GetObjectItem(root, "key");
            cJSON *chain = cJSON_GetObjectItem(key, g_chainTable[0].name);
            cJSON *xpub = cJSON_GetObjectItem(chain, "value");
            if (cJSON_IsString(xpub) && xpub->valuestring != NULL && xpub->valuestring[0] != '\0') {
                matched = strcmp(value, xpub->valuestring) == 0;
                ret = SUCCESS_CODE;
            }
        }
        cJSON_Delete(root);
        SRAM_FREE(json);
        if (ret != SUCCESS_CODE) {
            return ret;
        }
        if (matched) {
            *accountIndex = index;
            return SUCCESS_CODE;
        }
    }
    return SUCCESS_CODE;
}

/// @brief
/// @param argc Test arg count.
/// @param argv Test arg values.
void AccountPublicInfoTest(int argc, char *argv[])
{
    char *result;
    uint8_t accountIndex;
    uint32_t addr, eraseAddr, size;

    if (strcmp(argv[0], "info") == 0) {
        PrintInfo();
    } else if (strcmp(argv[0], "json_fmt") == 0) {
        result = GetJsonStringFromPublicKey();
        printf("json string=%s\r\n", result);
        EXT_FREE(result);

        for (int i = 0; i < 3; i++) {
            addr = SPI_FLASH_ADDR_USER1_MUTABLE_DATA + i * SPI_FLASH_ADDR_EACH_SIZE;
            Gd25FlashReadBuffer(addr, (uint8_t *)&size, sizeof(size));
            result = SRAM_MALLOC(size + 1);
            Gd25FlashReadBuffer(addr + 4, (uint8_t *)result, size);
            printf("%d json string=%s\r\n", i, result);
            result[size] = 0;
            SRAM_FREE(result);
        }
    } else if (strcmp(argv[0], "xpub_exist") == 0) {
        VALUE_CHECK(argc, 2);
        accountIndex = SpecifiedXPubExist(argv[1]);
        printf("SpecifiedXPubExist=%d\r\n", accountIndex);
    } else if (strcmp(argv[0], "erase_coin") == 0) {
        addr = SPI_FLASH_ADDR_USER1_MUTABLE_DATA + GetCurrentAccountIndex() * SPI_FLASH_ADDR_EACH_SIZE;
        for (eraseAddr = addr; eraseAddr < addr + SPI_FLASH_SIZE_USER1_MUTABLE_DATA; eraseAddr += GD25QXX_SECTOR_SIZE) {
            Gd25FlashSectorErase(eraseAddr);
        }
    } else {
        printf("account public cmd err\r\n");
    }
}

static int GetChainTableSizeFromJson(cJSON *keyJson)
{
#ifdef WEB3_VERSION
    return cJSON_GetObjectItem(keyJson, "ar") != NULL ? NUMBER_OF_ARRAYS(g_chainTable) : NUMBER_OF_ARRAYS(g_chainTable) - 1;
#else
    return NUMBER_OF_ARRAYS(g_chainTable);
#endif
}

static bool GetPublicKeyFromJsonString(const char *string)
{
    cJSON *rootJson = NULL, *keyJson, *chainJson;
#ifndef BTC_ONLY
    cJSON *zcashSfpJson;
#endif
    char pubKeyString[PUB_KEY_MAX_LENGTH], versionString[VERSION_MAX_LENGTH];
    bool ret = true;
    uint32_t i;

#ifndef BTC_ONLY
    CLEAR_ARRAY(g_zcashSeedFingerprint);
    g_zcashSeedFingerprintValid = false;
#endif
#ifdef CYPHERPUNK_VERSION
    CLEAR_ARRAY(g_zcashBonsaiKey);
    CLEAR_ARRAY(g_zcashBonsaiKeyBlob);
#endif
    do {
        rootJson = cJSON_Parse(string);
        if (rootJson == NULL) {
            ret = false;
            break;
        }
        GetStringValue(rootJson, "version", versionString, VERSION_MAX_LENGTH);
        printf("xpub info version:%s\r\n", versionString);
        printf("g_xpubInfoVersion:%s\r\n", g_xpubInfoVersion);
        if (strcmp(versionString, g_xpubInfoVersion) != 0) {
            ret = false;
            break;
        }
#ifndef BTC_ONLY
        zcashSfpJson = cJSON_GetObjectItem(rootJson, ZCASH_SFP_JSON_KEY);
        if (cJSON_IsString(zcashSfpJson) &&
                IsHexStringWithLen(zcashSfpJson->valuestring, ZCASH_SFP_HEX_LEN)) {
            StrToHex(g_zcashSeedFingerprint, zcashSfpJson->valuestring);
            g_zcashSeedFingerprintValid = true;
        }
#endif
#ifdef CYPHERPUNK_VERSION
        // A missing or malformed key is derived again at the next unlock.
        cJSON *bonsaiKeyJson = cJSON_GetObjectItem(rootJson, ZCASH_BONSAI_KEY_JSON_KEY);
        if (cJSON_IsString(bonsaiKeyJson) && strncmp(bonsaiKeyJson->valuestring, "z3", 2) == 0 &&
                IsHexStringWithLen(bonsaiKeyJson->valuestring + 2, ZCASH_BONSAI_KEY_BLOB_LEN - 2)) {
            strcpy_s(g_zcashBonsaiKeyBlob, sizeof(g_zcashBonsaiKeyBlob), bonsaiKeyJson->valuestring);
        }
#endif
        keyJson = cJSON_GetObjectItem(rootJson, "key");
        if (keyJson == NULL) {
            ret = false;
            break;
        }

        int arraySize = GetChainTableSizeFromJson(keyJson);

        if (cJSON_GetArraySize(keyJson) != arraySize) {
            printf("chain number does not match:%d %d\n", cJSON_GetArraySize(keyJson), arraySize);
            ret = false;
            break;
        }
        for (i = 0; i < NUMBER_OF_ARRAYS(g_chainTable); i++) {
            if (g_chainTable[i].cryptoKey == RSA_KEY) {
                continue;
            }
            chainJson = cJSON_GetObjectItem(keyJson, g_chainTable[i].name);
            if (chainJson == NULL) {
                ret = false;
                break;
            } else {
                GetStringValue(chainJson, "value", pubKeyString, PUB_KEY_MAX_LENGTH);
                //printf("%s pub key=%s\r\n", g_chainTable[i].name, pubKeyString);
                size_t valueLen = strnlen_s(pubKeyString, PUB_KEY_MAX_LENGTH) + 1;
                g_accountPublicInfo[i].value = SRAM_MALLOC(valueLen);
                if (g_accountPublicInfo[i].value == NULL) {
                    ret = false;
                    break;
                }
                strcpy_s(g_accountPublicInfo[i].value, valueLen, pubKeyString);
            }
        }
    } while (0);
    cJSON_Delete(rootJson);

    return ret;
}

static char *GetJsonStringFromPublicKey(void)
{
    cJSON *rootJson, *chainsJson, *jsonItem;
    uint32_t i;
    char *retStr;

    rootJson = cJSON_CreateObject();
    chainsJson = cJSON_CreateObject();
    for (i = 0; i < NUMBER_OF_ARRAYS(g_chainTable); i++) {
        if (g_chainTable[i].cryptoKey == RSA_KEY) {
            continue;
        }
        jsonItem = cJSON_CreateObject();
        cJSON_AddItemToObject(jsonItem, "value", cJSON_CreateString(g_accountPublicInfo[i].value));
        cJSON_AddItemToObject(jsonItem, "current", cJSON_CreateNumber(g_accountPublicInfo[i].current));
        cJSON_AddItemToObject(chainsJson, g_chainTable[i].name, jsonItem);
    }
    cJSON_AddItemToObject(rootJson, "version", cJSON_CreateString(g_xpubInfoVersion));
#ifndef BTC_ONLY
    if (g_zcashSeedFingerprintValid) {
        char sfpHex[ZCASH_SFP_HEX_LEN + 1] = {0};
        ByteArrayToHexStr(g_zcashSeedFingerprint, sizeof(g_zcashSeedFingerprint), sfpHex);
        cJSON_AddItemToObject(rootJson, ZCASH_SFP_JSON_KEY, cJSON_CreateString(sfpHex));
    }
#endif
#ifdef CYPHERPUNK_VERSION
    if (g_zcashBonsaiKeyBlob[0] != '\0') {
        cJSON_AddItemToObject(rootJson, ZCASH_BONSAI_KEY_JSON_KEY, cJSON_CreateString(g_zcashBonsaiKeyBlob));
    }
#endif
    cJSON_AddItemToObject(rootJson, "key", chainsJson);
    retStr = cJSON_PrintBuffered(rootJson, SPI_FLASH_SIZE_USER1_DATA - 4, 0);
    RemoveFormatChar(retStr);
    cJSON_Delete(rootJson);
    return retStr;
}

static void FreePublicKeyRam(void)
{
    g_tempPublicKeyAccountIndex = INVALID_ACCOUNT_INDEX;
#ifndef BTC_ONLY
    CLEAR_ARRAY(g_zcashSeedFingerprint);
    g_zcashSeedFingerprintValid = false;
#endif
#ifdef CYPHERPUNK_VERSION
    CLEAR_ARRAY(g_zcashBonsaiKey);
    CLEAR_ARRAY(g_zcashBonsaiKeyBlob);
#endif
    for (uint32_t i = 0; i < XPUB_TYPE_NUM; i++) {
        if (g_accountPublicInfo[i].value != NULL) {
            SRAM_FREE(g_accountPublicInfo[i].value);
            g_accountPublicInfo[i].value = NULL;
        }
    }
}

#ifndef BTC_ONLY
static int32_t CalculateAndStoreZcashSFP(uint8_t *seed, int seedLen)
{
    int32_t ret = SUCCESS_CODE;
    SimpleResponse_u8 *response = calculate_zcash_seed_fingerprint(seed, seedLen);
    if (response == NULL) {
        return ERR_GENERAL_FAIL;
    }
    if (response->error_code != 0) {
        ret = response->error_code;
        if (response->error_message != NULL) {
            printf("calculate zcash sfp error: %s\r\n", response->error_message);
        }
    } else {
        memcpy_s(g_zcashSeedFingerprint, sizeof(g_zcashSeedFingerprint),
                 response->data, sizeof(g_zcashSeedFingerprint));
        g_zcashSeedFingerprintValid = true;
    }
    free_simple_response_u8(response);
    return ret;
}

bool GetCurrentAccountZcashSFP(uint8_t *outSfp)
{
    ASSERT(outSfp != NULL);
    if (!g_zcashSeedFingerprintValid) {
        return false;
    }
    memcpy_s(outSfp, ZCASH_SFP_LEN, g_zcashSeedFingerprint, sizeof(g_zcashSeedFingerprint));
    return true;
}
#endif

#ifdef CYPHERPUNK_VERSION
/// Bonsai needs a seed with 256 bits of entropy, as signing does.
static bool IsZcashBonsaiSupportedForCurrentMnemonic(void)
{
    return IsZcashSupportedForCurrentMnemonic() && GetCurrentAccountEntropyLen() >= 32;
}

/// Derives the vault's Bonsai key from `seed` into RAM. `EncryptZcashBonsaiKey` prepares the
/// copy that is saved.
static int32_t CalculateAndStoreZcashBonsaiKey(uint8_t *seed, int seedLen)
{
    SimpleResponse_c_char *response = derive_zcash_bonsai_vault_key(seed, seedLen);
    if (response == NULL) {
        return ERR_GENERAL_FAIL;
    }
    int32_t ret = response->error_code;
    if (ret == SUCCESS_CODE && IsHexStringWithLen(response->data, ZCASH_BONSAI_KEY_HEX_LEN)) {
        strcpy_s(g_zcashBonsaiKey, sizeof(g_zcashBonsaiKey), response->data);
    } else if (ret == SUCCESS_CODE) {
        ret = ERR_GENERAL_FAIL;
    }
    free_simple_response_c_char(response);
    return ret;
}

/// Encrypts the vault key in RAM under `cacheKey`, in the UFVK's z3 format, as the copy to save
/// with the public info. With no key in RAM there is no copy.
static int32_t EncryptZcashBonsaiKey(const uint8_t *cacheKey)
{
    CLEAR_ARRAY(g_zcashBonsaiKeyBlob);
    if (g_zcashBonsaiKey[0] == '\0') {
        return SUCCESS_CODE;
    }
    uint8_t iv[16];
    TrngGet(iv, sizeof(iv));
    SimpleResponse_c_char *response = rust_encrypt_ufvk_blob_v3(
            g_zcashBonsaiKey, (uint8_t *)cacheKey, AES_KEY_LEN, iv, sizeof(iv));
    CLEAR_ARRAY(iv);
    if (response == NULL) {
        return ERR_GENERAL_FAIL;
    }
    int32_t ret = response->error_code;
    if (ret == SUCCESS_CODE &&
            strnlen_s(response->data, sizeof(g_zcashBonsaiKeyBlob)) == ZCASH_BONSAI_KEY_BLOB_LEN) {
        strcpy_s(g_zcashBonsaiKeyBlob, sizeof(g_zcashBonsaiKeyBlob), response->data);
    } else if (ret == SUCCESS_CODE) {
        ret = ERR_GENERAL_FAIL;
    }
    free_simple_response_c_char(response);
    return ret;
}

/// Decrypts the stored vault key with `cacheKey` into RAM. Returns false when there is no stored
/// copy or it doesn't decrypt to a key.
static bool DecryptZcashBonsaiKey(const uint8_t *cacheKey)
{
    CLEAR_ARRAY(g_zcashBonsaiKey);
    if (g_zcashBonsaiKeyBlob[0] == '\0') {
        return false;
    }
    SimpleResponse_c_char *response = rust_decrypt_ufvk_blob_v3(
            g_zcashBonsaiKeyBlob, (uint8_t *)cacheKey, AES_KEY_LEN);
    if (response == NULL) {
        return false;
    }
    if (response->error_code == SUCCESS_CODE &&
            IsHexStringWithLen(response->data, ZCASH_BONSAI_KEY_HEX_LEN)) {
        strcpy_s(g_zcashBonsaiKey, sizeof(g_zcashBonsaiKey), response->data);
    }
    ClearSensitiveCString(response->data);
    free_simple_response_c_char(response);
    return g_zcashBonsaiKey[0] != '\0';
}

/// The hex public key of the vault, Bonsai receiver 0 of Zcash account 0 on Mainnet, which the
/// account's public info keeps encrypted so the device can show and recognize the vault without
/// the seed, or NULL until it's decrypted at unlock. A seed with less than 256 bits of entropy and
/// a passphrase wallet have none.
const char *GetCurrentAccountZcashBonsaiKey(void)
{
    return g_zcashBonsaiKey[0] == '\0' ? NULL : g_zcashBonsaiKey;
}
#endif

static void PrintInfo(void)
{
    char *value;
    for (uint32_t i = 0; i < NUMBER_OF_ARRAYS(g_chainTable); i++) {
        value = GetCurrentAccountPublicKey(g_chainTable[i].chain);
        if (value != NULL) {
            printf("%s pub key=%s\r\n", g_chainTable[i].name, value);
        }
    }
}

bool GetFirstReceive(const char* chainName)
{
    int32_t ret = SUCCESS_CODE;
    uint32_t addr, size;
    char *jsonString = NULL;

    uint8_t account = GetCurrentAccountIndex();
    ASSERT(account < 3);
    addr = SPI_FLASH_ADDR_USER1_MUTABLE_DATA + account * SPI_FLASH_ADDR_EACH_SIZE;
    ret = Gd25FlashReadBuffer(addr, (uint8_t *)&size, sizeof(size));
    ASSERT(ret == 4);

    jsonString = SRAM_MALLOC(size + 1);
    ret = Gd25FlashReadBuffer(addr + 4, (uint8_t *)jsonString, size);
    ASSERT(ret == size);
    jsonString[size] = 0;

    cJSON *rootJson = cJSON_Parse(jsonString);
    SRAM_FREE(jsonString);
    cJSON *item = cJSON_GetObjectItem(rootJson, chainName);
    bool state = false;
    if (item == NULL) {
        printf("GetFirstReceive cannot get %s\r\n", chainName);
    } else {
        cJSON *firstRecv = cJSON_GetObjectItem(item, "firstRecv");
        state = firstRecv->valueint;
    }
    cJSON_Delete(rootJson);
    return state;
}

void SetFirstReceive(const char* chainName, bool isFirst)
{
    int32_t ret = SUCCESS_CODE;
    uint32_t addr, size, eraseAddr;
    char *jsonString = NULL;

    uint8_t account = GetCurrentAccountIndex();
    ASSERT(account < 3);
    addr = SPI_FLASH_ADDR_USER1_MUTABLE_DATA + account * SPI_FLASH_ADDR_EACH_SIZE;
    ret = Gd25FlashReadBuffer(addr, (uint8_t *)&size, sizeof(size));
    ASSERT(ret == 4);

    jsonString = SRAM_MALLOC(size + 1);
    ret = Gd25FlashReadBuffer(addr + 4, (uint8_t *)jsonString, size);
    ASSERT(ret == size);
    jsonString[size] = 0;

    cJSON *rootJson = cJSON_Parse(jsonString);
    SRAM_FREE(jsonString);
    cJSON *item = cJSON_GetObjectItem(rootJson, chainName);
    if (item == NULL) {
        printf("SetFirstReceive cannot get %s\r\n", chainName);
        cJSON *jsonItem = cJSON_CreateObject();
        cJSON_AddItemToObject(jsonItem, "recvIndex", cJSON_CreateNumber(0));
        cJSON_AddItemToObject(jsonItem, "recvPath", cJSON_CreateNumber(GetDefaultReceivePath(chainName)));
        cJSON_AddItemToObject(jsonItem, "firstRecv", cJSON_CreateBool(isFirst));
        cJSON_AddItemToObject(jsonItem, "manage", cJSON_CreateBool(true));
        cJSON_AddItemToObject(rootJson, chainName, jsonItem);
    } else {
        cJSON_ReplaceItemInObject(item, "firstRecv", cJSON_CreateBool(isFirst));
    }

    for (eraseAddr = addr; eraseAddr < addr + SPI_FLASH_SIZE_USER1_MUTABLE_DATA; eraseAddr += GD25QXX_SECTOR_SIZE) {
        Gd25FlashSectorErase(eraseAddr);
    }
    jsonString = cJSON_PrintBuffered(rootJson, SPI_FLASH_SIZE_USER1_MUTABLE_DATA - 4, false);
    cJSON_Delete(rootJson);
    RemoveFormatChar(jsonString);
    size = strlen(jsonString);
    Gd25FlashWriteBuffer(addr, (uint8_t *)&size, 4);
    Gd25FlashWriteBuffer(addr + 4, (uint8_t *)jsonString, size);
    EXT_FREE(jsonString);
}

void appendWalletItemToJson(MultiSigWalletItem_t *item, void *root)
{
    cJSON *walletItem = cJSON_CreateObject();
    cJSON_AddNumberToObject(walletItem, "order", item->order);
    cJSON_AddStringToObject(walletItem, "name", item->name);
    cJSON_AddStringToObject(walletItem, "verify_code", item->verifyCode);
    cJSON_AddStringToObject(walletItem, "verify_without_mfp", item->verifyWithoutMfp);
    cJSON_AddNumberToObject(walletItem, "network", item->network);
    cJSON_AddStringToObject(walletItem, "wallet_config", item->walletConfig);
    cJSON_AddStringToObject(walletItem, "format", item->format);
    cJSON_AddBoolToObject(walletItem, "passphrase", item->passphrase);
    cJSON_AddItemToArray((cJSON*)root, walletItem);
}

static uint32_t MultiSigWalletSaveDefault(uint32_t addr, uint8_t accountIndex)
{
    uint32_t eraseAddr, size;
    char *retStr;
    uint8_t hash[32];
    for (eraseAddr = addr; eraseAddr < addr + SPI_FLASH_SIZE_USER1_MULTI_SIG_DATA; eraseAddr += GD25QXX_SECTOR_SIZE) {
        Gd25FlashSectorErase(eraseAddr);
    }

    cJSON *rootJson = cJSON_CreateObject();
    assert(rootJson != NULL);
    cJSON_AddItemToObject(rootJson, "version", cJSON_CreateString(g_multiSigInfoVersion));
    cJSON_AddItemToObject(rootJson, "multi_sig_wallet_list", cJSON_CreateArray());
    retStr = cJSON_PrintBuffered(rootJson, SPI_FLASH_SIZE_USER1_MULTI_SIG_DATA - 4, false);

    cJSON_Delete(rootJson);
    size = strlen(retStr);
    Gd25FlashWriteBuffer(addr, (uint8_t *)&size, 4);
    int len = Gd25FlashWriteBuffer(addr + 4, (uint8_t *)retStr, size);
    assert(len == size);
    sha256((struct sha256 *)hash, retStr, size);
    if (SetMultisigDataHash(accountIndex, hash) != SUCCESS_CODE) {
        printf("set multi hash failed\r\n");
    }
    EXT_FREE(retStr);
    return size;
}

void MultiSigWalletSave(MultiSigWalletManager_t *manager)
{
    uint8_t account = GetCurrentAccountIndex();
    ASSERT(account < 3);
    uint32_t addr, eraseAddr, size;
    uint8_t hash[32];
    int len = 0;

    addr = SPI_FLASH_ADDR_USER1_MULTI_SIG_DATA + account * SPI_FLASH_ADDR_EACH_SIZE;
    printf("MultiSigWalletsave save addr is %x\r\n", (unsigned int)addr);
    for (eraseAddr = addr; eraseAddr < addr + SPI_FLASH_SIZE_USER1_MULTI_SIG_DATA; eraseAddr += GD25QXX_SECTOR_SIZE) {
        Gd25FlashSectorErase(eraseAddr);
    }
    cJSON *rootJson = cJSON_CreateObject();
    cJSON_AddItemToObject(rootJson, "version", cJSON_CreateString(g_multiSigInfoVersion));
    cJSON *walletList = cJSON_CreateArray();
    manager->traverseList(appendWalletItemToJson, (void*)walletList);
    cJSON_AddItemToObject(rootJson, "multi_sig_wallet_list", walletList);
    char *retStr;
    retStr = cJSON_PrintBuffered(rootJson, 1024 * 8, 0);
    size = strlen(retStr);
    assert(size < SPI_FLASH_SIZE_USER1_MULTI_SIG_DATA - 4);
    cJSON_Delete(rootJson);

    Gd25FlashWriteBuffer(addr, (uint8_t *)&size, sizeof(size));
    len = Gd25FlashWriteBuffer(addr + 4, (uint8_t *)retStr, size);
    assert(len == size);
    // write se
    sha256((struct sha256 *)hash, retStr, size);
    if (SetMultisigDataHash(account, hash) != SUCCESS_CODE) {
        printf("set multi hash failed\r\n");
    }
    CLEAR_ARRAY(hash);
    EXT_FREE(retStr);
}

int32_t MultiSigWalletGet(uint8_t accountIndex, const char *password, MultiSigWalletManager_t *manager)
{
    ASSERT(accountIndex < 3);

    uint32_t addr, size;
    int32_t ret = SUCCESS_CODE;
    char *jsonString = NULL;
    uint8_t hash[32];

    addr = SPI_FLASH_ADDR_USER1_MULTI_SIG_DATA + accountIndex * SPI_FLASH_ADDR_EACH_SIZE;
    printf("MultiSigWalletGet read addr is %x\r\n", (unsigned int)addr);
    ret = Gd25FlashReadBuffer(addr, (uint8_t *)&size, sizeof(size));
    ASSERT(ret == 4);
    if (size == 0xffffffff || size == 0) {
        size = MultiSigWalletSaveDefault(addr, accountIndex);
    }

    jsonString = SRAM_MALLOC(size + 1);
    ret = Gd25FlashReadBuffer(addr + 4, (uint8_t *)jsonString, size);
    ASSERT(ret == size);
    jsonString[size] = 0;

#ifndef COMPILE_SIMULATOR
    sha256((struct sha256 *)hash, jsonString, strlen(jsonString));
    if (!VerifyMultisigWalletDataHash(accountIndex, hash)) {
        CLEAR_ARRAY(hash);
        SRAM_FREE(jsonString);
        return ERR_KEYSTORE_EXTEND_PUBLIC_KEY_NOT_MATCH;
    } else {
        ret = SUCCESS_CODE;
    }
    CLEAR_ARRAY(hash);
#else
    ret = SUCCESS_CODE;
#endif

    cJSON *rootJson = cJSON_Parse(jsonString);
    SRAM_FREE(jsonString);

    cJSON *multiSigWalletList = cJSON_GetObjectItem(rootJson, "multi_sig_wallet_list");
    int walletListSize = cJSON_GetArraySize(multiSigWalletList);

    if (multiSigWalletList != NULL) {

        char *strCache = (char *) MULTI_SIG_MALLOC(MULTI_SIG_STR_CACHE_LENGTH);

        for (int i = 0; i < walletListSize; i++) {

            MultiSigWalletItem_t *multiSigWalletItem = (MultiSigWalletItem_t*) MULTI_SIG_MALLOC(sizeof(MultiSigWalletItem_t));
            cJSON *wallet = cJSON_GetArrayItem(multiSigWalletList, i);
            cJSON *order = cJSON_GetObjectItem(wallet, "order");
            multiSigWalletItem->order = order->valueint;
            GetStringValue(wallet, "name", strCache, MULTI_SIG_STR_CACHE_LENGTH);
            size_t stringLen = strlen(strCache) + 1;
            multiSigWalletItem->name = MULTI_SIG_MALLOC(stringLen);
            strcpy_s(multiSigWalletItem->name, stringLen, strCache);

            GetStringValue(wallet, "verify_code", strCache, MULTI_SIG_STR_CACHE_LENGTH);
            stringLen = strlen(strCache) + 1;
            multiSigWalletItem->verifyCode = MULTI_SIG_MALLOC(stringLen);
            strcpy_s(multiSigWalletItem->verifyCode, stringLen, strCache);

            GetStringValue(wallet, "verify_without_mfp", strCache, MULTI_SIG_STR_CACHE_LENGTH);
            stringLen = strlen(strCache) + 1;
            multiSigWalletItem->verifyWithoutMfp = MULTI_SIG_MALLOC(stringLen);
            strcpy_s(multiSigWalletItem->verifyWithoutMfp, stringLen, strCache);

            cJSON *network = cJSON_GetObjectItem(wallet, "network");

            multiSigWalletItem->network = network->valueint;

            GetStringValue(wallet, "wallet_config", strCache, MULTI_SIG_STR_CACHE_LENGTH);
            stringLen = strlen(strCache) + 1;
            multiSigWalletItem->walletConfig = MULTI_SIG_MALLOC(stringLen);
            strcpy_s(multiSigWalletItem->walletConfig, stringLen, strCache);

            GetStringValue(wallet, "format", strCache, MULTI_SIG_STR_CACHE_LENGTH);
            stringLen = strlen(strCache) + 1;
            multiSigWalletItem->format = MULTI_SIG_MALLOC(stringLen);
            strcpy_s(multiSigWalletItem->format, stringLen, strCache);

            cJSON *passphrase = cJSON_GetObjectItem(wallet, "passphrase");
            multiSigWalletItem->passphrase = passphrase ? passphrase->valueint : 0;

            manager->insertNode(multiSigWalletItem);
        }
        MULTI_SIG_FREE(strCache);
    }
    cJSON_Delete(rootJson);
    return ret;
}

static bool IsReceiveIndexValid(const char *chainName, uint32_t index)
{
#ifdef WEB3_VERSION
    if (!strcmp(chainName, "SUI") || !strcmp(chainName, "APT") || !strcmp(chainName, "IOTA")) {
        return index < 10;
    }
    if (!strcmp(chainName, "XLM")) {
        return index < 5;
    }
#endif
    return index <= 0x7FFFFFFF;
}

uint32_t GetAccountReceiveIndex(const char* chainName)
{
    uint32_t index = 0;
    bool valid = true;
    cJSON *rootJson = ReadAndParseAccountJson(NULL, NULL);

    cJSON *item = cJSON_GetObjectItem(rootJson, chainName);
    valid = cJSON_IsObject(rootJson) && (item == NULL || cJSON_IsObject(item));
    if (!valid) {
        CleanupJson(rootJson);
        ClearSecretCache();
    }
    ASSERT(valid);
    if (item == NULL) {
        printf("receive index cannot get %s\r\n", chainName);
        cJSON *jsonItem = cJSON_CreateObject();
        cJSON_AddItemToObject(jsonItem, "recvIndex", cJSON_CreateNumber(0)); // recvIndex is the address index
        cJSON_AddItemToObject(jsonItem, "recvPath", cJSON_CreateNumber(GetDefaultReceivePath(chainName))); // recvPath is the derivation path type
        cJSON_AddItemToObject(jsonItem, "firstRecv", cJSON_CreateBool(true)); // firstRecv is the first receive address
        if ((!strcmp(chainName, "BTC") || !strcmp(chainName, "ETH"))) {
            cJSON_AddItemToObject(jsonItem, "manage", cJSON_CreateBool(true));
        } else {
            cJSON_AddItemToObject(jsonItem, "manage", cJSON_CreateBool(false));
        }
        cJSON_AddItemToObject(rootJson, chainName, jsonItem);
    } else {
        cJSON *recvIndex = cJSON_GetObjectItem(item, "recvIndex");
        if (recvIndex != NULL) {
            valid = cJSON_IsNumber(recvIndex) && recvIndex->valuedouble >= 0 &&
                    recvIndex->valuedouble <= 0x7FFFFFFF && recvIndex->valuedouble == recvIndex->valueint;
            if (valid) {
                index = recvIndex->valueint;
            }
        }
    }

    if (!PassphraseExist(GetCurrentAccountIndex())) {
        cJSON_Delete(rootJson);
    }
    valid = valid && IsReceiveIndexValid(chainName, index);
    if (!valid) {
        ClearSecretCache();
    }
    ASSERT(valid);
    return index;
}

void SetAccountReceiveIndex(const char* chainName, uint32_t index)
{
    bool valid = IsReceiveIndexValid(chainName, index);
    if (!valid) {
        ClearSecretCache();
    }
    ASSERT(valid);
    uint32_t addr;
    cJSON *rootJson = ReadAndParseAccountJson(&addr, NULL);

    cJSON *item = cJSON_GetObjectItem(rootJson, chainName);
    if (item == NULL) {
        printf("SetAccountReceiveIndex cannot get %s\r\n", chainName);
    }

    cJSON *recvIndex = cJSON_GetObjectItem(item, "recvIndex");
    if (recvIndex != NULL) {
        cJSON_ReplaceItemInObject(item, "recvIndex", cJSON_CreateNumber(index));
    } else {
        cJSON_AddItemToObject(item, "recvIndex", cJSON_CreateNumber(index));
    }

    if (!PassphraseExist(GetCurrentAccountIndex())) {
        WriteJsonToFlash(addr, rootJson);
        cJSON_Delete(rootJson);
    }
}

uint32_t GetAccountReceivePath(const char* chainName)
{
    uint32_t index = 0;
    bool valid = true;
    cJSON *rootJson = ReadAndParseAccountJson(NULL, NULL);

    cJSON *item = cJSON_GetObjectItem(rootJson, chainName);
    valid = cJSON_IsObject(rootJson) && (item == NULL || cJSON_IsObject(item));
    if (!valid) {
        CleanupJson(rootJson);
        ClearSecretCache();
    }
    ASSERT(valid);
    if (item == NULL) {
        index = GetDefaultReceivePath(chainName);
        cJSON *jsonItem = cJSON_CreateObject();
        cJSON_AddItemToObject(jsonItem, "recvIndex", cJSON_CreateNumber(0)); // recvIndex is the address index
        cJSON_AddItemToObject(jsonItem, "recvPath", cJSON_CreateNumber(index)); // recvPath is the derivation path type
        cJSON_AddItemToObject(jsonItem, "firstRecv", cJSON_CreateBool(true)); // firstRecv is the first receive address
        if ((!strcmp(chainName, "BTC") || !strcmp(chainName, "ETH"))) {
            cJSON_AddItemToObject(jsonItem, "manage", cJSON_CreateBool(true));
        } else {
            cJSON_AddItemToObject(jsonItem, "manage", cJSON_CreateBool(false));
        }
        cJSON_AddItemToObject(rootJson, chainName, jsonItem);
    } else {
        cJSON *recvPath = cJSON_GetObjectItem(item, "recvPath");
        if (recvPath != NULL) {
            valid = cJSON_IsNumber(recvPath) && recvPath->valuedouble >= 0 &&
                    recvPath->valuedouble <= 0x7FFFFFFF && recvPath->valuedouble == recvPath->valueint;
            if (valid) {
                index = recvPath->valueint;
            }
        }
    }
    if (!PassphraseExist(GetCurrentAccountIndex())) {
        cJSON_Delete(rootJson);
    }
#ifdef WEB3_VERSION
    if (!strcmp(chainName, "ETH") || !strcmp(chainName, "SOL") || !strcmp(chainName, "HNT")) {
        valid = valid && index < 3;
    } else if (!strcmp(chainName, "AVAX") || !strcmp(chainName, "ADA")) {
        valid = valid && index < 2;
    }
#endif
    if (!valid) {
        ClearSecretCache();
    }
    ASSERT(valid);
    return index;
}

void SetAccountReceivePath(const char* chainName, uint32_t index)
{
    uint32_t addr;
    cJSON *rootJson = ReadAndParseAccountJson(&addr, NULL);

    cJSON *item = cJSON_GetObjectItem(rootJson, chainName);
    if (item == NULL) {
        printf("SetAccountReceivePath cannot get %s\r\n", chainName);
        if (!PassphraseExist(GetCurrentAccountIndex())) {
            cJSON_Delete(rootJson);
        } else {
            cJSON *jsonItem = cJSON_CreateObject();
            cJSON_AddItemToObject(jsonItem, "recvIndex", cJSON_CreateNumber(0)); // recvIndex is the address index
            cJSON_AddItemToObject(jsonItem, "recvPath", cJSON_CreateNumber(index)); // recvPath is the derivation path type
            cJSON_AddItemToObject(jsonItem, "firstRecv", cJSON_CreateBool(false)); // firstRecv is the first receive address
            cJSON_AddItemToObject(jsonItem, "manage", cJSON_CreateBool(false));
            cJSON_AddItemToObject(rootJson, chainName, jsonItem);
        }
        return;
    }
    cJSON *recvPath = cJSON_GetObjectItem(item, "recvPath");
    if (recvPath != NULL) {
        cJSON_ReplaceItemInObject(item, "recvPath", cJSON_CreateNumber(index));
    } else {
        cJSON_AddItemToObject(item, "recvPath", cJSON_CreateNumber(index));
    }

    WriteJsonToFlash(addr, rootJson);
    if (!PassphraseExist(GetCurrentAccountIndex())) {
        cJSON_Delete(rootJson);
    }
}

uint32_t GetAccountIndex(const char* chainName)
{
    uint32_t index = 0;
    cJSON *rootJson = ReadAndParseAccountJson(NULL, NULL);

    cJSON *item = cJSON_GetObjectItem(rootJson, chainName);
    if (item == NULL) {
        printf("account index cannot get %s\r\n", chainName);
    } else {
        cJSON *recvAccount = cJSON_GetObjectItem(item, "recvAccount");
        index = recvAccount ? recvAccount->valueint : 0;
    }
    if (!PassphraseExist(GetCurrentAccountIndex())) {
        cJSON_Delete(rootJson);
    }
    return index;
}

void SetAccountIndex(const char* chainName, uint32_t index)
{
    uint32_t addr;
    cJSON *rootJson = ReadAndParseAccountJson(&addr, NULL);

    cJSON *item = cJSON_GetObjectItem(rootJson, chainName);
    if (item == NULL) {
        printf("SetAccountIndex cannot get %s\r\n", chainName);
        cJSON_Delete(rootJson);
        return;
    }
    cJSON *recvAccount = cJSON_GetObjectItem(item, "recvAccount");
    if (recvAccount != NULL) {
        cJSON_ReplaceItemInObject(item, "recvAccount", cJSON_CreateNumber(index));
    } else {
        cJSON_AddItemToObject(item, "recvAccount", cJSON_CreateNumber(index));
    }

    WriteJsonToFlash(addr, rootJson);
    if (!PassphraseExist(GetCurrentAccountIndex())) {
        cJSON_Delete(rootJson);
    }
}

uint32_t GetConnectWalletPathIndex(const char* walletName)
{
    char name[BUFFER_SIZE_32];
    strncpy_s(name, BUFFER_SIZE_32, walletName, BUFFER_SIZE_32);
    RemoveFormatChar(name);
    int cmpResult = -1;
    uint32_t defaultIndex = 0;
    if ((strcmp_s(name, sizeof(name), "Solflare", &cmpResult) == EOK && cmpResult == 0) ||
            (strcmp_s(name, sizeof(name), "Helium", &cmpResult) == EOK && cmpResult == 0)) {
        defaultIndex = 2;
    }
    return GetTemplateWalletValue(name, "derivePath", defaultIndex);
}

void SetConnectWalletPathIndex(const char* walletName, uint32_t index)
{
    char name[BUFFER_SIZE_32];
    strncpy_s(name, BUFFER_SIZE_32, walletName, BUFFER_SIZE_32);
    RemoveFormatChar(name);
    SetTemplateWalletValue(name, "derivePath", index);
}

uint32_t GetConnectWalletAccountIndex(const char* walletName)
{
    uint32_t index = 0;
    char name[BUFFER_SIZE_32];
    strncpy_s(name, BUFFER_SIZE_32, walletName, BUFFER_SIZE_32);
    RemoveFormatChar(name);
    cJSON *rootJson = ReadAndParseAccountJson(NULL, NULL);
    cJSON *item = cJSON_GetObjectItem(rootJson, name);
    if (item == NULL) {
        printf("GetConnectWalletAccountIndex get %s not exist\r\n", name);
    } else {
        cJSON *walletAccount = cJSON_GetObjectItem(item, "walletAccount");
        index = walletAccount ? walletAccount->valueint : 0;
    }
    if (!PassphraseExist(GetCurrentAccountIndex())) {
        cJSON_Delete(rootJson);
    }
    return index;
}

void SetConnectWalletAccountIndex(const char* walletName, uint32_t index)
{
    uint32_t addr;
    char name[BUFFER_SIZE_32];
    strncpy_s(name, BUFFER_SIZE_32, walletName, BUFFER_SIZE_32);
    RemoveFormatChar(name);
    cJSON *rootJson = ReadAndParseAccountJson(&addr, NULL);

    cJSON *item = cJSON_GetObjectItem(rootJson, name);
    if (item == NULL) {
        cJSON *jsonItem = cJSON_CreateObject();
        cJSON_AddItemToObject(jsonItem, "walletAccount", cJSON_CreateNumber(index));
        cJSON_AddItemToObject(rootJson, name, jsonItem);
    } else {
        cJSON *walletAccount = cJSON_GetObjectItem(item, "walletAccount");
        if (walletAccount != NULL) {
            cJSON_ReplaceItemInObject(item, "walletAccount", cJSON_CreateNumber(index));
        } else {
            cJSON_AddItemToObject(item, "walletAccount", cJSON_CreateNumber(index));
        }
    }

    WriteJsonToFlash(addr, rootJson);
    if (!PassphraseExist(GetCurrentAccountIndex())) {
        cJSON_Delete(rootJson);
    }
}

uint32_t GetConnectWalletNetwork(const char* walletName)
{
    uint32_t index = 0;
    cJSON *rootJson = ReadAndParseAccountJson(NULL, NULL);

    cJSON *item = cJSON_GetObjectItem(rootJson, walletName);
    if (item == NULL) {
        printf("GetConnectWalletNetwork get %s\r\n", walletName);
    } else {
        cJSON *walletNetwork = cJSON_GetObjectItem(item, "walletNetwork");
        index = walletNetwork ? walletNetwork->valueint : 0;
    }
    if (!PassphraseExist(GetCurrentAccountIndex())) {
        cJSON_Delete(rootJson);
    }
    return index;
}

void SetConnectWalletNetwork(const char* walletName, uint32_t index)
{
    uint32_t addr;
    cJSON *rootJson = ReadAndParseAccountJson(&addr, NULL);

    cJSON *item = cJSON_GetObjectItem(rootJson, walletName);
    if (item == NULL) {
        cJSON *jsonItem = cJSON_CreateObject();
        cJSON_AddItemToObject(jsonItem, "walletNetwork", cJSON_CreateNumber(index));
        cJSON_AddItemToObject(rootJson, walletName, jsonItem);
    } else {
        cJSON *walletNetwork = cJSON_GetObjectItem(item, "walletNetwork");
        if (walletNetwork != NULL) {
            cJSON_ReplaceItemInObject(item, "walletNetwork", cJSON_CreateNumber(index));
        } else {
            cJSON_AddItemToObject(item, "walletNetwork", cJSON_CreateNumber(index));
        }
    }

    WriteJsonToFlash(addr, rootJson);
    if (!PassphraseExist(GetCurrentAccountIndex())) {
        cJSON_Delete(rootJson);
    }
}

static uint32_t GetTemplateWalletValue(const char* walletName, const char* key, uint32_t defaultValue)
{
    uint32_t value = defaultValue;
    cJSON* rootJson = ReadAndParseAccountJson(NULL, NULL);
    cJSON* item = cJSON_GetObjectItem(rootJson, walletName);
    if (item == NULL) {
        printf("GetTemplateWalletValue get %s not exist\r\n", walletName);
    } else {
        cJSON* valueItem = cJSON_GetObjectItem(item, key);
        value = valueItem ? valueItem->valueint : defaultValue;
    }
    CleanupJson(rootJson);
    return value;
}

static void SetTemplateWalletValue(const char* walletName, const char* key, uint32_t value)
{
    uint32_t addr;
    cJSON* rootJson = ReadAndParseAccountJson(&addr, NULL);

    cJSON* item = cJSON_GetObjectItem(rootJson, walletName);
    if (item == NULL) {
        item = cJSON_CreateObject();
        cJSON_AddItemToObject(rootJson, walletName, item);
    }

    cJSON* valueItem = cJSON_GetObjectItem(item, key);
    if (valueItem != NULL) {
        cJSON_SetNumberValue(valueItem, value);
    } else {
        cJSON_AddNumberToObject(item, key, value);
    }

    WriteJsonToFlash(addr, rootJson);
    CleanupJson(rootJson);
}

static void CleanupJson(cJSON* json)
{
    if (!PassphraseExist(GetCurrentAccountIndex())) {
        cJSON_Delete(json);
    }
}

static cJSON* ReadAndParseAccountJson(uint32_t *outAddr, uint32_t *outSize)
{
    int32_t ret = SUCCESS_CODE;
    uint32_t addr, size;
    char *jsonString = NULL;
    cJSON *rootJson = NULL;

    uint8_t account = GetCurrentAccountIndex();
    ASSERT(account < 3);
    if (PassphraseExist(account)) {
        if (g_tempParsePhraseJson == NULL) {
            g_tempParsePhraseJson = cJSON_CreateObject();
        }
        return g_tempParsePhraseJson;
    } else {
        if (g_tempParsePhraseJson != NULL) {
            cJSON_Delete(g_tempParsePhraseJson);
            g_tempParsePhraseJson = NULL;
        }
    }
    addr = SPI_FLASH_ADDR_USER1_MUTABLE_DATA + account * SPI_FLASH_ADDR_EACH_SIZE;
    ret = Gd25FlashReadBuffer(addr, (uint8_t *)&size, sizeof(size));
    ASSERT(ret == 4);

    jsonString = SRAM_MALLOC(size + 1);
    ret = Gd25FlashReadBuffer(addr + 4, (uint8_t *)jsonString, size);
    ASSERT(ret == size);
    jsonString[size] = 0;

    rootJson = cJSON_Parse(jsonString);
    SRAM_FREE(jsonString);

    if (outAddr) *outAddr = addr;
    if (outSize) *outSize = size;

    return rootJson;
}

static void WriteJsonToFlash(uint32_t addr, cJSON *rootJson)
{
    uint32_t eraseAddr, size;
    char *jsonString = NULL;

    uint8_t account = GetCurrentAccountIndex();
    ASSERT(account < 3);
    if (PassphraseExist(account)) {
        return;
    }

    for (eraseAddr = addr; eraseAddr < addr + SPI_FLASH_SIZE_USER1_MUTABLE_DATA; eraseAddr += GD25QXX_SECTOR_SIZE) {
        Gd25FlashSectorErase(eraseAddr);
    }
    jsonString = cJSON_PrintBuffered(rootJson, SPI_FLASH_SIZE_USER1_MUTABLE_DATA - 4, false);
    if (jsonString == NULL) {
        return;
    }
    RemoveFormatChar(jsonString);
    size = strlen(jsonString);
    Gd25FlashWriteBuffer(addr, (uint8_t *)&size, 4);
    Gd25FlashWriteBuffer(addr + 4, (uint8_t *)jsonString, size);
    EXT_FREE(jsonString);
}
