/* Memory layout for the Forerunner 245 main image (skeleton).
 *
 * FLASH: the 0x02bd main image is linked at base 0x00003000 (C1, #43; evidence in
 * docs/re/02bd-header.md). The reset handler sits at image offset 0x1f0, which is
 * physical 0x31f0. The region's stock length is 0x4d8000 bytes, so the length
 * here keeps the end at 0x4d8000. UNVERIFIED ON HARDWARE.
 *
 * The Kinetis flash configuration field is NOT in this image. It lives in the
 * bootloader, in the first 0x3000 bytes, which the 0x02bd update does not replace.
 * Physical 0x400 is inside this image's code, so the image must not place an FCF
 * there. See crates/fw/README.md.
 *
 * RAM: the stock initial stack pointer is 0x2001b330 (docs/plan.md). The RAM
 * window is taken to end there, so the stack starts at the top of RAM and
 * cortex-m-rt's _stack_start equals the stock SP. The start of RAM is an
 * assumption, not confirmed by hardware (Phase 0). */
MEMORY
{
  FLASH (rx)  : ORIGIN = 0x00003000, LENGTH = 0x004D8000 - 0x00003000
  RAM   (rwx) : ORIGIN = 0x20000000, LENGTH = 0x0001B330
}
