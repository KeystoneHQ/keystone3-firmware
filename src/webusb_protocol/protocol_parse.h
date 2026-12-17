#ifndef _PROTOCOL_PARSE_H
#define _PROTOCOL_PARSE_H

#include "stdint.h"
#include "stdbool.h"
#include "err_code.h"
#include "protocol_codec.h"

enum {
    SERVICE_ID_DEVICE_INFO              = 1,
    SERVICE_ID_FILE_TRANS,
    SERVICE_ID_NFT_FILE_TRANS,
    SERVICE_ID_MAX
};

#define TYPE_GENERAL_RESULT_ACK             0xFF

typedef uint8_t *(*ProtocolServiceCallbackFunc_t)(FrameHead_t *head, const uint8_t *tlvData, uint32_t *outLen);
// Returns false if the frame wasn't queued for the host.
typedef bool (*ProtocolSendCallbackFunc_t)(const uint8_t *data, uint32_t len);

void ProtocolReceivedData(const uint8_t *data, uint32_t len, ProtocolSendCallbackFunc_t sendFunc);

struct ProtocolParser {
    const char *name;
    void (*parse)(const uint8_t *data, uint32_t len);
    void (*registerSendFunc)(ProtocolSendCallbackFunc_t sendFunc);
    uint32_t (*getRcvCount)(void);
    void (*resetRcvCount)(void);
};

#endif
