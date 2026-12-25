#ifndef _GUI_NEAR_H
#define _GUI_NEAR_H

#include "librust_c.h"
#include "stdbool.h"
#include "gui.h"

void GuiSetNearUrData(URParseResult *urResult, URParseMultiResult *urMultiResult, bool multi);
void *GuiGetNearData(void);
PtrT_TransactionCheckResult GuiGetNearCheckResult(void);
void FreeNearMemory(void);
UREncodeResult *GuiGetNearSignQrCodeData(void);
void GuiNearTxOverview(lv_obj_t *parent, void *totalData);
void GuiNearTxDetails(lv_obj_t *parent, void *totalData);

#endif
