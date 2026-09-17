#include "gui_zcash.h"
#include "gui_chain_components.h"
#include "user_memory.h"
#include "account_manager.h"
#include "account_public_info.h"
#include "gui_chain.h"
#include "keystore.h"
#include "screen_manager.h"
#include "gui_chain.h"

#define MAX_MEMO_LENGTH 1024
#define ZCASH_OVERVIEW_DEFAULT_HEIGHT 480
/// How tall a list container may grow before the rest of the list continues in another
/// one. Half of `LV_COORD_MAX`, so that even an unusually tall row cannot carry the
/// container past the point where a coordinate stops meaning a position.
#define REVIEW_CHUNK_MAX_HEIGHT 4000
/// How tall the review may grow in total. The containers are stacked in a page whose
/// scroll extent is a plain 16-bit area, so this stops short of that.
#define REVIEW_MAX_TOTAL_HEIGHT 30000

static bool g_isMulti = false;
static URParseResult *g_urResult = NULL;
static URParseMultiResult *g_urMultiResult = NULL;
static void *g_parseResult = NULL;
static DisplayPczt *g_zcashData;
static ZcashCheckedPczt *g_checkedPczt = NULL;
/// How much of the review has been laid out, and whether any of it had to be left off.
/// Both belong to the page built by `GuiZcashOverviewWithDataAndHeight`, which resets
/// them before it starts.
static uint32_t g_reviewHeight = 0;
static bool g_reviewOverflowed = false;

static void FreeCheckedPczt(void)
{
    if (g_checkedPczt != NULL) {
        free_zcash_checked_pczt(g_checkedPczt);
        g_checkedPczt = NULL;
    }
}

#define CHECK_FREE_PARSE_RESULT(result)                                                             \
    if (result != NULL)                                                                             \
    {                                                                                               \
        free_TransactionParseResult_DisplayPczt((PtrT_TransactionParseResult_DisplayPczt)result);   \
        result = NULL;                                                                              \
    }

void GuiSetZcashUrData(URParseResult *urResult, URParseMultiResult *urMultiResult, bool multi)
{
    g_urResult = urResult;
    g_urMultiResult = urMultiResult;
    g_isMulti = multi;
}

void *GuiGetZcashGUIData(void)
{
    CHECK_FREE_PARSE_RESULT(g_parseResult);
    if (g_checkedPczt == NULL) {
        return NULL;
    }
    uint8_t sfp[ZCASH_SFP_LEN] = {0};
    if (GetZcashSFP(GetCurrentAccountIndex(), sfp) != SUCCESS_CODE) {
        return NULL;
    }

    PtrT_TransactionParseResult_DisplayPczt parseResult = NULL;
    do {
#ifdef WEB3_VERSION
        parseResult = parse_zcash_tx_multi_coins(g_checkedPczt, sfp);
#endif
#ifdef CYPHERPUNK_VERSION
        char ufvk[ZCASH_UFVK_BUFFER_SIZE] = {'\0'};
        if (GetZcashUFVK(GetCurrentAccountIndex(), ufvk) != SUCCESS_CODE) {
            break;
        }
        parseResult = parse_zcash_tx_cypherpunk(g_checkedPczt, ufvk, sfp,
                                                (char *)GetCurrentAccountZcashBonsaiKey());
#endif
        CHECK_CHAIN_BREAK(parseResult);
        g_zcashData = parseResult->data;
        g_parseResult = (void *)parseResult;

    } while (0);
    return g_parseResult;
}

static lv_obj_t* GuiZcashOverviewTransparent(lv_obj_t *parent, lv_obj_t *last_view, DisplayTransparent *transparent);
static lv_obj_t* GuiZcashOverviewShielded(lv_obj_t *parent, lv_obj_t *last_view, DisplayOrchard *pool, const char *labelText);
static lv_obj_t* GuiZcashOverviewFrom(lv_obj_t *parent, VecFFI_DisplayFrom *from, lv_obj_t *last_view);
static lv_obj_t* GuiZcashOverviewTo(lv_obj_t *parent, VecFFI_DisplayTo *to, lv_obj_t *last_view);

void GuiZcashOverview(lv_obj_t *parent, void *totalData)
{
    GuiZcashOverviewWithDataAndHeight(parent, g_zcashData, ZCASH_OVERVIEW_DEFAULT_HEIGHT);
}

bool GuiZcashReviewOverflowed(void)
{
    return g_reviewOverflowed;
}

void GuiZcashOverviewWithDataAndHeight(lv_obj_t *parent, DisplayPczt *data, lv_coord_t height)
{
    if (height <= 0) {
        height = ZCASH_OVERVIEW_DEFAULT_HEIGHT;
    }
    g_reviewHeight = 0;
    g_reviewOverflowed = false;
    // The rows go straight into the scrolling parent, as `GuiBtcTxOverview` does. A
    // container of its own would scroll independently, so a transaction with more rows
    // than fit would scroll them inside a box that the parent then scrolls again, past
    // everything below them.
    lv_obj_set_size(parent, 408, height);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_SCROLLABLE);
    lv_obj_add_flag(parent, LV_OBJ_FLAG_CLICKABLE);

    lv_obj_t* last_view = NULL;

    if (data->bonsai_network != NULL) {
        last_view = CreateTransactionItemView(parent, _("Network"), data->bonsai_network, last_view);
    }
    if (data->bonsai_keys != NULL) {
        CreateTransactionItemView(parent, _("Bonsai keys"), data->bonsai_keys, last_view);
        return;
    }

    if (data->has_sapling) {
        last_view = CreateTransactionItemView(parent, _("Warning"), _("This transaction contains Sapling spends or outputs. Keystone does not support Sapling spend signing and output checking. Please take care of the potential risks."), last_view);
    }

    last_view = CreateTransactionItemView(parent, _("Amount"), data->total_transfer_value, last_view);
    last_view = CreateTransactionItemView(parent, _("Fee"), data->fee_value, last_view);

    if (data->transparent != NULL) {
        last_view = GuiZcashOverviewTransparent(parent, last_view, data->transparent);
    }

    if (data->orchard != NULL) {
        last_view = GuiZcashOverviewShielded(parent, last_view, data->orchard, _("Orchard"));
    }

    if (data->ironwood != NULL) {
        last_view = GuiZcashOverviewShielded(parent, last_view, data->ironwood, _("Ironwood"));
    }
}

static lv_obj_t* GuiZcashOverviewTransparent(lv_obj_t *parent, lv_obj_t *last_view, DisplayTransparent *transparent)
{
    lv_obj_t* inner_last_view;
    lv_obj_t* label = GuiCreateIllustrateLabel(parent, _("Transparent"));
    lv_obj_align_to(label, last_view, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 24);

    inner_last_view = label;

    if (transparent->from->size > 0) {
        lv_obj_t* from_view = GuiZcashOverviewFrom(parent, transparent->from, inner_last_view);
        inner_last_view = from_view;
    }

    if (transparent->to->size > 0) {
        lv_obj_t* to_view = GuiZcashOverviewTo(parent, transparent->to, inner_last_view);
        inner_last_view = to_view;
    }

    return inner_last_view;
}

static lv_obj_t* GuiZcashOverviewShielded(lv_obj_t* parent, lv_obj_t *last_view, DisplayOrchard *pool, const char *labelText)
{
    lv_obj_t* inner_last_view;
    lv_obj_t* label = GuiCreateIllustrateLabel(parent, labelText);
    lv_obj_align_to(label, last_view, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 24);

    inner_last_view = label;

    if (pool->from->size > 0) {
        lv_obj_t* from_view = GuiZcashOverviewFrom(parent, pool->from, inner_last_view);
        inner_last_view = from_view;
    }

    if (pool->to->size > 0) {
        lv_obj_t* to_view = GuiZcashOverviewTo(parent, pool->to, inner_last_view);
        inner_last_view = to_view;
    }

    return inner_last_view;
}

static lv_obj_t* GuiZcashOverviewFrom(lv_obj_t *parent, VecFFI_DisplayFrom *from, lv_obj_t *last_view)
{
    lv_obj_t* label, *container;
    uint16_t height = 0;

    container = CreateTransactionContentContainer(parent, 408, height);
    lv_obj_align_to(container, last_view, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 24);

    // top padding
    height += 16;

    label = GuiCreateIllustrateLabel(container, _("From"));
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, height);
    lv_obj_set_style_text_color(label, WHITE_COLOR, LV_PART_MAIN);
    lv_obj_set_style_text_opa(label, LV_OPA_56, LV_PART_MAIN | LV_STATE_DEFAULT);

    height += 30;

    lv_obj_t *innerContainer;

    for (size_t i = 0; i < from->size; i++) {
        lv_obj_t *valueLabel, *indexLabel, *addressLabel;
        uint16_t innerHeight = 0;
        if (i > 0) {
            //add margin
            innerHeight += 16;
        }
        innerContainer = GuiCreateContainerWithParent(container, 360, innerHeight);
        lv_obj_set_style_bg_opa(innerContainer, 0, LV_PART_MAIN | LV_STATE_DEFAULT);
        lv_obj_align(innerContainer, LV_ALIGN_TOP_LEFT, 24, height);

        char *order = (char *)SRAM_MALLOC(5);
        snprintf_s(order, 5, "#%d", i + 1);
        indexLabel = GuiCreateIllustrateLabel(innerContainer, order);
        SRAM_FREE(order);
        lv_obj_align(indexLabel, LV_ALIGN_TOP_LEFT, 0, innerHeight);

        valueLabel = GuiCreateIllustrateLabel(innerContainer, from->data[i].value);
        lv_obj_set_style_text_color(valueLabel, ORANGE_COLOR, LV_PART_MAIN);
        lv_obj_align_to(valueLabel, indexLabel, LV_ALIGN_OUT_RIGHT_MID, 16, 0);

        if (from->data[i].is_mine) {
            lv_obj_t *tagContainer = GuiCreateContainerWithParent(innerContainer, 87, 30);
            lv_obj_set_style_radius(tagContainer, 16, LV_PART_MAIN | LV_STATE_DEFAULT);
            lv_obj_set_style_bg_color(tagContainer, WHITE_COLOR, LV_PART_MAIN | LV_STATE_DEFAULT);
            lv_obj_set_style_bg_opa(tagContainer, 30, LV_PART_MAIN | LV_STATE_DEFAULT);
            lv_obj_t *tagLabel = lv_label_create(tagContainer);
            lv_label_set_text(tagLabel, "Mine");
            lv_obj_set_style_text_font(tagLabel, g_defIllustrateFont, LV_PART_MAIN);
            lv_obj_set_style_text_color(tagLabel, WHITE_COLOR, LV_PART_MAIN);
            lv_obj_set_style_text_opa(tagLabel, 163, LV_PART_MAIN);
            lv_obj_align(tagLabel, LV_ALIGN_CENTER, 0, 0);

            lv_obj_align_to(tagContainer, valueLabel, LV_ALIGN_OUT_RIGHT_MID, 16, 0);
        }

        innerHeight += 30;

        addressLabel = GuiCreateIllustrateLabel(innerContainer, from->data[i].address);
        lv_obj_set_width(addressLabel, 360);
        lv_label_set_long_mode(addressLabel, LV_LABEL_LONG_WRAP);
        lv_obj_align(addressLabel, LV_ALIGN_TOP_LEFT, 0, innerHeight);
        lv_obj_update_layout(addressLabel);

        innerHeight += lv_obj_get_height(addressLabel);

        lv_obj_set_height(innerContainer, innerHeight);
        lv_obj_update_layout(innerContainer);

        height += innerHeight;
        // Counts towards the page as much as a recipient does, so the ceiling the
        // recipient list watches accounts for the inputs above it.
        g_reviewHeight += innerHeight;
    }

    // bottom padding
    height += 16;

    lv_obj_set_height(container, height);
    lv_obj_update_layout(container);

    return container;
}

static lv_obj_t* GuiZcashOverviewTo(lv_obj_t *parent, VecFFI_DisplayTo *to, lv_obj_t *last_view)
{
    lv_obj_t* label, *container;
    uint16_t height = 0;

    // No scrolling of its own, as the `From` list above it has none: the height below is
    // set to exactly the recipients it holds, so the only thing an inner scroll can do is
    // move the list within the page that is already scrolling it.
    container = CreateTransactionContentContainer(parent, 408, height);
    lv_obj_align_to(container, last_view, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 24);

    // top padding
    height += 16;

    label = GuiCreateIllustrateLabel(container, _("To"));
    lv_obj_align(label, LV_ALIGN_TOP_LEFT, 24, height);
    lv_obj_set_style_text_color(label, WHITE_COLOR, LV_PART_MAIN);
    lv_obj_set_style_text_opa(label, LV_OPA_56, LV_PART_MAIN | LV_STATE_DEFAULT);

    height += 30;

    lv_obj_t *innerContainer;

    for (size_t i = 0; i < to->size; i++) {
        lv_obj_t *valueLabel, *indexLabel, *addressLabel;
        uint16_t innerHeight = 0;
        if (i > 0) {
            //add margin
            innerHeight += 16;
        }
        innerContainer = GuiCreateContainerWithParent(container, 360, innerHeight);
        lv_obj_set_style_bg_opa(innerContainer, 0, LV_PART_MAIN | LV_STATE_DEFAULT);
        lv_obj_align(innerContainer, LV_ALIGN_TOP_LEFT, 24, height);

        char *order = (char *)SRAM_MALLOC(5);
        snprintf_s(order, 5, "#%d", i + 1);
        indexLabel = GuiCreateIllustrateLabel(innerContainer, order);
        SRAM_FREE(order);
        lv_obj_align(indexLabel, LV_ALIGN_TOP_LEFT, 0, innerHeight);

        valueLabel = GuiCreateIllustrateLabel(innerContainer, to->data[i].value);
        lv_obj_set_style_text_color(valueLabel, ORANGE_COLOR, LV_PART_MAIN);
        lv_obj_align_to(valueLabel, indexLabel, LV_ALIGN_OUT_RIGHT_MID, 16, 0);
        if (to->data[i].is_change || to->data[i].is_mine) {
            lv_obj_t *tagContainer = GuiCreateContainerWithParent(innerContainer, 87, 30);
            lv_obj_set_style_radius(tagContainer, 16, LV_PART_MAIN | LV_STATE_DEFAULT);
            lv_obj_set_style_bg_color(tagContainer, WHITE_COLOR, LV_PART_MAIN | LV_STATE_DEFAULT);
            lv_obj_set_style_bg_opa(tagContainer, 30, LV_PART_MAIN | LV_STATE_DEFAULT);
            lv_obj_t *tagLabel = lv_label_create(tagContainer);

            lv_label_set_text(tagLabel, to->data[i].is_change ? "Change" : "Mine");
            lv_obj_set_style_text_font(tagLabel, g_defIllustrateFont, LV_PART_MAIN);
            lv_obj_set_style_text_color(tagLabel, WHITE_COLOR, LV_PART_MAIN);
            lv_obj_set_style_text_opa(tagLabel, 163, LV_PART_MAIN);
            lv_obj_align(tagLabel, LV_ALIGN_CENTER, 0, 0);

            lv_obj_align_to(tagContainer, valueLabel, LV_ALIGN_OUT_RIGHT_MID, 16, 0);
        }
        innerHeight += 30;

        addressLabel = GuiCreateIllustrateLabel(innerContainer, to->data[i].address);
        lv_obj_set_width(addressLabel, 360);
        lv_label_set_long_mode(addressLabel, LV_LABEL_LONG_WRAP);
        lv_obj_align(addressLabel, LV_ALIGN_TOP_LEFT, 0, innerHeight);
        lv_obj_update_layout(addressLabel);

        innerHeight += lv_obj_get_height(addressLabel);

        if (to->data[i].memo != NULL && strnlen(to->data[i].memo, MAX_MEMO_LENGTH) > 0) {
            char *memo = (char *)SRAM_MALLOC(MAX_MEMO_LENGTH);
            snprintf_s(memo, MAX_MEMO_LENGTH, "Memo: %s", to->data[i].memo);
            lv_obj_t *memoLabel = GuiCreateLabelWithFont(innerContainer, memo,
                                  GetTransactionValueFont(memo, g_defIllustrateFont, &openSansEnIllustrate));
            SRAM_FREE(memo);
            lv_obj_set_width(memoLabel, 360);
            lv_label_set_long_mode(memoLabel, LV_LABEL_LONG_WRAP);
            lv_obj_align(memoLabel, LV_ALIGN_TOP_LEFT, 0, innerHeight);
            lv_obj_set_style_text_color(memoLabel, WHITE_COLOR, LV_PART_MAIN);
            lv_obj_set_style_text_opa(memoLabel, LV_OPA_56, LV_PART_MAIN);
            lv_obj_update_layout(memoLabel);

            innerHeight += lv_obj_get_height(memoLabel);
        }

        lv_obj_set_height(innerContainer, innerHeight);
        lv_obj_update_layout(innerContainer);

        height += innerHeight;
        g_reviewHeight += innerHeight;

        // Chunking keeps each container within `LV_COORD_MAX`, but the page scrolling
        // them is bounded too, by what a plain 16-bit area can express. A row past that
        // could not be placed, so it is dropped rather than drawn somewhere wrong, and
        // the count of what is missing goes on screen. `GuiZcashReviewOverflowed` then
        // keeps the device from signing what it has not shown.
        if (g_reviewHeight > REVIEW_MAX_TOTAL_HEIGHT) {
            lv_obj_del(innerContainer);
            g_reviewHeight -= innerHeight;
            height -= innerHeight;

            char notice[BUFFER_SIZE_64] = {0};
            snprintf_s(notice, sizeof(notice), "%u more not shown", (uint32_t)(to->size - i));
            lv_obj_t *noticeLabel = GuiCreateIllustrateLabel(container, notice);
            lv_obj_set_style_text_color(noticeLabel, ORANGE_COLOR, LV_PART_MAIN);
            lv_obj_align(noticeLabel, LV_ALIGN_TOP_LEFT, 24, height);
            lv_obj_update_layout(noticeLabel);
            height += lv_obj_get_height(noticeLabel);

            g_reviewOverflowed = true;
            break;
        }

        // A style coordinate carries two type bits, so anything above `LV_COORD_MAX`
        // (8191 here) reads back as a percentage rather than a position: past roughly 80
        // recipients the rows landed on top of earlier ones. Once a container has grown
        // beyond the budget it is closed and the rest continue in a fresh one below, so
        // that every offset within a container stays small. The page scrolls them as one
        // list, and its scroll extent is computed in plain areas, which have no type bits.
        if (height >= REVIEW_CHUNK_MAX_HEIGHT && i + 1 < to->size) {
            // bottom padding
            height += 16;
            lv_obj_set_height(container, height);
            lv_obj_update_layout(container);

            lv_obj_t *nextContainer = CreateTransactionContentContainer(parent, 408, 0);
            lv_obj_align_to(nextContainer, container, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 0);
            container = nextContainer;
            // top padding of the container continuing the list
            height = 16;
        }
    }

    // bottom padding
    height += 16;

    lv_obj_set_height(container, height);
    lv_obj_update_layout(container);

    return container;
}

/// Checks a Zcash request. `overUsb` says whether it came over USB, where Bonsai is refused.
PtrT_TransactionCheckResult GuiGetZcashCheckResult(bool overUsb)
{
    void *data = g_isMulti ? g_urMultiResult->data : g_urResult->data;
    uint8_t sfp[ZCASH_SFP_LEN] = {0};
    GetZcashSFP(GetCurrentAccountIndex(), sfp);
    uint32_t zcash_account_index = 0;
    MnemonicType mnemonicType = GetMnemonicType();
    printf("mnemonicType: %d\n", mnemonicType);

    FreeCheckedPczt();
#ifdef WEB3_VERSION
    (void)overUsb;
    char *xpub = GetCurrentAccountPublicKey(XPUB_TYPE_ZEC_TRANSPARENT_LEGACY);
    return check_zcash_tx_multi_coins(data, xpub, sfp, zcash_account_index, mnemonicType == MNEMONIC_TYPE_SLIP39, &g_checkedPczt);
#endif
#ifdef CYPHERPUNK_VERSION
    char ufvk[ZCASH_UFVK_BUFFER_SIZE] = {0};
    GetZcashUFVK(GetCurrentAccountIndex(), ufvk);
    bool shortSeed = GetCurrentAccountEntropyLen() < 32;
    return check_zcash_tx_cypherpunk(data, ufvk, sfp, zcash_account_index,
                                     !IsZcashSupportedForCurrentMnemonic(), overUsb, shortSeed, GetIsTempAccount(), &g_checkedPczt);
#endif
}

#ifdef CYPHERPUNK_VERSION
UREncodeResult *GuiSignZcashCypherpunkWithSeed(void *data,
    bool unlimited,
    ZcashCypherpunkSignFunc signFunc,
    ZcashCypherpunkSignFunc unlimitedSignFunc)
{
    bool enable = IsPreviousLockScreenEnable();
    SetLockScreen(false);
    UREncodeResult *encodeResult = NULL;
    uint8_t seed[SEED_LEN] = {0};
    uint8_t sfp[32] = {0};
    uint32_t zcashAccountIndex = 0;
    bool disabled = !IsZcashSupportedForCurrentMnemonic();
    bool shortSeed = GetCurrentAccountEntropyLen() < 32;
    int ret = 0;

    do {
        ZcashCypherpunkSignFunc selectedSignFunc = unlimited ? unlimitedSignFunc : signFunc;
        if (disabled) {
            encodeResult = selectedSignFunc(data, sfp, zcashAccountIndex, true, shortSeed, GetIsTempAccount(), seed, 0);
            CHECK_CHAIN_BREAK(encodeResult);
            break;
        }

        ret = GetAccountSeed(GetCurrentAccountIndex(), seed, SecretCacheGetPassword());
        if (ret != 0) {
            break;
        }
        ret = GetZcashSFP(GetCurrentAccountIndex(), sfp);
        if (ret != 0) {
            break;
        }

        int len = GetMnemonicType() == MNEMONIC_TYPE_BIP39 ? sizeof(seed) : GetCurrentAccountEntropyLen();
        encodeResult = selectedSignFunc(data, sfp, zcashAccountIndex, false, shortSeed, GetIsTempAccount(), seed, len);
        CHECK_CHAIN_BREAK(encodeResult);
    } while (0);

    memset_s(seed, sizeof(seed), 0, sizeof(seed));
    ClearSecretCache();
    SetLockScreen(enable);
    return encodeResult;
}

static UREncodeResult *SignZcashCypherpunkInternal(void *data, bool unlimited)
{
    return GuiSignZcashCypherpunkWithSeed(
               data,
               unlimited,
               (ZcashCypherpunkSignFunc)sign_zcash_tx_cypherpunk,
               (ZcashCypherpunkSignFunc)sign_zcash_tx_cypherpunk_unlimited);
}
#endif

UREncodeResult *GuiGetZcashSignQrCodeData(void)
{
#ifdef CYPHERPUNK_VERSION
    return SignZcashCypherpunkInternal(g_checkedPczt, false);
#else
    return SignInternal((SignFn)sign_zcash_tx, g_checkedPczt);
#endif
}

UREncodeResult *GuiGetZcashSignUrDataUnlimited(void)
{
#ifdef CYPHERPUNK_VERSION
    return SignZcashCypherpunkInternal(g_checkedPczt, true);
#else
    return SignInternal((SignFn)sign_zcash_tx_unlimited, g_checkedPczt);
#endif
}

void FreeZcashMemory(void)
{
    CHECK_FREE_UR_RESULT(g_urResult, false);
    CHECK_FREE_UR_RESULT(g_urMultiResult, true);
    CHECK_FREE_PARSE_RESULT(g_parseResult);
    FreeCheckedPczt();
}
