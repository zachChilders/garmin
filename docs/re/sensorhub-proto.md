# Host to sensor-hub protocol (P4-3)

**Status: UNVERIFIED ON HARDWARE.** The frame layout in `crates/sensorhub-proto` is an
inference. It is not confirmed by a captured frame or by a code analysis of the comm layer.

## What the firmware strings show (confirmed as strings)

Searched in the stock main image (region `0x02bd`) and the stock sensor-hub image
(`Forerunner245_SensorHub_1804.gcd`, region `0x0401`). Offsets are into the region.

| Evidence | Where | What it tells us |
|---|---|---|
| `BMX/host`, `BMX/sensor-hub`, `BMX/simulator` | main image, around `0x22d344`-`0x22d360` | A common comm layer (BMX) with a host side and a sensor-hub side |
| `..\..\..\BMX\comm\bmx_comm.c` | main image, `0x22d510` | The comm layer's source file |
| `BMX main`, `bmx_main_workq`, `bmx_main_msg_cnt_smphr` | main image, `0x22cea4`-`0x22cf78` | A main-side work queue, and a message counter with a semaphore |
| `bmx_resp_workq_item` | main image, `0x415c67` | A response work item |
| `Illegal Frame Error` | main image, `0x3d1258` | The host reports malformed frames by name |
| `BMX/sensor-hub:` | sensor-hub image, `0x0535e0` | The sensor-hub side uses the same tag |

The strings do not show the frame format, the sync byte, the length width, the type values, or
the checksum. A search of both images for common framing words found nothing more.

## What is inferred (not confirmed)

Every field in `crates/sensorhub-proto/src/lib.rs`:

- Sync byte `0xA5`.
- Length: 2 bytes, little-endian, payload only.
- Type: 1 byte, not mapped to names.
- Checksum: CRC-16/CCITT-FALSE over type and payload, little-endian.
- Maximum payload 512 bytes.

The codec is a parametric shape for those inferences, with host tests for round trip, bad sync,
short input, bad CRC, oversized length, output size, and no panic on short or odd inputs. Passing
those tests shows the codec is self-consistent. It does not show that the sensor hub speaks this
framing.

## What was not done

- A code analysis of the BMX comm functions (send and receive paths) to recover the framing. That
  needs the comm functions identified first, which this pass did not do.
- A message-type map. None of the types has a confirmed meaning.
- Any hardware check.

## Check (no hardware)

```sh
cargo test -p sensorhub-proto
```

## Owner-run capture (checkpoint C-P4-3)

Captures one frame from the real host-to-sensor-hub link on the spare watch, to confirm or correct
every inferred field above. See `docs/checkpoints.md`.
