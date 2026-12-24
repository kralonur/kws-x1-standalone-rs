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
   * initial stack pointer is strictly inside SRAM1. The 64.8 KiB frame buffer
   * plus stack fit comfortably; SRAM3 is left untouched.
   */
  RAM : ORIGIN = 0x1FFF9000, LENGTH = 0x15F00
  /* SRAM2 (64 KiB) holds only the 64.8 KiB frame buffer, so .bss shrinks and
   * the stack at the top of RAM gets ~72 KiB instead of ~7.9 KiB (the deepest
   * PD paths overflowed into the timer queue; see docs/SAFETY.md). SRAM1 and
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

/* cortex-m-rt takes these from the location counter after .uninit, which is
 * now in SRAM2: keep the stack (and the unused heap start) in RAM. */
_stack_end = __euninit;
__sheap = __euninit;

/* The PD stack, protocol crates and FFT tables (selected by their v0
 * crate/module roots in per-symbol section names) run from the upper region.
 * Only FFT tables belong here: keeping FFT code in main leaves room for PD
 * below the charging log. Inserted before .text to claim these sections first. Nothing
 * may call into it until startup has checked the installed region (`upper.rs`).
 */
SECTIONS
{
  .upper : ALIGN(4)
  {
    __supper = .;
    *(.text.*_10pd_inspect* .text.*_11pd_protocol* .text.*_7pd_sink* .text.*_10pd_message* .text.*_6pd_phy* .text.*_10fusb302_pd* .text.*_14fusb302_driver* .text.*_8firmware7pd_task* .text.*_11qc_protocol* .text.*_21single_wire_protocols*);
    *(.rodata.*_10pd_inspect* .rodata.*_11pd_protocol* .rodata.*_7pd_sink* .rodata.*_10pd_message* .rodata.*_6pd_phy* .rodata.*_10fusb302_pd* .rodata.*_14fusb302_driver* .rodata.*_8firmware7pd_task* .rodata.*_8microfft* .rodata.*_11qc_protocol* .rodata.*_21single_wire_protocols*);
    /* Single-wire sessions run only in the line task, after the upper check. */
    *(.text.*_8firmware17single_wire_drive*7Session*);
    /* The PD task alone ends a session with this. */
    *(.text.*_8firmware8pd_trial6settle*);
    /* These logger RX entry points are called only by the verified upper PD task. */
    *(.text.*_8firmware6logger9pd_packet* .text.*_8firmware6logger10pd_stopped*);
    /* Recording, page snapshots and the button task run only after the upper
     * check; the export boot only decompresses. */
    *(.text.*_13firmware_core8snapshot* .text.*_8firmware6logger8snapshot* .text.*_8meter_ui6logger10draw_toast* .text.*_8meter_ui6record* .text.*_8meter_ui6values*);
    *(.text.*_13firmware_core12charging_log4seal* .text.*_13firmware_core12charging_log10block_tail* .text.*_13firmware_core12charging_log13snapshot_tail* .text.*_10heatshrink7encoder* .text.*_13firmware_core7buttons*10Navigation5chord* .text.*_13firmware_core7buttons*10Navigation4step* .text.*_13firmware_core7buttons*10Navigation10finish_afc* .text.*_13firmware_core7buttons*10Navigation10finish_scp* .text.*_13firmware_core7buttons*10Navigation11finish_scan* .text.*_13firmware_core7buttons*10Navigation10skip_to_pd*);
    . = ALIGN(4);
    __eupper = .;
    /* Logger builds reserve the erase sectors starting at LOGGER_UPPER_END. */
    ASSERT(!DEFINED(__logger_image) || __eupper <= 0x64000,
           "upper region overlaps charging log sectors");
  } > UPPER
} INSERT BEFORE .text;
