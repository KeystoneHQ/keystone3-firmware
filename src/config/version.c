#include <string.h>
#include <stdio.h>
#include "gui.h"
#include "version.h"

#define BOOT_VERSION_ADDR                   0x01002000
#define BOOT_VERSION_HEAD                   "Boot v"
#define SOFTWARE_VERSION_MAX_LEN            (32)
#define STRINGIFY(x)                        #x
#define EXPAND(x)                           STRINGIFY(x)
#define BOOT_MATCH_MAJOR                    1
#define BOOT_MATCH_MINOR                    0
#define BOOT_MATCH_BUILD                    0

#define SOFTWARE_VERSION_STR "Firmware v" EXPAND(SOFTWARE_VERSION_MAJOR) "." EXPAND(SOFTWARE_VERSION_MINOR) "." EXPAND(SOFTWARE_VERSION_BUILD)

#ifdef COMPILE_SIMULATOR
const char g_softwareVersionString[] = SOFTWARE_VERSION_STR;
#else
const char g_softwareVersionString[] __attribute__((section(".fixSection"))) = SOFTWARE_VERSION_STR;
#endif
static bool GetBootSoftwareVersionFormData(uint32_t *major, uint32_t *minor, uint32_t *build, const uint8_t *data, uint32_t dataLen);

void GetSoftWareVersion(char *version)
{
    if (SOFTWARE_VERSION_BUILD % 2 == 0) {
        snprintf(version, SOFTWARE_VERSION_MAX_LEN, "%s v%d.%d.%d%s", _("about_info_firmware_version_head"), SOFTWARE_VERSION_MAJOR - SOFTWARE_VERSION_MAJOR_OFFSET, SOFTWARE_VERSION_MINOR, SOFTWARE_VERSION_BUILD, SOFTWARE_VERSION_SUFFIX);
    } else {
        snprintf(version, SOFTWARE_VERSION_MAX_LEN, "v%d.%d.%d(beta%d)",
                 SOFTWARE_VERSION_MAJOR - SOFTWARE_VERSION_MAJOR_OFFSET,
                 SOFTWARE_VERSION_MINOR,
                 SOFTWARE_VERSION_BUILD,
                 SOFTWARE_VERSION_BETA);
    }
}

void GetUpdateVersionNumber(char *version)
{
#ifdef BTC_ONLY
    snprintf(version, SOFTWARE_VERSION_MAX_LEN, "%d.%d.%d-B", SOFTWARE_VERSION_MAJOR, SOFTWARE_VERSION_MINOR, SOFTWARE_VERSION_BUILD);
#endif

#ifdef CYPHERPUNK_VERSION
    snprintf(version, SOFTWARE_VERSION_MAX_LEN, "%d.%d.%d-C", SOFTWARE_VERSION_MAJOR, SOFTWARE_VERSION_MINOR, SOFTWARE_VERSION_BUILD);
#endif

#ifdef WEB3_VERSION
    snprintf(version, SOFTWARE_VERSION_MAX_LEN, "%d.%d.%d", SOFTWARE_VERSION_MAJOR, SOFTWARE_VERSION_MINOR, SOFTWARE_VERSION_BUILD);
#endif
}

void GetSoftWareVersionNumber(char *version)
{
    snprintf(version, SOFTWARE_VERSION_MAX_LEN, "%d.%d.%d%s", SOFTWARE_VERSION_MAJOR - SOFTWARE_VERSION_MAJOR_OFFSET, SOFTWARE_VERSION_MINOR, SOFTWARE_VERSION_BUILD, SOFTWARE_VERSION_SUFFIX);
}

const char *GetSoftwareVersionString(void)
{
    static char version[32] = {0};
    snprintf(version, SOFTWARE_VERSION_MAX_LEN, "v%d.%d.%d%s", SOFTWARE_VERSION_MAJOR - SOFTWARE_VERSION_MAJOR_OFFSET, SOFTWARE_VERSION_MINOR, SOFTWARE_VERSION_BUILD, SOFTWARE_VERSION_SUFFIX);
    return version;
}

bool IsBootVersionMatch(void)
{
#ifndef BUILD_PRODUCTION
    return true;
#endif
#ifndef BUILD_PRODUCTION
    return false;
#endif
    uint32_t major, minor, build;
    if (GetBootSoftwareVersion(&major, &minor, &build) == false) {
        return false;
    }
    return major == BOOT_MATCH_MAJOR && minor == BOOT_MATCH_MINOR && build == BOOT_MATCH_BUILD;
}

void GetBootVersionNumber(char *version)
{
    uint32_t major = 0, minor = 0, build = 0;
    GetBootSoftwareVersion(&major, &minor, &build);
    snprintf(version, SOFTWARE_VERSION_MAX_LEN, "%d.%d.%d", (int)major, (int)minor, (int)build);
}

#ifndef COMPILE_SIMULATOR
bool NeedUpdateBoot(void)
{
// On ForgeBox the boot area belongs to the device: it is documented as
// unwritable, and `UpdateBootFromFlash` is not compiled in at all.
#if !defined(BUILD_PRODUCTION) || defined(FORGEBOX)
    return false;
#endif
    uint32_t major, minor, build;
    if (GetBootSoftwareVersion(&major, &minor, &build) == false) {
        return true;
    }
    if (major == BOOT_MATCH_MAJOR && minor == BOOT_MATCH_MINOR && build == BOOT_MATCH_BUILD) {
        return false;
    }
    return true;
}
#endif

bool GetBootSoftwareVersion(uint32_t *major, uint32_t *minor, uint32_t *build)
{
#ifdef COMPILE_SIMULATOR
    *major = 0;
    *minor = 0;
    *build = 0;
    return false;
#endif
    uint8_t read[4096];
    memcpy(read, (void *)BOOT_VERSION_ADDR, 4096);
    return GetBootSoftwareVersionFormData(major, minor, build, read, 4096);
}

static bool GetBootSoftwareVersionFormData(uint32_t *major, uint32_t *minor, uint32_t *build, const uint8_t *data, uint32_t dataLen)
{
    uint32_t versionInfoOffset = UINT32_MAX, i, headLen;
    unsigned int parsedMajor, parsedMinor, parsedBuild;
    char *versionStr, read[64];
    int ret;
    bool succ = false;

    headLen = strlen(BOOT_VERSION_HEAD);
    for (i = 0; i < dataLen - headLen - 32; i++) {
        if (data[i] == 'B') {
            if (strncmp((char *)&data[i], BOOT_VERSION_HEAD, headLen) == 0) {
                versionInfoOffset = i;
                break;
            }
        }
    }
    do {
        if (versionInfoOffset == UINT32_MAX) {
            printf("boot version string not found in fixed segment\n");
            break;
        }
        memcpy(read, &data[versionInfoOffset], 64);
        read[31] = '\0';
        if (strncmp(read, BOOT_VERSION_HEAD, headLen) != 0) {
            break;
        }
        versionStr = read + headLen;
        ret = sscanf(versionStr, "%u.%u.%u", &parsedMajor, &parsedMinor, &parsedBuild);
        if (ret != 3) {
            break;
        }
        *major = parsedMajor;
        *minor = parsedMinor;
        *build = parsedBuild;
        succ = true;
    } while (0);
    if (succ == false) {
        *major = 0;
        *minor = 0;
        *build = 0;
    }
    return succ;
}
