//! Click hit-test registry: renderers register rects with the action a click
//! there triggers; input resolves a mouse position back to an action.

use crate::state::Screen;
use ratatui::layout::Rect;

// Wired in Task 3/4.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Goto(Screen),
    OpenDrawer,
    PlayPause,
    Next,
    Prev,
    SeekTo(f32),
    SetVolume(f32),
    ToggleShuffle,
    ToggleRepeat,
    ToggleLike,
    Select { list: ListId, row: usize },
    Activate { list: ListId, row: usize },
    PlayQueueRow(usize),
    SortBy(usize),
    FilterFocus,
    OpenPlaylist(String),
    Overlay(OverlayAction),
    None,
}

// Wired in Task 3/4.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListId {
    Liked,
    Albums,
    Artists,
    Playlists,
    PlaylistDetail,
    AlbumDetail,
    ArtistTracks,
    ArtistAlbums,
    Queue,
    Devices,
    Search(u8),
    Library,
}

/// Placeholder; the real variants arrive in Task 10.
// Wired in Task 3/4.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq)]
pub enum OverlayAction {
    Dismiss,
}

/// Rects registered this frame; later registrations sit on top.
#[derive(Debug, Clone, Default)]
pub struct Hits {
    entries: Vec<(Rect, Action)>,
}

impl Hits {
    // Wired in Task 4.
    #[allow(dead_code)]
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    // Wired in Task 4.
    #[allow(dead_code)]
    pub fn add(&mut self, rect: Rect, action: Action) {
        self.entries.push((rect, action));
    }

    pub fn at(&self, x: u16, y: u16) -> Option<&Action> {
        let p = ratatui::layout::Position::new(x, y);
        self.entries
            .iter()
            .rev()
            .find(|(r, _)| !r.is_empty() && r.contains(p))
            .map(|(_, a)| a)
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
    fn zero_size_rect_never_matches() {
        let mut h = Hits::default();
        h.add(Rect::new(3, 3, 0, 5), Action::ToggleLike);
        h.add(Rect::new(3, 3, 5, 0), Action::ToggleLike);
        assert_eq!(h.at(3, 3), None);
    }
}
