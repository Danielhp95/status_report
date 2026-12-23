//! When the live pane is worked out anew. That takes some milliseconds, and the pane runs all
//! day beside every session: it is done when the user does something, when the log changed,
//! and as often as what is shown counts on. In between only the wheel in its header turns.

use std::time::Duration;

/// The log changes many times a second while helpers work: this often is still at once.
const CHANGED: Duration = Duration::from_millis(250);
/// Ages under a minute are shown in seconds.
const COUNTING: Duration = Duration::from_secs(1);
/// Nothing but minutes go by.
const RESTING: Duration = Duration::from_secs(5);
const WHEEL: Duration = Duration::from_millis(100);

/// What there is to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    /// All of it, worked out anew.
    Whole,
    /// The same as before, with its wheel one step on.
    Wheel,
}

/// What has happened since the pane was last worked out, and what it shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rhythm {
    /// The user pressed or clicked something, or the pane has another size.
    pub asked: bool,
    /// The log or the session's details changed.
    pub changed: bool,
    /// Something shown counts seconds.
    pub counting: bool,
    /// The wheel of a session at work is on screen.
    pub wheel: bool,
}

impl Rhythm {
    /// What is due when it was worked out `whole` ago and drawn `drawn` ago; if nothing is,
    /// how long until then.
    pub fn due(&self, whole: Duration, drawn: Duration) -> Result<Due, Duration> {
        let every = match self {
            Rhythm { asked: true, .. } => Duration::ZERO,
            Rhythm { changed: true, .. } => CHANGED,
            Rhythm { counting: true, .. } => COUNTING,
            _ => RESTING,
        };
        if whole >= every {
            return Ok(Due::Whole);
        }
        match self.wheel {
            true if drawn >= WHEEL => Ok(Due::Wheel),
            true => Err((every - whole).min(WHEEL - drawn)),
            false => Err(every - whole),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn what_the_user_does_shows_at_once() {
        let r = Rhythm { asked: true, ..Default::default() };
        assert_eq!(r.due(MS(0), MS(0)), Ok(Due::Whole));
        assert_eq!(Rhythm { wheel: true, changed: true, ..r }.due(MS(1), MS(1)), Ok(Due::Whole));
    }

    #[test]
    fn a_busy_log_is_shown_four_times_a_second() {
        let r = Rhythm { changed: true, counting: true, ..Default::default() };
        assert_eq!(r.due(MS(5000), MS(5000)), Ok(Due::Whole), "the first change after a while at once");
        assert_eq!(r.due(MS(250), MS(50)), Ok(Due::Whole));
        assert_eq!(r.due(MS(100), MS(100)), Err(MS(150)), "it waits for the rest of them, and not for longer");
    }

    #[test]
    fn between_two_seconds_only_the_wheel_turns() {
        let r = Rhythm { counting: true, wheel: true, ..Default::default() };
        // a session at work for ten seconds
        let (mut whole, mut drawn, mut n) = (0, 0, (0, 0));
        for t in 1..=10_000 {
            match r.due(MS(t - whole), MS(t - drawn)) {
                Ok(Due::Whole) => (whole, drawn, n.0) = (t, t, n.0 + 1),
                Ok(Due::Wheel) => (drawn, n.1) = (t, n.1 + 1),
                Err(wait) => assert!(wait > MS(0) && wait <= MS(100), "{t}: {wait:?}"),
            }
        }
        assert_eq!(n, (10, 90));
    }

    #[test]
    fn at_rest_it_is_worked_out_every_five_seconds() {
        let r = Rhythm::default();
        assert_eq!(r.due(MS(1000), MS(1000)), Err(MS(4000)));
        assert_eq!(r.due(MS(5000), MS(5000)), Ok(Due::Whole));
        assert_eq!(Rhythm { counting: true, ..r }.due(MS(1000), MS(1000)), Ok(Due::Whole));
    }
}
