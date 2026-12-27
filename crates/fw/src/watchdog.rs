//! Watchdog timeout math, fault-frame decoding and fault-record encoding.
//!
//! UNVERIFIED ON HARDWARE. This is pure logic. It has no register access, so
//! it builds and tests on the host. The target glue that writes the watchdog
//! registers, and the HardFault handler that stores a record and resets, come
//! after `fr245-pac` is generated (owner checkpoint C-P3-1). Nothing here has
//! run on a watch.
//!
//! `dead_code` is allowed because the target glue that calls these functions
//! is not written yet.

#![allow(dead_code)]

/// Why a watchdog reload value could not be computed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The clock, prescaler or timeout is zero.
    InvalidArgument,
    /// The timeout is shorter than one tick of the counter.
    TooShort,
    /// The timeout needs more ticks than the counter can hold.
    TooLong,
}

/// Counter ticks for a timeout of `timeout_ms`, when the counter runs at
/// `clock_hz / prescale`. The result must fit in `max_reload`.
///
/// Arithmetic is done in `u64`, so no input can overflow.
pub fn reload_for_timeout(
    clock_hz: u32,
    prescale: u32,
    timeout_ms: u32,
    max_reload: u32,
) -> Result<u32, Error> {
    if clock_hz == 0 || prescale == 0 || timeout_ms == 0 {
        return Err(Error::InvalidArgument);
    }
    let ticks = u64::from(clock_hz) * u64::from(timeout_ms) / (u64::from(prescale) * 1000);
    if ticks == 0 {
        return Err(Error::TooShort);
    }
    let ticks = u32::try_from(ticks).map_err(|_| Error::TooLong)?;
    if ticks > max_reload {
        return Err(Error::TooLong);
    }
    Ok(ticks)
}

/// The eight words the Cortex-M exception entry pushes: r0, r1, r2, r3, r12,
/// lr, pc, xPSR. Only the three that matter for a fault record are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub lr: u32,
    pub pc: u32,
    pub xpsr: u32,
}

impl Frame {
    /// Reads the frame from its eight stacked words, in stack order.
    pub fn from_stacked(words: &[u32; 8]) -> Self {
        Frame {
            lr: words[5],
            pc: words[6],
            xpsr: words[7],
        }
    }
}

/// What raised the fault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    HardFault = 1,
    Panic = 2,
    UnexpectedIrq = 3,
}

impl Kind {
    fn from_word(word: u32) -> Option<Self> {
        match word {
            1 => Some(Kind::HardFault),
            2 => Some(Kind::Panic),
            3 => Some(Kind::UnexpectedIrq),
            _ => None,
        }
    }
}

/// A fault captured for the next boot to report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    pub kind: Kind,
    pub frame: Frame,
    /// Counts faults since the last clean boot, so a reader can tell
    /// two records apart.
    pub sequence: u32,
}

/// Marks the start of a record. Chosen so an erased or random RAM word is
/// unlikely to match.
pub const MAGIC: u32 = 0xFA17_C0DE;

/// Words in an encoded record: magic, kind, lr, pc, xpsr, sequence, checksum.
pub const RECORD_WORDS: usize = 7;

fn checksum(words: &[u32]) -> u32 {
    words.iter().fold(0u32, |acc, &w| acc.rotate_left(5) ^ w)
}

/// Encodes a record as `RECORD_WORDS` words, with a checksum last.
pub fn encode(record: &Record) -> [u32; RECORD_WORDS] {
    let mut words = [
        MAGIC,
        record.kind as u32,
        record.frame.lr,
        record.frame.pc,
        record.frame.xpsr,
        record.sequence,
        0,
    ];
    words[RECORD_WORDS - 1] = checksum(&words[..RECORD_WORDS - 1]);
    words
}

/// Decodes a record. Returns `None` for a wrong length, a wrong magic word,
/// an unknown kind, or a checksum mismatch. It never panics.
pub fn decode(words: &[u32]) -> Option<Record> {
    if words.len() != RECORD_WORDS || words[0] != MAGIC {
        return None;
    }
    if checksum(&words[..RECORD_WORDS - 1]) != words[RECORD_WORDS - 1] {
        return None;
    }
    Some(Record {
        kind: Kind::from_word(words[1])?,
        frame: Frame {
            lr: words[2],
            pc: words[3],
            xpsr: words[4],
        },
        sequence: words[5],
    })
}

/// Whether a fault should reset the chip. All fault kinds do: the firmware has
/// no safe state to continue in until the watch is power-cycled or reset.
pub fn resets(kind: Kind) -> bool {
    matches!(kind, Kind::HardFault | Kind::Panic | Kind::UnexpectedIrq)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reload_for_one_second_at_32768_hz_without_prescale() {
        // 32768 Hz, prescale 1, 1000 ms: 32768 ticks.
        assert_eq!(reload_for_timeout(32_768, 1, 1000, u32::MAX), Ok(32_768));
    }

    #[test]
    fn prescale_divides_the_tick_count() {
        // 48 MHz with prescale 256 and 100 ms: 48e6 * 0.1 / 256 = 18750.
        assert_eq!(
            reload_for_timeout(48_000_000, 256, 100, u32::MAX),
            Ok(18_750)
        );
    }

    #[test]
    fn rejects_zero_inputs() {
        assert_eq!(
            reload_for_timeout(0, 1, 1, u32::MAX),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            reload_for_timeout(1, 0, 1, u32::MAX),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            reload_for_timeout(1, 1, 0, u32::MAX),
            Err(Error::InvalidArgument)
        );
    }

    #[test]
    fn too_short_and_too_long_are_errors() {
        // 1 kHz with 1 ms is 1 tick; 0.5 ms is 0.
        assert_eq!(reload_for_timeout(1000, 1, 1, u32::MAX), Ok(1));
        assert_eq!(
            reload_for_timeout(1000, 2, 1, u32::MAX),
            Err(Error::TooShort)
        );
        assert_eq!(
            reload_for_timeout(1_000_000, 1, 1000, 999_999),
            Err(Error::TooLong)
        );
    }

    #[test]
    fn large_inputs_do_not_overflow() {
        // Max clock and max timeout fit in u64; the result is clamped by max_reload.
        assert_eq!(
            reload_for_timeout(u32::MAX, 1, u32::MAX, u32::MAX),
            Err(Error::TooLong)
        );
    }

    #[test]
    fn frame_fields_come_from_the_stacked_words() {
        let stacked = [10, 11, 12, 13, 14, 0x0800_1234, 0x0000_4568, 0x0100_0000];
        let f = Frame::from_stacked(&stacked);
        assert_eq!(f.lr, 0x0800_1234);
        assert_eq!(f.pc, 0x0000_4568);
        assert_eq!(f.xpsr, 0x0100_0000);
    }

    fn sample() -> Record {
        Record {
            kind: Kind::HardFault,
            frame: Frame {
                lr: 0x0000_1001,
                pc: 0x0000_31F0,
                xpsr: 0x2100_0000,
            },
            sequence: 7,
        }
    }

    #[test]
    fn record_round_trips() {
        let words = encode(&sample());
        assert_eq!(decode(&words), Some(sample()));
    }

    #[test]
    fn corrupting_any_word_is_caught() {
        let words = encode(&sample());
        for i in 0..RECORD_WORDS {
            let mut bad = words;
            bad[i] ^= 1;
            assert_eq!(decode(&bad), None, "flip at word {i} was not caught");
        }
    }

    #[test]
    fn wrong_length_and_magic_are_rejected() {
        let words = encode(&sample());
        assert_eq!(decode(&words[..RECORD_WORDS - 1]), None);
        assert_eq!(decode(&[]), None);
        let mut erased = [0xFFFF_FFFFu32; RECORD_WORDS];
        assert_eq!(decode(&erased), None);
        erased[0] = MAGIC;
        assert_eq!(decode(&erased), None);
    }

    #[test]
    fn every_fault_kind_resets() {
        assert!(resets(Kind::HardFault));
        assert!(resets(Kind::Panic));
        assert!(resets(Kind::UnexpectedIrq));
    }
}
