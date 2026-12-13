//! Mouse handling: classify raw crossterm events into gestures, resolve the
//! cell under the pointer against the last frame's hit registry, and dispatch.

use super::{KeyCtx, common, go_to_screen, now_playing, screen_key, sidebar};
use crate::player::{cycle_repeat, cycle_shuffle, seek_target_ms, skip_to_queue_row};
use crate::state::{AppState, Fetch, Focus, ListFilter, LyricsState, Screen};
use crate::ui::{Action, HeroButton, ListId};
use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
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
        Action::Select { .. } | Action::Activate { .. } => match row_op(&action, gesture) {
            Some(RowOp::Select(list, row)) => {
                select_row(ctx.app, list, row);
            }
            Some(RowOp::Activate(list, row)) => activate_row(ctx, list, row),
            Some(RowOp::Scroll(list, code)) if table_len(ctx.app, list).is_some() => {
                ctx.app.nav.focus = Focus::Main;
                screen_key(ctx, KeyEvent::from(code));
            }
            Some(RowOp::Scroll(..)) | None => {}
        },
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
        // The table's sort is the `o` toggle, whichever header was clicked.
        Action::SortBy(_) => {
            if let Some(list) = filter_list(ctx.app) {
                ctx.app.nav.focus = Focus::Main;
                end_filter_edit(ctx.app, list);
                screen_key(ctx, KeyEvent::from(KeyCode::Char('o')));
            }
        }
        Action::FilterFocus => {
            if let Some(list) = filter_list(ctx.app) {
                ctx.app.nav.focus = Focus::Main;
                if !filter_mut(ctx.app, list).is_some_and(|f| f.editing) {
                    screen_key(ctx, KeyEvent::from(KeyCode::Char('/')));
                }
            }
        }
        Action::Hero(button) => press_hero(ctx, button),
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

/// What a gesture on a table row does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RowOp {
    /// Move the cursor to the row.
    Select(ListId, usize),
    /// Press Enter on the row (play, open, or skip to it).
    Activate(ListId, usize),
    /// Move the list's cursor as this key does (the wheel).
    Scroll(ListId, KeyCode),
}

/// The row operation for `gesture` on a row target. The gutter (`Activate`)
/// and the rest of the row (`Select`) behave alike: a click only selects, and
/// a double click (whose first click already selected) activates, so a stray
/// click never plays or skips. Right click and drag do nothing here.
fn row_op(action: &Action, gesture: Gesture) -> Option<RowOp> {
    let (Action::Select { list, row } | Action::Activate { list, row }) = *action else {
        return None;
    };
    match gesture {
        Gesture::Click => Some(RowOp::Select(list, row)),
        Gesture::Double => Some(RowOp::Activate(list, row)),
        Gesture::ScrollUp => Some(RowOp::Scroll(list, KeyCode::Up)),
        Gesture::ScrollDown => Some(RowOp::Scroll(list, KeyCode::Down)),
        Gesture::Right | Gesture::Drag | Gesture::Release => None,
    }
}

/// The screen a table list is drawn on (table and hero screens so far).
fn list_screen(list: ListId) -> Option<Screen> {
    Some(match list {
        ListId::Liked => Screen::LikedSongs,
        ListId::Albums => Screen::SavedAlbums,
        ListId::Artists => Screen::FollowedArtists,
        ListId::Playlists => Screen::YourPlaylists,
        ListId::Queue => Screen::Queue,
        ListId::PlaylistDetail => Screen::PlaylistDetail,
        ListId::AlbumDetail => Screen::AlbumDetail,
        ListId::ArtistTracks | ListId::ArtistAlbums => Screen::ArtistDetail,
        _ => return None,
    })
}

/// How many rows `list` shows, but only while it is the screen on top and its
/// fetch is `Ready`. Hits come from the last frame, so a list that has since
/// started reloading or failed must swallow clicks rather than act on them.
/// Playlist Detail in move mode has none: reordering is key-only, and a wheel
/// step there (Up/Down) would move the track.
fn table_len(app: &AppState, list: ListId) -> Option<usize> {
    if list_screen(list)? != *app.nav.top() {
        return None;
    }
    fn ready<T>(f: &Fetch<T>) -> Option<()> {
        matches!(f, Fetch::Ready(_)).then_some(())
    }
    let lib = &app.library;
    Some(match list {
        ListId::Liked => ready(&lib.liked_songs).map(|()| app.liked_display().len())?,
        ListId::Albums => ready(&lib.saved_albums).map(|()| app.saved_albums_display().len())?,
        ListId::Artists => {
            ready(&lib.followed_artists).map(|()| app.followed_artists_display().len())?
        }
        ListId::Playlists => ready(&lib.playlists).map(|()| app.playlists_display().len())?,
        ListId::Queue => match &app.queue.fetch {
            Fetch::Ready(s) => s.queue.len(),
            _ => return None,
        },
        ListId::PlaylistDetail => {
            let pd = app.playlist_detail.as_ref()?;
            if pd.move_mode.is_some() {
                return None;
            }
            ready(&pd.tracks).map(|()| app.playlist_detail_display().len())?
        }
        ListId::AlbumDetail => match &app.album_detail.as_ref()?.detail {
            Fetch::Ready(album) => album.tracks.len(),
            _ => return None,
        },
        ListId::ArtistAlbums => match &app.artist_detail.as_ref()?.detail {
            Fetch::Ready(artist) => artist.albums.len(),
            _ => return None,
        },
        // No top-tracks data (the endpoint is gone, see `api::artist`).
        ListId::ArtistTracks => return None,
        _ => return None,
    })
}

fn selected_mut(app: &mut AppState, list: ListId) -> Option<&mut usize> {
    let lib = &mut app.library;
    Some(match list {
        ListId::Liked => &mut lib.liked_songs_selected,
        ListId::Albums => &mut lib.saved_albums_selected,
        ListId::Artists => &mut lib.followed_artists_selected,
        ListId::Playlists => &mut lib.playlists_selected,
        ListId::Queue => &mut app.queue.selected,
        ListId::PlaylistDetail => &mut app.playlist_detail.as_mut()?.selected,
        ListId::AlbumDetail => &mut app.album_detail.as_mut()?.selected,
        ListId::ArtistAlbums => &mut app.artist_detail.as_mut()?.selected,
        _ => return None,
    })
}

fn filter_mut(app: &mut AppState, list: ListId) -> Option<&mut ListFilter> {
    let lib = &mut app.library;
    Some(match list {
        ListId::Liked => &mut lib.liked_songs_filter,
        ListId::Albums => &mut lib.saved_albums_filter,
        ListId::Artists => &mut lib.followed_artists_filter,
        ListId::Playlists => &mut lib.playlists_filter,
        ListId::PlaylistDetail => &mut app.playlist_detail.as_mut()?.filter,
        _ => return None,
    })
}

/// The filterable list on screen, if it is ready: what a header (`SortBy`) or
/// title (`FilterFocus`) click acts on.
fn filter_list(app: &AppState) -> Option<ListId> {
    let list = match *app.nav.top() {
        Screen::LikedSongs => ListId::Liked,
        Screen::SavedAlbums => ListId::Albums,
        Screen::FollowedArtists => ListId::Artists,
        Screen::YourPlaylists => ListId::Playlists,
        Screen::PlaylistDetail => ListId::PlaylistDetail,
        _ => return None,
    };
    table_len(app, list).map(|_| list)
}

/// A filter being typed keeps its query and stops editing, as Enter does, so
/// the key that follows acts on the list instead of being typed.
fn end_filter_edit(app: &mut AppState, list: ListId) {
    if let Some(filter) = filter_mut(app, list) {
        filter.editing = false;
    }
}

/// Moves `list`'s cursor to `row` and focuses the main pane, if the list is on
/// screen, ready, and has that row. Returns whether it did.
fn select_row(app: &mut AppState, list: ListId, row: usize) -> bool {
    if !table_len(app, list).is_some_and(|len| row < len) {
        return false;
    }
    let Some(selected) = selected_mut(app, list) else {
        return false;
    };
    *selected = row;
    app.nav.focus = Focus::Main;
    true
}

/// Whether a hero button may act: its own detail screen is on top with its
/// fetch `Ready`, and Playlist Detail is not in move mode (which is key-only:
/// Play there would press Enter and confirm the move).
fn hero_allowed(app: &AppState, button: HeroButton) -> bool {
    use HeroButton::*;
    match *app.nav.top() {
        Screen::PlaylistDetail => {
            matches!(button, Play | Shuffle)
                && app.playlist_detail.as_ref().is_some_and(|pd| {
                    pd.move_mode.is_none() && matches!(pd.tracks, Fetch::Ready(_))
                })
        }
        Screen::AlbumDetail => {
            matches!(button, Play | Shuffle | Save | ViewArtist)
                && app
                    .album_detail
                    .as_ref()
                    .is_some_and(|d| matches!(d.detail, Fetch::Ready(_)))
        }
        Screen::ArtistDetail => {
            button == Follow
                && app
                    .artist_detail
                    .as_ref()
                    .is_some_and(|d| matches!(d.detail, Fetch::Ready(_)))
        }
        _ => false,
    }
}

/// Presses `button`'s key on the screen on top, through its own handler.
fn press_hero(ctx: &mut KeyCtx<'_>, button: HeroButton) {
    if !hero_allowed(ctx.app, button) {
        return;
    }
    ctx.app.nav.focus = Focus::Main;
    let code = match button {
        // Shuffle is the global `s`, which `screen_key` would not see.
        HeroButton::Shuffle => return cycle_shuffle(ctx.app, ctx.spirc),
        HeroButton::Play => {
            // Enter while typing a filter would only end the edit.
            if *ctx.app.nav.top() == Screen::PlaylistDetail {
                end_filter_edit(ctx.app, ListId::PlaylistDetail);
            }
            KeyCode::Enter
        }
        HeroButton::Save => KeyCode::Char('S'),
        HeroButton::Follow => KeyCode::Char('F'),
        HeroButton::ViewArtist => KeyCode::Char('v'),
    };
    screen_key(ctx, KeyEvent::from(code));
}

/// Selects `row`, then presses Enter on it through the screen's own handler.
fn activate_row(ctx: &mut KeyCtx<'_>, list: ListId, row: usize) {
    if select_row(ctx.app, list, row) {
        end_filter_edit(ctx.app, list);
        screen_key(ctx, KeyEvent::from(KeyCode::Enter));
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

    fn track(n: usize) -> crate::api::search::TrackResult {
        crate::api::search::TrackResult {
            uri: format!("spotify:track:{n}"),
            title: format!("t{n}"),
            artist: "a".into(),
            album: "b".into(),
            artist_uri: String::new(),
            album_uri: String::new(),
        }
    }

    #[test]
    fn clicks_on_a_loading_or_failed_list_do_nothing() {
        let mut app = app();
        app.nav.goto(Screen::LikedSongs);
        app.nav.focus = crate::state::Focus::Sidebar;
        app.library.liked_songs_selected = 0;
        for fetch in [
            Fetch::Loading,
            Fetch::Failed("boom".into()),
            Fetch::NotStarted,
        ] {
            app.library.liked_songs = fetch;
            assert!(!select_row(&mut app, ListId::Liked, 1));
            assert_eq!(app.library.liked_songs_selected, 0);
            assert_eq!(app.nav.focus, crate::state::Focus::Sidebar);
            assert_eq!(filter_list(&app), None, "no sort/filter while not ready");
        }
        app.library.liked_songs = Fetch::Ready(vec![track(0), track(1)]);
        assert!(!select_row(&mut app, ListId::Liked, 2), "row out of range");
        assert!(select_row(&mut app, ListId::Liked, 1));
        assert_eq!(app.library.liked_songs_selected, 1);
        assert_eq!(app.nav.focus, crate::state::Focus::Main);
        assert_eq!(filter_list(&app), Some(ListId::Liked));
    }

    #[test]
    fn a_row_of_a_list_not_on_screen_is_ignored() {
        let mut app = app();
        app.library.liked_songs = Fetch::Ready(vec![track(0), track(1)]);
        app.nav.goto(Screen::Queue);
        assert!(!select_row(&mut app, ListId::Liked, 1));
        assert_eq!(app.library.liked_songs_selected, 0);
    }

    #[test]
    fn the_queue_selects_but_never_sorts_or_filters() {
        let mut app = app();
        app.nav.goto(Screen::Queue);
        app.queue.fetch = Fetch::Ready(crate::api::queue::QueueSummary {
            currently_playing: None,
            queue: vec![track(0), track(1), track(2)],
        });
        assert!(select_row(&mut app, ListId::Queue, 2));
        assert_eq!(app.queue.selected, 2);
        assert_eq!(filter_list(&app), None);
    }

    #[test]
    fn a_row_click_selects_and_a_double_click_activates() {
        let list = ListId::Liked;
        let body = Action::Select { list, row: 3 };
        let gutter = Action::Activate { list, row: 3 };
        for target in [&body, &gutter] {
            assert_eq!(
                row_op(target, Gesture::Click),
                Some(RowOp::Select(list, 3)),
                "{target:?}: a click only selects"
            );
            assert_eq!(
                row_op(target, Gesture::Double),
                Some(RowOp::Activate(list, 3)),
                "{target:?}: double click activates"
            );
            assert_eq!(row_op(target, Gesture::Right), None);
            assert_eq!(row_op(target, Gesture::Drag), None);
            assert_eq!(row_op(target, Gesture::Release), None);
            assert_eq!(
                row_op(target, Gesture::ScrollUp),
                Some(RowOp::Scroll(list, KeyCode::Up))
            );
            assert_eq!(
                row_op(target, Gesture::ScrollDown),
                Some(RowOp::Scroll(list, KeyCode::Down))
            );
        }
        assert_eq!(row_op(&Action::Next, Gesture::Click), None);
    }

    #[test]
    fn a_double_click_on_the_gutter_activates_exactly_once() {
        // The real event sequence: press, then a second press classified Double.
        let mut k = Clicks::default();
        let t = Instant::now();
        let gutter = Action::Activate {
            list: ListId::Queue,
            row: 0,
        };
        let ops: Vec<_> = [t, t + Duration::from_millis(100)]
            .into_iter()
            .filter_map(|at| k.classify(&left(0, 4), at))
            .filter_map(|g| row_op(&gutter, g))
            .collect();
        assert_eq!(
            ops,
            vec![
                RowOp::Select(ListId::Queue, 0),
                RowOp::Activate(ListId::Queue, 0)
            ]
        );
    }

    fn detail_app(screen: Screen) -> AppState {
        use crate::state::{AlbumDetailState, ArtistDetailState, PlaylistDetailState};
        let mut app = app();
        app.nav.goto(screen);
        app.nav.focus = Focus::Sidebar;
        app.playlist_detail = Some(PlaylistDetailState {
            playlist: crate::api::library::PlaylistSummary {
                uri: "spotify:playlist:p".into(),
                name: "p".into(),
                track_count: 2,
            },
            tracks: Fetch::Loading,
            selected: 0,
            filter: ListFilter::default(),
            move_mode: None,
        });
        app.album_detail = Some(AlbumDetailState {
            album_uri: "spotify:album:a".into(),
            detail: Fetch::Loading,
            selected: 0,
        });
        app.artist_detail = Some(ArtistDetailState {
            artist_uri: "spotify:artist:r".into(),
            detail: Fetch::Loading,
            selected: 0,
        });
        app
    }

    /// `fetch` with `ready` in place of its `Ready(())`.
    fn pick<T>(fetch: &Fetch<()>, ready: T) -> Fetch<T> {
        match fetch {
            Fetch::Ready(()) => Fetch::Ready(ready),
            Fetch::Failed(e) => Fetch::Failed(e.clone()),
            Fetch::Loading => Fetch::Loading,
            Fetch::NotStarted => Fetch::NotStarted,
        }
    }

    /// Makes `list`'s fetch `fetch` (`Ready` meaning two rows).
    fn set_fetch(app: &mut AppState, list: ListId, fetch: Fetch<()>) {
        match list {
            ListId::PlaylistDetail => {
                app.playlist_detail.as_mut().unwrap().tracks =
                    pick(&fetch, vec![track(0), track(1)]);
            }
            ListId::AlbumDetail => {
                let album = crate::api::album::AlbumDetail {
                    uri: "spotify:album:a".into(),
                    name: "a".into(),
                    artist: "x".into(),
                    artist_uri: String::new(),
                    tracks: vec![track(0), track(1)],
                };
                app.album_detail.as_mut().unwrap().detail = pick(&fetch, album);
            }
            _ => {
                let album = |n: usize| crate::api::library::SavedAlbumSummary {
                    uri: format!("spotify:album:{n}"),
                    name: format!("r{n}"),
                    artist: "x".into(),
                };
                let artist = crate::api::artist::ArtistDetail {
                    uri: "spotify:artist:r".into(),
                    name: "r".into(),
                    genres: Vec::new(),
                    albums: vec![album(0), album(1)],
                };
                app.artist_detail.as_mut().unwrap().detail = pick(&fetch, artist);
            }
        }
    }

    fn selected_of(app: &AppState, list: ListId) -> usize {
        match list {
            ListId::PlaylistDetail => app.playlist_detail.as_ref().unwrap().selected,
            ListId::AlbumDetail => app.album_detail.as_ref().unwrap().selected,
            _ => app.artist_detail.as_ref().unwrap().selected,
        }
    }

    #[test]
    fn detail_rows_are_inert_while_loading_failed_or_out_of_range() {
        let cases = [
            (Screen::PlaylistDetail, ListId::PlaylistDetail),
            (Screen::AlbumDetail, ListId::AlbumDetail),
            (Screen::ArtistDetail, ListId::ArtistAlbums),
        ];
        for (screen, list) in cases {
            let mut app = detail_app(screen);
            for fetch in [
                Fetch::Loading,
                Fetch::Failed("boom".into()),
                Fetch::NotStarted,
            ] {
                set_fetch(&mut app, list, fetch);
                assert!(!select_row(&mut app, list, 1), "{list:?}");
                assert_eq!(table_len(&app, list), None, "{list:?}: no wheel either");
                assert_eq!(selected_of(&app, list), 0);
                assert_eq!(app.nav.focus, Focus::Sidebar);
            }
            set_fetch(&mut app, list, Fetch::Ready(()));
            assert!(!select_row(&mut app, list, 2), "{list:?} out of range");
            assert!(select_row(&mut app, list, 1), "{list:?} ready");
            assert_eq!(selected_of(&app, list), 1);
            assert_eq!(app.nav.focus, Focus::Main);
            // The same list is inert from any other screen.
            app.nav.goto(Screen::Queue);
            assert!(!select_row(&mut app, list, 0), "{list:?} off screen");
        }
    }

    #[test]
    fn artist_tracks_are_always_inert() {
        // No top-tracks data exists (see `api::artist`), so the list never has rows.
        let mut app = detail_app(Screen::ArtistDetail);
        set_fetch(&mut app, ListId::ArtistAlbums, Fetch::Ready(()));
        assert_eq!(table_len(&app, ListId::ArtistTracks), None);
        assert!(!select_row(&mut app, ListId::ArtistTracks, 0));
    }

    #[test]
    fn playlist_rows_and_hero_buttons_do_nothing_in_move_mode() {
        let mut app = detail_app(Screen::PlaylistDetail);
        set_fetch(&mut app, ListId::PlaylistDetail, Fetch::Ready(()));
        assert!(hero_allowed(&app, HeroButton::Play));
        assert!(hero_allowed(&app, HeroButton::Shuffle));
        app.playlist_detail.as_mut().unwrap().move_mode = Some(0);
        assert!(!select_row(&mut app, ListId::PlaylistDetail, 1));
        assert_eq!(table_len(&app, ListId::PlaylistDetail), None, "wheel inert");
        assert_eq!(filter_list(&app), None, "no sort or filter");
        for b in [
            HeroButton::Play,
            HeroButton::Shuffle,
            HeroButton::Save,
            HeroButton::Follow,
            HeroButton::ViewArtist,
        ] {
            assert!(!hero_allowed(&app, b), "{b:?}");
        }
        assert_eq!(selected_of(&app, ListId::PlaylistDetail), 0);
    }

    #[test]
    fn hero_buttons_act_only_on_their_own_ready_screen() {
        let mut app = detail_app(Screen::AlbumDetail);
        assert!(!hero_allowed(&app, HeroButton::Save), "loading");
        set_fetch(&mut app, ListId::AlbumDetail, Fetch::Ready(()));
        for b in [
            HeroButton::Play,
            HeroButton::Shuffle,
            HeroButton::Save,
            HeroButton::ViewArtist,
        ] {
            assert!(hero_allowed(&app, b), "{b:?}");
        }
        assert!(!hero_allowed(&app, HeroButton::Follow));
        let mut app = detail_app(Screen::ArtistDetail);
        set_fetch(&mut app, ListId::ArtistAlbums, Fetch::Ready(()));
        assert!(hero_allowed(&app, HeroButton::Follow));
        assert!(!hero_allowed(&app, HeroButton::Play));
        assert!(!hero_allowed(&app, HeroButton::Save));
        let mut app = detail_app(Screen::PlaylistDetail);
        set_fetch(&mut app, ListId::PlaylistDetail, Fetch::Ready(()));
        assert!(!hero_allowed(&app, HeroButton::Save));
        assert!(!hero_allowed(&app, HeroButton::Follow));
    }

    #[test]
    fn playlist_detail_filter_and_sort_follow_the_mouse() {
        let mut app = detail_app(Screen::PlaylistDetail);
        assert_eq!(filter_list(&app), None);
        set_fetch(&mut app, ListId::PlaylistDetail, Fetch::Ready(()));
        assert_eq!(filter_list(&app), Some(ListId::PlaylistDetail));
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
