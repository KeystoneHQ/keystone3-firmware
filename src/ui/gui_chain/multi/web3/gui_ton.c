#include "gui_ton.h"
#include "rust.h"
#include "account_manager.h"
#include "secret_cache.h"
#include "assert.h"
#include "gui_chain.h"
#include "gui_chain_components.h"

#define CHECK_FREE_PARSE_RESULT(result)                                     \
    if (result != NULL)                                                     \
    {                                                                       \
        free_TransactionParseResult_DisplayTonTransaction(g_parseResult);   \
        g_parseResult = NULL;                                               \
    }

#define CHECK_FREE_PARSE_PROOF_RESULT(result)                                     \
    if (result != NULL)                                                     \
    {                                                                       \
        free_TransactionParseResult_DisplayTonProof(g_proofParseResult);   \
        g_proofParseResult = NULL;                                          \
    }

static URParseResult *g_urResult = NULL;
static URParseMultiResult *g_urMultiResult = NULL;
static PtrT_TransactionParseResult_DisplayTonTransaction g_parseResult = NULL;
static bool g_reviewDisplayed = false;
static PtrT_TransactionParseResult_DisplayTonProof g_proofParseResult = NULL;
static bool g_isMulti = false;
static ViewType g_viewType = ViewTypeUnKnown;

static lv_obj_t *CreateOverviewMessageTitleView(lv_obj_t *parent, size_t index, lv_obj_t *lastView);
static lv_obj_t *CreateOverviewAmountView(lv_obj_t *parent, DisplayTonMessage *data, lv_obj_t *lastView);
static lv_obj_t *CreateOverviewActionView(lv_obj_t *parent, DisplayTonMessage *data, lv_obj_t *lastView);
static lv_obj_t *CreateOverviewDestinationView(lv_obj_t *parent, DisplayTonMessage *data, const char *from, lv_obj_t *lastView);
static lv_obj_t *CreateOverviewCommentView(lv_obj_t *parent, DisplayTonMessage *data, lv_obj_t *lastView);
static lv_obj_t *CreateOverviewContractDataView(lv_obj_t *parent, DisplayTonMessage *data, lv_obj_t *lastView);
static lv_obj_t *CreateDetailsDataViewView(lv_obj_t *parent, DisplayTonMessage *data, size_t index, bool showTitle, lv_obj_t *lastView);
static lv_obj_t *CreateDetailsRawDataView(lv_obj_t *parent, DisplayTonTransaction *data, lv_obj_t *lastView);

bool GuiTonReviewCanSign(void)
{
    return g_reviewDisplayed &&
           ((g_viewType == TonTx && g_parseResult != NULL && g_parseResult->data != NULL) ||
            (g_viewType == TonSignProof && g_proofParseResult != NULL && g_proofParseResult->data != NULL));
}

void FreeTonMemory(void)
{
    g_reviewDisplayed = false;
    CHECK_FREE_UR_RESULT(g_urResult, false);
    CHECK_FREE_UR_RESULT(g_urMultiResult, true);
    CHECK_FREE_PARSE_RESULT(g_parseResult);
    CHECK_FREE_PARSE_PROOF_RESULT(g_proofParseResult);
}

void GuiSetTonUrData(URParseResult *urResult, URParseMultiResult *urMultiResult, bool multi)
{
    g_reviewDisplayed = false;
    g_urResult = urResult;
    g_urMultiResult = urMultiResult;
    g_isMulti = multi;
    g_viewType = g_isMulti ? g_urMultiResult->t : g_urResult->t;
}

static UREncodeResult *SignTonReview(ViewType type)
{
    if (g_viewType != type || !GuiTonReviewCanSign()) {
        ClearSecretCache();
        return NULL;
    }
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    UREncodeResult *encodeResult = NULL;
    void *data = g_isMulti ? g_urMultiResult->data : g_urResult->data;
    uint8_t seed[64];
    do {
        int len = GetCurrentAccountSeedLen();
        int ret = GetAccountSeed(GetCurrentAccountIndex(), seed, SecretCacheGetPassword());
        CHECK_ERRCODE_BREAK("GetAccountSeed", ret);
        if (type == TonSignProof) {
            DisplayTonProof *proof = g_proofParseResult->data;
            encodeResult = ton_sign_reviewed_request(data, seed, len, proof->address, &proof->reviewed_hash, true);
        } else {
            DisplayTonTransaction *tx = g_parseResult->data;
            encodeResult = ton_sign_reviewed_request(data, seed, len, tx->from, &tx->signing_hash, false);
        }
        CHECK_CHAIN_BREAK(encodeResult);
    } while (0);
    memset_s(seed, sizeof(seed), 0, sizeof(seed));
    ClearSecretCache();
    SetLockScreen(enable);
    return encodeResult;
}

UREncodeResult *GuiGetTonSignQrCodeData(void)
{
    return SignTonReview(TonTx);
}

UREncodeResult *GuiGetTonProofSignQrCodeData(void)
{
    return SignTonReview(TonSignProof);
}

PtrT_TransactionCheckResult GuiGetTonCheckResult(void)
{
    uint8_t mfp[4];
    void *data = g_isMulti ? g_urMultiResult->data : g_urResult->data;
    GetMasterFingerPrint(mfp);
    char* publicKey = GetCurrentAccountPublicKey(XPUB_TYPE_TON_BIP39);
    return ton_check_transaction(data, publicKey, &mfp);
}

void *GuiGetTonGUIData(void)
{
    g_reviewDisplayed = false;
    CHECK_FREE_PARSE_RESULT(g_parseResult);
    void *data = g_isMulti ? g_urMultiResult->data : g_urResult->data;
    uint8_t mfp[4];
    GetMasterFingerPrint(mfp);
    g_parseResult = ton_parse_transaction(data, GetCurrentAccountPublicKey(XPUB_TYPE_TON_BIP39), &mfp);
    if (g_parseResult != NULL && g_parseResult->error_code != 0) {
        CHECK_FREE_PARSE_RESULT(g_parseResult);
    }
    return g_parseResult;
}

void *GuiGetTonProofGUIData(void)
{
    g_reviewDisplayed = false;
    CHECK_FREE_PARSE_PROOF_RESULT(g_proofParseResult);
    void *data = g_isMulti ? g_urMultiResult->data : g_urResult->data;
    uint8_t mfp[4];
    GetMasterFingerPrint(mfp);
    g_proofParseResult = ton_parse_proof(data, GetCurrentAccountPublicKey(XPUB_TYPE_TON_BIP39), &mfp);
    if (g_proofParseResult != NULL && g_proofParseResult->error_code != 0) {
        CHECK_FREE_PARSE_PROOF_RESULT(g_proofParseResult);
    }
    return g_proofParseResult;
}

static lv_obj_t *CreateSendModeView(lv_obj_t *parent, const char *text, lv_obj_t *lastView)
{
    const char *explanation = strchr(text, '\n');
    if (explanation == NULL) {
        return CreateTransactionItemView(parent, "Send mode", text, lastView);
    }

    lv_obj_t *card = CreateRelativeTransactionContentContainer(parent, 408, LV_SIZE_CONTENT, lastView);
    lv_obj_set_flex_flow(card, LV_FLEX_FLOW_COLUMN);
    lv_obj_set_style_pad_ver(card, 16, LV_PART_MAIN);
    lv_obj_set_style_pad_hor(card, 24, LV_PART_MAIN);
    lv_obj_set_style_pad_row(card, 0, LV_PART_MAIN);
    lv_obj_t *title = GuiCreateIllustrateLabel(card, "Send mode");
    lv_obj_set_style_text_opa(title, LV_OPA_64, LV_PART_MAIN);

    lv_obj_t *number = GuiCreateLabelWithFont(card, "", &openSansEnIllustrate);
    lv_label_set_text_fmt(number, "%.*s", (int)(explanation - text), text);
    explanation++;
    const char *values = strstr(explanation, "\n\n");
    lv_obj_t *hint = GuiCreateLabelWithFont(card, "", &openSansEnIllustrate);
    lv_obj_set_width(hint, lv_pct(100));
    lv_obj_set_style_text_opa(hint, LV_OPA_64, LV_PART_MAIN);
    if (values == NULL) {
        lv_label_set_text(hint, explanation);
    } else {
        lv_label_set_text_fmt(hint, "%.*s", (int)(values - explanation), explanation);
        lv_obj_t *details = GuiCreateLabelWithFont(card, values + 2, &openSansEnIllustrate);
        lv_obj_set_width(details, lv_pct(100));
    }
    lv_obj_update_layout(card);
    return card;
}

void GuiTonTxOverview(lv_obj_t *parent, void *totalData)
{
    DisplayTonTransaction *txData = (DisplayTonTransaction *)totalData;
    lv_obj_set_size(parent, 408, 444);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_CLICKABLE);

    lv_obj_t *lastView = NULL;
    VecFFI_DisplayTonMessage *messages = txData->messages;
    if (messages != NULL && messages->size > 0) {
        bool showTitle = messages->size > 1;
        for (size_t i = 0; i < messages->size; i++) {
            DisplayTonMessage *message = &messages->data[i];
            if (showTitle) {
                lastView = CreateOverviewMessageTitleView(parent, i, lastView);
            }
            lastView = CreateOverviewAmountView(parent, message, lastView);
            lastView = CreateOverviewActionView(parent, message, lastView);
            lastView = CreateOverviewDestinationView(parent, message, txData->from, lastView);
            lastView = CreateSendModeView(parent, message->mode_description, lastView);
            if (message->comment != NULL) {
                lastView = CreateOverviewCommentView(parent, message, lastView);
            }
            if (message->contract_data != NULL) {
                lastView = CreateOverviewContractDataView(parent, message, lastView);
            }
        }
    }
    lv_obj_update_layout(parent);
    g_reviewDisplayed = g_parseResult != NULL && g_parseResult->data == txData;
}

void GuiTonTxRawData(lv_obj_t *parent, void *totalData)
{
    DisplayTonTransaction *txData = (DisplayTonTransaction *)totalData;
    lv_obj_set_size(parent, 408, 444);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_CLICKABLE);
    lv_obj_t *lastView = NULL;
    VecFFI_DisplayTonMessage *messages = txData->messages;
    if (messages != NULL && messages->size > 0) {
        bool showTitle = messages->size > 1;
        for (size_t i = 0; i < messages->size; i++) {
            DisplayTonMessage *message = &messages->data[i];
            if (message->data_view != NULL) {
                lastView = CreateDetailsDataViewView(parent, message, i, showTitle, lastView);
            }
        }
    }
    lastView = CreateDetailsRawDataView(parent, txData, lastView);
}

static lv_obj_t *CreateOverviewMessageTitleView(lv_obj_t *parent, size_t index, lv_obj_t *lastView)
{
    lv_obj_t *container = CreateContentContainer(parent, 408, 62);
    if (lastView != NULL) {
        lv_obj_align_to(container, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);
    }

    char title[32] = {0};
    snprintf_s(title, sizeof(title), "Message %u", (unsigned int)(index + 1));

    lv_obj_t *label = GuiCreateTextLabel(container, title);
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 16);
    lv_label_set_recolor(label, true);
    lv_obj_set_style_text_color(label, ORANGE_COLOR, LV_PART_MAIN);
    return container;
}

static lv_obj_t *CreateOverviewAmountView(lv_obj_t *parent, DisplayTonMessage *data, lv_obj_t *lastView)
{
    lv_obj_t *container = CreateContentContainer(parent, 408, 106);
    if (lastView != NULL) {
        lv_obj_align_to(container, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);
    }

    lv_obj_t *label = GuiCreateIllustrateLabel(container, _("Amount"));
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 16);
    lv_obj_set_style_text_opa(label, LV_OPA_64, LV_PART_MAIN);

    label = GuiCreateTextLabel(container, data->amount);
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 50);
    lv_obj_set_width(label, 360);
    lv_label_set_long_mode(label, LV_LABEL_LONG_WRAP);
    lv_obj_update_layout(label);
    lv_obj_set_height(container, 66 + lv_obj_get_height(label));
    lv_label_set_recolor(label, true);
    lv_obj_set_style_text_color(label, ORANGE_COLOR, LV_PART_MAIN);
    return container;
}

static lv_obj_t *CreateOverviewActionView(lv_obj_t *parent, DisplayTonMessage *data, lv_obj_t *lastView)
{
    lv_obj_t *container = CreateContentContainer(parent, 408, 64);
    lv_obj_align_to(container, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);

    lv_obj_t *label = GuiCreateIllustrateLabel(container, _("Action"));
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 16);
    lv_obj_set_style_text_opa(label, LV_OPA_64, LV_PART_MAIN);

    label = GuiCreateIllustrateLabel(container, data->action);
    lv_obj_set_width(label, 408 - 99 - 24);
    lv_label_set_long_mode(label, LV_LABEL_LONG_WRAP);
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 99, 16);
    lv_obj_update_layout(label);
    lv_obj_set_height(container, LV_MAX(64, lv_obj_get_height(label) + 32));
    return container;
}

static void FormatTonAddress(char *dest, uint32_t destLen, const char *address)
{
    if (address == NULL) {
        address = "";
    }
    if (strnlen_s(address, destLen) > 22) {
        snprintf_s(dest, destLen, "%.22s\n%s", address, &address[22]);
    } else {
        snprintf_s(dest, destLen, "%s", address);
    }
}

static lv_obj_t *CreateOverviewDestinationView(lv_obj_t *parent, DisplayTonMessage *data, const char *from, lv_obj_t *lastView)
{
    lv_obj_t *container = CreateContentContainer(parent, 408, 244);
    lv_obj_align_to(container, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);
    lv_obj_t *label = GuiCreateIllustrateLabel(container, _("From"));
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 16);
    lv_obj_set_style_text_opa(label, LV_OPA_64, LV_PART_MAIN);

    char fromAddress[128] = {0};
    FormatTonAddress(fromAddress, sizeof(fromAddress), from);

    label = GuiCreateIllustrateLabel(container, fromAddress);
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 54);
    lv_obj_set_width(label, 360);
    lv_label_set_long_mode(label, LV_LABEL_LONG_WRAP);

    label = GuiCreateIllustrateLabel(container, _("To"));
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 130);
    lv_obj_set_style_text_opa(label, LV_OPA_64, LV_PART_MAIN);

    char toAddress[128] = {0};
    FormatTonAddress(toAddress, sizeof(toAddress), data->to);

    label = GuiCreateIllustrateLabel(container, toAddress);
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 168);
    lv_obj_set_width(label, 360);
    lv_label_set_long_mode(label, LV_LABEL_LONG_WRAP);

    return container;
}

static lv_obj_t *CreateOverviewCommentView(lv_obj_t *parent, DisplayTonMessage *data, lv_obj_t *lastView)
{
    lv_obj_t *container = CreateContentContainer(parent, 408, 62);
    lv_obj_align_to(container, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);

    lv_obj_t *label = GuiCreateIllustrateLabel(container, _("Comment"));
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 16);
    lv_obj_set_style_text_opa(label, LV_OPA_64, LV_PART_MAIN);

    label = GuiCreateIllustrateLabel(container, data->comment);
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 54);
    lv_obj_set_width(label, 360);
    lv_label_set_long_mode(label, LV_LABEL_LONG_WRAP);
    lv_obj_update_layout(label);

    uint16_t commentHeight = lv_obj_get_height(label);

    label = GuiCreateIllustrateLabel(container, _("ton_comment_hint"));
    lv_obj_set_width(label, 360);
    lv_label_set_long_mode(label, LV_LABEL_LONG_WRAP);
    lv_obj_update_layout(label);
    uint16_t hintHeight = lv_obj_get_height(label);

    lv_obj_set_style_text_color(label, ORANGE_COLOR, LV_PART_MAIN);

    lv_obj_set_height(container, commentHeight + hintHeight + 62 + 8);
    lv_obj_update_layout(container);

    lv_obj_align(label, LV_ALIGN_BOTTOM_LEFT, 24, -16);

    return container;
}

static lv_obj_t *CreateOverviewContractDataView(lv_obj_t *parent, DisplayTonMessage *data, lv_obj_t *lastView)
{
    cJSON *contractData = cJSON_Parse(data->contract_data);
    if (contractData == NULL) {
        return lastView;
    }
    int size = cJSON_GetArraySize(contractData);
    printf("size: %d\n", size);

    lv_obj_t *tempLastView = NULL;

    for (size_t i = 0; i < size; i++) {
        cJSON *item = cJSON_GetArrayItem(contractData, i);
        char* title = cJSON_GetObjectItem(item, "title")->valuestring;
        char* value = cJSON_GetObjectItem(item, "value")->valuestring;

        //100 = 16(padding top) + 16(padding bottom) + 30(title) + 8(margin) + 30(value one line)
        lv_obj_t *container = CreateContentContainer(parent, 408, 100);
        lv_obj_align_to(container, tempLastView == NULL ? lastView : tempLastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);

        lv_obj_t *label = GuiCreateIllustrateLabel(container, title);
        lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 16);
        lv_obj_set_style_text_opa(label, LV_OPA_64, LV_PART_MAIN);

        label = GuiCreateIllustrateLabel(container, value);
        lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 54);
        lv_obj_set_width(label, 360);
        lv_label_set_long_mode(label, LV_LABEL_LONG_WRAP);
        lv_obj_update_layout(label);

        uint16_t height = lv_obj_get_height(label);

        lv_obj_set_height(container, height + 70);
        lv_obj_update_layout(container);

        tempLastView = container;
    }

    cJSON_Delete(contractData);
    return tempLastView == NULL ? lastView : tempLastView;
}

static lv_obj_t *CreateDetailsDataViewView(lv_obj_t *parent, DisplayTonMessage *data, size_t index, bool showTitle, lv_obj_t *lastView)
{
    lv_obj_t *container = CreateContentContainer(parent, 408, LV_SIZE_CONTENT);
    lv_obj_clear_flag(container, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_set_style_pad_bottom(container, 16, LV_PART_MAIN);
    if (lastView != NULL) {
        lv_obj_align_to(container, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);
    }

    char title[32] = {0};
    if (showTitle) {
        snprintf_s(title, sizeof(title), "Data View %u", (unsigned int)(index + 1));
    }

    lv_obj_t *label = GuiCreateTextLabel(container, showTitle ? title : _("Data View"));
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 16);
    lv_label_set_recolor(label, true);
    lv_obj_set_style_text_color(label, ORANGE_COLOR, LV_PART_MAIN);

    label = GuiCreateIllustrateLabel(container, data->data_view);
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 62);
    lv_obj_set_width(label, 360);
    lv_label_set_long_mode(label, LV_LABEL_LONG_WRAP);
    lv_obj_update_layout(container);
    return container;
}
static lv_obj_t *CreateDetailsRawDataView(lv_obj_t *parent, DisplayTonTransaction *data, lv_obj_t *lastView)
{
    lv_obj_t *container = CreateContentContainer(parent, 408, 244);
    lv_obj_add_flag(container, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(container, LV_OBJ_FLAG_CLICKABLE);
    if (lastView != NULL) {
        lv_obj_align_to(container, lastView, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 16);
    }

    lv_obj_t *label = GuiCreateTextLabel(container, _("Raw Data"));
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 16);
    lv_label_set_recolor(label, true);
    lv_obj_set_style_text_color(label, ORANGE_COLOR, LV_PART_MAIN);

    label = GuiCreateIllustrateLabel(container, data->raw_data);
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 62);
    lv_obj_set_width(label, 360);
    lv_label_set_long_mode(label, LV_LABEL_LONG_WRAP);

    return container;
}

void GuiTonProofOverview(lv_obj_t *parent, void *totalData)
{
    DisplayTonProof *txData = (DisplayTonProof *)totalData;
    lv_obj_set_size(parent, 408, 444);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_CLICKABLE);

    lv_obj_t *container = CreateContentContainer(parent, 408, 382);
    lv_obj_add_flag(container, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(container, LV_OBJ_FLAG_CLICKABLE);

    lv_obj_t *label = GuiCreateTextLabel(container, _("Domain"));
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 16);
    lv_label_set_recolor(label, true);
    lv_obj_set_style_text_color(label, ORANGE_COLOR, LV_PART_MAIN);

    label = GuiCreateIllustrateLabel(container, txData->domain);
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 62);
    lv_obj_set_width(label, 360);
    lv_label_set_long_mode(label, LV_LABEL_LONG_WRAP);

    char address[128] = {0};
    snprintf_s(address, 128, "%.22s\n%s", txData->address, &txData->address[22]);

    // todo translate
    label = GuiCreateTextLabel(container, "Address");
    // label = GuiCreateTextLabel(container, _("Address"));
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 100);
    lv_label_set_recolor(label, true);
    lv_obj_set_style_text_color(label, ORANGE_COLOR, LV_PART_MAIN);

    label = GuiCreateIllustrateLabel(container, address);
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 138);
    lv_obj_set_width(label, 360);
    lv_label_set_long_mode(label, LV_LABEL_LONG_WRAP);

    label = GuiCreateTextLabel(container, _("Payload"));
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 214);
    lv_label_set_recolor(label, true);
    lv_obj_set_style_text_color(label, ORANGE_COLOR, LV_PART_MAIN);

    label = GuiCreateIllustrateLabel(container, txData->payload);
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 252);
    lv_obj_set_width(label, 360);
    lv_label_set_long_mode(label, LV_LABEL_LONG_WRAP);

    g_reviewDisplayed = g_proofParseResult != NULL && g_proofParseResult->data == txData;
}

void GuiTonProofRawData(lv_obj_t *parent, void *totalData)
{
    DisplayTonProof *txData = (DisplayTonProof *)totalData;
    lv_obj_set_size(parent, 408, 444);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_CLICKABLE);

    lv_obj_t *container = CreateContentContainer(parent, 408, 382);
    lv_obj_add_flag(container, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(container, LV_OBJ_FLAG_CLICKABLE);

    lv_obj_t *label = GuiCreateIllustrateLabel(container, _("Raw Data"));
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 16);
    lv_label_set_recolor(label, true);
    lv_obj_set_style_text_color(label, ORANGE_COLOR, LV_PART_MAIN);

    label = GuiCreateTextLabel(container, txData->raw_message);
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, 62);
    lv_obj_set_width(label, 360);
    lv_label_set_long_mode(label, LV_LABEL_LONG_WRAP);
}
