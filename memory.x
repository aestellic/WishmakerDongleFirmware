MEMORY {
    /* Reserve 256 bytes for the second-stage bootloader */
    BOOT2 : ORIGIN = 0x10000000, LENGTH = 0x100

    /* Rest of the 2 MB QSPI flash */
    FLASH : ORIGIN = 0x10000100, LENGTH = 2048K - 0x100

    /* Internal SRAM */
    RAM : ORIGIN = 0x20000000, LENGTH = 264K
}

EXTERN(BOOT2_FIRMWARE)

SECTIONS {
    /* ### Boot loader */
    .boot2 ORIGIN(BOOT2) :
    {
        KEEP(*(.boot2));
    } > BOOT2
} INSERT BEFORE .text;