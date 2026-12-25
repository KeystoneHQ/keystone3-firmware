#include "stdio.h"
#include "stdlib.h"
#include "eapdu_protocol_parser.h"
#include "librust_c.h"
#include "keystore.h"

struct URParseResult *DecodeURRequest(const EAPDURequestPayload_t *payload);
void ProcessURService(struct URParseResult *urResult);
void ProcessURValidationError(EAPDURequestPayload_t *payload, const char *error_message);
void HandleURResultViaUSBFunc(const void *data, uint32_t data_len, uint16_t requestID, StatusEnum status);
void HandleURResultViaUSBAsyncFunc(const void *data, uint32_t data_len, uint16_t requestID, StatusEnum status);

typedef enum {
    UR_RESULT_SEND_RUNNING = 0,
    UR_RESULT_SEND_ENDED,    // The send ended and its result page is open.
    UR_RESULT_SEND_USB_LOST, // USB went down, so the send ended with no result page.
} URResultSendState_t;

/// Starts sending a UR result to the host without blocking, for the UI task, which must keep handling
/// its queue through a send that takes seconds. `StepURResultSend` sends the rest. If the reply
/// can't be built, the send ends at once as a failed one, as a step would end it.
URResultSendState_t StartURResultSend(const void *data, uint32_t data_len, uint16_t requestID, StatusEnum status);
/// Sends more of the result started by `StartURResultSend`, at the pace `SendEApduResponse` uses.
/// When the send ends, it releases the request and, if USB is still up, opens the result page as
/// `HandleURResultViaUSBFunc` would.
URResultSendState_t StepURResultSend(void);
/// Drops a send in progress and releases its request, with no result page.
void CancelURResultSend(void);
uint16_t GetCurrentUSParsingRequestID();
void ClearUSBRequestId(void);

typedef struct {
    uint32_t dataLen;
    uint16_t requestID;
    StatusEnum status;
    uint8_t data[];
} USBURResultMsg_t;
