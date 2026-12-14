#ifndef EAPDU_PROTOCOL_PARSER_H
#define EAPDU_PROTOCOL_PARSER_H

#include "protocol_parse.h"
#include "cJSON.h"
#include "librust_c.h"
// #include "gui_framework.h"
// #include "gui_views.h"

#define EAPDU_PROTOCOL_HEADER             0x00
#define EAPDU_PROTOCOL_PARSER_NAME        "eapdu_protocol_parser"

enum { OFFSET_CLA = 0, OFFSET_INS = 1, OFFSET_P1 = 3, OFFSET_P2 = 5, OFFSET_LC = 7, OFFSET_CDATA = 9 };
#define MAX_EAPDU_PACKET_SIZE 64
#define MAX_EAPDU_DATA_SIZE (MAX_EAPDU_PACKET_SIZE - OFFSET_CDATA)
#define EAPDU_RESULT_ERROR_MESSAGE_MAX_LEN 128

typedef enum {
    CMD_ECHO_TEST = 0x00000001,    // Command to test echo
    CMD_RESOLVE_UR,                // Command to resolve UR
    CMD_CHECK_LOCK_STATUS,         // Command to check lock status
    CMD_EXPORT_ADDRESS,            // Command to export address
    CMD_GET_DEVICE_INFO,           // Command to get device info
    CMD_GET_DEVICE_USB_PUBKEY,     // Command to get device public key
    CMD_MAX_VALUE = 0xFFFFFFFF,    // The maximum value for command
} CommandType;

typedef enum {
    RSP_SUCCESS_CODE = 0x00000000, // Response success code
    RSP_FAILURE_CODE,              // Response failure code
    PRS_INVALID_TOTAL_PACKETS,
    PRS_INVALID_INDEX,
    // Resolve UR response status
    PRS_PARSING_REJECTED,
    PRS_PARSING_ERROR,
    PRS_PARSING_DISALLOWED,
    PRS_PARSING_UNMATCHED,
    PRS_PARSING_MISMATCHED_WALLET,
    PRS_PARSING_VERIFY_PASSWORD_ERROR,
    PRS_EXPORT_ADDRESS_UNSUPPORTED_CHAIN,
    PRS_EXPORT_ADDRESS_INVALID_PARAMS,
    PRS_EXPORT_ADDRESS_ERROR,
    PRS_EXPORT_ADDRESS_DISALLOWED,
    PRS_EXPORT_ADDRESS_REJECTED,
    PRS_EXPORT_ADDRESS_BUSY,
    PRS_EXPORT_HARDWARE_CALL_SUCCESS,
    // 0xA0000001 and beyond are client error codes
    RSP_MAX_VALUE = 0xFFFFFFFF,
} StatusEnum;

typedef struct {
    uint8_t cla;
    CommandType ins;
    uint16_t p1;
    uint16_t p2;
    uint16_t lc;
    uint8_t *data;
    uint32_t dataLen;
} EAPDUFrame_t;

typedef struct {
    uint8_t cla;
    uint8_t *data;
    uint32_t dataLen;
    uint16_t requestID; // lc
    CommandType commandType; // ins
} EAPDURequestPayload_t;

typedef struct {
    uint8_t cla;
    uint8_t *data;
    uint32_t dataLen;
    StatusEnum status;
    uint16_t requestID; // lc
    CommandType commandType; // ins
} EAPDUResponsePayload_t;

typedef struct {
    CommandType command;
    uint32_t error_code;
    char error_message[EAPDU_RESULT_ERROR_MESSAGE_MAX_LEN];
} EAPDUResultPage_t;

// How often a reply sends its next frame.
#define EAPDU_FRAME_INTERVAL_MS 10U

typedef enum {
    EAPDU_SEND_PROGRESS = 0, // Queued at least one frame.
    EAPDU_SEND_STALLED,      // Queued nothing this step. The queue is full or still draining.
    EAPDU_SEND_DONE,         // The host read every frame.
    EAPDU_SEND_FAILED,
} EApduSendState_t;

/// A response being sent a step at a time. The caller keeps `payload.data` alive until the send
/// ends.
typedef struct {
    EAPDUResponsePayload_t payload;
    uint16_t totalPackets;
    uint16_t packetIndex;
    uint32_t offset;
    uint32_t resetCount;
    uint32_t stallMs;
    uint32_t lastStallTick;
    bool stalled;
    bool canWait;
} EApduSender_t;

const struct ProtocolParser* NewEApduProtocolParser();
/// Prepares `sender` to send `payload`. Returns false if there is nothing to send it with.
bool EApduSenderInit(EApduSender_t *sender, const EAPDUResponsePayload_t *payload);
/// Queues up to `maxFrames` more frames without waiting, as many as the CDC queue takes. Once all
/// are queued, it reports done when the host has read the whole queue. It fails if USB goes down,
/// a USB reset empties the queue, or the host has been behind (queue full, or not yet read after
/// the last frame) for `EAPDU_SEND_RETRY_TIMEOUT_MS` in total across the reply. On the USB task,
/// which frees queue slots, it fails on a full queue and doesn't wait for the host to read.
EApduSendState_t EApduSenderStep(EApduSender_t *sender, uint32_t maxFrames);
bool SendEApduResponse(EAPDUResponsePayload_t *payload);
void GotoResultPage(EAPDUResultPage_t *resultPageParams);
void SendEApduResponseError(uint8_t cla, CommandType ins, uint16_t requestID, StatusEnum status, char *error);

#endif
