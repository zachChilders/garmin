//! Button input state machine: debounce, short and long press classification,
//! and chords. `no_std`, pure logic, no clock and no hardware access.
//!
//! UNVERIFIED ON HARDWARE. The thresholds in [`Config::default`] are placeholders.
//! They have not been measured on the watch's buttons.
//!
//! The caller samples the buttons as a bitmask (bit `i` set means button `i` is
//! pressed, after any polarity inversion) and passes a monotonic millisecond
//! counter. [`Buttons::update`] returns the events for that sample.
//!
//! # Events
//!
//! - [`Event::Down`] a button press has passed the debounce window.
//! - [`Event::LongDown`] the button has been held for `long_press_ms`. Sent once per press.
//! - [`Event::Up`] a press has ended (after debounce).
//! - [`Event::ShortPress`] or [`Event::LongPress`], sent with `Up`, classifying the press.
//! - [`Event::Chord`] a second button went down while another was already held.
//!   The mask is every button held at that sample.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod watch;

/// Number of buttons the state machine tracks. The mask type is `u8`.
pub const BUTTONS: usize = 8;

/// Most events one call to [`Buttons::update`] can return.
pub const MAX_EVENTS: usize = 2 * BUTTONS + BUTTONS;

/// Timing parameters, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    /// A raw level must hold this long before it is accepted as a press or release.
    pub debounce_ms: u32,
    /// A press held this long is a long press. Must be greater than zero.
    pub long_press_ms: u32,
}

impl Default for Config {
    /// Placeholder values. UNVERIFIED ON HARDWARE.
    fn default() -> Self {
        Config {
            debounce_ms: 20,
            long_press_ms: 800,
        }
    }
}

/// One input event. `button` is the bit index (0 to 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Down(u8),
    LongDown(u8),
    Up(u8),
    ShortPress(u8),
    LongPress(u8),
    /// Bitmask of every button held when a second button went down.
    Chord(u8),
}

/// Per-button state.
#[derive(Debug, Clone, Copy, Default)]
struct Slot {
    /// Accepted (debounced) level: true means pressed.
    stable: bool,
    /// Latest raw level.
    candidate: bool,
    /// Time the raw level last changed.
    since: u32,
    /// Time the current accepted press began.
    pressed_at: u32,
    /// True once `LongDown` was sent for the current press.
    long_sent: bool,
}

/// Events from one sample, in order.
#[derive(Debug, Clone, Copy)]
pub struct Events {
    items: [Option<Event>; MAX_EVENTS],
    len: usize,
}

impl Events {
    fn new() -> Self {
        Events {
            items: [None; MAX_EVENTS],
            len: 0,
        }
    }

    fn push(&mut self, event: Event) {
        // Capacity is MAX_EVENTS, which one sample cannot exceed.
        self.items[self.len] = Some(event);
        self.len += 1;
    }

    /// Number of events.
    pub fn len(&self) -> usize {
        self.len
    }

    /// True when the sample produced no events.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The events, in order.
    pub fn iter(&self) -> impl Iterator<Item = Event> + '_ {
        self.items[..self.len].iter().flatten().copied()
    }
}

/// The button state machine.
#[derive(Debug, Clone)]
pub struct Buttons {
    config: Config,
    slots: [Slot; BUTTONS],
}

impl Buttons {
    /// Creates the state machine with every button released.
    ///
    /// # Panics
    ///
    /// If `long_press_ms` is zero, a long press could be reported before any hold.
    pub fn new(config: Config) -> Self {
        assert!(
            config.long_press_ms > 0,
            "long_press_ms must be greater than zero"
        );
        Buttons {
            config,
            slots: [Slot::default(); BUTTONS],
        }
    }

    /// Mask of accepted (debounced) pressed buttons.
    pub fn held(&self) -> u8 {
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.stable)
            .fold(0u8, |mask, (i, _)| mask | (1 << i))
    }

    /// Applies one sample taken at `now_ms` with raw levels `raw`.
    pub fn update(&mut self, now_ms: u32, raw: u8) -> Events {
        let mut out = Events::new();
        let mut pressed_now = false;
        for i in 0..BUTTONS {
            let level = raw & (1 << i) != 0;
            let config = self.config;
            let slot = &mut self.slots[i];
            if level != slot.candidate {
                slot.candidate = level;
                slot.since = now_ms;
            }
            let settled = now_ms.wrapping_sub(slot.since) >= config.debounce_ms;
            if settled && slot.candidate != slot.stable {
                slot.stable = slot.candidate;
                if slot.stable {
                    slot.pressed_at = now_ms;
                    slot.long_sent = false;
                    out.push(Event::Down(i as u8));
                    pressed_now = true;
                } else {
                    out.push(Event::Up(i as u8));
                    let event = if slot.long_sent {
                        Event::LongPress(i as u8)
                    } else {
                        Event::ShortPress(i as u8)
                    };
                    out.push(event);
                }
            } else if slot.stable
                && !slot.long_sent
                && now_ms.wrapping_sub(slot.pressed_at) >= config.long_press_ms
            {
                slot.long_sent = true;
                out.push(Event::LongDown(i as u8));
            }
        }
        if pressed_now {
            let held = self.held();
            if held.count_ones() >= 2 {
                out.push(Event::Chord(held));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;
    use std::vec::Vec;

    const CFG: Config = Config {
        debounce_ms: 20,
        long_press_ms: 500,
    };

    fn collect(events: Events) -> Vec<Event> {
        events.iter().collect()
    }

    /// Feeds `(time, raw)` samples and returns all events, in order.
    fn run(buttons: &mut Buttons, samples: &[(u32, u8)]) -> Vec<Event> {
        let mut all = Vec::new();
        for &(t, raw) in samples {
            all.extend(collect(buttons.update(t, raw)));
        }
        all
    }

    #[test]
    fn steady_released_produces_nothing() {
        let mut b = Buttons::new(CFG);
        let events = run(&mut b, &[(0, 0), (10, 0), (1000, 0)]);
        assert!(events.is_empty());
        assert_eq!(b.held(), 0);
    }

    #[test]
    fn bounce_shorter_than_debounce_is_ignored() {
        // Raw flips 1, 0, 1, 0 every 5 ms. No level holds for 20 ms.
        let mut b = Buttons::new(CFG);
        let samples = [(0, 1), (5, 0), (10, 1), (15, 0), (20, 1), (25, 0), (60, 0)];
        assert!(run(&mut b, &samples).is_empty());
        assert_eq!(b.held(), 0);
    }

    #[test]
    fn press_is_accepted_after_debounce() {
        let mut b = Buttons::new(CFG);
        // Raw goes high at t=0. Accepted at t=20, not before.
        assert!(run(&mut b, &[(0, 1), (10, 1)]).is_empty());
        assert_eq!(run(&mut b, &[(20, 1)]), vec![Event::Down(0)]);
        assert_eq!(b.held(), 0b1);
    }

    #[test]
    fn short_press_is_classified_on_release() {
        let mut b = Buttons::new(CFG);
        let events = run(&mut b, &[(0, 1), (20, 1), (100, 1), (120, 0), (140, 0)]);
        assert_eq!(
            events,
            vec![Event::Down(0), Event::Up(0), Event::ShortPress(0),]
        );
        assert_eq!(b.held(), 0);
    }

    #[test]
    fn long_press_sends_longdown_once_then_longpress_on_release() {
        let mut b = Buttons::new(CFG);
        let mut samples = vec![(0, 1), (20, 1)];
        // Held from t=20. Long threshold 500 ms after the press at t=20.
        for t in (40..=700).step_by(20) {
            samples.push((t, 1));
        }
        samples.push((720, 0));
        samples.push((740, 0));
        let events = run(&mut b, &samples);
        assert_eq!(
            events,
            vec![
                Event::Down(0),
                Event::LongDown(0),
                Event::Up(0),
                Event::LongPress(0),
            ]
        );
    }

    #[test]
    fn release_bounce_does_not_end_the_press() {
        let mut b = Buttons::new(CFG);
        // Release starts at t=100, bounces back high at t=105, and stays released from t=130.
        let events = run(
            &mut b,
            &[
                (0, 1),
                (20, 1),
                (100, 0),
                (105, 1),
                (110, 1),
                (130, 0),
                (160, 0),
            ],
        );
        assert_eq!(
            events,
            vec![Event::Down(0), Event::Up(0), Event::ShortPress(0)]
        );
        // The release is accepted at t=160: the level has been low since t=130,
        // and the bounce back high at t=105 did not end the press before that.
    }

    #[test]
    fn two_buttons_classify_independently_and_form_a_chord() {
        let mut b = Buttons::new(CFG);
        let events = run(
            &mut b,
            &[
                (0, 0b01),
                (20, 0b01), // button 0 accepted
                (100, 0b11),
                (120, 0b11), // button 1 accepted; chord with button 0
                (200, 0b10),
                (220, 0b10), // button 0 released (short)
                (300, 0b00),
                (320, 0b00), // button 1 released (short)
            ],
        );
        assert_eq!(
            events,
            vec![
                Event::Down(0),
                Event::Down(1),
                Event::Chord(0b11),
                Event::Up(0),
                Event::ShortPress(0),
                Event::Up(1),
                Event::ShortPress(1),
            ]
        );
    }

    #[test]
    fn long_press_of_one_button_while_another_is_tapped() {
        let mut b = Buttons::new(CFG);
        let mut samples = vec![(0, 0b01), (20, 0b01)];
        // Button 1 tapped while button 0 is held past the long threshold.
        samples.push((100, 0b11));
        samples.push((120, 0b11));
        samples.push((140, 0b01));
        samples.push((160, 0b01));
        for t in (180..=600).step_by(20) {
            samples.push((t, 0b01));
        }
        samples.push((620, 0b00));
        samples.push((640, 0b00));
        let events = run(&mut b, &samples);
        assert!(events.contains(&Event::LongDown(0)));
        assert!(events.contains(&Event::ShortPress(1)));
        assert!(events.contains(&Event::LongPress(0)));
        assert!(!events.contains(&Event::LongDown(1)));
    }

    #[test]
    fn timing_survives_counter_wraparound() {
        let mut b = Buttons::new(CFG);
        let start = u32::MAX - 5;
        let events = run(
            &mut b,
            &[
                (start, 1),
                (start.wrapping_add(10), 1),
                (start.wrapping_add(25), 1), // accepted: 25 ms after the change
                (start.wrapping_add(60), 0),
                (start.wrapping_add(80), 0), // released
            ],
        );
        assert_eq!(
            events,
            vec![Event::Down(0), Event::Up(0), Event::ShortPress(0)]
        );
    }

    #[test]
    fn events_fit_capacity_for_all_buttons_at_once() {
        // All eight buttons pressed and accepted in one sample after a debounce window.
        let mut b = Buttons::new(CFG);
        run(&mut b, &[(0, 0xff)]);
        let events = run(&mut b, &[(20, 0xff)]);
        assert_eq!(events.len(), BUTTONS + 1, "eight Downs and one Chord");
        assert!(events.len() <= MAX_EVENTS);
    }

    #[test]
    #[should_panic(expected = "long_press_ms")]
    fn zero_long_press_is_rejected() {
        let _ = Buttons::new(Config {
            debounce_ms: 20,
            long_press_ms: 0,
        });
    }
}
