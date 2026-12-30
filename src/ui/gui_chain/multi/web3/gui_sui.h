#ifndef _GUI_SUI_H
#define _GUI_SUI_H

void GuiSetSuiUrData(URParseResult *urResult, URParseMultiResult *urMultiResult, bool multi);
void *GuiGetSuiData(void);
void *GuiGetSuiSignMessageHashData(void);
void GuiShowSuiSignMessageHash(lv_obj_t *parent, void *totalData);
PtrT_TransactionCheckResult GuiGetSuiCheckResult(void);
PtrT_TransactionCheckResult GuiGetSuiSignHashCheckResult(void);
bool GuiSuiHashReviewReady(void);
void FreeSuiMemory(void);
int GetSuiDetailLen(void *param);
void GetSuiDetail(void *indata, void *param, uint32_t maxLen);
UREncodeResult *GuiGetSuiSignQrCodeData(void);
UREncodeResult *GuiGetSuiSignHashQrCodeData(void);
#endif
