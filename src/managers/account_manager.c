#include "account_manager.h"
#include "keystore.h"
#include "se_manager.h"
#include "err_code.h"
#include "se_interface.h"
#include "user_utils.h"
#include "account_public_info.h"
#include "assert.h"
#include "secret_cache.h"
#include "log_print.h"
#include "user_memory.h"
#include "librust_c.h"
#ifdef COMPILE_SIMULATOR
#include "simulator_storage.h"
#else
#include "drv_otp.h"
#include "drv_mpu.h"
#include "safe_str_lib.h"
#endif

#define PIN_HASH_WIPED_MAGIC            0xA5

typedef struct {
    uint8_t loginPasswordErrorCount;
    uint8_t currentPasswordErrorCount;
    uint8_t reserved1[2];
    uint32_t lastLockDeviceTime;
    uint8_t pinHashWiped;                //byte 8, PIN_HASH_WIPED_MAGIC when legacy hash pages are wiped.
    uint8_t reserved2[23];               //byte 9~31 reserved.
} PublicInfo_t;

static uint8_t g_currentAccountIndex = ACCOUNT_INDEX_LOGOUT;
static uint8_t g_lastAccountIndex = ACCOUNT_INDEX_LOGOUT;
static AccountInfo_t g_currentAccountInfo = {0};
static PublicInfo_t g_publicInfo = {0};

#ifndef BTC_ONLY
static ZcashUFVKCache_t g_zcashUFVKcache = {.accountIndex = ACCOUNT_INDEX_LOGOUT};
#ifdef CYPHERPUNK_VERSION
// RAM only and never persisted: the Testnet UFVK the user turned on in Connect
// Software Wallet. ClearZcashUFVK drops it, so it lasts until the next unlock.
static uint8_t g_zcashTestnetAccountIndex = ACCOUNT_INDEX_LOGOUT;
static char g_zcashTestnetUFVK[ZCASH_UFVK_BUFFER_SIZE] = {'\0'};
#endif
#ifdef BONSAI
// The hex of the Bonsai key reply the Zodl/Vizor QR carries: receivers 0 and 1 of
// the account in g_zcashUFVKcache on Mainnet and of g_zcashTestnetAccountIndex on
// Testnet. ClearZcashUFVK drops both.
static char g_zcashBonsaiKeys[ZCASH_BONSAI_KEYS_BUFFER_SIZE] = {'\0'};
static char g_zcashTestnetBonsaiKeys[ZCASH_BONSAI_KEYS_BUFFER_SIZE] = {'\0'};
#endif
static void ClearZcashUFVK();
#endif

// The legacy page-8 PIN-hash wipe (gen-1 only) lives in se_backend_gen1.c's boot_migrate, dispatched
// below via SE_BootMigrate(). The gen-2 backend has no such wipe.

/// @brief Get current account info from SE, and copy info to g_currentAccountInfo.
/// @return err code.
static int32_t ReadCurrentAccountInfo(void)
{
    uint8_t accountIndex, param[32];
    AccountInfo_t *pAccountInfo = (AccountInfo_t *)param;
    int32_t ret;

    accountIndex = GetCurrentAccountIndex();
    ASSERT(accountIndex <= 2);
    ret = SE_HmacEncryptRead(param, accountIndex * PAGE_NUM_PER_ACCOUNT + PAGE_INDEX_PARAM);
    if (ret == SUCCESS_CODE) {
        memcpy_s(&g_currentAccountInfo, sizeof(AccountInfo_t), pAccountInfo, sizeof(AccountInfo_t));
    }
    return ret;
}

/// @brief Keystore init, secret self test.
/// @return err code.
int32_t AccountManagerInit(void)
{
    int32_t ret;
    ASSERT(sizeof(AccountInfo_t) == 32);
    ASSERT(sizeof(PublicInfo_t) == 32);
    ret = SE_HmacEncryptRead((uint8_t *)&g_publicInfo, PAGE_PUBLIC_INFO);
    CHECK_ERRCODE_RETURN_INT(ret);
    // One-time boot migration, dispatched to the generation backend: gen-1 wipes the legacy page-8 PIN
    // hash; gen-2 and UNPROVISIONED/INVALID are no-ops. The wipe lives only in se_backend_gen1.c.
    ret = SE_BootMigrate();
    return ret;
}

bool AccountManagerIsNeedReset(void)
{
    if (g_publicInfo.loginPasswordErrorCount < 10) {
        return false;
    }
    return true;
}

/// @brief Get passcode type of the current account.
/// @return Passcode type.
PasscodeType GetPasscodeType(void)
{
    return g_currentAccountInfo.passcodeType;
}

uint8_t *GetCurrentAccountMfp()
{
    return g_currentAccountInfo.mfp;
}

/// @brief Get mnemonic type of the current account.
/// @return Mnemonic type.
MnemonicType GetMnemonicType(void)
{
    if (g_currentAccountInfo.isSlip39) {
        return MNEMONIC_TYPE_SLIP39;
    }
    if (g_currentAccountInfo.isTon) {
        return MNEMONIC_TYPE_TON;
    }
    return MNEMONIC_TYPE_BIP39;
}

/// @brief Set passcode type for the current account.
/// @param[in] type Passcode type.
void SetPasscodeType(PasscodeType type)
{
    g_currentAccountInfo.passcodeType = type;
    SaveCurrentAccountInfo();
}
/// @brief Set mnemonic type for the current account.
/// @param[in] type Mnemonic type.
void SetMnemonicType(MnemonicType type)
{
    g_currentAccountInfo.isSlip39 = 0;
    g_currentAccountInfo.isTon = 0;
    switch (type) {
    case MNEMONIC_TYPE_SLIP39:
        g_currentAccountInfo.isSlip39 = 1;
        break;
    case MNEMONIC_TYPE_TON:
        g_currentAccountInfo.isTon = 1;
        break;
    default:
        break;
    }
    SaveCurrentAccountInfo();
}

int32_t CreateNewAccount(uint8_t accountIndex, const uint8_t *entropy, uint8_t entropyLen, const char *password, bool *cleanupRequired)
{
    ASSERT(accountIndex <= 2);
    if (cleanupRequired != NULL) {
        *cleanupRequired = false;
    }
    int32_t ret = DestroyAccount(accountIndex);
    CHECK_ERRCODE_RETURN_INT(ret);
    if (cleanupRequired != NULL) {
        *cleanupRequired = true;
    }
    CLEAR_OBJECT(g_currentAccountInfo);
    g_currentAccountIndex = accountIndex;
    ret = SE_SetAccountStatus(accountIndex, ACCOUNT_STATUS_CREATING);
    CHECK_ERRCODE_RETURN_INT(ret);
    ret = SetWalletName(SecretCacheGetWalletName());
    CHECK_ERRCODE_RETURN_INT(ret);
    ret = SetWalletIconIndex(SecretCacheGetWalletIconIndex());
    CHECK_ERRCODE_RETURN_INT(ret);

    ret = SaveNewBip39Entropy(accountIndex, entropy, entropyLen, password);
    CHECK_ERRCODE_RETURN_INT(ret);

    ret = SaveCurrentAccountInfo();
    CHECK_ERRCODE_RETURN_INT(ret);
    ret = AccountPublicInfoSwitch(g_currentAccountIndex, password, true);
    CHECK_ERRCODE_RETURN_INT(ret);
#ifdef CYPHERPUNK_VERSION
    ret = SetupZcashCache(accountIndex, password, NULL);
    CHECK_ERRCODE_RETURN_INT(ret);
#endif
#ifdef WEB3_VERSION
    ret = SetupZcashSFP(accountIndex, password);
    CHECK_ERRCODE_RETURN_INT(ret);
#endif
    return ret;
}

int32_t CreateNewSlip39Account(uint8_t accountIndex, const uint8_t *ems, const uint8_t *entropy, uint8_t entropyLen, const char *password, uint16_t id, bool eb, uint8_t ie, bool *cleanupRequired)
{
    ASSERT(accountIndex <= 2);
    if (cleanupRequired != NULL) {
        *cleanupRequired = false;
    }
    int32_t ret = DestroyAccount(accountIndex);
    CHECK_ERRCODE_RETURN_INT(ret);
    if (cleanupRequired != NULL) {
        *cleanupRequired = true;
    }
    CLEAR_OBJECT(g_currentAccountInfo);
    g_currentAccountIndex = accountIndex;
    g_currentAccountInfo.isSlip39 = true;
    ret = SE_SetAccountStatus(accountIndex, ACCOUNT_STATUS_CREATING);
    CHECK_ERRCODE_RETURN_INT(ret);
    ret = SetWalletName(SecretCacheGetWalletName());
    CHECK_ERRCODE_RETURN_INT(ret);
    ret = SetWalletIconIndex(SecretCacheGetWalletIconIndex());
    CHECK_ERRCODE_RETURN_INT(ret);

    ret = SaveNewSlip39Entropy(accountIndex, ems, entropy, entropyLen, password, id, ie);
    CHECK_ERRCODE_RETURN_INT(ret);
    memcpy_s(g_currentAccountInfo.slip39Id, sizeof(g_currentAccountInfo.slip39Id), &id, sizeof(id));
    uint8_t ieEb = ie | (eb << 4);
    memcpy_s(g_currentAccountInfo.slip39IeEb, sizeof(g_currentAccountInfo.slip39IeEb), &ieEb, sizeof(ie));
    ret = SaveCurrentAccountInfo();
    CHECK_ERRCODE_RETURN_INT(ret);
    ret = AccountPublicInfoSwitch(g_currentAccountIndex, password, true);
    CHECK_ERRCODE_RETURN_INT(ret);
#ifdef CYPHERPUNK_VERSION
    ret = SetupZcashCache(accountIndex, password, NULL);
    CHECK_ERRCODE_RETURN_INT(ret);
#endif
#ifdef WEB3_VERSION
    ret = SetupZcashSFP(accountIndex, password);
    CHECK_ERRCODE_RETURN_INT(ret);
#endif
    return ret;
}

/// @brief Verify password for the account that was login. PasswordErrorCount++ if err.
/// @param[in] password Password string.
/// @return err code.
int32_t VerifyCurrentAccountPassword(const char *password)
{
    uint8_t accountIndex;
    int32_t ret;
    uint8_t previousErrorCount = g_publicInfo.currentPasswordErrorCount;

    do {
        accountIndex = GetCurrentAccountIndex();
        if (accountIndex > 2) {
            ret = ERR_KEYSTORE_NOT_LOGIN;
            break;
        }
#ifdef COMPILE_SIMULATOR
        ret = SimulatorVerifyCurrentPassword(accountIndex, password);
#else
        ret = VerifyAccountPassword(accountIndex, password);
#endif
        if (ret == SUCCESS_CODE) {
            g_publicInfo.currentPasswordErrorCount = 0;
        } else if (ret == ERR_KEYSTORE_PASSWORD_ERR) {
            g_publicInfo.currentPasswordErrorCount++;
            printf("password error count=%d\r\n", g_publicInfo.currentPasswordErrorCount);
        } else {
            break;
        }
        int32_t writeRet = SE_HmacEncryptWrite((uint8_t *)&g_publicInfo, PAGE_PUBLIC_INFO);
        if (writeRet != SUCCESS_CODE) {
            g_publicInfo.currentPasswordErrorCount = previousErrorCount;
            ret = writeRet;
        }
    } while (0);

    return ret;
}

int32_t RecordCurrentPasswordError(uint8_t maxCount, uint8_t *errorCount)
{
    uint8_t previousErrorCount = g_publicInfo.currentPasswordErrorCount;

    if (g_publicInfo.currentPasswordErrorCount < maxCount) {
        g_publicInfo.currentPasswordErrorCount++;
    } else {
        g_publicInfo.currentPasswordErrorCount = maxCount;
    }
    printf("current password error count=%d\r\n", g_publicInfo.currentPasswordErrorCount);
    int32_t ret = SE_HmacEncryptWrite((uint8_t *)&g_publicInfo, PAGE_PUBLIC_INFO);
    if (ret != SUCCESS_CODE) {
        g_publicInfo.currentPasswordErrorCount = previousErrorCount;
        return ret;
    }
    if (errorCount != NULL) {
        *errorCount = g_publicInfo.currentPasswordErrorCount;
    }
    return SUCCESS_CODE;
}

/// @brief Verify ownership against any wallet and tick the LOGIN error counter WITHOUT logging in.
/// Used by forget-pass "Prove Device Ownership" so wrong attempts count toward the device wipe
/// (loginPasswordErrorCount). The count is clamped at maxCount (= MAX_LOGIN_PASSWORD_ERROR_COUNT)
/// because the modal is escapable and the count persists.
/// @param[out] accountIndex matched account index on success (may be NULL).
/// @param[in] password Password string.
/// @param[in] maxCount clamp ceiling for the login error counter (= MAX_LOGIN_PASSWORD_ERROR_COUNT).
/// @return err code.
int32_t VerifyOwnershipPasswordTryAll(uint8_t *accountIndex, const char *password, uint8_t maxCount)
{
    uint8_t previousErrorCount = g_publicInfo.loginPasswordErrorCount;
    int32_t ret = FindAccountByPassword(accountIndex, password);
    if (ret == SUCCESS_CODE) {
        g_publicInfo.loginPasswordErrorCount = 0;
    } else if (ret == ERR_KEYSTORE_PASSWORD_ERR) {
        if (g_publicInfo.loginPasswordErrorCount < maxCount) {
            g_publicInfo.loginPasswordErrorCount++;
        } else {
            // pin at the wipe threshold (heals a stale over-cap value too).
            g_publicInfo.loginPasswordErrorCount = maxCount;
        }
        printf("prove-ownership login error count=%d\r\n", g_publicInfo.loginPasswordErrorCount);
    } else {
        return ret;   // transient SE error: don't touch the counter
    }
    int32_t writeRet = SE_HmacEncryptWrite((uint8_t *)&g_publicInfo, PAGE_PUBLIC_INFO);
    if (writeRet != SUCCESS_CODE) {
        g_publicInfo.loginPasswordErrorCount = previousErrorCount;
        if (accountIndex != NULL) {
            *accountIndex = ACCOUNT_INDEX_LOGOUT;
        }
        return writeRet;
    }
    return ret;
}

int32_t ClearCurrentPasswordErrorCount(void)
{
    uint8_t previousLoginErrorCount = g_publicInfo.loginPasswordErrorCount;
    uint8_t previousCurrentErrorCount = g_publicInfo.currentPasswordErrorCount;

    printf("clear current password error count\r\n");
    g_publicInfo.loginPasswordErrorCount = 0;
    g_publicInfo.currentPasswordErrorCount = 0;
    int32_t ret = SE_HmacEncryptWrite((uint8_t *)&g_publicInfo, PAGE_PUBLIC_INFO);
    if (ret != SUCCESS_CODE) {
        g_publicInfo.loginPasswordErrorCount = previousLoginErrorCount;
        g_publicInfo.currentPasswordErrorCount = previousCurrentErrorCount;
    }
    return ret;
}

/// @brief Find account by password, if success set current account id. PasswordErrorCount++ if err.
/// @param[out] accountIndex If password verify success, matched account index would be set here. Can be NULL if not needed.
/// @param password Password string.
/// @return err code.
int32_t VerifyPasswordAndLogin(uint8_t *accountIndex, const char *password)
{
    int32_t ret;
    uint8_t tempIndex;
    uint8_t previousLoginErrorCount = g_publicInfo.loginPasswordErrorCount;
    uint8_t previousCurrentErrorCount = g_publicInfo.currentPasswordErrorCount;
    bool countersChanged = false;
    bool countersPersisted = false;
#ifdef CYPHERPUNK_VERSION
    uint8_t zcashCacheKey[AES_KEY_LEN];
    CLEAR_ARRAY(zcashCacheKey);
    ret = FindAccountByPasswordAndDeriveZcashCacheKey(
              &tempIndex, password, zcashCacheKey);
#else
    ret = FindAccountByPassword(&tempIndex, password);
#endif

    if (ret == SUCCESS_CODE) {
        g_currentAccountIndex = tempIndex;
        g_lastAccountIndex = tempIndex;
        if (accountIndex) {
            *accountIndex = tempIndex;
        }
        ret = ReadCurrentAccountInfo();
        if (ret != SUCCESS_CODE) {
            goto login_cleanup;
        }
        g_publicInfo.loginPasswordErrorCount = 0;
        g_publicInfo.currentPasswordErrorCount = 0;
        countersChanged = true;
#ifndef BTC_ONLY
        ClearZcashUFVK();
#endif
        if (PassphraseExist(g_currentAccountIndex)) {
            //passphrase exist.
            printf("passphrase exist\r\n");
            ret = TempAccountPublicInfo(g_currentAccountIndex, password, false);
        } else {
            printf("passphrase not exist, info switch\r\n");
            ret = AccountPublicInfoSwitch(g_currentAccountIndex, password, false);
        }
        if (ret != SUCCESS_CODE) {
            goto login_cleanup;
        }
#ifdef CYPHERPUNK_VERSION
        ret = SetupZcashCache(tempIndex, password, zcashCacheKey);
        CLEAR_ARRAY(zcashCacheKey);
        if (ret != SUCCESS_CODE) {
            goto login_cleanup;
        }
#endif
#ifdef WEB3_VERSION
        ret = SetupZcashSFP(tempIndex, password);
        if (ret != SUCCESS_CODE) {
            goto login_cleanup;
        }
#endif
    } else if (ret == ERR_KEYSTORE_PASSWORD_ERR) {
        g_publicInfo.loginPasswordErrorCount++;
        countersChanged = true;
    } else {
        goto login_cleanup;
    }
    {
        int32_t writeRet = SE_HmacEncryptWrite((uint8_t *)&g_publicInfo, PAGE_PUBLIC_INFO);
        if (writeRet != SUCCESS_CODE) {
            ret = writeRet;
        } else {
            countersPersisted = true;
        }
    }
login_cleanup:
#ifdef CYPHERPUNK_VERSION
    CLEAR_ARRAY(zcashCacheKey);
#endif
    if (ret != SUCCESS_CODE) {
        if (countersChanged && !countersPersisted) {
            g_publicInfo.loginPasswordErrorCount = previousLoginErrorCount;
            g_publicInfo.currentPasswordErrorCount = previousCurrentErrorCount;
        }
        LogoutCurrentAccount();
        if (accountIndex != NULL) {
            *accountIndex = ACCOUNT_INDEX_LOGOUT;
        }
    }
    return ret;
}

/// @brief Get current account index.
/// @return current account index.return 255 if not currently authenticated.
uint8_t GetCurrentAccountIndex(void)
{
    return g_currentAccountIndex;
}

uint8_t GetLastAccountIndex(void)
{
    return g_lastAccountIndex;
}

/// @brief Set last account index.
void SetCurrentAccountIndex(void)
{
    g_currentAccountIndex = g_lastAccountIndex;
}

void SetCurrentAccountMfp(uint8_t* mfp)
{
    memcpy_s(g_currentAccountInfo.mfp, sizeof(g_currentAccountInfo.mfp), mfp, 4);
}

void SetCurrentAccountEntropyLen(uint8_t entropyLen)
{
    g_currentAccountInfo.entropyLen = entropyLen;
}

/// @brief Get exist account number.
/// @param[out] accountNum 1~3
/// @return err code.
int32_t GetExistAccountNum(uint8_t *accountNum)
{
    int32_t ret;
    uint8_t data[32], count = 0;

#ifdef COMPILE_SIMULATOR
    *accountNum = SimulatorGetAccountNum();
    return SUCCESS_CODE;
#endif

    for (uint8_t i = 0; i < 3; i++) {
        ret = SE_HmacEncryptRead(data, i * PAGE_NUM_PER_ACCOUNT + PAGE_INDEX_IV);
        CHECK_ERRCODE_BREAK("read iv", ret);
        if (CheckEntropy(data, 32)) {
            count++;
        }
    }
    CLEAR_ARRAY(data);
    if (ret == SUCCESS_CODE) {
        *accountNum = count;
    }

    return ret;
}

/// @brief Logout current account.
void LogoutCurrentAccount(void)
{
    g_currentAccountIndex = ACCOUNT_INDEX_LOGOUT;

}

/// @brief Get the specific account info.
/// @param[in] accountIndex
/// @param[out] pInfo
/// @return err code.
int32_t GetAccountInfo(uint8_t accountIndex, AccountInfo_t *pInfo)
{
    ASSERT(accountIndex <= 2);
    return SE_HmacEncryptRead((uint8_t *)pInfo, accountIndex * PAGE_NUM_PER_ACCOUNT + PAGE_INDEX_PARAM);
}

/// @brief Erase public info in SE.
/// @return err code.
int32_t ErasePublicInfo(void)
{
    CLEAR_OBJECT(g_publicInfo);
    return SE_HmacEncryptWrite((uint8_t *)&g_publicInfo, PAGE_PUBLIC_INFO);
}

bool IsPinHashWiped(void)
{
    return g_publicInfo.pinHashWiped == PIN_HASH_WIPED_MAGIC;
}

int32_t SetPinHashWiped(bool wiped)
{
    uint8_t oldPinHashWiped = g_publicInfo.pinHashWiped;
    int32_t ret;

    g_publicInfo.pinHashWiped = wiped ? PIN_HASH_WIPED_MAGIC : 0;
    ret = SE_HmacEncryptWrite((uint8_t *)&g_publicInfo, PAGE_PUBLIC_INFO);
    if (ret != SUCCESS_CODE) {
        g_publicInfo.pinHashWiped = oldPinHashWiped;
    }
    return ret;
}

/// @brief Get slip39 idrandom identifier of the current account.
/// @return idrandom identifier.
uint16_t GetSlip39Id(void)
{
    uint16_t id;
    memcpy(&id, g_currentAccountInfo.slip39Id, 2);
    return id;
}

/// @brief Get slip39 iteration exponent of the current account.
/// @return iteration exponent.
uint8_t GetSlip39Ie(void)
{
    uint8_t ieEb;
    memcpy(&ieEb, g_currentAccountInfo.slip39IeEb, 1);
    return ieEb & 0x0F;
}

/// @brief Get slip39 extendable backup flag of the current account.
/// @return extendable backup flag.
uint8_t GetSlip39Eb(void)
{
    uint8_t ieEb;
    memcpy(&ieEb, g_currentAccountInfo.slip39IeEb, 1);
    return ieEb >> 4;
}

/// @brief Get a boolean representing whether passphrase exists for the current account.
/// @return passphrase exists.
bool GetPassphraseQuickAccess(void)
{
    return g_currentAccountInfo.passphraseQuickAccess != 0;
}

/// @brief Get a boolean representing whether passphrase mark enable for the current account.
/// @return passphrase exists.
bool GetPassphraseMark(void)
{
    return g_currentAccountInfo.passphraseMark != 0;
}

/// @brief Get wallet icon index of the current account.
/// @return wallet icon index.
uint8_t GetWalletIconIndex(void)
{
    return g_currentAccountInfo.iconIndex;
}

/// @brief Get wallet name of the current account.
/// @return wallet name string.
char *GetWalletName(void)
{
    return g_currentAccountInfo.walletName;
}

/// @return err code.
int32_t SetWalletDesc(const char *walletName, uint8_t iconIndex)
{
    if (walletName == NULL || strnlen_s(walletName, WALLET_NAME_MAX_LEN + 1) > WALLET_NAME_MAX_LEN) {
        return ERR_GENERAL_FAIL;
    }
    AccountInfo_t previous = g_currentAccountInfo;
    memset_s(g_currentAccountInfo.walletName, sizeof(g_currentAccountInfo.walletName), 0,
             sizeof(g_currentAccountInfo.walletName));
    strcpy_s(g_currentAccountInfo.walletName, WALLET_NAME_MAX_LEN + 1, walletName);
    g_currentAccountInfo.iconIndex = iconIndex;

    int32_t ret = SaveCurrentAccountInfo();
    if (ret != SUCCESS_CODE) {
        g_currentAccountInfo = previous;
    }
    CLEAR_OBJECT(previous);
    return ret;
}

/// @brief Set passphrase quick access enable for the current account.
/// @param[in] enable Quick access enable.
int32_t SetPassphraseQuickAccess(bool enable)
{
    uint8_t previousQuickAccess = g_currentAccountInfo.passphraseQuickAccess;
    uint8_t previousMark = g_currentAccountInfo.passphraseMark;

    g_currentAccountInfo.passphraseQuickAccess = enable ? 1 : 0;
    // should only show quick access after restart.
    if (PassphraseExist(GetCurrentAccountIndex()) == true) {
        g_currentAccountInfo.passphraseMark = true;
    }
    int32_t ret = SaveCurrentAccountInfo();
    if (ret != SUCCESS_CODE) {
        g_currentAccountInfo.passphraseQuickAccess = previousQuickAccess;
        g_currentAccountInfo.passphraseMark = previousMark;
    }
    return ret;
}

/// @brief Set passphrase mark enable for the current account.
/// @param[in] enable Mark enable.
int32_t SetPassphraseMark(bool enable)
{
    uint8_t previousMark = g_currentAccountInfo.passphraseMark;

    g_currentAccountInfo.passphraseMark = enable ? 1 : 0;
    int32_t ret = SaveCurrentAccountInfo();
    if (ret != SUCCESS_CODE) {
        g_currentAccountInfo.passphraseMark = previousMark;
    }
    return ret;
}

/// @brief Set wallet icon index for the current account.
/// @param[in] iconIndex
int32_t SetWalletIconIndex(uint8_t iconIndex)
{
    g_currentAccountInfo.iconIndex = iconIndex;
    return SaveCurrentAccountInfo();
}

/// @brief Set wallet name for the current account.
/// @param[in] walletName
int32_t SetWalletName(const char *walletName)
{
    memset_s(g_currentAccountInfo.walletName, sizeof(g_currentAccountInfo.walletName), 0, sizeof(g_currentAccountInfo.walletName));
    strcpy_s(g_currentAccountInfo.walletName, WALLET_NAME_MAX_LEN + 1, walletName);
    return SaveCurrentAccountInfo();
}

/// @brief Get password err count for login.
/// @return password err count.
uint8_t GetLoginPasswordErrorCount(void)
{
    return g_publicInfo.loginPasswordErrorCount;
}

/// @brief Get password err count for current account verify.
/// @return password err count.
uint8_t GetCurrentPasswordErrorCount(void)
{
    return g_publicInfo.currentPasswordErrorCount;
}

/// @brief
/// @param
/// @return
uint32_t GetLastLockDeviceTime(void)
{
    return g_publicInfo.lastLockDeviceTime;
}

/// @brief
/// @param timeStamp
void SetLastLockDeviceTime(uint32_t timeStamp)
{
    g_publicInfo.lastLockDeviceTime = timeStamp;
    SE_HmacEncryptWrite((uint8_t *)&g_publicInfo, PAGE_PUBLIC_INFO);
}

/// @brief Get the current account entropy length.
/// @return Entropy length, also represents the seed length when SLIP39 used.
uint32_t GetCurrentAccountEntropyLen(void)
{
    return g_currentAccountInfo.entropyLen;
}

// For BIP39, seed length is fixed 64 bytes (derived via PBKDF2 from mnemonic).
// For SLIP39, the seed is produced by MS flow and we use the current account entropy length.
uint32_t GetCurrentAccountSeedLen(void)
{
    return (GetMnemonicType() == MNEMONIC_TYPE_SLIP39) ? GetCurrentAccountEntropyLen() : SEED_LEN;
}

/// @brief Save g_currentAccountInfo to SE.
/// @return err code.
int32_t SaveCurrentAccountInfo(void)
{
    uint8_t accountIndex, param[32];
    AccountInfo_t *pAccountInfo = (AccountInfo_t *)param;
    int32_t ret;

    accountIndex = GetCurrentAccountIndex();
    ASSERT(accountIndex <= 2);
    memcpy(pAccountInfo, &g_currentAccountInfo, sizeof(AccountInfo_t));
    ret = SE_HmacEncryptWrite(param, accountIndex * PAGE_NUM_PER_ACCOUNT + PAGE_INDEX_PARAM);
    return ret;
}

/// @brief Get a blank account index.
/// @param[out] accountIndex If there is a blank account, it would be set here.
/// @return err code.
int32_t GetBlankAccountIndex(uint8_t *accountIndex)
{
    int32_t ret;
    uint8_t data[32] = {0};

    for (uint8_t i = 0; i < 3; i++) {
        CLEAR_ARRAY(data);
#ifndef COMPILE_SIMULATOR
        ret = SE_HmacEncryptRead(data, i * PAGE_NUM_PER_ACCOUNT + PAGE_INDEX_IV);
#else
        ret = SE_HmacEncryptRead(data, i * PAGE_NUM_PER_ACCOUNT + PAGE_INDEX_ENTROPY_OR_TON_ENTROPY_H32);
#endif
        CHECK_ERRCODE_BREAK("read iv", ret);
        if (CheckEntropy(data, 32) == false) {
            *accountIndex = i;
            break;
        }
        if (i == 2) {
            *accountIndex = 255;
        }
    }
    CLEAR_ARRAY(data);

    return ret;
}

/// @brief Destroy the specified account.
/// @param[in] accountIndex Account index, 0~2.
/// @return err code.
int32_t DestroyAccount(uint8_t accountIndex)
{
    int32_t ret;
    uint8_t data[32] = {0};

    ASSERT(accountIndex <= 2);
    // Mark the account DELETING (external status page, survives the zero-loop below). If power dies mid-erase,
    // the boot check sees DELETING and finishes the deletion. Cleared to UNKNOWN once the data is gone.
    printf("destroy account %d\n", accountIndex);
#ifndef BTC_ONLY
    ClearZcashUFVK();
#endif
    ret = SE_SetAccountStatus(accountIndex, ACCOUNT_STATUS_DELETING);
    if (ret != SUCCESS_CODE) {
        printf("destroy account:set deleting status err,0x%X\n", (unsigned int)ret);
        CLEAR_ARRAY(data);
        return ret;
    }
    printf("destroy account:set account flag in se %d\n", accountIndex);
    for (uint8_t i = 0; i < PAGE_NUM_PER_ACCOUNT; i++) {
        printf("erase index=%d\n", i);
        ret = SE_HmacEncryptWrite(data, accountIndex * PAGE_NUM_PER_ACCOUNT + i);
        CHECK_ERRCODE_BREAK("ds28s60 write", ret);
    }
    // Only declare the deletion complete if the page-erase loop actually finished. If a write failed partway,
    // leave the status at DELETING (do NOT roll to UNKNOWN) so the next boot's AccountsDataCheck finishes the
    // deletion — exactly as it would after a power-loss. Clearing the marker on a write error would lose that
    // resume guarantee and could resurrect a half-erased account via the coarse 2-sentinel boot check.
    if (ret == SUCCESS_CODE) {
        // gen-2: erase this account's SE-side key material, not just the pages zeroed above (gen-1/simulator
        // no-op). Keep DELETING until all per-account cleanup succeeds so boot can resume after power loss.
        ret = SE_EraseAccount(accountIndex);
        if (ret != SUCCESS_CODE) {
            printf("destroy account:erase se account err,0x%X\n", (unsigned int)ret);
        } else {
            ret = DeleteAccountPublicInfo(accountIndex);
            if (ret != SUCCESS_CODE) {
                LogoutCurrentAccount();
                CLEAR_OBJECT(g_currentAccountInfo);
                CLEAR_ARRAY(data);
                return ret;
            }
            ClearAccountPassphrase(accountIndex);
            ret = SetWalletDataHash(accountIndex, data);
            if (ret != SUCCESS_CODE) {
                printf("destroy account:clear wallet data hash err,0x%X\n", (unsigned int)ret);
            } else {
                ret = SE_SetAccountStatus(accountIndex, ACCOUNT_STATUS_UNKNOWN);  // deletion complete -> blank
                if (ret != SUCCESS_CODE) {
                    printf("destroy account:clear deleting status err,0x%X\n", (unsigned int)ret);
                } else {
                    printf("destroy account:clear se done %d\n", accountIndex);
                }
            }
        }
    }
    LogoutCurrentAccount();

    CLEAR_OBJECT(g_currentAccountInfo);
    CLEAR_ARRAY(data);
    if (ret == SUCCESS_CODE) {
        printf("destroy account %d all set\n", accountIndex);
    } else {
        printf("destroy account %d finished with err,0x%X\n", accountIndex, (unsigned int)ret);
    }
    return ret;
}
// wipe device may power lose, check the account status.
// check whether the account data is valid, if not, erase the account data.
int32_t AccountsDataCheck(void)
{
    int32_t ret = SUCCESS_CODE;
    uint8_t data[32], accountIndex, validCount;

    for (accountIndex = 0; accountIndex < 3; accountIndex++) {
        // gen-2 lifecycle status (external page): an account caught mid-create / mid-change-PIN / mid-delete is
        // inconsistent -> erase it. delete -> finishes the deletion; change-PIN -> user restores from seed;
        // create -> drops the partial wallet. A valid CREATED account skips the coarse heuristic below.
        AccountStatus_t status = ACCOUNT_STATUS_UNKNOWN;
        ret = SE_GetAccountStatus(accountIndex, &status);
        CHECK_ERRCODE_BREAK("read account status", ret);
        if (ret == SUCCESS_CODE) {
            if (status == ACCOUNT_STATUS_CREATING || status == ACCOUNT_STATUS_CHANGING_PIN ||
                    status == ACCOUNT_STATUS_DELETING) {
                printf("incomplete op on account %d (status=%d) -> erase\n", accountIndex, status);
                ret = DestroyAccount(accountIndex);
                CHECK_ERRCODE_BREAK("finish interrupted account operation", ret);
                continue;
            }
            if (status == ACCOUNT_STATUS_CREATED) {
                continue;   // explicitly valid
            }
        }
        // status UNKNOWN (legacy / pre-status accounts) -> original coarse 2-sentinel check.
        validCount = 0;
        // for se gen1, check each account start
        ret = SE_HmacEncryptRead(data, accountIndex * PAGE_NUM_PER_ACCOUNT + PAGE_INDEX_IV);
        CHECK_ERRCODE_BREAK("read iv", ret);
        if (CheckEntropy(data, 32)) {
            validCount++;
        }
        // for se gen1, check each account key to check validity
        ret = SE_HmacEncryptRead(data, accountIndex * PAGE_NUM_PER_ACCOUNT + PAGE_INDEX_KEY_PIECE);
        CHECK_ERRCODE_BREAK("read key piece", ret);
        if (CheckEntropy(data, 32)) {
            validCount++;
        }
        // if start disconsistent with keypieces, consider the account data is illegal, erase the account data.
        if (validCount == 1) {
            printf("illegal data:%d\n", accountIndex);
            ret = DestroyAccount(accountIndex);
            CHECK_ERRCODE_BREAK("erase inconsistent account", ret);
        }
    }
    CLEAR_ARRAY(data);
    return ret;
}

#ifndef BTC_ONLY
bool IsZcashSupportedForCurrentMnemonic(void)
{
    MnemonicType type = GetMnemonicType();
    if (type == MNEMONIC_TYPE_BIP39) {
        return true;
    }
#ifdef CYPHERPUNK_VERSION
    if (type == MNEMONIC_TYPE_SLIP39) {
        return GetCurrentAccountEntropyLen() >= 32;
    }
#endif
    return false;
}

bool IsMoneroSupportedForCurrentMnemonic(void)
{
    return GetMnemonicType() == MNEMONIC_TYPE_BIP39;
}

static void SetZcashUFVK(uint8_t accountIndex, const char* ufvk)
{
    ASSERT(accountIndex <= 2);
    g_zcashUFVKcache.accountIndex = accountIndex;
    strcpy_s(g_zcashUFVKcache.ufvkCache, sizeof(g_zcashUFVKcache.ufvkCache), ufvk);
}

static void SetZcashSFP(uint8_t accountIndex, const uint8_t* seedFingerprint)
{
    ASSERT(accountIndex <= 2);
    g_zcashUFVKcache.accountIndex = accountIndex;
    memcpy_s(g_zcashUFVKcache.seedFingerprint, sizeof(g_zcashUFVKcache.seedFingerprint),
             seedFingerprint, ZCASH_SFP_LEN);
    printf("SetZcashSFP\r\n");
}

static void ClearZcashUFVK()
{
    g_zcashUFVKcache.accountIndex = ACCOUNT_INDEX_LOGOUT;
    memset_s(g_zcashUFVKcache.ufvkCache, sizeof(g_zcashUFVKcache.ufvkCache), '\0', sizeof(g_zcashUFVKcache.ufvkCache));
    memset_s(g_zcashUFVKcache.seedFingerprint, sizeof(g_zcashUFVKcache.seedFingerprint),
             0, sizeof(g_zcashUFVKcache.seedFingerprint));
#ifdef CYPHERPUNK_VERSION
    g_zcashTestnetAccountIndex = ACCOUNT_INDEX_LOGOUT;
    memset_s(g_zcashTestnetUFVK, sizeof(g_zcashTestnetUFVK), '\0', sizeof(g_zcashTestnetUFVK));
#endif
#ifdef BONSAI
    memset_s(g_zcashBonsaiKeys, sizeof(g_zcashBonsaiKeys), '\0', sizeof(g_zcashBonsaiKeys));
    memset_s(g_zcashTestnetBonsaiKeys, sizeof(g_zcashTestnetBonsaiKeys), '\0', sizeof(g_zcashTestnetBonsaiKeys));
#endif
}

int32_t GetZcashUFVK(uint8_t accountIndex, char* outUFVK)
{
    ASSERT(accountIndex <= 2);
    if (outUFVK == NULL) {
        return ERR_GENERAL_FAIL;
    }
    if (g_zcashUFVKcache.accountIndex == accountIndex && g_zcashUFVKcache.ufvkCache[0] != '\0') {
        strcpy_s(outUFVK, ZCASH_UFVK_BUFFER_SIZE, g_zcashUFVKcache.ufvkCache);
        return SUCCESS_CODE;
    }
    outUFVK[0] = '\0';
    return ERR_ZCASH_INVALID_ACCOUNT_INDEX;
}

int32_t GetZcashSFP(uint8_t accountIndex, uint8_t* outSFP)
{
    ASSERT(accountIndex <= 2);
    if (outSFP == NULL) {
        return ERR_GENERAL_FAIL;
    }
    if (g_zcashUFVKcache.accountIndex == accountIndex &&
            !CheckAllZero(g_zcashUFVKcache.seedFingerprint, ZCASH_SFP_LEN)) {
        memcpy_s(outSFP, ZCASH_SFP_LEN, g_zcashUFVKcache.seedFingerprint, ZCASH_SFP_LEN);
        return SUCCESS_CODE;
    }
    memset_s(outSFP, ZCASH_SFP_LEN, 0, ZCASH_SFP_LEN);
    return ERR_ZCASH_INVALID_ACCOUNT_INDEX;
}

int32_t SetupZcashSFP(uint8_t accountIndex, const char* password)
{
    ASSERT(accountIndex <= 2);

    ClearZcashUFVK();
    if (!IsZcashSupportedForCurrentMnemonic()) {
        return SUCCESS_CODE;
    }

    uint8_t sfp[ZCASH_SFP_LEN] = {0};
    uint8_t seed[SEED_LEN] = {0};
    int32_t ret = SUCCESS_CODE;
    if (GetCurrentAccountZcashSFP(sfp)) {
        SetZcashSFP(accountIndex, sfp);
    } else {
        int seedLen = GetCurrentAccountSeedLen();
        do {
            ret = GetAccountSeed(accountIndex, seed, password);
            CHECK_ERRCODE_BREAK("load seed for zcash sfp migration", ret);
            ret = RegenerateAndStoreCurrentZcashSFP(accountIndex, seed, seedLen);
            CHECK_ERRCODE_BREAK("persist regenerated zcash sfp", ret);
            if (!GetCurrentAccountZcashSFP(sfp)) {
                ret = ERR_GENERAL_FAIL;
                break;
            }
            SetZcashSFP(accountIndex, sfp);
        } while (0);
    }

    CLEAR_ARRAY(seed);
    CLEAR_ARRAY(sfp);
    return ret;
}

#ifdef BONSAI
/// Whether the current seed can have Bonsai keys. ZIP 333 needs 256 bits of
/// entropy, so a 12-word mnemonic keeps the plain Zodl/Vizor QR.
static bool IsBonsaiSupportedForCurrentMnemonic(void)
{
    return IsZcashSupportedForCurrentMnemonic() && GetCurrentAccountEntropyLen() >= 32;
}

/// Derives the hex of the Bonsai key reply for receivers 0 and 1 of account 0
/// into `outKeys`, which holds ZCASH_BONSAI_KEYS_BUFFER_SIZE bytes.
static int32_t DeriveZcashBonsaiKeys(uint8_t *seed, bool testnet, char *outKeys)
{
    SimpleResponse_c_char *response = derive_zcash_bonsai_connect_keys(
                                          seed, GetCurrentAccountSeedLen(), testnet);
    int32_t ret = SUCCESS_CODE;
    if (response == NULL || response->error_code != 0 || response->data == NULL) {
        ret = response != NULL && response->error_code != 0 ? response->error_code : ERR_GENERAL_FAIL;
    } else {
        ret = strcpy_s(outKeys, ZCASH_BONSAI_KEYS_BUFFER_SIZE, response->data) == 0 ? SUCCESS_CODE : ERR_GENERAL_FAIL;
    }
    if (response != NULL) {
        free_simple_response_c_char(response);
    }
    return ret;
}

/// Decrypts the stored Mainnet Bonsai keys into RAM with the unlock's cache key.
/// Keys that are missing or don't belong to `sfp` stay out, and the next connect
/// derives them again.
static void LoadZcashBonsaiKeys(const uint8_t *cacheKey, const uint8_t *sfp)
{
    const char *blob = GetCurrentAccountZcashBonsaiKeys();
    if (blob == NULL || !IsBonsaiSupportedForCurrentMnemonic()) {
        return;
    }
    SimpleResponse_c_char *response = rust_decrypt_zcash_bonsai_connect_keys(
                                          (char *)blob, (uint8_t *)cacheKey, AES_KEY_LEN, (uint8_t *)sfp);
    if (response != NULL && response->error_code == 0 && response->data != NULL) {
        strcpy_s(g_zcashBonsaiKeys, sizeof(g_zcashBonsaiKeys), response->data);
    } else {
        printf("zcash bonsai keys not loaded\r\n");
    }
    if (response != NULL) {
        free_simple_response_c_char(response);
    }
}

/// Whether the Zodl/Vizor QR for `accountIndex` should ask for the password to
/// derive its Mainnet Bonsai keys.
bool NeedZcashBonsaiKeys(uint8_t accountIndex)
{
    return IsBonsaiSupportedForCurrentMnemonic() &&
           (g_zcashUFVKcache.accountIndex != accountIndex || g_zcashBonsaiKeys[0] == '\0');
}

/// Derives account 0's Mainnet Bonsai keys, stores them encrypted next to the
/// Mainnet UFVK and keeps them in RAM, so later connects need no password.
int32_t SetupZcashBonsaiKeys(uint8_t accountIndex, const char* password)
{
    ASSERT(accountIndex <= 2);
    if (!IsBonsaiSupportedForCurrentMnemonic()) {
        return ERR_ZCASH_INVALID_ACCOUNT_INDEX;
    }
    uint8_t seed[SEED_LEN] = {0};
    char keys[ZCASH_BONSAI_KEYS_BUFFER_SIZE] = {'\0'};
    int32_t ret;
    do {
        ret = GetAccountSeed(accountIndex, seed, password);
        CHECK_ERRCODE_BREAK("load seed for zcash bonsai keys", ret);
        ret = DeriveZcashBonsaiKeys(seed, false, keys);
        CHECK_ERRCODE_BREAK("derive zcash bonsai keys", ret);
        ret = StoreZcashBonsaiKeys(accountIndex, password, keys);
        CHECK_ERRCODE_BREAK("store zcash bonsai keys", ret);
        strcpy_s(g_zcashBonsaiKeys, sizeof(g_zcashBonsaiKeys), keys);
    } while (0);
    CLEAR_ARRAY(seed);
    return ret;
}

/// Copies the hex of the Bonsai key reply for `accountIndex` on Mainnet or
/// Testnet into `outKeys`. Fails when there is none.
int32_t GetZcashBonsaiKeys(uint8_t accountIndex, bool testnet, char *outKeys)
{
    const char *keys = testnet ? g_zcashTestnetBonsaiKeys : g_zcashBonsaiKeys;
    uint8_t keysAccount = testnet ? g_zcashTestnetAccountIndex : g_zcashUFVKcache.accountIndex;
    if (keysAccount != accountIndex || keys[0] == '\0') {
        outKeys[0] = '\0';
        return ERR_ZCASH_INVALID_ACCOUNT_INDEX;
    }
    strcpy_s(outKeys, ZCASH_BONSAI_KEYS_BUFFER_SIZE, keys);
    return SUCCESS_CODE;
}
#endif

#ifdef CYPHERPUNK_VERSION
/// Derives account 0's Testnet UFVK (m/32'/1'/0') from the seed and keeps it in
/// RAM for this unlock session. Nothing is written to flash.
int32_t SetupZcashTestnetUFVK(uint8_t accountIndex, const char* password)
{
    ASSERT(accountIndex <= 2);
    if (!IsZcashSupportedForCurrentMnemonic()) {
        return ERR_ZCASH_INVALID_ACCOUNT_INDEX;
    }

    uint8_t seed[SEED_LEN] = {0};
    SimpleResponse_c_char *response = NULL;
    int32_t ret;
    do {
        ret = GetAccountSeed(accountIndex, seed, password);
        CHECK_ERRCODE_BREAK("load seed for zcash testnet ufvk", ret);
        response = derive_zcash_testnet_ufvk(seed, GetCurrentAccountSeedLen(), "m/32'/1'/0'");
        if (response == NULL || response->error_code != 0 || response->data == NULL) {
            ret = response != NULL && response->error_code != 0 ? response->error_code : ERR_GENERAL_FAIL;
            break;
        }
#ifdef BONSAI
        if (IsBonsaiSupportedForCurrentMnemonic()) {
            ret = DeriveZcashBonsaiKeys(seed, true, g_zcashTestnetBonsaiKeys);
            CHECK_ERRCODE_BREAK("derive zcash testnet bonsai keys", ret);
        }
#endif
        strcpy_s(g_zcashTestnetUFVK, sizeof(g_zcashTestnetUFVK), response->data);
        g_zcashTestnetAccountIndex = accountIndex;
    } while (0);

    if (response != NULL) {
        if (response->data != NULL) {
            memset_s(response->data, strlen(response->data), 0, strlen(response->data));
        }
        free_simple_response_c_char(response);
    }
    CLEAR_ARRAY(seed);
    return ret;
}

/// Copies the Testnet UFVK set up by SetupZcashTestnetUFVK. Fails when Testnet
/// is off for `accountIndex`.
int32_t GetZcashTestnetUFVK(uint8_t accountIndex, char* outUFVK)
{
    ASSERT(accountIndex <= 2);
    if (outUFVK == NULL) {
        return ERR_GENERAL_FAIL;
    }
    if (g_zcashTestnetAccountIndex == accountIndex && g_zcashTestnetUFVK[0] != '\0') {
        strcpy_s(outUFVK, ZCASH_UFVK_BUFFER_SIZE, g_zcashTestnetUFVK);
        return SUCCESS_CODE;
    }
    outUFVK[0] = '\0';
    return ERR_ZCASH_INVALID_ACCOUNT_INDEX;
}

int32_t SetupZcashCache(uint8_t accountIndex, const char* password,
                        const uint8_t *prederivedCacheKey)
{
    ASSERT(accountIndex <= 2);

    ClearZcashUFVK();
    if (!IsZcashSupportedForCurrentMnemonic()) {
        return SUCCESS_CODE;
    }

    char *zcashEncrypted = GetCurrentAccountPublicKey(ZCASH_UFVK_ENCRYPTED_0);
    if (zcashEncrypted == NULL) {
        return ERR_GENERAL_FAIL;
    }

    int32_t ret = ERR_GENERAL_FAIL;
    uint8_t cacheKey[AES_KEY_LEN] = {0};
    uint8_t seed[SEED_LEN] = {0};
    uint8_t sfp[ZCASH_SFP_LEN] = {0};
    char ufvk[ZCASH_UFVK_BUFFER_SIZE] = {'\0'};
    SimpleResponse_c_char *response = NULL;

    do {
        if (prederivedCacheKey != NULL) {
            memcpy_s(cacheKey, sizeof(cacheKey), prederivedCacheKey, AES_KEY_LEN);
            ret = SUCCESS_CODE;
        } else {
            ret = VerifyAccountPasswordAndDeriveZcashCacheKey(
                      accountIndex, password, cacheKey);
            CHECK_ERRCODE_BREAK("derive zcash cache key", ret);
        }

        if (strncmp(zcashEncrypted, "z3", 2) == 0) {
            response = rust_decrypt_ufvk_blob_v3(zcashEncrypted, cacheKey, sizeof(cacheKey));
            if (response == NULL) {
                printf("zcash z3 ufvk decrypt failed.\r\n");
                ret = ERR_GENERAL_FAIL;
                break;
            }
            if (response->error_code != 0) {
                ret = response->error_code;
                printf("zcash z3 ufvk decrypt failed: %s\r\n",
                       response->error_message == NULL ? "unknown" : response->error_message);
                break;
            }
            strcpy_s(ufvk, sizeof(ufvk), response->data);
            memset_s(response->data, strlen(response->data), 0, strlen(response->data));
            free_simple_response_c_char(response);
            response = NULL;

            if (!GetCurrentAccountZcashSFP(sfp)) {
                int seedLen = GetCurrentAccountSeedLen();
                ret = GetAccountSeed(accountIndex, seed, password);
                CHECK_ERRCODE_BREAK("load seed for zcash sfp migration", ret);
                ret = RegenerateAndStoreCurrentZcashSFP(accountIndex, seed, seedLen);
                CLEAR_ARRAY(seed);
                CHECK_ERRCODE_BREAK("persist regenerated zcash sfp", ret);
                if (!GetCurrentAccountZcashSFP(sfp)) {
                    ret = ERR_GENERAL_FAIL;
                    break;
                }
            }
        } else {
            if (GetIsTempAccount()) {
                ret = ERR_GENERAL_FAIL;
                break;
            }
            int seedLen = GetCurrentAccountSeedLen();
            ret = GetAccountSeed(accountIndex, seed, password);
            CHECK_ERRCODE_BREAK("load seed for zcash z3 migration", ret);
            ret = MigrateLegacyZcashPublicInfoToV3(
                      accountIndex, seed, seedLen, cacheKey, ufvk, sizeof(ufvk));
            CLEAR_ARRAY(seed);
            CHECK_ERRCODE_BREAK("migrate zcash public info to z3", ret);
            if (!GetCurrentAccountZcashSFP(sfp)) {
                ret = ERR_GENERAL_FAIL;
                break;
            }
        }

#ifdef BONSAI
        LoadZcashBonsaiKeys(cacheKey, sfp);
#endif
        SetZcashUFVK(accountIndex, ufvk);
        SetZcashSFP(accountIndex, sfp);
        ret = SUCCESS_CODE;
    } while (0);

    if (response != NULL) {
        free_simple_response_c_char(response);
    }
    CLEAR_ARRAY(cacheKey);
    CLEAR_ARRAY(seed);
    CLEAR_ARRAY(sfp);
    CLEAR_ARRAY(ufvk);
    if (ret != SUCCESS_CODE) {
        ClearZcashUFVK();
    }

    return ret;
}
#endif
#endif
