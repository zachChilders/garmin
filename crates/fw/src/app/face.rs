//! Watch-face state machine and layout (P4-8).
//!
//! UNVERIFIED ON HARDWARE. The button map is an assumption: button 0 (bit 0 of the
//! mask) is taken as the select key. The FR245 button map is not confirmed.
//!
//! Button 0 short press toggles between the time and the date. A long press on
//! button 0 returns to the time. Other events are ignored.

use crate::app::calendar::Local;
use crate::app::render::{ascii_width, draw_ascii, two_digits};
use display::{Error, Framebuffer};
use input::Event;

/// Button bit that switches screens. Assumed mapping.
pub const SELECT_BUTTON: u8 = 0;

/// Text scale for the big digits: one font pixel is six panel pixels.
pub const SCALE: u16 = 6;

/// Which screen the face shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Time,
    Date,
}

/// The face's state: which screen is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Face {
    screen: Screen,
}

impl Default for Face {
    fn default() -> Self {
        Face::new()
    }
}

impl Face {
    /// Starts on the time screen.
    pub const fn new() -> Self {
        Face {
            screen: Screen::Time,
        }
    }

    /// The screen that is showing.
    pub fn screen(&self) -> Screen {
        self.screen
    }

    /// Applies one input event.
    pub fn on_event(&mut self, event: Event) {
        match event {
            Event::ShortPress(SELECT_BUTTON) => {
                self.screen = match self.screen {
                    Screen::Time => Screen::Date,
                    Screen::Date => Screen::Time,
                };
            }
            Event::LongPress(SELECT_BUTTON) => self.screen = Screen::Time,
            _ => {}
        }
    }

    /// Clears the framebuffer and draws the current screen for `local`.
    pub fn render(&self, local: &Local, fb: &mut Framebuffer<'_>) -> Result<(), Error> {
        fb.fill(false);
        let text = match self.screen {
            Screen::Time => time_text(local),
            Screen::Date => date_text(local),
        };
        let geometry = fb.geometry();
        let width = ascii_width(text.len(), SCALE);
        let height = crate::app::font::HEIGHT * SCALE;
        let x = (geometry.width - width) / 2;
        let y = (geometry.height - height) / 2;
        draw_ascii(fb, x, y, SCALE, &text)
    }
}

/// `HH:MM`, 24-hour.
pub fn time_text(local: &Local) -> [u8; 5] {
    let h = two_digits(local.time.hour);
    let m = two_digits(local.time.minute);
    [h[0], h[1], b':', m[0], m[1]]
}

/// `DD.MM`.
pub fn date_text(local: &Local) -> [u8; 5] {
    let d = two_digits(local.date.day);
    let m = two_digits(local.date.month);
    [d[0], d[1], b'.', m[0], m[1]]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::calendar::{Date, TimeOfDay, Weekday};
    use display::Geometry;

    fn sample() -> Local {
        Local {
            date: Date {
                year: 2026,
                month: 12,
                day: 26,
            },
            time: TimeOfDay {
                hour: 9,
                minute: 5,
                second: 0,
            },
            weekday: Weekday::Saturday,
        }
    }

    #[test]
    fn short_press_toggles_and_long_press_returns_to_time() {
        let mut face = Face::new();
        assert_eq!(face.screen(), Screen::Time);
        face.on_event(Event::ShortPress(SELECT_BUTTON));
        assert_eq!(face.screen(), Screen::Date);
        face.on_event(Event::ShortPress(SELECT_BUTTON));
        assert_eq!(face.screen(), Screen::Time);
        face.on_event(Event::ShortPress(SELECT_BUTTON));
        face.on_event(Event::LongPress(SELECT_BUTTON));
        assert_eq!(face.screen(), Screen::Time);
    }

    #[test]
    fn other_buttons_are_ignored() {
        let mut face = Face::new();
        face.on_event(Event::ShortPress(3));
        face.on_event(Event::Chord(0b11));
        assert_eq!(face.screen(), Screen::Time);
    }

    #[test]
    fn text_is_zero_padded() {
        assert_eq!(&time_text(&sample()), b"09:05");
        assert_eq!(&date_text(&sample()), b"26.12");
    }

    #[test]
    fn render_clears_the_old_frame_first() {
        let mut bytes = [0xFFu8; 30 * 240];
        let mut fb = Framebuffer::new(Geometry::ASSUMED, &mut bytes).unwrap();
        Face::new().render(&sample(), &mut fb).unwrap();
        // The corner is outside the centred text, so it must be cleared.
        assert!(!fb.get(0, 0).unwrap());
        assert!(!fb.get(239, 239).unwrap());
    }

    #[test]
    fn render_sets_pixels_inside_the_centred_text() {
        let mut bytes = [0u8; 30 * 240];
        let mut fb = Framebuffer::new(Geometry::ASSUMED, &mut bytes).unwrap();
        Face::new().render(&sample(), &mut fb).unwrap();
        // "09:05" is 174 px wide at x 33, and 42 px tall at y 99. Some pixel is set.
        let mut any = false;
        for y in 99..141 {
            for x in 33..207 {
                any |= fb.get(x, y).unwrap();
            }
        }
        assert!(any);
    }
}
