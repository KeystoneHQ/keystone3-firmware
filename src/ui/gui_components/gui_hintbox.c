
#include <stdio.h>
#include "gui.h"
#include "gui_create_wallet_widgets.h"
#include "gui_obj.h"
#include "user_memory.h"
#include "gui_views.h"
#include "gui_hintbox.h"
#include "gui_button.h"

static lv_obj_t *g_animHintBox = NULL;
static lv_obj_t *g_imgRing = NULL;
static lv_obj_t *g_imgCircular = NULL;
static lv_obj_t *g_tooltipHintBox = NULL;

void CloseHintBoxHandler(lv_event_t *e)
{
    lv_obj_del(lv_obj_get_parent(lv_event_get_target(e)));
    void **param = lv_event_get_user_data(e);
    if (param != NULL) {
        *param = NULL;
    }
}

void GuiHintBoxResize(lv_obj_t *obj, uint16_t height)
{
    lv_obj_t *upCont = lv_obj_get_child(obj, 0);
    lv_obj_set_height(upCont, 800 - height);
    lv_obj_align(upCont, LV_ALIGN_TOP_MID, 0, 0);

    lv_obj_t *midCont = lv_obj_get_child(obj, 1);
    lv_obj_align(midCont, LV_ALIGN_TOP_MID, 0, 800 - height);

    lv_obj_t *downCont = lv_obj_get_child(obj, 2);
    lv_obj_set_height(downCont, height - 80 + 20);
    lv_obj_align(downCont, LV_ALIGN_BOTTOM_MID, 0, 0);
}

void *GuiCreateHintBox(uint16_t h)
{
    lv_obj_t *bgCont = GuiCreateContainer(480, 800);
    lv_obj_set_style_bg_opa(bgCont, 0, 0);
    lv_obj_align(bgCont, LV_ALIGN_BOTTOM_MID, 0, 0);
    lv_obj_set_style_border_width(bgCont, 0, LV_PART_MAIN | LV_STATE_DEFAULT);
    lv_obj_set_style_border_side(bgCont, 0, LV_PART_MAIN | LV_STATE_DEFAULT);

    lv_obj_t *upCont = GuiCreateContainerWithParent(bgCont, 480, 800 - h);
    lv_obj_set_style_bg_opa(upCont, 0, 0);
    lv_obj_align(upCont, LV_ALIGN_TOP_MID, 0, 0);
    lv_obj_add_flag(upCont, LV_OBJ_FLAG_CLICKABLE);
    lv_obj_set_style_bg_opa(upCont, LV_OPA_30, 0);

    lv_obj_t *midCont = GuiCreateContainerWithParent(bgCont, 480, 80);
    lv_obj_set_style_bg_color(midCont, DARK_BG_COLOR,
                              LV_PART_MAIN | LV_STATE_DEFAULT);
    lv_obj_set_style_radius(midCont, 20, 0);
    lv_obj_align(midCont, LV_ALIGN_TOP_MID, 0, 800 - h);
    lv_obj_add_flag(midCont, LV_OBJ_FLAG_CLICKABLE);

    lv_obj_t *downCont = GuiCreateContainerWithParent(bgCont, 480, h - 80 + 20);
    lv_obj_set_style_bg_color(downCont, DARK_BG_COLOR,
                              LV_PART_MAIN | LV_STATE_DEFAULT);
    lv_obj_align(downCont, LV_ALIGN_BOTTOM_MID, 0, 0);
    lv_obj_set_style_border_width(downCont, 0, LV_PART_MAIN | LV_STATE_DEFAULT);
    lv_obj_add_flag(downCont, LV_OBJ_FLAG_CLICKABLE);

    return bgCont;
}

void *GuiCreateHintBoxWithoutTop(lv_obj_t *parent, uint16_t w, uint16_t h)
{
    lv_obj_t *bgCont = GuiCreateContainerWithParent(parent, w, h);
    lv_obj_set_style_bg_color(bgCont, DARK_BG_COLOR,
                              LV_PART_MAIN | LV_STATE_DEFAULT);
    lv_obj_align(bgCont, LV_ALIGN_BOTTOM_MID, 0, 0);
    lv_obj_set_style_border_width(bgCont, 0, LV_PART_MAIN | LV_STATE_DEFAULT);
    lv_obj_set_style_border_side(bgCont, 0, LV_PART_MAIN | LV_STATE_DEFAULT);
    return bgCont;
}

void GuiDeleteAnimHintBox(void)
{
    if (g_animHintBox != NULL) {
        lv_obj_del(g_animHintBox);
        g_animHintBox = NULL;
        lv_anim_del_all();
    }
}

void GuiStopAnimHintBox(void)
{
    if (g_animHintBox != NULL) {
        lv_anim_del_all();
    }

    if (g_imgRing != NULL) {
        lv_obj_add_flag(g_imgRing, LV_OBJ_FLAG_HIDDEN);
    }

    if (g_imgCircular != NULL) {
        lv_obj_add_flag(g_imgCircular, LV_OBJ_FLAG_HIDDEN);
    }
}

void *GuiCreateAnimHintBox(uint16_t w, uint16_t h, uint16_t animHeight)
{
    lv_obj_t *bgCont = GuiCreateContainer(w, 800);
    lv_obj_set_style_bg_opa(bgCont, 0, 0);
    lv_obj_align(bgCont, LV_ALIGN_BOTTOM_MID, 0, 0);
    lv_obj_set_style_border_width(bgCont, 0, LV_PART_MAIN | LV_STATE_DEFAULT);
    lv_obj_set_style_border_side(bgCont, 0, LV_PART_MAIN | LV_STATE_DEFAULT);

    lv_obj_t *upCont = GuiCreateContainerWithParent(bgCont, w, 800 - h);
    lv_obj_set_style_bg_opa(upCont, 0, 0);
    lv_obj_add_flag(upCont, LV_OBJ_FLAG_CLICKABLE);
    lv_obj_align(upCont, LV_ALIGN_TOP_MID, 0, 0);
    lv_obj_set_style_bg_opa(upCont, LV_OPA_30, 0);

    lv_obj_t *midCont = GuiCreateContainerWithParent(bgCont, w, 80);
    lv_obj_set_style_bg_color(midCont, DARK_BG_COLOR,
                              LV_PART_MAIN | LV_STATE_DEFAULT);
    lv_obj_set_style_radius(midCont, 20, 0);
    lv_obj_align(midCont, LV_ALIGN_TOP_MID, 0, 800 - h);

    lv_obj_t *downCont = GuiCreateContainerWithParent(bgCont, w, h - 80 + 20);
    lv_obj_set_style_bg_color(downCont, DARK_BG_COLOR,
                              LV_PART_MAIN | LV_STATE_DEFAULT);
    lv_obj_align(downCont, LV_ALIGN_BOTTOM_MID, 0, 0);
    lv_obj_set_style_border_width(downCont, 0, LV_PART_MAIN | LV_STATE_DEFAULT);
    lv_obj_add_flag(downCont, LV_OBJ_FLAG_CLICKABLE);

    lv_obj_t *img = GuiCreateImg(downCont, &imgRing);
    lv_obj_align(img, LV_ALIGN_TOP_MID, 0, animHeight - 60);
    g_imgRing = img;

    img = GuiCreateImg(downCont, &imgCircular);
    lv_obj_align(img, LV_ALIGN_TOP_MID, 0, animHeight - 55);
    lv_img_set_pivot(img, 5, 25);
    g_imgCircular = img;

    lv_anim_t a;
    lv_anim_init(&a);
    lv_anim_set_var(&a, img);
    lv_anim_set_exec_cb(&a, GuiSetAngle);
    lv_anim_set_values(&a, 0, 3600);
    lv_anim_set_time(&a, 1000);
    lv_anim_set_repeat_count(&a, LV_ANIM_REPEAT_INFINITE);
    lv_anim_start(&a);
    g_animHintBox = bgCont;
    return bgCont;
}

uint16_t GetHintBoxReHeight(uint16_t oldHeight, lv_obj_t *obj)
{
    return (oldHeight += lv_obj_get_self_height(obj));
}

void *GuiCreateResultHintbox(uint16_t h, const void *src, const char *titleText,
                             const char *descText, const char *leftBtnText,
                             lv_color_t leftColor, const char *rightBtnText,
                             lv_color_t rightColor)
{
    lv_obj_t *cont = GuiCreateHintBox(h);
    lv_obj_t *desc = GuiCreateNoticeLabel(cont, descText);
    lv_obj_align(desc, LV_ALIGN_BOTTOM_LEFT, 36, -130);
    lv_obj_t *title = GuiCreateLittleTitleLabel(cont, titleText);
    lv_obj_align_to(title, desc, LV_ALIGN_OUT_TOP_LEFT, 0, -12);
    lv_obj_t *img = GuiCreateImg(cont, src);
    lv_obj_align_to(img, title, LV_ALIGN_OUT_TOP_LEFT, 0, -24);

    if (leftBtnText != NULL) {
        lv_obj_t *leftBtn = GuiCreateTextBtn(cont, leftBtnText);
        lv_obj_align(leftBtn, LV_ALIGN_BOTTOM_LEFT, 36, -24);
        lv_obj_set_size(
            leftBtn, lv_obj_get_self_width(lv_obj_get_child(leftBtn, 0)) + 60, 66);
        lv_obj_set_style_bg_color(leftBtn, leftColor, LV_PART_MAIN);
    }

    lv_obj_t *rightBtn = GuiCreateTextBtn(cont, rightBtnText);
    lv_obj_align(rightBtn, LV_ALIGN_BOTTOM_RIGHT, -36, -24);
    lv_obj_set_size(
        rightBtn, lv_obj_get_self_width(lv_obj_get_child(rightBtn, 0)) + 60, 66);
    lv_obj_set_style_bg_color(rightBtn, rightColor, LV_PART_MAIN);
    return cont;
}

void *GuiCreateGeneralHintBox(const void *src, const char *titleText,
                              const char *desc1Text, const char *desc2Text,
                              const char *leftBtnText, lv_color_t leftColor,
                              const char *rightBtnText, lv_color_t rightColor)
{
    lv_obj_t *img = NULL, *title = NULL, *desc1 = NULL, *desc2 = NULL,
              *leftBtn = NULL, *rightBtn = NULL;
    lv_obj_t *cont = GuiCreateHintBox(800);
    if (desc2Text != NULL) {
        desc2 = GuiCreateIllustrateLabel(cont, desc2Text);
        lv_obj_align(desc2, LV_ALIGN_BOTTOM_LEFT, 36, -130);
    }
    if (desc1Text != NULL) {
        desc1 = GuiCreateIllustrateLabel(cont, desc1Text);
        if (desc2 == NULL) {
            lv_obj_align(desc1, LV_ALIGN_BOTTOM_LEFT, 36, -130);
        } else {
            lv_obj_align_to(desc1, desc2, LV_ALIGN_OUT_TOP_LEFT, 0, -12);
        }
    }
    title = GuiCreateLittleTitleLabel(cont, titleText);
    if (desc1 == NULL) {
        lv_obj_align(title, LV_ALIGN_BOTTOM_LEFT, 36, -130);
    } else {
        lv_obj_align_to(title, desc1, LV_ALIGN_OUT_TOP_LEFT, 0, -12);
    }
    if (src != NULL) {
        img = GuiCreateImg(cont, src);
        lv_obj_align_to(img, title, LV_ALIGN_OUT_TOP_LEFT, 0, -24);
    }

    if (leftBtnText != NULL) {
        leftBtn = GuiCreateTextBtn(cont, leftBtnText);
        lv_obj_align(leftBtn, LV_ALIGN_BOTTOM_LEFT, 36, -20);
        lv_obj_set_size(leftBtn, lv_obj_get_self_width(lv_obj_get_child(leftBtn, 0)) + 40, 66);
        lv_obj_set_style_bg_color(leftBtn, leftColor, LV_PART_MAIN);
    }

    if (rightBtnText != NULL) {
        rightBtn = GuiCreateTextBtn(cont, rightBtnText);
        lv_obj_align(rightBtn, LV_ALIGN_BOTTOM_RIGHT, -36, -20);
        lv_obj_set_size(rightBtn, lv_obj_get_self_width(lv_obj_get_child(rightBtn, 0)) + 40, 66);
        lv_obj_set_style_bg_color(rightBtn, rightColor, LV_PART_MAIN);
    }

    uint32_t height =
        24 + lv_obj_get_self_height(title);
    if (desc1 != NULL) {
        height += 12 + lv_obj_get_self_height(desc1);
    }
    if (img != NULL) {
        height = height + 48 + lv_obj_get_self_width(img);
    }
    if (desc2 != NULL && lv_obj_get_self_height(desc2) != 0) {
        height += (12 + lv_obj_get_self_height(desc2));
    }
    height += 16;
    height += 114;

    GuiHintBoxResize(cont, height);

    return cont;
}

#ifdef CYPHERPUNK_VERSION
static lv_obj_t *CreateZcashWarning(const char *title, const char *desc,
                                    lv_event_cb_t backHandler, lv_event_cb_t continueHandler)
{
    lv_obj_t *cont = GuiCreateGeneralHintBox(&imgWarn, title, desc, NULL,
                     _("zcash_seed_warning_back"), DARK_GRAY_COLOR, _("Continue"), ORANGE_COLOR);
    lv_obj_t *back = GuiGetHintBoxLeftBtn(cont);
    lv_obj_t *next = GuiGetHintBoxRightBtn(cont);
    lv_obj_set_width(back, 196);
    lv_obj_set_width(next, 196);
    lv_obj_add_event_cb(back, backHandler, LV_EVENT_CLICKED, NULL);
    lv_obj_add_event_cb(next, continueHandler, LV_EVENT_CLICKED, NULL);
    lv_obj_t *close = GuiCreateImgButton(cont, &imgClose, 48, backHandler, NULL);
    lv_obj_align_to(close, lv_obj_get_child(cont, 1), LV_ALIGN_TOP_RIGHT, -16, 16);
    return cont;
}

lv_obj_t *GuiCreateZcashSeedWarning(lv_event_cb_t backHandler, lv_event_cb_t continueHandler)
{
    return CreateZcashWarning(_("zcash_seed_warning_title"), _("zcash_seed_warning_desc"), backHandler, continueHandler);
}

lv_obj_t *GuiCreateZcashShareWarning(lv_event_cb_t backHandler, lv_event_cb_t continueHandler)
{
    return CreateZcashWarning(_("Warning"), _("zcash_shamir_warning_desc"), backHandler, continueHandler);
}
#endif

static void BackupConfirmationCheckHandler(lv_event_t *e)
{
    BackupConfirmationHintBox_t *hintBox = lv_event_get_user_data(e);
    if (hintBox == NULL || hintBox->checkBox == NULL) {
        return;
    }

    if (lv_obj_has_state(hintBox->checkBox, LV_STATE_CHECKED)) {
        lv_obj_clear_state(hintBox->checkBox, LV_STATE_CHECKED);
    } else {
        lv_obj_add_state(hintBox->checkBox, LV_STATE_CHECKED);
    }
    GuiSetConfirmButtonEnabled(hintBox->continueButton,
                               lv_obj_has_state(hintBox->checkBox, LV_STATE_CHECKED));
}

lv_obj_t *GuiCreateSdCardErrorHintBox(bool cardMissing, lv_event_cb_t closeCallback)
{
    lv_obj_t *window = GuiCreateHintBox(356);
    lv_obj_t *img = GuiCreateImg(window, &imgFailed);
    lv_obj_align(img, LV_ALIGN_DEFAULT, 38, 492);
    const char *title = cardMissing ? _("firmware_update_sd_failed_access_title") :
                        _("multisig_export_to_sdcard_failed");
    const char *description = cardMissing ? _("firmware_update_sd_failed_access_desc") :
                              _("multisig_export_to_sdcard_failed_desc");
    lv_obj_t *label = GuiCreateLittleTitleLabel(window, title);
    lv_obj_align(label, LV_ALIGN_DEFAULT, 36, 588);
    label = GuiCreateIllustrateLabel(window, description);
    lv_obj_align(label, LV_ALIGN_DEFAULT, 36, 640);
    lv_obj_t *button = GuiCreateTextBtn(window, _("OK"));
    lv_obj_set_style_bg_color(button, cardMissing ? WHITE_COLOR : ORANGE_COLOR, LV_PART_MAIN);
    if (cardMissing) {
        lv_obj_set_style_bg_opa(button, LV_OPA_20, LV_PART_MAIN);
    }
    lv_obj_align(button, LV_ALIGN_BOTTOM_RIGHT, -16, -24);
    lv_obj_add_event_cb(button, closeCallback, LV_EVENT_CLICKED, NULL);
    return window;
}

void * GuiCreateBackupConfirmationHintBox(BackupConfirmationHintBox_t *hintBox)
{
    lv_point_t titleSize, descSize;
    lv_txt_get_size(&titleSize, _("seed_backup_confirm_title"), g_defLittleTitleFont, 0, 0, 408, LV_TEXT_FLAG_NONE);
    lv_txt_get_size(&descSize, _("seed_backup_confirm_desc"), g_defIllustrateFont, 0, 0, 408, LV_TEXT_FLAG_NONE);
    const uint16_t height = 358 + titleSize.y + descSize.y;
    const uint16_t sheetTop = 800 - height;
    lv_obj_t *cont = GuiCreateHintBox(height);
    lv_obj_t *img = GuiCreateImg(cont, &imgWarn);
    lv_obj_align(img, LV_ALIGN_DEFAULT, 36, sheetTop + 44);

    hintBox->container = cont;
    hintBox->closeButton = GuiCreateImgButton(cont, &imgClose, 50, NULL, NULL);
    lv_obj_align(hintBox->closeButton, LV_ALIGN_DEFAULT, 394, sheetTop + 28);

    lv_obj_t *title = GuiCreateLittleTitleLabel(cont, _("seed_backup_confirm_title"));
    lv_obj_align(title, LV_ALIGN_DEFAULT, 36, sheetTop + 142);

    lv_obj_t *desc = GuiCreateNoticeLabel(cont, _("seed_backup_confirm_desc"));
    lv_obj_set_width(desc, 408);
    lv_label_set_long_mode(desc, LV_LABEL_LONG_WRAP);
    GuiAlignToPrevObj(desc, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 12);
    lv_obj_refr_size(desc);

    lv_obj_t *checkRow = GuiCreateContainerWithParent(cont, 408, 72);
    lv_obj_set_style_bg_opa(checkRow, LV_OPA_0, LV_PART_MAIN);
    lv_obj_add_flag(checkRow, LV_OBJ_FLAG_CLICKABLE);
    lv_obj_align_to(checkRow, desc, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 18);

    hintBox->checkBox = GuiCreateSingleCheckBox(checkRow, "");
    lv_obj_set_size(hintBox->checkBox, 36, 36);
    lv_obj_align(hintBox->checkBox, LV_ALIGN_LEFT_MID, 0, 0);
    lv_obj_clear_flag(hintBox->checkBox, LV_OBJ_FLAG_CLICKABLE);

    lv_obj_t *checkLabel = GuiCreateTextLabel(checkRow, _("seed_backup_confirm_check"));
    lv_obj_set_width(checkLabel, 348);
    lv_label_set_long_mode(checkLabel, LV_LABEL_LONG_WRAP);
    lv_obj_align(checkLabel, LV_ALIGN_LEFT_MID, 40, 0);
    lv_obj_add_event_cb(checkRow, BackupConfirmationCheckHandler, LV_EVENT_CLICKED, hintBox);

    hintBox->continueButton = GuiCreateTextBtn(cont, _("Continue"));
    lv_obj_set_size(hintBox->continueButton, 408, 66);
    lv_obj_align_to(hintBox->continueButton, checkRow, LV_ALIGN_OUT_BOTTOM_LEFT, 0, 24);
    GuiSetConfirmButtonEnabled(hintBox->continueButton, false);

    return cont;
}

typedef struct TooltipQRCodeParam {
    char *title;
    char *link;
} TooltipQRCodeParam_t;

static TooltipQRCodeParam_t* g_tooltipQRCodeParam = NULL;

void CloseTooltipHintBoxHandler()
{
    if (g_tooltipHintBox != NULL) {
        lv_obj_del(g_tooltipHintBox);
        g_tooltipHintBox = NULL;
    }
    if (g_tooltipQRCodeParam != NULL) {
        SRAM_FREE(g_tooltipQRCodeParam);
        g_tooltipQRCodeParam = NULL;
    }
}

static void GuiTooltipQRCodeHintBoxOpen(lv_event_t *e)
{
    if (g_tooltipQRCodeParam == NULL) {
        return;
    }
    GuiQRCodeHintBoxOpen(g_tooltipQRCodeParam->link, g_tooltipQRCodeParam->title, g_tooltipQRCodeParam->link);
    CloseTooltipHintBoxHandler();
}

void GuiCreateTooltipHintBox(const char *titleText, const char *descText, const char *link)
{
    lv_obj_t *title = NULL, *desc = NULL, *linkLabel = NULL;
    g_tooltipHintBox = GuiCreateHintBox(800);

    uint32_t height = 48;

    if (link != NULL) {
        height += 12;
        lv_obj_t *learnMoreCont = GuiCreateContainerWithParent(g_tooltipHintBox, 144, 30);
        lv_obj_add_flag(learnMoreCont, LV_OBJ_FLAG_CLICKABLE);
        g_tooltipQRCodeParam = SRAM_MALLOC(sizeof(TooltipQRCodeParam_t));
        g_tooltipQRCodeParam->title = titleText;
        g_tooltipQRCodeParam->link = link;
        lv_obj_add_event_cb(learnMoreCont, GuiTooltipQRCodeHintBoxOpen, LV_EVENT_CLICKED, NULL);
        lv_obj_align(learnMoreCont, LV_ALIGN_BOTTOM_LEFT, 36, -130);
        lv_obj_set_style_bg_opa(learnMoreCont, 0, LV_PART_MAIN);

        linkLabel = GuiCreateIllustrateLabel(learnMoreCont, _("learn_more"));
        lv_obj_set_style_text_color(linkLabel, BLUE_GREEN_COLOR, LV_PART_MAIN);

        lv_obj_t *img = GuiCreateImg(learnMoreCont, &imgQrcodeTurquoise);
        lv_obj_align_to(img, linkLabel, LV_ALIGN_TOP_RIGHT, 36, 3);
        height = height + 30 + 16;
    }

    uint32_t descHeight = 0;
    if (descText != NULL) {
        height += 12;
        desc = GuiCreateNoticeLabel(g_tooltipHintBox, descText);
        if (linkLabel != NULL) {
            lv_obj_align_to(desc, linkLabel, LV_ALIGN_OUT_TOP_LEFT, 0, -12);
        } else {
            lv_obj_align(desc, LV_ALIGN_BOTTOM_LEFT, 36, -(lv_obj_get_self_height(desc) + 172));
        }
        descHeight = lv_obj_get_self_height(desc);
        height += descHeight;
    }

    if (titleText != NULL) {
        title = GuiCreateTextLabel(g_tooltipHintBox, titleText);
        if (desc != NULL) {
            lv_obj_align_to(title, desc, LV_ALIGN_OUT_TOP_LEFT, 0, -12);
        } else {
            lv_obj_align(title, LV_ALIGN_BOTTOM_LEFT, 36, -(descHeight + 172 + 48));
        }
        height += 36;
    }

    height += 114;
    lv_obj_t *rightBtn = GuiCreateTextBtn(g_tooltipHintBox, _("got_it"));
    lv_obj_align(rightBtn, LV_ALIGN_BOTTOM_RIGHT, -36, -24);
    lv_obj_set_size(rightBtn, lv_obj_get_self_width(lv_obj_get_child(rightBtn, 0)) + 60, 66);
    lv_obj_set_style_bg_color(rightBtn, DARK_GRAY_COLOR, LV_PART_MAIN);
    lv_obj_add_event_cb(rightBtn, CloseTooltipHintBoxHandler, LV_EVENT_CLICKED, g_tooltipHintBox);

    GuiHintBoxResize(g_tooltipHintBox, height);
}

void *GuiCreateUpdateHintbox(const void *src, const char *titleText,
                             const char *descText, const char *leftBtnText,
                             lv_color_t leftColor, const char *rightBtnText,
                             lv_color_t rightColor, bool checkSumDone)
{
    lv_obj_t *cont = GuiCreateHintBox(800);
    lv_obj_t *checksum =
        GuiCreateIllustrateLabel(cont, _("firmware_update_sd_checksum_desc"));
    if (checkSumDone) {
        lv_label_set_text(checksum, _("firmware_update_sd_checksum_done"));
    }
    lv_label_set_recolor(checksum, true);
    lv_obj_set_style_text_font(checksum, g_defIllustrateFont, LV_PART_MAIN);
    lv_obj_align(checksum, LV_ALIGN_BOTTOM_LEFT, 36, -130);
    lv_obj_t *desc = GuiCreateNoticeLabel(cont, descText);
    if (checkSumDone) {
        lv_obj_align(desc, LV_ALIGN_BOTTOM_LEFT, 36, -232);
    } else {
        lv_obj_align_to(desc, checksum, LV_ALIGN_OUT_TOP_LEFT, 0, -12);
    }
    lv_obj_t *title = GuiCreateLittleTitleLabel(cont, titleText);
    lv_obj_align_to(title, desc, LV_ALIGN_OUT_TOP_LEFT, 0, -12);
    lv_obj_t *img = GuiCreateImg(cont, src);
    lv_obj_align_to(img, title, LV_ALIGN_OUT_TOP_LEFT, 0, -24);

    if (leftBtnText != NULL) {
        lv_obj_t *leftBtn = GuiCreateTextBtn(cont, leftBtnText);
        lv_obj_align(leftBtn, LV_ALIGN_BOTTOM_LEFT, 36, -24);
        lv_obj_set_size(
            leftBtn, lv_obj_get_self_width(lv_obj_get_child(leftBtn, 0)) + 60, 66);
        lv_obj_set_style_bg_color(leftBtn, leftColor, LV_PART_MAIN);
    }

    lv_obj_t *rightBtn = GuiCreateTextBtn(cont, rightBtnText);
    lv_obj_align(rightBtn, LV_ALIGN_BOTTOM_RIGHT, -36, -24);
    lv_obj_set_size(rightBtn, lv_obj_get_self_width(lv_obj_get_child(rightBtn, 0)) + 60, 66);
    lv_obj_set_style_bg_color(rightBtn, rightColor, LV_PART_MAIN);
    uint32_t height = 48 + lv_obj_get_self_width(img) + 24 +
                      lv_obj_get_self_height(title) + 12 +
                      lv_obj_get_self_height(desc) + 12 +
                      lv_obj_get_self_height(checksum) + 16 + 24 + 66 + 24;
    GuiHintBoxResize(cont, height);

    return cont;
}

void *GuiGetHintBoxRightBtn(lv_obj_t *parent)
{
    return lv_obj_get_child(parent, lv_obj_get_child_cnt(parent) - 1);
}

void *GuiGetHintBoxLeftBtn(lv_obj_t *parent)
{
    return lv_obj_get_child(parent, lv_obj_get_child_cnt(parent) - 2);
}

void *GuiCreateMoreInfoHintBox(const void *src, const char *titleText,
                               MoreInfoTable_t *table, uint8_t cnt,
                               bool isCling, void *parent)
{
    lv_obj_t *title = NULL;
    lv_obj_t *cont = GuiCreateHintBox(800);
    uint32_t height = 12 + 12;

    for (int8_t i = cnt - 1; i >= 0; --i) {
        lv_obj_t *btn =
            GuiCreateSelectButton(cont, table[i].name, table[i].src,
                                  table[i].callBack, table[i].param, isCling);
        if (i == cnt - 1) {
            lv_obj_align(btn, LV_ALIGN_BOTTOM_MID, 0, -12);
        } else {
            GuiAlignToPrevObj(btn, LV_ALIGN_OUT_TOP_LEFT, 0, -12);
        }
        height += 96;
    }

    if (titleText != NULL) {
        title = GuiCreateIllustrateLabel(cont, titleText);
        GuiAlignToPrevObj(title, LV_ALIGN_OUT_TOP_LEFT, 24, -24);
        height += 66;
    }

    if (src != NULL) {
        lv_obj_t *btn =
            GuiCreateImgButton(cont, src, 64, CloseHintBoxHandler, parent);
        lv_obj_align(btn, LV_ALIGN_BOTTOM_RIGHT, -24, 64 + 24 - height);
    }
    lv_obj_add_event_cb(lv_obj_get_child(cont, 0), CloseHintBoxHandler,
                        LV_EVENT_CLICKED, parent);
    GuiHintBoxResize(cont, height);

    return cont;
}
