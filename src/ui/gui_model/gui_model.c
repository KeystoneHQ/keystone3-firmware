#include "gui_model.h"

#include "account_manager.h"
#include "account_public_info.h"
#include "assert.h"
#include "background_task.h"
#include "bip39.h"
#include "bip39_english.h"
#include "device_setting.h"
#include "fetch_sensitive_data_task.h"
#include "gui_animating_qrcode.h"
#include "gui_api.h"
#include "gui_chain.h"
#include "gui_setting_widgets.h"
#include "gui_setup_widgets.h"
#include "gui_views.h"
#include "keystore.h"
#include "motor_manager.h"
#include "presetting.h"
#include "screen_manager.h"
#include "se_manager.h"
#include "secret_cache.h"
#include "slip39.h"
#include "stdlib.h"
#include "ui_display_task.h"
#include "user_delay.h"
#include "user_memory.h"
#include "user_utils.h"
#include "version.h"

#include <string.h>
#ifndef COMPILE_SIMULATOR
#include "boot_update.h"
#include "fingerprint_process.h"
#include "general_msg.h"
#include "safe_mem_lib.h"
#include "sha256.h"
#include "usb_task.h"
#include "user_fatfs.h"
#include "user_msg.h"
#else
#include "lvgl.h"
#include "simulator_model.h"
#endif

#define SECTOR_SIZE                    4096
#define APP_ADDR                       (0x1001000 + 0x80000)
#define APP_CHECK_START_ADDR           (0x1400000)
#define APP_END_ADDR                   (0x2000000)
#define SD_CARD_OTA_FILE_PATH          "0:/keystone3.bin"
#define INTERNAL_STORAGE_OTA_FILE_PATH "1:/keystone3.bin"

static volatile bool g_walletOperationAborted = false;

static void ModelFinishAbort(int32_t error, uint8_t target, bool cleanupRequired, bool passcodeFailure);

#ifdef COMPILE_SIMULATOR
static int32_t g_deferredAbortError;
static uint8_t g_deferredAbortTarget;
static bool g_deferredAbortCleanupRequired;

static void DeferredAbortTimerCb(lv_timer_t *timer)
{
    (void)timer;
    ModelFinishAbort(g_deferredAbortError, g_deferredAbortTarget, g_deferredAbortCleanupRequired, true);
}

static void ScheduleDeferredAbort(int32_t error, uint8_t target, bool cleanupRequired)
{
    g_deferredAbortError = error;
    g_deferredAbortTarget = target;
    g_deferredAbortCleanupRequired = cleanupRequired;
    lv_timer_t *timer = lv_timer_create(DeferredAbortTimerCb, 10000, NULL);
    if (timer == NULL) {
        ModelFinishAbort(error, target, cleanupRequired, true);
        return;
    }
    lv_timer_set_repeat_count(timer, 1);
}
#endif

static void ModelFinishAbort(int32_t error, uint8_t target, bool cleanupRequired, bool passcodeFailure)
{
    if (cleanupRequired && target < 3) {
        int32_t cleanup = DestroyAccount(target);
        if (cleanup != SUCCESS_CODE) {
            printf("wallet cleanup failed: account=%u error=%ld original=%ld\n", target, (long)cleanup, (long)error);
        }
    }
    LogoutCurrentAccount();
    if (passcodeFailure) {
        SystemReboot();
        return;
    }
#ifndef COMPILE_SIMULATOR
    WDT_ReloadCounter();
    osDelay(1000);
#endif
    SystemReboot();
}

static int32_t ModelAbortWalletWithNotice(int32_t error, uint8_t target, bool cleanupRequired, bool passcodeFailure)
{
    if (g_walletOperationAborted) {
        return error;
    }
    g_walletOperationAborted = true;
    SetPageLockScreen(false);
    GuiApiEmitSignal(passcodeFailure ? SIG_WALLET_PASSCODE_ABORTED : SIG_WALLET_OPERATION_ABORTED, &error, sizeof(error));
    CloseUsb();
    SE_DisarmProvisionRecovery();
    ClearSecretCache();
    if (passcodeFailure) {
#ifdef COMPILE_SIMULATOR
        ScheduleDeferredAbort(error, target, cleanupRequired);
        return error;
#else
        for (uint8_t i = 0; i < 10; i++) {
            WDT_ReloadCounter();
            osDelay(1000);
        }
#endif
    }
    ModelFinishAbort(error, target, cleanupRequired, passcodeFailure);
    return error;
}

static int32_t ModelAbortWallet(int32_t error, uint8_t target, bool cleanupRequired)
{
    return ModelAbortWalletWithNotice(error, target, cleanupRequired, false);
}

static int32_t ModelWalletInputError(int32_t error)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    GuiApiEmitSignal(SIG_CREAT_SINGLE_PHRASE_WRITE_SE_FAIL, &error, sizeof(error));
    return error;
}

static bool ModelIsSlip39InputError(int32_t error)
{
    return error <= SLIP39_NOT_ENOUGH_MNEMONIC_WORDS && error >= SLIP39_NOT_BELONG_THIS_WALLET &&
           error != SLIP39_INSUFFICIENT_SPACE && error != SLIP39_INVALID_SHARD_BUFFER;
}

static int32_t ModelSaveWalletDesc(const void *inData, uint32_t inDataLen);
static int32_t ModelDelWallet(const void *inData, uint32_t inDataLen);
static int32_t ModelDelAllWallet(const void *inData, uint32_t inDataLen);
static int32_t ModelWritePassphrase(const void *inData, uint32_t inDataLen);
static int32_t ModelChangeAccountPass(const void *inData, uint32_t inDataLen);
static int32_t ModelVerifyAccountPass(const void *inData, uint32_t inDataLen);
static int32_t ModelGenerateEntropy(const void *inData, uint32_t inDataLen);
static int32_t ModelGenerateEntropyWithDiceRolls(const void *inData, uint32_t inDataLen);
static int32_t ModelBip39CalWriteEntropyAndSeed(const void *inData, uint32_t inDataLen);
static int32_t ModelWriteEntropyAndSeed(const void *inData, uint32_t inDataLen);
static int32_t ModelBip39VerifyMnemonic(const void *inData, uint32_t inDataLen);
static int32_t ModelGenerateSlip39Entropy(const void *inData, uint32_t inDataLen);
static int32_t ModelGenerateSlip39EntropyWithDiceRolls(const void *inData, uint32_t inDataLen);
static int32_t ModelSlip39CalWriteEntropyAndSeed(const void *inData, uint32_t inDataLen);
static int32_t ModeGetAccount(const void *inData, uint32_t inDataLen);
static int32_t ModeGetWalletDesc(const void *inData, uint32_t inDataLen);
static int32_t ModeControlQrDecode(const void *inData, uint32_t inDataLen);
static int32_t ModelSlip39WriteEntropy(const void *inData, uint32_t inDataLen);
static int32_t ModelComparePubkey(MnemonicType mnemonicType, uint8_t *ems, uint8_t emsLen, uint16_t id, bool eb, uint8_t ie, uint8_t *index);
static int32_t ModelBip39ForgetPass(const void *inData, uint32_t inDataLen);
static int32_t ModelSlip39ForgetPass(const void *inData, uint32_t inDataLen);
static int32_t ModelCalculateWebAuthCode(const void *inData, uint32_t inDataLen);
static int32_t ModelCheckWebAuthKey(const void *inData, uint32_t inDataLen);
static int32_t ModelWriteLastLockDeviceTime(const void *inData, uint32_t inDataLen);
static int32_t ModelCopySdCardOta(const void *inData, uint32_t inDataLen);
static int32_t ModelURGenerateQRCode(const void *indata, uint32_t inDataLen, BackgroundAsyncRunnable_t getUR);
static int32_t ModelCalculateCheckSum(const void *indata, uint32_t inDataLen);
static int32_t ModelCalculateBinSha256(const void *indata, uint32_t inDataLen);
static int32_t ModelURUpdate(const void *inData, uint32_t inDataLen);
static int32_t ModelURClear(const void *inData, uint32_t inDataLen);
static int32_t ModelCheckTransaction(const void *inData, uint32_t inDataLen);
static int32_t ModelTransactionCheckResultClear(const void *inData, uint32_t inDataLen);
static int32_t ModelParseTransaction(const void *indata, uint32_t inDataLen, BackgroundAsyncRunnable_t parseTransactionFunc);
static int32_t ModelFormatMicroSd(const void *indata, uint32_t inDataLen);
static int32_t ModelParseTransactionRawData(const void *inData, uint32_t inDataLen);
static int32_t ModelTransactionParseRawDataDelay(const void *inData, uint32_t inDataLen);
static int32_t ModelUpdateBoot(const void *inData, uint32_t inDataLen);

static PasswordVerifyResult_t g_passwordVerifyResult;
static bool g_stopCalChecksum = false;
// Forget-pass: the account index the entered mnemonic matches (the wallet being reset), captured at the
// mnemonic-verify step (ModelBip39/Slip39ForgetPass). Read at prove-ownership to refuse a proof made with THAT
// wallet's own password — ownership must be proven via a DIFFERENT wallet. 0xFF = unset (re-set on every
// mnemonic verify before prove).
static uint8_t g_forgetResetIndex = 0xFF;

void GuiModelResetForgetAuthorization(void)
{
    g_forgetResetIndex = 0xFF;
    AbandonProvisionRecovery();
}

static int32_t ModelSaveMnemonicWallet(bool slip39, bool forget, const uint8_t *entropy, const uint8_t *ems, uint8_t len, uint16_t id, bool eb, uint8_t ie)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    uint8_t target = 0xFF, loggedIn = 0xFF;
    bool cleanupRequired = false, retryable = false;
    bool setupCheckpointed = false;
    AccountInfo_t previous = {0};
    int32_t ret = CHECK_BATTERY_LOW_POWER();
    if (ret != SUCCESS_CODE) {
        return ret == ERR_KEYSTORE_SAVE_LOW_POWER ? ModelWalletInputError(ret) : ModelAbortWallet(ret, target, false);
    }
    do {
        ret = ModelComparePubkey(slip39 ? MNEMONIC_TYPE_SLIP39 : MNEMONIC_TYPE_BIP39,
                                 (uint8_t *)ems,
                                 len,
                                 id,
                                 eb,
                                 ie,
                                 forget ? &target : NULL);
        if (forget) {
            if (ret != ERR_KEYSTORE_MNEMONIC_REPEAT) {
                retryable = ret == SUCCESS_CODE;
                if (retryable) {
                    ret = ERR_KEYSTORE_MNEMONIC_NOT_MATCH_WALLET;
                }
                break;
            }
            if (target >= 3 || target != g_forgetResetIndex) {
                ret = ERR_GENERAL_FAIL;
                break;
            }
            ret = GetAccountInfo(target, &previous);
            CHECK_ERRCODE_BREAK("read reset account", ret);
        } else {
            if (ret != SUCCESS_CODE) {
                retryable = ret == ERR_KEYSTORE_MNEMONIC_REPEAT;
                break;
            }
            ret = GetBlankAccountIndex(&target);
            CHECK_ERRCODE_BREAK("get blank account", ret);
            if (target >= 3) {
                ret = ERR_GENERAL_FAIL;
                break;
            }
        }
        const char *password = SecretCacheGetNewPassword();
        if (password == NULL || strnlen_s(password, PASSWORD_MAX_LEN) < 6) {
            ret = ERR_GENERAL_FAIL;
            break;
        }
        ret = CheckPasswordExisted(password, forget ? target : 0xFF);
        if (ret != SUCCESS_CODE) {
            retryable = ret == ERR_KEYSTORE_REPEAT_PASSWORD;
            break;
        }
        uint8_t accountCount = 0;
        ret = GetExistAccountNum(&accountCount);
        CHECK_ERRCODE_BREAK("count accounts before write", ret);
        if (!forget && accountCount == 0) {
            ret = SaveSetupCheckpoint(SETUP_PHASE_WALLET_WRITE_PENDING);
            CHECK_ERRCODE_BREAK("save setup recovery checkpoint", ret);
            setupCheckpointed = true;
        }
        ret = slip39 ? CreateNewSlip39Account(target, ems, entropy, len, password, id, eb, ie, &cleanupRequired) :
              CreateNewAccount(target, entropy, len, password, &cleanupRequired);
        CHECK_ERRCODE_BREAK("create account", ret);
        ClearAccountPassphrase(target);
        const char *passphrase = SecretCacheGetPassphrase();
        if (strnlen_s(passphrase, PASSPHRASE_MAX_LEN) > 0) {
            ret = SetSetupPassphrase(target, passphrase, password);
            CHECK_ERRCODE_BREAK("setup passphrase", ret);
            ret = SetPassphraseQuickAccess(GuiPassphraseQuickAccess());
            CHECK_ERRCODE_BREAK("save passphrase preference", ret);
        }
        ret = VerifyPasswordAndLogin(&loggedIn, password);
        CHECK_ERRCODE_BREAK("verify created account", ret);
        if (loggedIn != target) {
            ret = ERR_GENERAL_FAIL;
            break;
        }
        if (forget) {
            ret = SetWalletDesc(previous.walletName, previous.iconIndex);
            CHECK_ERRCODE_BREAK("restore wallet description", ret);
        }
        UpdateFingerSignFlag(target, false);
        ret = SE_SetAccountStatus(target, ACCOUNT_STATUS_CREATED);
        CHECK_ERRCODE_BREAK("commit wallet", ret);
        if (setupCheckpointed) {
            ret = SaveSetupCheckpoint(SETUP_PHASE_DONE);
            CHECK_ERRCODE_BREAK("commit setup checkpoint", ret);
        }
        if (forget) {
            LogoutCurrentAccount();
            CloseUsb();
        }
    } while (0);
    CLEAR_OBJECT(previous);
    if (ret == SUCCESS_CODE) {
        g_forgetResetIndex = 0xFF;
        SE_DisarmProvisionRecovery();
        ClearSecretCache();
        GuiApiEmitSignal(SIG_CREAT_SINGLE_PHRASE_WRITE_SE_SUCCESS, &ret, sizeof(ret));
    } else if (retryable && !cleanupRequired) {
        ModelWalletInputError(ret);
    } else {
        g_forgetResetIndex = 0xFF;
        ModelAbortWallet(ret, target, cleanupRequired);
    }
    return ret;
}

#ifdef COMPILE_SIMULATOR
// On the real device, AsyncExecute posts to a FreeRTOS background task
// (FIFO). On the simulator we approximate this with a FIFO queue drained
// by a 1ms lv_timer — model functions run on the next main-loop tick,
// after the current event chain unwinds. Using lv_async_call directly
// doesn't work because lv_timer_create inserts at the list head (LIFO).
// inData is deep-copied because callers often pass stack buffers.

typedef enum {
    ASYNC_KIND_FUNC,
    ASYNC_KIND_FUNC_WITH_RUNNABLE,
} AsyncKind_t;

typedef struct AsyncQueueNode {
    AsyncKind_t kind;

    union {
        BackgroundAsyncFunc_t func;
        BackgroundAsyncFuncWithRunnable_t funcWithRunnable;
    } u;

    BackgroundAsyncRunnable_t runnable;
    uint32_t dataLen;
    struct AsyncQueueNode *next;
    uint8_t data[];
} AsyncQueueNode_t;

static AsyncQueueNode_t *g_asyncQueueHead = NULL;
static AsyncQueueNode_t *g_asyncQueueTail = NULL;
static lv_timer_t *g_asyncDrainTimer = NULL;

static void AsyncDrainTimerCb(lv_timer_t *timer)
{
    (void)timer;
    // Snapshot the head so that any new enqueues from inside the callbacks
    // (e.g. a model function that schedules another AsyncExecute) go at the
    // tail and run on the next drain, not inside this one. This keeps each
    // drain iteration bounded and mirrors the real device's "process the
    // current batch, let signals unwind, handle next batch" semantics.
    AsyncQueueNode_t *current = g_asyncQueueHead;
    g_asyncQueueHead = NULL;
    g_asyncQueueTail = NULL;
    while (current != NULL) {
        AsyncQueueNode_t *node = current;
        current = current->next;
        const void *data = node->dataLen > 0 ? node->data : NULL;
        if (node->kind == ASYNC_KIND_FUNC) {
            node->u.func(data, node->dataLen);
        } else {
            node->u.funcWithRunnable(data, node->dataLen, node->runnable);
        }
        free(node);
    }
}

static void EnsureAsyncDrainTimer(void)
{
    if (g_asyncDrainTimer == NULL) {
        // Period 1ms: effectively "run every lv_timer_handler iteration".
        g_asyncDrainTimer = lv_timer_create(AsyncDrainTimerCb, 1, NULL);
    }
}

static void EnqueueAsync(AsyncQueueNode_t *node)
{
    node->next = NULL;
    if (g_asyncQueueTail != NULL) {
        g_asyncQueueTail->next = node;
    } else {
        g_asyncQueueHead = node;
    }
    g_asyncQueueTail = node;
    EnsureAsyncDrainTimer();
}

int32_t AsyncExecute(BackgroundAsyncFunc_t func, const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted || func == NULL || (inDataLen > 0 && inData == NULL) ||
            inDataLen > SIZE_MAX - sizeof(AsyncQueueNode_t))
        return ERR_GENERAL_FAIL;
    AsyncQueueNode_t *node = malloc(sizeof(*node) + inDataLen);
    if (node == NULL) {
        return ERR_GENERAL_FAIL;
    }
    node->kind = ASYNC_KIND_FUNC;
    node->u.func = func;
    node->runnable = NULL;
    node->dataLen = inDataLen;
    if (inData != NULL && inDataLen > 0) {
        memcpy(node->data, inData, inDataLen);
    }
    EnqueueAsync(node);
    return SUCCESS_CODE;
}

int32_t AsyncExecuteRunnable(BackgroundAsyncFuncWithRunnable_t func, const void *inData, uint32_t inDataLen, BackgroundAsyncRunnable_t runnable)
{
    if (g_walletOperationAborted || func == NULL || runnable == NULL || (inDataLen > 0 && inData == NULL) ||
            inDataLen > SIZE_MAX - sizeof(AsyncQueueNode_t))
        return ERR_GENERAL_FAIL;
    AsyncQueueNode_t *node = malloc(sizeof(*node) + inDataLen);
    if (node == NULL) {
        return ERR_GENERAL_FAIL;
    }
    node->kind = ASYNC_KIND_FUNC_WITH_RUNNABLE;
    node->u.funcWithRunnable = func;
    node->runnable = runnable;
    node->dataLen = inDataLen;
    if (inData != NULL && inDataLen > 0) {
        memcpy(node->data, inData, inDataLen);
    }
    EnqueueAsync(node);
    return SUCCESS_CODE;
}
#endif

void GuiModelWriteSe(void)
{
    GuiCreateCircleAroundAnimation(lv_scr_act(), -40);
    AsyncExecute(ModelWriteEntropyAndSeed, NULL, 0);
}

void GuiModelParseTransactionRawData(void)
{
    AsyncExecute(ModelParseTransactionRawData, NULL, 0);
}

void GuiModelTransactionParseRawDataDelay(void)
{
    AsyncExecute(ModelTransactionParseRawDataDelay, NULL, 0);
}

void GuiModelBip39CalWriteSe(Bip39Data_t bip39)
{
    AsyncExecute(ModelBip39CalWriteEntropyAndSeed, &bip39, sizeof(bip39));
}

void GuiModelBip39RecoveryCheck(uint8_t wordsCnt)
{
    AsyncExecute(ModelBip39VerifyMnemonic, &wordsCnt, sizeof(wordsCnt));
}

void GuiModelBip39ForgetPassword(uint8_t wordsCnt)
{
    AsyncExecute(ModelBip39ForgetPass, &wordsCnt, sizeof(wordsCnt));
}

void GuiModelSlip39WriteSe(uint8_t wordsCnt)
{
    GuiCreateCircleAroundAnimation(lv_scr_act(), -40);
    AsyncExecute(ModelSlip39WriteEntropy, &wordsCnt, sizeof(wordsCnt));
}

void GuiModelSlip39CalWriteSe(Slip39Data_t slip39)
{
    AsyncExecute(ModelSlip39CalWriteEntropyAndSeed, &slip39, sizeof(slip39));
}

void GuiModelCalculateCheckSum(void)
{
    SetPageLockScreen(false);
    AsyncExecute(ModelCalculateCheckSum, NULL, 0);
}

void GuiModelCalculateBinSha256(void)
{
    SetPageLockScreen(false);
    AsyncExecute(ModelCalculateBinSha256, NULL, 0);
}

void GuiModelFormatMicroSd(void)
{
    SetPageLockScreen(false);
    AsyncExecute(ModelFormatMicroSd, NULL, 0);
}

void GuiModelStopCalculateCheckSum(void)
{
    SetPageLockScreen(true);
    g_stopCalChecksum = true;
}

void GuiModelCalculateWebAuthCode(void *webAuthData)
{
    AsyncExecuteWithPtr(ModelCalculateWebAuthCode, webAuthData);
}

void GuiModelCheckWebAuthKey(void)
{
    AsyncExecute(ModelCheckWebAuthKey, NULL, 0);
}

void GuiModelSlip39ForgetPassword(Slip39Data_t slip39)
{
    AsyncExecute(ModelSlip39ForgetPass, &slip39, sizeof(slip39));
}

void GuiModelSettingSaveWalletDesc(WalletDesc_t *wallet)
{
    AsyncExecute(ModelSaveWalletDesc, wallet, sizeof(*wallet));
}

void GuiModelSettingDelWalletDesc(void)
{
    AsyncExecute(ModelDelWallet, NULL, 0);
}

void GuiModelLockedDeviceDelAllWalletDesc(void)
{
    AsyncExecute(ModelDelAllWallet, NULL, 0);
}

void GuiModelSettingWritePassphrase(void)
{
    AsyncExecute(ModelWritePassphrase, NULL, 0);
}

void GuiModelChangeAccountPassWord(void)
{
    AsyncExecute(ModelChangeAccountPass, NULL, 0);
}

void GuiModelVerifyAccountPassWord(uint16_t *param)
{
    AsyncExecute(ModelVerifyAccountPass, param, sizeof(*param));
}

void GuiModelBip39UpdateMnemonic(uint8_t wordCnt)
{
    uint32_t mnemonicNum = wordCnt;
    AsyncExecute(ModelGenerateEntropy, &mnemonicNum, sizeof(mnemonicNum));
}

void GuiModelBip39UpdateMnemonicWithDiceRolls(uint8_t wordCnt)
{
    uint32_t mnemonicNum = wordCnt;
    AsyncExecute(ModelGenerateEntropyWithDiceRolls, &mnemonicNum, sizeof(mnemonicNum));
}

void GuiModelSlip39UpdateMnemonic(Slip39Data_t slip39)
{
    GuiCreateCircleAroundAnimation(lv_scr_act(), -40);
    AsyncExecute(ModelGenerateSlip39Entropy, &slip39, sizeof(slip39));
}

void GuiModelSlip39UpdateMnemonicWithDiceRolls(Slip39Data_t slip39)
{
    GuiCreateCircleAroundAnimation(lv_scr_act(), -40);
    AsyncExecute(ModelGenerateSlip39EntropyWithDiceRolls, &slip39, sizeof(slip39));
}

void GuiModeGetAccount(void)
{
    AsyncExecute(ModeGetAccount, NULL, 0);
}

void GuiModeGetWalletDesc(void)
{
    AsyncExecute(ModeGetWalletDesc, NULL, 0);
}

void GuiModeControlQrDecode(bool en)
{
    AsyncExecute(ModeControlQrDecode, &en, sizeof(en));
}

void GuiModelWriteLastLockDeviceTime(uint32_t time)
{
    AsyncExecute(ModelWriteLastLockDeviceTime, &time, sizeof(time));
}

void GuiModelCopySdCardOta(void)
{
    AsyncExecute(ModelCopySdCardOta, NULL, 0);
}

void GuiModelUpdateBoot(void)
{
    AsyncExecute(ModelUpdateBoot, NULL, 0);
}

void GuiModelURGenerateQRCode(GenerateUR func)
{
    AsyncExecuteRunnable(ModelURGenerateQRCode, NULL, 0, (BackgroundAsyncRunnable_t)func);
}

void GuiModelURUpdate(void)
{
    AsyncExecute(ModelURUpdate, NULL, 0);
}

void GuiModelURClear(void)
{
    AsyncExecute(ModelURClear, NULL, 0);
}

void GuiModelCheckTransaction(ViewType viewType)
{
    AsyncExecute(ModelCheckTransaction, &viewType, sizeof(viewType));
}

void GuiModelTransactionCheckResultClear(void)
{
    AsyncExecute(ModelTransactionCheckResultClear, NULL, 0);
}

void GuiModelParseTransaction(ReturnVoidPointerFunc func)
{
    AsyncExecuteRunnable(ModelParseTransaction, NULL, 0, (BackgroundAsyncRunnable_t)func);
}

// bip39 generate
static int32_t ModelGenerateEntropy(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    int32_t ret = ERR_GENERAL_FAIL;
    char *mnemonic = NULL;
    uint8_t entropy[32];
    uint32_t mnemonicNum = 0, entropyLen = 0;

    if (inData == NULL || inDataLen != sizeof(uint32_t)) {
        goto cleanup;
    }
    mnemonicNum = *((const uint32_t *)inData);
    if (mnemonicNum == 24) {
        entropyLen = 32;
    } else if (mnemonicNum == 12) {
        entropyLen = 16;
    } else {
        ret = ERR_GENERAL_FAIL;
        goto cleanup;
    }
    const char *pwd = SecretCacheGetNewPassword();
    if (pwd == NULL || strnlen_s(pwd, PASSWORD_MAX_LEN) == 0) {
        ret = ERR_GENERAL_FAIL;
        goto cleanup;
    }

    do {
        ret = GenerateEntropy(entropy, entropyLen, pwd);
        CHECK_ERRCODE_BREAK("generate entropy", ret);

        ret = bip39_mnemonic_from_bytes(NULL, entropy, entropyLen, &mnemonic);
        CHECK_ERRCODE_BREAK("generate mnemonic", ret);

        SecretCacheSetEntropy(entropy, entropyLen);
        SecretCacheSetMnemonic(mnemonic);
    } while (0);

cleanup:
    if (mnemonic != NULL) {
        memset_s(mnemonic, strnlen_s(mnemonic, MNEMONIC_MAX_LEN), 0, strnlen_s(mnemonic, MNEMONIC_MAX_LEN));
        SRAM_FREE(mnemonic);
    }
    if (ret != SUCCESS_CODE) {
        ModelAbortWallet(ret, 0xFF, false);
    } else {
        GuiApiEmitSignal(SIG_CREAT_SINGLE_PHRASE_UPDATE_MNEMONIC, &ret, sizeof(ret));
    }
    CLEAR_ARRAY(entropy);
    SetLockScreen(enable);
    return ret;
}

static int32_t ModelGenerateEntropyWithDiceRolls(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    int32_t ret = SUCCESS_CODE;
    char *mnemonic = NULL;
    uint8_t entropy[32];
    uint8_t *hash = NULL;
    uint32_t mnemonicNum, entropyLen;
    if (inData == NULL || inDataLen != sizeof(uint32_t)) {
        ret = ModelAbortWallet(ERR_GENERAL_FAIL, 0xFF, false);
        SetLockScreen(enable);
        return ret;
    }
    mnemonicNum = *((uint32_t *)inData);

    do {
        if (mnemonicNum != 12 && mnemonicNum != 24) {
            ret = ERR_GENERAL_FAIL;
            break;
        }
        if (mnemonicNum == 24 && SecretCacheGetDiceRollsLen() < 100) {
            ret = ERR_GENERAL_FAIL;
            break;
        }
        entropyLen = (mnemonicNum == 24) ? 32 : 16;
        hash = SecretCacheGetDiceRollHash();
        if (hash == NULL) {
            ret = ERR_GENERAL_FAIL;
            break;
        }
        memcpy_s(entropy, sizeof(entropy), hash, entropyLen);
        SecretCacheSetEntropy(entropy, entropyLen);

        ret = bip39_mnemonic_from_bytes(NULL, entropy, entropyLen, &mnemonic);
        CHECK_ERRCODE_BREAK("generate mnemonic", ret);

        SecretCacheSetMnemonic(mnemonic);
    } while (0);

    if (mnemonic != NULL) {
        size_t mlen = strnlen_s(mnemonic, MNEMONIC_MAX_LEN);
        memset_s(mnemonic, mlen, 0, mlen);
        SRAM_FREE(mnemonic);
    }
    if (ret == SUCCESS_CODE) {
        GuiApiEmitSignal(SIG_CREAT_SINGLE_PHRASE_UPDATE_MNEMONIC, &ret, sizeof(ret));
    } else {
        ModelAbortWallet(ret, 0xFF, false);
    }
    CLEAR_ARRAY(entropy);
    SetLockScreen(enable);
    return ret;
}

static int32_t ModelParseTransactionRawData(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    UserDelay(100);
    GuiApiEmitSignal(SIG_SHOW_TRANSACTION_LOADING_DELAY, NULL, 0);
    return SUCCESS_CODE;
}

static int32_t ModelTransactionParseRawDataDelay(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    GuiApiEmitSignal(SIG_HIDE_TRANSACTION_PARSE_LOADING_DELAY, NULL, 0);
    return SUCCESS_CODE;
}

// Generate bip39 wallet writes
static int32_t ModelWriteEntropyAndSeed(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    uint8_t check[32] = {0};
    uint32_t len = 0;
    size_t decodedLen = 0;
    uint8_t *entropy = SecretCacheGetEntropy(&len);
    int32_t ret = ERR_GENERAL_FAIL;
    if (entropy != NULL && (len == 16 || len == 32) && SecretCacheGetMnemonic() != NULL) {
        ret = bip39_mnemonic_to_bytes(NULL, SecretCacheGetMnemonic(), check, sizeof(check), &decodedLen);
        if (ret != SUCCESS_CODE || decodedLen != len || memcmp(check, entropy, len) != 0) {
            ret = ERR_GENERAL_FAIL;
        }
    }
    CLEAR_ARRAY(check);
    if (ret == SUCCESS_CODE) {
        ret = ModelSaveMnemonicWallet(false, false, entropy, NULL, len, 0, false, 0);
    } else {
        ModelAbortWallet(ret, 0xFF, false);
    }
    SetLockScreen(enable);
    return ret;
}

// Import of mnemonic words for bip39
static int32_t ModelBip39CalWriteEntropyAndSeed(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    uint8_t entropy[32] = {0};
    size_t len = 0;
    int32_t ret = ERR_GENERAL_FAIL;
    if (inData == NULL || inDataLen != sizeof(Bip39Data_t)) {
        ModelAbortWallet(ret, 0xFF, false);
        goto cleanup;
    }
    const Bip39Data_t *data = inData;
    if (data->wordCnt < 12 || data->wordCnt > 24 || data->wordCnt % 3 != 0 || SecretCacheGetMnemonic() == NULL) {
        ModelAbortWallet(ret, 0xFF, false);
        goto cleanup;
    }
    ret = bip39_mnemonic_to_bytes(NULL, SecretCacheGetMnemonic(), entropy, sizeof(entropy), &len);
    if (ret == -2 || (ret == SUCCESS_CODE && len != data->wordCnt * 16 / 12)) {
        ret = ModelWalletInputError(ERR_KEYSTORE_MNEMONIC_INVALID);
    } else if (ret != SUCCESS_CODE) {
        ModelAbortWallet(ret, 0xFF, false);
    } else {
        ret = ModelSaveMnemonicWallet(false, data->forget, entropy, NULL, len, 0, false, 0);
    }
cleanup:
    CLEAR_ARRAY(entropy);
    SetLockScreen(enable);
    return ret;
}

// Auxiliary word verification for bip39
static int32_t ModelBip39VerifyMnemonic(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    int32_t ret = SUCCESS_CODE;
    SimpleResponse_c_char *xPubResult = NULL;
    uint8_t seed[64] = {0};

    do {
        if (SecretCacheGetMnemonic() == NULL) {
            ret = ERR_GENERAL_FAIL;
            break;
        }
        ret = bip39_mnemonic_validate(NULL, SecretCacheGetMnemonic());
        if (ret != SUCCESS_CODE) {
            if (ret == -2) {
                ret = ERR_KEYSTORE_MNEMONIC_INVALID;
            }
            break;
        }
        ret = bip39_mnemonic_to_seed(SecretCacheGetMnemonic(), NULL, seed, 64, NULL);
        if (ret != SUCCESS_CODE) {
            break;
        }
        xPubResult = get_extended_pubkey_by_seed(seed, 64, "M/49'/0'/0'");
        if (xPubResult == NULL || xPubResult->error_code != SUCCESS_CODE || xPubResult->data == NULL) {
            ret = xPubResult != NULL && xPubResult->error_code != SUCCESS_CODE ? xPubResult->error_code : ERR_GENERAL_FAIL;
            break;
        }
        CLEAR_ARRAY(seed);
        char *xpub = GetCurrentAccountPublicKey(XPUB_TYPE_BTC);
        if (xpub == NULL) {
            ret = ERR_GENERAL_FAIL;
        } else if (!strcmp(xpub, xPubResult->data)) {
            ret = SUCCESS_CODE;
        } else {
            ret = ERR_KEYSTORE_MNEMONIC_NOT_MATCH_WALLET;
        }
    } while (0);
    if (xPubResult != NULL) {
        free_simple_response_c_char(xPubResult);
    }
    CLEAR_ARRAY(seed);
    ClearSecretCache();
    if (ret == ERR_KEYSTORE_MNEMONIC_NOT_MATCH_WALLET || ret == ERR_KEYSTORE_MNEMONIC_INVALID) {
        GuiApiEmitSignal(SIG_CREATE_SINGLE_PHRASE_WRITESE_FAIL, NULL, 0);
    } else if (ret == SUCCESS_CODE) {
        GuiApiEmitSignal(SIG_CREATE_SINGLE_PHRASE_WRITESE_PASS, NULL, 0);
    } else {
        ModelAbortWallet(ret, 0xFF, false);
    }
    SetLockScreen(enable);
    return ret;
}

// Auxiliary word verification for bip39
static int32_t ModelBip39ForgetPass(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    g_forgetResetIndex = 0xFF;
    int32_t ret = ERR_GENERAL_FAIL;
    bool retryable = false;
    do {
        if (inData == NULL || inDataLen != sizeof(uint8_t) || SecretCacheGetMnemonic() == NULL) {
            break;
        }
        ret = bip39_mnemonic_validate(NULL, SecretCacheGetMnemonic());
        if (ret != SUCCESS_CODE) {
            retryable = ret == -2;
            if (retryable) {
                ret = ERR_KEYSTORE_MNEMONIC_INVALID;
            }
            break;
        }
        ret = CHECK_BATTERY_LOW_POWER();
        if (ret != SUCCESS_CODE) {
            retryable = ret == ERR_KEYSTORE_SAVE_LOW_POWER;
            break;
        }
        ret = ModelComparePubkey(MNEMONIC_TYPE_BIP39, NULL, 0, 0, false, 0, &g_forgetResetIndex);
        if (ret == ERR_KEYSTORE_MNEMONIC_REPEAT) {
            ret = SUCCESS_CODE;
            GuiApiEmitSignal(SIG_FORGET_PASSWORD_SUCCESS, NULL, 0);
            SetLockScreen(enable);
            return ret;
        }
        retryable = ret == SUCCESS_CODE;
        if (retryable) {
            ret = ERR_KEYSTORE_MNEMONIC_NOT_MATCH_WALLET;
        }
    } while (0);
    g_forgetResetIndex = 0xFF;
    if (retryable) {
        GuiApiEmitSignal(SIG_FORGET_PASSWORD_FAIL, &ret, sizeof(ret));
    } else {
        ModelAbortWallet(ret, 0xFF, false);
    }
    SetLockScreen(enable);
    return ret;
}

static UREncodeResult *g_urResult = NULL;

static int32_t ModelURGenerateQRCode(const void *indata, uint32_t inDataLen, BackgroundAsyncRunnable_t getUR)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    GenerateUR func = (GenerateUR)getUR;
    g_urResult = func();
    if (g_urResult == NULL) {
        printf("error message: failed to generate UR\r\n");
        GuiApiEmitSignal(SIG_BACKGROUND_UR_GENERATE_FAIL, NULL, 0);
        return SUCCESS_CODE;
    }
    if (g_urResult->error_code == 0) {
        // printf("%s\r\n", g_urResult->data);
        GuiApiEmitSignal(SIG_BACKGROUND_UR_GENERATE_SUCCESS, g_urResult->data, strnlen_s(g_urResult->data, SIMPLERESPONSE_C_CHAR_MAX_LEN) + 1);
    } else {
        char *message = g_urResult->error_message != NULL ? g_urResult->error_message : "";
        printf("error message: %s\r\n", message);
        GuiApiEmitSignal(SIG_BACKGROUND_UR_GENERATE_FAIL, &g_urResult, sizeof(g_urResult));
    }
    return SUCCESS_CODE;
}

static bool ShouldUseCyclicPart(void)
{
    if (g_urResult == NULL) {
        return false;
    }
    if (strnlen_s(g_urResult->data, SIMPLERESPONSE_C_CHAR_MAX_LEN) < 6) {
        return false;
    }
    if (strncmp(g_urResult->data, "ur:xmr", 6) == 0 || strncmp(g_urResult->data, "UR:XMR", 6) == 0) {
        return true;
    }
    return false;
}

static int32_t ModelURUpdate(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    if (g_urResult == NULL) {
        return SUCCESS_CODE;
    }
    if (g_urResult->is_multi_part) {
        UREncodeMultiResult *result = NULL;
        if (ShouldUseCyclicPart()) {
            result = get_next_cyclic_part(g_urResult->encoder);
        } else {
            result = get_next_part(g_urResult->encoder);
        }
        if (result != NULL && result->error_code == 0 && result->data != NULL) {
            // printf("%s\r\n", result->data);
            GuiApiEmitSignal(SIG_BACKGROUND_UR_UPDATE, result->data, strnlen_s(result->data, SIMPLERESPONSE_C_CHAR_MAX_LEN) + 1);
        } else {
            GuiApiEmitSignal(SIG_BACKGROUND_UR_GENERATE_FAIL, NULL, 0);
        }
        if (result != NULL) {
            free_ur_encode_muilt_result(result);
        }
    }
    return SUCCESS_CODE;
}

static int32_t ModelURClear(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    if (g_urResult != NULL) {
        free_ur_encode_result(g_urResult);
        g_urResult = NULL;
    }
    return SUCCESS_CODE;
}

// Compare the generated extended public key
static int32_t ModelComparePubkey(MnemonicType mnemonicType, uint8_t *ems, uint8_t emsLen, uint16_t id, bool eb, uint8_t ie, uint8_t *index)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    bool bip39 = mnemonicType == MNEMONIC_TYPE_BIP39;
    bool slip39 = mnemonicType == MNEMONIC_TYPE_SLIP39;
    uint8_t seed[64] = {0};
    int ret = SUCCESS_CODE;
    uint8_t existIndex = 0;
    if (index != NULL) {
        *index = 0xFF;
    }

    do {
        SimpleResponse_c_char *xPubResult = NULL;
        if (!bip39 && !slip39) {
            ret = ERR_GENERAL_FAIL;
            break;
        }
        if (bip39) {
            ret = bip39_mnemonic_to_seed(SecretCacheGetMnemonic(), NULL, seed, 64, NULL);
            CHECK_ERRCODE_BREAK("bip39_mnemonic_to_seed", ret);
            xPubResult = get_extended_pubkey_by_seed(seed, 64, "M/49'/0'/0'");
        }
        if (slip39) {
            ret = Slip39GetSeed(ems, seed, emsLen, "", ie, eb, id);
            CHECK_ERRCODE_BREAK("Slip39GetSeed", ret);
            xPubResult = get_extended_pubkey_by_seed(seed, emsLen, "M/49'/0'/0'");
        }

        if (xPubResult == NULL || xPubResult->error_code != SUCCESS_CODE || xPubResult->data == NULL) {
            ret = xPubResult != NULL && xPubResult->error_code != SUCCESS_CODE ? xPubResult->error_code : ERR_GENERAL_FAIL;
            if (xPubResult != NULL) {
                free_simple_response_c_char(xPubResult);
            }
            break;
        }
        CLEAR_ARRAY(seed);
        ret = FindAccountByXpub(xPubResult->data, &existIndex);
        free_simple_response_c_char(xPubResult);
        CHECK_ERRCODE_BREAK("find account public key", ret);
        if (index != NULL) {
            *index = existIndex;
        }
        if (existIndex != 0xFF) {
            ret = ERR_KEYSTORE_MNEMONIC_REPEAT;
        } else {
            ret = SUCCESS_CODE;
        }
    } while (0);
    CLEAR_ARRAY(seed);
    SetLockScreen(enable);
    return ret;
}

static int32_t Slip39CreateGenerate(Slip39Data_t *slip39, bool isDiceRoll)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    int32_t ret = ERR_GENERAL_FAIL;
    uint8_t entropy[32] = {0}, ems[32] = {0};
    uint32_t entropyLen = 0;
    uint16_t id = 0;
    uint8_t ie = 0;
    bool eb = false;
    char *wordsList[SLIP39_MAX_MEMBER] = {0};

    if (slip39 == NULL) {
        goto cleanup;
    }
    if (!(slip39->wordCnt == SLIP39_MNEMONIC_20_WORDS || slip39->wordCnt == SLIP39_MNEMONIC_33_WORDS)) {
        goto cleanup;
    }
    if (slip39->memberCnt == 0 || slip39->threShold == 0 || slip39->threShold > slip39->memberCnt || slip39->memberCnt > SLIP39_MAX_MEMBER) {
        goto cleanup;
    }

    entropyLen = (slip39->wordCnt == SLIP39_MNEMONIC_20_WORDS) ? 16 : 32;

    if (isDiceRoll) {
        const uint8_t *dice = SecretCacheGetDiceRollHash();
        if (dice == NULL) {
            goto cleanup;
        }
        if (slip39->wordCnt == SLIP39_MNEMONIC_33_WORDS && SecretCacheGetDiceRollsLen() < 100) {
            goto cleanup;
        }
        memcpy_s(entropy, sizeof(entropy), dice, entropyLen);
    } else {
        const char *pwd = SecretCacheGetNewPassword();
        if (pwd == NULL || strnlen_s(pwd, PASSWORD_MAX_LEN) == 0) {
            goto cleanup;
        }
        ret = GenerateEntropy(entropy, entropyLen, pwd);
        if (ret != SUCCESS_CODE) {
            goto cleanup;
        }
    }

    ret = GetSlip39MnemonicsWords(entropy, ems, slip39->wordCnt, slip39->memberCnt, slip39->threShold, wordsList, &id, &eb, &ie);
    if (ret != SUCCESS_CODE) {
        goto cleanup_words;
    }

    SecretCacheSetEntropy(entropy, entropyLen);
    SecretCacheSetEms(ems, entropyLen);
    SecretCacheSetIdentifier(id);
    SecretCacheSetIteration(ie);
    SecretCacheSetExtendable(eb);
    for (int i = 0; i < slip39->memberCnt; i++) {
        SecretCacheSetSlip39Mnemonic(wordsList[i], i);
    }
    GuiApiEmitSignal(SIG_CREATE_SHARE_UPDATE_MNEMONIC, NULL, 0);

cleanup_words:
    for (int i = 0; i < slip39->memberCnt; i++) {
        if (wordsList[i] != NULL) {
            memset_s(wordsList[i], strlen(wordsList[i]), 0, strlen(wordsList[i]));
            SRAM_FREE(wordsList[i]);
        }
    }
cleanup:
    if (ret != SUCCESS_CODE) {
        ModelAbortWallet(ret, 0xFF, false);
    }
    CLEAR_ARRAY(ems);
    CLEAR_ARRAY(entropy);
    SetLockScreen(enable);
    return ret;
}

// slip39 generate
static int32_t ModelGenerateSlip39Entropy(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    return Slip39CreateGenerate((Slip39Data_t *)inData, false);
}

// slip39 generate
static int32_t ModelGenerateSlip39EntropyWithDiceRolls(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    return Slip39CreateGenerate((Slip39Data_t *)inData, true);
}

// Generate slip39 wallet writes
static int32_t ModelSlip39WriteEntropy(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    uint8_t entropyCheck[32] = {0}, emsCheck[32] = {0};
    uint32_t entropyLen = 0, emsLen = 0;
    uint8_t *entropy = SecretCacheGetEntropy(&entropyLen);
    uint8_t *ems = SecretCacheGetEms(&emsLen);
    int32_t ret = ERR_GENERAL_FAIL;
    uint8_t threshold = 0;
    uint16_t id = 0;
    uint8_t ie = 0;
    bool eb = false;
    char *words[SLIP39_MAX_MEMBER] = {0};
    do {
        if (inData == NULL || inDataLen != sizeof(uint8_t) || entropy == NULL || ems == NULL ||
                entropyLen != emsLen || (entropyLen != 16 && entropyLen != 32)) {
            break;
        }
        uint8_t count = *(const uint8_t *)inData;
        if ((count != 20 && count != 33) || entropyLen != (count == 20 ? 16 : 32) ||
                SecretCacheGetSlip39Mnemonic(0) == NULL) {
            break;
        }
        ret = Slip39CheckFirstWordList(SecretCacheGetSlip39Mnemonic(0), count, &threshold);
        if (ret != SUCCESS_CODE || threshold == 0 || threshold > SLIP39_MAX_MEMBER) {
            ret = ERR_GENERAL_FAIL;
            break;
        }
        for (uint8_t i = 0; i < threshold; i++) {
            words[i] = SecretCacheGetSlip39Mnemonic(i);
            if (words[i] == NULL) {
                ret = ERR_GENERAL_FAIL;
                break;
            }
        }
        if (ret != SUCCESS_CODE) {
            break;
        }
        ret = Slip39GetMasterSecret(threshold, count, emsCheck, entropyCheck, words, &id, &eb, &ie);
        if (ret != SUCCESS_CODE || memcmp(entropyCheck, entropy, entropyLen) != 0 ||
                memcmp(emsCheck, ems, entropyLen) != 0) {
            ret = ERR_GENERAL_FAIL;
            break;
        }
    } while (0);
    CLEAR_ARRAY(entropyCheck);
    CLEAR_ARRAY(emsCheck);
    if (ret == SUCCESS_CODE) {
        ret = ModelSaveMnemonicWallet(true, false, entropy, ems, entropyLen, id, eb, ie);
    } else {
        ModelAbortWallet(ret, 0xFF, false);
    }
    SetLockScreen(enable);
    return ret;
}

// Import of mnemonic words for slip39
static int32_t ModelSlip39CalWriteEntropyAndSeed(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    uint8_t entropy[32] = {0}, ems[32] = {0};
    char *words[SLIP39_MAX_MEMBER] = {0};
    uint16_t id = 0;
    uint8_t ie = 0;
    bool eb = false;
    int32_t ret = ERR_GENERAL_FAIL;
    if (inData == NULL || inDataLen != sizeof(Slip39Data_t)) {
        ModelAbortWallet(ret, 0xFF, false);
        goto cleanup;
    }
    const Slip39Data_t *data = inData;
    if ((data->wordCnt != 20 && data->wordCnt != 33) ||
            data->threShold == 0 || data->threShold > SLIP39_MAX_MEMBER) {
        ModelAbortWallet(ret, 0xFF, false);
        goto cleanup;
    }
    for (uint8_t i = 0; i < data->threShold; i++) {
        words[i] = SecretCacheGetSlip39Mnemonic(i);
        if (words[i] == NULL) {
            ModelAbortWallet(ret, 0xFF, false);
            goto cleanup;
        }
    }
    ret = Slip39GetMasterSecret(data->threShold, data->wordCnt, ems, entropy, words, &id, &eb, &ie);
    if (ModelIsSlip39InputError(ret)) {
        ret = ModelWalletInputError(ERR_KEYSTORE_MNEMONIC_INVALID);
    } else if (ret != SUCCESS_CODE) {
        ModelAbortWallet(ret, 0xFF, false);
    } else {
        ret = ModelSaveMnemonicWallet(true, data->forget, entropy, ems, data->wordCnt == 20 ? 16 : 32, id, eb, ie);
    }
cleanup:
    CLEAR_ARRAY(ems);
    CLEAR_ARRAY(entropy);
    SetLockScreen(enable);
    return ret;
}

static int32_t ModelSlip39ForgetPass(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    g_forgetResetIndex = 0xFF;
    uint8_t entropy[32] = {0}, ems[32] = {0};
    char *words[SLIP39_MAX_MEMBER] = {0};
    uint16_t id = 0;
    uint8_t ie = 0;
    bool eb = false, retryable = false, matched = false;
    int32_t ret = ERR_GENERAL_FAIL;
    do {
        if (inData == NULL || inDataLen != sizeof(Slip39Data_t)) {
            break;
        }
        const Slip39Data_t *data = inData;
        if ((data->wordCnt != 20 && data->wordCnt != 33) ||
                data->threShold == 0 || data->threShold > SLIP39_MAX_MEMBER)
            break;
        for (uint8_t i = 0; i < data->threShold; i++) {
            words[i] = SecretCacheGetSlip39Mnemonic(i);
            if (words[i] == NULL) {
                break;
            }
        }
        if (words[data->threShold - 1] == NULL) {
            break;
        }
        ret = CHECK_BATTERY_LOW_POWER();
        if (ret != SUCCESS_CODE) {
            retryable = ret == ERR_KEYSTORE_SAVE_LOW_POWER;
            break;
        }
        ret = Slip39GetMasterSecret(data->threShold, data->wordCnt, ems, entropy, words, &id, &eb, &ie);
        if (ret != SUCCESS_CODE) {
            retryable = ModelIsSlip39InputError(ret);
            if (retryable) {
                ret = ERR_KEYSTORE_MNEMONIC_INVALID;
            }
            break;
        }
        ret = ModelComparePubkey(MNEMONIC_TYPE_SLIP39, ems, data->wordCnt == 20 ? 16 : 32, id, eb, ie, &g_forgetResetIndex);
        matched = ret == ERR_KEYSTORE_MNEMONIC_REPEAT;
        retryable = ret == SUCCESS_CODE;
        if (retryable) {
            ret = ERR_KEYSTORE_MNEMONIC_NOT_MATCH_WALLET;
        }
    } while (0);
    CLEAR_ARRAY(ems);
    CLEAR_ARRAY(entropy);
    if (matched) {
        ret = SUCCESS_CODE;
        GuiApiEmitSignal(SIG_FORGET_PASSWORD_SUCCESS, NULL, 0);
    } else {
        g_forgetResetIndex = 0xFF;
        if (retryable) {
            GuiApiEmitSignal(SIG_FORGET_PASSWORD_FAIL, &ret, sizeof(ret));
        } else {
            ModelAbortWallet(ret, 0xFF, false);
        }
    }
    SetLockScreen(enable);
    return ret;
}

// save wallet desc
static int32_t ModelSaveWalletDesc(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    int32_t ret = ERR_GENERAL_FAIL;
    if (inData != NULL && inDataLen == sizeof(WalletDesc_t) && GetCurrentAccountIndex() < 3) {
        const WalletDesc_t *wallet = inData;
        ret = SetWalletDesc(wallet->name, wallet->iconIndex);
    }
    if (ret == SUCCESS_CODE) {
        GuiApiEmitSignal(SIG_SETTING_CHANGE_WALLET_DESC_PASS, NULL, 0);
    } else {
        ModelAbortWallet(ret, 0xFF, false);
    }
    SetLockScreen(enable);
    return ret;
}

// del wallet
static int32_t ModelDelWallet(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    int32_t ret;
    uint8_t accountIndex = GetCurrentAccountIndex();
    if (accountIndex >= 3) {
        ret = ModelAbortWallet(ERR_KEYSTORE_NOT_LOGIN, 0xFF, false);
        SetLockScreen(enable);
        return ret;
    }
    ClearSecretCache();
    SE_DisarmProvisionRecovery();
    UpdateFingerSignFlag(accountIndex, false);
    CloseUsb();
    ret = DestroyAccount(accountIndex);  // gen-2 SE key rotation now happens inside DestroyAccount
    if (ret == SUCCESS_CODE) {
        // reset address index in receive page
        {
            void GuiResetCurrentUtxoAddressIndex(uint8_t index);
            GuiResetCurrentUtxoAddressIndex(accountIndex);
#ifdef WEB3_VERSION
            void GuiResetCurrentEthAddressIndex(uint8_t index);
            void GuiResetCurrentStandardAddressIndex(uint8_t index);
            void GuiResetCurrentMultiAccountsCache(uint8_t index);
            GuiResetCurrentEthAddressIndex(accountIndex);
            GuiResetCurrentStandardAddressIndex(accountIndex);
            GuiResetCurrentMultiAccountsCache(accountIndex);
#endif
        }

        uint8_t accountNum;
        ret = GetExistAccountNum(&accountNum);
        if (ret != SUCCESS_CODE) {
            ModelAbortWallet(ret, accountIndex, false);
            SetLockScreen(enable);
            return ret;
        }
        if (accountNum == 0) {
            FpWipeManageInfo();
            SetSetupStep(0);
            SaveDeviceSettings();
            ResetBootParam();
            g_reboot = true;
            GuiApiEmitSignal(SIG_SETTING_DEL_WALLET_PASS_SETUP, NULL, 0);
        } else {
            GuiApiEmitSignal(SIG_SETTING_DEL_WALLET_PASS, NULL, 0);
        }
    } else {
        ModelAbortWallet(ret, accountIndex, false);
    }
    SetLockScreen(enable);
    return ret;
}

// del all wallet
static int32_t ModelDelAllWallet(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    ClearSecretCache();
    SE_DisarmProvisionRecovery();
    CloseUsb();
#ifndef COMPILE_SIMULATOR
    int32_t ret = WipeDevice();
    if (ret != SUCCESS_CODE) {
        ModelAbortWallet(ret, 0xFF, false);
        SetLockScreen(enable);
        return ret;
    }
    SystemReboot();
#else
    GuiEmitSignal(SIG_SETTING_DEL_WALLET_PASS, NULL, 0);
#endif
    SetLockScreen(enable);
    return SUCCESS_CODE;
}

// write passphrase
static int32_t ModelWritePassphrase(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    uint8_t target = GetCurrentAccountIndex();
    const char *passphrase = SecretCacheGetPassphrase();
    int32_t ret = ERR_GENERAL_FAIL;
    if (target < 3 && passphrase != NULL && SecretCacheGetPassword() != NULL) {
        ret = CheckPassphraseSame(target, passphrase) ? SUCCESS_CODE : SetSetupPassphrase(target, passphrase, SecretCacheGetPassword());
    }
    ClearSecretCache();
    if (ret == SUCCESS_CODE) {
        GuiApiEmitSignal(SIG_SETTING_WRITE_PASSPHRASE_PASS, NULL, 0);
    } else {
        ClearAccountPassphrase(target);
        ModelAbortWallet(ret, target, false);
    }
    SetLockScreen(enable);
    return ret;
}

// reset wallet password
static int32_t ModelChangeAccountPass(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    uint8_t target = GetCurrentAccountIndex();
    int32_t ret = ERR_GENERAL_FAIL;
    bool retryable = false;
    bool modified = false;
    do {
        if (target >= 3 || SecretCacheGetPassword() == NULL || SecretCacheGetNewPassword() == NULL) {
            break;
        }
        ret = GetCurrentDisplayPercent() < 20 ? ERR_KEYSTORE_SAVE_LOW_POWER : SUCCESS_CODE;
        if (ret != SUCCESS_CODE) {
            retryable = ret == ERR_KEYSTORE_SAVE_LOW_POWER;
            break;
        }
        ret = VerifyCurrentAccountPassword(SecretCacheGetPassword());
        if (ret != SUCCESS_CODE) {
            retryable = ret == ERR_KEYSTORE_PASSWORD_ERR;
            break;
        }
        ret = ChangePassword(target, SecretCacheGetNewPassword(), SecretCacheGetPassword(), &modified);
        if (ret != SUCCESS_CODE) {
            retryable = !modified && ret == ERR_KEYSTORE_REPEAT_PASSWORD;
            break;
        }
    } while (0);
    ClearSecretCache();
    if (ret == SUCCESS_CODE) {
        GuiApiEmitSignal(SIG_SETTING_CHANGE_PASSWORD_PASS, NULL, 0);
    } else if (retryable) {
        GuiApiEmitSignal(SIG_SETTING_CHANGE_PASSWORD_FAIL, &ret, sizeof(ret));
    } else {
        ModelAbortWalletWithNotice(ret, target, modified, modified);
    }
    SetLockScreen(enable);
    return ret;
}

static int32_t ModelCheckWebAuthKey(const void *inData, uint32_t inDataLen)
{
#ifdef COMPILE_SIMULATOR
    return GuiApiEmitSignalWithValue(SIG_WEB_AUTH_VERIFICATION_ID, 0x12345678u);
#else
    bool lockScreenEnabled = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    char message[64] = "RSA self-check failed";
    uint32_t crc = 0;
    bool hasVerificationId = false;
    uint8_t *pq = SRAM_MALLOC(WEB_AUTH_RSA_PRIMES_LEN);
    if (pq != NULL) {
        for (uint8_t attempt = 0; attempt < 2; ++attempt) {
            if (attempt != 0) {
                UserDelay(1500);
            }
            int32_t ret = GetWebAuthRsaPrimes(pq);
            hasVerificationId = ret == SUCCESS_CODE && check_pq_public_key(pq, WEB_AUTH_RSA_PRIMES_LEN, &crc);
            memset_s(pq, WEB_AUTH_RSA_PRIMES_LEN, 0, WEB_AUTH_RSA_PRIMES_LEN);
            if (ret == ERR_WEB_AUTH_KEY_NOT_EXIST) {
                message[0] = '\0';
                break;
            }
            if (hasVerificationId) {
                break;
            }
        }
        SRAM_FREE(pq);
    }
    SetLockScreen(lockScreenEnabled);
    if (hasVerificationId) {
        return GuiApiEmitSignalWithValue(SIG_WEB_AUTH_VERIFICATION_ID, crc);
    }
    GuiApiEmitSignal(SIG_WEB_AUTH_KEY_CHECK, message, strlen(message) + 1);
    return SUCCESS_CODE;
#endif
}

// calculate auth code
static int32_t ModelCalculateWebAuthCode(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
#ifndef COMPILE_SIMULATOR
    uint8_t *key = SRAM_MALLOC(WEB_AUTH_RSA_KEY_LEN);
    if (key == NULL) {
        char *authCode = "";
        GuiApiEmitSignal(SIG_WEB_AUTH_CODE_SUCCESS, authCode, strlen(authCode) + 1);
        SetLockScreen(enable);
        return SUCCESS_CODE;
    }
    char *authCode = NULL;
    int32_t ret = GetWebAuthRsaPrimes(key);
    if (ret == SUCCESS_CODE) {
        printf("[webauth] using SE RSA P/Q\r\n");
        authCode = calculate_pq_auth_code(inData, key, WEB_AUTH_RSA_PRIMES_LEN);
    } else if (ret == ERR_WEB_AUTH_KEY_NOT_EXIST) {
        ret = GetWebAuthRsaKey(key);
        if (ret == SUCCESS_CODE) {
            printf("[webauth] using legacy OTP RSA N/D\r\n");
            authCode = calculate_auth_code(inData, key, 512, &key[512], 512);
        }
    }
    bool shouldFreeAuthCode = authCode != NULL;
    memset_s(key, WEB_AUTH_RSA_KEY_LEN, 0, WEB_AUTH_RSA_KEY_LEN);
    SRAM_FREE(key);
    if (authCode == NULL) {
        authCode = "";
    }
    GuiApiEmitSignal(SIG_WEB_AUTH_CODE_SUCCESS, authCode, strlen(authCode) + 1);
    if (shouldFreeAuthCode) {
        free_ptr_string(authCode);
    }
#else
    uint8_t *entropy;
    uint8_t entropyLen;
    int32_t ret;
    uint8_t *accountIndex = (uint8_t *)inData;

    // GuiApiEmitSignal(SIG_SETTING_CHANGE_PASSWORD_FAIL, &ret, sizeof(ret));
    char *authCode = "12345Yyq";
    GuiEmitSignal(SIG_WEB_AUTH_CODE_SUCCESS, authCode, strlen(authCode) + 1);
#endif
    SetLockScreen(enable);
    return SUCCESS_CODE;
}

static void ModelVerifyPassSuccess(uint16_t *param)
{
    int32_t ret = SUCCESS_CODE;
    uint8_t walletAmount;
    switch (*param) {
    case DEVICE_SETTING_ADD_WALLET:
        ret = GetExistAccountNum(&walletAmount);
        if (ret != SUCCESS_CODE) {
            ModelAbortWallet(ret, 0xFF, false);
            break;
        }
        if (walletAmount == 3) {
            GuiApiEmitSignal(SIG_SETTING_ADD_WALLET_AMOUNT_LIMIT, NULL, 0);
        } else {
            GuiEmitSignal(SIG_INIT_GET_ACCOUNT_NUMBER, &walletAmount, sizeof(walletAmount));
            GuiApiEmitSignal(SIG_VERIFY_PASSWORD_PASS, param, sizeof(*param));
        }
        break;
    case SIG_INIT_SD_CARD_OTA_COPY:
        GuiApiEmitSignal(SIG_VERIFY_PASSWORD_PASS, param, sizeof(*param));
        GuiApiEmitSignal(SIG_INIT_SD_CARD_OTA_COPY, param, sizeof(*param));
        ModelCopySdCardOta(NULL, 0);
        break;
    case SIG_SETTING_WRITE_PASSPHRASE:
        GuiApiEmitSignal(SIG_SETTING_WRITE_PASSPHRASE_VERIFY_PASS, param, sizeof(*param));
        SetPageLockScreen(false);
        if (SecretCacheGetPassphrase() == NULL) {
            SecretCacheSetPassphrase("");
        }
        ret = SetSetupPassphrase(GetCurrentAccountIndex(), SecretCacheGetPassphrase(), SecretCacheGetPassword());
#ifdef BTC_ONLY
        if (ret == SUCCESS_CODE &&
                strnlen_s(SecretCacheGetPassphrase(), PASSPHRASE_MAX_LEN) == 0) {
            ret = AccountPublicInfoSwitch(GetCurrentAccountIndex(), SecretCacheGetPassword(), false);
        }
#endif
        SetPageLockScreen(true);
        if (ret == SUCCESS_CODE) {
            GuiApiEmitSignal(SIG_SETTING_WRITE_PASSPHRASE_PASS, NULL, 0);
            ClearSecretCache();
        } else {
            ClearAccountPassphrase(GetCurrentAccountIndex());
            ModelAbortWallet(ret, 0xFF, false);
        }
        break;
    case SIG_LOCK_VIEW_SCREEN_ON_VERIFY_PASSPHRASE:
        GuiApiEmitSignal(SIG_LOCK_VIEW_SCREEN_ON_PASSPHRASE_PASS, param, sizeof(*param));
        break;
    case SIG_SETUP_RSA_PRIVATE_KEY_WITH_PASSWORD:
        GuiApiEmitSignal(SIG_SETUP_RSA_PRIVATE_KEY_RSA_VERIFY_PASSWORD_PASS, param, sizeof(*param));
        break;
#ifdef CYPHERPUNK_VERSION
    case SIG_ZCASH_BONSAI_KEY_WITH_PASSWORD: {
        // The derivation takes seconds, so keep the device unlocked and restart the timeout after.
        bool lockState = IsPreviousLockScreenEnable();
        SetLockScreen(false);
        ret = SetupZcashBonsaiKey(GetCurrentAccountIndex(), SecretCacheGetPassword());
        ClearSecretCache();
        ClearLockScreenTime();
        SetLockScreen(lockState);
        GuiApiEmitSignal(SIG_ZCASH_BONSAI_KEY_RESULT, &ret, sizeof(ret));
        break;
    }
#endif
    case SIG_FORGET_PASSWORD_PROVE_OWNERSHIP:
        // advance the forget-pass flow to set the new PIN.
        GuiApiEmitSignal(SIG_FORGET_PASSWORD_PROVE_OWNERSHIP_PASS, param, sizeof(*param));
        break;
    default:
        GuiApiEmitSignal(SIG_VERIFY_PASSWORD_PASS, param, sizeof(*param));
        break;
    }
}

#ifdef CYPHERPUNK_VERSION
/// Derives the Testnet UFVK once its password check has passed, then clears the
/// password and restores the lock to `lockEnable`. The caller keeps the lock off
/// from the check until here, since a lock logs the account out under the
/// derivation. The lock is restored before the result goes out, because the UI
/// task preempts this one and the QR it builds saves the lock state to restore later.
static void ModelSetupZcashTestnetUFVK(bool lockEnable)
{
    int32_t ret = ERR_GENERAL_FAIL;
    uint8_t accountIndex = GetCurrentAccountIndex();
    if (accountIndex <= 2 && SecretCacheGetPassword() != NULL) {
        GuiApiEmitSignal(SIG_ZCASH_TESTNET_UFVK_VERIFY_PASSWORD_PASS, NULL, 0);
        ret = SetupZcashTestnetUFVK(accountIndex, SecretCacheGetPassword());
    }
    ClearSecretCache();
    SetLockScreen(lockEnable);
    GuiApiEmitSignal(SIG_ZCASH_TESTNET_UFVK_RESULT, &ret, sizeof(ret));
}
#endif

static void ModelVerifyPassFailed(uint16_t *param)
{
    uint16_t signal = SIG_VERIFY_PASSWORD_FAIL;
    switch (*param) {
    case SIG_LOCK_VIEW_VERIFY_PIN:
    case SIG_LOCK_VIEW_SCREEN_GO_HOME_PASS:
    case SIG_FORGET_PASSWORD_PROVE_OWNERSHIP:  // prove-ownership uses the login error counter
        g_passwordVerifyResult.errorCount = GetLoginPasswordErrorCount();
        printf("gui model get login error count %d \n", g_passwordVerifyResult.errorCount);
        assert(g_passwordVerifyResult.errorCount <= MAX_LOGIN_PASSWORD_ERROR_COUNT);
        if (g_passwordVerifyResult.errorCount == MAX_LOGIN_PASSWORD_ERROR_COUNT) {
            UnlimitedVibrate(SUPER_LONG);
        } else {
            UnlimitedVibrate(LONG);
        }
        break;
    case SIG_SETUP_RSA_PRIVATE_KEY_WITH_PASSWORD:
        signal = SIG_SETUP_RSA_PRIVATE_KEY_RSA_VERIFY_PASSWORD_FAIL;
        g_passwordVerifyResult.errorCount = GetCurrentPasswordErrorCount();
        printf("gui model get current error count %d \n", g_passwordVerifyResult.errorCount);
        assert(g_passwordVerifyResult.errorCount <= MAX_CURRENT_PASSWORD_ERROR_COUNT_SHOW_HINTBOX);
        if (g_passwordVerifyResult.errorCount == MAX_CURRENT_PASSWORD_ERROR_COUNT_SHOW_HINTBOX) {
            UnlimitedVibrate(SUPER_LONG);
        } else {
            UnlimitedVibrate(LONG);
        }
        break;
#ifdef CYPHERPUNK_VERSION
    case SIG_ZCASH_BONSAI_KEY_WITH_PASSWORD:
        ClearSecretCache();
        signal = SIG_ZCASH_BONSAI_KEY_VERIFY_FAIL;
        g_passwordVerifyResult.errorCount = GetCurrentPasswordErrorCount();
        UnlimitedVibrate(g_passwordVerifyResult.errorCount >= MAX_CURRENT_PASSWORD_ERROR_COUNT_SHOW_HINTBOX ?
                         SUPER_LONG : LONG);
        break;
#endif
    case SIG_INIT_SD_CARD_OTA_COPY:
        signal = SIG_FIRMWARE_VERIFY_PASSWORD_FAIL;
    default:
#ifdef CYPHERPUNK_VERSION
        // Goes only to Connect Wallet, or to the init view once that has closed.
        if (*param == SIG_ZCASH_TESTNET_UFVK_WITH_PASSWORD) {
            signal = SIG_ZCASH_TESTNET_UFVK_VERIFY_PASSWORD_FAIL;
            // ModelVerifyAccountPass leaves the password for the derivation, so drop a rejected one here.
            ClearSecretCache();
        }
#endif
        g_passwordVerifyResult.errorCount = GetCurrentPasswordErrorCount();
        printf("gui model get current error count %d \n", g_passwordVerifyResult.errorCount);
        assert(g_passwordVerifyResult.errorCount <= MAX_CURRENT_PASSWORD_ERROR_COUNT_SHOW_HINTBOX);
        if (g_passwordVerifyResult.errorCount == MAX_CURRENT_PASSWORD_ERROR_COUNT_SHOW_HINTBOX) {
            UnlimitedVibrate(SUPER_LONG);
        } else {
            UnlimitedVibrate(LONG);
        }
        break;
    }
    g_passwordVerifyResult.signal = *param;
    GuiApiEmitSignal(signal, (void *)&g_passwordVerifyResult, sizeof(g_passwordVerifyResult));
#ifdef CYPHERPUNK_VERSION
    // The lock view locks the device, since the connect view and its password box may be gone.
    if (signal == SIG_ZCASH_BONSAI_KEY_VERIFY_FAIL &&
            g_passwordVerifyResult.errorCount >= MAX_CURRENT_PASSWORD_ERROR_COUNT_SHOW_HINTBOX) {
        GuiApiEmitSignal(SIG_ZCASH_BONSAI_KEY_LOCKOUT, NULL, 0);
    }
#endif
}

// verify wallet password
static int32_t ModelVerifyAccountPass(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    static bool firstVerify = true;
    SetLockScreen(false);
    uint8_t accountIndex = 0xFF;
    int32_t ret;
    uint16_t *param = (uint16_t *)inData;
#ifdef CYPHERPUNK_VERSION
    // A lock between entering the Testnet password and this check clears the
    // password and logs out. That cancels the request. It isn't a wallet error.
    if (param != NULL && inDataLen == sizeof(*param) && *param == SIG_ZCASH_TESTNET_UFVK_WITH_PASSWORD &&
            (SecretCacheGetPassword() == NULL || GetCurrentAccountIndex() > 2)) {
        SetLockScreen(enable);
        return ERR_GENERAL_FAIL;
    }
#endif
    if (param == NULL || inDataLen != sizeof(*param) || SecretCacheGetPassword() == NULL) {
        ret = ModelAbortWallet(ERR_GENERAL_FAIL, 0xFF, false);
        SetLockScreen(enable);
        return ret;
    }

    // Unlock screen
    if (SIG_LOCK_VIEW_VERIFY_PIN == *param || SIG_LOCK_VIEW_SCREEN_GO_HOME_PASS == *param) {
        ret = VerifyPasswordAndLogin(&accountIndex, SecretCacheGetPassword());
        if (ret == ERR_KEYSTORE_EXTEND_PUBLIC_KEY_NOT_MATCH) {
            ModelAbortWallet(ret, 0xFF, false);
            SetLockScreen(enable);
            return ret;
        } else if (ret == SUCCESS_CODE) {
            ModeGetWalletDesc(NULL, 0);
        }
    } else if (SIG_FORGET_PASSWORD_PROVE_OWNERSHIP == *param) {
        if (g_forgetResetIndex >= 3) {
            ret = ModelAbortWallet(ERR_GENERAL_FAIL, 0xFF, false);
            SetLockScreen(enable);
            return ret;
        }
        // Forget-pass (gen-2 multi-wallet): prove device ownership by authenticating ANY existing wallet.
        // Try-all check (no login), ticking the login error counter, clamped at MAX_LOGIN so it stops at the
        // wipe threshold instead of running past it.
        ret = VerifyOwnershipPasswordTryAll(&accountIndex, SecretCacheGetPassword(), MAX_LOGIN_PASSWORD_ERROR_COUNT);
        // Ownership must be proven via a DIFFERENT wallet than the one being reset. If the entered password
        // matches the reset wallet ITSELF (g_forgetResetIndex, resolved at the mnemonic-verify step), reject the
        // proof. Unreachable in normal use (unique passwords mean only its own password maps to its index) —
        // deliberate belt-and-suspenders.
        if (ret == SUCCESS_CODE && accountIndex == g_forgetResetIndex) {
            ret = ERR_KEYSTORE_PASSWORD_ERR;
        }
    } else {
        ret = VerifyCurrentAccountPassword(SecretCacheGetPassword());
    }

    // gen-2 forget-pass ONLY: ownership proven via another wallet -> arm provision-recovery on THAT matched
    // wallet for the upcoming re-provision (CreateNewAccount of the forgotten wallet).
    if (ret == SUCCESS_CODE && *param == SIG_FORGET_PASSWORD_PROVE_OWNERSHIP && GetSeGen() == SE_GEN_2) {
        SE_ArmProvisionRecovery(accountIndex, SecretCacheGetPassword());
    }

    // gen-2 add-wallet ONLY: the existing wallet is authenticated here. Capture its index + passcode into the
    // dedicated provision-recovery holder while both are valid (the secret cache is wiped right after this by
    // the add-wallet navigation), for the upcoming SetNewKeyPieceToSE. gen-1 has nothing to recover and no
    // reason to retain the passcode.
    if (ret == SUCCESS_CODE && *param == DEVICE_SETTING_ADD_WALLET && GetSeGen() == SE_GEN_2) {
        SE_ArmProvisionRecovery(GetCurrentAccountIndex(), SecretCacheGetPassword());
    }

    if (ret == SUCCESS_CODE && SIG_LOCK_VIEW_VERIFY_PIN == *param && firstVerify && ModelGetPassphraseQuickAccess()) {
        *param = SIG_LOCK_VIEW_SCREEN_ON_VERIFY_PASSPHRASE;
        firstVerify = false;
    }

    // some scene would need clear secret after check
    if (*param != SIG_SETTING_CHANGE_PASSWORD &&
            *param != SIG_SETTING_WRITE_PASSPHRASE &&
            *param != SIG_LOCK_VIEW_SCREEN_ON_VERIFY_PASSPHRASE &&
            *param != SIG_FINGER_SET_SIGN_TRANSITIONS &&
            *param != SIG_FINGER_REGISTER_ADD_SUCCESS &&
            *param != SIG_SIGN_TRANSACTION_WITH_PASSWORD &&
            *param != SIG_SETUP_RSA_PRIVATE_KEY_WITH_PASSWORD &&
            *param != SIG_MULTISIG_WALLET_IMPORT_VERIFY_PASSWORD &&
            *param != SIG_MULTISIG_WALLET_DELETE_VERIFY_PASSWORD &&
            *param != SIG_HARDWARE_CALL_DERIVE_PUBKEY &&
            *param != SIG_ZCASH_BONSAI_KEY_WITH_PASSWORD &&
            *param != SIG_ZCASH_TESTNET_UFVK_WITH_PASSWORD &&
            *param != SIG_INIT_CONNECT_USB &&
            // forget-pass prove-ownership: the user already entered the seed; clearing it here would blank the
            // mnemonic before the upcoming re-save (it would fail with "mnemonic error"). The other wallet's PIN
            // we just verified is already captured in the dedicated provision-recovery holder; the forget-pass
            // DeInit clears the cache.
            *param != SIG_FORGET_PASSWORD_PROVE_OWNERSHIP &&
            !strnlen_s(SecretCacheGetPassphrase(), PASSPHRASE_MAX_LEN) &&
            !GuiCheckIfViewOpened(&g_createWalletView) &&
            !ModelGetPassphraseQuickAccess()) {
        ClearSecretCache();
    }
#ifdef CYPHERPUNK_VERSION
    if (ret == SUCCESS_CODE && *param == SIG_ZCASH_TESTNET_UFVK_WITH_PASSWORD) {
        ModelSetupZcashTestnetUFVK(enable);
        return ret;
    }
#endif
    SetLockScreen(enable);
    if (ret == SUCCESS_CODE) {
        ModelVerifyPassSuccess(param);
    } else if (ret == ERR_KEYSTORE_PASSWORD_ERR) {
        ModelVerifyPassFailed(param);
    } else {
        ModelAbortWallet(ret, 0xFF, false);
    }
    return ret;
}

// get wallet amount
static int32_t ModeGetAccount(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    static uint8_t walletAmount;
    int32_t ret;

    ret = GetExistAccountNum(&walletAmount);
    if (ret != SUCCESS_CODE) {
        walletAmount = 0xFF;
    }
    GuiApiEmitSignal(SIG_INIT_GET_ACCOUNT_NUMBER, &walletAmount, sizeof(walletAmount));
    SetLockScreen(enable);
    return SUCCESS_CODE;
}

// get wallet desc
static int32_t ModeGetWalletDesc(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    static WalletDesc_t wallet;
    if (GetCurrentAccountIndex() > 2) {
        SetLockScreen(enable);
        return SUCCESS_CODE;
    }
    wallet.iconIndex = GetWalletIconIndex();
    strcpy_s(wallet.name, WALLET_NAME_MAX_LEN + 1, GetWalletName());
    GuiApiEmitSignal(SIG_INIT_GET_CURRENT_WALLET_DESC, &wallet, sizeof(wallet));
    SetLockScreen(enable);
    return SUCCESS_CODE;
}

// stop/start qr decode
static int32_t ModeControlQrDecode(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    bool *en = (bool *)inData;
#ifndef COMPILE_SIMULATOR
    UserDelay(100);
    if (en != NULL && *en) {
        PubValueMsg(QRDECODE_MSG_START, 0);
    } else {
        PubValueMsg(QRDECODE_MSG_STOP, 0);
    }
#else
    if (en != NULL && *en) {
        read_qrcode();
    }
#endif
    SetLockScreen(enable);
    return SUCCESS_CODE;
}

static int32_t ModelWriteLastLockDeviceTime(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);

    uint32_t time = *(uint32_t *)inData;
    SetLastLockDeviceTime(time);

    SetLockScreen(enable);
    return SUCCESS_CODE;
}

static int32_t ModelCopySdCardOta(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
#ifndef COMPILE_SIMULATOR
    static uint8_t walletAmount;
    SetPageLockScreen(false);
    int32_t ret = FatfsFileCopy(SD_CARD_OTA_FILE_PATH, INTERNAL_STORAGE_OTA_FILE_PATH);
    if (ret == SUCCESS_CODE) {
        GetExistAccountNum(&walletAmount);
        if (walletAmount == 0) {
            SetSetupStep(4);
            SaveDeviceSettings();
        }
        NVIC_SystemReset();
    } else {
        SetPageLockScreen(true);
        GuiApiEmitSignal(SIG_INIT_SD_CARD_OTA_COPY_FAIL, NULL, 0);
    }
#else
    GuiApiEmitSignal(SIG_INIT_SD_CARD_OTA_COPY_FAIL, NULL, 0);
#endif
    return SUCCESS_CODE;
}

#ifdef CYPHERPUNK_VERSION
static bool CheckNeedDelay(ViewType viewType)
{
    return viewType == ZcashTx;
}
#endif

static int32_t ModelUpdateBoot(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
#ifdef BUILD_PRODUCTION
    osDelay(1000);
    SetPageLockScreen(false);
    int32_t ret = UpdateBootFromFlash();
    SetPageLockScreen(true);
    if (ret == SUCCESS_CODE) {
        NVIC_SystemReset();
        GuiApiEmitSignal(SIG_BOOT_UPDATE_SUCCESS, NULL, 0);
    } else {
        GuiApiEmitSignal(SIG_BOOT_UPDATE_FAIL, NULL, 0);
    }
#else
    GuiApiEmitSignal(SIG_BOOT_UPDATE_SUCCESS, NULL, 0);
#endif
    return SUCCESS_CODE;
}

static PtrT_TransactionCheckResult g_checkResult = NULL;

static int32_t ModelCheckTransaction(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    GuiApiEmitSignal(SIG_SHOW_TRANSACTION_LOADING, NULL, 0);
    ViewType viewType = *((ViewType *)inData);
#ifdef CYPHERPUNK_VERSION
    if (CheckNeedDelay(viewType)) {
        UserDelay(100);
    }
#endif
    g_checkResult = CheckUrResult(viewType, false);
    if (g_checkResult != NULL && g_checkResult->error_code == 0) {
        GuiApiEmitSignal(SIG_TRANSACTION_CHECK_PASS, NULL, 0);
    } else {
        if (g_checkResult != NULL) {
            printf("transaction check fail, error code: %d, error message: %s\r\n",
                   (int)g_checkResult->error_code,
                   g_checkResult->error_message != NULL ? g_checkResult->error_message : "");
        }
        GuiApiEmitSignal(SIG_HIDE_TRANSACTION_LOADING, NULL, 0);
        GuiApiEmitSignal(SIG_TRANSACTION_CHECK_FAIL, g_checkResult, sizeof(*g_checkResult));
    }

    return SUCCESS_CODE;
}

static int32_t ModelTransactionCheckResultClear(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    if (g_checkResult != NULL) {
        free_TransactionCheckResult(g_checkResult);
        g_checkResult = NULL;
    }
    return SUCCESS_CODE;
}

static int32_t ModelParseTransaction(const void *indata, uint32_t inDataLen, BackgroundAsyncRunnable_t parseTransactionFunc)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    ReturnVoidPointerFunc func = (ReturnVoidPointerFunc)parseTransactionFunc;
    SetPageLockScreen(false);
    // There is no need to release here, the parsing results will be released when exiting the details page.
    TransactionParseResult_DisplayTx *parsedResult = (TransactionParseResult_DisplayTx *)func();
    if (parsedResult != NULL && parsedResult->error_code == 0 && parsedResult->data != NULL) {
        GuiApiEmitSignal(SIG_TRANSACTION_PARSE_SUCCESS, parsedResult, sizeof(parsedResult));
    } else {
        GuiApiEmitSignal(SIG_TRANSACTION_PARSE_FAIL, parsedResult, sizeof(parsedResult));
    }
    GuiApiEmitSignal(SIG_HIDE_TRANSACTION_LOADING, NULL, 0);
    // Parsing can exceed the lock timeout, so restart it before re-enabling auto-lock.
    ClearLockScreenTime();
    SetPageLockScreen(true);
    return SUCCESS_CODE;
}

static const uint8_t APP_END_MAGIC_NUMBER[] = {'m', 'h', '1', '9', '0', '3', 'a', 'p', 'p', 'e', 'n', 'd'};

uint32_t BinarySearchLastNonFFSector(void)
{
    size_t APP_END_MAGIC_NUMBER_SIZE = sizeof(APP_END_MAGIC_NUMBER);
    uint8_t *buffer = SRAM_MALLOC(SECTOR_SIZE);
    if (buffer == NULL) {
        return UINT32_MAX;
    }
    uint32_t startIndex = (APP_CHECK_START_ADDR - APP_ADDR) / SECTOR_SIZE;
    uint32_t endIndex = (APP_END_ADDR - APP_ADDR) / SECTOR_SIZE;

    uint8_t percent = 1;
    GuiApiEmitSignal(SIG_SETTING_CHECKSUM_PERCENT, &percent, sizeof(percent));

    for (int i = startIndex + 1; i < endIndex; i++) {
        if (g_stopCalChecksum == true) {
            SRAM_FREE(buffer);
            return SUCCESS_CODE;
        }
        memcpy_s(buffer, SECTOR_SIZE, (uint32_t *)(APP_ADDR + i * SECTOR_SIZE), SECTOR_SIZE);
        if ((i - startIndex) % 200 == 0) {
            percent++;
            GuiApiEmitSignal(SIG_SETTING_CHECKSUM_PERCENT, &percent, sizeof(percent));
        }
        if (memcmp(buffer, APP_END_MAGIC_NUMBER, APP_END_MAGIC_NUMBER_SIZE) == 0) {
            if (CheckAllFF(&buffer[APP_END_MAGIC_NUMBER_SIZE], SECTOR_SIZE - APP_END_MAGIC_NUMBER_SIZE)) {
                SRAM_FREE(buffer);
                return i;
            }
        }
    }
    SRAM_FREE(buffer);
    return -1;
}

static int32_t ModelCalculateCheckSum(const void *indata, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
#ifndef COMPILE_SIMULATOR
    g_stopCalChecksum = false;
    uint8_t buffer[4096] = {0};
    uint8_t hash[32] = {0};
    int num = BinarySearchLastNonFFSector();
    if (num <= 0) {
        SetPageLockScreen(true);
        return ERR_GENERAL_FAIL;
    }
    if (g_stopCalChecksum == true) {
        return SUCCESS_CODE;
    }
    struct sha256_ctx ctx;
    sha256_init(&ctx);
    uint8_t percent = 0;
    for (int i = 0; i <= num; i++) {
        if (g_stopCalChecksum == true) {
            return SUCCESS_CODE;
        }
        memset_s(buffer, SECTOR_SIZE, 0, SECTOR_SIZE);
        memcpy_s(buffer, sizeof(buffer), (uint32_t *)(APP_ADDR + i * SECTOR_SIZE), SECTOR_SIZE);
        sha256_update(&ctx, buffer, SECTOR_SIZE);
        if (percent != i * 100 / num) {
            percent = i * 100 / num;
            if (percent != 100 && percent >= 10) {
                GuiApiEmitSignal(SIG_SETTING_CHECKSUM_PERCENT, &percent, sizeof(percent));
            }
        }
    }
    sha256_done(&ctx, (struct sha256 *)hash);
    memset_s(buffer, SECTOR_SIZE, 0, SECTOR_SIZE);
    percent = 100;
    SetPageLockScreen(true);
    SecretCacheSetChecksum(hash);
    GuiApiEmitSignal(SIG_SETTING_CHECKSUM_PERCENT, &percent, sizeof(percent));
#else
    uint8_t percent = 100;
    char *hash = "131b3a1e9314ba076f8e459a1c4c6713eeb38862f3eb6f9371360aa234cdde1f";
    SecretCacheSetChecksum(hash);
    GuiEmitSignal(SIG_SETTING_CHECKSUM_PERCENT, &percent, sizeof(percent));
#endif
    return SUCCESS_CODE;
}

#define FATFS_SHA256_BUFFER_SIZE 4096

static int32_t ModelCalculateBinSha256(const void *indata, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    uint8_t percent;
#ifndef COMPILE_SIMULATOR
    g_stopCalChecksum = false;
    FIL fp;
    bool fileOpened = false;
    uint8_t *data = NULL;
    uint32_t fileSize, actualSize, copyOffset, totalSize = 0;
    uint8_t oldPercent = 0;
    FRESULT res;
    struct sha256_ctx ctx;
    sha256_init(&ctx);
    unsigned char hash[32];
    do {
        res = f_open(&fp, SD_CARD_OTA_BIN_PATH, FA_OPEN_EXISTING | FA_READ);
        if (res) {
            break;
        }
        fileOpened = true;
        fileSize = f_size(&fp);
        if (fileSize == 0) {
            res = FR_INT_ERR;
            break;
        }
        data = SRAM_MALLOC(FATFS_SHA256_BUFFER_SIZE);
        if (data == NULL) {
            res = FR_NOT_ENOUGH_CORE;
            break;
        }
        for (copyOffset = 0; copyOffset < fileSize; copyOffset += actualSize) {
            if (!SdCardInsert() || (g_stopCalChecksum == true)) {
                res = ERR_GENERAL_FAIL;
                break;
            }

            res = f_read(&fp, data, FATFS_SHA256_BUFFER_SIZE, &actualSize);
            if (res) {
                FatfsError(res);
                break;
            }
            if (actualSize == 0 || actualSize > fileSize - totalSize) {
                res = FR_INT_ERR;
                break;
            }
            sha256_update(&ctx, data, actualSize);
            totalSize += actualSize;

            uint8_t percent = (uint64_t)totalSize * 100 / fileSize;
            if (oldPercent != percent) {
                printf("==========copy %d%%==========\n", percent);
                oldPercent = percent;
                if (percent != 100 && percent >= 2) {
                    GuiApiEmitSignal(SIG_SETTING_SHA256_PERCENT, &percent, sizeof(percent));
                }
            }
        }
    } while (0);

    if (res == FR_OK) {
        sha256_done(&ctx, (struct sha256 *)hash);
        for (int i = 0; i < sizeof(hash); i++) {
            printf("%02x", hash[i]);
        }
        SecretCacheSetChecksum(hash);
        percent = 100;
        GuiApiEmitSignal(SIG_SETTING_SHA256_PERCENT, &percent, sizeof(percent));
    } else {
        GuiApiEmitSignal(SIG_SETTING_SHA256_PERCENT_ERROR, NULL, 0);
    }
    SRAM_FREE(data);
    if (fileOpened) {
        f_close(&fp);
    }
    SetPageLockScreen(true);
#else
    percent = 100;
    char *hash = "131b3a1e9314ba076f8e459a1c4c6713eeb38862f3eb6f9371360aa234cdde1f";
    SecretCacheSetChecksum(hash);
    GuiEmitSignal(SIG_SETTING_SHA256_PERCENT, &percent, sizeof(percent));
#endif
    return SUCCESS_CODE;
}

bool ModelGetPassphraseQuickAccess(void)
{
#ifdef COMPILE_SIMULATOR
    return false;
#else
    if (PassphraseExist(GetCurrentAccountIndex()) == false && GetPassphraseQuickAccess() == true && GetPassphraseMark() == true) {
        return true;
    } else {
        return false;
    }
#endif
}

static int32_t ModelFormatMicroSd(const void *indata, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    int ret = FormatSdFatfs();
    if (ret != SUCCESS_CODE) {
        GuiApiEmitSignal(SIG_SETTING_MICRO_CARD_FORMAT_FAILED, NULL, 0);
    } else {
        GuiApiEmitSignal(SIG_SETTING_MICRO_CARD_FORMAT_SUCCESS, NULL, 0);
    }
    SetPageLockScreen(true);

    return SUCCESS_CODE;
}

#ifdef WEB3_VERSION
static int32_t ModelRsaGenerateKeyPair(const void *inData, uint32_t inDataLen);

void GuiModelRsaGenerateKeyPair(bool allowGenerate)
{
    AsyncExecute(ModelRsaGenerateKeyPair, &allowGenerate, sizeof(allowGenerate));
}

static int32_t ModelRsaGenerateKeyPair(const void *inData, uint32_t inDataLen)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    bool allowGenerate = inData != NULL && inDataLen == sizeof(bool) && *(const bool *)inData;
    return RsaGenerateKeyPair(true, allowGenerate, NULL);
}

int32_t RsaGenerateKeyPair(bool needEmitSignal, bool allowGenerate, SimpleResponse_c_char **publicKeyOut)
{
    if (g_walletOperationAborted) {
        return ERR_GENERAL_FAIL;
    }
    if (publicKeyOut != NULL) {
        *publicKeyOut = NULL;
    }
    bool lockState = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    if (needEmitSignal) {
        bool loading = !allowGenerate;
        GuiApiEmitSignal(SIG_SETUP_RSA_PRIVATE_KEY_WITH_PASSWORD_START, &loading, sizeof(loading));
    }

    int32_t ret = SUCCESS_CODE;
    uint8_t seed[SEED_LEN] = {0};
    SimpleResponse_u8 *secret = NULL;
    SimpleResponse_c_char *publicKey = NULL;
    SimpleResponse_c_char *address = NULL;

    do {
        ret = LoadAndValidateArKey(SecretCacheGetPassword(), NULL, &publicKey);
        if (ret == SUCCESS_CODE) {
            break;
        }
        if (!ArKeyNeedsSetup(ret) || !allowGenerate) {
            break;
        }
        ret = GetAccountSeed(GetCurrentAccountIndex(), seed, SecretCacheGetPassword());
        CHECK_ERRCODE_BREAK("get account seed", ret);
        int seedLen = GetMnemonicType() == MNEMONIC_TYPE_BIP39 ? sizeof(seed) : GetCurrentAccountEntropyLen();
        secret = generate_arweave_secret(seed, seedLen);
        if (secret == NULL || secret->error_code != SUCCESS_CODE || secret->data == NULL) {
            ret = secret != NULL && secret->error_code != SUCCESS_CODE ? secret->error_code : ERR_GENERAL_FAIL;
            break;
        }

        ret = FlashWriteRsaPrimes(secret->data);
        CHECK_ERRCODE_BREAK("flash write rsa primes", ret);

        if (needEmitSignal) {
            GuiApiEmitSignal(SIG_SETUP_RSA_PRIVATE_KEY_GENERATE_ADDRESS, NULL, 0);
        }

        ret = LoadAndValidateArKey(SecretCacheGetPassword(), NULL, &publicKey);
        CHECK_ERRCODE_BREAK("validate AR key", ret);

        RecalculateManageWalletState();
    } while (0);

    if (ret == SUCCESS_CODE && needEmitSignal) {
        address = arweave_get_address(publicKey->data);
        if (address == NULL || address->error_code != SUCCESS_CODE || address->data == NULL ||
                strnlen_s(address->data, 44) != 43) {
            ret = ERR_GENERAL_FAIL;
        }
    }
    if (ret == SUCCESS_CODE && publicKeyOut != NULL) {
        *publicKeyOut = publicKey;
        publicKey = NULL;
    }
    if (publicKey != NULL) {
        free_simple_response_c_char(publicKey);
    }
    memset_s(seed, sizeof(seed), 0, sizeof(seed));
    if (secret != NULL) {
        if (secret->error_code == SUCCESS_CODE && secret->data != NULL) {
            memset_s(secret->data, SPI_FLASH_RSA_ORIGIN_DATA_SIZE, 0, SPI_FLASH_RSA_ORIGIN_DATA_SIZE);
        }
        free_simple_response_u8(secret);
    }
    SetLockScreen(lockState);
    ClearLockScreenTime();
    if (needEmitSignal) {
        if (ret == SUCCESS_CODE) {
            GuiApiEmitSignal(SIG_SETUP_RSA_PRIVATE_KEY_WITH_PASSWORD_PASS, address->data, 44);
        } else {
            GuiApiEmitSignal(SIG_SETUP_RSA_PRIVATE_KEY_WRITE_FAIL, &ret, sizeof(ret));
        }
        GuiApiEmitSignal(SIG_SETUP_RSA_PRIVATE_KEY_HIDE_LOADING, NULL, 0);
    }
    if (address != NULL) {
        free_simple_response_c_char(address);
    }
    return ret;
}
#endif
