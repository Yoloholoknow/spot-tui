//! Click hit-test registry: renderers register rects with the action a click
//! there triggers; input resolves a mouse position back to an action.

use crate::state::Screen;
use ratatui::layout::Rect;

/// What a click on a registered rect does. `SeekTo`/`SetVolume` are
/// registered with a placeholder fraction, and the text prompt's
/// `PromptCursor` with a placeholder column; `Hits::resolve` fills in the real
/// one.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Goto(Screen),
    OpenDrawer,
    PlayPause,
    Next,
    Prev,
    SeekTo(f32),
    /// Seek to the start of this synced lyric line (index into the sheet).
    SeekToLine(usize),
    SetVolume(f32),
    ToggleShuffle,
    ToggleRepeat,
    ToggleLike,
    Select {
        list: ListId,
        row: usize,
    },
    Activate {
        list: ListId,
        row: usize,
    },
    PlayQueueRow(usize),
    SortBy(usize),
    FilterFocus,
    OpenPlaylist(String),
    /// A hero header button (Playlist, Album, Artist detail).
    Hero(HeroButton),
    /// A target of the open overlay. While one is open, input honours only these.
    Overlay(OverlayAction),
    /// A region only the wheel acts on: a click there does nothing.
    Scroll(ScrollArea),
    /// Swallows a click (e.g. an overlay's box) without acting.
    None,
}

/// What a `Scroll` region's wheel moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollArea {
    /// The playlists drawer: the cursor over its playlist rows, as Up/Down.
    Drawer,
    /// Help's text, as Up/Down there.
    Help,
}

/// A detail screen's hero button. Each one is a key on that screen: Play is
/// Enter (play from the selected row), Shuffle is `s`, Save is Shift+S,
/// Follow is Shift+F, Artist is `v`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeroButton {
    Play,
    Shuffle,
    Save,
    Follow,
    ViewArtist,
}

/// A clickable list: the rows of one table or list template on one screen.
/// Search has two: its track results (`SEARCH_TRACKS`) and the selected
/// result's artist and album (`SEARCH_LINKS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListId {
    Liked,
    Albums,
    Artists,
    Playlists,
    PlaylistDetail,
    AlbumDetail,
    ArtistAlbums,
    Queue,
    Devices,
    Search(u8),
    Library,
}

/// Search's track results.
pub const SEARCH_TRACKS: ListId = ListId::Search(0);
/// The selected search result's artist (row 0) and album (row 1).
pub const SEARCH_LINKS: ListId = ListId::Search(1);

/// A click target inside an overlay. Each is a key on that overlay: the
/// backdrop (`Dismiss`) is Esc, and on a confirm it is `n`.
#[derive(Debug, Clone, PartialEq)]
pub enum OverlayAction {
    /// Anywhere outside the overlay's box.
    Dismiss,
    /// The confirm's `y`.
    ConfirmYes,
    /// The confirm's `n`.
    ConfirmNo,
    /// The text prompt's Enter.
    PromptOk,
    /// The text prompt's Esc.
    PromptCancel,
    /// A display column of the text prompt's field, counted from its first
    /// cell; `Hits::resolve` fills it in.
    PromptCursor(usize),
    /// A row of the playlist picker, as an index into what it shows.
    PickRow(usize),
    /// A row of the quick-jump palette, as an index into what it shows.
    JumpRow(usize),
}

/// Rects registered this frame; later registrations sit on top.
#[derive(Debug, Clone, Default)]
pub struct Hits {
    entries: Vec<(Rect, Action)>,
}

impl Hits {
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn add(&mut self, rect: Rect, action: Action) {
        self.entries.push((rect, action));
    }

    /// The action under `(x, y)`, with a bar's `SeekTo`/`SetVolume` fraction
    /// filled in from where in the registered rect the point falls.
    ///
    /// A seek fraction is `(x - left) / width`, so the left edge is 0.0 and
    /// the middle column of an even-width bar is exactly 0.5. A volume
    /// fraction is `(x - left) / (width - 1)`, so the last cell is 1.0: full
    /// volume is reachable, and clicking the thumb at full volume keeps it.
    pub fn resolve(&self, x: u16, y: u16) -> Option<Action> {
        let (rect, action) = self.entry_at(x, y)?;
        let off = f32::from(x.saturating_sub(rect.x));
        let frac = |span: u16| (off / f32::from(span.max(1))).clamp(0.0, 1.0);
        Some(match action {
            Action::SeekTo(_) => Action::SeekTo(frac(rect.width)),
            Action::SetVolume(_) => Action::SetVolume(frac(rect.width.saturating_sub(1))),
            Action::Overlay(OverlayAction::PromptCursor(_)) => Action::Overlay(
                OverlayAction::PromptCursor(usize::from(x.saturating_sub(rect.x))),
            ),
            other => other.clone(),
        })
    }

    /// The registered action as-is (no fraction filled in); tests use it to
    /// find which cells a control covers.
    #[cfg(test)]
    pub fn at(&self, x: u16, y: u16) -> Option<&Action> {
        self.entry_at(x, y).map(|(_, a)| a)
    }

    /// Every registered `(rect, action)`, in registration order.
    #[cfg(test)]
    pub fn entries(&self) -> &[(Rect, Action)] {
        &self.entries
    }

    fn entry_at(&self, x: u16, y: u16) -> Option<(Rect, &Action)> {
        let p = ratatui::layout::Position::new(x, y);
        self.entries
            .iter()
            .rev()
            .find(|(r, _)| !r.is_empty() && r.contains(p))
            .map(|(r, a)| (*r, a))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_returns_none_outside_every_rect() {
        let mut h = Hits::default();
        h.add(Rect::new(2, 2, 3, 3), Action::PlayPause);
        assert_eq!(h.at(1, 2), None);
        assert_eq!(h.at(5, 2), None);
        assert_eq!(h.at(2, 5), None);
        assert_eq!(h.at(3, 3), Some(&Action::PlayPause));
    }

    #[test]
    fn later_registration_wins_on_overlap() {
        let mut h = Hits::default();
        h.add(Rect::new(0, 0, 10, 10), Action::Next);
        h.add(
            Rect::new(2, 2, 3, 3),
            Action::Overlay(OverlayAction::Dismiss),
        );
        assert_eq!(h.at(3, 3), Some(&Action::Overlay(OverlayAction::Dismiss)));
        assert_eq!(h.at(8, 8), Some(&Action::Next));
    }

    #[test]
    fn clear_empties_the_registry() {
        let mut h = Hits::default();
        h.add(Rect::new(0, 0, 4, 4), Action::Prev);
        h.clear();
        assert_eq!(h.at(1, 1), None);
    }

    #[test]
    fn resolve_fills_in_the_prompt_column() {
        let mut h = Hits::default();
        h.add(
            Rect::new(10, 3, 20, 1),
            Action::Overlay(OverlayAction::PromptCursor(0)),
        );
        assert_eq!(
            h.resolve(14, 3),
            Some(Action::Overlay(OverlayAction::PromptCursor(4)))
        );
    }

    #[test]
    fn zero_size_rect_never_matches() {
        let mut h = Hits::default();
        h.add(Rect::new(3, 3, 0, 5), Action::ToggleLike);
        h.add(Rect::new(3, 3, 5, 0), Action::ToggleLike);
        assert_eq!(h.at(3, 3), None);
    }

    #[test]
    fn the_volume_bar_reaches_both_ends() {
        let mut h = Hits::default();
        h.add(Rect::new(10, 0, 11, 1), Action::SetVolume(0.0));
        assert_eq!(h.resolve(10, 0), Some(Action::SetVolume(0.0)));
        assert_eq!(h.resolve(15, 0), Some(Action::SetVolume(0.5)));
        assert_eq!(
            h.resolve(20, 0),
            Some(Action::SetVolume(1.0)),
            "last cell is 100%"
        );
        // One cell: no division by zero.
        let mut h = Hits::default();
        h.add(Rect::new(3, 0, 1, 1), Action::SetVolume(0.0));
        assert!(matches!(h.resolve(3, 0), Some(Action::SetVolume(f)) if f.is_finite()));
    }

    #[test]
    fn the_seek_bar_keeps_its_left_edge_fraction() {
        let mut h = Hits::default();
        h.add(Rect::new(0, 0, 10, 1), Action::SeekTo(0.0));
        assert_eq!(h.resolve(5, 0), Some(Action::SeekTo(0.5)));
        assert_eq!(h.resolve(9, 0), Some(Action::SeekTo(0.9)));
    }
}
