//! Where the window was and how large, so that the next start puts it back.

use file_renamer_core::history;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;
use tauri::{
    AppHandle, Manager, Monitor, PhysicalPosition, PhysicalSize, WebviewWindow, WindowEvent,
};

/// The window as it is when it is not maximized, in pixels of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Place {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    maximized: bool,
}

/// A screen: its corner and its size.
#[derive(Debug, Clone, Copy)]
struct Screen {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

impl From<&Monitor> for Screen {
    fn from(monitor: &Monitor) -> Self {
        Screen {
            x: monitor.position().x,
            y: monitor.position().y,
            width: monitor.size().width,
            height: monitor.size().height,
        }
    }
}

impl Place {
    /// True when enough of the title bar is on the screen to grab it.
    fn reachable(&self, screen: &Screen) -> bool {
        let left = self.x.max(screen.x);
        let right = (self.x + self.width as i32).min(screen.x + screen.width as i32);
        // Snapped or maximized windows reach a few pixels beyond the edge.
        right - left >= 100
            && self.y >= screen.y - 20
            && self.y < screen.y + screen.height as i32 - 40
    }

    /// The same place, or one on `screen` when the window was maximized there
    /// after it had been moved over from another one.
    fn on(self, screen: &Screen) -> Self {
        if self.reachable(screen) {
            return self;
        }
        Place {
            x: screen.x + 40,
            y: screen.y + 40,
            ..self
        }
    }
}

fn file() -> PathBuf {
    history::home().join("window.json")
}

fn load() -> Option<Place> {
    serde_json::from_slice(&fs::read(file()).ok()?).ok()
}

/// Puts the window where it was. On a screen that is no longer connected it
/// only gets its size back, and the system chooses the place.
pub fn restore(window: &WebviewWindow) -> tauri::Result<()> {
    let Some(place) = load() else {
        return Ok(());
    };
    let screens = window.available_monitors()?;
    if screens.iter().any(|s| place.reachable(&s.into())) {
        window.set_position(PhysicalPosition::new(place.x, place.y))?;
    }
    window.set_size(PhysicalSize::new(place.width, place.height))?;
    if place.maximized {
        window.maximize()?;
    }
    Ok(())
}

/// Writes down where the window is now. A maximized window keeps the place it
/// goes back to; a minimized or hidden one changes nothing.
fn note(window: &WebviewWindow) -> tauri::Result<()> {
    if window.is_minimized()? || !window.is_visible()? {
        return Ok(());
    }
    let before = load();
    let place = if window.is_maximized()? {
        let Some(mut place) = before else {
            return Ok(());
        };
        if let Some(screen) = window.current_monitor()? {
            place = place.on(&(&screen).into());
        }
        Place {
            maximized: true,
            ..place
        }
    } else {
        let (position, size) = (window.outer_position()?, window.inner_size()?);
        Place {
            x: position.x,
            y: position.y,
            width: size.width,
            height: size.height,
            maximized: false,
        }
    };
    if before != Some(place) {
        fs::create_dir_all(history::home())?;
        fs::write(file(), serde_json::to_vec_pretty(&place)?)?;
    }
    Ok(())
}

fn note_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = note(&window);
    }
}

/// Tells the thread of [`follow`] that the window was moved or resized.
pub struct Moved(Sender<()>);

/// Notes the place whenever the window has come to rest. While it is being
/// moved or maximized, its position and its state do not fit together yet.
pub fn follow(app: &AppHandle) {
    let (moved, moves) = mpsc::channel();
    app.manage(Moved(moved));
    let app = app.clone();
    std::thread::spawn(move || {
        while moves.recv().is_ok() {
            while moves.recv_timeout(Duration::from_millis(300)).is_ok() {}
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || note_main(&handle));
        }
    });
}

pub fn on_event(app: &AppHandle, event: &WindowEvent) {
    match event {
        WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
            if let Some(moved) = app.try_state::<Moved>() {
                let _ = moved.0.send(());
            }
        }
        WindowEvent::CloseRequested { .. } => note_main(app),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: Screen = Screen {
        x: -1920,
        y: 0,
        width: 1920,
        height: 1080,
    };
    const MAIN: Screen = Screen {
        x: 0,
        y: 0,
        width: 2560,
        height: 1440,
    };

    fn at(x: i32, y: i32) -> Place {
        Place {
            x,
            y,
            width: 1200,
            height: 780,
            maximized: false,
        }
    }

    #[test]
    fn a_window_counts_only_where_its_title_bar_can_be_grabbed() {
        assert!(at(300, 150).reachable(&MAIN));
        assert!(at(-8, -8).reachable(&MAIN));
        assert!(at(-1500, 100).reachable(&LEFT));
        assert!(!at(-1500, 100).reachable(&MAIN));
        assert!(!at(2500, 100).reachable(&MAIN));
        assert!(!at(300, 1430).reachable(&MAIN));
        assert!(!at(300, -500).reachable(&MAIN));
    }

    #[test]
    fn maximized_on_another_screen_it_goes_back_to_that_one() {
        assert_eq!(at(300, 150).on(&MAIN), at(300, 150));
        assert_eq!(at(300, 150).on(&LEFT), at(-1880, 40));
    }
}
