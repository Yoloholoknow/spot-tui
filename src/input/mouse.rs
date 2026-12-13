//! Mouse handling: classify raw crossterm events into gestures, resolve the
//! cell under the pointer against the last frame's hit registry, and dispatch.

use super::{KeyCtx, common, go_to_screen, now_playing, sidebar};
use crate::player::{cycle_repeat, cycle_shuffle, seek_target_ms, skip_to_queue_row};
use crate::state::{AppState, Fetch, LyricsState, Screen};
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
    route_mouse(ctx, ev);
    common::settle_drawer(ctx.app);
}

fn route_mouse(ctx: &mut KeyCtx<'_>, ev: MouseEvent) {
    // Overlays own the keyboard while open; until they register their own
    // targets (Task 10), the mouse must not reach the screen behind them.
    if overlay_open(ctx.app) {
        ctx.app.seek_drag = None;
        return;
    }
    let Some(gesture) = ctx.clicks.classify(&ev, Instant::now()) else {
        return;
    };
    let action = ctx.hits.resolve(ev.column, ev.row);
    match seek_step(ctx.app, action.as_ref(), gesture) {
        SeekStep::Seek(f) => seek_to(ctx, f),
        SeekStep::Held => {}
        SeekStep::Pass => {
            if let Some(action) = action {
                dispatch(ctx, action, gesture);
            }
        }
    }
}

fn seek_to(ctx: &mut KeyCtx<'_>, f: f32) {
    ctx.app.status = None;
    let duration_ms = ctx.app.duration.as_millis();
    if duration_ms > 0 {
        let target = (f64::from(f.clamp(0.0, 1.0)) * duration_ms as f64) as u32;
        let _ = ctx.spirc.set_position_ms(target);
    }
}

/// Where a click on synced lyric line `index` seeks: that line's timestamp,
/// clamped to the track like every other seek (`seek_target_ms`). `None` for an
/// unknown duration, a sheet without timestamps, or a line that is gone.
fn line_seek_target(app: &AppState, index: usize) -> Option<u32> {
    let LyricsState::Synced(lines) = &app.lyrics else {
        return None;
    };
    let line = lines.get(index)?;
    let duration_ms = app.duration.as_millis() as i64;
    if duration_ms <= 0 {
        return None;
    }
    Some(seek_target_ms(
        line.timestamp.as_millis() as i64,
        0,
        duration_ms,
    ))
}

/// What a gesture means for the seek bar.
#[derive(Debug, PartialEq)]
enum SeekStep {
    /// Seek to this fraction now.
    Seek(f32),
    /// A drag in progress: only the drawn thumb moves.
    Held,
    /// Not a seek gesture; dispatch as usual.
    Pass,
}

/// A click on the seek bar seeks at once. A drag only moves the drawn thumb
/// (`app.seek_drag`), including while the pointer strays off the bar, and the
/// release, wherever it lands, sends the one seek. Seeking on every drag event
/// sent one per cell crossed.
fn seek_step(app: &mut AppState, action: Option<&Action>, gesture: Gesture) -> SeekStep {
    match (gesture, action) {
        (Gesture::Release, _) => app.seek_drag.take().map_or(SeekStep::Pass, SeekStep::Seek),
        (Gesture::Click | Gesture::Double, Some(Action::SeekTo(f))) => {
            app.seek_drag = None;
            SeekStep::Seek(*f)
        }
        (Gesture::Drag, Some(Action::SeekTo(f))) => {
            app.seek_drag = Some(*f);
            SeekStep::Held
        }
        (Gesture::Drag, _) if app.seek_drag.is_some() => SeekStep::Held,
        _ => SeekStep::Pass,
    }
}

fn overlay_open(app: &AppState) -> bool {
    app.pending_confirm.is_some()
        || app.text_prompt.is_some()
        || app.playlist_picker.is_some()
        || app.quick_jump.is_some()
}

/// Applies `action` for `gesture`, through the same player calls and state
/// changes as the matching keys. Buttons act on a click (a double click is
/// two presses); the volume bar also follows a drag. Seeking is `seek_step`'s.
fn dispatch(ctx: &mut KeyCtx<'_>, action: Action, gesture: Gesture) {
    // A result message lasts until the next input, as with keys.
    let press = matches!(gesture, Gesture::Click | Gesture::Double);
    let drag = gesture == Gesture::Drag;
    if press || drag {
        ctx.app.status = None;
    }
    match action {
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
        Action::ToggleLike => now_playing::toggle_like(ctx),
        Action::ToggleShuffle => cycle_shuffle(ctx.app, ctx.spirc),
        Action::ToggleRepeat => cycle_repeat(ctx.app, ctx.spirc),
        Action::PlayQueueRow(i) => skip_to_queue_row(ctx.spirc, i),
        Action::SeekToLine(i) => {
            if let Some(target) = line_seek_target(ctx.app, i) {
                let _ = ctx.spirc.set_position_ms(target);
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

    fn app() -> AppState {
        AppState::new(false, Default::default(), Default::default(), 0)
    }

    #[test]
    fn dragging_the_seek_bar_seeks_once_on_release() {
        let mut app = app();
        let seeks = |steps: &[SeekStep]| {
            steps
                .iter()
                .filter(|s| matches!(s, SeekStep::Seek(_)))
                .count()
        };
        let mut steps = Vec::new();
        for i in 0..60 {
            let f = i as f32 / 80.0;
            steps.push(seek_step(&mut app, Some(&Action::SeekTo(f)), Gesture::Drag));
        }
        assert_eq!(seeks(&steps), 0, "no seek while dragging");
        assert_eq!(app.seek_drag, Some(59.0 / 80.0), "thumb follows the drag");
        let release = seek_step(&mut app, Some(&Action::SeekTo(0.74)), Gesture::Release);
        assert_eq!(release, SeekStep::Seek(59.0 / 80.0));
        assert_eq!(app.seek_drag, None);
        // Nothing pending: a second release is not a seek.
        assert_eq!(seek_step(&mut app, None, Gesture::Release), SeekStep::Pass);
    }

    #[test]
    fn release_after_the_drag_left_the_bar_seeks_to_the_last_bar_position() {
        let mut app = app();
        seek_step(&mut app, Some(&Action::SeekTo(0.3)), Gesture::Drag);
        // Off the bar: over nothing, then over another control.
        assert_eq!(seek_step(&mut app, None, Gesture::Drag), SeekStep::Held);
        assert_eq!(
            seek_step(&mut app, Some(&Action::Next), Gesture::Drag),
            SeekStep::Held
        );
        assert_eq!(
            seek_step(&mut app, Some(&Action::Next), Gesture::Release),
            SeekStep::Seek(0.3)
        );
    }

    #[test]
    fn a_plain_click_on_the_seek_bar_seeks_immediately() {
        let mut app = app();
        assert_eq!(
            seek_step(&mut app, Some(&Action::SeekTo(0.5)), Gesture::Click),
            SeekStep::Seek(0.5)
        );
        assert_eq!(app.seek_drag, None);
        assert_eq!(
            seek_step(&mut app, Some(&Action::Next), Gesture::Click),
            SeekStep::Pass
        );
    }

    #[test]
    fn a_lyric_line_seeks_to_its_own_timestamp_clamped() {
        use crate::lyrics::LyricLine;
        let line = |secs: u64| LyricLine {
            timestamp: Duration::from_secs(secs),
            text: "x".into(),
            words: Vec::new(),
        };
        let mut app = app();
        app.lyrics = LyricsState::Synced(vec![line(0), line(12), line(400)]);
        // Unknown duration: never seek.
        assert_eq!(line_seek_target(&app, 1), None);
        app.duration = Duration::from_secs(300);
        assert_eq!(line_seek_target(&app, 0), Some(0));
        assert_eq!(line_seek_target(&app, 1), Some(12_000));
        assert_eq!(line_seek_target(&app, 2), Some(300_000), "clamped");
        assert_eq!(line_seek_target(&app, 3), None, "no such line");
        app.lyrics = LyricsState::Plain("x".into());
        assert_eq!(line_seek_target(&app, 0), None, "unsynced");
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
