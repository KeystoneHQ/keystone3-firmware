#ifndef _ERR_CODE_H
#define _ERR_CODE_H

#include "stdint.h"
#include "stdbool.h"
#include "stdlib.h"
#include "diagnostic_location.h"

typedef enum {
    SUCCESS_CODE = 0,
    ERR_GENERAL_FAIL,

    ERR_DS28S60_OVERTIME,
    ERR_DS28S60_UNEXPECTLEN,
    ERR_DS28S60_INFO,
    ERR_DS28S60_AUTH,
    ERR_DS28S60_BIND,

    ERR_BYTEWORDS_LEN,
    ERR_BYTEWORDS_WORD,
    ERR_BYTEWORDS_CRC,

    ERR_URDECODE_HEAD,
    ERR_URDECODE_END,
    ERR_URDECODE_LEN,

    ERR_TOUCHPAD_NODATA,
    ERR_TOUCHPAD_NOREG,

    ERR_I2CIO_NOACK,

    ERR_ATECC608B_UNEXPECT_LOCK,
    ERR_ATECC608B_UNEXPECT_UNLOCK,
    ERR_ATECC608B_SLOT_NUM_ERR,
    ERR_ATECC608B_BIND,

    ERR_KEYSTORE_AUTH,
    ERR_KEYSTORE_PASSWORD_ERR,
    ERR_KEYSTORE_REPEAT_PASSWORD,
    ERR_KEYSTORE_NOT_LOGIN,
    ERR_KEYSTORE_MNEMONIC_REPEAT,
    ERR_KEYSTORE_SAVE_LOW_POWER,
    ERR_KEYSTORE_SAVE_FP_LOW_POWER,
    ERR_KEYSTORE_MNEMONIC_INVALID,
    ERR_KEYSTORE_MNEMONIC_NOT_MATCH_WALLET,
    ERR_KEYSTORE_EXTEND_PUBLIC_KEY_NOT_MATCH,
    ERR_KEYSTORE_IMPORT_XPUB_DUPLICATE,
    ERR_KEYSTORE_IMPORT_XPUB_INVALID,

    ERR_GD25_BAD_PARAM,
    ERR_GD25_WEL_FAILED,

    ERR_PSRAM_OPERATE_FAILED,

    ERR_GUI_ERROR,
    ERR_GUI_UNHANDLED,

    ERR_SQLITE3_FAILED,

    ERR_SLIP39_DECODE_FAILED,

    ERR_SERIAL_NUMBER_NOT_EXIST,
    ERR_SERIAL_NUMBER_INVALID,
    ERR_SERIAL_NUMBER_ALREADY_EXIST,

    ERR_WEB_AUTH_KEY_NOT_EXIST,
    ERR_WEB_AUTH_KEY_ALREADY_EXIST,

    ERR_UPDATE_PUB_KEY_NOT_EXIST,
    ERR_UPDATE_PUB_KEY_NO_SPACE,

    ERR_UPDATE_FIRMWARE_NOT_DETECTED,
    ERR_UPDATE_SDCARD_NOT_DETECTED,
    ERR_UPDATE_NO_UPGRADABLE_FIRMWARE,
    ERR_UPDATE_CHECK_VERSION_FAILED,
    ERR_UPDATE_CHECK_FILE_EXIST,
    ERR_UPDATE_CHECK_CRC_FAILED,
    ERR_UPDATE_CHECK_SIGNATURE_FAILED,

    ERR_INVALID_QRCODE,
    ERR_INVALID_FILE,

    ERR_MULTISIG_WALLET_CONFIG_INVALID,
    ERR_MULTISIG_WALLET_EXIST,
    ERR_MULTISIG_IMPORT_PASSPHRASE_INVALID,
    ERR_MULTISIG_TRANSACTION_ALREADY_SIGNED,
    ERR_EXPORT_XPUB_SDCARD_NOT_DETECTED,
    ERR_EXPORT_FILE_TO_MICRO_CARD_FAILED,
    ERR_SIGN_MESSAGE_INVALID_CHARACTERS,

    /// The imported multi-sig wallet holds none of this device's keys.
    ERR_MULTISIG_WALLET_NOT_MY_WALLET,

    ERR_ZCASH_INVALID_ACCOUNT_INDEX,

    ERR_AR_NOT_SETUP,
    ERR_AR_AUTH_REQUIRED,
    ERR_AR_DATA_INVALID,
    ERR_AR_STORAGE,
    ERR_GD25_BUSY_TIMEOUT,
    ERR_GD25_LOCK,
    ERR_INVALID_PSBT_FILE,

    /// The wallet list would no longer fit its flash region. Distinct from the
    /// count limit: descriptors vary in length, so the region can fill first.
    ERR_MULTISIG_WALLET_NO_ROOM,

    ERR_END,
} Error_Code;

typedef struct  {
    int32_t errCode;
    const char *errDesc;
} ErrCodeDesc_t;

const char *GetErrorMessage(Error_Code errCode);

#define CHECK_ERRCODE_BREAK(content, ret)       {if (ret != SUCCESS_CODE) {printf("%s err,0x%X,line=%d\r\n", content, (unsigned int)ret, DIAGNOSTIC_LINE); break; }}
#define CHECK_ERRCODE_RETURN(ret)               {if (ret != SUCCESS_CODE) {printf("%s err,%s,line=%d\r\n", __func__, GetErrorMessage(ret), DIAGNOSTIC_LINE); return; }}
#define CHECK_ERRCODE_RETURN_NULL(ret)          {if (ret != SUCCESS_CODE) {printf("%s err,%s,line=%d\r\n", __func__, GetErrorMessage(ret), DIAGNOSTIC_LINE); return NULL; }}
#define CHECK_ERRCODE_RETURN_INT(ret)           {if (ret != SUCCESS_CODE) {printf("%s err,%s,line=%d\r\n", __func__, GetErrorMessage(ret), DIAGNOSTIC_LINE); return ret; }}
#define PRINT_ERRCODE(ret)                      {if (ret != SUCCESS_CODE) {printf("%s err,%s,line=%d\r\n", __func__, GetErrorMessage(ret), DIAGNOSTIC_LINE); }}

#endif
