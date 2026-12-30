#include "fingerprint_task.h"
#include "fingerprint_process.h"
#include "cmsis_os.h"
#include "general_msg.h"
#include "user_msg.h"
#include "mhscpu.h"
#include "user_memory.h"
#include "keystore.h"
#include "event_groups.h"
#include "timers.h"

extern EventGroupHandle_t g_fpEventGroup;
static void FingerprintTask(void *pvParameter);
osThreadId_t g_fingerprintTaskId;
osTimerId_t g_fingerInitTimer = NULL;
osTimerId_t g_fpTimeoutTimer = NULL;
void FpTimeoutHandle(void *argument);
void FpResponseHandleStop(void);
bool GuiNeedFpRecognize(void);

void CreateFingerprintTask(void)
{
    const osThreadAttr_t fingerprintTaskAttributes = {
        .name = "FingerprintTask",
        .priority = osPriorityHigh,
        .stack_size = 1024 * 10,
    };
    g_fingerprintTaskId = osThreadNew(FingerprintTask, NULL, &fingerprintTaskAttributes);
}

void FingerPrintGroupSetBit(uint32_t uxBitsToSet)
{
    xEventGroupSetBits(g_fpEventGroup, uxBitsToSet);
}

void FpGetAesStateHandle(void *argument)
{
    SearchFpFwVersion();
}

void FpRecognizeHandle(void *argument)
{
    if (GuiNeedFpRecognize()) {
        FpRecognize(RECOGNIZE_UNLOCK);
    }
}

static void FingerprintTask(void *pvParameter)
{
    char frame[RCV_MSG_MAX_LEN];
    osTimerId_t fpFpRecognizeTimer = NULL;

    FingerprintRestart();
    osDelay(1000);
    g_fpTimeoutTimer = osTimerNew(FpTimeoutHandle, osTimerPeriodic, NULL, NULL);
    osTimerId_t getAesKeyTimer = osTimerNew(FpGetAesStateHandle, osTimerOnce, NULL, NULL);
    osTimerStart(getAesKeyTimer, 100);
    while (1) {
        EventBits_t bit = xEventGroupWaitBits(g_fpEventGroup, FINGER_PRINT_ALL_EVENT, pdTRUE, pdFALSE, FpSleepWaitTicks());
        if (bit & FINGER_PRINT_EVENT_RESTART) {
            FpResetSleepHandshake();
            FpResponseHandleStop();
            FingerprintRestart();
            if (fpFpRecognizeTimer == NULL) {
                fpFpRecognizeTimer = osTimerNew(FpRecognizeHandle, osTimerOnce, NULL, NULL);
            }
            osTimerStart(fpFpRecognizeTimer, 150);
            continue;
        }
        if (bit & FINGER_PRINT_EVENT_UART_RECV) {
            uint16_t len;
            while ((len = FpTakeReceivedFrame(frame)) != 0) {
                FingerprintRcvMsgHandle(frame, len);
            }
        }
        if (bit & FINGER_PRINT_EVENT_LOW_POWER) {
            FpStartSleepHandshake();
        }
    }
}
