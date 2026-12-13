//! Mouse handling: classify raw crossterm events into gestures, resolve the
//! cell under the pointer against the last frame's hit registry, and dispatch.

use super::{KeyCtx, common, go_to_screen, sidebar};
use crate::state::{AppState, Fetch, Screen};
use crate::ui::Action;
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use std::time::{Duration, Instant};

/// Two left clicks on the same cell within this window are a double click.
pub const DOUBLE_CLICK: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    Click,
    Double,
    Right,
    ScrollUp,
    ScrollDown,
    Drag,
    Release,
}

/// Double-click detector: remembers the last left press.
#[derive(Debug, Default)]
pub struct Clicks {
    last: Option<(u16, u16, Instant)>,
}

impl Clicks {
    pub fn classify(&mut self, ev: &MouseEvent, now: Instant) -> Option<Gesture> {
        match ev.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let double = self.last.is_some_and(|(c, r, at)| {
                    c == ev.column
                        && r == ev.row
                        && now.saturating_duration_since(at) <= DOUBLE_CLICK
                });
                if double {
                    // A third click starts a fresh sequence.
                    self.last = None;
                    Some(Gesture::Double)
                } else {
                    self.last = Some((ev.column, ev.row, now));
                    Some(Gesture::Click)
                }
            }
            MouseEventKind::Down(MouseButton::Right) => Some(Gesture::Right),
            MouseEventKind::ScrollUp => Some(Gesture::ScrollUp),
            MouseEventKind::ScrollDown => Some(Gesture::ScrollDown),
            MouseEventKind::Drag(MouseButton::Left) => Some(Gesture::Drag),
            MouseEventKind::Up(MouseButton::Left) => Some(Gesture::Release),
            _ => None,
        }
    }
}

pub fn handle_mouse(ctx: &mut KeyCtx<'_>, ev: MouseEvent) {
    // Overlays own the keyboard while open; until they register their own
    // targets (Task 10), the mouse must not reach the screen behind them.
    if overlay_open(ctx.app) {
        return;
    }
    let Some(gesture) = ctx.clicks.classify(&ev, Instant::now()) else {
        return;
    };
    let Some(action) = ctx.hits.resolve(ev.column, ev.row) else {
        return;
    };
    dispatch(ctx, action, gesture);
}

fn overlay_open(app: &AppState) -> bool {
    app.pending_confirm.is_some()
        || app.text_prompt.is_some()
        || app.playlist_picker.is_some()
        || app.quick_jump.is_some()
}

/// Applies `action` for `gesture`, through the same player calls and state
/// changes as the matching keys. Buttons act on a click (a double click is
/// two presses); the bars also follow a drag.
fn dispatch(ctx: &mut KeyCtx<'_>, action: Action, gesture: Gesture) {
    // A result message lasts until the next input, as with keys.
    let press = matches!(gesture, Gesture::Click | Gesture::Double);
    let drag = gesture == Gesture::Drag;
    if press || drag {
        ctx.app.status = None;
    }
    match action {
        Action::SeekTo(f) if press || drag => {
            let duration_ms = ctx.app.duration.as_millis();
            if duration_ms > 0 {
                let target = (f64::from(f.clamp(0.0, 1.0)) * duration_ms as f64) as u32;
                let _ = ctx.spirc.set_position_ms(target);
            }
        }
        Action::SetVolume(f) if press || drag => {
            let volume = (f64::from(f.clamp(0.0, 1.0)) * f64::from(u16::MAX)).round() as u16;
            let _ = ctx.spirc.set_volume(volume);
        }
        _ if !press => {}
        Action::Goto(screen) => {
            ctx.app.drawer_open = false;
            go_to_screen(ctx, screen);
        }
        Action::PlayPause => {
            let _ = ctx.spirc.play_pause();
        }
        Action::Next => {
            let _ = ctx.spirc.next();
        }
        Action::Prev => {
            let _ = ctx.spirc.prev();
        }
        Action::OpenDrawer => {
            common::toggle_drawer(ctx.app);
            if ctx.app.drawer_open {
                ctx.svc.ensure_loaded(ctx.app, Screen::YourPlaylists);
            }
        }
        Action::OpenPlaylist(uri) => {
            let playlist = match &ctx.app.library.playlists {
                Fetch::Ready(items) => items.iter().find(|p| p.uri == uri).cloned(),
                _ => None,
            };
            if let Some(playlist) = playlist {
                sidebar::open_playlist(ctx, playlist);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    fn ev(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn left(c: u16, r: u16) -> MouseEvent {
        ev(MouseEventKind::Down(MouseButton::Left), c, r)
    }

    #[test]
    fn two_clicks_at_the_same_cell_within_400ms_are_double() {
        let mut k = Clicks::default();
        let t = Instant::now();
        assert_eq!(k.classify(&left(3, 4), t), Some(Gesture::Click));
        assert_eq!(
            k.classify(&left(3, 4), t + Duration::from_millis(400)),
            Some(Gesture::Double)
        );
    }

    #[test]
    fn two_clicks_at_different_cells_are_not_double() {
        let mut k = Clicks::default();
        let t = Instant::now();
        k.classify(&left(3, 4), t);
        assert_eq!(
            k.classify(&left(3, 5), t + Duration::from_millis(100)),
            Some(Gesture::Click)
        );
    }

    #[test]
    fn a_click_after_401ms_is_single() {
        let mut k = Clicks::default();
        let t = Instant::now();
        k.classify(&left(3, 4), t);
        assert_eq!(
            k.classify(&left(3, 4), t + Duration::from_millis(401)),
            Some(Gesture::Click)
        );
    }

    #[test]
    fn right_button_is_right() {
        let mut k = Clicks::default();
        let e = ev(MouseEventKind::Down(MouseButton::Right), 1, 1);
        assert_eq!(k.classify(&e, Instant::now()), Some(Gesture::Right));
    }

    #[test]
    fn wheel_maps_to_scroll() {
        let mut k = Clicks::default();
        let t = Instant::now();
        assert_eq!(
            k.classify(&ev(MouseEventKind::ScrollUp, 0, 0), t),
            Some(Gesture::ScrollUp)
        );
        assert_eq!(
            k.classify(&ev(MouseEventKind::ScrollDown, 0, 0), t),
            Some(Gesture::ScrollDown)
        );
    }
}
