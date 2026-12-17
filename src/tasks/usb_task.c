#include "usb_task.h"
#include "stdio.h"
#include "stdint.h"
#include "string.h"
#include "cmsis_os.h"
#include "drv_usb.h"
#include "user_memory.h"
#include "user_msg.h"
#include "err_code.h"
#include "log.h"
#include "user_utils.h"
#include "screen_manager.h"
#include "gui_views.h"
#include "gui_api.h"
#include "drv_aw32001.h"
#include "device_setting.h"
#include "gui_setup_widgets.h"
#include "usbd_cdc_core.h"
#include "low_power.h"
#include "account_manager.h"
#ifndef BTC_ONLY
#include "general/eapdu_services/service_resolve_ur.h"
#endif

static void UsbTask(void *argument);
void ClearUSBRequestId(void);

static osThreadId_t g_usbTaskHandle;
static volatile bool g_usbState = false;

void CreateUsbTask(void)
{
    const osThreadAttr_t usbTaskAttributes = {
        .name = "UsbTask",
        .stack_size = 1024 * 16,
        .priority = (osPriority_t) osPriorityNormal,
    };
    g_usbTaskHandle = osThreadNew(UsbTask, NULL, &usbTaskAttributes);
    printf("g_usbTaskHandle=%d\r\n", (int)(uintptr_t)g_usbTaskHandle);
}

void SetUsbState(bool enable)
{
    PubValueMsg(USB_MSG_SET_STATE, enable);
}

void CloseUsb()
{
    PubValueMsg(USB_MSG_DEINIT, 0);
}

void OpenUsb()
{
    PubValueMsg(USB_MSG_INIT, 0);
#ifndef BTC_ONLY
    ClearUSBRequestId();
#endif
}

/// Returns true on the USB task. That task services the USB interrupt that frees CDC queue slots,
/// so it can't wait for the queue to drain.
bool IsUsbTask(void)
{
    return osThreadGetId() == g_usbTaskHandle;
}

bool GetUsbState(void)
{
    return g_usbState;
}

static void UsbTask(void *argument)
{
    Message_t rcvMsg;
    osStatus_t ret;

    while (1) {
        ret = osMessageQueueGet(g_usbQueue, &rcvMsg, NULL, 10000);
        if (ret == osOK) {
            switch (rcvMsg.id) {
            case USB_MSG_ISR_HANDLER: {
                USBD_OTG_ISR_Handler((USB_OTG_CORE_HANDLE *)rcvMsg.value);
                NVIC_ClearPendingIRQ(USB_IRQn);
                NVIC_EnableIRQ(USB_IRQn);
                USBD_cdc_TxPump();
            }
            break;
            case USB_MSG_SET_STATE: {
                GuiApiEmitSignal(SIG_INIT_USB_STATE_CHANGE, NULL, 0);
            }
            break;
            case USB_MSG_INIT: {
                g_usbState = true;
                ClearLockScreenTime();
                UsbInit();
                SetUsbState(true);
            }
            break;
            case USB_MSG_DEINIT: {
                g_usbState = false;
                UsbDeInit();
                SetUsbState(false);
            }
            break;
#ifndef BTC_ONLY
            case USB_MSG_HANDLE_UR_RESULT: {
                if ((rcvMsg.buffer != NULL) && (rcvMsg.length >= sizeof(USBURResultMsg_t))) {
                    USBURResultMsg_t *msg = (USBURResultMsg_t *)rcvMsg.buffer;
                    uint32_t payloadLen = rcvMsg.length - sizeof(USBURResultMsg_t);
                    uint32_t dataLen = msg->dataLen;

                    if (payloadLen == 0) {
                        break;
                    }
                    msg->data[payloadLen - 1] = '\0';
                    if (dataLen >= payloadLen) {
                        dataLen = payloadLen - 1;
                    }

                    HandleURResultViaUSBFunc(msg->data, dataLen, msg->requestID, msg->status);
                }
            }
            break;
#endif
            default:
                break;
            }
            if (rcvMsg.buffer != NULL) {
                SRAM_FREE(rcvMsg.buffer);
            }
        }
    }
}

/// @brief
/// @param argc Test arg count.
/// @param argv Test arg values.
void UsbTest(int argc, char *argv[])
{
    if (strcmp(argv[0], "open") == 0) {
        printf("open usb\n");
        OpenUsb();
    } else if (strcmp(argv[0], "close") == 0) {
        printf("close usb\n");
        CloseUsb();
    }
}
