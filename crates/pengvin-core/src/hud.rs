use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;

const F3: u8 = 0x72;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Off,
    Fps,
    Frame,
    Full,
    Ultra,
}

impl Level {
    const ALL: [Level; 5] = [Level::Off, Level::Fps, Level::Frame, Level::Full, Level::Ultra];
}

crate::choices!(Level {
    Level::Off => "Off",
    Level::Fps => "FPS",
    Level::Frame => "Frame timing",
    Level::Full => "Full",
    Level::Ultra => "Ultra",
});

static LEVEL: AtomicU8 = AtomicU8::new(Level::Off as u8);
static WAS_DOWN: AtomicBool = AtomicBool::new(false);
static FLIGHT: Mutex<Option<Flight>> = Mutex::new(None);

struct Flight {
    previous: Level,
    now: fn() -> u64,
    changes: Vec<(u64, Level)>,
}

pub fn start(at: Level) {
    set(at);
}

pub fn set(at: Level) -> Level {
    change(|_| at)
}

fn change(next: impl FnOnce(Level) -> Level) -> Level {
    let mut flight = FLIGHT.lock().unwrap_or_else(|error| error.into_inner());
    let previous = level();
    let at = next(previous);
    if at != previous {
        LEVEL.store(at as u8, Ordering::Relaxed);
        if let Some(flight) = flight.as_mut() {
            flight.changes.push(((flight.now)(), at));
        }
    }
    previous
}

pub fn start_flight(now: fn() -> u64) {
    let mut flight = FLIGHT.lock().unwrap_or_else(|error| error.into_inner());
    let previous = level();
    LEVEL.store(Level::Ultra as u8, Ordering::Relaxed);
    *flight = Some(Flight { previous, now, changes: vec![(now(), Level::Ultra)] });
}

pub fn flight_changes() -> Vec<(u64, Level)> {
    FLIGHT.lock().unwrap_or_else(|error| error.into_inner())
        .as_ref().map_or_else(Vec::new, |flight| flight.changes.clone())
}

pub fn finish_flight() {
    let mut flight = FLIGHT.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(flight) = flight.take() {
        LEVEL.store(flight.previous as u8, Ordering::Relaxed);
    }
}

pub fn level() -> Level {
    Level::ALL[usize::from(LEVEL.load(Ordering::Relaxed)) % Level::ALL.len()]
}

pub fn poll_keys(down: &[u8]) {
    let is_down = down.contains(&F3);
    if !WAS_DOWN.swap(is_down, Ordering::Relaxed) && is_down {
        change(|level| Level::ALL[(level as usize + 1) % Level::ALL.len()]);
        tracing::info!(level = ?level(), "performance HUD");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_config_offers_every_hud_level() {
        let crate::config::Shape::Choice { options, .. } = <Level as crate::config::Setting>::shape() else {
            panic!("display.perf_hud is not a choice");
        };
        assert_eq!(options.len(), Level::ALL.len(), "one choice per HUD level");
        let labels: Vec<&str> = options.iter().map(|choice| choice.label).collect();
        assert!(labels.contains(&"Ultra"), "the config does not offer the Ultra level: {labels:?}");
    }

    #[test]
    fn each_press_steps_once_and_wraps() {
        let start = level();
        set(Level::Off);
        for expected in [Level::Fps, Level::Frame, Level::Full, Level::Ultra, Level::Off] {
            poll_keys(&[F3]);
            poll_keys(&[F3]);
            poll_keys(&[]);
            assert_eq!(level(), expected);
        }
        set(Level::Full);
        start_flight(|| 42);
        assert_eq!(level(), Level::Ultra);
        poll_keys(&[F3]);
        poll_keys(&[]);
        assert_eq!(flight_changes(), [(42, Level::Ultra), (42, Level::Off)]);
        finish_flight();
        assert_eq!(level(), Level::Full);
        set(start);
    }
}
