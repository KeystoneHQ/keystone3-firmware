#include "drv_sdio.h"
#include "drv_sdcard.h"
#include "drv_rtc.h"
#include "assert.h"
#include "mhscpu_sdio.h"

#define SDIO_TIMEOUT_SECONDS 3U
#define SDIO_COMMAND_ERRORS (SDIO_IT_CRE | SDIO_IT_HLE)
#define SDIO_TRANSFER_ERRORS (SDIO_COMMAND_ERRORS | SDIO_IT_DTE | SDIO_IT_FRUN | SDIO_IT_HTO)

static void SDIODMAConfig(DMA_TypeDef* dmaChannel, bool isWrite, uint32_t* buffer, uint32_t size)
{
    SDIO_DMACmd(ENABLE);
    DMA_Cmd(ENABLE);

    DMA_InitTypeDef DMA_InitStruct;

    DMA_InitStruct.DMA_DIR = isWrite ? DMA_DIR_Memory_To_Peripheral : DMA_DIR_Peripheral_To_Memory;

    DMA_InitStruct.DMA_Peripheral          = (uint32_t)SDIO;
    DMA_InitStruct.DMA_PeripheralBaseAddr  = (uint32_t) & (SDIO->FIFO);
    DMA_InitStruct.DMA_PeripheralInc       = DMA_Inc_Nochange;
    DMA_InitStruct.DMA_PeripheralDataSize  = DMA_DataSize_Word;
    DMA_InitStruct.DMA_PeripheralBurstSize = DMA_BurstSize_8;

    DMA_InitStruct.DMA_MemoryBaseAddr      = (uint32_t)buffer;
    DMA_InitStruct.DMA_MemoryInc           = DMA_Inc_Increment;
    DMA_InitStruct.DMA_MemoryDataSize      = DMA_DataSize_Word;
    DMA_InitStruct.DMA_MemoryBurstSize     = DMA_BurstSize_8;
    DMA_InitStruct.DMA_BlockSize           = size / 4;
    DMA_InitStruct.DMA_PeripheralHandShake = DMA_PeripheralHandShake_Hardware;

    DMA_Init(dmaChannel, &DMA_InitStruct);
    DMA_ChannelCmd(dmaChannel, ENABLE);
}

static bool SDIOWait(volatile const uint32_t *reg, uint32_t mask, uint32_t expected,
                     uint32_t errors, uint32_t start)
{
    for (;;) {
        uint32_t value = *reg;
        if ((SDIO->RINTSTS & errors) || !SdCardInsert()) {
            return false;
        }
        if ((value & mask) == expected) {
            return true;
        }
        if (GetRtcCounter() - start >= SDIO_TIMEOUT_SECONDS) {
            return false;
        }
    }
}

bool SDIOClockConfig(uint32_t clockInKHZ, bool isQuadBus, bool isClockLowPower)
{
    bool isLowSpeed = clockInKHZ <= 400;

    uint32_t sdioClockInput = SYSCTRL->HCLK_1MS_VAL / (isLowSpeed ? 8 : 4);

    SDIO->UHS_REG_EXT = (isLowSpeed << 30) | (2 << 23) | (0 << 16);

    SDIO->CLKDIV = (sdioClockInput / clockInKHZ + isLowSpeed) / 2;
    SDIO->CTYPE  = isQuadBus ? SDIO_BusWide_4b : SDIO_BusWide_1b;
    SDIO->CLKENA = isClockLowPower << 16 | BIT0;

    SDIO->CMD = 0x80200000;
    return SDIOWait(&SDIO->CMD, BIT31, 0, SDIO_IT_HLE, GetRtcCounter());
}

bool SDIOExecuteCommand(uint8_t cmdIndex, uint32_t argument, SDIOResponseTypeEnum responseType, uint32_t* response)
{
    SDIOCommandStruct command = {0};

    command.CmdIndex = cmdIndex;
    command.Response = responseType == SDIOResponseR2 ? 3 : (responseType ? 1 : 0);

    command.StartCmd            = 1;
    command.WaitPrvDataComplete = 1;
    command.ResponseCRCCheck    = responseType != SDIOResponseNone && responseType != SDIOResponseR3;
    command.UseHoldReg          = 1;

    // Start Command
    uint32_t start = GetRtcCounter();
    SDIO->RINTSTS = SDIO_IT_ALL;
    SDIO->CMDARG = argument;
    SDIO->CMD    = command.Parameter;

    // Wait Command Done & Check Command Error
    if (!SDIOWait(&SDIO->RINTSTS, SDIO_IT_CD, SDIO_IT_CD, SDIO_COMMAND_ERRORS, start)) {
        SDIO->RINTSTS = SDIO_IT_ALL;
        return false;
    }
    SDIO->RINTSTS = SDIO_IT_ALL;

    // Get Response
    if (responseType && response) {
        response[0] = SDIO->RESP0;
        if (responseType == SDIOResponseR2) {
            response[1] = SDIO->RESP1;
            response[2] = SDIO->RESP2;
            response[3] = SDIO->RESP3;
        }
    }

    // Wait Busy
    if (responseType == SDIOResponseR1b) {
        return SDIOWait(&SDIO->STATUS, BIT9, 0, SDIO_COMMAND_ERRORS, start);
    }

    return true;
}

bool SDIOTransferBlock(uint8_t cmdIndex, uint32_t argument, bool isWrite, uint8_t* buffer, uint32_t blockLength, uint32_t blockCount)
{
    SDIOCommandStruct command = {0};

    command.CmdIndex = cmdIndex;
    command.Response = SDIOResponseR1;

    command.StartCmd            = 1;
    command.WaitPrvDataComplete = 1;
    command.ResponseCRCCheck    = 1;
    command.UseHoldReg          = 1;

    // Data Transfer Config
    command.DataExpected = 1;
    command.TransferMode = 0;
    command.TransferDir  = isWrite;
    command.SendAutoStop = 0;

    SDIO->BLKSIZ = blockLength;
    SDIO->BYTCNT = blockLength * blockCount;
    SDIO->RINTSTS = SDIO_IT_ALL;
    SDIODMAConfig(CONFIG_SDIO_DMA_CHANNEL, isWrite, (uint32_t*)buffer, blockLength * blockCount);

    // Start Command
    uint32_t start = GetRtcCounter();
    SDIO->CMDARG = argument;
    SDIO->CMD    = command.Parameter;

    uint32_t done = SDIO_IT_CD | SDIO_IT_DTO;
    uint32_t errors = SDIO_TRANSFER_ERRORS | (isWrite ? SDIO_IT_EBE : 0U);
    const char *stage;
    if (!SDIOWait(&SDIO->RINTSTS, done, done, errors, start)) {
        stage = "transfer";
        goto abort_transfer;
    }
    if (isWrite && !SDIOWait(&SDIO->STATUS, BIT9 | BIT10, 0, errors, start)) {
        stage = "write-busy";
        goto abort_transfer;
    }
    while (DMA_IsChannelEnabled(CONFIG_SDIO_DMA_CHANNEL)) {
        if (!SdCardInsert() || GetRtcCounter() - start >= SDIO_TIMEOUT_SECONDS) {
            stage = "dma-wait";
            goto abort_transfer;
        }
    }
    uint32_t finalStatus = SDIO->RINTSTS;
    if ((finalStatus & errors) || DMA_GetRawStatus(CONFIG_SDIO_DMA_CHANNEL, DMA_IT_Error)) {
        stage = "final-status";
        goto abort_transfer;
    }
    if (!isWrite && (finalStatus & SDIO_IT_EBE) && !DMA_GetRawStatus(CONFIG_SDIO_DMA_CHANNEL, DMA_IT_DMATransferComplete)) {
        stage = "read-dma-incomplete";
        goto abort_transfer;
    }
    GPIO_ResetBits(GPIOD, GPIO_Pin_6);
    SDIO->RINTSTS = SDIO_IT_ALL;
    return true;

abort_transfer: {
    uint32_t interrupts = SDIO->RINTSTS;
    uint32_t status = SDIO->STATUS;
    unsigned int dmaError = DMA_GetRawStatus(CONFIG_SDIO_DMA_CHANNEL, DMA_IT_Error);
    unsigned int dmaEnabled = DMA_IsChannelEnabled(CONFIG_SDIO_DMA_CHANNEL);
    unsigned int present = SdCardInsert();
    unsigned int elapsed = GetRtcCounter() - start;
    SDIO_DMACmd(DISABLE);
    DMA_ChannelCmd(CONFIG_SDIO_DMA_CHANNEL, DISABLE);
    start = GetRtcCounter();
    while (DMA_IsChannelEnabled(CONFIG_SDIO_DMA_CHANNEL)) {
        ASSERT(GetRtcCounter() - start < SDIO_TIMEOUT_SECONDS);
    }
    SDIO_DeInit();
    printf("SDIO fail: stage=%s cmd=%u arg=%u RINTSTS=0x%04X STATUS=0x%08X dmaErr=%u dmaEn=%u card=%u elapsedSec=%u\n",
           stage, (unsigned int)cmdIndex, (unsigned int)argument, (unsigned int)interrupts,
           (unsigned int)status, dmaError, dmaEnabled, present, elapsed);
    return false;
}
}
