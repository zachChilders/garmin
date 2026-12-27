//! Load-base finder by string-pointer scoring.
//!
//! For a candidate base `B`, a string at image offset `o` is a hit when the 32-bit word
//! `o + B` appears at some aligned offset in the image. A pointer table into the image is what
//! a linker produces, so the base that makes the most string pointers appear wins. The score is
//! a count of hits, not a proof. Words that happen to match are counted too.
//!
//! This replaces the vector-table test in `docs/re/02bd-header.md` (R2). That test could not
//! tell base 0 from base `0x3000`, because the table words fall inside both images.

use std::collections::HashSet;

use crate::{strings, Image};

/// Minimum string length used for scoring, in bytes.
const MIN_STRING: usize = 6;

/// Candidate bases tried by [`cmd_base`]: multiples of `0x100` up to `0x10000`.
pub fn candidates() -> impl Iterator<Item = u32> {
    (0..=0x1_0000u32).step_by(0x100)
}

/// Every aligned little-endian word in the image, as a set.
fn word_set(image: &Image) -> HashSet<u32> {
    image
        .bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect()
}

/// Image offsets of the printable strings used for scoring.
fn string_offsets(image: &Image) -> Vec<u32> {
    strings(image, MIN_STRING, false)
        .into_iter()
        .map(|(addr, _)| addr - image.base)
        .collect()
}

/// Scores one candidate base: the number of string offsets `o` for which `o + base` is a word
/// in the image. `words` and `offsets` come from [`word_set`] and [`string_offsets`].
fn score_with(words: &HashSet<u32>, offsets: &[u32], base: u32) -> usize {
    offsets
        .iter()
        .filter(|&&o| o.checked_add(base).is_some_and(|t| words.contains(&t)))
        .count()
}

/// Scores one base for `image`. Used by the tests; the subcommand scores all bases at once.
#[cfg(test)]
fn score(image: &Image, base: u32) -> usize {
    score_with(&word_set(image), &string_offsets(image), base)
}

/// `base`: print the top candidate bases and the scores for 0 and `0x3000`.
pub fn cmd_base(image: &Image) -> Result<(), String> {
    let words = word_set(image);
    let offsets = string_offsets(image);
    let mut scored: Vec<(u32, usize)> = candidates()
        .map(|b| (b, score_with(&words, &offsets, b)))
        .collect();
    scored.sort_by_key(|&(base, s)| (std::cmp::Reverse(s), base));
    println!("strings scored: {} (min {MIN_STRING} bytes)", offsets.len());
    println!("== Top candidate bases ==");
    for (base, s) in scored.iter().take(10) {
        println!("  0x{base:08x}  {s} hits");
    }
    let at = |b: u32| score_with(&words, &offsets, b);
    println!("score(0x00000000) = {}", at(0));
    println!("score(0x00003000) = {}", at(0x3000));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scores_count_string_pointers_at_the_candidate_base() {
        // Two strings at offsets 0x10 and 0x40 (region bytes below), and a table at 0x80 that
        // holds 0x3010 and 0x3040 (the strings at base 0x3000).
        let mut bytes = vec![0u8; 0x100];
        bytes[0x10..0x17].copy_from_slice(b"hellohi");
        bytes[0x40..0x47].copy_from_slice(b"worldxy");
        bytes[0x80..0x84].copy_from_slice(&0x3010u32.to_le_bytes());
        bytes[0x84..0x88].copy_from_slice(&0x3040u32.to_le_bytes());
        let image = Image { base: 0, bytes };
        assert_eq!(score(&image, 0x3000), 2);
        assert_eq!(score(&image, 0), 0);
    }

    #[test]
    fn candidates_include_the_reported_base() {
        assert!(candidates().any(|b| b == 0x3000));
        assert!(candidates().any(|b| b == 0));
    }

    /// Fixture-gated: on the stock 0x02bd region, base 0x3000 beats base 0.
    #[test]
    fn fixture_region_scores_0x3000_above_base_zero() {
        let Some(dir) = std::env::var_os("GCD_FIXTURES_DIR") else {
            return;
        };
        let image = crate::load_region(std::path::Path::new(&dir), 0x02bd, 0).unwrap();
        let words = word_set(&image);
        let offsets = string_offsets(&image);
        let at_3000 = score_with(&words, &offsets, 0x3000);
        let at_0 = score_with(&words, &offsets, 0);
        assert!(
            at_3000 > at_0,
            "score(0x3000) = {at_3000}, score(0) = {at_0}"
        );
        let best = candidates()
            .max_by_key(|&b| (score_with(&words, &offsets, b), std::cmp::Reverse(b)))
            .unwrap();
        assert_eq!(best, 0x3000, "winning candidate base");
    }
}
