#include "anti_tamper.h"
#include "drv_tamper.h"
#include "stdio.h"
#include "mhscpu.h"
#include "drv_uart.h"
#include "drv_ds28s60.h"
#include "user_delay.h"
#include "drv_sys.h"
#include "user_msg.h"
#include "low_power.h"
#include "drv_atecc608b.h"
#include "atca_status.h"
#include "log_print.h"
#include "user_utils.h"
#include "drv_battery.h"
#include "background_task.h"
#include "drv_sensor.h"
#include "drv_bpk.h"
#include "drv_otp.h"
#include "se_manager.h"

#define TAMPER_MARK                 0x5A
// #define TAMPER_OTP_FLAG

#ifndef UNVERIFIED_HARDWARE
static bool TamperEraseInfo(void);
#endif

#ifdef UNVERIFIED_HARDWARE
static bool g_tamperReading = true;

/// @brief What the tamper inputs read at startup, on a build that does not act
///        on them. See `TamperStartup`.
bool ForgeBoxTamperReading(void)
{
    return g_tamperReading;
}
#endif

/// @brief Called when startup.
void TamperStartup(void)
{
    if (ReadTamperInput() && SensorTamperStatus()) {
        printf("tamper ok\r\n");
    } else {
#ifdef UNVERIFIED_HARDWARE
        // Everything below erases both secure elements and writes a permanent
        // tamper mark, after which the device reports itself destroyed forever.
        // That is the correct response to a real tamper — it is the point of
        // shipping a tamper mesh — and it is wanted here too. What is missing is
        // evidence that a false reading is not routine on this board: the
        // sensors and their GPIOs may differ, and this runs at main.c:66, before
        // the screen exists to say what happened.
        //
        // Settle it by confirming ReadTamperInput and SensorTamperStatus read
        // true across power cycles, lid states and temperature on real
        // hardware, then build with `verified-hardware` to restore it. Until
        // then, record what was read; the diagnostic reports it later.
        g_tamperReading = false;
        printf("tamper reads as detected; not acted on\r\n");
#else
        printf("tamper detected!!!\r\n");
        SYSCTRL_PLLConfig(SYSCTRL_PLL_108MHz);
#ifdef BUILD_PRODUCTION
#endif
        DisableAllHardware();
        SetGpioLow(GPIOE, GPIO_Pin_11);         //reset fp.
        //Set all ext int float
        SetGpioFloat(GPIOA, GPIO_Pin_2);
        SetGpioPullUp(GPIOD, GPIO_Pin_7);
        SetGpioPullUp(GPIOE, GPIO_Pin_14);
        SetGpioFloat(GPIOF, GPIO_Pin_1 | GPIO_Pin_15);
        SetGpioPullUp(GPIOF, GPIO_Pin_14);
        if (!TamperEraseInfo()) {
            printf("startup tamper erase incomplete\r\n");
        }
        if (ClearBpkValue(0) != SUCCESS) {
            printf("tamper BPK clear failed\r\n");
        }
        BatteryOpen();
        if (GetBatteryMilliVolt() < 3400) {
            printf("battery low, do not startup\n");
            DisableAllHardware();
            SetGpioLow(GPIOE, GPIO_Pin_11);         //reset fp.
            //Set all ext int float
            SetGpioFloat(GPIOA, GPIO_Pin_2);
            SetGpioPullUp(GPIOD, GPIO_Pin_7);
            SetGpioPullUp(GPIOE, GPIO_Pin_14);
            SetGpioFloat(GPIOF, GPIO_Pin_1 | GPIO_Pin_15);
            SetGpioPullUp(GPIOF, GPIO_Pin_14);
            while (1) {
                EnterDeepSleep();
            }
        }
#endif
    }
}

/// @brief Tamper ext interrupt handler.
void TamperIntHandler(void)
{
    printf("tamper interrupt\r\n");
    PubValueMsg(BACKGROUND_MSG_TAMPER, 0);
}

/// @brief Tamper handler that processed in background task when the tamper interrupt occurred.
void TamperBackgroundHandler(void)
{
    printf("tamper background handler\r\n");
#ifdef UNVERIFIED_HARDWARE
    // Same reasoning as `TamperStartup`, and more pressing: the interrupt is
    // armed on a pin configured GPIO_Mode_IN_FLOATING with both edges
    // (drv_exti.c:15-25), so on a board that does not drive it, acting is a
    // wipe-and-reboot loop rather than a single mistake.
    g_tamperReading = false;
#else
    if (!TamperEraseInfo()) {
        printf("background tamper erase incomplete\r\n");
    }
    SystemReboot();
#endif
}

/// @brief Check the device whether be tampered.
/// @return True if the device has been tampered.
bool Tampered(void)
{
    static bool tampered = false;
    static bool checked = false;
    if (checked) {
        return tampered;
    }
#ifdef TAMPER_OTP_FLAG
    checked = true;
    tampered = ReadTamperFlag();
    return tampered;
#else
    uint8_t pageData[32] = {0};
    int32_t ret = ATCA_GEN_FAIL;
    for (unsigned attempt = 0; attempt < 3; ++attempt) {
        ret = Atecc608bEncryptRead(SLOT_DEVICE_TAMPER_FLAG, 0, pageData);
        if (ret == ATCA_SUCCESS) {
            break;
        }
    }
    if (ret != ATCA_SUCCESS) {
        printf("tamper marker read failed, ret=%d\r\n", (int)ret);
        return true;
    }
    PrintArray("pageData", pageData, 32);
    for (uint32_t i = 0; i < 32; i++) {
        if (pageData[i] != TAMPER_MARK) {
            printf("pageData[%d]=%d\n", (int)i, pageData[i]);
            tampered = false;
            checked = true;
            return tampered;
        }
    }
#endif
    tampered = true;
    checked = true;
    return tampered;
}

void TamperTest(int argc, char *argv[])
{
    printf("tamper read=%d\r\n", ReadTamperInput());
}

#ifndef UNVERIFIED_HARDWARE
static bool TamperEraseInfo(void)
{
    uint8_t pageData[32];
    bool success = true;
    //In order to ensure that the current of the button cell can make the device erase secrets,
    //the redundant peripherals are turned off.
    DisableAllHardware();
#ifdef TAMPER_OTP_FLAG
    if (WriteTamperFlag() != SUCCESS_CODE) {
        success = false;
        printf("tamper OTP write failed\r\n");
    }
#endif
    Uart0OpenPort();
    Atecc608bInit();
    memset(pageData, TAMPER_MARK, 32);
    if (Atecc608bEncryptWrite(15, 0, pageData) != ATCA_SUCCESS) {
        success = false;
        printf("tamper marker write failed\r\n");
    }
    DS28S60_Init();
    CLEAR_ARRAY(pageData);
    for (uint32_t i = 0; i < PAGE_WALLET1_RSA_PRIMES_HASH + 3; i++) {
        printf("erase index=%d\n", (int)i);
        if (DS28S60_HmacEncryptWrite(pageData, i) != DS28S60_SUCCESS) {
            success = false;
            printf("erase failed at index=%d\r\n", (int)i);
        }
    }
    printf("erase index=88\n");
    if (DS28S60_HmacEncryptWrite(pageData, 88) != DS28S60_SUCCESS) {
        success = false;
        printf("erase failed at index=88\r\n");
    }
    return success;
}
#endif
