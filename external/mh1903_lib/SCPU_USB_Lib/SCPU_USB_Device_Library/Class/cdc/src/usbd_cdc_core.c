/************************ (C) COPYRIGHT Megahuntmicro *************************
 * File Name            : usbd_cdc_core.c
 * Author               : Megahuntmicro
 * Version              : V1.0.0
 * Date                 : 21-October-2014
 * Description          : This file provides the high layer firmware functions
 *****************************************************************************/

/* Includes ------------------------------------------------------------------*/
#include "usbd_cdc_core.h"
#include "usbd_desc.h"
#include "usbd_req.h"
#include "log_print.h"
#include "protocol_parse.h"
#include "assert.h"
#include "FreeRTOS.h"
#include "task.h"
#include "user_msg.h"
#include "drv_usb.h"
#include "data_parser_task.h"

/** @defgroup usbd_cdc
 * @brief usbd core module
 * @{
 */

/** @defgroup usbd_cdc_Private_TypesDefinitions
 * @{
 */
/**
 * @}
 */

/** @defgroup usbd_cdc_Private_Defines
 * @{
 */
/**
 * @}
 */

/** @defgroup usbd_cdc_Private_Macros
 * @{
 */
/**
 * @}
 */

/** @defgroup usbd_cdc_Private_FunctionPrototypes
 * @{
 */

/*********************************************
   CDC Device library callbacks
 *********************************************/
static uint8_t usbd_cdc_Init(void* pdev, uint8_t cfgidx);
static uint8_t usbd_cdc_DeInit(void* pdev, uint8_t cfgidx);
static uint8_t usbd_cdc_Setup(void* pdev, USB_SETUP_REQ* req);
static uint8_t usbd_cdc_EP0_RxReady(void* pdev);
static uint8_t usbd_cdc_DataIn(void* pdev, uint8_t epnum);
static uint8_t usbd_cdc_DataOut(void* pdev, uint8_t epnum);
static uint8_t usbd_cdc_SOF(void* pdev);
static uint8_t usbd_cdc_StallControl(void* pdev);
static uint8_t* usbd_cdc_FindDescriptor(uint8_t descType, uint16_t *len);


static uint8_t* USBD_cdc_GetCfgDesc(uint8_t speed, uint16_t* length);

static bool USBD_cdc_SendBuffer(const uint8_t *data, uint32_t len);
static void USBD_cdc_StartNextPacketSuspended(void);
static void USBD_cdc_ResetTxQueue(uint8_t enabled);

extern CDC_IF_Prop_TypeDef APP_FOPS;

__ALIGN_BEGIN uint8_t usbd_cdc_CfgDesc[USB_CDC_CONFIG_DESC_SIZ] __ALIGN_END;

__ALIGN_BEGIN static __IO uint32_t usbd_cdc_AltSet __ALIGN_END = 0;

__ALIGN_BEGIN uint8_t USB_Rx_Buffer[CDC_DATA_OUT_PACKET_SIZE] __ALIGN_END;

__ALIGN_BEGIN uint8_t CmdBuff[CDC_CMD_PACKET_SIZE] __ALIGN_END;

static CircularBufferStruct SendCircularBuffer;
static CircularBufferStruct ReadCircularBuffer;

//static uint8_t SendByteBuffer[CDC_APP_TX_DATA_SIZE];
//static uint8_t ReadByteBuffer[CDC_APP_RX_DATA_SIZE];

//static volatile uint32_t TxPending = 0;
//static volatile uint32_t RxPending = 0;
//static volatile uint32_t sofCount  = 0;

extern USB_OTG_CORE_HANDLE g_usbDev;

#define CDC_TX_MAX_LENGTH               1024U
#define CDC_PACKET_SIZE                 64U
#define CDC_TX_QUEUE_PACKET_COUNT       48U
#define CDC_LINE_CODING_LEN             7U

typedef struct {
    uint8_t data[CDC_PACKET_SIZE];
    uint32_t len;
} CdcTxPacket_t;

static CdcTxPacket_t g_cdcTxQueue[CDC_TX_QUEUE_PACKET_COUNT];
static uint32_t g_cdcTxHead = 0U;
static uint32_t g_cdcTxTail = 0U;
static uint32_t g_cdcTxCount = 0U;
static volatile uint8_t g_cdcTxBusy = 0U;
static volatile uint8_t g_cdcTxEnabled = 0U;
static volatile uint32_t g_cdcTxResetCount = 0U;

static uint32_t cdcCmd = NO_CMD;
static uint32_t cdcLen = 0;

CDC_Data_TypeDef CDCData = {
    0,                   //
    &SendCircularBuffer, //
    &ReadCircularBuffer  //
};

/* CDC interface class callbacks structure */
USBD_Class_cb_TypeDef USBD_CDC_cb = {
    usbd_cdc_Init,
    usbd_cdc_DeInit,

    usbd_cdc_Setup,
    NULL, /* EP0_TxSent, */
    usbd_cdc_EP0_RxReady,

    usbd_cdc_DataIn,
    usbd_cdc_DataOut,
    usbd_cdc_SOF,

    NULL,
    NULL,
    USBD_cdc_GetCfgDesc,

    USBD_WinUSBOSStrDescriptor,
};

#ifdef USBD_ENABLE_MSC
/* USB CDC device Configuration Descriptor */
__ALIGN_BEGIN uint8_t usbd_cdc_CfgDesc[USB_CDC_CONFIG_DESC_SIZ] __ALIGN_END = {
    /*Configuration Descriptor*/
    0x09,                              /* bLength: Configuration Descriptor size */
    USB_CONFIGURATION_DESCRIPTOR_TYPE, /* bDescriptorType: Configuration */
    LOBYTE(USB_CDC_CONFIG_DESC_SIZ),   /* wTotalLength:no of returned bytes */
    HIBYTE(USB_CDC_CONFIG_DESC_SIZ),   /* */
    0x01,                              /* bNumInterfaces: 2 interface */
    0x01,                              /* bConfigurationValue: Configuration value */
    0x00,                              /* iConfiguration: Index of string descriptor describing the configuration */
    0xC0,                              /* bmAttributes: self powered */
    0x32,                              /* MaxPower 0 mA */

    /*---------------------------------------------------------------------------*/
    /*Data class interface descriptor*/
    0x09,   /* bLength: Endpoint Descriptor size */
    USB_DESC_TYPE_INTERFACE,  /* bDescriptorType: */
    0x01,   /* bInterfaceNumber: Number of Interface, zero based index of this interface */
    0x00,   /* bAlternateSetting: Alternate setting */
    0x02,   /* bNumEndpoints: 2 endpoints used */
    0xFF,   /* bInterfaceClass: vendor */
    0xFF,   /* bInterfaceSubClass: */
    0xFF,   /* bInterfaceProtocol: */
    0x02,   /* iInterface: */

    /*Endpoint OUT Descriptor*/
    0x07,                                       /* bLength: Endpoint Descriptor size */
    USB_DESC_TYPE_ENDPOINT,                     /* bDescriptorType: Endpoint */
    CDC_IN_EP,                                  /* bEndpointAddress */
    0x03,                                       /* bmAttributes: interrupt */
    LOBYTE(64),        /* wMaxPacketSize: */
    HIBYTE(64),
    0x01,                                       /* bInterval: ignore for Bulk transfer */

    /*Endpoint IN Descriptor*/
    0x07,                                       /* bLength: Endpoint Descriptor size */
    USB_DESC_TYPE_ENDPOINT,                     /* bDescriptorType: Endpoint */
    CDC_OUT_EP,                                 /* bEndpointAddress */
    0x03,                                       /* bmAttributes: interrupt */
    LOBYTE(64),        /* wMaxPacketSize: */
    HIBYTE(64),
    0x01,                                       /* bInterval: ignore for Bulk transfer */
};
#else
#define WINUSB_CONFIG_DESC_SIZE 32
#define CDC_DATA_HS_MAX_PACKET_SIZE                 64U  /* Endpoint IN & OUT Packet size */
static __ALIGN_BEGIN uint8_t USBD_CDC_CfgHSDesc[WINUSB_CONFIG_DESC_SIZE] __ALIGN_END = {
    /*Configuration Descriptor*/
    0x09,   /* bLength: Configuration Descriptor size */
    USB_DESC_TYPE_CONFIGURATION,      /* bDescriptorType: Configuration */
    WINUSB_CONFIG_DESC_SIZE,                /* wTotalLength:no of returned bytes */
    0x00,
    0x01,   /* bNumInterfaces: 1 interface for WINUSB */
    0x01,   /* bConfigurationValue: Configuration value */
    USBD_IDX_CONFIG_STR,   /* iConfiguration: Index of string descriptor describing the configuration */
    0xC0,   /* bmAttributes: self powered */
    0x32,   /* MaxPower 50*2 mA */

    /*---------------------------------------------------------------------------*/
    /*Data class interface descriptor*/
    0x09,   /* bLength: Endpoint Descriptor size */
    USB_DESC_TYPE_INTERFACE,  /* bDescriptorType: */
    0x00,   /* bInterfaceNumber: Number of Interface, zero based index of this interface */
    0x00,   /* bAlternateSetting: Alternate setting */
    0x02,   /* bNumEndpoints: Two endpoints used */
    0xFF,   /* bInterfaceClass: vendor */
//  0x00,   /* bInterfaceClass: vendor */
    0x00,   /* bInterfaceSubClass: */
    0x00,   /* bInterfaceProtocol: */
    0x00,   /* iInterface: */

    /*Endpoint OUT Descriptor*/
    0x07,   /* bLength: Endpoint Descriptor size */
    USB_DESC_TYPE_ENDPOINT,      /* bDescriptorType: Endpoint */
    CDC_OUT_EP,                        /* bEndpointAddress */
    0x02,                              /* bmAttributes: Bulk */
    LOBYTE(CDC_DATA_HS_MAX_PACKET_SIZE),  /* wMaxPacketSize: */
    HIBYTE(CDC_DATA_HS_MAX_PACKET_SIZE),
    0x00,                              /* bInterval: ignore for Bulk transfer */

    /*Endpoint IN Descriptor*/
    0x07,   /* bLength: Endpoint Descriptor size */
    USB_DESC_TYPE_ENDPOINT,      /* bDescriptorType: Endpoint */
    CDC_IN_EP,                         /* bEndpointAddress */
    0x02,                              /* bmAttributes: Bulk */
    LOBYTE(CDC_DATA_HS_MAX_PACKET_SIZE),  /* wMaxPacketSize: */
    HIBYTE(CDC_DATA_HS_MAX_PACKET_SIZE),
    0x00                               /* bInterval: ignore for Bulk transfer */
};

#endif


/** @defgroup usbd_cdc_Private_Functions
 * @{
 */

/**
 * @brief  usbd_cdc_Init
 *         Initilaize the CDC interface
 * @param  pdev: device instance
 * @param  cfgidx: Configuration index
 * @retval status
 */
static uint8_t usbd_cdc_Init(void* pdev, uint8_t cfgidx)
{
    USBD_cdc_ResetTxQueue(0U);
    //CircularBufferConstractor(&SendCircularBuffer, 0);
    //SendCircularBuffer.Init(&SendCircularBuffer, SendByteBuffer, sizeof(SendByteBuffer));
    //CircularBufferConstractor(&ReadCircularBuffer, 0);
    //ReadCircularBuffer.Init(&ReadCircularBuffer, ReadByteBuffer, sizeof(ReadByteBuffer));
    //
    //RxPending = 0;
    //TxPending = 0;
    //sofCount  = 0;

    /* Open EP IN */
    DCD_EP_Open(pdev, CDC_IN_EP, CDC_DATA_IN_PACKET_SIZE, USB_OTG_EP_INT);

    /* Open EP OUT */
    DCD_EP_Open(pdev, CDC_OUT_EP, CDC_DATA_OUT_PACKET_SIZE, USB_OTG_EP_INT);

    //DCD_EP_Open(pdev, 0x81, 8, USB_OTG_EP_INT);

    /* Initialize the Interface physical components */
    APP_FOPS.pIf_Init();

    /* Prepare Out endpoint to receive next packet */
    DCD_EP_PrepareRx(pdev, CDC_OUT_EP, (uint8_t*)(USB_Rx_Buffer), CDC_DATA_OUT_PACKET_SIZE);
    USBD_cdc_ResetTxQueue(1U);
    printf("cdc init\r\n");
    return USBD_OK;
}

/**
 * @brief  usbd_cdc_Init
 *         DeInitialize the CDC layer
 * @param  pdev: device instance
 * @param  cfgidx: Configuration index
 * @retval status
 */
static uint8_t usbd_cdc_DeInit(void* pdev, uint8_t cfgidx)
{
    USBD_cdc_ResetTxQueue(0U);
    /* Open EP IN */
    DCD_EP_Close(pdev, CDC_IN_EP);

    /* Open EP OUT */
    DCD_EP_Close(pdev, CDC_OUT_EP);

    /* Restore default state of the Interface physical components */
    APP_FOPS.pIf_DeInit();

    return USBD_OK;
}

/**
 * @brief  usbd_cdc_Setup
 *         Handle the CDC specific requests
 * @param  pdev: instance
 * @param  req: usb requests
 * @retval status
 */
static uint8_t usbd_cdc_Setup(void* pdev, USB_SETUP_REQ* req)
{
    uint16_t len  = USB_CDC_DESC_SIZ;
    uint8_t* pbuf = usbd_cdc_CfgDesc + 9;

    switch (req->bmRequest & USB_REQ_TYPE_MASK) {
    /* CDC Class Requests -------------------------------*/
    case USB_REQ_TYPE_CLASS:
        switch (req->bRequest) {
        case GET_LINE_CODING:
            if (((req->bmRequest & 0x80U) == 0U) || (req->wLength != CDC_LINE_CODING_LEN)) {
                return usbd_cdc_StallControl(pdev);
            }
            APP_FOPS.pIf_Ctrl(GET_LINE_CODING, CmdBuff, CDC_LINE_CODING_LEN);
            USBD_CtlSendData(pdev, CmdBuff, CDC_LINE_CODING_LEN);
            break;

        case SET_LINE_CODING:
            if (((req->bmRequest & 0x80U) != 0U) || (req->wLength != CDC_LINE_CODING_LEN)) {
                return usbd_cdc_StallControl(pdev);
            }
            cdcCmd = SET_LINE_CODING;
            cdcLen = CDC_LINE_CODING_LEN;
            USBD_CtlPrepareRx(pdev, CmdBuff, CDC_LINE_CODING_LEN);
            break;

        case SET_CONTROL_LINE_STATE:
        case SEND_BREAK:
            if (((req->bmRequest & 0x80U) != 0U) || (req->wLength != 0U)) {
                return usbd_cdc_StallControl(pdev);
            }
            APP_FOPS.pIf_Ctrl(req->bRequest, NULL, 0);
            break;

        default:
            return usbd_cdc_StallControl(pdev);
        }
        return USBD_OK;

    /* Standard Requests -------------------------------*/
    case USB_REQ_TYPE_STANDARD:
        switch (req->bRequest) {
        case USB_REQ_GET_DESCRIPTOR:
            if ((req->wValue >> 8) == CDC_DESCRIPTOR_TYPE) {
                pbuf = usbd_cdc_FindDescriptor(CDC_DESCRIPTOR_TYPE, &len);
                if (pbuf == NULL || len == 0U) {
                    return usbd_cdc_StallControl(pdev);
                }
                len  = MIN(len, req->wLength);
            } else {
                return usbd_cdc_StallControl(pdev);
            }

            USBD_CtlSendData(pdev, pbuf, len);
            break;

        case USB_REQ_GET_INTERFACE:
            USBD_CtlSendData(pdev, (uint8_t*)&usbd_cdc_AltSet, 1);
            break;

        case USB_REQ_SET_INTERFACE:
            if ((uint8_t)(req->wValue) < USBD_ITF_MAX_NUM) {
                usbd_cdc_AltSet = (uint8_t)(req->wValue);
            } else {
                /* Call the error management function (command will be nacked */
                USBD_CtlError(pdev, req);
                return USBD_FAIL;
            }
            break;

        default:
            USBD_CtlError(pdev, req);
            return USBD_FAIL;
        }
        return USBD_OK;

    default:
        USBD_CtlError(pdev, req);
        return USBD_FAIL;
    }
}

/**
 * @brief  usbd_cdc_EP0_RxReady
 *         Data received on control endpoint
 * @param  pdev: device device instance
 * @retval status
 */
static uint8_t usbd_cdc_EP0_RxReady(void* pdev)
{
    USB_OTG_EP* ep = &((USB_OTG_CORE_HANDLE*)pdev)->dev.out_ep[0];
    if (cdcCmd == NO_CMD)
        return USBD_OK;

    if ((((USB_OTG_CORE_HANDLE*)pdev)->dev.device_state != USB_OTG_EP0_DATA_OUT) ||
        (cdcCmd != SET_LINE_CODING) ||
        (cdcLen != CDC_LINE_CODING_LEN) ||
        (ep->xfer_buff != CmdBuff) ||
        (ep->xfer_len != cdcLen) ||
        (ep->xfer_count != cdcLen)) {
        cdcCmd = NO_CMD;
        cdcLen = 0;
        return usbd_cdc_StallControl(pdev);
    }

    APP_FOPS.pIf_Ctrl(cdcCmd, CmdBuff, cdcLen);
    cdcCmd = NO_CMD;
    cdcLen = 0;

    return USBD_OK;
}

static uint8_t usbd_cdc_StallControl(void* pdev)
{
    cdcCmd = NO_CMD;
    cdcLen = 0;
    DCD_EP_Stall(pdev, 0x80);
    DCD_EP_Stall(pdev, 0x00);
    USB_OTG_EP0_OutStart(pdev);
    return USBD_FAIL;
}

/**
 * @brief  usbd_audio_DataIn
 *         Data sent on non-control IN endpoint
 * @param  pdev: device instance
 * @param  epnum: endpoint number
 * @retval status
 */
static uint8_t usbd_cdc_DataIn(void* pdev, uint8_t epnum)
{
    if (epnum != (CDC_IN_EP & 0x7FU)) {
        return USBD_OK;
    }

    vTaskSuspendAll();
    if ((g_cdcTxBusy != 0U) && (g_cdcTxCount != 0U)) {
        g_cdcTxHead = (g_cdcTxHead + 1U) % CDC_TX_QUEUE_PACKET_COUNT;
        g_cdcTxCount--;
    }
    g_cdcTxBusy = 0U;
    (void)xTaskResumeAll();
    return USBD_OK;
}

/**
 * @brief  usbd_cdc_DataOut
 *         Data received on non-control Out endpoint
 * @param  pdev: device instance
 * @param  epnum: endpoint number
 * @retval status
 */
static uint8_t usbd_cdc_DataOut(void* pdev, uint8_t epnum)
{
    uint8_t ep_idx = epnum & 0x7F;
    if (ep_idx >= USB_OTG_MAX_EP_COUNT) {
        return USBD_FAIL;
    }
    USB_OTG_EP* ep = &((USB_OTG_CORE_HANDLE*)pdev)->dev.out_ep[ep_idx];
    uint16_t rxCount  = ep->xfer_count;
    // PrintArray("WEBUSB rx", USB_Rx_Buffer, rxCount);
    if (rxCount != 0U) {
        if (!CanPushDataToField(rxCount)) {
            printf("WEBUSB RX drop: parser buffer full len=%u\n", rxCount);
            DCD_EP_PrepareRx(pdev, CDC_OUT_EP, (uint8_t*)(USB_Rx_Buffer), CDC_DATA_OUT_PACKET_SIZE);
            return USBD_OK;
        }

        if (PushDataToField(USB_Rx_Buffer, rxCount) != rxCount) {
            printf("WEBUSB RX drop: push mismatch len=%u\n", rxCount);
            ResetDataField();
            DCD_EP_PrepareRx(pdev, CDC_OUT_EP, (uint8_t*)(USB_Rx_Buffer), CDC_DATA_OUT_PACKET_SIZE);
            return USBD_OK;
        }

        if (PubValueMsg(SPRING_MSG_GET, rxCount) != MSG_SUCCESS) {
            printf("WEBUSB RX drop: queue full len=%u\n", rxCount);
            ResetDataField();
        }
    }
    DCD_EP_PrepareRx(pdev, CDC_OUT_EP, (uint8_t*)(USB_Rx_Buffer), CDC_DATA_OUT_PACKET_SIZE);
    return USBD_OK;
}

static uint8_t* usbd_cdc_FindDescriptor(uint8_t descType, uint16_t *len)
{
    uint8_t *desc = NULL;
    uint16_t totalLen = 0;
    uint16_t idx = 0;

    if (len == NULL) {
        return NULL;
    }
    *len = 0;

#ifdef USBD_ENABLE_MSC
    desc = usbd_cdc_CfgDesc;
    totalLen = sizeof(usbd_cdc_CfgDesc);
#else
    desc = USBD_CDC_CfgHSDesc;
    totalLen = sizeof(USBD_CDC_CfgHSDesc);
#endif

    while ((idx + 1U) < totalLen) {
        uint8_t blen = desc[idx];
        if ((blen < 2U) || ((uint16_t)(idx + blen) > totalLen)) {
            break;
        }
        if (desc[idx + 1U] == descType) {
            *len = blen;
            return &desc[idx];
        }
        idx = (uint16_t)(idx + blen);
    }

    return NULL;
}

static uint8_t usbd_cdc_SOF(void* pdev)
{
    return USBD_OK;
}

/**
 * @brief  Handle_USBAsynchXfer
 *         Send data to USB
 * @param  pdev: instance
 * @retval None
 */
//static void Handle_USBAsynchXfer(void* pdev)
//{
//if (TxPending || SendCircularBuffer.PopSize || !SendCircularBuffer.StartPop(&SendCircularBuffer, SendCircularBuffer.Length, true, true))
//    return;
//
//TxPending = 1;
//DCD_EP_Tx(pdev, CDC_IN_EP, SendCircularBuffer.Buffer + SendCircularBuffer.PopOffset, SendCircularBuffer.PopSize);
//}

/**
 * @brief  USBD_cdc_GetCfgDesc
 *         Return configuration descriptor
 * @param  speed : current device speed
 * @param  length : pointer data length
 * @retval pointer to descriptor buffer
 */
static uint8_t* USBD_cdc_GetCfgDesc(uint8_t speed, uint16_t* length)
{
#ifdef USBD_ENABLE_MSC
    *length = sizeof(usbd_cdc_CfgDesc);
    return usbd_cdc_CfgDesc;
#else
    *length = sizeof(USBD_CDC_CfgHSDesc);
    return USBD_CDC_CfgHSDesc;
#endif
}

/// Queues `data` for the host. Returns false if nothing was queued: USB is down, TX is off, or the
/// queue lacks room for all of it.
bool USBD_cdc_SendBuffer_Cb(const uint8_t *data, uint32_t len)
{
    return USBD_cdc_SendBuffer(data, len);
}

static void USBD_cdc_ResetTxQueue(uint8_t enabled)
{
    vTaskSuspendAll();
    g_cdcTxHead = 0U;
    g_cdcTxTail = 0U;
    g_cdcTxCount = 0U;
    g_cdcTxBusy = 0U;
    g_cdcTxEnabled = enabled;
    g_cdcTxResetCount++;
    (void)xTaskResumeAll();
}

/// Counts how often the TX queue was emptied without sending, by a USB reset or reconfiguration
/// or a failed transfer start. A sender that sees the count change lost the frames it had queued.
uint32_t USBD_cdc_TxResetCount(void)
{
    return g_cdcTxResetCount;
}

/// Returns how many queued packets the host hasn't read yet, counting the one in flight.
uint32_t USBD_cdc_TxQueuedCount(void)
{
    return g_cdcTxCount;
}

static void USBD_cdc_StartNextPacketSuspended(void)
{
    CdcTxPacket_t *packet;
    uint32_t packetLen;

    if ((g_cdcTxEnabled == 0U) || (g_cdcTxBusy != 0U) ||
            (g_cdcTxCount == 0U)) {
        return;
    }

    packet = &g_cdcTxQueue[g_cdcTxHead];
    packetLen = packet->len;
    g_cdcTxBusy = 1U;

    if (DCD_EP_Tx(&g_usbDev, CDC_IN_EP, packet->data, packetLen) != 0U) {
        g_cdcTxHead = 0U;
        g_cdcTxTail = 0U;
        g_cdcTxCount = 0U;
        g_cdcTxBusy = 0U;
        g_cdcTxEnabled = 0U;
        g_cdcTxResetCount++;
        printf("WEBUSB TX start failed len=%u\n", (unsigned int)packetLen);
    }
}

void USBD_cdc_TxPump(void)
{
    vTaskSuspendAll();
    USBD_cdc_StartNextPacketSuspended();
    (void)xTaskResumeAll();
}

/// Queues `data` as whole packets, or nothing at all. See `USBD_cdc_SendBuffer_Cb`.
static bool USBD_cdc_SendBuffer(const uint8_t *data, uint32_t len)
{
    uint32_t packetCount;
    uint32_t packetIndex;
    uint32_t queueIndex;
    uint32_t offset = 0U;
    uint32_t availablePackets;
    uint8_t queued = 0U;

    ASSERT(len <= CDC_TX_MAX_LENGTH);
    if ((data == NULL) || (len == 0U) || !UsbInitState()) {
        return false;
    }

    packetCount = (len + CDC_PACKET_SIZE - 1U) / CDC_PACKET_SIZE;
    vTaskSuspendAll();
    availablePackets = CDC_TX_QUEUE_PACKET_COUNT - g_cdcTxCount;
    queueIndex = g_cdcTxTail;

    if ((g_cdcTxEnabled == 0U) || !UsbInitState() ||
            (packetCount > availablePackets)) {
        (void)xTaskResumeAll();
        return false;
    }

    for (packetIndex = 0U; packetIndex < packetCount; packetIndex++) {
        CdcTxPacket_t *packet = &g_cdcTxQueue[queueIndex];
        uint32_t packetLen = len - offset;

        if (packetLen > CDC_PACKET_SIZE) {
            packetLen = CDC_PACKET_SIZE;
        }
        memcpy(packet->data, data + offset, packetLen);
        packet->len = packetLen;
        offset += packetLen;
        queueIndex = (queueIndex + 1U) % CDC_TX_QUEUE_PACKET_COUNT;
    }

    if (g_cdcTxEnabled != 0U) {
        g_cdcTxTail = queueIndex;
        g_cdcTxCount += packetCount;
        queued = 1U;
    }
    (void)xTaskResumeAll();

    if (queued != 0U) {
        USBD_cdc_TxPump();
    }
    return queued != 0U;
}
