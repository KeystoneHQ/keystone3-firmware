#include "service_resolve_ur.h"

#include "drv_usb.h"
#include "general_msg.h"
#include "gui_chain.h"
#include "gui_framework.h"
#include "gui_home_widgets.h"
#include "gui_key_derivation_request_widgets.h"
#include "gui_lock_widgets.h"
#include "gui_resolve_ur.h"
#include "gui_views.h"
#include "qrdecode_task.h"
#include "user_delay.h"
#include "cmsis_os.h"
#include "user_msg.h"

#include <stdio.h>
#include <string.h>

/* DEFINES */
#define REQUEST_ID_IDLE 0xFFFF

/* TYPEDEFS */

/* FUNC DECLARATION*/
static bool BasicHandlerFunc(const void *data, uint32_t data_len, uint16_t requestID, StatusEnum status);
bool GuiIsSetup(void);

/* STATIC VARIABLES */
static uint16_t g_requestID = REQUEST_ID_IDLE;

static void SetResultPageErrorMessage(EAPDUResultPage_t *resultPage, const void *data, uint32_t dataLen)
{
    size_t copyLen = 0;

    if (resultPage == NULL) {
        return;
    }
    if (data != NULL) {
        copyLen = dataLen;
        if (copyLen >= sizeof(resultPage->error_message)) {
            copyLen = sizeof(resultPage->error_message) - 1;
        }
        if (copyLen > 0) {
            memcpy(resultPage->error_message, data, copyLen);
        }
    }
    resultPage->error_message[copyLen] = '\0';
}

/// Builds the JSON EAPDU reply for a UR result into `payload`. The caller frees `payload->data` with
/// `EXT_FREE`.
static bool BuildURResultPayload(EAPDUResponsePayload_t *payload, const void *data, uint16_t requestID, StatusEnum status)
{
    char *json_str = NULL;
    const char *text = data != NULL ? (const char *)data : "";
    cJSON *root = cJSON_CreateObject();
    if (root != NULL && cJSON_AddStringToObject(root, "payload", text) != NULL) {
        // Size the buffer for the whole reply so cJSON doesn't grow it by copying. UR text needs
        // no escaping.
        size_t bufferSize = strlen(text) + 64;
        if (bufferSize < BUFFER_SIZE_1024 * 4) {
            bufferSize = BUFFER_SIZE_1024 * 4;
        }
        json_str = cJSON_PrintBuffered(root, (int)bufferSize, false);
    }
    if (root != NULL) {
        cJSON_Delete(root);
    }
    if (json_str == NULL) {
        return false;
    }
    payload->data = (uint8_t *)json_str;
    payload->dataLen = strlen(json_str);
    payload->status = status;
    payload->cla = EAPDU_PROTOCOL_HEADER;
    payload->commandType = CMD_RESOLVE_UR;
    payload->requestID = requestID;
    return true;
}

/// Sends a UR result to the host. It doesn't release the active request. Returns false if the reply
/// didn't reach the host. See `EApduSenderStep`.
static bool BasicHandlerFunc(const void *data, uint32_t data_len, uint16_t requestID, StatusEnum status)
{
    EAPDUResponsePayload_t payload;
    bool sent = false;
    (void)data_len;
    if (BuildURResultPayload(&payload, data, requestID, status)) {
        sent = SendEApduResponse(&payload);
        EXT_FREE(payload.data);
    }
    return sent;
}

/// Opens the result page for a UR result the device tried to send, unless its status has none. A
/// success that didn't reach the host shows as a failure.
static void OpenURResultPage(const void *data, uint32_t data_len, StatusEnum status, bool sent)
{
    if (status == PRS_PARSING_DISALLOWED || status == PRS_PARSING_REJECTED || status == PRS_PARSING_VERIFY_PASSWORD_ERROR || status == PRS_EXPORT_HARDWARE_CALL_SUCCESS) {
        return;
    }
    EAPDUResultPage_t *resultPage = (EAPDUResultPage_t *)SRAM_MALLOC(sizeof(EAPDUResultPage_t));
    if (resultPage == NULL) {
        return;
    }
    resultPage->command = CMD_RESOLVE_UR;
    if (!sent && status == RSP_SUCCESS_CODE) {
        const char *sendError = "USB transfer failed. Reconnect and try again.";
        resultPage->error_code = RSP_FAILURE_CODE;
        SetResultPageErrorMessage(resultPage, sendError, strlen(sendError));
    } else {
        resultPage->error_code = status;
        SetResultPageErrorMessage(resultPage, data, data_len);
    }
    GotoResultPage(resultPage);
    SRAM_FREE(resultPage);
}

/// Sends a UR result to the host, releases the request, then opens its result page.
void HandleURResultViaUSBFunc(const void *data, uint32_t data_len, uint16_t requestID, StatusEnum status)
{
    StatusEnum sendStatus = status;
    if (status == PRS_EXPORT_HARDWARE_CALL_SUCCESS) {
        sendStatus = RSP_SUCCESS_CODE;
    }

    bool sent = BasicHandlerFunc(data, data_len, requestID, sendStatus);
    g_requestID = REQUEST_ID_IDLE;
    OpenURResultPage(data, data_len, status, sent);
}

// A UR result being sent from the UI task a few frames at a time. See `StartURResultSend`.
static struct {
    EApduSender_t sender;
    uint32_t startTick;
    StatusEnum status;
    char message[EAPDU_RESULT_ERROR_MESSAGE_MAX_LEN];
    bool active;
} g_urResultSend;

/// Ends the send: frees its reply, releases the request and, if USB is still up, opens the result
/// page as `HandleURResultViaUSBFunc` would.
static URResultSendState_t EndURResultSend(bool sent)
{
    CancelURResultSend();
    if (!UsbInitState()) {
        return UR_RESULT_SEND_USB_LOST;
    }
    OpenURResultPage(g_urResultSend.message, strlen(g_urResultSend.message), g_urResultSend.status, sent);
    return UR_RESULT_SEND_ENDED;
}

URResultSendState_t StartURResultSend(const void *data, uint32_t data_len, uint16_t requestID, StatusEnum status)
{
    EAPDUResponsePayload_t payload;
    g_urResultSend.status = status;
    // Keep the part of the message the result page shows, since `data` doesn't outlive this call.
    uint32_t messageLen = data_len < sizeof(g_urResultSend.message) ? data_len : sizeof(g_urResultSend.message) - 1;
    if (data == NULL) {
        messageLen = 0;
    }
    if (messageLen > 0) {
        memcpy_s(g_urResultSend.message, sizeof(g_urResultSend.message), data, messageLen);
    }
    g_urResultSend.message[messageLen] = '\0';
    payload.data = NULL;
    if (BuildURResultPayload(&payload, data, requestID, status) && EApduSenderInit(&g_urResultSend.sender, &payload)) {
        g_urResultSend.startTick = osKernelGetTickCount();
        g_urResultSend.active = true;
        return UR_RESULT_SEND_RUNNING;
    }
    if (payload.data != NULL) {
        EXT_FREE(payload.data);
    }
    g_requestID = REQUEST_ID_IDLE;
    return EndURResultSend(false);
}

URResultSendState_t StepURResultSend(void)
{
    if (!g_urResultSend.active) {
        return UR_RESULT_SEND_ENDED;
    }
    EApduSender_t *sender = &g_urResultSend.sender;
    // Keep the pace `SendEApduResponse` sends at, however often this is called.
    uint32_t due = (osKernelGetTickCount() - g_urResultSend.startTick) / EAPDU_FRAME_INTERVAL_MS + 1U;
    if (sender->packetIndex < sender->totalPackets && due <= sender->packetIndex) {
        return UR_RESULT_SEND_RUNNING;
    }
    EApduSendState_t state = EApduSenderStep(sender, due > sender->packetIndex ? due - sender->packetIndex : 1U);
    if (state == EAPDU_SEND_PROGRESS || state == EAPDU_SEND_STALLED) {
        return UR_RESULT_SEND_RUNNING;
    }
    if (state == EAPDU_SEND_FAILED) {
        printf("EAPDU send failed at frame %u of %u\r\n", (unsigned int)sender->packetIndex, (unsigned int)sender->totalPackets);
    }
    return EndURResultSend(state == EAPDU_SEND_DONE);
}

void CancelURResultSend(void)
{
    if (g_urResultSend.active) {
        EXT_FREE(g_urResultSend.sender.payload.data);
        g_urResultSend.active = false;
        g_requestID = REQUEST_ID_IDLE;
    }
}

void HandleURResultViaUSBAsyncFunc(const void *data, uint32_t data_len, uint16_t requestID, StatusEnum status)
{
    if (data == NULL) {
        return;
    }

    uint32_t msgLen = sizeof(USBURResultMsg_t) + data_len + 1;
    USBURResultMsg_t *msg = (USBURResultMsg_t *)SRAM_MALLOC(msgLen);
    if (msg == NULL) {
        HandleURResultViaUSBFunc(data, data_len, requestID, status);
        return;
    }

    msg->dataLen = data_len;
    msg->requestID = requestID;
    msg->status = status;
    memcpy(msg->data, data, data_len);
    msg->data[data_len] = '\0';

    if (PubBufferMsg(USB_MSG_HANDLE_UR_RESULT, msg, msgLen) != MSG_SUCCESS) {
        HandleURResultViaUSBFunc(data, data_len, requestID, status);
    }
    SRAM_FREE(msg);
}

uint16_t GetCurrentUSParsingRequestID()
{
    return g_requestID;
};

void ClearUSBRequestId(void)
{
    g_requestID = REQUEST_ID_IDLE;
}

static void GotoFailPage(StatusEnum error_code, const char *error_message);
static bool CheckURAcceptable(void);

static bool CheckURAcceptable(void)
{
    if (GuiLockScreenIsTop()) {
        const char *data = "Device is locked";
        HandleURResultViaUSBFunc(data, strlen(data), g_requestID, PRS_PARSING_DISALLOWED);
        return false;
    }
    // Only allow URL parsing on specific pages
    if (GuiIsSetup()) {
        const char *data = "Export address is just allowed on specific pages";
        HandleURResultViaUSBFunc(data, strlen(data), g_requestID, PRS_PARSING_DISALLOWED);
        return false;
    }
    return true;
}

static void GotoFailPage(StatusEnum error_code, const char *error_message)
{
    uint32_t errorMessageLen = error_message == NULL
                               ? 0
                               : strnlen_s(error_message, EAPDU_RESULT_ERROR_MESSAGE_MAX_LEN - 1);
    HandleURResultViaUSBFunc(error_message, errorMessageLen, g_requestID, error_code);
}

static bool IsRequestAllowed(uint32_t requestID)
{
#ifdef CYPHERPUNK_VERSION
    // Bonsai signs only QR requests. The review picks its QR or USB signer from the request ID
    // and reads REQUEST_ID_IDLE as QR, so a USB request can't use it.
    if (requestID == REQUEST_ID_IDLE) {
        const char *data = "Request ID 0xFFFF is reserved";
        BasicHandlerFunc(data, strlen(data), requestID, PRS_PARSING_DISALLOWED);
        return false;
    }
#endif
    if (g_requestID != REQUEST_ID_IDLE) {
        const char *data = "Previous request is not finished";
        StatusEnum status = PRS_PARSING_DISALLOWED;
        if (GuiCheckIfViewOpened(&g_keyDerivationRequestView)) {
            data = "Waiting for user approval";
        }
        BasicHandlerFunc(data, strlen(data), requestID, status);
        return false;
    }

    return true;
}

static void HandleHardwareCall(struct URParseResult *urResult)
{
    if (GuiCheckIfViewOpened(&g_keyDerivationRequestView)) {
        if (!GuiKeyDerivationRequestIsUsbPasswordReady()) {
            const char *data = "Waiting for user approval";
            printf("[USB ResolveUR] hardware_call source=view_open wait_ui req=%u\r\n", (unsigned int)g_requestID);
            HandleURResultViaUSBFunc(data, strlen(data), g_requestID, PRS_PARSING_DISALLOWED);
            free_ur_parse_result(urResult);
            return;
        }
        GuiSetKeyDerivationRequestData(urResult, NULL, false);
        PubValueMsg(UI_MSG_USB_HARDWARE_VIEW, 0);
        return;
    }

    if (GuiHomePageIsTop()) {
        GuiSetKeyDerivationRequestData(urResult, NULL, false);
        PubValueMsg(UI_MSG_USB_HARDWARE_VIEW, 0);
        return;
    }

    const char *data = "Export address is just allowed on specific pages";
    HandleURResultViaUSBFunc(data, strlen(data), g_requestID, PRS_PARSING_DISALLOWED);
    free_ur_parse_result(urResult);
    g_requestID = REQUEST_ID_IDLE;
}

static bool HandleNormalCall(void)
{
    if (GuiHomePageIsTop()) {
        return true;
    }

    if (GuiCheckIfTopView(&g_USBTransportView) || GuiCheckIfTopView(&g_keyDerivationRequestView)) {
        PubValueMsg(UI_MSG_USB_TRANSPORT_NEXT_VIEW, 0);
        UserDelay(200);
        return true;
    }

    const char *data = "Export address is just allowed on specific pages";
    HandleURResultViaUSBFunc(data, strlen(data), g_requestID, PRS_PARSING_DISALLOWED);
    g_requestID = REQUEST_ID_IDLE;
    return false;
}

static void HandleCheckResult(PtrT_TransactionCheckResult checkResult, UrViewType_t urViewType)
{
    if (checkResult == NULL) {
        GotoFailPage(PRS_PARSING_ERROR, "Transaction check failed");
    } else if (checkResult->error_code == 0) {
        PubValueMsg(UI_MSG_PREPARE_RECEIVE_UR_USB, urViewType.viewType);
    } else if (checkResult->error_code == MasterFingerprintMismatch ||
               checkResult->error_code == BitcoinNoMyInputs) {
        const char *data = _("usb_transport_mismatched_wallet_desc");
        GotoFailPage(PRS_PARSING_MISMATCHED_WALLET, data);
    } else {
        GotoFailPage(PRS_PARSING_ERROR, checkResult->error_message);
    }
}

void ProcessURValidationError(EAPDURequestPayload_t *payload, const char *error_message)
{
    if ((payload == NULL) || (error_message == NULL)) {
        return;
    }
    if (!IsRequestAllowed(payload->requestID)) {
        return;
    }

    g_requestID = payload->requestID;
    HandleURResultViaUSBFunc(error_message, strlen(error_message), g_requestID, PRS_PARSING_ERROR);
}

struct URParseResult *DecodeURRequest(const EAPDURequestPayload_t *payload)
{
#ifndef COMPILE_SIMULATOR
    if (!IsRequestAllowed(payload->requestID)) {
        return NULL;
    }
    g_requestID = payload->requestID;
    return parse_ur((char *)payload->data);
#else
    return NULL;
#endif
}

void ProcessURService(struct URParseResult *urResult)
{
#ifndef COMPILE_SIMULATOR
    PtrT_TransactionCheckResult checkResult = NULL;
    do {
        if (urResult->error_code != 0) {
            HandleURResultViaUSBFunc(urResult->error_message, strlen(urResult->error_message), g_requestID, PRS_PARSING_ERROR);
            free_ur_parse_result(urResult);
            break;
        }

        UrViewType_t urViewType = {
            .viewType = urResult->t,
            .urType = urResult->ur_type
        };

        if (urResult->ur_type == QRHardwareCall) {
            HandleHardwareCall(urResult);
            break;
        }
        if (!CheckURAcceptable()) {
            free_ur_parse_result(urResult);
            break;
        }
        if (!HandleNormalCall()) {
            free_ur_parse_result(urResult);
            break;
        }

        if (!CheckViewTypeIsAllow(urViewType.viewType)) {
            const char *data = "this view type is not supported";
            HandleURResultViaUSBFunc(data, strlen(data), g_requestID, RSP_FAILURE_CODE);
            free_ur_parse_result(urResult);
            break;
        }

        HandleDefaultViewType(urResult, NULL, urViewType, false);
        checkResult = CheckUrResult(urViewType.viewType, true);
        HandleCheckResult(checkResult, urViewType);
    } while (0);

    if (checkResult) {
        free_TransactionCheckResult(checkResult);
    }
#endif
}
