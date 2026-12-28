#ifndef _ACCOUNT_MANAGER_H_
#define _ACCOUNT_MANAGER_H_

#include "stdint.h"
#include "stdbool.h"
#include "stdlib.h"
#include "stdio.h"

#define WALLET_NAME_MAX_LEN                 16
#define ZCASH_UFVK_MAX_LEN                  384
#define ZCASH_UFVK_BUFFER_SIZE              (ZCASH_UFVK_MAX_LEN + 1)
#define ZCASH_SFP_LEN                       32

typedef enum {
    PASSCODE_TYPE_PIN,
    PASSCODE_TYPE_PASSWORD,
} PasscodeType;

typedef enum {
    MNEMONIC_TYPE_BIP39,
    MNEMONIC_TYPE_SLIP39,
    MNEMONIC_TYPE_TON,
} MnemonicType;

// // define the error code by module
// typedef enum {
//     ERR_KEYSTORE_608B_GENPUBERROR = 0x0100,
// } Keystone_ERROR_CODE;

// IMPORTANT!
// DO NOT CHANGE ORDER OF THE MEMBERS IN THE STRUCTURE
typedef struct {
    uint8_t entropyLen;
    PasscodeType passcodeType       : 1;
    uint8_t isSlip39                : 1;    //true if slip39 wallet.
    uint8_t passphraseQuickAccess   : 1;
    uint8_t passphraseMark          : 1;    //true if Passphrase set, non-volatile storage.
    uint8_t isTon                   : 1;    //true if TON wallet.
    //still remain 3 bits for flags.
    //uint8_t flag1                  : 1;
    //uint8_t flag2                  : 1;
    //uint8_t flag3                  : 1;
    uint8_t slip39Id[2];                    //slip39 Idrandom identifier.
    uint8_t mfp[4];
    uint8_t slip39IeEb[1];                  //slip39 Iteration exponent together with Extendabla backup flag.
    uint8_t reserved2[5];                   //byte 9~13 reserved.
    uint8_t iconIndex;
    char walletName[WALLET_NAME_MAX_LEN + 1];
} AccountInfo_t;

/// Number of networks a Zcash account holds a key for, and the bound on the cache and
/// slot arrays indexed by `NetworkType`.
///
/// Only the cypherpunk build can select a network, so only it pays for the second key.
/// The multi-coins build is mainnet-only — `GetNetworkType` there always answers
/// `MainNet` — and it has the least RAM to spare of any variant.
#ifdef CYPHERPUNK_VERSION
#define ZCASH_NETWORK_COUNT                 (2)
#else
#define ZCASH_NETWORK_COUNT                 (1)
#endif

typedef struct {
    uint8_t accountIndex;
    /// Indexed by `NetworkType`. Both are decrypted at login, so selecting a network
    /// afterwards is a choice between keys already in hand rather than a derivation
    /// needing the seed — the same reason Bitcoin keeps its testnet xpubs alongside its
    /// mainnet ones.
    char ufvkCache[ZCASH_NETWORK_COUNT][ZCASH_UFVK_BUFFER_SIZE];
    /// ZIP 32 seed fingerprint, which is a hash of the seed and so the same on both
    /// networks.
    uint8_t seedFingerprint[ZCASH_SFP_LEN];
} ZcashUFVKCache_t;

int32_t AccountManagerInit(void);
bool AccountManagerIsNeedReset(void);

PasscodeType GetPasscodeType(void);
MnemonicType GetMnemonicType(void);
void SetPasscodeType(PasscodeType type);
void SetMnemonicType(MnemonicType type);

int32_t CreateNewAccount(uint8_t accountIndex, const uint8_t *entropy, uint8_t entropyLen, const char *password, bool *cleanupRequired);
int32_t CreateNewSlip39Account(uint8_t accountIndex, const uint8_t *ems, const uint8_t *entropy, uint8_t entropyLen, const char *password, uint16_t id, bool eb, uint8_t ie, bool *cleanupRequired);
int32_t VerifyCurrentAccountPassword(const char *password);
int32_t RecordCurrentPasswordError(uint8_t maxCount, uint8_t *errorCount);
int32_t VerifyOwnershipPasswordTryAll(uint8_t *accountIndex, const char *password, uint8_t maxCount);
int32_t VerifyPasswordAndLogin(uint8_t *accountIndex, const char *password);
void LogoutCurrentAccount(void);
uint8_t GetCurrentAccountIndex(void);
uint8_t GetLastAccountIndex(void);
void SetCurrentAccountIndex(void);
int32_t GetExistAccountNum(uint8_t *accountNum);
int32_t GetBlankAccountIndex(uint8_t *accountIndex);
int32_t DestroyAccount(uint8_t accountIndex);
int32_t SaveCurrentAccountInfo(void);
void SetCurrentAccountMfp(uint8_t* mfp);
void SetCurrentAccountEntropyLen(uint8_t entropyLen);
int32_t SetPassphraseQuickAccess(bool exist);
bool GetPassphraseQuickAccess(void);
bool GetPassphraseMark(void);
uint8_t GetWalletIconIndex(void);
char *GetWalletName(void);
int32_t SetPassphraseMark(bool enable);
int32_t SetWalletDesc(const char *walletName, uint8_t iconIndex);
int32_t SetWalletIconIndex(uint8_t iconIndex);
int32_t SetWalletName(const char *walletName);
uint8_t GetLoginPasswordErrorCount(void);
uint8_t GetCurrentPasswordErrorCount(void);
uint32_t GetLastLockDeviceTime(void);
void SetLastLockDeviceTime(uint32_t timeStamp);
uint32_t GetCurrentAccountEntropyLen(void);
uint32_t GetCurrentAccountSeedLen(void);
bool IsPinHashWiped(void);
int32_t SetPinHashWiped(bool wiped);

uint8_t *GetCurrentAccountMfp(void);
int32_t GetAccountInfo(uint8_t accountIndex, AccountInfo_t *pInfo);
int32_t ErasePublicInfo(void);
int32_t ClearCurrentPasswordErrorCount(void);

uint16_t GetSlip39Id(void);
uint8_t GetSlip39Ie(void);
uint8_t GetSlip39Eb(void);

int32_t AccountsDataCheck(void);

#ifndef BTC_ONLY
bool IsZcashSupportedForCurrentMnemonic(void);
bool IsMoneroSupportedForCurrentMnemonic(void);
int32_t GetZcashUFVK(uint8_t accountIndex, char* outUFVK);
int32_t GetZcashSFP(uint8_t accountIndex, uint8_t* outSFP);
int32_t SetupZcashSFP(uint8_t accountIndex, const char* password);
#ifdef CYPHERPUNK_VERSION
int32_t SetupZcashCache(uint8_t accountIndex, const char* password,
                        const uint8_t *prederivedCacheKey);
#endif
#endif
#endif
