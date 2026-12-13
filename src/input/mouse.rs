//! Mouse handling: classify raw crossterm events into gestures, resolve the
//! cell under the pointer against the last frame's hit registry, and dispatch.

use super::KeyCtx;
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
    let Some(gesture) = ctx.clicks.classify(&ev, Instant::now()) else {
        return;
    };
    // Clone to release the borrow of `ctx.hits` before `dispatch` takes `ctx`.
    let Some(action) = ctx.hits.at(ev.column, ev.row).cloned() else {
        return;
    };
    dispatch(ctx, action, gesture);
}

/// Applies `action` for `gesture`. Task 4 fills this in; until then the
/// registry is empty, so nothing reaches here and every arm is a no-op.
fn dispatch(_ctx: &mut KeyCtx<'_>, action: Action, gesture: Gesture) {
    let _ = (action, gesture);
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
