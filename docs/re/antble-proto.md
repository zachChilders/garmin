# RE notes: host to ANT/BLE radio framing (P4-4)

**UNVERIFIED ON HARDWARE.** Nothing here has been captured from the real host link.
Every framing constant below is marked **confirmed** (seen in the firmware) or
**inferred** (from a public specification, not shown on this link).

## Evidence used

- Firmware: `Forerunner245_ANTBLE_615.gcd`, region `0x0401` (the ANT/BLE radio image,
  not the main image). Its printable strings were searched with a grep over the
  dumped region, for transport, framing and ANT terms.
- Main image: `docs/re/subsystems.md` (R3) found the BLE and ANT modules, but no framing.

## What the strings show

| Item | Result | Status |
|---|---|---|
| WICED Bluetooth stack | `wiced_bt_avrc_ct_*` symbols, present | confirmed |
| HCI | the string `hci` appears, but only inside binary byte runs (not a clean term) | not confirmed (byte noise) |
| UART link to the radio | `.../wireless-com/bluetooth/cyw/hwm_wiced_uart_remote.c` | confirmed (source path) |
| ANT message framing | no sync byte, no message-ID table, no channel-message strings | not found |
| ANT errors | `ANT_INVALID_POWER_CONFIG` (one string) | confirmed (name only) |

The ANT/BLE image does not contain ANT message framing. So the ANT frame in
`crates/antble-proto/src/ant.rs` comes from the public ANT message protocol.
The radio part number CYW20719 is **operator-supplied**, from the teardown note in
the F0 task spec ("CYW20719 is the BLE/ANT radio"). The image shows only a `cyw`
path, so the part number is not confirmed. The UART link is confirmed only as a
source path. The HCI transport in `h4.rs` is the public H4 framing, chosen because
the `hwm_wiced_uart_remote.c` path suggests a UART HCI link. That choice is not
confirmed.

## The two framings

### ANT message frame (`crates/antble-proto/src/ant.rs`)

| Field | Value | Status |
|---|---|---|
| Sync byte | `0xA4` | inferred (public ANT spec) |
| Length | one byte, payload length, max 255 | inferred (public ANT spec) |
| Message ID | one byte | inferred (public ANT spec) |
| Checksum | XOR of all earlier bytes, sync included | inferred (public ANT spec) |

Test vector: Reset System (ID `0x4A`, payload `00`) is `A4 01 4A 00 EF`. This is from
the public ANT spec, and the test checks it.

### HCI H4 transport (`crates/antble-proto/src/h4.rs`)

| Field | Value | Status |
|---|---|---|
| Indicators | command `0x01`, ACL `0x02`, SCO `0x03`, event `0x04` | inferred (public Bluetooth core spec) |
| Command header | opcode (2, LE), parameter length (1) | inferred (public spec) |
| ACL header | handle (2, LE), data length (2, LE) | inferred (public spec) |
| SCO header | handle (2, LE), data length (1) | inferred (public spec) |
| Event header | event code (1), parameter length (1) | inferred (public spec) |

Test vectors (from the public spec): HCI_Reset `01 03 0C 00`, and the Command
Complete event for it `04 0E 04 01 03 0C 00`.

The UART link itself is **confirmed** to exist (the source path). Whether it carries
H4 at a given baud rate, and whether ANT traffic shares it, is **not confirmed**.

## What is not known

- Whether the host link carries H4 framing, a vendor wrapper, or something else.
- Whether ANT messages cross this link at all, or are handled inside the radio firmware.
- The baud rate, flow control and frame boundaries on the wire.

## Checkpoint

C-P4-4 in `docs/checkpoints.md`. The owner taps the host-to-radio UART on the spare
watch and captures a few seconds of traffic outside the repo. Then the owner
checks the first bytes of each frame against H4 indicators, `0xA4`, and the HCI
reset bytes. The owner writes the result here and corrects the table above.

## Reproduce the evidence

```sh
mkdir -p target/antble
cargo run -q -p gcd-cli -- dump "$GCD_FIXTURES_DIR/Forerunner245_ANTBLE_615.gcd" target/antble/x
grep -a -o -E "[ -~]{5,}" target/antble/x_0401_d.bin | grep -i -E "hci|uart|wiced|ANT_"
```
