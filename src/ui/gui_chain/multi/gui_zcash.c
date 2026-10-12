#include "gui_zcash.h"
#include "gui_chain_components.h"
#include "user_memory.h"
#include "account_manager.h"
#include "account_public_info.h"
#include "gui_chain.h"
#include "gui_home_widgets.h"
#include "keystore.h"
#ifdef CYPHERPUNK_VERSION
#include "zcash_multi_sig_wallet_manager.h"
#endif
#include "screen_manager.h"
#include "gui_chain.h"

#define MAX_MEMO_LENGTH 1024
#define ZCASH_OVERVIEW_DEFAULT_HEIGHT 480
/// How tall the review may grow.
///
/// Every position is stored as a style coordinate, whose top two bits say what kind of
/// value it is, so anything past `LV_COORD_MAX` — 8191 with `LV_USE_LARGE_COORD` off —
/// reads back as a percentage instead. That bounds the page itself, not just one
/// container: splitting the list across several does not help, because each one's own
/// position runs into the same ceiling. This stops just short of it.
#define REVIEW_MAX_TOTAL_HEIGHT 7800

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

NetworkType GetZcashNetworkType(void)
{
    return GetNetworkType(HOME_WALLET_CARD_ZEC);
}

static void FreeCheckedPczt(void)
{
    if (g_checkedPczt != NULL) {
        free_zcash_checked_pczt(g_checkedPczt);
        g_checkedPczt = NULL;
    }
}

#ifdef CYPHERPUNK_VERSION
void GuiZcashSetNetwork(NetworkType network)
{
    if (GetNetworkType(HOME_WALLET_CARD_ZEC) == network) {
        return;
    }
    SetNetworkType(HOME_WALLET_CARD_ZEC, network);

    // A checked PCZT has the old network baked into it — `ZcashCheckedPczt` records the
    // network the check ran under precisely so parse and sign cannot disagree with it —
    // so it must not outlive the change.
    FreeCheckedPczt();

    // The selected multi-sig wallet may belong to the network just left, in which case
    // it is no longer one this device offers. Dropping the selection lets the next check
    // choose among the wallets that are now eligible.
    ZcashMultiSigWalletSetCurrent(-1);

    // The UFVK needs nothing: both networks' keys were decrypted at login, and
    // `GetZcashUFVK` reads the selection.
}
#endif

#define CHECK_FREE_PARSE_RESULT(result)                                                             \
    if (result != NULL)                                                                             \
    {                                                                                               \
        free_TransactionParseResult_DisplayPczt((PtrT_TransactionParseResult_DisplayPczt)result);   \
        result = NULL;                                                                              \
    }

void GuiSetZcashUrData(URParseResult *urResult, URParseMultiResult *urMultiResult, bool multi)
{
    // Nothing else frees a transaction that was scanned but never reviewed:
    // `FreeZcashMemory` runs only when the transaction-detail view is torn down, which a
    // refused scan never opened. `GuiSetZcashBatchUrData` clears first for the same reason.
    CHECK_FREE_UR_RESULT(g_urResult, false);
    CHECK_FREE_UR_RESULT(g_urMultiResult, true);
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
                                                (char *)GetCurrentAccountZcashBonsaiKey(),
                                                ZcashMultiSigWalletCurrentHandle());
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
static void GuiZcashOverviewTooLong(lv_obj_t *parent, DisplayPczt *data, lv_coord_t height);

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

#ifdef CYPHERPUNK_VERSION
    // Where the signing round has got to, and which wallet it is for. A multi-sig spend
    // takes several passes between co-signers, and without this the device gives the user
    // no way to tell a first signature from a last one.
    uint32_t present = 0;
    uint32_t required = 0;
    // A PCZT carrying its own ZIP 48 descriptor names the policy its signature commits
    // to, so it is preferred over whatever wallet the user happens to have selected – and
    // for such a spend the device may hold no wallet at all. It is the same opaque type
    // either way, so everything below is unchanged.
    ZcashMultiSigWallet *embedded = zcash_pczt_embedded_multi_sig_wallet(g_checkedPczt);
    // Nothing was imported for a user to have named, so a spend whose policy came from the
    // PCZT shows no name; the receive address below is what identifies the wallet.
    ZcashMultiSigWalletItem_t *walletItem =
        (embedded != NULL) ? NULL : ZcashMultiSigWalletCurrent();
    ZcashMultiSigWallet *walletHandle =
        (embedded != NULL) ? embedded : ZcashMultiSigWalletCurrentHandle();
    if (walletHandle != NULL &&
            zcash_multi_sig_signature_status(g_checkedPczt, walletHandle,
                                             &present, &required)) {
        uint8_t threshold = 0;
        uint8_t total = 0;
        char status[BUFFER_SIZE_256] = {0};
        char policy[BUFFER_SIZE_32] = {0};
        if (zcash_multi_sig_wallet_policy(walletHandle, &threshold, &total)) {
            snprintf_s(policy, sizeof(policy), "%u-of-%u", threshold, total);
        }

        // The wallet's first receive address, for the user to compare against the one the
        // group published. It is the only thing here that identifies *which* multi-sig
        // wallet is being spent from independently of what the transaction claims, which
        // is what makes it worth the line it costs.
        SimpleResponse_c_char *address =
            zcash_multi_sig_wallet_address(walletHandle, false, 0, GetZcashNetworkType());
        const char *addressText =
            (address != NULL && address->error_code == 0) ? address->data : "";

        // The name earns a line only when it says something the policy does not: an
        // imported wallet is named after its policy until renaming exists, so showing
        // both would read `2-of-3  2-of-3  1/2`. A stateless spend has no stored wallet
        // and so no name at all.
        const char *name =
            (walletItem != NULL && strcmp(walletItem->name, policy) != 0) ? walletItem->name : "";

        // Composed in one call: `snprintf_s` is `snprintf`, which returns the length it
        // would have written, so accumulating that into an offset can walk past the end
        // of the buffer.
        // The count is before this device signs, so it is what the PCZT arrived with.
        snprintf_s(status, sizeof(status), "%s%s%s  %lu/%lu%s%s",
                   name, name[0] != '\0' ? "  " : "", policy,
                   (unsigned long)present, (unsigned long)required,
                   addressText[0] != '\0' ? "\n" : "", addressText);

        if (address != NULL) {
            free_simple_response_c_char(address);
        }

        last_view = CreateTransactionItemView(parent, _("multi_signature_title"), status,
                                              last_view);
    }

    if (embedded != NULL) {
        free_zcash_multi_sig_wallet(embedded);
    }
#endif

    if (data->transparent != NULL) {
        last_view = GuiZcashOverviewTransparent(parent, last_view, data->transparent);
    }

    if (data->orchard != NULL) {
        last_view = GuiZcashOverviewShielded(parent, last_view, data->orchard, _("Orchard"));
    }

    if (data->ironwood != NULL) {
        last_view = GuiZcashOverviewShielded(parent, last_view, data->ironwood, _("Ironwood"));
    }

    if (g_reviewOverflowed) {
        GuiZcashOverviewTooLong(parent, data, height);
    }
}

/// Replaces a review that ran out of page with a page that says so.
///
/// Reached only when the outputs do not fit, which the layout above discovers as it
/// goes. Showing the ones that did fit would be worse than useless: the transaction
/// cannot be signed here, and a list cut off at an arbitrary point invites the reader to
/// believe they have seen it.
static void GuiZcashOverviewTooLong(lv_obj_t *parent, DisplayPczt *data, lv_coord_t height)
{
    uint32_t outputs = 0;
    if (data->transparent != NULL) {
        outputs += data->transparent->to->size;
    }
    if (data->orchard != NULL) {
        outputs += data->orchard->to->size;
    }
    if (data->ironwood != NULL) {
        outputs += data->ironwood->to->size;
    }

    lv_obj_clean(parent);
    lv_obj_set_size(parent, 408, height);

    char notice[BUFFER_SIZE_256] = {0};
    snprintf_s(notice, sizeof(notice),
               "This transaction pays %lu recipients, more than this device can show. It "
               "cannot be signed here. Ask the wallet for fewer recipients per transaction.",
               (unsigned long)outputs);

    lv_obj_t *last_view = CreateTransactionItemView(parent, _("Warning"), notice, NULL);
    last_view = CreateTransactionItemView(parent, _("Amount"), data->total_transfer_value,
                                          last_view);
    CreateTransactionItemView(parent, _("Fee"), data->fee_value, last_view);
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
            // What is shown gets thrown away by the caller, which rebuilds the page as a
            // refusal: a list broken off three quarters of the way down says nothing
            // useful about a transaction that cannot be signed here anyway.
            g_reviewOverflowed = true;
            break;
        }

    }

    // bottom padding
    height += 16;

    lv_obj_set_height(container, height);
    lv_obj_update_layout(container);

    return container;
}

#ifdef CYPHERPUNK_VERSION
/// Checks the PCZT against each stored wallet, leaving the one it belongs to selected.
///
/// A PCZT names its wallet only by the redeem script on the input, so the device has to
/// try them. Selecting the match here means the parse and signing paths keep reading
/// `ZcashMultiSigWalletCurrentHandle()` and see the right wallet, and a user who has
/// imported several never has to pick the right one before scanning.
static PtrT_TransactionCheckResult CheckAgainstStoredWallets(void *data, PtrString ufvk,
        uint8_t *sfp, uint32_t accountIndex, bool disabled, bool overUsb, bool shortSeed,
        bool passphraseWallet)
{
    int count = ZcashMultiSigWalletCount();
    if (count <= 0) {
        FreeCheckedPczt();
        return check_zcash_tx_cypherpunk(data, ufvk, sfp, accountIndex, disabled, overUsb,
                                         shortSeed, passphraseWallet, GetZcashNetworkType(),
                                         NULL, &g_checkedPczt);
    }

    int restore = ZcashMultiSigWalletCurrentIndex();
    PtrT_TransactionCheckResult firstError = NULL;
    for (int i = 0; i < count; i++) {
        // Start from the selected wallet, so with one stored — or in the ordinary case of
        // spending from the wallet on screen — this loop runs once, and any error the user
        // does see is the one for the wallet they thought they were using.
        int index = restore >= 0 ? (restore + i) % count : i;
        // A wallet imported on the other side of the passphrase is derived from a
        // different seed, so this session could not sign for it whatever the PCZT says.
        if (ZcashMultiSigWalletUsableByIndex(index) == NULL) {
            continue;
        }
        ZcashMultiSigWalletSetCurrent(index);
        FreeCheckedPczt();
        PtrT_TransactionCheckResult result =
            check_zcash_tx_cypherpunk(data, ufvk, sfp, accountIndex, disabled, overUsb,
                                      shortSeed, passphraseWallet, GetZcashNetworkType(),
                                      ZcashMultiSigWalletCurrentHandle(), &g_checkedPczt);
        if (result != NULL && result->error_code == 0) {
            if (firstError != NULL) {
                free_TransactionCheckResult(firstError);
            }
            return result;
        }
        if (firstError == NULL) {
            firstError = result;
        } else {
            free_TransactionCheckResult(result);
        }
    }

    ZcashMultiSigWalletSetCurrent(restore);
    FreeCheckedPczt();
    if (firstError == NULL) {
        // Every stored wallet belongs to the other side of the passphrase, so none was
        // tried. Check once with no wallet to get the ordinary “none of these inputs are
        // mine” answer rather than returning nothing at all.
        return check_zcash_tx_cypherpunk(data, ufvk, sfp, accountIndex, disabled, overUsb,
                                         shortSeed, passphraseWallet, GetZcashNetworkType(),
                                         NULL, &g_checkedPczt);
    }
    return firstError;
}
#endif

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
    return CheckAgainstStoredWallets(data, ufvk, sfp, zcash_account_index,
                                     !IsZcashSupportedForCurrentMnemonic(), overUsb, shortSeed,
                                     GetIsTempAccount());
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
            encodeResult = selectedSignFunc(data, sfp, zcashAccountIndex, true, shortSeed,
                                            GetIsTempAccount(), seed, 0,
                                            ZcashMultiSigWalletCurrentHandle());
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
        encodeResult = selectedSignFunc(data, sfp, zcashAccountIndex, false, shortSeed,
                                        GetIsTempAccount(), seed, len,
                                        ZcashMultiSigWalletCurrentHandle());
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
