#include "define.h"
#include "cmsis_os.h"
#include "user_fatfs.h"
#include "drv_sdcard.h"
#include "drv_sys.h"
#include "user_memory.h"
#include "diskio.h"
#include "drv_gd25qxx.h"
#include "drv_sdcard.h"
#include "gui_setup_widgets.h"
#include "account_manager.h"
#include "flash_address.h"
#include "version.h"

#define MAX_FILE_CONTENT_LEN 1000000
#define MAX_FILE_SIZE_LIST (1024 * 256)

void FatfsError(FRESULT errNum);

typedef struct FatfsMountParam {
    char *name;
    FATFS *fs;
    char *volume;
    BYTE opt;
} FatfsMountParam_t;

static FATFS g_sdFs;
static FATFS g_flashUsbFs;

FatfsMountParam_t g_fsMountParamArray[DEV_BUTT] = {
    {"SD", &g_sdFs, "0:", 1},
    {"USB", &g_flashUsbFs, "1:", 1},
};

int FatfsTouchFile(const TCHAR* path)
{
    FIL fp;
    FRESULT res = f_open(&fp, path, FA_CREATE_ALWAYS);
    if (res) {
        FatfsError(res);
        return RES_ERROR;
    }
    f_close(&fp);
    return RES_OK;
}

uint32_t FatfsFileGetSize(const TCHAR *path)
{
    FRESULT res;
    FIL fpSource;
    uint32_t fileSize = 0;
    res = f_open(&fpSource, path, FA_OPEN_EXISTING | FA_READ);
    if (res) {
        FatfsError(res);
        return 0;
    }
    fileSize = f_size(&fpSource);
    printf("filesize = %d\n", (int)fileSize);
    f_close(&fpSource);

    return fileSize;
}

int FatfsFileWrite(const TCHAR* path, const uint8_t *data, uint32_t len)
{
    FIL fp;
    FRESULT res = f_open(&fp, path, FA_OPEN_ALWAYS | FA_WRITE);
    if (res) {
        FatfsError(res);
        return RES_ERROR;
    }

    UINT writeBytes;
    res = f_write(&fp, (void*)data, len, &writeBytes);
    if (res) {
        FatfsError(res);
        return RES_ERROR;
    }
    f_close(&fp);
    printf("write %s %d btyes success\r\n", path, (int)writeBytes);

    return RES_OK;
}

int FatfsFileCreate(const TCHAR* path)
{
    FIL fp;
    FRESULT res = f_open(&fp, path, FA_CREATE_ALWAYS);
    if (res) {
        FatfsError(res);
        return RES_ERROR;
    }
    f_close(&fp);
    return RES_OK;
}

int FatfsFileAppend(const TCHAR* path, const uint8_t *data, uint32_t len)
{
    FIL fp;
    FRESULT res = f_open(&fp, path, FA_OPEN_APPEND | FA_WRITE);
    if (res) {
        printf("open err=%d\n", res);
        FatfsError(res);
        return RES_ERROR;
    }

    UINT writeBytes;
    res = f_write(&fp, (void*)data, len, &writeBytes);
    if (res) {
        printf("write err=%d\n", res);
        FatfsError(res);
        return RES_ERROR;
    }
    f_close(&fp);
    printf("write %s %d btyes success\r\n", path, (int)writeBytes);

    return RES_OK;
}

int FatfsFileDelete(const TCHAR* path)
{
    FRESULT res = f_unlink(path);
    if (res) {
        FatfsError(res);
        return RES_ERROR;
    }

    printf("delete %s success\r\n", path);
    return RES_OK;
}

#define FATFS_COPY_BUFFER_SIZE              4096
#define SD_OTA_HEADER_BYTES                16

static osThreadId_t volatile g_otaCopyWriter;

static FRESULT VerifyCopiedHeader(FIL *file, const TCHAR *path, const uint8_t *sourceHead)
{
    FRESULT res = f_open(file, path, FA_READ);
    if (res != FR_OK) {
        return res;
    }

    uint8_t destHead[SD_OTA_HEADER_BYTES];
    UINT bytesRead = 0;
    res = f_read(file, destHead, sizeof(destHead), &bytesRead);
    FRESULT closeRes = f_close(file);
    if (res != FR_OK) {
        return res;
    }
    if (bytesRead != sizeof(destHead) || memcmp(sourceHead, destHead, sizeof(destHead)) != 0) {
        printf("SD OTA destination header mismatch\n");
        return FR_DISK_ERR;
    }
    return closeRes;
}

int FatfsFileCopy(const TCHAR* source, const TCHAR* dest)
{
    FRESULT res, closeRes;
    FIL fpSource, fpDest;
    FATFS *destFs;
    DWORD freeClusters;
    FSIZE_t fileSize = 0, copyOffset = 0;
    bool sourceOpen = false, destOpen = false;
    uint8_t *data = NULL;
    uint8_t oldPercent = 0;
    const bool isSdUpdate = strcmp(source, SD_CARD_OTA_BIN_PATH) == 0
                            && strcmp(dest, INTERNAL_STORAGE_OTA_BIN_PATH) == 0;
    uint8_t sourceHead[SD_OTA_HEADER_BYTES];

    printf("file copy from %s to %s\n", source, dest);
    res = f_open(&fpSource, source, FA_OPEN_EXISTING | FA_READ);
    if (res != FR_OK) {
        goto cleanup;
    }
    sourceOpen = true;
    fileSize = f_size(&fpSource);
    if (fileSize == 0) {
        res = FR_INVALID_PARAMETER;
        goto cleanup;
    }
    data = SRAM_MALLOC(FATFS_COPY_BUFFER_SIZE);
    if (data == NULL) {
        res = FR_NOT_ENOUGH_CORE;
        goto cleanup;
    }
    res = f_open(&fpDest, dest, FA_CREATE_ALWAYS | FA_WRITE);
    if (res != FR_OK) {
        goto cleanup;
    }
    destOpen = true;

    res = f_getfree(dest, &freeClusters, &destFs);
    if (res != FR_OK) {
        goto cleanup;
    }
#if FF_MAX_SS != FF_MIN_SS
    uint64_t clusterBytes = (uint64_t)destFs->csize * destFs->ssize;
#else
    uint64_t clusterBytes = (uint64_t)destFs->csize * FF_MAX_SS;
#endif
    uint64_t freeBytes = (uint64_t)freeClusters * clusterBytes;
    if (freeBytes < fileSize) {
        printf("copy space insufficient: needKiB=%lu,freeKiB=%lu\n",
               (unsigned long)(fileSize / 1024), (unsigned long)(freeBytes / 1024));
        res = FR_DENIED;
        goto cleanup;
    }

    if (isSdUpdate) {
        g_otaCopyWriter = osThreadGetId();
    }
    while (copyOffset < fileSize) {
        if (strcmp(source, SD_CARD_OTA_BIN_PATH) == 0 && !SdCardInsert()) {
            res = FR_NOT_READY;
            break;
        }
        UINT request = fileSize - copyOffset > FATFS_COPY_BUFFER_SIZE ?
                       FATFS_COPY_BUFFER_SIZE : (UINT)(fileSize - copyOffset);
        UINT readBytes = 0, writeBytes = 0;
        res = f_read(&fpSource, data, request, &readBytes);
        if (res != FR_OK || readBytes != request) {
            printf("copy read failed: offset=%u,read=%u,expected=%u,err=%d\n",
                   (unsigned int)copyOffset, (unsigned int)readBytes, (unsigned int)request, res);
            if (res == FR_OK) {
                res = FR_DISK_ERR;
            }
            break;
        }
        if (isSdUpdate && copyOffset == 0) {
            if (readBytes < sizeof(sourceHead)) {
                res = FR_INVALID_PARAMETER;
                break;
            }
            memcpy(sourceHead, data, sizeof(sourceHead));
        }
        res = f_write(&fpDest, data, readBytes, &writeBytes);
        if (res != FR_OK || writeBytes != readBytes) {
            printf("copy write failed: offset=%u,written=%u,expected=%u,err=%d\n",
                   (unsigned int)copyOffset, (unsigned int)writeBytes, (unsigned int)readBytes, res);
            if (res == FR_OK) {
                res = FR_DISK_ERR;
            }
            break;
        }
        copyOffset += writeBytes;
        uint8_t percent = (uint64_t)copyOffset * 100 / fileSize;
        if (oldPercent / 10 != percent / 10) {
            printf("==========copy %d%%==========\n", percent);
            oldPercent = percent;
        }
    }

cleanup:
    if (data != NULL) {
        SRAM_FREE(data);
    }
    if (destOpen) {
        closeRes = f_close(&fpDest);
        if (isSdUpdate) {
            g_otaCopyWriter = NULL;
        }
        if (closeRes != FR_OK) {
            printf("copy destination close failed: %d\n", closeRes);
            if (res == FR_OK) {
                res = closeRes;
            }
        }
    }
    if (sourceOpen) {
        closeRes = f_close(&fpSource);
        if (res == FR_OK) {
            res = closeRes;
        }
    }
    if (res == FR_OK && isSdUpdate) {
        res = VerifyCopiedHeader(&fpDest, dest, sourceHead);
    }
    if (res != FR_OK) {
        FatfsError(res);
        if (destOpen) {
            FRESULT deleteRes = f_unlink(dest);
            if (deleteRes != FR_OK) {
                printf("copy incomplete file delete failed: %d\n", deleteRes);
            }
        }
        printf("copy failed at offset=%u\n", (unsigned int)copyOffset);
    } else {
        printf("copy done\n");
    }
    return res;
}

#if 0
void FatfsShowVolumeStatus(char *ptr)
{
    FRESULT res;
    long p1;
    FATFS *fs;
    static const char *ft[] = {"", "FAT12", "FAT16", "FAT32", "exFAT"};

    if (ptr == NULL) {
        return;
    }

    res = f_getfree(ptr, (DWORD*)&p1, &fs);
    if (res) {
        FatfsError(res);
        return;
    }
    printf("FAT type = %s\r\n", ft[fs->fs_type]);
    printf("Bytes/Cluster = %lu\r\n", (DWORD)fs->csize * 512);
    printf("Number of FATs = %u\r\n", fs->n_fats);
    if (fs->fs_type < FS_FAT32) printf("Root DIR entries = %u\r\n", fs->n_rootdir);
    printf("Sectors/FAT = %lu\r\n", fs->fsize);
    printf("Number of clusters = %lu\r\n", (DWORD)fs->n_fatent - 2);
    printf("Volume start (lba) = %lu\r\n", fs->volbase);
    printf("FAT start (lba) = %lu\r\n", fs->fatbase);
    printf("DIR start (lba,clustor) = %lu\r\n", fs->dirbase);
    printf("Data start (lba) = %lu\r\n\r\n", fs->database);

}

void FatfsDirectoryListing(char *ptr)
{
    DIR Dir;
    FILINFO Finfo;
    FRESULT res;
    UINT acc_files, acc_dirs;
    QWORD acc_size;

    if (ptr == NULL) {
        return;
    }

    while (*ptr == ' ') ptr++;
    res = f_opendir(&Dir, ptr);
    if (res) {
        FatfsError(res);
        return;
    }
    acc_size = acc_dirs = acc_files = 0;
    for (;;) {
        res = f_readdir(&Dir, &Finfo);
        if ((res != FR_OK) || !Finfo.fname[0]) break;
        if (Finfo.fattrib & AM_DIR) {
            acc_dirs++;
        } else {
            acc_files++;
            acc_size += Finfo.fsize;
        }
        printf("%s\n", Finfo.fname);
        printf("%c%c%c%c%c   %u/%02u/%02u   %02u:%02u %9lu\r\n",
               (Finfo.fattrib & AM_DIR) ? 'd' : '-',
               (Finfo.fattrib & AM_RDO) ? 'r' : '-',
               (Finfo.fattrib & AM_HID) ? 'h' : '-',
               (Finfo.fattrib & AM_SYS) ? 's' : '-',
               (Finfo.fattrib & AM_ARC) ? 'a' : '-',
               (Finfo.fdate >> 9) + 1980, (Finfo.fdate >> 5) & 15, Finfo.fdate & 31,
               (Finfo.ftime >> 11), (Finfo.ftime >> 5) & 63,
               Finfo.fsize);
    }
#if 0
    printf("%4u File(s),%10llu bytes total\r\n%4u Dir(s)", acc_files, acc_size, acc_dirs);
    res = f_getfree(ptr, &dw, &fs);
    if (res == FR_OK) {
        printf(", %10llu bytes free\r\n", (QWORD)dw * fs->csize * 512);
    } else {
        put_rc(res);
    }
#endif
    f_closedir(&Dir);
}
#endif

void FatfsGetFileName(const char *path, char *fileName[], uint32_t maxLen, uint32_t *number, const char *contain, uint32_t maxCount)
{
    FRESULT res;
    DIR dir;
    FILINFO fno;
    uint32_t count = 0;

    *number = 0;
    if (fileName == NULL || maxCount == 0) {
        return;
    }

    res = f_opendir(&dir, path);
    if (res != FR_OK) {
        return;
    }

    while (count < maxCount) {
        res = f_readdir(&dir, &fno);
        if (res != FR_OK || fno.fname[0] == 0) {
            break;
        }

        if (!(fno.fattrib & AM_DIR)) {
            if ((contain != NULL && !strstr(fno.fname, contain)) || (fno.fname[0] == '.') ||
                    (FatfsFileGetSize(fno.fname) > MAX_FILE_SIZE_LIST) ||
                    (strnlen_s(fno.fname, maxLen) >= maxLen)) {
                continue;
            }
            strcpy_s(fileName[count], maxLen, fno.fname);
            count++;
        }
    }

    f_closedir(&dir);

    *number = count;
}

char *FatfsFileRead(const TCHAR* path)
{
    FIL fp;
    uint32_t fileSize = 0;
    uint32_t readBytes = 0;
    FRESULT res = f_open(&fp, path, FA_OPEN_EXISTING | FA_READ);
    if (res) {
        FatfsError(res);
        return NULL;
    }
    fileSize = f_size(&fp);

    // Check file size limit
    if (fileSize > MAX_FILE_CONTENT_LEN) {
        printf("File too large: %u > %u\n", (unsigned int)fileSize, MAX_FILE_CONTENT_LEN);
        f_close(&fp);
        return NULL;
    }

    char *fileContent = EXT_MALLOC(MAX_FILE_CONTENT_LEN);
    memset_s(fileContent, MAX_FILE_CONTENT_LEN, 0, MAX_FILE_CONTENT_LEN);
    printf("%s size = %d\n", path, (int)fileSize);
    res = f_read(&fp, (void*)fileContent, fileSize, &readBytes);
    if (res) {
        FatfsError(res);
        f_close(&fp);
        EXT_FREE(fileContent);
        return NULL;
    }

    printf("\n");
    f_close(&fp);
    return fileContent;
}

uint8_t *FatfsFileReadBytes(const TCHAR* path, uint32_t* readBytes)
{
    FIL fp;
    *readBytes = 0;
    FRESULT res = f_open(&fp, path, FA_OPEN_EXISTING | FA_READ);
    if (res) {
        FatfsError(res);
        return NULL;
    }
    FSIZE_t fileSize = f_size(&fp);
    if (fileSize == 0 || fileSize > MAX_FILE_CONTENT_LEN) {
        f_close(&fp);
        return NULL;
    }

    uint8_t *fileBuf = EXT_MALLOC(fileSize);
    if (fileBuf == NULL) {
        f_close(&fp);
        return NULL;
    }
    UINT bytesRead = 0;
    res = f_read(&fp, fileBuf, fileSize, &bytesRead);
    f_close(&fp);
    if (res != FR_OK || bytesRead != fileSize) {
        if (res != FR_OK) {
            FatfsError(res);
        }
        EXT_FREE(fileBuf);
        return NULL;
    }
    *readBytes = bytesRead;
    return fileBuf;
}

uint32_t FatfsGetSize(const char *path)
{
    FRESULT res;
    long dw;
    FATFS *fs;

    res = f_getfree(path, (DWORD*)&dw, &fs);
    if (res == FR_OK) {
        printf(", %10llu bytes free\r\n", (QWORD)dw * fs->csize * 512);
    } else {
        FatfsError(res);
        return 0;
    }

    return (QWORD)dw * fs->csize * 512;
}

bool FatfsFileExist(const char *path)
{
    FIL fp;
    FRESULT res = f_open(&fp, path, FA_READ);
    if (res == FR_OK) {
        f_close(&fp);
        return true;
    }
    return false;
}

int MMC_disk_initialize(void)
{
    if (SD_OK != SD_Init()) {
        return SdCardInsert() ? STA_NOINIT : (STA_NOINIT | STA_NODISK);
    }
    return RES_OK;
}

int MMC_disk_read(
    BYTE *buff,     /* Data buffer to store read data */
    LBA_t sector,   /* Start sector in LBA */
    UINT count      /* Number of sectors to read */
)
{
    if (buff == NULL || count == 0) {
        return RES_PARERR;
    }
    if ((GetCurrentAccountIndex() == 0xFF) && !GuiIsSetup()) {
        return RES_NOTRDY;
    }
    if (!SdCardInsert() || !SdCardGetSectorCount()) {
        return RES_NOTRDY;
    }
    if ((uint64_t)sector + count > SdCardGetSectorCount()) {
        return RES_PARERR;
    }
    uint32_t i;
    SD_Error SD_state = SD_OK;

    if ((uintptr_t)buff & 3) {
        DWORD scratch[BLOCK_SIZE / 4];

        i = 0;
        while (i < count) {
            SD_state = SD_ReadBlock((void *)scratch, sector + i, BLOCK_SIZE);
            if (SD_state != SD_OK) {
                return RES_ERROR;
            }

            SD_state = SD_WaitReadOperation();
            //while(SD_GetStatus() != SD_TRANSFER_OK);

            if (SD_state != SD_OK) {
                return RES_ERROR;
            }
            memcpy(buff, scratch, BLOCK_SIZE);
            buff += BLOCK_SIZE;
            i++;
        }
    } else {
        for (i = 0; i < count; i++) {
            SD_state = SD_ReadBlock(buff + i * BLOCK_SIZE,
                                    sector + i, BLOCK_SIZE);
            if (SD_state != SD_OK) {
                return RES_ERROR;
            }

            // printf("disk readblock SDCARD state %d\r\n", SD_state);
            SD_state = SD_WaitReadOperation();
            //while(SD_GetStatus() != SD_TRANSFER_OK);

            if (SD_state != SD_OK) {
                return RES_ERROR;
            }
        }
    }

    return RES_OK;
}

int MMC_disk_write(
    const BYTE *buff, /* Data to be written */
    LBA_t sector,       /* Start sector in LBA */
    UINT count          /* Number of sectors to write */
)
{
    if (buff == NULL || count == 0) {
        return RES_PARERR;
    }
    if (!SdCardInsert() || !SdCardGetSectorCount()) {
        return RES_NOTRDY;
    }
    if ((uint64_t)sector + count > SdCardGetSectorCount()) {
        return RES_PARERR;
    }
    if ((uintptr_t)buff & 3) {
        DWORD scratch[BLOCK_SIZE / 4];
        for (UINT i = 0; i < count; i++) {
            memcpy(scratch, buff, BLOCK_SIZE);
            if (SD_WriteBlock((void *)scratch, sector + i, BLOCK_SIZE) != SD_OK) {
                return RES_ERROR;
            }
            buff += BLOCK_SIZE;
        }
    } else {
        for (UINT i = 0; i < count; i++) {
            if (SD_WriteBlock((void *)buff, sector + i, BLOCK_SIZE) != SD_OK) {
                return RES_ERROR;
            }
            buff += BLOCK_SIZE;
        }
    }
    return RES_OK;
}

int USB_disk_initialize(void)
{
    return RES_OK;
}

int USB_disk_read(
    BYTE *buff,     /* Data buffer to store read data */
    LBA_t sector,   /* Start sector in LBA */
    UINT count      /* Number of sectors to read */
)
{
    const uint32_t sectorCount = SPI_FLASH_SIZE_USB_FATFS / GD25QXX_SECTOR_SIZE;
    if (buff == NULL || count == 0 || sector >= sectorCount || count > sectorCount - sector) {
        return RES_PARERR;
    }
    for (UINT i = 0; i < count; i++) {
        if (Gd25FlashReadBuffer((sector + i) * GD25QXX_SECTOR_SIZE, buff + i * GD25QXX_SECTOR_SIZE,
                              GD25QXX_SECTOR_SIZE) != GD25QXX_SECTOR_SIZE) {
            printf("flash disk read failed: sector=%u\n", (unsigned int)(sector + i));
            return RES_ERROR;
        }
    }

    return RES_OK;
}

static bool VerifyFlashSector(uint32_t addr, const BYTE *expected, unsigned int attempt)
{
    uint8_t page[GD25QXX_PAGE_SIZE];
    for (uint32_t offset = 0; offset < GD25QXX_SECTOR_SIZE; offset += sizeof(page)) {
        if (Gd25FlashReadBuffer(addr + offset, page, sizeof(page)) != sizeof(page)) {
            printf("OTA flash readback failed: addr=%#x,attempt=%u\n", (unsigned int)(addr + offset), attempt);
            return false;
        }
        if (memcmp(page, expected + offset, sizeof(page)) != 0) {
            printf("OTA flash readback mismatch: page=%#x,attempt=%u\n", (unsigned int)(addr + offset), attempt);
            return false;
        }
    }
    return true;
}

int USB_disk_write(
    const BYTE *buff, /* Data to be written */
    LBA_t sector,       /* Start sector in LBA */
    UINT count          /* Number of sectors to write */
)
{
    const uint32_t sectorCount = SPI_FLASH_SIZE_USB_FATFS / GD25QXX_SECTOR_SIZE;
    if (buff == NULL || count == 0 || sector >= sectorCount || count > sectorCount - sector) {
        return RES_PARERR;
    }
    const osThreadId_t writer = g_otaCopyWriter;
    const bool verify = writer != NULL && writer == osThreadGetId();
    for (UINT i = 0; i < count; i++) {
        uint32_t addr = (sector + i) * GD25QXX_SECTOR_SIZE;
        const BYTE *expected = buff + i * GD25QXX_SECTOR_SIZE;
        bool written = false;
        for (unsigned int attempt = 1; attempt <= 2; attempt++) {
            int32_t ret = Gd25FlashSectorErase(addr);
            if (ret != SUCCESS_CODE) {
                printf("flash disk erase failed: sector=%u,attempt=%u,err=%d\n",
                       (unsigned int)(sector + i), attempt, (int)ret);
                continue;
            }
            ret = Gd25FlashWriteBuffer(addr, expected, GD25QXX_SECTOR_SIZE);
            if (ret != GD25QXX_SECTOR_SIZE) {
                printf("flash disk program failed: sector=%u,attempt=%u,ret=%d\n",
                       (unsigned int)(sector + i), attempt, (int)ret);
                continue;
            }
            if (verify && !VerifyFlashSector(addr, expected, attempt)) {
                continue;
            }
            if (verify && attempt > 1) {
                printf("OTA flash write recovered: sector=%u\n", (unsigned int)(sector + i));
            }
            written = true;
            break;
        }
        if (!written) {
            printf("flash disk write failed: sector=%u\n", (unsigned int)(sector + i));
            return RES_ERROR;
        }
    }

    return RES_OK;
}

int MountUsbFatfs(void)
{
    FRESULT res;
    FatfsMountParam_t *fs = &g_fsMountParamArray[DEV_USB];
    res = f_mount(fs->fs, fs->volume, fs->opt);
    FatfsError(res);
    return res;
}

int MountSdFatfs(void)
{
    FRESULT res;
    FatfsMountParam_t *fs = &g_fsMountParamArray[DEV_MMC];
    res = f_mount(fs->fs, fs->volume, fs->opt);
    if (res != FR_OK) {
        res = f_mount(fs->fs, fs->volume, fs->opt);
    }
    FatfsError(res);
    return res;
}

int UnMountSdFatfs(void)
{
    FRESULT res;
    FatfsMountParam_t *fs = &g_fsMountParamArray[DEV_MMC];
    res = f_mount(NULL, fs->volume, fs->opt);
    if (res != FR_OK) {
        printf("%s:", fs->name);
        FatfsError(res);
    }
    printf("%s:", fs->name);
    FatfsError(res);
    return res;
}

int FormatSdFatfs(void)
{
    FRESULT res;
    FatfsMountParam_t *fs = &g_fsMountParamArray[DEV_MMC];
    BYTE work[FF_MAX_SS];

    res = f_mkfs(fs->volume, 0, work, sizeof(work));
    FatfsError(res);
    f_mount(NULL, fs->volume, fs->opt);
    res = f_mount(fs->fs, fs->volume, fs->opt);
    printf("%s:", fs->name);
    FatfsError(res);
    return res;
}

void FatfsError(FRESULT errNum)
{
    const char *str =
        "OK\0" "DISK_ERR\0" "INT_ERR\0" "NOT_READY\0" "NO_FILE\0" "NO_PATH\0"
        "INVALID_NAME\0" "DENIED\0" "EXIST\0" "INVALID_OBJECT\0" "WRITE_PROTECTED\0"
        "INVALID_DRIVE\0" "NOT_ENABLED\0" "NO_FILE_SYSTEM\0" "MKFS_ABORTED\0" "TIMEOUT\0"
        "LOCKED\0" "NOT_ENOUGH_CORE\0" "TOO_MANY_OPEN_FILES\0" "INVALID_PARAMETER\0";
    FRESULT i;

    for (i = FR_OK; i != errNum && *str; i++) {
        while (*str++) ;
    }
    printf("errNum = %u FR_%s\n", (unsigned int)errNum, str);
}
