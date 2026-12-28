#ifdef CYPHERPUNK_VERSION

#include "gui_zcash_network_widgets.h"

#include "account_manager.h"
#include "gui.h"
#include "gui_api.h"
#include "gui_button.h"
#include "gui_home_widgets.h"
#include "gui_hintbox.h"
#include "gui_obj.h"
#include "gui_page.h"
#include "gui_status_bar.h"
#include "gui_views.h"
#include "gui_zcash.h"
#include "user_memory.h"

static PageWidget_t *g_pageWidget = NULL;
static lv_obj_t *g_networkSwitch = NULL;

static void BuildContent(lv_obj_t *parent);

static void SwitchNetworkHandler(lv_event_t *e)
{
    lv_obj_t *networkSwitch = lv_event_get_user_data(e);
    bool wasTestnet = lv_obj_has_state(networkSwitch, LV_STATE_CHECKED);

    GuiZcashSetNetwork(wasTestnet ? MainNet : TestNet);

    if (wasTestnet) {
        lv_obj_clear_state(networkSwitch, LV_STATE_CHECKED);
    } else {
        lv_obj_add_state(networkSwitch, LV_STATE_CHECKED);
    }
    GuiApiEmitSignal(SIG_STATUS_BAR_TEST_NET, NULL, 0);
}

static void BuildContent(lv_obj_t *parent)
{
    bool testnet = GetNetworkType(HOME_WALLET_CARD_ZEC) == TestNet;

    g_networkSwitch = GuiCreateSwitch(parent);
    if (testnet) {
        lv_obj_add_state(g_networkSwitch, LV_STATE_CHECKED);
    } else {
        lv_obj_clear_state(g_networkSwitch, LV_STATE_CHECKED);
    }
    // The row is the button and the switch only shows state, as on the Bitcoin side —
    // otherwise the two halves of the row do different things.
    lv_obj_clear_flag(g_networkSwitch, LV_OBJ_FLAG_CLICKABLE);

    GuiButton_t table[] = {
        {.obj = GuiCreateImg(parent, &imgNetwork), .align = LV_ALIGN_LEFT_MID, .position = {24, 0}},
        {.obj = GuiCreateTextLabel(parent, _("wallet_profile_network_test")), .align = LV_ALIGN_LEFT_MID, .position = {76, 0}},
        {.obj = g_networkSwitch, .align = LV_ALIGN_LEFT_MID, .position = {376, 0}}
    };
    lv_obj_t *btn = GuiCreateButton(parent, 456, 84, table, NUMBER_OF_ARRAYS(table),
                                    SwitchNetworkHandler, g_networkSwitch);
    lv_obj_align(btn, LV_ALIGN_DEFAULT, 12, 0);

    // Which addresses and keys the device is currently producing. Confusing the two
    // networks is the mistake this screen exists to prevent, so it says which is in
    // force rather than leaving the switch to imply it.
    lv_obj_t *notice = GuiCreateNoticeLabel(parent,
                                            testnet ? _("wallet_profile_network_test")
                                            : _("wallet_profile_network_main"));
    lv_obj_set_width(notice, 408);
    lv_label_set_long_mode(notice, LV_LABEL_LONG_WRAP);
    lv_obj_align(notice, LV_ALIGN_DEFAULT, 36, 100);
}

void GuiZcashNetworkWidgetsInit(void)
{
    g_pageWidget = CreatePageWidget();
    SetMidBtnLabel(g_pageWidget->navBarWidget, NVS_BAR_MID_LABEL, _("wallet_profile_network_title"));
    SetNavBarLeftBtn(g_pageWidget->navBarWidget, NVS_BAR_RETURN, CloseCurrentViewHandler, NULL);
    BuildContent(g_pageWidget->contentZone);
}

void GuiZcashNetworkWidgetsDeInit(void)
{
    if (g_pageWidget != NULL) {
        DestroyPageWidget(g_pageWidget);
        g_pageWidget = NULL;
    }
    g_networkSwitch = NULL;
}

void GuiZcashNetworkWidgetsRefresh(void)
{
    if (g_pageWidget != NULL) {
        lv_obj_clean(g_pageWidget->contentZone);
        BuildContent(g_pageWidget->contentZone);
    }
}

#endif /* CYPHERPUNK_VERSION */
