#ifdef CYPHERPUNK_VERSION

#include "gui_zcash_manage_multisig_widgets.h"

#include <stdint.h>
#include <stddef.h>

#include "account_manager.h"
#include "gui.h"
#include "gui_button.h"
#include "gui_hintbox.h"
#include "gui_keyboard.h"
#include "gui_keyboard_hintbox.h"
#include "gui_page.h"
#include "gui_status_bar.h"
#include "gui_views.h"
#include "gui_zcash.h"
#include "librust_c.h"
#include "secret_cache.h"
#include "user_memory.h"
#include "zcash_multi_sig_wallet_manager.h"

typedef enum {
    ZCASH_MANAGE_TILE_LIST = 0,
    ZCASH_MANAGE_TILE_DETAIL,
    ZCASH_MANAGE_TILE_ADDRESSES,
} ZcashManageTile;

/// Addresses shown per page of the verification list.
#define ADDRESSES_PER_PAGE 5

static PageWidget_t *g_pageWidget = NULL;
static KeyboardWidget_t *g_keyboardWidget = NULL;
static lv_obj_t *g_noticeWindow = NULL;
static lv_obj_t *g_tileView = NULL;
static lv_obj_t *g_listTile = NULL;
static lv_obj_t *g_detailTile = NULL;
static lv_obj_t *g_addressTile = NULL;
static ZcashManageTile g_currentTile = ZCASH_MANAGE_TILE_LIST;
/// Which wallet the detail tile is showing. Held as an index rather than a pointer
/// because deleting compacts the array underneath us.
static int g_detailIndex = -1;
/// First address index on the page the verification list is showing.
static uint32_t g_addressPage = 0;

static void BuildList(void);
static void BuildDetail(void);
static void BuildAddresses(void);
static void GotoTile(ZcashManageTile tile);

static void WalletRowHandler(lv_event_t *e)
{
    g_detailIndex = (int)(uintptr_t)lv_event_get_user_data(e);
    GotoTile(ZCASH_MANAGE_TILE_DETAIL);
}

static void BackToListHandler(lv_event_t *e)
{
    GotoTile(ZCASH_MANAGE_TILE_LIST);
}

static void SetCurrentHandler(lv_event_t *e)
{
    ZcashMultiSigWalletSetCurrent(g_detailIndex);
    GotoTile(ZCASH_MANAGE_TILE_LIST);
}

static void SaveHandler(lv_event_t *e)
{
    ZcashMultiSigWalletItem_t *item = ZcashMultiSigWalletByIndex(g_detailIndex);
    if (item == NULL) {
        GotoTile(ZCASH_MANAGE_TILE_LIST);
        return;
    }
    // Storing needs no seed — the own-key check ran at import — so unlike deleting this
    // asks for no password. `ZcashMultiSigWalletAdd` takes the index the session wallet
    // had, so the detail tile stays on the same wallet.
    int32_t error = ERR_MULTISIG_WALLET_CONFIG_INVALID;
    bool stored = ZcashMultiSigWalletAdd(item->name, item->descriptor, item->network,
                                         &error) != NULL;
    GotoTile(ZCASH_MANAGE_TILE_LIST);
    if (!stored) {
        g_noticeWindow = GuiCreateErrorCodeWindow(error, &g_noticeWindow, NULL);
    }
}

static void DeleteConfirmHandler(lv_event_t *e)
{
    GUI_DEL_OBJ(g_noticeWindow);
    ZcashMultiSigWalletItem_t *item = ZcashMultiSigWalletByIndex(g_detailIndex);
    // Nothing was written, so there is nothing for a password to authorise and no flash
    // write that could fail.
    if (item != NULL && ZcashMultiSigWalletIsForSession(item)) {
        ZcashMultiSigWalletDelete(item->descriptor);
        g_detailIndex = -1;
        GotoTile(ZCASH_MANAGE_TILE_LIST);
        return;
    }
    g_keyboardWidget = GuiCreateKeyboardWidget(g_pageWidget->contentZone);
    SetKeyboardWidgetSelf(g_keyboardWidget, &g_keyboardWidget);
    static uint16_t sig = SIG_MULTISIG_WALLET_IMPORT_VERIFY_PASSWORD;
    SetKeyboardWidgetSig(g_keyboardWidget, &sig);
}

static void DeleteHandler(lv_event_t *e)
{
    ZcashMultiSigWalletItem_t *item = ZcashMultiSigWalletByIndex(g_detailIndex);
    bool session = item != NULL && ZcashMultiSigWalletIsForSession(item);
    char title[BUFFER_SIZE_64] = {0};
    snprintf_s(title, sizeof(title), "%s %s?", session ? _("Discard") : _("Delete"),
               item != NULL ? item->name : "");
    g_noticeWindow = GuiCreateGeneralHintBox(&imgWarn, title,
                     _("manage_multi_wallet_delete_desc"), NULL,
                     _("Cancel"), WHITE_COLOR_OPA20, _("Delete"), DEEP_ORANGE_COLOR);
    lv_obj_add_event_cb(GuiGetHintBoxLeftBtn(g_noticeWindow), CloseHintBoxHandler,
                        LV_EVENT_CLICKED, &g_noticeWindow);
    lv_obj_add_event_cb(GuiGetHintBoxRightBtn(g_noticeWindow), DeleteConfirmHandler,
                        LV_EVENT_CLICKED, NULL);
}

void GuiZcashManageMultisigVerifyPasswordSuccess(void)
{
    GuiDeleteKeyboardWidget(g_keyboardWidget);
    ClearSecretCache();

    ZcashMultiSigWalletItem_t *item = ZcashMultiSigWalletByIndex(g_detailIndex);
    if (item == NULL) {
        GotoTile(ZCASH_MANAGE_TILE_LIST);
        return;
    }

    // False means the removal did not reach flash, so the wallet is back after the next
    // unlock. Saying so beats letting the user find out later.
    bool persisted = ZcashMultiSigWalletDelete(item->descriptor);
    g_detailIndex = -1;
    GotoTile(ZCASH_MANAGE_TILE_LIST);
    if (!persisted) {
        g_noticeWindow = GuiCreateErrorCodeWindow(ERR_MULTISIG_WALLET_CONFIG_INVALID,
                         &g_noticeWindow, NULL);
    }
}

void GuiZcashManageMultisigPasswordErrorCount(void *param)
{
    PasswordVerifyResult_t *passwordVerifyResult = (PasswordVerifyResult_t *)param;
    GuiShowErrorNumber(g_keyboardWidget, passwordVerifyResult);
}

/// A labeled read-only field, laid out like the import screen's.
static lv_obj_t *CreateField(lv_obj_t *parent, const char *label, const char *value,
                             lv_coord_t y, lv_coord_t height)
{
    lv_obj_t *cont = GuiCreateContainerWithParent(parent, 408, height);
    lv_obj_set_style_radius(cont, 24, LV_PART_MAIN);
    lv_obj_set_style_bg_color(cont, WHITE_COLOR_OPA12, LV_PART_MAIN);
    lv_obj_align(cont, LV_ALIGN_DEFAULT, 36, y);

    lv_obj_t *title = GuiCreateNoticeLabel(cont, label);
    lv_obj_align(title, LV_ALIGN_DEFAULT, 24, 16);
    lv_obj_t *body = GuiCreateIllustrateLabel(cont, (char *)value);
    lv_obj_set_width(body, 360);
    lv_label_set_long_mode(body, LV_LABEL_LONG_WRAP);
    lv_obj_align(body, LV_ALIGN_DEFAULT, 24, 54);
    return cont;
}

static void VerifyAddressesHandler(lv_event_t *e)
{
    g_addressPage = 0;
    GotoTile(ZCASH_MANAGE_TILE_ADDRESSES);
}

static void BackToDetailHandler(lv_event_t *e)
{
    GotoTile(ZCASH_MANAGE_TILE_DETAIL);
}

static void AddressPrevHandler(lv_event_t *e)
{
    if (g_addressPage >= ADDRESSES_PER_PAGE) {
        g_addressPage -= ADDRESSES_PER_PAGE;
        BuildAddresses();
    }
}

static void AddressNextHandler(lv_event_t *e)
{
    g_addressPage += ADDRESSES_PER_PAGE;
    BuildAddresses();
}

/// The wallet's external addresses, a page at a time, for comparing against whatever the
/// coordinator derives. The import screen shows only index 0, which proves the two agree
/// about the first address and nothing else.
static void BuildAddresses(void)
{
    lv_obj_clean(g_addressTile);

    ZcashMultiSigWalletItem_t *item = ZcashMultiSigWalletByIndex(g_detailIndex);
    if (item == NULL) {
        return;
    }
    ZcashMultiSigWallet *wallet =
        import_zcash_multi_sig_wallet(item->descriptor, item->name, "", item->network);
    if (wallet == NULL) {
        return;
    }

    for (uint32_t i = 0; i < ADDRESSES_PER_PAGE; i++) {
        uint32_t index = g_addressPage + i;
        char label[BUFFER_SIZE_32] = {0};
        snprintf_s(label, sizeof(label), "%lu", (unsigned long)index);
        SimpleResponse_c_char *address =
            zcash_multi_sig_wallet_address(wallet, false, index, item->network);
        CreateField(g_addressTile, label,
                    address != NULL && address->error_code == 0 ? address->data : "",
                    i * 116, 108);
        if (address != NULL) {
            free_simple_response_c_char(address);
        }
    }
    free_zcash_multi_sig_wallet(wallet);

    if (g_addressPage >= ADDRESSES_PER_PAGE) {
        lv_obj_t *prev = GuiCreateTextBtn(g_addressTile, "<");
        lv_obj_set_size(prev, 96, 66);
        lv_obj_align(prev, LV_ALIGN_TOP_LEFT, 36, ADDRESSES_PER_PAGE * 116 + 8);
        lv_obj_add_event_cb(prev, AddressPrevHandler, LV_EVENT_CLICKED, NULL);
    }
    lv_obj_t *next = GuiCreateTextBtn(g_addressTile, ">");
    lv_obj_set_size(next, 96, 66);
    lv_obj_align(next, LV_ALIGN_TOP_RIGHT, -36, ADDRESSES_PER_PAGE * 116 + 8);
    lv_obj_add_event_cb(next, AddressNextHandler, LV_EVENT_CLICKED, NULL);
}

static void BuildList(void)
{
    lv_obj_clean(g_listTile);

    int count = ZcashMultiSigWalletCount();
    if (count <= 0) {
        lv_obj_t *label = GuiCreateNoticeLabel(g_listTile,
                                               _("multisig_import_wallet_invalid_desc"));
        lv_obj_set_width(label, 408);
        lv_label_set_long_mode(label, LV_LABEL_LONG_WRAP);
        lv_obj_align(label, LV_ALIGN_TOP_MID, 0, 36);
        return;
    }

    int current = ZcashMultiSigWalletCurrentIndex();
    for (int i = 0; i < count; i++) {
        // Skips wallets belonging to the other side of the passphrase: this session holds
        // a different seed and could not sign for them.
        ZcashMultiSigWalletItem_t *item = ZcashMultiSigWalletUsableByIndex(i);
        if (item == NULL) {
            continue;
        }
        lv_obj_t *btn = GuiCreateContainerWithParent(g_listTile, 408, 84);
        lv_obj_align(btn, LV_ALIGN_TOP_MID, 0, i * 96);
        lv_obj_set_style_radius(btn, 24, LV_PART_MAIN);
        lv_obj_set_style_bg_color(btn, WHITE_COLOR_OPA12, LV_PART_MAIN);
        lv_obj_add_flag(btn, LV_OBJ_FLAG_CLICKABLE);
        lv_obj_add_event_cb(btn, WalletRowHandler, LV_EVENT_CLICKED,
                            (void *)(uintptr_t)i);

        lv_obj_t *name = GuiCreateIllustrateLabel(btn, item->name);
        lv_obj_align(name, LV_ALIGN_LEFT_MID, 24, 0);

        // A session wallet is gone at the next unlock, which the user has to be able to
        // see from the list rather than discover when a spend stops checking.
        bool session = ZcashMultiSigWalletIsForSession(item);
        // The selected wallet is the one a scanned PCZT is tried against first, so it is
        // worth showing even though checking no longer depends on getting it right. The
        // two tags stack when a wallet is both.
        if (i == current) {
            lv_obj_t *tag = GuiCreateNoticeLabel(btn, _("manage_multi_wallet_set_default"));
            lv_obj_align(tag, LV_ALIGN_RIGHT_MID, -24, session ? -14 : 0);
        }
        if (session) {
            lv_obj_t *tag = GuiCreateNoticeLabel(btn, _("Not Saved"));
            lv_obj_align(tag, LV_ALIGN_RIGHT_MID, -24, i == current ? 14 : 0);
        }
    }
}

static void BuildDetail(void)
{
    lv_obj_clean(g_detailTile);

    ZcashMultiSigWalletItem_t *item = ZcashMultiSigWalletByIndex(g_detailIndex);
    if (item == NULL) {
        return;
    }

    ZcashMultiSigWallet *wallet =
        import_zcash_multi_sig_wallet(item->descriptor, item->name, "", item->network);
    uint8_t threshold = 0;
    uint8_t total = 0;
    char policy[32] = {0};
    if (wallet != NULL && zcash_multi_sig_wallet_policy(wallet, &threshold, &total)) {
        snprintf_s(policy, sizeof(policy), "%u of %u", threshold, total);
    }
    CreateField(g_detailTile, _("Policy"), policy, 0, 100);

    // The first receive address, as at import: it is the short thing a user can actually
    // compare against the coordinator, where the descriptor is far too long to read.
    if (wallet != NULL) {
        SimpleResponse_c_char *address =
            zcash_multi_sig_wallet_address(wallet, false, 0, item->network);
        CreateField(g_detailTile, _("Address"),
                    address != NULL && address->error_code == 0 ? address->data : "",
                    116, 140);
        if (address != NULL) {
            free_simple_response_c_char(address);
        }
        free_zcash_multi_sig_wallet(wallet);
    }

    // A session wallet needs a fourth button, and four at the stored wallet's spacing
    // run past the tile — so its rows are tightened rather than the stored layout being
    // churned to match.
    bool session = ZcashMultiSigWalletIsForSession(item);
    lv_coord_t y = session ? 270 : 288;
    const lv_coord_t step = session ? 68 : 82;

    lv_obj_t *verifyBtn = GuiCreateTextBtn(g_detailTile, _("Verify"));
    lv_obj_set_size(verifyBtn, 408, 66);
    lv_obj_align(verifyBtn, LV_ALIGN_TOP_MID, 0, y);
    lv_obj_add_event_cb(verifyBtn, VerifyAddressesHandler, LV_EVENT_CLICKED, NULL);
    y += step;

    if (session) {
        lv_obj_t *saveBtn = GuiCreateTextBtn(g_detailTile, _("Save"));
        lv_obj_set_size(saveBtn, 408, 66);
        lv_obj_align(saveBtn, LV_ALIGN_TOP_MID, 0, y);
        lv_obj_add_event_cb(saveBtn, SaveHandler, LV_EVENT_CLICKED, NULL);
        y += step;
    }

    lv_obj_t *setBtn = GuiCreateTextBtn(g_detailTile, _("manage_multi_wallet_set_default"));
    lv_obj_set_size(setBtn, 408, 66);
    lv_obj_align(setBtn, LV_ALIGN_TOP_MID, 0, y);
    lv_obj_add_event_cb(setBtn, SetCurrentHandler, LV_EVENT_CLICKED, NULL);
    y += step;

    lv_obj_t *delBtn = GuiCreateTextBtn(g_detailTile, session ? _("Discard") : _("Delete"));
    lv_obj_set_size(delBtn, 408, 66);
    lv_obj_align(delBtn, LV_ALIGN_TOP_MID, 0, y);
    lv_obj_set_style_bg_color(delBtn, DEEP_ORANGE_COLOR, LV_PART_MAIN);
    lv_obj_add_event_cb(delBtn, DeleteHandler, LV_EVENT_CLICKED, NULL);
}

static void GotoTile(ZcashManageTile tile)
{
    g_currentTile = tile;
    if (tile == ZCASH_MANAGE_TILE_LIST) {
        BuildList();
        SetMidBtnLabel(g_pageWidget->navBarWidget, NVS_BAR_MID_LABEL,
                       _("wallet_profile_multi_sign_title"));
        SetNavBarLeftBtn(g_pageWidget->navBarWidget, NVS_BAR_RETURN,
                         CloseCurrentViewHandler, NULL);
    } else if (tile == ZCASH_MANAGE_TILE_DETAIL) {
        BuildDetail();
        SetMidBtnLabel(g_pageWidget->navBarWidget, NVS_BAR_MID_LABEL,
                       _("manage_multi_wallet_detail_title"));
        SetNavBarLeftBtn(g_pageWidget->navBarWidget, NVS_BAR_RETURN, BackToListHandler,
                         NULL);
    } else {
        BuildAddresses();
        SetMidBtnLabel(g_pageWidget->navBarWidget, NVS_BAR_MID_LABEL, _("Address"));
        SetNavBarLeftBtn(g_pageWidget->navBarWidget, NVS_BAR_RETURN, BackToDetailHandler,
                         NULL);
    }
    lv_obj_set_tile_id(g_tileView, tile, 0, LV_ANIM_OFF);
}

void GuiZcashManageMultisigWidgetsInit(void)
{
    g_pageWidget = CreatePageWidget();
    lv_obj_t *cont = g_pageWidget->contentZone;

    g_tileView = GuiCreateTileView(cont);
    g_listTile = lv_tileview_add_tile(g_tileView, ZCASH_MANAGE_TILE_LIST, 0, LV_DIR_HOR);
    g_detailTile = lv_tileview_add_tile(g_tileView, ZCASH_MANAGE_TILE_DETAIL, 0, LV_DIR_HOR);
    g_addressTile = lv_tileview_add_tile(g_tileView, ZCASH_MANAGE_TILE_ADDRESSES, 0, LV_DIR_HOR);

    g_detailIndex = -1;
    GotoTile(ZCASH_MANAGE_TILE_LIST);
}

void GuiZcashManageMultisigWidgetsDeInit(void)
{
    if (g_keyboardWidget != NULL) {
        GuiDeleteKeyboardWidget(g_keyboardWidget);
        g_keyboardWidget = NULL;
    }
    GUI_DEL_OBJ(g_noticeWindow);
    if (g_pageWidget != NULL) {
        DestroyPageWidget(g_pageWidget);
        g_pageWidget = NULL;
    }
    g_tileView = NULL;
    g_listTile = NULL;
    g_detailTile = NULL;
    g_addressTile = NULL;
    g_addressPage = 0;
    g_detailIndex = -1;
    ClearSecretCache();
}

void GuiZcashManageMultisigWidgetsRefresh(void)
{
    if (g_pageWidget != NULL) {
        GotoTile(g_currentTile);
    }
}

#endif /* CYPHERPUNK_VERSION */
