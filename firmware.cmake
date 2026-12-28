set(MCU cortex-m4)
set(LINKER_SCRIPT ${CMAKE_CURRENT_SOURCE_DIR}/mh1903b.ld)
set(ARCH_FLAGS "-mcpu=${MCU} -mthumb -mlittle-endian")
set(MCU_FLAGS "${ARCH_FLAGS} -Os -mfloat-abi=hard -mfpu=fpv4-sp-d16")
set(SECTION_FLAGS "-ffunction-sections -fdata-sections")
set(HARDENING_FLAGS "-Wformat -Werror=format-security -Werror=format")
set(CMAKE_C_FLAGS "${MCU_FLAGS} ${SECTION_FLAGS} -Wall -Wno-unknown-pragmas -Wno-format -g ${HARDENING_FLAGS}")
set(CMAKE_CXX_FLAGS "${MCU_FLAGS} ${SECTION_FLAGS} -Wall -Wno-unknown-pragmas -Wno-format -g ${HARDENING_FLAGS}")

# Never on a ForgeBox, whatever the environment. `test/test_cmd.c` calls
# `Atecc608bTest` and `DS28S60_Test`, which are exactly the two functions a
# ForgeBox build compiles out because they can permanently claim a secure element
# we did not provision. Building the command surface that drives them is the last
# thing such an image should carry, and it does not link anyway.
if(NOT BUILD_PRODUCTION AND NOT FORGEBOX)
    aux_source_directory(test/ TEST_CMD)
    list(APPEND INCLUDE_DIR test)
    # So the code that reaches into test/ asks one question rather than
    # restating this condition and drifting from it.
    add_compile_definitions(TEST_CMD_ENABLED)
endif()

set_property(SOURCE external/mh1903_lib/Device/MegaHunt/mhscpu/Source/GCC/startup_mhscpu.s PROPERTY LANGUAGE C)
set_property(SOURCE src/cm_backtrace/fault_handler/gcc/cmb_fault.s PROPERTY LANGUAGE C)
aux_source_directory(external/mh1903_lib/MHSCPU_Driver/src/ MH1903_DRIVER)
aux_source_directory(src/driver/ DRIVER)
aux_source_directory(src/cm_backtrace/ CM_BACKTRACE)
aux_source_directory(src/tasks/ TASKS)
aux_source_directory(src/crypto CRYPTO)
aux_source_directory(src/crypto/bips BIPS)
aux_source_directory(src/crypto/checksum CHECKSUM)
aux_source_directory(src/crypto/utils CRYPTO_UTILS)
list(FILTER all_files EXCLUDE REGEX "some_directory/general/.*")

file(GLOB WEBUSB_PROTOCOL
    src/webusb_protocol/*.c
    src/webusb_protocol/services/*.c
)

file(GLOB_RECURSE WEBUSB_PROTOCOL_GENERAL
    src/webusb_protocol/general/*.c
)

file(GLOB_RECURSE USB_DRIVER
    "src/driver/usb/*.c"
    "external/mh1903_lib/SCPU_USB_Lib/SCPU_USB_Device_Library/Core/src/*.c"
    "external/mh1903_lib/SCPU_USB_Lib/SCPU_USB_Device_Library/Class/msc/src/*.c"
    "external/mh1903_lib/SCPU_USB_Lib/SCPU_USB_Device_Library/Class/cdc/src/*.c"
    "external/mh1903_lib/SCPU_USB_Lib/SCPU_USB_OTG_Driver/src/*.c"
    "external/mh1903_lib/USB-ESL/CircularBuffer.c"
)

set(TASKS
    src/tasks/qrdecode_task.c
    src/tasks/ui_display_task.c
    src/tasks/background_task.c
    src/tasks/touchpad_task.c
    src/tasks/usb_task.c
    src/tasks/fingerprint_task.c
    src/tasks/background_app.c
    src/tasks/log_task.c
    src/tasks/data_parser_task.c
    src/tasks/fetch_sensitive_data_task.c
    src/tasks/cmd_task.c
    src/tasks/mpu_sandbox_task.c
    src/tasks/mpu_sandbox_runtime.c
    src/tasks/watchdog_task.c
)

file(GLOB_RECURSE SRC
    "src/device_settings.c"
    "src/main.c"
    "src/presetting.c"
    "src/user_fatfs.c"
    "src/user_sqlite3.c"
    "src/boot_update.c"
    "src/utils/*.c"
    "src/utils/log/*.c"
    "src/managers/*.c"
    "src/error_codes/*.c"
    "src/firmware/*.c"
    "src/msg/*.c"
    "src/ram/*.c"
    "src/hardware_interface/*.c"
    "src/config/*"
)

file(GLOB_RECURSE EXCLUDED_FILES
     "src/managers/btc_only/*"
     )

if(NOT BTC_ONLY)
    list(REMOVE_ITEM SRC ${EXCLUDED_FILES})
    list(APPEND WEBUSB_PROTOCOL ${WEBUSB_PROTOCOL_GENERAL})
endif()

file(GLOB_RECURSE FREERTOS
    "external/FreeRTOS/Source/croutine.c"
    "external/FreeRTOS/Source/event_groups.c"
    "external/FreeRTOS/Source/list.c"
    "external/FreeRTOS/Source/queue.c"
    "external/FreeRTOS/Source/stream_buffer.c"
    "external/FreeRTOS/Source/tasks.c"
    "external/FreeRTOS/Source/timers.c"
    "external/FreeRTOS/Source/portable/GCC/ARM_CM4_MPU/port.c"
    "external/FreeRTOS/Source/portable/GCC/ARM_CM4_MPU/mpu_wrappers_v2_asm.c"
    "external/FreeRTOS/Source/portable/Common/mpu_wrappers.c"
    "external/FreeRTOS/Source/portable/Common/mpu_wrappers_v2.c"
    "external/FreeRTOS/CMSIS_RTOS_V2/cmsis_os2.c"
    "external/FreeRTOS/Source/portable/MemMang/heap_4.c"
    "external/FreeRTOS/freertos_heap.c"
    "external/FreeRTOS/rtos_expand.c"
)

set(CMAKE_EXE_LINKER_FLAGS " -T ${LINKER_SCRIPT} -Wl,-Map=mh1903.map -lm -mcpu=${MCU} --specs=nano.specs -specs=nosys.specs -nostartfiles -Wl,-Map=${PROJECT_BINARY_DIR}/${PROJECT_NAME}.map,--cref -Wl,--gc-sections -u _printf_float -u _scanf_float")
