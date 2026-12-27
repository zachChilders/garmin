//! Write policy and block routing for USB mass storage. `no_std`, no hardware access.
//!
//! UNVERIFIED ON HARDWARE. Nothing here touches a USB controller or flash. The policy is
//! host-tested logic. The default policy is read-only: a write is allowed only when its whole
//! block range lies inside an explicit allowlist entry and outside every protected range.
//!
//! The protected ranges are the do-not-erase list from `docs/re/flash-map.md`. Their addresses
//! are unknown or unconfirmed, so callers must pass them in. An empty protected list does not
//! mean nothing is protected; it means the caller has not mapped anything yet.

#![no_std]

/// A run of logical blocks, `start` inclusive, `count` blocks long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub start: u32,
    pub count: u32,
}

impl Range {
    pub const fn new(start: u32, count: u32) -> Self {
        Range { start, count }
    }

    /// One past the last block, or `None` if the range overflows `u32`.
    pub fn end(&self) -> Option<u32> {
        self.start.checked_add(self.count)
    }

    /// True if `other` lies entirely inside `self`. An empty `other` is contained by nothing.
    pub fn contains(&self, other: &Range) -> bool {
        if other.count == 0 {
            return false;
        }
        match (self.end(), other.end()) {
            (Some(end), Some(other_end)) => other.start >= self.start && other_end <= end,
            _ => false,
        }
    }

    /// True if the two ranges share at least one block. Overflowing ranges count as overlapping,
    /// so the check fails closed.
    pub fn overlaps(&self, other: &Range) -> bool {
        match (self.end(), other.end()) {
            (Some(end), Some(other_end)) => {
                self.count > 0 && other.count > 0 && self.start < other_end && other.start < end
            }
            _ => true,
        }
    }
}

/// Why a write was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denied {
    /// Zero blocks, or the range overflows.
    BadRange,
    /// No allowlist entry covers the whole range.
    NotAllowed,
    /// The range overlaps a protected range.
    Protected,
}

/// The write policy: explicit allowlist, protected ranges, read-only by default.
#[derive(Debug, Clone, Copy)]
pub struct Policy<'a> {
    allow: &'a [Range],
    protect: &'a [Range],
}

impl<'a> Policy<'a> {
    /// Nothing is writable.
    pub const fn read_only() -> Self {
        Policy {
            allow: &[],
            protect: &[],
        }
    }

    /// Writes allowed only inside `allow`, and never inside `protect`.
    pub const fn new(allow: &'a [Range], protect: &'a [Range]) -> Self {
        Policy { allow, protect }
    }

    /// Checks a write of `range`. Protected ranges are checked first, so they win over the allowlist.
    pub fn check_write(&self, range: Range) -> Result<(), Denied> {
        if range.count == 0 || range.end().is_none() {
            return Err(Denied::BadRange);
        }
        if self.protect.iter().any(|p| p.overlaps(&range)) {
            return Err(Denied::Protected);
        }
        if self.allow.iter().any(|a| a.contains(&range)) {
            Ok(())
        } else {
            Err(Denied::NotAllowed)
        }
    }
}

/// Block storage that the mass-storage layer reads and writes. Implementations are added per target.
pub trait Storage {
    type Error;

    /// Number of logical blocks the device presents.
    fn block_count(&self) -> u32;

    /// Reads `buf.len() / block_size` blocks starting at `lba`.
    fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), Self::Error>;

    /// Writes blocks starting at `lba`. Called only after the policy has allowed the range.
    fn write(&mut self, lba: u32, buf: &[u8]) -> Result<(), Self::Error>;
}

/// Errors from the routed layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error<E> {
    /// The policy refused the write.
    Denied(Denied),
    /// The storage implementation failed.
    Storage(E),
}

/// Routes reads to storage and writes through the policy.
pub struct Msc<'a, S: Storage> {
    storage: S,
    policy: Policy<'a>,
    block_size: usize,
}

impl<'a, S: Storage> Msc<'a, S> {
    pub fn new(storage: S, policy: Policy<'a>, block_size: usize) -> Self {
        Msc {
            storage,
            policy,
            block_size,
        }
    }

    pub fn block_count(&self) -> u32 {
        self.storage.block_count()
    }

    /// The underlying storage, for inspection in tests and bring-up. Writes must still go through [`Msc::write`].
    pub fn storage(&self) -> &S {
        &self.storage
    }

    /// Reads blocks. Reads are not policed; the host may read anything the device presents.
    pub fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), Error<S::Error>> {
        self.storage.read(lba, buf).map_err(Error::Storage)
    }

    /// Writes blocks, but only if the policy allows the whole range.
    pub fn write(&mut self, lba: u32, buf: &[u8]) -> Result<(), Error<S::Error>> {
        let count = buf.len().checked_div(self.block_size).unwrap_or(0);
        let count = u32::try_from(count).unwrap_or(u32::MAX);
        if !buf.len().is_multiple_of(self.block_size.max(1)) {
            return Err(Error::Denied(Denied::BadRange));
        }
        self.policy
            .check_write(Range::new(lba, count))
            .map_err(Error::Denied)?;
        self.storage.write(lba, buf).map_err(Error::Storage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_policy_refuses_every_write() {
        let p = Policy::read_only();
        assert_eq!(p.check_write(Range::new(0, 1)), Err(Denied::NotAllowed));
    }

    #[test]
    fn write_inside_allowlist_is_allowed() {
        let allow = [Range::new(100, 10)];
        let p = Policy::new(&allow, &[]);
        assert_eq!(p.check_write(Range::new(100, 10)), Ok(()));
        assert_eq!(p.check_write(Range::new(104, 2)), Ok(()));
    }

    #[test]
    fn write_crossing_the_allowlist_edge_is_refused() {
        let allow = [Range::new(100, 10)];
        let p = Policy::new(&allow, &[]);
        assert_eq!(p.check_write(Range::new(109, 2)), Err(Denied::NotAllowed));
        assert_eq!(p.check_write(Range::new(99, 2)), Err(Denied::NotAllowed));
    }

    #[test]
    fn protected_range_wins_over_allowlist() {
        let allow = [Range::new(0, 1000)];
        let protect = [Range::new(500, 10)];
        let p = Policy::new(&allow, &protect);
        assert_eq!(p.check_write(Range::new(495, 10)), Err(Denied::Protected));
        assert_eq!(p.check_write(Range::new(0, 100)), Ok(()));
    }

    #[test]
    fn zero_count_and_overflow_are_refused() {
        let allow = [Range::new(0, u32::MAX)];
        let p = Policy::new(&allow, &[]);
        assert_eq!(p.check_write(Range::new(5, 0)), Err(Denied::BadRange));
        assert_eq!(
            p.check_write(Range::new(u32::MAX, 2)),
            Err(Denied::BadRange)
        );
    }

    #[test]
    fn overlap_is_exact_and_fails_closed_on_overflow() {
        assert!(Range::new(0, 1).overlaps(&Range::new(0, 1)));
        assert!(!Range::new(0, 1).overlaps(&Range::new(1, 1)));
        assert!(!Range::new(0, 0).overlaps(&Range::new(0, 1)));
        let big = Range::new(u32::MAX - 1, 5);
        assert!(big.overlaps(&Range::new(0, 1)));
    }

    struct Ram {
        blocks: [u8; 8],
        writes: u32,
    }

    impl Storage for Ram {
        type Error = ();
        fn block_count(&self) -> u32 {
            2
        }
        fn read(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), ()> {
            let start = (lba as usize) * 4;
            buf.copy_from_slice(self.blocks.get(start..start + buf.len()).ok_or(())?);
            Ok(())
        }
        fn write(&mut self, lba: u32, buf: &[u8]) -> Result<(), ()> {
            let start = (lba as usize) * 4;
            self.blocks
                .get_mut(start..start + buf.len())
                .ok_or(())?
                .copy_from_slice(buf);
            self.writes += 1;
            Ok(())
        }
    }

    #[test]
    fn refused_writes_never_reach_storage() {
        // Protected block 1, allowed blocks 0..4, and a read-only test with no allowlist at all.
        let allow = [Range::new(0, 4)];
        let protect = [Range::new(1, 1)];
        let mut msc = Msc::new(
            Ram {
                blocks: [7; 8],
                writes: 0,
            },
            Policy::new(&allow, &protect),
            4,
        );
        // Protected: overlaps an allowed range, but the protected range wins.
        assert_eq!(
            msc.write(1, &[1, 2, 3, 4]),
            Err(Error::Denied(Denied::Protected))
        );
        // Not allowed: block 9 is outside the allowlist.
        assert_eq!(
            msc.write(9, &[1, 2, 3, 4]),
            Err(Error::Denied(Denied::NotAllowed))
        );
        // Bad range: a partial block.
        assert_eq!(
            msc.write(0, &[1, 2, 3]),
            Err(Error::Denied(Denied::BadRange))
        );
        // None of the refused writes reached storage, and the data is unchanged.
        assert_eq!(msc.storage().writes, 0);
        let mut out = [0u8; 8];
        msc.read(0, &mut out[..4]).unwrap();
        msc.read(1, &mut out[4..]).unwrap();
        assert_eq!(out, [7; 8]);

        // The same policy with no allowlist refuses everything, including the default case.
        let mut ro = Msc::new(
            Ram {
                blocks: [7; 8],
                writes: 0,
            },
            Policy::read_only(),
            4,
        );
        assert_eq!(
            ro.write(0, &[1, 2, 3, 4]),
            Err(Error::Denied(Denied::NotAllowed))
        );
        assert_eq!(ro.storage().writes, 0);
    }

    #[test]
    fn msc_writes_only_when_allowed_and_reads_always_work() {
        let allow = [Range::new(1, 1)];
        let mut msc = Msc::new(
            Ram {
                blocks: [7; 8],
                writes: 0,
            },
            Policy::new(&allow, &[]),
            4,
        );
        assert_eq!(
            msc.write(0, &[1, 2, 3, 4]),
            Err(Error::Denied(Denied::NotAllowed))
        );
        assert_eq!(msc.write(1, &[9, 9, 9, 9]), Ok(()));
        let mut out = [0u8; 4];
        assert_eq!(msc.read(1, &mut out), Ok(()));
        assert_eq!(out, [9, 9, 9, 9]);
    }

    #[test]
    fn msc_rejects_a_partial_block_write() {
        let allow = [Range::new(0, 2)];
        let mut msc = Msc::new(
            Ram {
                blocks: [0; 8],
                writes: 0,
            },
            Policy::new(&allow, &[]),
            4,
        );
        assert_eq!(
            msc.write(0, &[1, 2, 3]),
            Err(Error::Denied(Denied::BadRange))
        );
    }
}
