// Kaliw, 2026-12-31: GPL-3.0-or-later.
//! The screen between the player's choice of a server and the game's own loading: the server is asked, and the mods are put aside meanwhile. That takes
//! seconds in which nothing showed that anything was done.
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use larp_overlay::loading::Loading;

use super::{PICTURE, Pane, lock, pane};

/// Whatever becomes of it, the player gets the picture back.
const MOST: Duration = Duration::from_secs(75);
/// So long after the client was asked its session has begun, and the game's own loading screen is there.
const LAST: Duration = Duration::from_secs(8);

struct Screen {
    until: Instant,
    pane: Arc<Pane>,
}
static THERE: AtomicBool = AtomicBool::new(false);
static SCREEN: Mutex<Option<Screen>> = Mutex::new(None);

fn view(server: &str) -> Loading {
    Loading {
        heading: "ENTRANDO NO SERVIDOR".into(),
        detail: server.into(),
        status: "Verificando o servidor e preparando a sessão…".into(),
        ..Loading::default()
    }
}

/// It is there from now on. Not on a thread the game waits for: it is painted here.
pub(super) fn begin(server: &str) {
    let packed = PICTURE.load(Relaxed);
    let picture = [(packed >> 32) as u32, packed as u32];
    if picture.contains(&0) {
        return;
    }
    let pane = Arc::new(pane([0; 2], &view(server).draw(picture)));
    *lock(&SCREEN) = Some(Screen { until: Instant::now() + MOST, pane });
    THERE.store(true, Release);
}

/// The client was asked to go there.
pub(super) fn asked() {
    if let Some(screen) = &mut *lock(&SCREEN) {
        screen.until = Instant::now() + LAST;
    }
}

/// The game loads, or nobody goes anywhere.
pub(crate) fn over() {
    THERE.store(false, Release);
    *lock(&SCREEN) = None;
}

/// What lies over everything else in a picture of this size.
pub(super) fn covers(size: [u32; 2], now: Instant) -> Option<Arc<Pane>> {
    if !THERE.load(Acquire) {
        return None;
    }
    let screen = lock(&SCREEN);
    match &*screen {
        Some(screen) if now < screen.until => (screen.pane.size == size).then(|| screen.pane.clone()),
        _ => {
            THERE.store(false, Release);
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_covers_the_picture_until_the_game_loads() {
        let now = Instant::now();
        assert!(covers([640, 360], now).is_none());
        PICTURE.store(640 << 32 | 360, Relaxed);
        begin("Cidade");
        assert!(covers([640, 360], now).is_some_and(|p| p.texels.iter().all(|t| t >> 24 == 255)));
        assert!(covers([800, 600], now).is_none(), "painted for another picture");
        asked();
        assert!(covers([640, 360], now).is_some() && covers([640, 360], now + LAST + Duration::from_secs(1)).is_none());
        begin("Cidade");
        over();
        assert!(covers([640, 360], now).is_none());
    }
}
