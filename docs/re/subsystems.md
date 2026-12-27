# RE notes: subsystem map from strings (0x02bd)

Source: region `0x02bd` of `Forerunner245_1370.gcd`, 5 079 040 bytes, treated as
loaded at base `0x00000000` (see `02bd-header.md`).
Tool: `tools/re` (`fr245-re --region 0x02bd --base 0 strings --min 6` and
`pools --cap 100000 --sites 16`). Output was kept in a git-ignored folder and is
not committed. Quotes below are short strings and paths only.

## How the map was built

- The strings pass found 4 917 printable strings of 6+ bytes.
- Subsystems come from the source paths the firmware embeds in its assert and
  log strings (for example `..\..\..\BTM\smart-core\btm_connection_state.c`),
  plus symbol names such as `&usb_mngr_workq_item`. The top-level directory of
  a path names the module.
- **Literal-pool xrefs did not reach these anchors.** The pools pass lists
  5 671 values that point into the image, but only 6 of the 4 917 string
  addresses appear as pool values at all, and none of them is an anchor below.
  So for every anchor the referencing functions are **not located**. The
  strings are referenced some other way: PC-relative address computation
  (`adr`, `add rX, pc`), or data words in tables. `tools/re` does not follow
  either. See *Follow-ups*.

Module counts from the path strings (number of path strings per top-level
directory): CDP 72, TVM 48, WBL 28, FOC 20, SNS 18, HWM 12, ANT 12, WSCM 7,
NFM 7, TLG 6, FBT 6, UTL 5, TSK 5, TFS 5, HSA 5, BTM 5, and 1 to 2 each for
ULF, IOP, BTF, UNI, PSN, HAG, GES, BNS, BMX.

## Subsystems

Addresses are offsets in the image. "Referenced by" is **not found** unless
stated.

### RTOS and kernel (TSK, HWM)

- `0x00004e1e` `TSK\garmin-os\tsk_sem.c` (semaphores)
- `0x00002438` `TSK\garmin-os\rtl_cxa.c` (runtime, C++ support)
- `0x00001fc8` `TSK\garmin-os\mem\tsk_malloc.c: 151` (heap)
- Semaphore and queue symbols: `&pmic_smphr` `0x0000dee8`, `&usb_que_smphr` `0x00019808`, `&defrag_smphr` `0x003c54cb`.
- Referenced by: not found.

### Clock, DMA and platform (HWM, Kinetis path)

- `0x00011f9c` `HWM\...\processor\kinetis\k8x\hwm_clock.c`
- `0x00012220` `HWM\...\processor\kinetis\k8x\hwm_dma.c`, next to `DMA Fault` at `0x0001225c`
- `0x000148a8` `HWM\...\processor\kinetis\hwm_adc_kinetis.c: 146`
- The path `processor\kinetis\k8x` suggests an NXP Kinetis K8x family. **Unconfirmed**: verify with the SWD probe (Phase 0).
- Referenced by: not found.

### RTC and time (HWM, WBL, Toybox)

- `0x00006508` `HWM\...\kinetis\hwm_rtc.c: 142`
- `0x003e3db0` `Toybox.Time.getCurrentTime() RTC not valid (i.e. not set by trusted source, such as GPS)`
- Referenced by: not found.

### Power and charger (HWM battery, PMIC, CDP)

- `0x0000af38` `HWM\...\driver\battery\hwm_batt_nonvol.c: 67`
- `0x0000d88c` `&pmic_workq_item`, `0x0000e630` `&charger_request`, `0x0000e618` `&lock_charger_enable`, `0x0000e528` `&limit_charge_item`
- `0x002cea4c` `Charge State`, `0x002cea40` `Batt-Model`, `0x002ceb4c` `Low Power-ECM`
- `0x00266fb3` `CDP\cdp_pg_charging.c: 180` (charging page)
- Referenced by: not found.

### USB (HWM USB manager)

- `0x0001d814` `HWM\...\service\usb-manager\hwm_usb_manager.c`
- `0x0002084c` `&usb_mngr_workq_item`, `0x00019818` `&HWM_usb_main_workq`
- `0x0036e5fc` `&usb_disconnect_workq_item`
- `0x00442560` `Mass Storage`, `0x00442838` `Use mass storage?`, `0x003706b0` `MassStorageMode`
- `0x00068bc4` `software update condition not met, in mass storage mode`
- Referenced by: not found.

### Filesystem and storage (TFS, NFM, FFS)

- `0x0009f47c` `TFS\UFS\ufs_tfs_hndl.c` (flash file system handle)
- `0x0009ad00` `NFM\nfm_defrag.c` (defragmentation)
- `0x00001030` `Dir Sector: %lu`, `0x00001044` `FAT Sector: %lu`, `0x00001008` `FS errors fixed: %u`
- `0x000a226c` `tfs_fat_chkdsk failed vol_idx %u, result %d`
- `0x00305959` `CHKDSK Lost Clusters: %d`, `0x001ec904` `GDB %u defrag failed`
- `0x003187bf` `FOC\FPL\ffs_entry.c` with `0x003187e0` `No free FFS handles`
- `0x0009bcd0` `Unable to access flash`
- Referenced by: not found.

### BLE (BTM, WSCM, BTF)

- `0x000b4770` `BTM\smart-core\btm_smart_core_main.c: 113`
- `0x000af368` `BTM\smart-core\btm_connection_state.c: 68`
- `0x0041ced0` `WSCM\ble\wscm_ble_main.c: 144`, `0x0041c698` `WSCM\ble\wscm_ble_central_mgr.c: 429`
- `0x000c18df` `BTF\features\btf_sms_canned_list.c: 101`
- Referenced by: not found.

### ANT and ANT-FS (ANT)

- `0x000f4327` `ANT\ant_main.c: 297`
- `0x001adc98` `ANT\utl\channel-manager\ant_channel_manager.c: 54`
- `0x001a526b` `ANT\encryption\ant_encryption_manager.c: 84`
- `0x001a3ef3` `ANT\antfs\antfs_host\sensor_sw_update\ant_sensor_sw_update.c: 299`
- `0x0039eefc` `Cannot request the ANTFS page (0x43).`
- Referenced by: not found.

### Sensor hub (SNS, in the main image) and the processor link (IOP)

- `0x001e6224` `SNS\sns_main.c: 276`, with `&sns_main_workq` `0x001e6050`
- `0x000ec960` `SNS\accel\SNS_3axis_accel.cpp: 53`
- `0x000ed808` `SNS\mag\SNS_3axis_mag.cpp: 57`
- `0x000f2cdc` `SNS\wdr\sns_cadence.c: 332`
- `0x003711d7` `IOP\tiny-iop\iop_ble_com.c: 48`. The IOP path is an inter-processor link. Which chip is on the other end is **not confirmed** here.
- Referenced by: not found.

### GPS (HWM, PSN, WBL ephemeris)

- `0x00020834` `&HWM_main_gps_workq`, `0x00036310` `&gps_interrupt_workq_item`
- `0x001d32c4` `PSN\GPK_Source_Files\psn_track_run.c: 249`
- `0x00303a61` `CDP PSN notification GPS:%d`
- `0x001be544` GPS log header: `TTFF, Time (cmnd sent), Time (fix), Latitude (deg), Longitude (deg), Altitude (m), Total Sats, ...`
- `0x0040127c` `WBL\ephemeris\wbl_ephemeris_inject.c: 78`, `0x004001cc` `/ephemeris/cpe/sony`
- Referenced by: not found.

### Display and UI (CDP)

- The CDP directory has 72 path strings. Page modules include `0x00266230` `cdp_pg_calendar.c`, `0x002d111c` `cdp_pg_track_run.c` and `0x002a2d8b` `cdp_pg_setup.c`.
- `0x00444554` `Missed Call`, with 2 literal-pool loads at `0x0019c90c` and `0x0019c932`. This is the only UI string found with a pool xref, and it sits in the notification path, not the display driver.
- The display driver itself is **not found** from strings alone. Look for backlight and LCD symbols in the next pass.

### Other modules (not in the required list)

- TVM (48 paths): the Connect IQ-style VM, for example `0x003a1a28` `TVM\vm\tvm_Object.cpp`.
- WBL (28): wellness and phone-side features (livetrack, weather, sleep, do-not-disturb, pulse-ox).
- HSA (5): health snapshot, accelerometer and PPG logging.
- TLG (6): activity tracking.
- FOC and FTM (20): fitness activity and FIT file handling.
- A `hwm_wiced_workq` symbol at `0x00011618` names the WICED SDK, which is used with Wi-Fi and combo radio chips. Its meaning for this watch is **unclear**.

## Follow-ups

1. Extend `tools/re` to resolve PC-relative address computation (`adr`, `add rX, pc, #imm`) and to scan the image for aligned data words that equal a string address. Without this, no anchor above has a located referencing function.
2. Confirm the processor family (Kinetis K8x) with the SWD register snapshot in Phase 2.
3. Identify which chip the IOP link talks to.
