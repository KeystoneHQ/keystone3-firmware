#include "define.h"
#include "gui_chain_components.h"
#include "rust.h"
#include "keystore.h"
#include "gui_chain.h"
#include "screen_manager.h"
#include "account_public_info.h"
#include "account_manager.h"
#include "secret_cache.h"
#include "user_memory.h"

static bool g_isMulti = false;
static URParseResult *g_urResult = NULL;
static URParseMultiResult *g_urMultiResult = NULL;
static void *g_parseResult = NULL;
static bool g_isSignHashRequest = false;

static bool g_hashReviewDisplayed = false;

#define SUI_ACCOUNT_COUNT (XPUB_TYPE_SUI_9 - XPUB_TYPE_SUI_0 + 1)

static void GetSuiReviewKeys(uint8_t fingerprint[4], ExtendedPublicKey keys[SUI_ACCOUNT_COUNT])
{
    GetMasterFingerPrint(fingerprint);
    for (uint32_t i = 0; i < SUI_ACCOUNT_COUNT; i++) {
        ChainType chain = XPUB_TYPE_SUI_0 + i;
        keys[i].path = GetCurrentAccountPath(chain);
        keys[i].xpub = GetCurrentAccountPublicKey(chain);
    }
}

bool GuiSuiHashReviewReady(void)
{
    return g_isSignHashRequest && g_parseResult != NULL && g_hashReviewDisplayed;
}

void GuiSetSuiUrData(URParseResult *urResult, URParseMultiResult *urMultiResult, bool multi)
{
    g_hashReviewDisplayed = false;
    g_urResult = urResult;
    g_urMultiResult = urMultiResult;
    g_isMulti = multi;
}

#define CHECK_FREE_PARSE_RESULT(result)                                                                                   \
    do {                                                                                                                  \
        if (result != NULL) {                                                                                             \
            if (g_isSignHashRequest) {                                                                                    \
                free_TransactionParseResult_DisplaySuiSignMessageHash((PtrT_TransactionParseResult_DisplaySuiSignMessageHash)result); \
            } else {                                                                                                      \
                free_TransactionParseResult_DisplaySuiIntentMessage((PtrT_TransactionParseResult_DisplaySuiIntentMessage)result); \
            }                                                                                                             \
            result = NULL;                                                                                                \
        }                                                                                                                 \
    } while (0)

void *GuiGetSuiData(void)
{
    CHECK_FREE_PARSE_RESULT(g_parseResult);
    g_isSignHashRequest = false;
    void *data = g_isMulti ? g_urMultiResult->data : g_urResult->data;
    do {
        PtrT_TransactionParseResult_DisplaySuiIntentMessage parseResult = sui_parse_intent(data);
        CHECK_CHAIN_BREAK(parseResult);
        g_parseResult = (void *)parseResult;
    } while (0);
    return g_parseResult;
}

void *GuiGetSuiSignMessageHashData(void)
{
    CHECK_FREE_PARSE_RESULT(g_parseResult);
    g_hashReviewDisplayed = false;
    g_isSignHashRequest = true;
    uint8_t fingerprint[4];
    ExtendedPublicKey keys[SUI_ACCOUNT_COUNT];
    GetSuiReviewKeys(fingerprint, keys);
    void *data = g_isMulti ? g_urMultiResult->data : g_urResult->data;
    PtrT_TransactionParseResult_DisplaySuiSignMessageHash result = sui_parse_sign_message_hash(data, &fingerprint, keys, SUI_ACCOUNT_COUNT);
    if (result != NULL && result->error_code == 0) {
        g_parseResult = result;
    } else if (result != NULL) {
        free_TransactionParseResult_DisplaySuiSignMessageHash(result);
    }
    return g_parseResult;
}

PtrT_TransactionCheckResult GuiGetSuiCheckResult(void)
{
    uint8_t mfp[4];
    void *data = g_isMulti ? g_urMultiResult->data : g_urResult->data;
    GetMasterFingerPrint(mfp);
    return sui_check_request(data, mfp, sizeof(mfp));
}

PtrT_TransactionCheckResult GuiGetSuiSignHashCheckResult(void)
{
    uint8_t mfp[4];
    void *data = g_isMulti ? g_urMultiResult->data : g_urResult->data;
    ExtendedPublicKey keys[SUI_ACCOUNT_COUNT];
    GetSuiReviewKeys(mfp, keys);
    return sui_check_sign_hash_request(data, &mfp, keys, SUI_ACCOUNT_COUNT);
}

lv_obj_t *GuiCreateSuiAutoHeightContainer(lv_obj_t *parent, uint16_t width, uint16_t padding_x)
{
    lv_obj_t * container = GuiCreateContainerWithParent(parent, 408, LV_SIZE_CONTENT);
    GuiSetTransactionContainerStyle(container);
    lv_obj_set_style_pad_all(container, 0, LV_PART_MAIN);
    lv_obj_set_style_pad_top(container, padding_x, LV_PART_MAIN);
    lv_obj_set_style_pad_bottom(container, padding_x, LV_PART_MAIN);
    return container;
}
lv_obj_t* GuiCreateSuiNoticeCard(lv_obj_t* parent)
{
    lv_obj_t* card = GuiCreateSuiAutoHeightContainer(parent, 408, 24);
    GuiSetTransactionContainerStyle(card);
    lv_obj_set_style_bg_color(card, lv_color_hex(0xF55831), LV_PART_MAIN);
    lv_obj_set_style_radius(card, 8, LV_PART_MAIN);

    lv_obj_t* warningIcon = GuiCreateImg(card, &imgInfoOrange);
    lv_obj_align(warningIcon, LV_ALIGN_TOP_LEFT, 24, 0);

    lv_obj_t* title_label = GuiCreateTextLabel(card, "Notice");
    lv_obj_set_style_text_color(title_label, lv_color_hex(0xF55831), LV_PART_MAIN);
    lv_obj_align_to(title_label, warningIcon, LV_ALIGN_OUT_RIGHT_MID, 8, 0);

    lv_obj_t* content_label = GuiCreateIllustrateLabel(card, _("enable_blind_signing_hintbox_context"));
    lv_obj_set_style_text_color(content_label, lv_color_hex(0xFFFFFF), LV_PART_MAIN);
    lv_obj_set_width(content_label, lv_pct(90));
    lv_obj_align_to(content_label, warningIcon, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 8);

    return card;
}

lv_obj_t *GuiCreateLabelCard(lv_obj_t *parent, const char *title, const char *content)
{
    lv_obj_t *card = GuiCreateContainerWithParent(parent, 408, LV_SIZE_CONTENT);
    GuiSetTransactionFlexStyle(card, LV_FLEX_FLOW_ROW, 16);
    lv_obj_t *title_label = GuiCreateTextLabel(card, title);
    lv_obj_align_to(title_label, card, LV_ALIGN_OUT_TOP_LEFT, 24, 16);
    GuiSetTransactionTitleStyle(title_label);
    lv_obj_t *content_label = GuiCreateIllustrateLabel(card, content);
    lv_obj_align_to(content_label, title_label, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);
    return card;
}

lv_obj_t *GuiCreateSuiFromAddressCard(lv_obj_t *parent, const char *content)
{
    lv_obj_t *card = GuiCreateContainerWithParent(parent, 408, LV_SIZE_CONTENT);
    GuiSetTransactionFlexStyle(card, LV_FLEX_FLOW_COLUMN, 16);
    lv_obj_t *title_label = GuiCreateTextLabel(card, "From Address");
    lv_obj_align_to(title_label, card, LV_ALIGN_OUT_TOP_LEFT, 24, 16);
    GuiSetTransactionTitleStyle(title_label);
    lv_obj_t *content_label = GuiCreateIllustrateLabel(card, content);
    lv_obj_align_to(content_label, title_label, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 8);
    lv_obj_set_width(content_label, lv_pct(90));
    lv_label_set_long_mode(content_label, LV_LABEL_LONG_WRAP);

    return card;
}


static lv_obj_t *GuiCreateSuiHashCard(lv_obj_t *parent, const char *digest)
{
    lv_obj_t *card = GuiCreateContainerWithParent(parent, 408, LV_SIZE_CONTENT);
    GuiSetTransactionFlexStyle(card, LV_FLEX_FLOW_COLUMN, 16);
    GuiSetTransactionTitleStyle(GuiCreateTextLabel(card, "Hash"));
    lv_obj_t *value = GuiCreateIllustrateLabel(card, digest);
    if (strlen(digest) == 64) {
        lv_label_set_text_fmt(value, "#F5870A %.8s#%.24s\n%.24s#F5870A %.8s#",
                              digest, digest + 8, digest + 32, digest + 56);
        lv_label_set_recolor(value, true);
    }
    lv_obj_set_width(value, lv_pct(100));
    lv_label_set_long_mode(value, LV_LABEL_LONG_WRAP);
    lv_obj_t *hint = GuiCreateIllustrateLabel(card, _("sign_message_hash_notice_content"));
    lv_obj_set_width(hint, lv_pct(100));
    lv_label_set_long_mode(hint, LV_LABEL_LONG_WRAP);
    lv_obj_set_style_text_color(hint, lv_color_hex(0xF5C131), LV_PART_MAIN);
    return card;
}

static void ShowHashReview(lv_obj_t *parent, const char *network, const char *path,
                           const char *address, const char *digest)
{
    lv_obj_set_size(parent, 408, 444);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_set_flex_flow(parent, LV_FLEX_FLOW_COLUMN);
    lv_obj_set_style_pad_row(parent, 16, LV_PART_MAIN);
    GuiCreateSuiNoticeCard(parent);
    GuiCreateLabelCard(parent, "Network", network);
    GuiCreateLabelCard(parent, "Path", path);
    GuiCreateSuiFromAddressCard(parent, address);
    GuiCreateSuiHashCard(parent, digest);
}

void GuiShowSuiSignMessageHash(lv_obj_t *parent, void *totalData)
{
    const DisplaySuiSignMessageHash *data = totalData;
    ShowHashReview(parent, data->network, data->path, data->from_address, data->message);
    PtrT_TransactionParseResult_DisplaySuiSignMessageHash review = g_parseResult;
    g_hashReviewDisplayed = g_isSignHashRequest && review != NULL && review->data == data;
}

void GuiShowIotaSignMessageHash(lv_obj_t *parent, void *totalData)
{
    const DisplayIotaSignMessageHash *data = totalData;
    ShowHashReview(parent, data->network, data->path, data->from_address, data->message);
    GuiIotaHashReviewDisplayed(data);
}

void FreeSuiMemory(void)
{
    g_hashReviewDisplayed = false;
    CHECK_FREE_UR_RESULT(g_urResult, false);
    CHECK_FREE_UR_RESULT(g_urMultiResult, true);
    CHECK_FREE_PARSE_RESULT(g_parseResult);
}

int GetSuiDetailLen(void *param)
{
    DisplaySuiIntentMessage *tx = (DisplaySuiIntentMessage *)param;
    if (tx == NULL || tx->detail == NULL) {
        return 0;
    }

    return strlen(tx->detail) + 1;
}

void GetSuiDetail(void *indata, void *param, uint32_t maxLen)
{
    DisplaySuiIntentMessage *tx = (DisplaySuiIntentMessage *)param;
    if (indata == NULL || tx == NULL || tx->detail == NULL || maxLen == 0) {
        return;
    }

    size_t detailLen = strlen(tx->detail);
    if (detailLen >= maxLen) {
        ((char *)indata)[0] = '\0';
        return;
    }
    memcpy_s(indata, maxLen, tx->detail, detailLen + 1);
}

UREncodeResult *GuiGetSuiSignQrCodeData(void)
{
    void *data = g_isMulti ? g_urMultiResult->data : g_urResult->data;
    return SignInternal(sui_sign_intent, data);
}

static UREncodeResult *SignReviewedSuiHash(void *data, PtrBytes seed, uint32_t seedLen)
{
    PtrT_TransactionParseResult_DisplaySuiSignMessageHash review = g_parseResult;
    return sui_sign_hash(data, seed, seedLen, GuiSuiHashReviewReady() ? review->data : NULL);
}

UREncodeResult *GuiGetSuiSignHashQrCodeData(void)
{
    if (!GuiSuiHashReviewReady()) {
        ClearSecretCache();
        return NULL;
    }
    void *data = g_isMulti ? g_urMultiResult->data : g_urResult->data;
    return SignInternal(SignReviewedSuiHash, data);
}
