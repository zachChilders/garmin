/* Memory layout for the Forerunner 245 main image (skeleton).
 *
 * FLASH: the main image is linked at base 0x00000000 (docs/re/02bd-header.md),
 * and the region is 0x4d8000 bytes long (the stock 0x02bd region).
 *
 * RAM: the stock initial stack pointer is 0x2001b330 (docs/plan.md). The RAM
 * window is taken to end there, so the stack starts at the top of RAM and
 * cortex-m-rt's _stack_start equals the stock SP. The start of RAM is an
 * assumption, not confirmed by hardware (Phase 0). */
MEMORY
{
  FLASH (rx)  : ORIGIN = 0x00000000, LENGTH = 0x004D8000
  RAM   (rwx) : ORIGIN = 0x20000000, LENGTH = 0x0001B330
}
