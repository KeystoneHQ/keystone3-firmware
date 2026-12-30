#ifndef _GUI_IOTA_H
#define _GUI_IOTA_H

void GuiSetIotaUrData(URParseResult *urResult, URParseMultiResult *urMultiResult, bool multi);
void *GuiGetIotaData(void);
void *GuiGetIotaSignMessageHashData(void);
void GuiShowIotaSignMessageHash(lv_obj_t *parent, void *totalData);
void GuiIotaHashReviewDisplayed(const DisplayIotaSignMessageHash *data);
bool GuiIotaHashReviewReady(void);
PtrT_TransactionCheckResult GuiGetIotaCheckResult(void);
PtrT_TransactionCheckResult GuiGetIotaSignHashCheckResult(void);
void FreeIotaMemory(void);
int GetIotaDetailLen(void *param);
void GetIotaDetail(void *indata, void *param, uint32_t maxLen);
UREncodeResult *GuiGetIotaSignQrCodeData(void);
UREncodeResult *GuiGetIotaSignHashQrCodeData(void);
void GuiIotaTxOverview(lv_obj_t *parent, void *totalData);
void GuiIotaTxRawData(lv_obj_t *parent, void *totalData);
bool GetIotaIsMessage(void *indata, void *param);
bool IsIotaMsg(ViewType viewType);
bool GetIotaIsTransaction(void *indata, void *param);
bool GetIotaShowOverview(void *indata, void *param);
#endif
