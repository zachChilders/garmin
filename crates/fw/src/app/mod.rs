//! First app loop: watch face, timekeeping and input, rendered to a framebuffer (P4-8).
//!
//! UNVERIFIED ON HARDWARE. Nothing here touches a register. The RTC and the
//! button pins sit behind the `Rtc` trait and `input::watch::sample`, and neither
//! has a real driver yet (C-P3-1: the PAC is still a stub).
//!
//! One step of the loop: read the buttons, apply the events to the face, then draw
//! the face for the current time into the framebuffer. If the RTC has no time, the
//! frame is left as it was.

pub mod calendar;
pub mod face;
pub mod font;
pub mod render;

use display::{Error, Framebuffer};
use input::{Buttons, Config};

pub use face::{Face, Screen};

/// Source of the current time. A real RTC implements this on the target. The
/// `NoRtc` stub is used until one exists.
pub trait Rtc {
    /// Unix seconds, or `None` if the clock has not been set.
    fn unix_seconds(&self) -> Option<i64>;
}

/// An RTC that never has a time. Used until the RTC driver exists.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoRtc;

impl Rtc for NoRtc {
    fn unix_seconds(&self) -> Option<i64> {
        None
    }
}

/// The app loop: button state, the face, and the local time offset.
#[derive(Debug)]
pub struct App {
    buttons: Buttons,
    face: Face,
    offset_s: i32,
}

impl App {
    /// A new app. `offset_s` is the local time offset from UTC, in seconds. It is
    /// a setting, not something the RTC reports.
    pub fn new(offset_s: i32) -> Self {
        App {
            buttons: Buttons::new(Config::default()),
            face: Face::new(),
            offset_s,
        }
    }

    /// The screen that is showing.
    pub fn screen(&self) -> Screen {
        self.face.screen()
    }

    /// One loop step. `now_ms` is a monotonic millisecond count and `raw_buttons` is
    /// the current button mask. Returns `true` if a frame was drawn.
    pub fn step(
        &mut self,
        now_ms: u32,
        raw_buttons: u8,
        rtc: &impl Rtc,
        fb: &mut Framebuffer<'_>,
    ) -> Result<bool, Error> {
        for event in self.buttons.update(now_ms, raw_buttons).iter() {
            self.face.on_event(event);
        }
        // No time, or a time whose year does not fit: keep the last frame.
        let local = rtc
            .unix_seconds()
            .and_then(|unix_s| calendar::split(unix_s, self.offset_s));
        match local {
            Some(local) => {
                self.face.render(&local, fb)?;
                Ok(true)
            }
            None => Ok(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use display::Geometry;

    struct FixedRtc(Option<i64>);

    impl Rtc for FixedRtc {
        fn unix_seconds(&self) -> Option<i64> {
            self.0
        }
    }

    /// FNV-1a over the framebuffer bytes.
    fn fnv1a(bytes: &[u8]) -> u32 {
        bytes.iter().fold(0x811c_9dc5u32, |h, &b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        })
    }

    #[test]
    fn without_a_time_the_frame_is_left_alone() {
        let mut bytes = [0x5Au8; 30 * 240];
        let before = bytes;
        let mut fb = Framebuffer::new(Geometry::ASSUMED, &mut bytes).unwrap();
        let mut app = App::new(0);
        assert_eq!(app.step(0, 0, &NoRtc, &mut fb), Ok(false));
        assert_eq!(bytes, before);
    }

    #[test]
    fn a_press_switches_to_the_date_on_the_next_step() {
        let mut bytes = [0u8; 30 * 240];
        let mut fb = Framebuffer::new(Geometry::ASSUMED, &mut bytes).unwrap();
        let rtc = FixedRtc(Some(1_798_729_509));
        let mut app = App::new(0);
        // Button 0 down, then held past debounce, then released: a short press.
        app.step(0, 0b1, &rtc, &mut fb).unwrap();
        app.step(100, 0b1, &rtc, &mut fb).unwrap();
        app.step(120, 0b0, &rtc, &mut fb).unwrap();
        app.step(200, 0b0, &rtc, &mut fb).unwrap();
        assert_eq!(app.screen(), Screen::Date);
    }

    /// Regression snapshot of this font and layout, not a reference image.
    /// The time is 2026-12-31 15:05:09 UTC, offset 0, on the time screen.
    #[test]
    fn time_screen_snapshot_is_stable() {
        let mut bytes = [0u8; 30 * 240];
        let mut fb = Framebuffer::new(Geometry::ASSUMED, &mut bytes).unwrap();
        let mut app = App::new(0);
        assert_eq!(
            app.step(0, 0, &FixedRtc(Some(1_798_729_509)), &mut fb),
            Ok(true)
        );
        assert_eq!(fnv1a(&bytes), SNAPSHOT_TIME_1505);
    }

    /// Pinned from the first run of this font and layout. Change it only on purpose.
    const SNAPSHOT_TIME_1505: u32 = 4_007_379_077;
}
