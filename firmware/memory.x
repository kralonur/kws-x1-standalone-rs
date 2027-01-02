MEMORY
{
  /* Executable application space ends at the container descriptor at 0x433fc,
   * before the checksum at 0x4340c. Packaging generates zero fill and footer
   * metadata; the payload ends at 0x43640 and its erase envelope at 0x44000.
   * Bootloader below 0x10000 and settings at [0x72000, 0x80000) are untouched.
   */
  FLASH : ORIGIN = 0x00010000, LENGTH = 0x333fc
  /* Upper code region [0x44000, 0x6c000): the update path never writes past
   * 0x44000, so the release image's unpacker programs it. The sector at 0x6e000
   * holds data that must never be erased; 0x6c000 leaves one sector of margin.
   * Matches firmware_image::UPPER_BASE/UPPER_END.
   */
  UPPER : ORIGIN = 0x00044000, LENGTH = 0x28000
  /* SRAMH (32 KiB) upper half + SRAM1 (64 KiB). The origin leaves the original
   * firmware's clock bookkeeping words at 0x1FFF82A4/0x1FFF8C54 outside this image's
   * .bss, and the length stops 256 bytes short of SRAM1's exclusive end so the
   * initial stack pointer is strictly inside SRAM1. SRAM3 is left untouched.
   */
  RAM : ORIGIN = 0x1FFF9000, LENGTH = 0x15F00
  /* SRAM2 (64 KiB) holds only the 64,800-byte frame buffer, leaving the
   * space above __euninit in RAM for the stack (the deepest PD paths
   * overflowed into the timer queue; see docs/SAFETY.md). SRAM1 and
   * SRAM2 share the SRAM12 wait-state field (SRAM_WTCR), so the timing is the
   * same as SRAM1. SRAM3 (ECC errata) stays unused.
   */
  SRAM2 : ORIGIN = 0x20010000, LENGTH = 0x10000
}

SECTIONS
{
  .sram2 (NOLOAD) : ALIGN(4)
  {
    *(.sram2 .sram2.*);
  } > SRAM2
} INSERT AFTER .uninit;

/* An access spanning SRAMH and SRAM1 corrupts data (errata 2.2.1), and the
 * compiler uses unaligned ones, so no static may cross 0x20000000. Start SRAM1
 * with the two largest task pools; the rest of .bss must fit below. Being
 * before __ebss, this section is zeroed with .bss.
 */
SECTIONS
{
  .bss_sram1 0x20000000 (NOLOAD) :
  {
    *(.bss.*7pd_task3run4POOL .bss.*10meter_task4POOL);
    . = ALIGN(4);
  } > RAM
} INSERT AFTER .bss;
ASSERT(ADDR(.bss) + SIZEOF(.bss) <= 0x20000000,
       ".bss crosses the SRAMH/SRAM1 boundary: move another static to .bss_sram1");

/* cortex-m-rt takes these from the location counter after .uninit, which is
 * now in SRAM2: keep the stack (and the unused heap start) in RAM. */
_stack_end = __euninit;
__sheap = __euninit;

/* LTO can share a core generic (e.g. RefCell::borrow_mut) between SysTick
 * and PD, leaving the PD type in its mangled name. Claim core code before
 * the protocol patterns below: startup and export need it even without a
 * valid upper image. INSERT places it after the vector-adjacent .text. */
SECTIONS
{
  .shared : ALIGN(4) { *(.text.*_4core*) } > FLASH
} INSERT AFTER .text;

/* Select protocol and snapshot sections by their Rust v0 mangled names
 * before .text claims the rest. Nothing may call into the upper region
 * until startup has checked it (`upper.rs`).
 */
SECTIONS
{
  .upper : ALIGN(4)
  {
    __supper = .;
    *(.text.*_10pd_inspect* .text.*_11pd_protocol* .text.*_7pd_sink* .text.*_10pd_message* .text.*_6pd_phy* .text.*_10fusb302_pd* .text.*_14fusb302_driver* .text.*_8firmware7pd_task* .text.*_11qc_protocol* .text.*_21single_wire_protocols*);
    *(.rodata.*_10pd_inspect* .rodata.*_11pd_protocol* .rodata.*_7pd_sink* .rodata.*_10pd_message* .rodata.*_6pd_phy* .rodata.*_10fusb302_pd* .rodata.*_14fusb302_driver* .rodata.*_8firmware7pd_task* .rodata.*_8microfft* .rodata.*_11qc_protocol* .rodata.*_21single_wire_protocols*);
    /* Page snapshots run only after the upper check. */
    *(.text.*_13firmware_core8snapshot* .text.*_8firmware6logger8snapshot* .text.*_8meter_ui6logger10draw_toast* .text.*_8meter_ui6record* .text.*_8meter_ui6values*);
    /* The charger's PD details and the ripple screen, moved here to free
     * main flash. Only the meter task draws them, also after that check. */
    *(.text.*_8firmware2pd7partner* .text.*_8meter_ui6ripple11draw_ripple*);
    . = ALIGN(4);
    __eupper = .;
    /* Logger builds reserve the erase sectors starting at LOGGER_UPPER_END. */
    ASSERT(!DEFINED(__logger_image) || __eupper <= 0x64000,
           "upper region overlaps charging log sectors");
  } > UPPER
} INSERT BEFORE .text;
