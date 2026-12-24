#ifndef BTC_ONLY
#include "define.h"
#include "gui_near.h"
#include "rust.h"
#include "account_manager.h"
#include "secret_cache.h"
#include "gui_chain.h"
#include "gui_chain_components.h"
#include "keystore.h"
#include "user_memory.h"

#define NEAR_COMPONENT_WIDTH 408

static URParseResult *g_urResult = NULL;
static URParseMultiResult *g_urMultiResult = NULL;
static void *g_parseResult = NULL;
static bool g_isMulti = false;

#define CHECK_FREE_PARSE_RESULT(result)                                           \
    if (result != NULL)                                                           \
    {                                                                             \
        free_TransactionParseResult_DisplayNearTx(g_parseResult);                 \
        g_parseResult = NULL;                                                     \
    }

void GuiSetNearUrData(URParseResult *urResult, URParseMultiResult *urMultiResult, bool multi)
{
    g_urResult = urResult;
    g_urMultiResult = urMultiResult;
    g_isMulti = multi;
}

void *GuiGetNearData(void)
{
    CHECK_FREE_PARSE_RESULT(g_parseResult);
    void *data = g_isMulti ? g_urMultiResult->data : g_urResult->data;
    do {
        PtrT_TransactionParseResult_DisplayNearTx parseResult = near_parse_tx(data);
        CHECK_CHAIN_BREAK(parseResult);
        g_parseResult = (void *)parseResult;
    } while (0);
    return g_parseResult;
}

PtrT_TransactionCheckResult GuiGetNearCheckResult(void)
{
    uint8_t mfp[4];
    void *data = g_isMulti ? g_urMultiResult->data : g_urResult->data;
    GetMasterFingerPrint(mfp);
    return near_check(data, mfp, sizeof(mfp));
}

void FreeNearMemory(void)
{
    CHECK_FREE_UR_RESULT(g_urResult, false);
    CHECK_FREE_UR_RESULT(g_urMultiResult, true);
    CHECK_FREE_PARSE_RESULT(g_parseResult);
}

UREncodeResult *GuiGetNearSignQrCodeData(void)
{
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    UREncodeResult *encodeResult = NULL;
    void *data = g_isMulti ? g_urMultiResult->data : g_urResult->data;
    uint8_t seed[SEED_LEN];
    int ret = 0;

    do {
        ret = GetAccountSeed(GetCurrentAccountIndex(), seed, SecretCacheGetPassword());
        if (ret != SUCCESS_CODE) {
            break;
        }
        encodeResult = near_sign_tx(data, seed, GetCurrentAccountSeedLen());
        CHECK_CHAIN_BREAK(encodeResult);
    } while (0);
    memset_s(seed, sizeof(seed), 0, sizeof(seed));
    ClearSecretCache();
    SetLockScreen(enable);
    return encodeResult;
}

static lv_obj_t *AppendNearField(lv_obj_t *parent, lv_obj_t *lastView, const char *title, const char *value, bool twoLine)
{
    if (value == NULL || value[0] == '\0') {
        return lastView;
    }
    lv_obj_t *view = twoLine ? CreateSingleInfoTwoLineView(parent, (char *)title, (char *)value)
                             : CreateSingleInfoView(parent, (char *)title, (char *)value);
    if (lastView == NULL) {
        lv_obj_align(view, LV_ALIGN_TOP_LEFT, 0, 0);
    } else {
        GuiAlignToPrevObj(view, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 12);
    }
    return view;
}

void GuiNearTxOverview(lv_obj_t *parent, void *totalData)
{
    DisplayNearTx *txData = (DisplayNearTx *)totalData;
    lv_obj_set_size(parent, NEAR_COMPONENT_WIDTH, 444);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_CLICKABLE);
    lv_obj_clear_flag(parent, LV_OBJ_FLAG_SCROLL_ELASTIC);

    lv_obj_t *lastView = NULL;
    if (txData->is_fallback) {
        lastView = AppendNearField(parent, lastView, "Action Type", "Unknown", false);
        lastView = AppendNearField(parent, lastView, "Raw Hash", txData->raw_hash, true);
        return;
    }

    lastView = AppendNearField(parent, lastView, "Signer", txData->signer, true);
    lastView = AppendNearField(parent, lastView, "Receiver", txData->receiver, true);
    lastView = AppendNearField(parent, lastView, "Action Type", txData->action_type, false);
    lastView = AppendNearField(parent, lastView, "Amount", txData->amount, false);
    lastView = AppendNearField(parent, lastView, "Method", txData->method, false);
    lastView = AppendNearField(parent, lastView, "Deposit", txData->deposit, false);
    AppendNearField(parent, lastView, "Gas", txData->gas, false);
}

void GuiNearTxDetails(lv_obj_t *parent, void *totalData)
{
    DisplayNearTx *txData = (DisplayNearTx *)totalData;
    lv_obj_clear_flag(parent, LV_OBJ_FLAG_SCROLL_ELASTIC);
    lv_obj_set_size(parent, NEAR_COMPONENT_WIDTH, 444);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_SCROLLABLE);

    lv_obj_t *container = CreateContentContainer(parent, NEAR_COMPONENT_WIDTH, 444);
    lv_obj_align(container, LV_ALIGN_TOP_LEFT, 0, 0);
    lv_obj_add_flag(container, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(container, LV_OBJ_FLAG_CLICKABLE);

    lv_obj_t *detailLabel = GuiCreateIllustrateLabel(container, txData->detail != NULL ? txData->detail : "");
    lv_obj_set_width(detailLabel, 360);
    lv_obj_align(detailLabel, LV_ALIGN_TOP_LEFT, 24, 16);
    lv_obj_set_style_pad_bottom(detailLabel, 16, LV_PART_MAIN);
}
#endif
