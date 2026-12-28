#include "secret_cache.h"
#include "gui_standard_receive_widgets.h"
#include "gui_status_bar.h"
#include "gui_chain.h"
#include "gui_views.h"
#include "gui_hintbox.h"
#include "account_public_info.h"
#include "librust_c.h"
#include "assert.h"
#include "gui_keyboard.h"
#include "draw/lv_draw_mask.h"
#include "stdio.h"
#include "user_utils.h"
#include "inttypes.h"
#include "gui_home_widgets.h"
#include "gui_fullscreen_mode.h"
#include "keystore.h"
#include "gui_page.h"
#include "gui.h"
#include "gui_tutorial_widgets.h"
#include "account_manager.h"
#include "gui_button.h"
#ifdef COMPILE_SIMULATOR
#include "simulator_mock_define.h"
#endif

#define GENERAL_ADDRESS_INDEX_MAX                           999999999
#define LEDGER_LIVE_ADDRESS_INDEX_MAX                       9
#define ADDRESS_LONE_MODE_LEN                               (24)

typedef enum {
    RECEIVE_TILE_QRCODE = 0,
    RECEIVE_TILE_SWITCH_ACCOUNT,
    RECEIVE_TILE_ADDRESS_SETTINGS,

    RECEIVE_TILE_BUTT,
} StandardReceiveTile;

typedef struct {
    lv_obj_t *addressCountLabel;
    lv_obj_t *addressLabel;
    lv_obj_t *checkBox;
    lv_obj_t *checkedImg;
    lv_obj_t *uncheckedImg;
} SwitchAddressWidgetsItem_t;

typedef struct {
    lv_obj_t *checkBox;
    lv_obj_t *checkedImg;
    lv_obj_t *uncheckedImg;
} PathWidgetsItem_t;

typedef struct {
    lv_obj_t *cont;
    lv_obj_t *tileView;
    lv_obj_t *tileQrCode;
    lv_obj_t *tileSwitchAccount;
    lv_obj_t *tileChangePath;
    lv_obj_t *attentionCont;
    lv_obj_t *qrCodeCont;
    lv_obj_t *qrCode;
    lv_obj_t *addressLabel;
    lv_obj_t *addressCountLabel;
    lv_obj_t *moreCont;
    lv_obj_t *addressButton;
    lv_obj_t *leftBtnImg;
    lv_obj_t *rightBtnImg;
    lv_obj_t *confirmBtn;
    lv_obj_t *inputAddressLabel;
    lv_obj_t *overflowLabel;
    lv_obj_t *confirmAccountBtn;
    lv_obj_t *confirmIndexBtn;
    lv_obj_t *inputAccountLabel;
    lv_obj_t *inputAccountCont;
    lv_obj_t *inputAccountKeyboard;
    SwitchAddressWidgetsItem_t switchAddressWidgets[5];
    char arAddress[44];
#ifdef CYPHERPUNK_VERSION
    lv_obj_t *tileAddressSettings;
    lv_obj_t *addressArrow;
    lv_obj_t *noticeLabel;
    lv_obj_t *confirmAddressTypeBtn;
    PathWidgetsItem_t addressTypeWidgets[3];
#endif
} StandardReceiveWidgets_t;

typedef struct {
    uint32_t index;
    char address[ADDRESS_MAX_LEN];
    char path[32];
} AddressDataItem_t;

typedef struct {
    char title[32];
    char subTitle[32];
    char path[32];
} PathItem_t;

static void GuiCreateMoreWidgets(lv_obj_t *parent);
static void GuiStandardReceiveGotoTile(StandardReceiveTile tile);
static void GuiCreateQrCodeWidget(lv_obj_t *parent);
static void GuiCreateSwitchAddressWidget(lv_obj_t *parent);
static void GuiCreateSwitchAddressButtons(lv_obj_t *parent);
#ifdef CYPHERPUNK_VERSION
static void OpenZcashVerifyHandler(lv_event_t *e);
static void OpenZcashAddressSettingsHandler(lv_event_t *e);
static void GuiCreateZcashAddressSettingsWidget(lv_obj_t *parent);
static void RefreshZcashAddressTypes(void);
static void RefreshZcashAddressLines(void);
#endif
static bool IsZcashReceive(void);

static void RefreshQrCode(void);
static void RefreshSwitchAccount(void);
static int GetMaxAddressIndex(void);
/// One overflow-menu row, and the slack the hint box needs around however many there are.
#define MORE_ROW_HEIGHT 84
#define MORE_BOX_PADDING 48
/// How far below the top of the hint box the first row sits.
#define MORE_BOX_TOP_INSET 24

static void GetAttentionText(char* text);

static void CloseAttentionHandler(lv_event_t *e);
static void MoreHandler(lv_event_t *e);
#ifdef CYPHERPUNK_VERSION
static void ZcashMultisigKeyHandler(lv_event_t *e);
static void ZcashManageMultisigHandler(lv_event_t *e);
#endif
static void TutorialHandler(lv_event_t *e);
#ifdef CYPHERPUNK_VERSION
static void ZcashNetworkHandler(lv_event_t *e);
#endif
static void LeftBtnHandler(lv_event_t *e);
static void RightBtnHandler(lv_event_t *e);
static bool IsAccountSwitchable();
static bool HasMoreBtn();
static void SwitchAddressHandler(lv_event_t *e);
static void OpenSwitchAddressHandler(lv_event_t *e);
static void SetCurrentSelectIndex(uint32_t selectIndex);
static uint32_t GetCurrentSelectIndex();
static void ConfirmHandler(lv_event_t *e);
static void UpdateConfirmBtn(void);
static bool ShouldRenderSwitchBtn();

static void ModelGetAddress(uint32_t index, AddressDataItem_t *item);
static void JumpToAccountHandler(lv_event_t *e);
static void GuiCreateGotoAddressWidgets(lv_obj_t *parent);
static void CloseSwitchAddressHandler(lv_event_t *e);
static void InputAddressIndexKeyboardHandler(lv_event_t *e);
static void SetKeyboardValid(bool validation);
static void UpdateConfirmIndexBtn(void);
static void RefreshSwitchAddress(void);

#ifdef WEB3_VERSION
static uint32_t* GetCosmosChainCurrentSelectIndex();
#endif

static StandardReceiveWidgets_t g_standardReceiveWidgets;
static StandardReceiveTile g_StandardReceiveTileNow;
static HOME_WALLET_CARD_ENUM g_chainCard;

// to do: stored.
static uint32_t g_showIndex;
static uint32_t g_tmpIndex = 0;
static uint32_t g_selectIndex[3] = {0};
static uint32_t g_suiSelectIndex[3] = {0};
static uint32_t g_iotaSelectIndex[3] = {0};
static uint32_t g_stellarSelectIndex[3] = {0};
static uint32_t g_aptosSelectIndex[3] = {0};
static uint32_t g_xrpSelectIndex[3] = {0};
static uint32_t g_babylonChainSelectIndex[3] = {0};
static uint32_t g_neutaroChainSelectIndex[3] = {0};
static uint32_t g_tiaChainSelectIndex[3] = {0};
static uint32_t g_ntrnChainSelectIndex[3] = {0};
static uint32_t g_dymChainSelectIndex[3] = {0};
static uint32_t g_osmoChainSelectIndex[3] = {0};
static uint32_t g_injChainSelectIndex[3] = {0};
static uint32_t g_atomChainSelectIndex[3] = {0};
static uint32_t g_croChainSelectIndex[3] = {0};
static uint32_t g_kavaChainSelectIndex[3] = {0};
static uint32_t g_lunaChainSelectIndex[3] = {0};
static uint32_t g_axlChainSelectIndex[3] = {0};
static uint32_t g_aktChainSelectIndex[3] = {0};
static uint32_t g_strdChainSelectIndex[3] = {0};
static uint32_t g_scrtChainSelectIndex[3] = {0};
static uint32_t g_bldChainSelectIndex[3] = {0};
static uint32_t g_ctkChainSelectIndex[3] = {0};
static uint32_t g_evmosChainSelectIndex[3] = {0};
static uint32_t g_starsChainSelectIndex[3] = {0};
static uint32_t g_xprtChainSelectIndex[3] = {0};
static uint32_t g_sommChainSelectIndex[3] = {0};
static uint32_t g_junoChainSelectIndex[3] = {0};
static uint32_t g_irisChainSelectIndex[3] = {0};
static uint32_t g_dvpnChainSelectIndex[3] = {0};
static uint32_t g_rowanChainSelectIndex[3] = {0};
static uint32_t g_regenChainSelectIndex[3] = {0};
static uint32_t g_bootChainSelectIndex[3] = {0};
static uint32_t g_gravChainSelectIndex[3] = {0};
static uint32_t g_ixoChainSelectIndex[3] = {0};
static uint32_t g_ngmChainSelectIndex[3] = {0};
static uint32_t g_iovChainSelectIndex[3] = {0};
static uint32_t g_umeeChainSelectIndex[3] = {0};
static uint32_t g_qckChainSelectIndex[3] = {0};
static uint32_t g_tgdChainSelectIndex[3] = {0};
static uint32_t g_thorChainSelectIndex[3] = {0};

static PageWidget_t *g_pageWidget;
static bool g_inputAccountValid = true;

#ifdef CYPHERPUNK_VERSION
typedef enum {
    ZCASH_ADDRESS_UNIFIED = 0,
    ZCASH_ADDRESS_LEGACY,
    ZCASH_ADDRESS_VAULT,

    ZCASH_ADDRESS_TYPE_NUM,
} ZcashAddressType;

// The address type the QR shows, the one picked in Address Settings and the legacy index.
// Only RAM holds them, and each visit to the screen starts over at the Unified Address.
static ZcashAddressType g_zcashAddressType;
static ZcashAddressType g_zcashSelectType;
static uint32_t g_zcashLegacyIndex;
#endif

__attribute__((weak)) bool IsCosmosChain(HOME_WALLET_CARD_ENUM index)
{
    return false;
}

static void JumpToAccountHandler(lv_event_t *e)
{
    GuiCreateGotoAddressWidgets(g_standardReceiveWidgets.tileSwitchAccount);
}

static void CloseSwitchAddressHandler(lv_event_t *e)
{
    lv_obj_add_flag(g_standardReceiveWidgets.inputAccountCont, LV_OBJ_FLAG_HIDDEN);
}

static void SetKeyboardValid(bool validation)
{
    if (validation) {
        if (lv_btnmatrix_has_btn_ctrl(g_standardReceiveWidgets.inputAccountKeyboard, 11, LV_BTNMATRIX_CTRL_DISABLED)) {
            lv_btnmatrix_clear_btn_ctrl(g_standardReceiveWidgets.inputAccountKeyboard, 11, LV_BTNMATRIX_CTRL_DISABLED);
        }
        lv_btnmatrix_set_btn_ctrl(g_standardReceiveWidgets.inputAccountKeyboard, 11, LV_BTNMATRIX_CTRL_CHECKED);
    } else {
        if (lv_btnmatrix_has_btn_ctrl(g_standardReceiveWidgets.inputAccountKeyboard, 11, LV_BTNMATRIX_CTRL_CHECKED)) {
            lv_btnmatrix_clear_btn_ctrl(g_standardReceiveWidgets.inputAccountKeyboard, 11, LV_BTNMATRIX_CTRL_CHECKED);
        }
        lv_btnmatrix_set_btn_ctrl(g_standardReceiveWidgets.inputAccountKeyboard, 11, LV_BTNMATRIX_CTRL_DISABLED);
    }
}

static void UpdateConfirmIndexBtn(void)
{
    // g_tmpIndex is your input address index
    // g_showIndex is the first address index of the current page
    RefreshSwitchAddress();
    RefreshQrCode();
    UpdateConfirmBtn();
}

static void RefreshSwitchAddress(void)
{
    AddressDataItem_t addressDataItem;

    uint32_t index = g_showIndex;
    bool end = false;
    for (uint32_t i = 0; i < 5; i++) {
        if (end) {
            lv_obj_add_flag(g_standardReceiveWidgets.switchAddressWidgets[i].addressCountLabel, LV_OBJ_FLAG_HIDDEN);
            lv_obj_add_flag(g_standardReceiveWidgets.switchAddressWidgets[i].addressLabel, LV_OBJ_FLAG_HIDDEN);
            lv_obj_add_flag(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, LV_OBJ_FLAG_HIDDEN);
            lv_obj_add_flag(g_standardReceiveWidgets.switchAddressWidgets[i].checkedImg, LV_OBJ_FLAG_HIDDEN);
            lv_obj_add_flag(g_standardReceiveWidgets.switchAddressWidgets[i].uncheckedImg, LV_OBJ_FLAG_HIDDEN);
            continue;
        }
        ModelGetAddress(index, &addressDataItem);
        lv_label_set_text_fmt(g_standardReceiveWidgets.switchAddressWidgets[i].addressCountLabel, "%s-%u", _("Address"), (unsigned int)(addressDataItem.index));
        char string[128] = {0};
        CutAndFormatString(string, sizeof(string), addressDataItem.address, 24);
        lv_label_set_text(g_standardReceiveWidgets.switchAddressWidgets[i].addressLabel, string);
        lv_obj_clear_flag(g_standardReceiveWidgets.switchAddressWidgets[i].addressCountLabel, LV_OBJ_FLAG_HIDDEN);
        lv_obj_clear_flag(g_standardReceiveWidgets.switchAddressWidgets[i].addressLabel, LV_OBJ_FLAG_HIDDEN);
        lv_obj_clear_flag(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, LV_OBJ_FLAG_HIDDEN);
        lv_obj_clear_flag(g_standardReceiveWidgets.switchAddressWidgets[i].checkedImg, LV_OBJ_FLAG_HIDDEN);
        lv_obj_clear_flag(g_standardReceiveWidgets.switchAddressWidgets[i].uncheckedImg, LV_OBJ_FLAG_HIDDEN);
        if (index == g_tmpIndex) {
            lv_obj_add_state(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, LV_STATE_CHECKED);
            lv_obj_clear_flag(g_standardReceiveWidgets.switchAddressWidgets[i].checkedImg, LV_OBJ_FLAG_HIDDEN);
            lv_obj_add_flag(g_standardReceiveWidgets.switchAddressWidgets[i].uncheckedImg, LV_OBJ_FLAG_HIDDEN);
        } else {
            lv_obj_clear_state(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, LV_STATE_CHECKED);
            lv_obj_add_flag(g_standardReceiveWidgets.switchAddressWidgets[i].checkedImg, LV_OBJ_FLAG_HIDDEN);
            lv_obj_clear_flag(g_standardReceiveWidgets.switchAddressWidgets[i].uncheckedImg, LV_OBJ_FLAG_HIDDEN);
        }
        if (index + 1 >= GetMaxAddressIndex()) {
            end = true;
        }
        index++;
    }
}

static void InputAddressIndexKeyboardHandler(lv_event_t *e)
{
    lv_event_code_t code = lv_event_get_code(e);
    lv_obj_t *obj = lv_event_get_target(e);
    uint32_t id = lv_btnmatrix_get_selected_btn(obj);
    lv_obj_draw_part_dsc_t *dsc;
    const char *txt;
    char input[16];
    unsigned int parsedIndex;
    uint32_t len;
    uint64_t longInt;

    if (code == LV_EVENT_CLICKED) {
        txt = lv_btnmatrix_get_btn_text(obj, id);
        strcpy_s(input, sizeof(input), lv_label_get_text(g_standardReceiveWidgets.inputAccountLabel));
        if (strcmp(txt, LV_SYMBOL_OK) == 0) {
            if (g_inputAccountValid) {
                if (sscanf(input, "%u", &parsedIndex) == 1) {
                    g_tmpIndex = parsedIndex;
                    g_showIndex = g_tmpIndex / 5 * 5;
                    RefreshSwitchAddress();
                    lv_obj_add_flag(g_standardReceiveWidgets.inputAccountCont, LV_OBJ_FLAG_HIDDEN);
                    g_inputAccountValid = false;
                    UpdateConfirmIndexBtn();
                }
            }
        } else if (strcmp(txt, "-") == 0) {
            len = strlen(input);
            if (len >= 1) {
                input[len - 1] = '\0';
                lv_label_set_text(g_standardReceiveWidgets.inputAccountLabel, input);
                lv_obj_add_flag(g_standardReceiveWidgets.overflowLabel, LV_OBJ_FLAG_HIDDEN);
                if (strlen(input) >= 1) {
                    g_inputAccountValid = true;
                } else {
                    g_inputAccountValid = false;
                }
            }
        } else if (strlen(input) < 15) {
            strcat(input, txt);
            longInt = strtol(input, NULL, 10);
            if (longInt >= GENERAL_ADDRESS_INDEX_MAX) {
                input[9] = '\0';
                lv_obj_clear_flag(g_standardReceiveWidgets.overflowLabel, LV_OBJ_FLAG_HIDDEN);
            } else {
                lv_obj_add_flag(g_standardReceiveWidgets.overflowLabel, LV_OBJ_FLAG_HIDDEN);
            }
            if (longInt > 0) {
                if (input[0] == '0') {
                    lv_label_set_text(g_standardReceiveWidgets.inputAccountLabel, input + 1);
                } else {
                    lv_label_set_text(g_standardReceiveWidgets.inputAccountLabel, input);
                }
            } else {
                lv_label_set_text(g_standardReceiveWidgets.inputAccountLabel, "0");
            }
            g_inputAccountValid = true;
        } else {
            g_inputAccountValid = false;
            printf("input to long\r\n");
        }
        SetKeyboardValid(g_inputAccountValid);
    } else if (code == LV_EVENT_DRAW_PART_BEGIN) {
        dsc = lv_event_get_draw_part_dsc(e);
        if (dsc->class_p == &lv_btnmatrix_class && dsc->type == LV_BTNMATRIX_DRAW_PART_BTN) {
            /*Change the draw descriptor of the 12th button*/
            if (dsc->id == 9) {
                dsc->label_dsc->opa = LV_OPA_TRANSP;
            } else if (dsc->id == 11) {
                dsc->rect_dsc->bg_color = ORANGE_COLOR;
                dsc->label_dsc->opa = LV_OPA_TRANSP;
            } else {
                dsc->rect_dsc->bg_color = DARK_GRAY_COLOR;
            }
        }
    } else if (code == LV_EVENT_DRAW_PART_END) {
        dsc = lv_event_get_draw_part_dsc(e);
        /*When the button matrix draws the buttons...*/
        if (dsc->class_p == &lv_btnmatrix_class && dsc->type == LV_BTNMATRIX_DRAW_PART_BTN) {
            /*Add custom content to the 4th button when the button itself was drawn*/
            if (dsc->id == 9 || dsc->id == 11) {
                lv_img_header_t header;
                lv_draw_img_dsc_t img_draw_dsc;
                lv_area_t a;
                const lv_img_dsc_t *imgDsc;
                lv_res_t res;
                imgDsc = dsc->id == 9 ? &imgBackspace : &imgCheck;
                res = lv_img_decoder_get_info(imgDsc, &header);
                if (res != LV_RES_OK)
                    return;
                a.x1 = dsc->draw_area->x1 + (lv_area_get_width(dsc->draw_area) - header.w) / 2;
                a.x2 = a.x1 + header.w - 1;
                a.y1 = dsc->draw_area->y1 + (lv_area_get_height(dsc->draw_area) - header.h) / 2;
                a.y2 = a.y1 + header.h - 1;
                lv_draw_img_dsc_init(&img_draw_dsc);
                img_draw_dsc.recolor = lv_color_black();
                if (lv_btnmatrix_get_selected_btn(obj) == dsc->id)
                    img_draw_dsc.recolor_opa = LV_OPA_30;

                lv_draw_img(dsc->draw_ctx, &img_draw_dsc, &a, imgDsc);
            }
        }
    }

}

static void GuiCreateGotoAddressWidgets(lv_obj_t *parent)
{
    lv_obj_t *cont, *label, *line, *closeBtn;
    static lv_point_t points[2] = {{0, 0}, {408, 0}};
    g_inputAccountValid = false;

    if (g_standardReceiveWidgets.inputAccountCont == NULL) {
        g_standardReceiveWidgets.inputAccountCont = GuiCreateHintBox(530);
        lv_obj_add_event_cb(lv_obj_get_child(g_standardReceiveWidgets.inputAccountCont, 0), CloseHintBoxHandler, LV_EVENT_CLICKED, &g_standardReceiveWidgets.inputAccountCont);
        cont = g_standardReceiveWidgets.inputAccountCont;

        label = GuiCreateNoticeLabel(cont, _("receive_btc_receive_change_address_title"));
        lv_obj_align(label, LV_ALIGN_TOP_LEFT, 36, 30 + 270);
        label = GuiCreateNoticeLabel(cont, "");
        lv_label_set_text_fmt(label, "%s-", _("Address"));
        lv_obj_align(label, LV_ALIGN_TOP_LEFT, 36, 108 + 270);
        g_standardReceiveWidgets.inputAccountLabel = GuiCreateTextLabel(cont, "");
        lv_obj_align(g_standardReceiveWidgets.inputAccountLabel, LV_ALIGN_TOP_LEFT, 38 + lv_obj_get_self_width(label), 108 + 260);
        label = GuiCreateIllustrateLabel(cont, _("receive_btc_receive_change_address_limit"));
        lv_obj_align(label, LV_ALIGN_TOP_LEFT, 36, 170 + 270);
        lv_obj_set_style_text_color(label, RED_COLOR, LV_PART_MAIN);
        lv_obj_add_flag(label, LV_OBJ_FLAG_HIDDEN);
        g_standardReceiveWidgets.overflowLabel = label;

        line = GuiCreateLine(cont, points, 2);
        lv_obj_align(line, LV_ALIGN_TOP_MID, 0, 160 + 270);

        lv_obj_t *keyboard = GuiCreateNumKeyboard(cont, InputAddressIndexKeyboardHandler, NUM_KEYBOARD_NORMAL, NULL);
        lv_obj_align(keyboard, LV_ALIGN_BOTTOM_MID, 0, -2);
        lv_obj_add_style(keyboard, &g_enterPressBtnmStyle, LV_STATE_PRESSED | LV_PART_ITEMS);
        lv_btnmatrix_set_btn_ctrl(keyboard, 11, LV_BTNMATRIX_CTRL_DISABLED);
        g_standardReceiveWidgets.inputAccountKeyboard = keyboard;

        closeBtn = GuiCreateImgButton(cont, &imgClose, 40, CloseSwitchAddressHandler, NULL);
        lv_obj_align(closeBtn, LV_ALIGN_TOP_RIGHT, -36, 27 + 270);
    } else {
        lv_label_set_text(g_standardReceiveWidgets.inputAccountLabel, "");
        lv_obj_clear_flag(g_standardReceiveWidgets.inputAccountCont, LV_OBJ_FLAG_HIDDEN);
        lv_obj_add_flag(g_standardReceiveWidgets.overflowLabel, LV_OBJ_FLAG_HIDDEN);
    }
}

void GuiStandardReceiveInit(uint8_t chain, const char *address)
{
    g_chainCard = chain;
#ifdef CYPHERPUNK_VERSION
    g_zcashAddressType = ZCASH_ADDRESS_UNIFIED;
    g_zcashLegacyIndex = 0;
#endif
    memset(g_standardReceiveWidgets.arAddress, 0, sizeof(g_standardReceiveWidgets.arAddress));
    if (address != NULL) {
        strcpy_s(g_standardReceiveWidgets.arAddress, sizeof(g_standardReceiveWidgets.arAddress), address);
    }
    g_showIndex = GetCurrentSelectIndex() / 5 * 5;
    g_pageWidget = CreatePageWidget();
    g_standardReceiveWidgets.cont = g_pageWidget->contentZone;
    g_standardReceiveWidgets.tileView = lv_tileview_create(g_standardReceiveWidgets.cont);
    lv_obj_set_style_bg_opa(g_standardReceiveWidgets.tileView, LV_OPA_0, LV_PART_SCROLLBAR & LV_STATE_SCROLLED);
    lv_obj_set_style_bg_opa(g_standardReceiveWidgets.tileView, LV_OPA_0, LV_PART_SCROLLBAR | LV_STATE_DEFAULT);
    g_standardReceiveWidgets.tileQrCode = lv_tileview_add_tile(g_standardReceiveWidgets.tileView, RECEIVE_TILE_QRCODE, 0, LV_DIR_HOR);
    GuiCreateQrCodeWidget(g_standardReceiveWidgets.tileQrCode);
    if (IsAccountSwitchable() || IsZcashReceive()) {
        g_standardReceiveWidgets.tileSwitchAccount = lv_tileview_add_tile(g_standardReceiveWidgets.tileView, RECEIVE_TILE_SWITCH_ACCOUNT, 0, LV_DIR_HOR);
        GuiCreateSwitchAddressWidget(g_standardReceiveWidgets.tileSwitchAccount);
        GuiCreateSwitchAddressButtons(g_standardReceiveWidgets.tileSwitchAccount);
    }
#ifdef CYPHERPUNK_VERSION
    if (IsZcashReceive()) {
        g_standardReceiveWidgets.tileAddressSettings = lv_tileview_add_tile(g_standardReceiveWidgets.tileView, RECEIVE_TILE_ADDRESS_SETTINGS, 0, LV_DIR_HOR);
        GuiCreateZcashAddressSettingsWidget(g_standardReceiveWidgets.tileAddressSettings);
    }
#endif
    lv_obj_clear_flag(g_standardReceiveWidgets.tileView, LV_OBJ_FLAG_SCROLLABLE);

    GuiStandardReceiveRefresh();
}

void GuiStandardReceiveDeInit(void)
{
    GUI_DEL_OBJ(g_standardReceiveWidgets.moreCont)
    GUI_DEL_OBJ(g_standardReceiveWidgets.attentionCont)
    GUI_DEL_OBJ(g_standardReceiveWidgets.cont)

    CLEAR_OBJECT(g_standardReceiveWidgets);
    g_StandardReceiveTileNow = 0;
    GuiFullscreenModeCleanUp();
    if (g_pageWidget != NULL) {
        DestroyPageWidget(g_pageWidget);
        g_pageWidget = NULL;
    }
}

void GuiStandardReceiveRefresh(void)
{
    char title[30];
    switch (g_StandardReceiveTileNow) {
    case RECEIVE_TILE_QRCODE:
        snprintf(title, sizeof(title), _("receive_coin_fmt"), GetCoinCardByIndex(g_chainCard)->coin);
        SetNavBarLeftBtn(g_pageWidget->navBarWidget, NVS_BAR_CLOSE, CloseTimerCurrentViewHandler, NULL);
        SetNavBarRightBtn(g_pageWidget->navBarWidget, NVS_BAR_SKIP, JumpToAccountHandler, NULL);
        SetCoinWallet(g_pageWidget->navBarWidget, g_chainCard, title);
        SetNavBarRightBtn(g_pageWidget->navBarWidget, HasMoreBtn() ? NVS_BAR_MORE_INFO : NVS_RIGHT_BUTTON_BUTT, MoreHandler, NULL);
        RefreshQrCode();
        break;
    case RECEIVE_TILE_SWITCH_ACCOUNT:
        SetNavBarLeftBtn(g_pageWidget->navBarWidget, NVS_BAR_RETURN, ReturnHandler, NULL);
        SetMidBtnLabel(g_pageWidget->navBarWidget, NVS_BAR_MID_LABEL,
                       IsZcashReceive() ? _("switch_address") : _("switch_account"));
        if (IsCosmosChain(g_chainCard)) {
            // only cosmos chain show the jump to account button
            SetNavBarRightBtn(g_pageWidget->navBarWidget, NVS_BAR_SKIP, JumpToAccountHandler, NULL);
        } else {
            SetNavBarRightBtn(g_pageWidget->navBarWidget, NVS_RIGHT_BUTTON_BUTT, NULL, NULL);
        }
        g_tmpIndex = GetCurrentSelectIndex();
        g_showIndex = g_tmpIndex / 5 * 5;
        if (ShouldRenderSwitchBtn()) {
            if (g_showIndex < 5) {
                lv_obj_set_style_img_opa(g_standardReceiveWidgets.leftBtnImg, LV_OPA_30, LV_PART_MAIN);
                lv_obj_set_style_img_opa(g_standardReceiveWidgets.rightBtnImg, LV_OPA_COVER, LV_PART_MAIN);
            } else if (g_showIndex >= GetMaxAddressIndex() - 5) {
                lv_obj_set_style_img_opa(g_standardReceiveWidgets.leftBtnImg, LV_OPA_COVER, LV_PART_MAIN);
                lv_obj_set_style_img_opa(g_standardReceiveWidgets.rightBtnImg, LV_OPA_30, LV_PART_MAIN);
            } else {
                lv_obj_set_style_img_opa(g_standardReceiveWidgets.leftBtnImg, LV_OPA_COVER, LV_PART_MAIN);
                lv_obj_set_style_img_opa(g_standardReceiveWidgets.rightBtnImg, LV_OPA_COVER, LV_PART_MAIN);
            }
        }
        UpdateConfirmBtn();
        break;
#ifdef CYPHERPUNK_VERSION
    case RECEIVE_TILE_ADDRESS_SETTINGS:
        SetNavBarLeftBtn(g_pageWidget->navBarWidget, NVS_BAR_RETURN, ReturnHandler, NULL);
        SetMidBtnLabel(g_pageWidget->navBarWidget, NVS_BAR_MID_LABEL, _("receive_btc_more_address_settings"));
        SetNavBarRightBtn(g_pageWidget->navBarWidget, NVS_RIGHT_BUTTON_BUTT, NULL, NULL);
        g_zcashSelectType = g_zcashAddressType;
        RefreshZcashAddressTypes();
        break;
#endif
    default:
        break;
    }
}

void GuiStandardReceivePrevTile(void)
{
    GuiStandardReceiveGotoTile(RECEIVE_TILE_QRCODE);
}

/// One row of the overflow menu. Rows stack downwards from the top of the hint box, which
/// `GuiCreateHintBox` draws against the bottom of the 800-pixel screen — so where a row
/// goes depends on how tall the box is, and the caller passes that along with the row.
static void CreateMoreRow(lv_obj_t *cont, uint16_t boxHeight, int row, const void *icon,
                          lv_event_cb_t handler, const char *text)
{
    lv_obj_t *btn = lv_btn_create(cont);
    lv_obj_set_size(btn, 456, MORE_ROW_HEIGHT);
    lv_obj_align(btn, LV_ALIGN_TOP_MID, 0,
                 800 - boxHeight + MORE_BOX_TOP_INSET + row * MORE_ROW_HEIGHT);
    lv_obj_set_style_bg_opa(btn, LV_OPA_TRANSP, LV_PART_MAIN);
    lv_obj_set_style_border_width(btn, 0, LV_PART_MAIN | LV_STATE_DEFAULT);
    lv_obj_set_style_outline_width(btn, 0, LV_PART_MAIN);
    lv_obj_set_style_shadow_width(btn, 0, LV_PART_MAIN);
    lv_obj_add_event_cb(btn, handler, LV_EVENT_CLICKED, NULL);
    lv_obj_t *img = GuiCreateImg(btn, icon);
    lv_obj_align(img, LV_ALIGN_CENTER, -186, 0);
    lv_obj_t *label = GuiCreateTextLabel(btn, text);
    lv_obj_align(label, LV_ALIGN_LEFT_MID, 60, 4);
}

static void GuiCreateMoreWidgets(lv_obj_t *parent)
{
    int rows = 1;
#ifdef CYPHERPUNK_VERSION
    bool zcash = g_chainCard == HOME_WALLET_CARD_ZEC;
    // Address settings and verification both need a viewing key, which a mnemonic
    // Zcash does not support has no way to produce; the other rows stand either
    // way.
    bool verifiable = IsZcashReceive();
    rows += (zcash ? 3 : 0) + (verifiable ? 2 : 0);
#endif
    uint16_t boxHeight = rows * MORE_ROW_HEIGHT + MORE_BOX_PADDING;
    g_standardReceiveWidgets.moreCont = GuiCreateHintBox(boxHeight);
    lv_obj_add_event_cb(lv_obj_get_child(g_standardReceiveWidgets.moreCont, 0), CloseHintBoxHandler, LV_EVENT_CLICKED, &g_standardReceiveWidgets.moreCont);
    lv_obj_t *cont = g_standardReceiveWidgets.moreCont;

    int row = 0;
#ifdef CYPHERPUNK_VERSION
    if (zcash) {
        CreateMoreRow(cont, boxHeight, row++, &imgTutorial, ZcashMultisigKeyHandler,
                      _("multi_signature_title"));
        CreateMoreRow(cont, boxHeight, row++, &imgTutorial, ZcashManageMultisigHandler,
                      _("wallet_profile_multi_sign_title"));
        CreateMoreRow(cont, boxHeight, row++, &imgTutorial, ZcashNetworkHandler,
                      _("wallet_profile_network_title"));
    }
    if (verifiable) {
        CreateMoreRow(cont, boxHeight, row++, &imgAddressType, OpenZcashAddressSettingsHandler,
                      _("receive_btc_more_address_settings"));
        CreateMoreRow(cont, boxHeight, row++, &imgVerifyAddress, OpenZcashVerifyHandler,
                      _("zcash_verify_entry"));
    }
#endif
    CreateMoreRow(cont, boxHeight, row, &imgTutorial, TutorialHandler, _("Tutorial"));
}

static void GuiStandardReceiveGotoTile(StandardReceiveTile tile)
{
    GUI_DEL_OBJ(g_standardReceiveWidgets.moreCont)
    g_StandardReceiveTileNow = tile;
    GuiStandardReceiveRefresh();
    lv_obj_set_tile_id(g_standardReceiveWidgets.tileView, g_StandardReceiveTileNow, 0, LV_ANIM_OFF);
}

lv_obj_t* CreateStandardReceiveQRCode(lv_obj_t* parent, uint16_t w, uint16_t h)
{
    lv_obj_t* qrcode = lv_qrcode_create(parent, w, BLACK_COLOR, WHITE_COLOR);
    lv_obj_add_flag(qrcode, LV_OBJ_FLAG_CLICKABLE);
    lv_obj_add_event_cb(qrcode, GuiFullscreenModeHandler, LV_EVENT_CLICKED, NULL);
    lv_qrcode_update(qrcode, "", 0);
    return qrcode;
}

static uint16_t GetAddrYExtend(void)
{
#ifdef WEB3_VERSION
    if (g_chainCard == HOME_WALLET_CARD_SUI || g_chainCard == HOME_WALLET_CARD_APT || g_chainCard == HOME_WALLET_CARD_IOTA) {
        return 30;
    }
#endif
    return 0;
}

#ifdef CYPHERPUNK_VERSION
static void OpenZcashVerifyHandler(lv_event_t *e)
{
    GUI_DEL_OBJ(g_standardReceiveWidgets.moreCont)
    GuiFrameOpenView(&g_zcashVerifyView);
}

/// Opens Address Settings, where the user picks which Zcash address the QR shows.
static void OpenZcashAddressSettingsHandler(lv_event_t *e)
{
    GuiStandardReceiveGotoTile(RECEIVE_TILE_ADDRESS_SETTINGS);
}

/// Checks the address type the user tapped and unchecks the others.
static void ZcashAddressTypeCheckHandler(lv_event_t *e)
{
    lv_obj_t *checkBox = lv_event_get_target(e);
    for (uint32_t i = 0; i < ZCASH_ADDRESS_TYPE_NUM; i++) {
        if (checkBox == g_standardReceiveWidgets.addressTypeWidgets[i].checkBox) {
            g_zcashSelectType = i;
        }
    }
    RefreshZcashAddressTypes();
}

/// Shows the picked address type on the QR.
static void ConfirmZcashAddressTypeHandler(lv_event_t *e)
{
    if (g_zcashSelectType != g_zcashAddressType) {
        g_zcashAddressType = g_zcashSelectType;
        GuiStandardReceiveGotoTile(RECEIVE_TILE_QRCODE);
    }
}

/// Marks the picked address type and enables the confirm button once it differs from the
/// one the QR shows.
static void RefreshZcashAddressTypes(void)
{
    for (uint32_t i = 0; i < ZCASH_ADDRESS_TYPE_NUM; i++) {
        PathWidgetsItem_t *item = &g_standardReceiveWidgets.addressTypeWidgets[i];
        bool checked = i == g_zcashSelectType;
        if (checked) {
            lv_obj_add_state(item->checkBox, LV_STATE_CHECKED);
            lv_obj_clear_flag(item->checkedImg, LV_OBJ_FLAG_HIDDEN);
            lv_obj_add_flag(item->uncheckedImg, LV_OBJ_FLAG_HIDDEN);
        } else {
            lv_obj_clear_state(item->checkBox, LV_STATE_CHECKED);
            lv_obj_add_flag(item->checkedImg, LV_OBJ_FLAG_HIDDEN);
            lv_obj_clear_flag(item->uncheckedImg, LV_OBJ_FLAG_HIDDEN);
        }
    }
    lv_opa_t opa = g_zcashSelectType != g_zcashAddressType ? LV_OPA_COVER : LV_OPA_30;
    lv_obj_set_style_bg_opa(g_standardReceiveWidgets.confirmAddressTypeBtn, opa, LV_PART_MAIN);
    lv_obj_set_style_text_opa(lv_obj_get_child(g_standardReceiveWidgets.confirmAddressTypeBtn, 0), opa, LV_PART_MAIN);
}

/// Builds Address Settings: the Unified Address, the legacy transparent address and the
/// vault. A wallet without a stored vault key sees the vault row disabled, with the reason.
/// Nothing is shown before the user confirms, so the vault address appears only after the
/// page has said that payments to it are publicly linked.
static void GuiCreateZcashAddressSettingsWidget(lv_obj_t *parent)
{
    bool hasVault = GetCurrentAccountZcashBonsaiKey() != NULL;
    // Only a short seed has no vault. A passphrase wallet has one the device doesn't store.
    const char *vaultSubTitle = hasVault ? _("Quantum-safe vault") :
                                GetCurrentAccountEntropyLen() < 32 ? _("Needs 24 words") :
                                GetIsTempAccount() ? _("Not shown with a passphrase") : _("Not available yet");
    const char *titles[ZCASH_ADDRESS_TYPE_NUM] = {
        _("Unified Address"), _("Legacy Transparent"), _("Bonsai Transparent"),
    };
    const char *subTitles[ZCASH_ADDRESS_TYPE_NUM] = {
        _("Orchard + Transparent"), "P2PKH (m/44'/133'/0')", vaultSubTitle,
    };
    static lv_point_t points[2] = {{0, 0}, {360, 0}};

    lv_obj_t *cont = GuiCreateContainerWithParent(parent, 408, 102 * ZCASH_ADDRESS_TYPE_NUM);
    lv_obj_align(cont, LV_ALIGN_TOP_MID, 0, 0);
    lv_obj_set_style_bg_color(cont, WHITE_COLOR, LV_PART_MAIN);
    lv_obj_set_style_bg_opa(cont, LV_OPA_10 + LV_OPA_2, LV_PART_MAIN);
    lv_obj_set_style_radius(cont, 24, LV_PART_MAIN);
    for (uint32_t i = 0; i < ZCASH_ADDRESS_TYPE_NUM; i++) {
        bool enabled = i != ZCASH_ADDRESS_VAULT || hasVault;
        lv_obj_t *title = GuiCreateTextLabel(cont, titles[i]);
        lv_obj_align(title, LV_ALIGN_TOP_LEFT, 24, 20 + 103 * i);
        lv_obj_t *subTitle = GuiCreateNoticeLabel(cont, subTitles[i]);
        lv_obj_align(subTitle, LV_ALIGN_TOP_LEFT, 24, 56 + 103 * i);
        if (i + 1 < ZCASH_ADDRESS_TYPE_NUM) {
            lv_obj_t *line = GuiCreateLine(cont, points, 2);
            lv_obj_align(line, LV_ALIGN_TOP_LEFT, 24, 102 * (i + 1));
        }

        PathWidgetsItem_t *item = &g_standardReceiveWidgets.addressTypeWidgets[i];
        item->checkBox = lv_btn_create(cont);
        lv_obj_set_size(item->checkBox, 408, 82);
        lv_obj_align(item->checkBox, LV_ALIGN_TOP_LEFT, 0, 10 + 102 * i);
        lv_obj_set_style_bg_opa(item->checkBox, LV_OPA_TRANSP, LV_PART_MAIN);
        lv_obj_set_style_bg_opa(item->checkBox, LV_OPA_TRANSP, LV_STATE_CHECKED);
        lv_obj_set_style_border_width(item->checkBox, 0, LV_PART_MAIN | LV_STATE_DEFAULT);
        lv_obj_set_style_outline_width(item->checkBox, 0, LV_PART_MAIN);
        lv_obj_set_style_shadow_width(item->checkBox, 0, LV_PART_MAIN);
        item->checkedImg = GuiCreateImg(item->checkBox, &imgMessageSelect);
        lv_obj_align(item->checkedImg, LV_ALIGN_CENTER, 162, 0);
        item->uncheckedImg = GuiCreateImg(item->checkBox, &imgUncheckCircle);
        lv_obj_align(item->uncheckedImg, LV_ALIGN_CENTER, 162, 0);
        if (enabled) {
            lv_obj_add_flag(item->checkBox, LV_OBJ_FLAG_CHECKABLE);
            lv_obj_add_event_cb(item->checkBox, ZcashAddressTypeCheckHandler, LV_EVENT_CLICKED, NULL);
        } else {
            lv_obj_set_style_text_opa(title, LV_OPA_56, LV_PART_MAIN);
            lv_obj_set_style_img_opa(item->uncheckedImg, LV_OPA_30, LV_PART_MAIN);
        }
    }

    lv_obj_t *notice = GuiCreateIllustrateLabel(parent,
                       _("A Bonsai Transparent address is quantum-safe, but it never changes, so anyone who sees two payments to it can tell they went to the same wallet."));
    lv_obj_set_width(notice, 408);
    lv_label_set_long_mode(notice, LV_LABEL_LONG_WRAP);
    lv_obj_set_style_text_opa(notice, LV_OPA_80, LV_PART_MAIN);
    lv_obj_align_to(notice, cont, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 24);

    lv_obj_t *btn = GuiCreateBtn(parent, USR_SYMBOL_CHECK);
    lv_obj_align(btn, LV_ALIGN_BOTTOM_RIGHT, -36, -24);
    lv_obj_add_event_cb(btn, ConfirmZcashAddressTypeHandler, LV_EVENT_CLICKED, NULL);
    g_standardReceiveWidgets.confirmAddressTypeBtn = btn;
}

/// Lays out the lines under the QR for the address type shown. A Unified Address is cut to
/// fit, while the legacy address and the vault are shown in full, so the lines below the
/// address move down to fit it. The vault also gets its publicly linked notice.
static void RefreshZcashAddressLines(void)
{
    lv_obj_update_layout(g_standardReceiveWidgets.addressLabel);
    lv_coord_t y = lv_obj_get_y(g_standardReceiveWidgets.addressLabel) +
                   lv_obj_get_height(g_standardReceiveWidgets.addressLabel) + 16;
    lv_obj_align(g_standardReceiveWidgets.addressCountLabel, LV_ALIGN_TOP_LEFT, 36, y);
    lv_obj_align(g_standardReceiveWidgets.addressButton, LV_ALIGN_TOP_MID, 0, y);
    if (g_zcashAddressType == ZCASH_ADDRESS_LEGACY) {
        lv_obj_clear_flag(g_standardReceiveWidgets.addressArrow, LV_OBJ_FLAG_HIDDEN);
    } else {
        lv_obj_add_flag(g_standardReceiveWidgets.addressArrow, LV_OBJ_FLAG_HIDDEN);
    }
    y += 36;
    if (g_zcashAddressType == ZCASH_ADDRESS_VAULT) {
        lv_obj_clear_flag(g_standardReceiveWidgets.noticeLabel, LV_OBJ_FLAG_HIDDEN);
        lv_obj_align(g_standardReceiveWidgets.noticeLabel, LV_ALIGN_TOP_MID, 0, y + 8);
        lv_obj_update_layout(g_standardReceiveWidgets.noticeLabel);
        y += 8 + lv_obj_get_height(g_standardReceiveWidgets.noticeLabel);
    } else {
        lv_obj_add_flag(g_standardReceiveWidgets.noticeLabel, LV_OBJ_FLAG_HIDDEN);
    }
    lv_obj_set_height(g_standardReceiveWidgets.qrCodeCont, LV_MAX(524, y + 24));
}
#endif

static void GuiCreateQrCodeWidget(lv_obj_t *parent)
{
    lv_obj_t *tempObj;
    uint16_t yOffset = 0;
    uint16_t addrYExtend = GetAddrYExtend();

    g_standardReceiveWidgets.qrCodeCont = GuiCreateContainerWithParent(parent, 408, 524 + addrYExtend);
    lv_obj_align(g_standardReceiveWidgets.qrCodeCont, LV_ALIGN_TOP_MID, 0, 0);
    lv_obj_set_style_bg_color(g_standardReceiveWidgets.qrCodeCont, DARK_BG_COLOR, LV_PART_MAIN);
    lv_obj_set_style_radius(g_standardReceiveWidgets.qrCodeCont, 24, LV_PART_MAIN);

    yOffset += 36;
    g_standardReceiveWidgets.qrCode = CreateStandardReceiveQRCode(g_standardReceiveWidgets.qrCodeCont, 336, 336);
    GuiFullscreenModeInit(480, 800, WHITE_COLOR);
    GuiFullscreenModeCreateObject(CreateStandardReceiveQRCode, 420, 420);

    lv_obj_align(g_standardReceiveWidgets.qrCode, LV_ALIGN_TOP_MID, 0, yOffset);
    yOffset += 336;

    yOffset += 16;
    g_standardReceiveWidgets.addressLabel = GuiCreateNoticeLabel(g_standardReceiveWidgets.qrCodeCont, "");
    lv_obj_set_width(g_standardReceiveWidgets.addressLabel, 336);
    lv_obj_align(g_standardReceiveWidgets.addressLabel, LV_ALIGN_TOP_MID, 0, yOffset);
    yOffset += 60;

    yOffset += 16;
    g_standardReceiveWidgets.addressCountLabel = GuiCreateIllustrateLabel(g_standardReceiveWidgets.qrCodeCont, "");
    lv_obj_align(g_standardReceiveWidgets.addressCountLabel, LV_ALIGN_TOP_LEFT, 36, yOffset + addrYExtend);

    g_standardReceiveWidgets.addressButton = lv_btn_create(g_standardReceiveWidgets.qrCodeCont);
    lv_obj_set_size(g_standardReceiveWidgets.addressButton, 336, 36);
    lv_obj_align(g_standardReceiveWidgets.addressButton, LV_ALIGN_TOP_MID, 0, 464 + addrYExtend);
    lv_obj_set_style_bg_opa(g_standardReceiveWidgets.addressButton, LV_OPA_TRANSP, LV_PART_MAIN);
    lv_obj_set_style_border_width(g_standardReceiveWidgets.addressButton, 0, LV_PART_MAIN | LV_STATE_DEFAULT);
    lv_obj_set_style_outline_width(g_standardReceiveWidgets.addressButton, 0, LV_PART_MAIN);
    lv_obj_set_style_shadow_width(g_standardReceiveWidgets.addressButton, 0, LV_PART_MAIN);
    if (IsAccountSwitchable() || IsZcashReceive()) {
        lv_obj_add_event_cb(g_standardReceiveWidgets.addressButton, OpenSwitchAddressHandler, LV_EVENT_CLICKED, NULL);
        tempObj = GuiCreateImg(g_standardReceiveWidgets.addressButton, &imgArrowRight);
        lv_obj_set_style_img_opa(tempObj, LV_OPA_80, LV_PART_MAIN);
        lv_obj_align(tempObj, LV_ALIGN_CENTER, 150, 0);
#ifdef CYPHERPUNK_VERSION
        g_standardReceiveWidgets.addressArrow = tempObj;
#endif
    }
#ifdef CYPHERPUNK_VERSION
    if (IsZcashReceive()) {
        g_standardReceiveWidgets.noticeLabel = GuiCreateIllustrateLabel(g_standardReceiveWidgets.qrCodeCont,
                                               _("Payments to this address are publicly linked."));
        lv_obj_set_width(g_standardReceiveWidgets.noticeLabel, 336);
        lv_label_set_long_mode(g_standardReceiveWidgets.noticeLabel, LV_LABEL_LONG_WRAP);
        lv_obj_set_style_text_color(g_standardReceiveWidgets.noticeLabel, ORANGE_COLOR, LV_PART_MAIN);
        lv_obj_add_flag(g_standardReceiveWidgets.noticeLabel, LV_OBJ_FLAG_HIDDEN);
    }
#endif

    const char* coin = GetCoinCardByIndex(g_chainCard)->coin;
    if (!GetFirstReceive(coin)) {
        char attentionText[1024];
        GetAttentionText(attentionText);
        g_standardReceiveWidgets.attentionCont = GuiCreateConfirmHintBox(&imgInformation, _("Attention"), attentionText, NULL, _("got_it"), WHITE_COLOR_OPA20);
        lv_obj_add_event_cb(GuiGetHintBoxRightBtn(g_standardReceiveWidgets.attentionCont), CloseAttentionHandler, LV_EVENT_CLICKED, NULL);
        SetFirstReceive(coin, true);
    }
}

void GetAttentionText(char* text)
{
    switch (g_chainCard) {
#ifdef WEB3_VERSION
    case HOME_WALLET_CARD_TRX:
        strcpy_s(text, 1024, _("receive_trx_hint"));
        break;
    case HOME_WALLET_CARD_TON:
        strcpy_s(text, 1024, _("receive_ton_hint"));
        break;
#endif
    default:
        snprintf_s(text, 1024, _("receive_coin_hint_fmt"), GetCoinCardByIndex(g_chainCard)->coin);
    }
}

static void GuiCreateSwitchAddressWidget(lv_obj_t *parent)
{
    // Create the account list page.
    uint32_t index;
    lv_obj_t *cont = GuiCreateContainerWithParent(parent, 408, 514);
    lv_obj_t *line;
    static lv_point_t points[2] = {{0, 0}, {360, 0}};
    lv_obj_align(cont, LV_ALIGN_TOP_MID, 0, 0);
    lv_obj_set_style_bg_color(cont, DARK_BG_COLOR, LV_PART_MAIN);
    lv_obj_set_style_radius(cont, 24, LV_PART_MAIN);
    index = 0;
    for (uint32_t i = 0; i < 5; i++) {
        g_standardReceiveWidgets.switchAddressWidgets[i].addressCountLabel = GuiCreateTextLabel(cont, "");
        lv_obj_align(g_standardReceiveWidgets.switchAddressWidgets[i].addressCountLabel, LV_ALIGN_TOP_LEFT, 24, 20 + 103 * i);
        g_standardReceiveWidgets.switchAddressWidgets[i].addressLabel = GuiCreateNoticeLabel(cont, "");
        lv_obj_align(g_standardReceiveWidgets.switchAddressWidgets[i].addressLabel, LV_ALIGN_TOP_LEFT, 24, 56 + 103 * i);
        if (i > 0) {
            line = GuiCreateLine(cont, points, 2);
            lv_obj_align(line, LV_ALIGN_TOP_LEFT, 24, 102 * i);
        }

        g_standardReceiveWidgets.switchAddressWidgets[i].checkBox = lv_btn_create(cont);
        lv_obj_set_size(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, 408, 82);
        lv_obj_align(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, LV_ALIGN_TOP_LEFT, 0, 10 + 102 * i);
        lv_obj_set_style_bg_opa(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, LV_OPA_TRANSP, LV_PART_MAIN);
        lv_obj_set_style_bg_opa(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, LV_OPA_TRANSP, LV_STATE_CHECKED);
        lv_obj_set_style_border_width(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, 0, LV_PART_MAIN | LV_STATE_DEFAULT);
        lv_obj_set_style_outline_width(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, 0, LV_PART_MAIN);
        lv_obj_set_style_shadow_width(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, 0, LV_PART_MAIN);
        lv_obj_add_flag(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, LV_OBJ_FLAG_CHECKABLE);
        lv_obj_add_event_cb(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, SwitchAddressHandler, LV_EVENT_CLICKED, NULL);

        g_standardReceiveWidgets.switchAddressWidgets[i].checkedImg = GuiCreateImg(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, &imgMessageSelect);
        lv_obj_align(g_standardReceiveWidgets.switchAddressWidgets[i].checkedImg, LV_ALIGN_CENTER, 162, 0);
        lv_obj_add_flag(g_standardReceiveWidgets.switchAddressWidgets[i].checkedImg, LV_OBJ_FLAG_HIDDEN);
        g_standardReceiveWidgets.switchAddressWidgets[i].uncheckedImg = GuiCreateImg(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, &imgUncheckCircle);
        lv_obj_align(g_standardReceiveWidgets.switchAddressWidgets[i].uncheckedImg, LV_ALIGN_CENTER, 162, 0);
        lv_obj_clear_flag(g_standardReceiveWidgets.switchAddressWidgets[i].uncheckedImg, LV_OBJ_FLAG_HIDDEN);

        index++;
    }
    // Zcash fills the list when the user opens it, for the legacy address only.
    if (!IsZcashReceive()) {
        RefreshSwitchAccount();
    }
}

static bool IsSelectChanged()
{
    return g_tmpIndex != GetCurrentSelectIndex();
}

static void UpdateConfirmBtn(void)
{
    if (IsSelectChanged()) {
        lv_obj_set_style_bg_opa(g_standardReceiveWidgets.confirmBtn, LV_OPA_COVER, LV_PART_MAIN);
        lv_obj_set_style_text_opa(lv_obj_get_child(g_standardReceiveWidgets.confirmBtn, 0), LV_OPA_COVER, LV_PART_MAIN);
    } else {
        lv_obj_set_style_bg_opa(g_standardReceiveWidgets.confirmBtn, LV_OPA_30, LV_PART_MAIN);
        lv_obj_set_style_text_opa(lv_obj_get_child(g_standardReceiveWidgets.confirmBtn, 0), LV_OPA_30, LV_PART_MAIN);
    }
}

static bool ShouldRenderSwitchBtn()
{
    return GetMaxAddressIndex() > 5;
}

static void GuiCreateSwitchAddressButtons(lv_obj_t *parent)
{
    lv_obj_t *btn;
    lv_obj_t *img;

    if (ShouldRenderSwitchBtn()) {
        btn = GuiCreateBtn(parent, "");
        lv_obj_set_size(btn, 96, 66);
        lv_obj_set_style_radius(btn, 24, LV_PART_MAIN);
        lv_obj_set_style_bg_color(btn, DARK_BG_COLOR, LV_PART_MAIN);
        lv_obj_align(btn, LV_ALIGN_BOTTOM_LEFT, 36, -24);
        img = GuiCreateImg(btn, &imgArrowLeft);
        lv_obj_set_align(img, LV_ALIGN_CENTER);
        if (g_showIndex < 5) {
            lv_obj_set_style_img_opa(img, LV_OPA_30, LV_PART_MAIN);
        }
        lv_obj_add_event_cb(btn, LeftBtnHandler, LV_EVENT_CLICKED, NULL);
        g_standardReceiveWidgets.leftBtnImg = img;

        btn = GuiCreateBtn(parent, "");
        lv_obj_set_size(btn, 96, 66);
        lv_obj_set_style_radius(btn, 24, LV_PART_MAIN);
        lv_obj_set_style_bg_color(btn, DARK_BG_COLOR, LV_PART_MAIN);
        lv_obj_align(btn, LV_ALIGN_BOTTOM_LEFT, 156, -24);
        img = GuiCreateImg(btn, &imgArrowRight);
        lv_obj_set_align(img, LV_ALIGN_CENTER);
        lv_obj_set_style_opa(img, LV_OPA_COVER, LV_PART_MAIN);
        lv_obj_add_event_cb(btn, RightBtnHandler, LV_EVENT_CLICKED, NULL);
        g_standardReceiveWidgets.rightBtnImg = img;
    }

    btn = GuiCreateBtn(parent, USR_SYMBOL_CHECK);
    lv_obj_align(btn, LV_ALIGN_BOTTOM_RIGHT, -36, -24);
    lv_obj_add_event_cb(btn, ConfirmHandler, LV_EVENT_CLICKED, NULL);
    g_standardReceiveWidgets.confirmBtn = btn;
    UpdateConfirmBtn();
}

static void RefreshQrCode(void)
{
    AddressDataItem_t addressDataItem;

    ModelGetAddress(GetCurrentSelectIndex(), &addressDataItem);
    lv_qrcode_update(g_standardReceiveWidgets.qrCode, addressDataItem.address, strnlen_s(addressDataItem.address, ADDRESS_MAX_LEN));
    lv_obj_t *fullscreenQrcode = GuiFullscreenModeGetCreatedObjectWhenVisible();
    if (fullscreenQrcode) {
        lv_qrcode_update(fullscreenQrcode, addressDataItem.address, strnlen_s(addressDataItem.address, ADDRESS_MAX_LEN));
    }

#ifdef CYPHERPUNK_VERSION
    if (g_chainCard == HOME_WALLET_CARD_ZEC) {
        char addressString[256];
        if (g_zcashAddressType == ZCASH_ADDRESS_UNIFIED) {
            CutAndFormatString(addressString, sizeof(addressString), addressDataItem.address, 56);
        } else {
            strcpy_s(addressString, sizeof(addressString), addressDataItem.address);
        }
        lv_label_set_text(g_standardReceiveWidgets.addressLabel, addressString);
    }
#endif

#ifdef WEB3_VERSION
    if (g_chainCard == HOME_WALLET_CARD_ARWEAVE) {
        SimpleResponse_c_char *fixedAddress = fix_arweave_address(addressDataItem.address);
        if (fixedAddress->error_code == 0) {
            lv_label_set_text(g_standardReceiveWidgets.addressLabel, fixedAddress->data);
        }
        free_simple_response_c_char(fixedAddress);
    } else if (g_chainCard == HOME_WALLET_CARD_XLM) {
        char addressString[128];
        CutAndFormatString(addressString, sizeof(addressString), addressDataItem.address, 40);
        lv_label_set_text(g_standardReceiveWidgets.addressLabel, addressString);
    } else if (g_chainCard == HOME_WALLET_CARD_TON) {
        char address[128];
        snprintf_s(address, 128, "%.22s\n%s", addressDataItem.address, &addressDataItem.address[22]);
        lv_label_set_text(g_standardReceiveWidgets.addressLabel, address);
    } else {
        lv_label_set_text(g_standardReceiveWidgets.addressLabel, addressDataItem.address);
    }
#endif
    lv_label_set_text_fmt(g_standardReceiveWidgets.addressCountLabel, "%s-%u", _("account_head"), (unsigned int)addressDataItem.index);
#ifdef CYPHERPUNK_VERSION
    if (IsZcashReceive()) {
        if (g_zcashAddressType == ZCASH_ADDRESS_LEGACY) {
            lv_label_set_text_fmt(g_standardReceiveWidgets.addressCountLabel, "%s-%u", _("Address"), (unsigned int)addressDataItem.index);
        } else if (g_zcashAddressType == ZCASH_ADDRESS_VAULT) {
            lv_label_set_text(g_standardReceiveWidgets.addressCountLabel, _("Bonsai Transparent"));
        }
        RefreshZcashAddressLines();
    }
#endif
}

static void RefreshSwitchAccount(void)
{
    AddressDataItem_t addressDataItem;
    char string[128];
    uint32_t index = g_showIndex;
    bool end = false;
    for (uint32_t i = 0; i < 5; i++) {
        if (end) {
            lv_obj_add_flag(g_standardReceiveWidgets.switchAddressWidgets[i].addressCountLabel, LV_OBJ_FLAG_HIDDEN);
            lv_obj_add_flag(g_standardReceiveWidgets.switchAddressWidgets[i].addressLabel, LV_OBJ_FLAG_HIDDEN);
            lv_obj_add_flag(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, LV_OBJ_FLAG_HIDDEN);
            lv_obj_add_flag(g_standardReceiveWidgets.switchAddressWidgets[i].checkedImg, LV_OBJ_FLAG_HIDDEN);
            lv_obj_add_flag(g_standardReceiveWidgets.switchAddressWidgets[i].uncheckedImg, LV_OBJ_FLAG_HIDDEN);
            continue;
        }
        ModelGetAddress(index, &addressDataItem);
        lv_label_set_text_fmt(g_standardReceiveWidgets.switchAddressWidgets[i].addressCountLabel, "%s-%u",
                              IsZcashReceive() ? _("Address") : _("account_head"), (unsigned int)addressDataItem.index);
        CutAndFormatString(string, sizeof(string), addressDataItem.address, 24);
        lv_label_set_text(g_standardReceiveWidgets.switchAddressWidgets[i].addressLabel, string);
        lv_obj_clear_flag(g_standardReceiveWidgets.switchAddressWidgets[i].addressCountLabel, LV_OBJ_FLAG_HIDDEN);
        lv_obj_clear_flag(g_standardReceiveWidgets.switchAddressWidgets[i].addressLabel, LV_OBJ_FLAG_HIDDEN);
        lv_obj_clear_flag(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, LV_OBJ_FLAG_HIDDEN);
        lv_obj_clear_flag(g_standardReceiveWidgets.switchAddressWidgets[i].checkedImg, LV_OBJ_FLAG_HIDDEN);
        lv_obj_clear_flag(g_standardReceiveWidgets.switchAddressWidgets[i].uncheckedImg, LV_OBJ_FLAG_HIDDEN);
        if (index == GetCurrentSelectIndex()) {
            lv_obj_add_state(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, LV_STATE_CHECKED);
            lv_obj_clear_flag(g_standardReceiveWidgets.switchAddressWidgets[i].checkedImg, LV_OBJ_FLAG_HIDDEN);
            lv_obj_add_flag(g_standardReceiveWidgets.switchAddressWidgets[i].uncheckedImg, LV_OBJ_FLAG_HIDDEN);
        } else {
            lv_obj_clear_state(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, LV_STATE_CHECKED);
            lv_obj_add_flag(g_standardReceiveWidgets.switchAddressWidgets[i].checkedImg, LV_OBJ_FLAG_HIDDEN);
            lv_obj_clear_flag(g_standardReceiveWidgets.switchAddressWidgets[i].uncheckedImg, LV_OBJ_FLAG_HIDDEN);
        }
        if (index + 1 >= GetMaxAddressIndex()) {
            end = true;
        }
        index++;
    }
}

static int GetMaxAddressIndex(void)
{
#ifdef WEB3_VERSION
    if (g_chainCard == HOME_WALLET_CARD_SUI || g_chainCard == HOME_WALLET_CARD_APT || g_chainCard == HOME_WALLET_CARD_IOTA) {
        return 10;
    }
    if (g_chainCard == HOME_WALLET_CARD_XLM) {
        return 5;
    }
    if (g_chainCard == HOME_WALLET_CARD_XRP) {
        return 200;
    }
#endif
    return GENERAL_ADDRESS_INDEX_MAX;
}

static void CloseAttentionHandler(lv_event_t *e)
{
    lv_obj_add_flag(g_standardReceiveWidgets.attentionCont, LV_OBJ_FLAG_HIDDEN);
}

#ifdef CYPHERPUNK_VERSION
static void ZcashNetworkHandler(lv_event_t *e)
{
    GUI_DEL_OBJ(g_standardReceiveWidgets.moreCont);
    GuiFrameOpenView(&g_zcashNetworkView);
}

static void ZcashMultisigKeyHandler(lv_event_t *e)
{
    GUI_DEL_OBJ(g_standardReceiveWidgets.moreCont);
    GuiFrameOpenView(&g_zcashMultisigKeyView);
}

static void ZcashManageMultisigHandler(lv_event_t *e)
{
    GUI_DEL_OBJ(g_standardReceiveWidgets.moreCont);
    GuiFrameOpenView(&g_zcashManageMultisigView);
}
#endif

static void MoreHandler(lv_event_t *e)
{
    if (g_standardReceiveWidgets.moreCont == NULL) {
        GuiCreateMoreWidgets(g_standardReceiveWidgets.tileQrCode);
    } else {
        lv_obj_del(g_standardReceiveWidgets.moreCont);
        g_standardReceiveWidgets.moreCont = NULL;
    }
}

static void TutorialHandler(lv_event_t *e)
{
    GUI_DEL_OBJ(g_standardReceiveWidgets.moreCont);

    TUTORIAL_LIST_INDEX_ENUM index = TUTORIAL_ETH_RECEIVE;
    GuiFrameOpenViewWithParam(&g_tutorialView, &index, sizeof(index));
}

static void LeftBtnHandler(lv_event_t *e)
{
    lv_obj_set_style_img_opa(g_standardReceiveWidgets.rightBtnImg, LV_OPA_COVER, LV_PART_MAIN);
    if (g_showIndex >= 5) {
        g_showIndex -= 5;
        RefreshSwitchAccount();
    }
    if (g_showIndex < 5) {
        lv_obj_set_style_img_opa(g_standardReceiveWidgets.leftBtnImg, LV_OPA_30, LV_PART_MAIN);
    }
}

static void RightBtnHandler(lv_event_t *e)
{
    lv_obj_set_style_img_opa(g_standardReceiveWidgets.leftBtnImg, LV_OPA_COVER, LV_PART_MAIN);
    if (g_showIndex < GetMaxAddressIndex() - 5) {
        g_showIndex += 5;
        RefreshSwitchAccount();
    }
    if (g_showIndex >= GetMaxAddressIndex() - 5) {
        lv_obj_set_style_img_opa(g_standardReceiveWidgets.rightBtnImg, LV_OPA_30, LV_PART_MAIN);
    }
}

static void ConfirmHandler(lv_event_t *e)
{
    lv_event_code_t code = lv_event_get_code(e);
    if (code == LV_EVENT_CLICKED && IsSelectChanged()) {
        SetCurrentSelectIndex(g_tmpIndex);
        ReturnHandler(e);
    }
}

static bool IsAccountSwitchable()
{
#ifdef WEB3_VERSION
    // all cosmos chain can switch account
    if (IsCosmosChain(g_chainCard)) {
        return true;
    }
    switch (g_chainCard) {
    case HOME_WALLET_CARD_TRX:
    case HOME_WALLET_CARD_SUI:
    case HOME_WALLET_CARD_IOTA:
    case HOME_WALLET_CARD_APT:
    case HOME_WALLET_CARD_XRP:
    case HOME_WALLET_CARD_XLM:
        return true;

    default:
        return false;
    }
#endif
    return false;
}

static bool HasMoreBtn()
{
#ifdef CYPHERPUNK_VERSION
    // Zcash is the only chain with anything to put in this menu: its participant key,
    // its multi-sig wallets, and the network it runs on — it is the only one here that
    // runs on more than one.
    return g_chainCard == HOME_WALLET_CARD_ZEC;
#else
    return false;
#endif
}

/// Whether this is the Zcash receive screen of a wallet that can derive Zcash keys, which
/// has Address Settings and Verify Unified Address.
static bool IsZcashReceive(void)
{
#ifdef CYPHERPUNK_VERSION
    return g_chainCard == HOME_WALLET_CARD_ZEC && IsZcashSupportedForCurrentMnemonic();
#else
    return false;
#endif
}

static void SwitchAddressHandler(lv_event_t *e)
{
    lv_obj_t *checkBox = lv_event_get_target(e);
    for (uint32_t i = 0; i < 5; i++) {
        if (checkBox == g_standardReceiveWidgets.switchAddressWidgets[i].checkBox) {
            lv_obj_add_state(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, LV_STATE_CHECKED);
            lv_obj_clear_flag(g_standardReceiveWidgets.switchAddressWidgets[i].checkedImg, LV_OBJ_FLAG_HIDDEN);
            lv_obj_add_flag(g_standardReceiveWidgets.switchAddressWidgets[i].uncheckedImg, LV_OBJ_FLAG_HIDDEN);
            g_tmpIndex = g_showIndex + i;
        } else {
            lv_obj_clear_state(g_standardReceiveWidgets.switchAddressWidgets[i].checkBox, LV_STATE_CHECKED);
            lv_obj_add_flag(g_standardReceiveWidgets.switchAddressWidgets[i].checkedImg, LV_OBJ_FLAG_HIDDEN);
            lv_obj_clear_flag(g_standardReceiveWidgets.switchAddressWidgets[i].uncheckedImg, LV_OBJ_FLAG_HIDDEN);
        }
    }
    UpdateConfirmBtn();
}

static void OpenSwitchAddressHandler(lv_event_t *e)
{
#ifdef CYPHERPUNK_VERSION
    // Only the legacy transparent address has an index to switch.
    if (IsZcashReceive() && g_zcashAddressType != ZCASH_ADDRESS_LEGACY) {
        return;
    }
#endif
    GuiStandardReceiveGotoTile(RECEIVE_TILE_SWITCH_ACCOUNT);
    RefreshSwitchAccount();
}

static void ModelGetAddress(uint32_t index, AddressDataItem_t *item)
{
    memset_s(item, sizeof(*item), 0, sizeof(*item));
    char hdPath[BUFFER_SIZE_128] = {0};
    SimpleResponse_c_char *result = NULL;

#ifdef CYPHERPUNK_VERSION
    if (g_chainCard == HOME_WALLET_CARD_ZEC) {
        const char *vaultKey = GetCurrentAccountZcashBonsaiKey();
        if (g_zcashAddressType == ZCASH_ADDRESS_VAULT && vaultKey != NULL) {
            result = zcash_bonsai_vault_address((char *)vaultKey);
        } else {
            // The vault key goes with the wallet's public info, so fall back to the Unified
            // Address rather than fail the assert below if it is gone.
            if (g_zcashAddressType == ZCASH_ADDRESS_VAULT) {
                g_zcashAddressType = ZCASH_ADDRESS_UNIFIED;
            }
            char ufvk[ZCASH_UFVK_BUFFER_SIZE] = {'\0'};
            if (GetZcashUFVK(GetCurrentAccountIndex(), ufvk) == SUCCESS_CODE && ufvk[0] != '\0') {
                NetworkType network = GetNetworkType(HOME_WALLET_CARD_ZEC);
                result = g_zcashAddressType == ZCASH_ADDRESS_LEGACY ?
                         generate_zcash_transparent_address(ufvk, index, network) :
                         generate_zcash_default_address(ufvk, network);
            }
            memset_s(ufvk, sizeof(ufvk), 0, sizeof(ufvk));
        }
    }
#endif

#ifdef WEB3_VERSION
    char *xPub = NULL;
    switch (g_chainCard) {
    case HOME_WALLET_CARD_TRX:
        xPub = GetCurrentAccountPublicKey(XPUB_TYPE_TRX);
        if (xPub == NULL || xPub[0] == '\0') {
            break;
        }
        snprintf_s(hdPath, BUFFER_SIZE_128, "m/44'/195'/0'/0/%u", (unsigned int)index);
        result = tron_get_address(hdPath, xPub);
        break;
    case HOME_WALLET_CARD_SUI:
        if (index > XPUB_TYPE_SUI_9 - XPUB_TYPE_SUI_0) {
            break;
        }
        xPub = GetCurrentAccountPublicKey(XPUB_TYPE_SUI_0 + index);
        if (xPub == NULL || xPub[0] == '\0') {
            break;
        }
        result = sui_generate_address(xPub);
        break;
    case HOME_WALLET_CARD_IOTA:
        if (index > XPUB_TYPE_IOTA_9 - XPUB_TYPE_IOTA_0) {
            break;
        }
        xPub = GetCurrentAccountPublicKey(XPUB_TYPE_IOTA_0 + index);
        if (xPub == NULL || xPub[0] == '\0') {
            break;
        }
        result = iota_get_address_from_pubkey(xPub);
        break;
    case HOME_WALLET_CARD_APT:
        if (index > XPUB_TYPE_APT_9 - XPUB_TYPE_APT_0) {
            break;
        }
        xPub = GetCurrentAccountPublicKey(XPUB_TYPE_APT_0 + index);
        if (xPub == NULL || xPub[0] == '\0') {
            break;
        }
        snprintf_s(hdPath, BUFFER_SIZE_128, "m/44'/637'/%u'/0'/0'", (unsigned int)index);
        result = aptos_generate_address(xPub);
        break;
    case HOME_WALLET_CARD_XRP:
        xPub = GetCurrentAccountPublicKey(XPUB_TYPE_XRP);
        if (xPub == NULL || xPub[0] == '\0') {
            break;
        }
        snprintf_s(hdPath, BUFFER_SIZE_128, "m/44'/144'/0'/0/%u", (unsigned int)index);
        result = xrp_get_address(hdPath, xPub, "m/44'/144'/0'/");
        break;
    case HOME_WALLET_CARD_ARWEAVE:
        item->index = index;
        strcpy_s(item->address, ADDRESS_MAX_LEN, g_standardReceiveWidgets.arAddress);
        item->path[0] = '\0';
        return;
    case HOME_WALLET_CARD_ZEC:
        xPub = GetCurrentAccountPublicKey(XPUB_TYPE_ZEC_TRANSPARENT_LEGACY);
        if (xPub == NULL || xPub[0] == '\0') {
            break;
        }
        snprintf_s(hdPath, BUFFER_SIZE_128, "m/44'/133'/0'/0/%u", (unsigned int)index);
        result = utxo_get_address(hdPath, xPub);
        break;
    case HOME_WALLET_CARD_XLM:
        if (index > XPUB_TYPE_STELLAR_4 - XPUB_TYPE_STELLAR_0) {
            break;
        }
        xPub = GetCurrentAccountPublicKey(XPUB_TYPE_STELLAR_0 + index);
        if (xPub == NULL || xPub[0] == '\0') {
            break;
        }
        snprintf_s(hdPath, BUFFER_SIZE_64, "m/44'/148'/%u'", (unsigned int)index);
        result = stellar_get_address(xPub);
        break;
    case HOME_WALLET_CARD_TON: {
        xPub = GetCurrentAccountPublicKey(XPUB_TYPE_TON_BIP39);
        if (xPub == NULL || xPub[0] == '\0') {
            break;
        }
        result = ton_get_address(xPub);
        break;
    }
    default:
        if (IsCosmosChain(g_chainCard)) {
            result = (SimpleResponse_c_char *) GetCosmosChainAddressByCoinTypeAndIndex(g_chainCard, index);
        } else {
            printf("Standard Receive ModelGetAddress cannot match %d\r\n", (int)index);
            break;
        }
    }
#endif
    bool valid = result != NULL && result->error_code == 0 && result->data != NULL && result->data[0] != '\0' &&
                 strnlen_s(result->data, sizeof(item->address)) < sizeof(item->address);
    if (valid) {
        valid = strcpy_s(item->address, sizeof(item->address), result->data) == 0;
        valid = valid && strnlen_s(hdPath, sizeof(item->path)) < sizeof(item->path) &&
                strcpy_s(item->path, sizeof(item->path), hdPath) == 0;
    }
    if (result != NULL) {
        free_simple_response_c_char(result);
    }
    if (!valid) {
        memset_s(item, sizeof(*item), 0, sizeof(*item));
        ClearSecretCache();
    }
    ASSERT(valid);
    item->index = index;
}

void GuiResetCurrentStandardAddressIndex(uint8_t index)
{
    if (index > 2) {
        return;
    }
    g_selectIndex[index] = 0;
    g_suiSelectIndex[index] = 0;
    g_stellarSelectIndex[index] = 0;
    g_aptosSelectIndex[index] = 0;
    g_xrpSelectIndex[index] = 0;
    g_babylonChainSelectIndex[index] = 0;
    g_neutaroChainSelectIndex[index] = 0;
    g_tiaChainSelectIndex[index] = 0;
    g_ntrnChainSelectIndex[index] = 0;
    g_dymChainSelectIndex[index] = 0;
    g_osmoChainSelectIndex[index] = 0;
    g_injChainSelectIndex[index] = 0;
    g_atomChainSelectIndex[index] = 0;
    g_croChainSelectIndex[index] = 0;
    g_kavaChainSelectIndex[index] = 0;
    g_lunaChainSelectIndex[index] = 0;
    g_axlChainSelectIndex[index] = 0;
    g_lunaChainSelectIndex[index] = 0;
    g_aktChainSelectIndex[index] = 0;
    g_strdChainSelectIndex[index] = 0;
    g_scrtChainSelectIndex[index] = 0;
    g_bldChainSelectIndex[index] = 0;
    g_ctkChainSelectIndex[index] = 0;
    g_evmosChainSelectIndex[index] = 0;
    g_starsChainSelectIndex[index] = 0;
    g_xprtChainSelectIndex[index] = 0;
    g_sommChainSelectIndex[index] = 0;
    g_junoChainSelectIndex[index] = 0;
    g_irisChainSelectIndex[index] = 0;
    g_dvpnChainSelectIndex[index] = 0;
    g_rowanChainSelectIndex[index] = 0;
    g_regenChainSelectIndex[index] = 0;
    g_bootChainSelectIndex[index] = 0;
    g_gravChainSelectIndex[index] = 0;
    g_ixoChainSelectIndex[index] = 0;
    g_ngmChainSelectIndex[index] = 0;
    g_iovChainSelectIndex[index] = 0;
    g_umeeChainSelectIndex[index] = 0;
    g_qckChainSelectIndex[index] = 0;
    g_tgdChainSelectIndex[index] = 0;
    g_thorChainSelectIndex[index] = 0;
}

void GuiResetAllStandardAddressIndex(void)
{
    memset_s(g_selectIndex, sizeof(g_selectIndex), 0, sizeof(g_selectIndex));
    memset_s(g_suiSelectIndex, sizeof(g_suiSelectIndex), 0, sizeof(g_suiSelectIndex));
    memset_s(g_stellarSelectIndex, sizeof(g_stellarSelectIndex), 0, sizeof(g_stellarSelectIndex));
    memset_s(g_aptosSelectIndex, sizeof(g_aptosSelectIndex), 0, sizeof(g_aptosSelectIndex));
    memset_s(g_xrpSelectIndex, sizeof(g_xrpSelectIndex), 0, sizeof(g_xrpSelectIndex));
    memset_s(g_babylonChainSelectIndex, sizeof(g_babylonChainSelectIndex), 0, sizeof(g_babylonChainSelectIndex));
    memset_s(g_neutaroChainSelectIndex, sizeof(g_neutaroChainSelectIndex), 0, sizeof(g_neutaroChainSelectIndex));
    memset_s(g_tiaChainSelectIndex, sizeof(g_tiaChainSelectIndex), 0, sizeof(g_tiaChainSelectIndex));
    memset_s(g_ntrnChainSelectIndex, sizeof(g_ntrnChainSelectIndex), 0, sizeof(g_ntrnChainSelectIndex));
    memset_s(g_dymChainSelectIndex, sizeof(g_dymChainSelectIndex), 0, sizeof(g_dymChainSelectIndex));
    memset_s(g_osmoChainSelectIndex, sizeof(g_osmoChainSelectIndex), 0, sizeof(g_osmoChainSelectIndex));
    memset_s(g_injChainSelectIndex, sizeof(g_injChainSelectIndex), 0, sizeof(g_injChainSelectIndex));
    memset_s(g_atomChainSelectIndex, sizeof(g_atomChainSelectIndex), 0, sizeof(g_atomChainSelectIndex));
    memset_s(g_croChainSelectIndex, sizeof(g_croChainSelectIndex), 0, sizeof(g_croChainSelectIndex));
    memset_s(g_kavaChainSelectIndex, sizeof(g_kavaChainSelectIndex), 0, sizeof(g_kavaChainSelectIndex));
    memset_s(g_lunaChainSelectIndex, sizeof(g_lunaChainSelectIndex), 0, sizeof(g_lunaChainSelectIndex));
    memset_s(g_axlChainSelectIndex, sizeof(g_axlChainSelectIndex), 0, sizeof(g_axlChainSelectIndex));
    memset_s(g_lunaChainSelectIndex, sizeof(g_lunaChainSelectIndex), 0, sizeof(g_lunaChainSelectIndex));
    memset_s(g_aktChainSelectIndex, sizeof(g_aktChainSelectIndex), 0, sizeof(g_aktChainSelectIndex));
    memset_s(g_strdChainSelectIndex, sizeof(g_strdChainSelectIndex), 0, sizeof(g_strdChainSelectIndex));
    memset_s(g_scrtChainSelectIndex, sizeof(g_scrtChainSelectIndex), 0, sizeof(g_scrtChainSelectIndex));
    memset_s(g_bldChainSelectIndex, sizeof(g_bldChainSelectIndex), 0, sizeof(g_bldChainSelectIndex));
    memset_s(g_ctkChainSelectIndex, sizeof(g_ctkChainSelectIndex), 0, sizeof(g_ctkChainSelectIndex));
    memset_s(g_evmosChainSelectIndex, sizeof(g_evmosChainSelectIndex), 0, sizeof(g_evmosChainSelectIndex));
    memset_s(g_starsChainSelectIndex, sizeof(g_starsChainSelectIndex), 0, sizeof(g_starsChainSelectIndex));
    memset_s(g_xprtChainSelectIndex, sizeof(g_xprtChainSelectIndex), 0, sizeof(g_xprtChainSelectIndex));
    memset_s(g_sommChainSelectIndex, sizeof(g_sommChainSelectIndex), 0, sizeof(g_sommChainSelectIndex));
    memset_s(g_junoChainSelectIndex, sizeof(g_junoChainSelectIndex), 0, sizeof(g_junoChainSelectIndex));
    memset_s(g_irisChainSelectIndex, sizeof(g_irisChainSelectIndex), 0, sizeof(g_irisChainSelectIndex));
    memset_s(g_dvpnChainSelectIndex, sizeof(g_dvpnChainSelectIndex), 0, sizeof(g_dvpnChainSelectIndex));
    memset_s(g_rowanChainSelectIndex, sizeof(g_rowanChainSelectIndex), 0, sizeof(g_rowanChainSelectIndex));
    memset_s(g_regenChainSelectIndex, sizeof(g_regenChainSelectIndex), 0, sizeof(g_regenChainSelectIndex));
    memset_s(g_bootChainSelectIndex, sizeof(g_bootChainSelectIndex), 0, sizeof(g_bootChainSelectIndex));
    memset_s(g_gravChainSelectIndex, sizeof(g_gravChainSelectIndex), 0, sizeof(g_gravChainSelectIndex));
    memset_s(g_ixoChainSelectIndex, sizeof(g_ixoChainSelectIndex), 0, sizeof(g_ixoChainSelectIndex));
    memset_s(g_ngmChainSelectIndex, sizeof(g_ngmChainSelectIndex), 0, sizeof(g_ngmChainSelectIndex));
    memset_s(g_iovChainSelectIndex, sizeof(g_iovChainSelectIndex), 0, sizeof(g_iovChainSelectIndex));
    memset_s(g_umeeChainSelectIndex, sizeof(g_umeeChainSelectIndex), 0, sizeof(g_umeeChainSelectIndex));
    memset_s(g_qckChainSelectIndex, sizeof(g_qckChainSelectIndex), 0, sizeof(g_qckChainSelectIndex));
    memset_s(g_tgdChainSelectIndex, sizeof(g_tgdChainSelectIndex), 0, sizeof(g_tgdChainSelectIndex));
    memset_s(g_thorChainSelectIndex, sizeof(g_thorChainSelectIndex), 0, sizeof(g_thorChainSelectIndex));
}

static void SetCurrentSelectIndex(uint32_t selectIndex)
{
#ifdef CYPHERPUNK_VERSION
    // The legacy index lives in RAM only, so the screen writes nothing to flash.
    if (IsZcashReceive()) {
        g_zcashLegacyIndex = selectIndex;
        return;
    }
#endif
#ifdef WEB3_VERSION
    switch (g_chainCard) {
    case HOME_WALLET_CARD_SUI:
        g_suiSelectIndex[GetCurrentAccountIndex()] = selectIndex;
        break;
    case HOME_WALLET_CARD_IOTA:
        g_iotaSelectIndex[GetCurrentAccountIndex()] = selectIndex;
        break;
    case HOME_WALLET_CARD_XLM:
        g_stellarSelectIndex[GetCurrentAccountIndex()] = selectIndex;
        break;
    case HOME_WALLET_CARD_APT:
        g_aptosSelectIndex[GetCurrentAccountIndex()] = selectIndex;
        break;
    case HOME_WALLET_CARD_XRP:
        g_xrpSelectIndex[GetCurrentAccountIndex()] = selectIndex;
        break;
    default:
        if (IsCosmosChain(g_chainCard)) {
            uint32_t *ptr = GetCosmosChainCurrentSelectIndex();
            *ptr = selectIndex;
            break;
        } else {
            g_selectIndex[GetCurrentAccountIndex()] = selectIndex;
            break;
        }
    }
#endif
    SetAccountReceiveIndex(GetCoinCardByIndex(g_chainCard)->coin, selectIndex);
}

static uint32_t GetCurrentSelectIndex()
{
#ifdef CYPHERPUNK_VERSION
    if (IsZcashReceive()) {
        return g_zcashAddressType == ZCASH_ADDRESS_LEGACY ? g_zcashLegacyIndex : 0;
    }
#endif
    if (!IsAccountSwitchable()) {
        return 0;
    }
    return GetAccountReceiveIndex(GetCoinCardByIndex(g_chainCard)->coin);
}

#ifdef WEB3_VERSION
static uint32_t* GetCosmosChainCurrentSelectIndex()
{
    switch (g_chainCard) {
    case HOME_WALLET_CARD_BABYLON:
        return &g_babylonChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_NEUTARO:
        return &g_neutaroChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_TIA:
        return &g_tiaChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_NTRN:
        return &g_ntrnChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_DYM:
        return &g_dymChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_OSMO:
        return &g_osmoChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_INJ:
        return &g_injChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_ATOM:
        return &g_atomChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_CRO:
        return &g_croChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_KAVA:
        return &g_kavaChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_LUNC:
        return &g_lunaChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_AXL:
        return &g_axlChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_LUNA:
        return &g_lunaChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_AKT:
        return &g_aktChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_STRD:
        return &g_strdChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_SCRT:
        return &g_scrtChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_BLD:
        return &g_bldChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_CTK:
        return &g_ctkChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_EVMOS:
        return &g_evmosChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_STARS:
        return &g_starsChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_XPRT:
        return &g_xprtChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_SOMM:
        return &g_sommChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_JUNO:
        return &g_junoChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_IRIS:
        return &g_irisChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_DVPN:
        return &g_dvpnChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_ROWAN:
        return &g_rowanChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_REGEN:
        return &g_regenChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_BOOT:
        return &g_bootChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_GRAV:
        return &g_gravChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_IXO:
        return &g_ixoChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_NGM:
        return &g_ngmChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_IOV:
        return &g_iovChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_UMEE:
        return &g_umeeChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_QCK:
        return &g_qckChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_TGD:
        return &g_tgdChainSelectIndex[GetCurrentAccountIndex()];
    case HOME_WALLET_CARD_RUNE:
        return &g_thorChainSelectIndex[GetCurrentAccountIndex()];
    default:
        return NULL;
    }
}
#endif
