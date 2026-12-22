#include "drv_spi.h"
#include "stdio.h"
#include "mhscpu.h"
#include "drv_gd25qxx.h"
#include "err_code.h"

#include "FreeRTOS.h"
#include "task.h"
#include "semphr.h"
#include "user_delay.h"

#define FLASH_POLL_DELAY_US         50U
#define FLASH_WRITE_READY_POLLS     40000U

#define FLASH_CS_PORT               GPIOB
#define FLASH_CS_PIN                GPIO_Pin_3

#define FLASH_WP_PORT               GPIOE
#define FLASH_WP_PIN                GPIO_Pin_1

#define FLASH_HOLD_PORT             GPIOA
#define FLASH_HOLD_PIN              GPIO_Pin_3

#define FLASH_MISO_PORT             GPIOB
#define FLASH_MISO_PIN              GPIO_Pin_5

#define FLASH_MOSI_PORT             GPIOB
#define FLASH_MOSI_PIN              GPIO_Pin_4

#define FLASH_CLK_PORT              GPIOB
#define FLASH_CLK_PIN               GPIO_Pin_2

#define FLASH_CS_HIGH()             GPIO_SetBits(FLASH_CS_PORT, FLASH_CS_PIN)
#define FLASH_CS_LOW()              GPIO_ResetBits(FLASH_CS_PORT, FLASH_CS_PIN)

#define GD25_FLASH_ID               (0xC84018)
#define PY25_FLASH_ID               (0x852018)

static const SPI_Cfg_t FLASH_SPI_CONFIG = {
    .SPIx = SPIM2,
    .SYSCTRL_APB = SYSCTRL_APBPeriph_SPI2,
    .SPI_MISO_PORT = FLASH_MISO_PORT,
    .SPI_MISO_PIN = FLASH_MISO_PIN,
    .SPI_MISO_REMAP = GPIO_Remap_0,
    .SPI_MOSI_PORT = FLASH_MOSI_PORT,
    .SPI_MOSI_PIN = FLASH_MOSI_PIN,
    .SPI_MOSI_REMAP = GPIO_Remap_0,
    .SPI_CLK_PORT = FLASH_CLK_PORT,
    .SPI_CLK_PIN = FLASH_CLK_PIN,
    .SPI_CLK_REMAP = GPIO_Remap_0,
    .dummyByte = Dummy_Byte
};

static SemaphoreHandle_t g_flashMutex;

static uint8_t Gd25FlashSendByte(uint8_t byte);
static void Gd25FlashSendData(uint32_t length, const uint8_t *sendData, uint8_t *rcvData);
static int32_t Gd25FlashPrepareWrite(uint32_t addr);
static uint32_t Gd25FlashReadStatus(void);
static uint32_t Gd25FlashReadData(uint32_t addr, uint8_t *buffer, uint32_t size);
static int32_t Gd25FlashPageProgram(uint32_t addr, const uint8_t *buffer, uint32_t size);

void Gd25FlashInit(void)
{
    GPIO_InitTypeDef gpioInit = {0};
    SYSCTRL_APBPeriphClockCmd(SYSCTRL_APBPeriph_GPIO, ENABLE);

    SpiInit(&FLASH_SPI_CONFIG);
    gpioInit.GPIO_Mode = GPIO_Mode_Out_PP;
    gpioInit.GPIO_Pin = FLASH_CS_PIN;
    gpioInit.GPIO_Remap = GPIO_Remap_1;
    GPIO_Init(FLASH_CS_PORT, &gpioInit);

    gpioInit.GPIO_Mode = GPIO_Mode_Out_PP;
    gpioInit.GPIO_Pin = FLASH_WP_PIN;
    gpioInit.GPIO_Remap = GPIO_Remap_1;
    GPIO_Init(FLASH_WP_PORT, &gpioInit);
    GPIO_SetBits(FLASH_WP_PORT, FLASH_WP_PIN);

    gpioInit.GPIO_Mode = GPIO_Mode_Out_PP;
    gpioInit.GPIO_Pin = FLASH_HOLD_PIN;
    gpioInit.GPIO_Remap = GPIO_Remap_1;
    GPIO_Init(FLASH_HOLD_PORT, &gpioInit);
    GPIO_SetBits(FLASH_HOLD_PORT, FLASH_HOLD_PIN);

    FLASH_CS_HIGH();
    g_flashMutex = xSemaphoreCreateMutex();
}

void Gd25FlashOpen(void)
{
    GPIO_InitTypeDef gpioInit = {0};

    SpiInit(&FLASH_SPI_CONFIG);
    gpioInit.GPIO_Mode = GPIO_Mode_Out_PP;
    gpioInit.GPIO_Pin = FLASH_CS_PIN;
    gpioInit.GPIO_Remap = GPIO_Remap_1;
    GPIO_Init(FLASH_CS_PORT, &gpioInit);

    gpioInit.GPIO_Mode = GPIO_Mode_Out_PP;
    gpioInit.GPIO_Pin = FLASH_WP_PIN;
    gpioInit.GPIO_Remap = GPIO_Remap_1;
    GPIO_Init(FLASH_WP_PORT, &gpioInit);
    GPIO_SetBits(FLASH_WP_PORT, FLASH_WP_PIN);

    gpioInit.GPIO_Mode = GPIO_Mode_Out_PP;
    gpioInit.GPIO_Pin = FLASH_HOLD_PIN;
    gpioInit.GPIO_Remap = GPIO_Remap_1;
    GPIO_Init(FLASH_HOLD_PORT, &gpioInit);
    GPIO_SetBits(FLASH_HOLD_PORT, FLASH_HOLD_PIN);

    FLASH_CS_HIGH();
}

static bool Gd25FlashLock(const char *op, uint32_t addr)
{
    if (__get_IPSR() == 0 && g_flashMutex != NULL) {
        BaseType_t state = xTaskGetSchedulerState();
        if (state == taskSCHEDULER_NOT_STARTED) {
            return true;
        }
        TickType_t wait = state == taskSCHEDULER_RUNNING && __get_BASEPRI() == 0 &&
                          __get_PRIMASK() == 0 ? portMAX_DELAY : 0;
        if (xSemaphoreTake(g_flashMutex, wait) == pdPASS) {
            return true;
        }
    }
    printf("flash lock failed: op=%s,addr=%#lx\n", op, (unsigned long)addr);
    return false;
}

static bool Gd25FlashUnlock(void)
{
    if (xTaskGetSchedulerState() == taskSCHEDULER_NOT_STARTED || xSemaphoreGive(g_flashMutex) == pdPASS) {
        return true;
    }
    printf("flash unlock failed\n");
    return false;
}

uint32_t Gd25FlashReadID(void)
{
    if (!Gd25FlashLock("read-id", 0)) {
        return 0;
    }
    FLASH_CS_LOW();

    uint8_t id[3] = {0};
    Gd25FlashSendByte(GD25QXX_CMD_READ_IDENTIFICATION);

    Gd25FlashSendData(3, NULL, id);

    FLASH_CS_HIGH();
    return Gd25FlashUnlock() ? ((id[0] << 16) | (id[1] << 8) | id[2]) : 0;
}

static uint32_t Gd25FlashReadStatus(void)
{
    uint8_t status = 0;

    FLASH_CS_LOW();

    Gd25FlashSendByte(GD25QXX_CMD_READ_STATUS);
    status = Gd25FlashSendByte(Dummy_Byte);

    FLASH_CS_HIGH();

    return status;
}

static int32_t Gd25FlashWaitReady(uint32_t addr, uint32_t *readyStatus)
{
    uint32_t status;
    for (uint32_t poll = 0; poll < FLASH_WRITE_READY_POLLS; poll++) {
        status = Gd25FlashReadStatus();
        if (!(status & GD25QXX_FLASH_STATUS_WIP)) {
            if (readyStatus != NULL) {
                *readyStatus = status;
            }
            return SUCCESS_CODE;
        }
        UserDelayUs(FLASH_POLL_DELAY_US);
    }
    printf("flash busy timeout: addr=%#lx,status=%#lx\n", (unsigned long)addr, (unsigned long)status);
    return ERR_GD25_BUSY_TIMEOUT;
}

static int32_t Gd25FlashPrepareWrite(uint32_t addr)
{
    uint32_t status;
    int32_t ret = Gd25FlashWaitReady(addr, NULL);
    if (ret != SUCCESS_CODE) {
        return ret;
    }
    for (unsigned int attempt = 0; attempt < 2; attempt++) {
        FLASH_CS_LOW();
        Gd25FlashSendByte(GD25QXX_CMD_WRITE_ENABLE);
        FLASH_CS_HIGH();
        ret = Gd25FlashWaitReady(addr, &status);
        if (ret != SUCCESS_CODE) {
            return ret;
        }
        if (status & GD25QXX_FLASH_STATUS_WEL) {
            return SUCCESS_CODE;
        }
    }
    printf("flash write enable failed: addr=%#lx,status=%#lx\n", (unsigned long)addr, (unsigned long)status);
    return ERR_GD25_WEL_FAILED;
}

static uint32_t Gd25FlashReadData(uint32_t addr, uint8_t *buffer, uint32_t size)
{
    if (addr >= GD25QXX_FLASH_SIZE || NULL == buffer || size < 1) {
        return ERR_GD25_BAD_PARAM;
    }

    FLASH_CS_LOW();

    Gd25FlashSendByte(GD25QXX_CMD_READ_DATA);
    Gd25FlashSendByte((addr >> 16) & 0xFF);
    Gd25FlashSendByte((addr >> 8) & 0xFF);
    Gd25FlashSendByte(addr & 0xFF);

    Gd25FlashSendData(size, NULL, buffer);

    FLASH_CS_HIGH();

    return size;
}

static int32_t Gd25FlashPageProgram(uint32_t addr, const uint8_t *buffer, uint32_t size)
{
    if (addr >= GD25QXX_FLASH_SIZE || NULL == buffer || size < 1) {
        return ERR_GD25_BAD_PARAM;
    }

    int32_t ret = Gd25FlashPrepareWrite(addr);
    if (ret != SUCCESS_CODE) {
        return ret;
    }

    FLASH_CS_LOW();

    Gd25FlashSendByte(GD25QXX_CMD_PAGE_PROGRAM);
    Gd25FlashSendByte((addr >> 16) & 0xFF);
    Gd25FlashSendByte((addr >> 8) & 0xFF);
    Gd25FlashSendByte(addr & 0xFF);

    Gd25FlashSendData(size, buffer, NULL);

    FLASH_CS_HIGH();

    return Gd25FlashWaitReady(addr, NULL);
}

static int32_t Gd25FlashErase(uint8_t command, uint32_t addr)
{
    if (addr >= GD25QXX_FLASH_SIZE) {
        return ERR_GD25_BAD_PARAM;
    }
    if (!Gd25FlashLock("erase", addr)) {
        return ERR_GD25_LOCK;
    }
    int32_t ret = Gd25FlashPrepareWrite(addr);
    if (ret == SUCCESS_CODE) {
        FLASH_CS_LOW();
        Gd25FlashSendByte(command);
        if (command != GD25QXX_CMD_CHIP_ERASE) {
            Gd25FlashSendByte((addr >> 16) & 0xFF);
            Gd25FlashSendByte((addr >> 8) & 0xFF);
            Gd25FlashSendByte(addr & 0xFF);
        }
        FLASH_CS_HIGH();
        if (command == GD25QXX_CMD_SECTOR_ERASE) {
            ret = Gd25FlashWaitReady(addr, NULL);
        } else {
            while (Gd25FlashReadStatus() & GD25QXX_FLASH_STATUS_WIP);
        }
    }
    return Gd25FlashUnlock() ? ret : ERR_GD25_LOCK;
}

int32_t Gd25FlashSectorErase(uint32_t addr)
{
    return Gd25FlashErase(GD25QXX_CMD_SECTOR_ERASE, addr);
}

int32_t Gd25FlashBlockErase(uint32_t addr)
{
    return Gd25FlashErase(GD25QXX_CMD_BLOCK_ERASE, addr);
}

int32_t Gd25FlashChipErase(void)
{
    return Gd25FlashErase(GD25QXX_CMD_CHIP_ERASE, 0);
}

int32_t Gd25FlashReadBuffer(uint32_t addr, uint8_t *buffer, uint32_t size)
{
    if (size == 0) {
        return 0;
    }
    if (buffer == NULL || addr >= GD25QXX_FLASH_SIZE || size > GD25QXX_FLASH_SIZE - addr) {
        return -ERR_GD25_BAD_PARAM;
    }
    if (!Gd25FlashLock("read", addr)) {
        return -ERR_GD25_LOCK;
    }
    int32_t ret = Gd25FlashWaitReady(addr, NULL);
    uint32_t readBytes = 0;
    if (ret == SUCCESS_CODE) {
        while (readBytes < size) {
            uint32_t len = size - readBytes;
            if (len > GD25QXX_PAGE_SIZE) {
                len = GD25QXX_PAGE_SIZE;
            }
            readBytes += Gd25FlashReadData(addr + readBytes, buffer + readBytes, len);
        }
        ret = (int32_t)readBytes;
    } else {
        ret = -ret;
    }
    return Gd25FlashUnlock() ? ret : -ERR_GD25_LOCK;
}

int32_t Gd25FlashWriteBuffer(uint32_t addr, const uint8_t *buffer, uint32_t size)
{
    if (!Gd25FlashLock("write", addr)) {
        return -ERR_GD25_LOCK;
    }
    int32_t ret = Gd25FlashWriteBufferNoMutex(addr, buffer, size);
    return Gd25FlashUnlock() ? ret : -ERR_GD25_LOCK;
}

int32_t Gd25FlashWriteBufferNoMutex(uint32_t addr, const uint8_t *buffer, uint32_t size)
{
    if (size == 0) {
        return 0;
    }
    if (buffer == NULL || addr >= GD25QXX_FLASH_SIZE || size > GD25QXX_FLASH_SIZE - addr) {
        return -ERR_GD25_BAD_PARAM;
    }

    uint32_t writeCount = 0;
    while (writeCount < size) {
        uint32_t writeBytes = GD25QXX_PAGE_SIZE - (addr + writeCount) % GD25QXX_PAGE_SIZE;
        if (writeBytes > size - writeCount) {
            writeBytes = size - writeCount;
        }
        int32_t ret = Gd25FlashPageProgram(addr + writeCount, buffer + writeCount, writeBytes);
        if (ret != SUCCESS_CODE) {
            return -ret;
        }
        writeCount += writeBytes;
    }
    return writeCount;
}

static uint8_t Gd25FlashSendByte(uint8_t byte)
{
    uint8_t sendData = byte;
    uint8_t recvData = 0;
    SpiSendRecv(&FLASH_SPI_CONFIG, &sendData, &recvData, 1);

    return recvData;
}

static void Gd25FlashSendData(uint32_t length, const uint8_t *sendData, uint8_t *rcvData)
{
    SpiSendRecv(&FLASH_SPI_CONFIG, sendData, rcvData, length);
}
