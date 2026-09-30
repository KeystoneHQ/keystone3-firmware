#ifdef CYPHERPUNK_VERSION

#include "zcash_multi_sig_wallet_manager.h"

#include <stdio.h>
#include <string.h>

#include "account_manager.h"
#include "assert.h"
#include "cjson/cJSON.h"
#include "define.h"
#include "drv_gd25qxx.h"
#include "err_code.h"
#include "flash_address.h"
// For `GetNetworkType`, which decides whether a stored wallet is one this session can
// use. `account_public_info.c` and `account_manager.c` reach for it for the same reason.
#include "gui_home_widgets.h"
#include "keystore.h"
#include "librust_c.h"
#include "log_print.h"
#include "se_manager.h"
#include "sha256.h"
#include "user_memory.h"
#include "user_utils.h"

/// A cypherpunk image stores only Zcash multi-sig wallets in this region — the Bitcoin
/// manager that otherwise owns it is a BTC-only file and is not linked here — so the
/// schema is Zcash’s own rather than a reinterpretation of Bitcoin’s.
static const char g_zcashMultiSigInfoVersion[] = "1.0.0";

static ZcashMultiSigWalletItem_t g_wallets[MAX_ZCASH_MULTI_SIG_WALLET_NUMBER];
static int g_walletCount = 0;
/// A wallet held for this session only, sitting one past the stored ones. Kept beside
/// the array rather than in it so that everything walking `g_walletCount` — the flash
/// serialization, the room check, the duplicate check — stays blind to it.
static ZcashMultiSigWalletItem_t g_sessionWallet;
static bool g_hasSessionWallet = false;
/// Which wallet the Zcash screens are acting on, or -1 for none.
static int g_currentWallet = -1;
/// The parsed form of `g_currentWallet`, built lazily and dropped whenever the selection
/// or the list changes.
static ZcashMultiSigWallet *g_currentHandle = NULL;

static uint32_t WalletFlashAddress(uint8_t accountIndex)
{
    return SPI_FLASH_ADDR_USER1_MULTI_SIG_DATA + accountIndex * SPI_FLASH_ADDR_EACH_SIZE;
}

static void DropCurrentHandle(void)
{
    if (g_currentHandle != NULL) {
        free_zcash_multi_sig_wallet(g_currentHandle);
        g_currentHandle = NULL;
    }
}

static void FreeItem(ZcashMultiSigWalletItem_t *item)
{
    SRAM_FREE(item->name);
    SRAM_FREE(item->descriptor);
    item->name = NULL;
    item->descriptor = NULL;
}

static char *DupString(const char *value)
{
    size_t len = strnlen(value, ZCASH_MULTI_SIG_DESCRIPTOR_MAX_LEN);
    char *copy = SRAM_MALLOC(len + 1);
    memcpy(copy, value, len);
    copy[len] = '\0';
    return copy;
}

static void DropSessionWallet(void)
{
    if (!g_hasSessionWallet) {
        return;
    }
    FreeItem(&g_sessionWallet);
    g_hasSessionWallet = false;
    DropCurrentHandle();
}

/// Serializes the wallet list and persists it, secure-element hash first.
///
/// Returns `SUCCESS_CODE`, or an error having written nothing — in which case the
/// caller must undo whatever it changed in `g_wallets`, since flash still holds the
/// previous list.
static int32_t SaveToFlash(uint8_t accountIndex)
{
    ASSERT(accountIndex < 3);
    uint32_t addr = WalletFlashAddress(accountIndex);

    cJSON *rootJson = cJSON_CreateObject();
    cJSON_AddItemToObject(rootJson, "version", cJSON_CreateString(g_zcashMultiSigInfoVersion));
    cJSON *walletList = cJSON_CreateArray();
    for (int i = 0; i < g_walletCount; i++) {
        cJSON *item = cJSON_CreateObject();
        cJSON_AddNumberToObject(item, "order", g_wallets[i].order);
        cJSON_AddStringToObject(item, "name", g_wallets[i].name);
        cJSON_AddStringToObject(item, "descriptor", g_wallets[i].descriptor);
        cJSON_AddNumberToObject(item, "network", (int)g_wallets[i].network);
        cJSON_AddBoolToObject(item, "passphrase", g_wallets[i].passphrase);
        cJSON_AddItemToArray(walletList, item);
    }
    cJSON_AddItemToObject(rootJson, "zcash_multi_sig_wallet_list", walletList);

    char *retStr = cJSON_PrintBuffered(rootJson, SPI_FLASH_SIZE_USER1_MULTI_SIG_DATA - 4, false);
    cJSON_Delete(rootJson);

    uint32_t size = strlen(retStr);
    // `MAX_ZCASH_MULTI_SIG_WALLET_NUMBER` descriptors at
    // `ZCASH_MULTI_SIG_DESCRIPTOR_MAX_LEN` are several times this region, so the count
    // limit does not bound the list — a few long descriptors reach the ceiling first.
    // Refusing the write leaves the stored list intact and lets the caller say so;
    // asserting here would reset the device instead.
    if (size >= SPI_FLASH_SIZE_USER1_MULTI_SIG_DATA - 4) {
        printf("zcash multisig wallet list needs %lu bytes, region holds %lu\r\n",
               (unsigned long)size,
               (unsigned long)(SPI_FLASH_SIZE_USER1_MULTI_SIG_DATA - 4));
        EXT_FREE(retStr);
        return ERR_MULTISIG_WALLET_NO_ROOM;
    }

    // The secure element hash goes first, and nothing is erased until it
    // lands. Writing flash first leaves a window where the region holds a list
    // the stored hash does not cover, and `ZcashMultiSigWalletLoad` cannot tell
    // that from tampering. Failing here instead leaves the previous list and
    // its matching hash both untouched.
    uint8_t hash[32];
    sha256((struct sha256 *)hash, retStr, size);
    int32_t hashRet = SetMultisigDataHash(accountIndex, hash);
    CLEAR_ARRAY(hash);
    if (hashRet != SUCCESS_CODE) {
        printf("set zcash multisig hash failed, not writing wallets\r\n");
        EXT_FREE(retStr);
        return hashRet;
    }

    for (uint32_t eraseAddr = addr;
            eraseAddr < addr + SPI_FLASH_SIZE_USER1_MULTI_SIG_DATA;
            eraseAddr += GD25QXX_SECTOR_SIZE) {
        Gd25FlashSectorErase(eraseAddr);
    }
    Gd25FlashWriteBuffer(addr, (uint8_t *)&size, sizeof(size));
    int len = Gd25FlashWriteBuffer(addr + 4, (uint8_t *)retStr, size);
    ASSERT(len == size);
    EXT_FREE(retStr);
    return SUCCESS_CODE;
}

int32_t ZcashMultiSigWalletLoad(uint8_t accountIndex)
{
    ASSERT(accountIndex < 3);
    ZcashMultiSigWalletFree();

    uint32_t addr = WalletFlashAddress(accountIndex);
    uint32_t size = 0;
    int32_t ret = Gd25FlashReadBuffer(addr, (uint8_t *)&size, sizeof(size));
    ASSERT(ret == 4);
    // An erased or never-written region simply means no wallets yet.
    if (size == 0xffffffff || size == 0 || size >= SPI_FLASH_SIZE_USER1_MULTI_SIG_DATA - 4) {
        return SUCCESS_CODE;
    }

    char *jsonString = SRAM_MALLOC(size + 1);
    ret = Gd25FlashReadBuffer(addr + 4, (uint8_t *)jsonString, size);
    ASSERT(ret == size);
    jsonString[size] = '\0';

#ifndef COMPILE_SIMULATOR
    uint8_t hash[32];
    sha256((struct sha256 *)hash, jsonString, size);
    bool matches = VerifyMultisigWalletDataHash(accountIndex, hash);
    CLEAR_ARRAY(hash);
    if (!matches) {
        // Same answer as an erased region or unparseable JSON a few lines
        // either side of here: there are no wallets we can trust. Returning an
        // error instead propagates out of `AccountPublicInfoSwitch` and blocks
        // logging in to this account at all — for what an interrupted save
        // produces as readily as tampering does. The data is still never used.
        printf("zcash multisig hash mismatch, ignoring stored wallets\r\n");
        SRAM_FREE(jsonString);
        return SUCCESS_CODE;
    }
#endif

    cJSON *rootJson = cJSON_Parse(jsonString);
    SRAM_FREE(jsonString);
    if (rootJson == NULL) {
        return SUCCESS_CODE;
    }

    cJSON *walletList = cJSON_GetObjectItem(rootJson, "zcash_multi_sig_wallet_list");
    if (walletList != NULL) {
        int count = cJSON_GetArraySize(walletList);
        char *strCache = SRAM_MALLOC(ZCASH_MULTI_SIG_DESCRIPTOR_MAX_LEN);
        for (int i = 0; i < count && g_walletCount < MAX_ZCASH_MULTI_SIG_WALLET_NUMBER; i++) {
            cJSON *wallet = cJSON_GetArrayItem(walletList, i);
            cJSON *order = cJSON_GetObjectItem(wallet, "order");
            cJSON *network = cJSON_GetObjectItem(wallet, "network");
            cJSON *passphrase = cJSON_GetObjectItem(wallet, "passphrase");

            GetStringValue(wallet, "name", strCache, ZCASH_MULTI_SIG_DESCRIPTOR_MAX_LEN);
            g_wallets[g_walletCount].name = DupString(strCache);
            GetStringValue(wallet, "descriptor", strCache, ZCASH_MULTI_SIG_DESCRIPTOR_MAX_LEN);
            g_wallets[g_walletCount].descriptor = DupString(strCache);
            g_wallets[g_walletCount].order = order == NULL ? g_walletCount : order->valueint;
            g_wallets[g_walletCount].network =
                network != NULL && network->valueint == TestNet ? TestNet : MainNet;
            // Absent in lists written before this field existed, which were necessarily
            // imported without a passphrase — that flow could not reach the import screen.
            g_wallets[g_walletCount].passphrase =
                passphrase != NULL && cJSON_IsTrue(passphrase);
            g_walletCount++;
        }
        SRAM_FREE(strCache);
    }
    cJSON_Delete(rootJson);

    if (g_walletCount > 0) {
        g_currentWallet = 0;
    }
    return SUCCESS_CODE;
}

ZcashMultiSigWalletItem_t *ZcashMultiSigWalletAdd(const char *name, const char *descriptor,
        NetworkType network, int32_t *error)
{
    int32_t ignored = SUCCESS_CODE;
    if (error == NULL) {
        error = &ignored;
    }
    *error = SUCCESS_CODE;

    if (name == NULL || descriptor == NULL) {
        *error = ERR_MULTISIG_WALLET_CONFIG_INVALID;
        return NULL;
    }
    if (g_walletCount >= MAX_ZCASH_MULTI_SIG_WALLET_NUMBER) {
        *error = ERR_MULTISIG_WALLET_NO_ROOM;
        return NULL;
    }
    // Reject anything that is not a wallet we could actually use, so the list cannot
    // fill up with entries that fail only later, on the signing screen.
    if (!is_zcash_multi_sig_wallet_descriptor((PtrString)descriptor, network)) {
        *error = ERR_MULTISIG_WALLET_CONFIG_INVALID;
        return NULL;
    }
    if (ZcashMultiSigWalletByDescriptor(descriptor) != NULL) {
        *error = ERR_MULTISIG_WALLET_EXIST;
        return NULL;
    }

    g_wallets[g_walletCount].order = g_walletCount;
    g_wallets[g_walletCount].name = DupString(name);
    g_wallets[g_walletCount].descriptor = DupString(descriptor);
    g_wallets[g_walletCount].network = network;
    g_wallets[g_walletCount].passphrase = PassphraseExist(GetCurrentAccountIndex());
    g_walletCount++;

    // Flash still holds the previous list, so a failure here has to undo the append —
    // otherwise the wallet works until the next unlock and then silently vanishes.
    *error = SaveToFlash(GetCurrentAccountIndex());
    if (*error != SUCCESS_CODE) {
        g_walletCount--;
        FreeItem(&g_wallets[g_walletCount]);
        return NULL;
    }
    // The stored wallet takes the index the session one had, so a selection pointing at
    // it keeps pointing at the same wallet; `DropSessionWallet` drops the stale handle.
    if (g_hasSessionWallet && strcmp(g_sessionWallet.descriptor, descriptor) == 0) {
        DropSessionWallet();
    }
    if (g_currentWallet < 0) {
        ZcashMultiSigWalletSetCurrent(0);
    }
    return &g_wallets[g_walletCount - 1];
}

bool ZcashMultiSigWalletDelete(const char *descriptor)
{
    if (g_hasSessionWallet && strcmp(g_sessionWallet.descriptor, descriptor) == 0) {
        DropSessionWallet();
        if (g_currentWallet >= ZcashMultiSigWalletCount()) {
            g_currentWallet = g_walletCount > 0 ? 0 : -1;
        }
        return true;
    }
    for (int i = 0; i < g_walletCount; i++) {
        if (strcmp(g_wallets[i].descriptor, descriptor) != 0) {
            continue;
        }
        FreeItem(&g_wallets[i]);
        for (int j = i; j + 1 < g_walletCount; j++) {
            g_wallets[j] = g_wallets[j + 1];
            g_wallets[j].order = j;
        }
        g_walletCount--;
        DropCurrentHandle();
        if (g_currentWallet >= ZcashMultiSigWalletCount()) {
            g_currentWallet = ZcashMultiSigWalletCount() > 0 ? 0 : -1;
        }
        // A shorter list cannot outgrow the region, so this only fails if the secure
        // element does. The wallet is gone from this session either way; false says it
        // will be back after the next unlock, because flash still holds the old list.
        return SaveToFlash(GetCurrentAccountIndex()) == SUCCESS_CODE;
    }
    return false;
}

int ZcashMultiSigWalletCount(void)
{
    return g_walletCount + (g_hasSessionWallet ? 1 : 0);
}

int ZcashMultiSigWalletStoredCount(void)
{
    return g_walletCount;
}

ZcashMultiSigWalletItem_t *ZcashMultiSigWalletByIndex(int index)
{
    if (index < 0) {
        return NULL;
    }
    if (index == g_walletCount && g_hasSessionWallet) {
        return &g_sessionWallet;
    }
    if (index >= g_walletCount) {
        return NULL;
    }
    return &g_wallets[index];
}

bool ZcashMultiSigWalletIsForSession(const ZcashMultiSigWalletItem_t *item)
{
    return g_hasSessionWallet && item == &g_sessionWallet;
}

ZcashMultiSigWalletItem_t *ZcashMultiSigWalletAddForSession(const char *name,
        const char *descriptor, NetworkType network, int32_t *error)
{
    int32_t ignored = SUCCESS_CODE;
    if (error == NULL) {
        error = &ignored;
    }
    *error = SUCCESS_CODE;

    if (name == NULL || descriptor == NULL
            || !is_zcash_multi_sig_wallet_descriptor((PtrString)descriptor, network)) {
        *error = ERR_MULTISIG_WALLET_CONFIG_INVALID;
        return NULL;
    }
    // Storing it already covers this session, so offering to hold a second copy beside
    // the stored one would list the same wallet twice.
    if (ZcashMultiSigWalletByDescriptor(descriptor) != NULL) {
        *error = ERR_MULTISIG_WALLET_EXIST;
        return NULL;
    }

    DropSessionWallet();
    g_sessionWallet.order = g_walletCount;
    g_sessionWallet.name = DupString(name);
    g_sessionWallet.descriptor = DupString(descriptor);
    g_sessionWallet.network = network;
    g_sessionWallet.passphrase = PassphraseExist(GetCurrentAccountIndex());
    g_hasSessionWallet = true;

    // Nothing is written, so unlike `ZcashMultiSigWalletAdd` there is no failure to undo.
    if (g_currentWallet < 0) {
        ZcashMultiSigWalletSetCurrent(g_walletCount);
    }
    return &g_sessionWallet;
}

ZcashMultiSigWalletItem_t *ZcashMultiSigWalletUsableByIndex(int index)
{
    ZcashMultiSigWalletItem_t *item = ZcashMultiSigWalletByIndex(index);
    if (item == NULL || item->passphrase != PassphraseExist(GetCurrentAccountIndex())) {
        return NULL;
    }
    // A wallet on the other network derives addresses this device is not currently
    // showing and cannot be spent from while that is so. Listing it would offer the user
    // an address they must not use; trying it during a check would report a mismatch
    // against a wallet that was never a candidate.
    if (item->network != GetNetworkType(HOME_WALLET_CARD_ZEC)) {
        return NULL;
    }
    return item;
}

ZcashMultiSigWalletItem_t *ZcashMultiSigWalletByDescriptor(const char *descriptor)
{
    for (int i = 0; i < g_walletCount; i++) {
        if (strcmp(g_wallets[i].descriptor, descriptor) == 0) {
            return &g_wallets[i];
        }
    }
    return NULL;
}

ZcashMultiSigWalletItem_t *ZcashMultiSigWalletCurrent(void)
{
    return ZcashMultiSigWalletByIndex(g_currentWallet);
}

int ZcashMultiSigWalletCurrentIndex(void)
{
    return g_currentWallet;
}

void ZcashMultiSigWalletSetCurrent(int index)
{
    if (index == g_currentWallet) {
        return;
    }
    DropCurrentHandle();
    g_currentWallet = (index >= 0 && index < ZcashMultiSigWalletCount()) ? index : -1;
}

ZcashMultiSigWallet *ZcashMultiSigWalletCurrentHandle(void)
{
    ZcashMultiSigWalletItem_t *item = ZcashMultiSigWalletCurrent();
    if (item == NULL) {
        return NULL;
    }
    if (g_currentHandle == NULL) {
        // Null means the stored descriptor no longer parses, which `ZcashMultiSigWalletAdd`
        // rules out on the way in; callers treat it as “no wallet” either way.
        g_currentHandle = import_zcash_multi_sig_wallet(item->descriptor, item->name, "",
                          item->network);
    }
    return g_currentHandle;
}

void ZcashMultiSigWalletFree(void)
{
    DropSessionWallet();
    DropCurrentHandle();
    for (int i = 0; i < g_walletCount; i++) {
        FreeItem(&g_wallets[i]);
    }
    g_walletCount = 0;
    g_currentWallet = -1;
}

#endif /* CYPHERPUNK_VERSION */
