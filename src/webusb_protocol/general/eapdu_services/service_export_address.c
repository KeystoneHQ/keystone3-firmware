#include "service_export_address.h"
#include "user_msg.h"
#include "user_utils.h"
#include "gui.h"
#include "gui_lock_widgets.h"
#include "gui_home_widgets.h"
#include "gui_wallet.h"
#include "cmsis_os.h"

/* DEFINES */

/* TYPEDEFS */
enum Chain {
    ETH,
};

enum {
    OFFSET_CHAIN = 0,
    OFFSET_WALLET = 2,
    OFFSET_TYPE = 4
};

#ifdef WEB3_VERSION
struct EthParams {
    uint8_t n;
    ETHAccountType type;
    uint8_t chain;
    uint8_t wallet;
};

typedef struct {
    uint16_t requestID;
    uint8_t n;
    uint8_t wallet;
    ETHAccountType type;
} ExportAddressParams_t;
#endif


#ifdef WEB3_VERSION
/* FUNC DECLARATION*/
static void ExportEthAddress(uint16_t requestID, uint8_t n, ETHAccountType type);

/* STATIC VARIABLES */
static ExportAddressParams_t *g_exportAddressParams = NULL;
static osMutexId_t g_exportAddressMutex = NULL;

static void ExportAddressLock(void)
{
    if (g_exportAddressMutex == NULL) {
        g_exportAddressMutex = osMutexNew(NULL);
        ASSERT(g_exportAddressMutex != NULL);
    }
    osMutexAcquire(g_exportAddressMutex, osWaitForever);
}

static void ExportAddressUnlock(void)
{
    if (g_exportAddressMutex != NULL) {
        osMutexRelease(g_exportAddressMutex);
    }
}

static struct EthParams *NewParams()
{
    struct EthParams *params = (struct EthParams *)SRAM_MALLOC(sizeof(struct EthParams));
    params->n = -1;
    params->type = -1;
    params->chain = -1;
    params->wallet = -1;
    return params;
}

static bool IsValidParams(struct EthParams *params)
{
    if (params == NULL || params->n == -1 || params->type == -1 || params->chain == -1 || params->wallet == -1) {
        return false;
    }
    return true;
}

static struct EthParams *ParseParams(const char *data, size_t dataLength)
{
    if (data == NULL || dataLength < (OFFSET_TYPE + 2)) {
        return NULL;
    }

    struct EthParams *params = NewParams();
    if (params == NULL) {
        return NULL;
    }

    params->n = 0;
    params->chain = extract_16bit_value((const uint8_t *)data, OFFSET_CHAIN);
    params->wallet = extract_16bit_value((const uint8_t *)data, OFFSET_WALLET);
    params->type = extract_16bit_value((const uint8_t *)data, OFFSET_TYPE);

    return params;
}

uint8_t GetExportWallet()
{
    uint8_t wallet = DEFAULT;
    ExportAddressLock();
    if (g_exportAddressParams != NULL) {
        wallet = g_exportAddressParams->wallet;
    }
    ExportAddressUnlock();
    return wallet;
}

void ExportAddressApprove()
{
    ExportAddressParams_t params = {0};
    bool hasPending = false;

    ExportAddressLock();
    if (g_exportAddressParams != NULL) {
        params = *g_exportAddressParams;
        SRAM_FREE(g_exportAddressParams);
        g_exportAddressParams = NULL;
        hasPending = true;
    }
    ExportAddressUnlock();

    if (!hasPending) {
        return;
    }
    ExportEthAddress(params.requestID, params.n, params.type);
}

void ExportAddressReject()
{
    uint16_t requestID = 0;
    bool hasPending = false;

    ExportAddressLock();
    if (g_exportAddressParams != NULL) {
        requestID = g_exportAddressParams->requestID;
        SRAM_FREE(g_exportAddressParams);
        g_exportAddressParams = NULL;
        hasPending = true;
    }
    ExportAddressUnlock();

    if (!hasPending) {
        return;
    }
    SendEApduResponseError(EAPDU_PROTOCOL_HEADER, CMD_EXPORT_ADDRESS, requestID, PRS_EXPORT_ADDRESS_REJECTED, "Export address is rejected");
}

static void ExportEthAddress(uint16_t requestID, uint8_t n, ETHAccountType type)
{
#ifndef COMPILE_SIMULATOR
#ifdef WEB3_VERSION
    UREncodeResult *urResult = GetUnlimitedMetamaskDataForAccountType(type);

    if (urResult == NULL) {
        SendEApduResponseError(EAPDU_PROTOCOL_HEADER, CMD_EXPORT_ADDRESS, requestID, PRS_EXPORT_ADDRESS_ERROR, "Failed to encode address");
        return;
    }
    if (urResult->error_code != 0) {
        SendEApduResponseError(EAPDU_PROTOCOL_HEADER, CMD_EXPORT_ADDRESS, requestID, PRS_EXPORT_ADDRESS_ERROR, urResult->error_message);
        free_ur_encode_result(urResult);
        return;
    }

    cJSON *root = cJSON_CreateObject();
    char *json_str = NULL;
    if (root != NULL && cJSON_AddStringToObject(root, "payload", urResult->data) != NULL) {
        json_str = cJSON_PrintBuffered(root, BUFFER_SIZE_1024, false);
    }
    free_ur_encode_result(urResult);
    cJSON_Delete(root);
    if (json_str == NULL) {
        SendEApduResponseError(EAPDU_PROTOCOL_HEADER, CMD_EXPORT_ADDRESS, requestID, PRS_EXPORT_ADDRESS_ERROR, "Failed to encode response");
        return;
    }

    EAPDUResponsePayload_t result = {
        .data = (uint8_t *)json_str,
        .dataLen = strlen(json_str),
        .status = RSP_SUCCESS_CODE,
        .cla = EAPDU_PROTOCOL_HEADER,
        .commandType = CMD_EXPORT_ADDRESS,
        .requestID = requestID,
    };
    SendEApduResponse(&result);
    EXT_FREE(json_str);
#endif
#endif
}

static bool CheckExportAcceptable(EAPDURequestPayload_t *payload)
{
    if (GuiLockScreenIsTop()) {
        SendEApduResponseError(EAPDU_PROTOCOL_HEADER, CMD_EXPORT_ADDRESS, payload->requestID, PRS_EXPORT_ADDRESS_DISALLOWED, "Export address is not allowed when the device is locked");
        return false;
    }
    // Only allow on specific pages
    if (!GuiHomePageIsTop()) {
        SendEApduResponseError(EAPDU_PROTOCOL_HEADER, CMD_EXPORT_ADDRESS, payload->requestID, PRS_EXPORT_ADDRESS_DISALLOWED, "Export address is just allowed on specific pages");
        return false;
    }
    return true;
}

void ExportAddressService(EAPDURequestPayload_t *payload)
{
    bool isBusy = false;
    bool paramsStored = false;

    if (!CheckExportAcceptable(payload)) {
        return;
    }

    ExportAddressLock();
    if (g_exportAddressParams != NULL) {
        isBusy = true;
    }
    ExportAddressUnlock();
    if (isBusy) {
        SendEApduResponseError(EAPDU_PROTOCOL_HEADER, CMD_EXPORT_ADDRESS, payload->requestID, PRS_EXPORT_ADDRESS_BUSY, "Export address is busy, please try again later");
        return;
    }

    struct EthParams *params = ParseParams((char *)payload->data, payload->dataLen);
    if (!IsValidParams(params)) {
        SendEApduResponseError(EAPDU_PROTOCOL_HEADER, CMD_EXPORT_ADDRESS, payload->requestID, PRS_EXPORT_ADDRESS_INVALID_PARAMS, "Invalid params");
        SRAM_FREE(params);
        return;
    }

    if (params->chain == ETH) {
        ExportAddressLock();
        if (g_exportAddressParams != NULL) {
            isBusy = true;
        } else {
            g_exportAddressParams = (ExportAddressParams_t *)SRAM_MALLOC(sizeof(ExportAddressParams_t));
            if (g_exportAddressParams != NULL) {
                g_exportAddressParams->requestID = payload->requestID;
                g_exportAddressParams->n = params->n;
                g_exportAddressParams->type = params->type;
                g_exportAddressParams->wallet = params->wallet;
                paramsStored = true;
            }
        }
        ExportAddressUnlock();

        if (isBusy || !paramsStored) {
            SendEApduResponseError(EAPDU_PROTOCOL_HEADER, CMD_EXPORT_ADDRESS, payload->requestID, PRS_EXPORT_ADDRESS_BUSY, "Export address is busy, please try again later");
            SRAM_FREE(params);
            return;
        }

        EAPDUResultPage_t *resultPage = (EAPDUResultPage_t *)SRAM_MALLOC(sizeof(EAPDUResultPage_t));
        if (resultPage != NULL) {
            resultPage->command = CMD_EXPORT_ADDRESS;
            resultPage->error_code = 0;
            resultPage->error_message[0] = '\0';
            GotoResultPage(resultPage);
            SRAM_FREE(resultPage);
        }
    } else {
        SendEApduResponseError(EAPDU_PROTOCOL_HEADER, CMD_EXPORT_ADDRESS, payload->requestID, PRS_EXPORT_ADDRESS_UNSUPPORTED_CHAIN, "Unsupported chain");
    }

    SRAM_FREE(params);
}

#endif
