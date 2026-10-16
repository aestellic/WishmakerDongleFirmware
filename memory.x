MEMORY {
    /* Reserve 256 bytes for the second-stage bootloader */
    BOOT2 : ORIGIN = 0x10000000, LENGTH = 0x100
    
    /* The full remaining 2MB QSPI flash dedicated entirely to firmware execution */
    FLASH : ORIGIN = 0x10000100, LENGTH = 2048K - 0x100
    
    /* Internal SRAM */
    RAM : ORIGIN = 0x20000000, LENGTH = 264K
}
