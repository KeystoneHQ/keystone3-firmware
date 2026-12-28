#ifndef _VERSION_H
#define _VERSION_H

#ifdef FORGEBOX
#define OTA_BIN_FILE_NAME                   "forgebox.bin"
#else
#define OTA_BIN_FILE_NAME                   "keystone3.bin"
#endif
#define SD_CARD_OTA_BIN_PATH                "0:/" OTA_BIN_FILE_NAME
#define INTERNAL_STORAGE_OTA_BIN_PATH       "1:/" OTA_BIN_FILE_NAME

#define SOFTWARE_VERSION_MAX_LEN            (32)
/// The device is what these say, since `SOFTWARE_VERSION_SUFFIX` already
/// carries the variant and has no room for more — see the comment on
/// `SOFTWARE_VERSION_DISPLAY_MAX_LEN`. Keystone displays 4.x; ForgeBox starts
/// at 1.0.0, which is where forgebox-helloworld starts and which its documented
/// upgrade flow installs over whatever the device shipped with.
#ifdef FORGEBOX
#define SOFTWARE_VERSION_MAJOR              1
#define SOFTWARE_VERSION_MAJOR_OFFSET       0
#define SOFTWARE_VERSION_MINOR              0
#define SOFTWARE_VERSION_BUILD              0
#else
#define SOFTWARE_VERSION_MAJOR              14
#define SOFTWARE_VERSION_MAJOR_OFFSET       10
#define SOFTWARE_VERSION_MINOR              0
#define SOFTWARE_VERSION_BUILD              6
#endif
#define SOFTWARE_VERSION_BETA               0
#define SOFTWARE_VERSION                    (SOFTWARE_VERSION_MAJOR * 10000 + SOFTWARE_VERSION_MINOR * 100 + SOFTWARE_VERSION_BUILD)
#ifdef WEB3_VERSION
#define SOFTWARE_VERSION_SUFFIX             ""
#endif

#ifdef CYPHERPUNK_VERSION
#define SOFTWARE_VERSION_SUFFIX             " - Cypherpunk"
#endif

#ifdef BTC_ONLY
#define SOFTWARE_VERSION_SUFFIX             " - BTC"
#endif

#if SOFTWARE_VERSION_MAJOR > 99 || SOFTWARE_VERSION_MINOR > 99 || SOFTWARE_VERSION_BUILD > 99
#error "Invalid software version"
#endif

void GetSoftWareVersion(char *version);
void GetSoftWareVersionNumber(char *version);
const char *GetSoftwareVersionString(void);
void GetUpdateVersionNumber(char *version);
bool GetBootSoftwareVersion(uint32_t *major, uint32_t *minor, uint32_t *build);
bool IsBootVersionMatch(void);
void GetBootVersionNumber(char *version);
bool NeedUpdateBoot(void);

#endif
