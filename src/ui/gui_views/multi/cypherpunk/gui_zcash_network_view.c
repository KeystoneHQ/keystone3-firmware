#ifdef CYPHERPUNK_VERSION

#include "gui_obj.h"
#include "gui_resource.h"
#include "gui_views.h"
#include "gui_status_bar.h"
#include "gui_model.h"
#include "gui_zcash_network_widgets.h"

int32_t GuiZcashNetworkViewEventProcess(void *self, uint16_t usEvent, void *param,
                                        uint16_t usLen)
{
    GUI_ASSERT(g_zcashNetworkView.isActive);

    switch (usEvent) {
    case GUI_EVENT_OBJ_INIT:
        GuiZcashNetworkWidgetsInit();
        break;
    case GUI_EVENT_OBJ_DEINIT:
        GuiZcashNetworkWidgetsDeInit();
        break;
    case GUI_EVENT_REFRESH:
        GuiZcashNetworkWidgetsRefresh();
        break;
    default:
        return ERR_GUI_UNHANDLED;
    }
    return SUCCESS_CODE;
}

GUI_VIEW g_zcashNetworkView = {
    .id = SCREEN_ZCASH_NETWORK,
    .previous = NULL,
    .isActive = false,
    .optimization = false,
    .pEvtHandler = GuiZcashNetworkViewEventProcess,
};

#endif /* CYPHERPUNK_VERSION */
