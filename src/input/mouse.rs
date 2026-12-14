//! Mouse handling: classify raw crossterm events into gestures, resolve the
//! cell under the pointer against the last frame's hit registry, and dispatch.

use super::{KeyCtx, browse, common, go_to_screen, now_playing, overlay_key, screen_key, sidebar};
use crate::player::{cycle_repeat, cycle_shuffle, seek_target_ms, skip_to_queue_row};
use crate::state::{AppState, Fetch, Focus, ListFilter, LyricsState, SIDEBAR_ENTRIES, Screen};
use crate::ui::{
    Action, HeroButton, ListId, OverlayAction, SEARCH_LINKS, SEARCH_TRACKS, ScrollArea,
    prompt_cursor_for_column,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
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
    /// The last press was taken by an overlay. A click that closes an overlay
    /// (outside it, or Yes) leaves the screen underneath on the next frame,
    /// so the rest of that press (a drag, the release, the second half of a
    /// double click) must not act there.
    overlay_owned: bool,
    /// What the left button went down on, for the rest of that press: only
    /// a drag that started on the seek bar seeks, and only one that started
    /// on the volume bar sets the volume.
    origin: Option<Action>,
}

impl Clicks {
    /// The target the press `gesture` belongs to went down on. A left press
    /// (click or double click) records its own target; its drags share it,
    /// and its release ends it. A right press clears it: a left drag never
    /// belongs to one. The wheel is not part of a press.
    pub fn press_origin(&mut self, gesture: Gesture, action: Option<&Action>) -> Option<Action> {
        match gesture {
            Gesture::Click | Gesture::Double => {
                self.origin = action.cloned();
                self.origin.clone()
            }
            Gesture::Right => {
                self.origin = None;
                None
            }
            Gesture::Drag => self.origin.clone(),
            Gesture::Release => self.origin.take(),
            Gesture::ScrollUp | Gesture::ScrollDown => None,
        }
    }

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
                    self.overlay_owned = false;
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

    /// Marks the press just classified as taken by an overlay.
    pub fn own_by_overlay(&mut self) {
        self.overlay_owned = true;
    }

    /// Whether `gesture`, arriving with no overlay open, belongs to a press
    /// an overlay took (one that closed it) and must not reach the screen.
    /// The whole press is the overlay's: its drags (the mark is kept), and its
    /// release or second click (the mark is cleared). A fresh click clears it
    /// in `classify`, so a lost release cannot leave it set.
    pub fn swallow_after_overlay(&mut self, gesture: Gesture) -> bool {
        match gesture {
            Gesture::Drag => self.overlay_owned,
            Gesture::Release | Gesture::Double => std::mem::take(&mut self.overlay_owned),
            _ => false,
        }
    }
}

pub fn handle_mouse(ctx: &mut KeyCtx<'_>, ev: MouseEvent) {
    route_mouse(ctx, ev);
    common::settle_drawer(ctx.app);
}

fn route_mouse(ctx: &mut KeyCtx<'_>, ev: MouseEvent) {
    let Some(gesture) = ctx.clicks.classify(&ev, Instant::now()) else {
        return;
    };
    let action = ctx.hits.resolve(ev.column, ev.row);
    // Every press records its target, an overlay's included, so no earlier
    // press's origin outlives it.
    let origin = ctx.clicks.press_origin(gesture, action.as_ref());
    // An open overlay takes every gesture, as it takes every key: only its
    // own targets act, and nothing reaches the screen behind it.
    if overlay_open(ctx.app) {
        ctx.app.seek_drag = None;
        if matches!(gesture, Gesture::Click | Gesture::Double) {
            ctx.clicks.own_by_overlay();
        }
        if let Some(op) = overlay_op(action.as_ref(), gesture, ctx.app) {
            ctx.app.status = None;
            if let Some(code) = overlay_state_op(ctx.app, op) {
                overlay_key(ctx, KeyEvent::from(code));
            }
        }
        return;
    }
    if ctx.clicks.swallow_after_overlay(gesture) {
        return;
    }
    match seek_step(ctx.app, origin.as_ref(), action.as_ref(), gesture) {
        SeekStep::Seek(f) => seek_to(ctx, f),
        SeekStep::Held => {}
        SeekStep::Pass => {
            if let Some(action) = action {
                dispatch(ctx, action, gesture, origin.as_ref());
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

/// A click on the seek bar seeks at once. A drag that started on the bar
/// (`origin`) only moves the drawn thumb (`app.seek_drag`), including while
/// the pointer strays off the bar, and the release, wherever it lands, sends
/// the one seek. Seeking on every drag event sent one per cell crossed. A
/// drag that started anywhere else never seeks, and any press off the bar
/// drops a held thumb, so a release lost outside the window cannot seek later.
fn seek_step(
    app: &mut AppState,
    origin: Option<&Action>,
    action: Option<&Action>,
    gesture: Gesture,
) -> SeekStep {
    let from_bar = matches!(origin, Some(Action::SeekTo(_)));
    match (gesture, action) {
        (Gesture::Release, _) => match app.seek_drag.take() {
            Some(f) if from_bar => SeekStep::Seek(f),
            _ => SeekStep::Pass,
        },
        (Gesture::Click | Gesture::Double, Some(Action::SeekTo(f))) => {
            app.seek_drag = None;
            SeekStep::Seek(*f)
        }
        (Gesture::Click | Gesture::Double | Gesture::Right, _) => {
            app.seek_drag = None;
            SeekStep::Pass
        }
        (Gesture::Drag, Some(Action::SeekTo(f))) if from_bar => {
            app.seek_drag = Some(*f);
            SeekStep::Held
        }
        (Gesture::Drag, _) if from_bar && app.seek_drag.is_some() => SeekStep::Held,
        _ => SeekStep::Pass,
    }
}

fn overlay_open(app: &AppState) -> bool {
    open_overlay(app).is_some()
}

/// The four overlays, one open at a time as far as input is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Overlay {
    Confirm,
    Prompt,
    Picker,
    QuickJump,
}

/// The overlay that gets input: the same order `overlay_key` hands keys out
/// and `render_overlays` draws in.
fn open_overlay(app: &AppState) -> Option<Overlay> {
    if app.pending_confirm.is_some() {
        Some(Overlay::Confirm)
    } else if app.text_prompt.is_some() {
        Some(Overlay::Prompt)
    } else if app.playlist_picker.is_some() {
        Some(Overlay::Picker)
    } else if app.quick_jump.is_some() {
        Some(Overlay::QuickJump)
    } else {
        None
    }
}

/// What a gesture on an overlay target does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OverlayOp {
    /// Press this key on the open overlay, through its own key handler.
    Key(KeyCode),
    /// Move the picker's or palette's cursor to this row.
    SelectRow(usize),
    /// Move the cursor to this row, then press Enter.
    ActivateRow(usize),
    /// Put the prompt's text cursor at this char index.
    PlaceCursor(usize),
}

/// The overlay operation for `gesture` on `action`, or `None` when it does
/// nothing. Only a target of the overlay that is open acts; anything else
/// (the screen's own targets, another overlay's left over from an earlier
/// frame) is ignored. A click or double click presses a button; on a row a
/// click selects and a double click activates, as on a table; the wheel over
/// a row moves the cursor as Up/Down do. Rows are checked against what the
/// overlay shows now, so a stale or out-of-range row, or a list that is
/// loading or empty, does nothing.
fn overlay_op(action: Option<&Action>, gesture: Gesture, app: &AppState) -> Option<OverlayOp> {
    let Some(Action::Overlay(action)) = action else {
        return None;
    };
    let overlay = open_overlay(app)?;
    let row_len = |row: usize| match (overlay, action) {
        (Overlay::Picker, OverlayAction::PickRow(_)) => {
            Some(app.picker_display().len()).filter(|&len| row < len)
        }
        (Overlay::QuickJump, OverlayAction::JumpRow(_)) => {
            Some(app.quick_jump_matches().len()).filter(|&len| row < len)
        }
        _ => None,
    };
    match (gesture, action) {
        (
            Gesture::ScrollUp | Gesture::ScrollDown,
            OverlayAction::PickRow(i) | OverlayAction::JumpRow(i),
        ) => {
            row_len(*i)?;
            Some(OverlayOp::Key(if gesture == Gesture::ScrollUp {
                KeyCode::Up
            } else {
                KeyCode::Down
            }))
        }
        (Gesture::Click | Gesture::Double, _) => {
            use OverlayAction as A;
            Some(match (overlay, action) {
                // A click outside a confirm is No, never Yes.
                (Overlay::Confirm, A::Dismiss | A::ConfirmNo) => OverlayOp::Key(KeyCode::Char('n')),
                (Overlay::Confirm, A::ConfirmYes) => OverlayOp::Key(KeyCode::Char('y')),
                (_, A::Dismiss) => OverlayOp::Key(KeyCode::Esc),
                (Overlay::Prompt, A::PromptOk) => OverlayOp::Key(KeyCode::Enter),
                (Overlay::Prompt, A::PromptCancel) => OverlayOp::Key(KeyCode::Esc),
                (Overlay::Prompt, A::PromptCursor(col)) => {
                    let prompt = app.text_prompt.as_ref()?;
                    OverlayOp::PlaceCursor(prompt_cursor_for_column(
                        &prompt.query,
                        prompt.cursor,
                        *col,
                    ))
                }
                (_, A::PickRow(i) | A::JumpRow(i)) => {
                    row_len(*i)?;
                    if gesture == Gesture::Click {
                        OverlayOp::SelectRow(*i)
                    } else {
                        OverlayOp::ActivateRow(*i)
                    }
                }
                _ => return None,
            })
        }
        _ => None,
    }
}

/// Applies the state half of `op` to the open overlay and returns the key it
/// then presses, if any, for `overlay_key` to hand to that overlay's handler.
fn overlay_state_op(app: &mut AppState, op: OverlayOp) -> Option<KeyCode> {
    let select = |app: &mut AppState, row: usize| {
        if let Some(picker) = &mut app.playlist_picker {
            picker.selected = row;
        } else if let Some(qj) = &mut app.quick_jump {
            qj.selected = row;
        }
    };
    match op {
        OverlayOp::Key(code) => Some(code),
        OverlayOp::SelectRow(row) => {
            select(app, row);
            None
        }
        OverlayOp::ActivateRow(row) => {
            select(app, row);
            Some(KeyCode::Enter)
        }
        OverlayOp::PlaceCursor(index) => {
            if let Some(prompt) = &mut app.text_prompt {
                prompt.cursor = index.min(prompt.query.chars().count());
            }
            None
        }
    }
}

/// Applies `action` for `gesture`, through the same player calls and state
/// changes as the matching keys. Rows follow `row_op`, buttons `button_acts`.
/// Seeking is `seek_step`'s.
/// Whether `gesture` on button `action` presses it. A double click always
/// follows a click on the same cell, so a button acts on the click alone:
/// a toggle, play/pause or the drawer pressed twice would undo itself. Next,
/// Previous and a lyric line act on both (each press is one more step). A
/// panel queue row skips only on a double click, as table rows play only on
/// one. The volume bar also follows a drag that started on it.
fn button_acts(action: &Action, gesture: Gesture, origin: Option<&Action>) -> bool {
    match action {
        Action::Next | Action::Prev | Action::SeekToLine(_) => {
            matches!(gesture, Gesture::Click | Gesture::Double)
        }
        Action::PlayQueueRow(_) => gesture == Gesture::Double,
        Action::SetVolume(_) => {
            gesture == Gesture::Click
                || (gesture == Gesture::Drag && matches!(origin, Some(Action::SetVolume(_))))
        }
        _ => gesture == Gesture::Click,
    }
}

/// The volume a volume-bar fraction sets. Setting one by hand ends a mute,
/// so `m` afterwards mutes again rather than restoring the old level.
fn mouse_volume(app: &mut AppState, f: f32) -> u16 {
    app.muted_volume = None;
    (f64::from(f.clamp(0.0, 1.0)) * f64::from(u16::MAX)).round() as u16
}

/// Puts the keyboard's rail cursor on the rail entry for `screen`, as a click
/// on it leaves it; a screen with no entry leaves the cursor alone.
fn rail_cursor(app: &mut AppState, screen: Screen) {
    if let Some(i) = SIDEBAR_ENTRIES.iter().position(|(_, s)| *s == screen) {
        app.sidebar_sel = i;
    }
}

fn dispatch(ctx: &mut KeyCtx<'_>, action: Action, gesture: Gesture, origin: Option<&Action>) {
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
            // The artist/album links have no cursor to move.
            Some(RowOp::Scroll(list, code))
                if list != SEARCH_LINKS && table_len(ctx.app, list).is_some() =>
            {
                ctx.app.nav.focus = Focus::Main;
                screen_key(ctx, KeyEvent::from(code));
            }
            Some(RowOp::Scroll(..)) | None => {}
        },
        _ if matches!(gesture, Gesture::ScrollUp | Gesture::ScrollDown) => {
            match wheel_op(&action, gesture) {
                Some(WheelOp::Drawer(down)) if ctx.app.drawer_open => {
                    sidebar::wheel_drawer(ctx.app, down)
                }
                Some(WheelOp::Help(code)) if *ctx.app.nav.top() == Screen::Help => {
                    browse::help_scroll(&mut ctx.scroll.help, code);
                }
                _ => {}
            }
        }
        _ if !button_acts(&action, gesture, origin) => {}
        Action::SetVolume(f) => {
            let volume = mouse_volume(ctx.app, f);
            let _ = ctx.spirc.set_volume(volume);
        }
        Action::Goto(screen) => {
            ctx.app.drawer_open = false;
            go_to_screen(ctx, screen);
            rail_cursor(ctx.app, screen);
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
        // Search's query field: give it the keyboard, as Tab does from the
        // rail. Typing there needs no other mode.
        Action::FilterFocus if *ctx.app.nav.top() == Screen::Search => {
            ctx.app.nav.focus = Focus::Main;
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

/// What the wheel does over a region that is not a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WheelOp {
    /// Move the drawer's cursor one playlist down (`true`) or up.
    Drawer(bool),
    /// Scroll Help as this key does.
    Help(KeyCode),
}

/// The wheel over the drawer (its rows or its empty space) moves its cursor;
/// over Help it scrolls. A click on either does nothing here.
fn wheel_op(action: &Action, gesture: Gesture) -> Option<WheelOp> {
    let down = match gesture {
        Gesture::ScrollDown => true,
        Gesture::ScrollUp => false,
        _ => return None,
    };
    match action {
        Action::OpenPlaylist(_) | Action::Scroll(ScrollArea::Drawer) => Some(WheelOp::Drawer(down)),
        Action::Scroll(ScrollArea::Help) => Some(WheelOp::Help(if down {
            KeyCode::Down
        } else {
            KeyCode::Up
        })),
        _ => None,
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

/// The screen a list is drawn on.
fn list_screen(list: ListId) -> Option<Screen> {
    Some(match list {
        ListId::Liked => Screen::LikedSongs,
        ListId::Albums => Screen::SavedAlbums,
        ListId::Artists => Screen::FollowedArtists,
        ListId::Playlists => Screen::YourPlaylists,
        ListId::Queue => Screen::Queue,
        ListId::PlaylistDetail => Screen::PlaylistDetail,
        ListId::AlbumDetail => Screen::AlbumDetail,
        ListId::ArtistAlbums => Screen::ArtistDetail,
        ListId::Library => Screen::Library,
        ListId::Devices => Screen::Devices,
        ListId::Search(_) => Screen::Search,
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
        // Four fixed entries, plus the pinned playlists once loaded.
        ListId::Library => app.library_home_len(),
        ListId::Devices => match &app.devices.fetch {
            Fetch::Ready(items) => items.len(),
            _ => return None,
        },
        ListId::Search(n) => {
            let s = &app.search;
            if s.searching || s.error.is_some() || s.results.is_empty() {
                return None;
            }
            match ListId::Search(n) {
                SEARCH_TRACKS => s.results.len(),
                // Artist and album of the selected result.
                SEARCH_LINKS if s.selected < s.results.len() => 2,
                _ => return None,
            }
        }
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
        ListId::Library => &mut lib.home_selected,
        ListId::Devices => &mut app.devices.selected,
        SEARCH_TRACKS => &mut app.search.selected,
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
/// Search's artist/album links have no cursor: they press Alt+Right (the
/// selected result's artist) or Ctrl+Right (its album).
fn activate_row(ctx: &mut KeyCtx<'_>, list: ListId, row: usize) {
    if list == SEARCH_LINKS {
        if let Some(key) = search_link_key(ctx.app, row) {
            ctx.app.nav.focus = Focus::Main;
            screen_key(ctx, key);
        }
        return;
    }
    if select_row(ctx.app, list, row) {
        end_filter_edit(ctx.app, list);
        screen_key(ctx, KeyEvent::from(KeyCode::Enter));
    }
}

/// The key a Search link row stands for, while the links are on screen.
fn search_link_key(app: &AppState, row: usize) -> Option<KeyEvent> {
    if !table_len(app, SEARCH_LINKS).is_some_and(|len| row < len) {
        return None;
    }
    let modifiers = if row == 0 {
        KeyModifiers::ALT
    } else {
        KeyModifiers::CONTROL
    };
    Some(KeyEvent::new(KeyCode::Right, modifiers))
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// A press that went down on the seek bar.
    const BAR: Option<&Action> = Some(&Action::SeekTo(0.0));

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
            steps.push(seek_step(
                &mut app,
                BAR,
                Some(&Action::SeekTo(f)),
                Gesture::Drag,
            ));
        }
        assert_eq!(seeks(&steps), 0, "no seek while dragging");
        assert_eq!(app.seek_drag, Some(59.0 / 80.0), "thumb follows the drag");
        let release = seek_step(&mut app, BAR, Some(&Action::SeekTo(0.74)), Gesture::Release);
        assert_eq!(release, SeekStep::Seek(59.0 / 80.0));
        assert_eq!(app.seek_drag, None);
        // Nothing pending: a second release is not a seek.
        assert_eq!(
            seek_step(&mut app, BAR, None, Gesture::Release),
            SeekStep::Pass
        );
    }

    #[test]
    fn release_after_the_drag_left_the_bar_seeks_to_the_last_bar_position() {
        let mut app = app();
        seek_step(&mut app, BAR, Some(&Action::SeekTo(0.3)), Gesture::Drag);
        // Off the bar: over nothing, then over another control.
        assert_eq!(
            seek_step(&mut app, BAR, None, Gesture::Drag),
            SeekStep::Held
        );
        assert_eq!(
            seek_step(&mut app, BAR, Some(&Action::Next), Gesture::Drag),
            SeekStep::Held
        );
        assert_eq!(
            seek_step(&mut app, BAR, Some(&Action::Next), Gesture::Release),
            SeekStep::Seek(0.3)
        );
    }

    #[test]
    fn a_plain_click_on_the_seek_bar_seeks_immediately() {
        let mut app = app();
        assert_eq!(
            seek_step(&mut app, BAR, Some(&Action::SeekTo(0.5)), Gesture::Click),
            SeekStep::Seek(0.5)
        );
        assert_eq!(app.seek_drag, None);
        assert_eq!(
            seek_step(&mut app, BAR, Some(&Action::Next), Gesture::Click),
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

    fn playlist(n: usize) -> crate::api::library::PlaylistSummary {
        crate::api::library::PlaylistSummary {
            uri: format!("spotify:playlist:{n}"),
            name: format!("p{n}"),
            track_count: 1,
        }
    }

    #[test]
    fn library_home_rows_follow_the_pinned_playlists() {
        let mut app = app();
        app.nav.goto(Screen::Library);
        app.nav.focus = Focus::Sidebar;
        app.pinned_playlists.insert("spotify:playlist:1".into());
        // The four entries are always there; pinned rows only once loaded.
        for fetch in [
            Fetch::Loading,
            Fetch::Failed("boom".into()),
            Fetch::NotStarted,
        ] {
            app.library.playlists = fetch;
            assert_eq!(table_len(&app, ListId::Library), Some(4));
            assert!(
                !select_row(&mut app, ListId::Library, 4),
                "no pinned row yet"
            );
            assert_eq!(app.library.home_selected, 0);
            assert_eq!(app.nav.focus, Focus::Sidebar);
        }
        app.library.playlists = Fetch::Ready(vec![playlist(0), playlist(1)]);
        assert_eq!(table_len(&app, ListId::Library), Some(5));
        assert!(!select_row(&mut app, ListId::Library, 5), "out of range");
        assert!(select_row(&mut app, ListId::Library, 4));
        assert_eq!(app.library.home_selected, 4);
        assert_eq!(app.nav.focus, Focus::Main);
        // Not on screen: inert.
        app.nav.goto(Screen::Queue);
        assert!(!select_row(&mut app, ListId::Library, 1));
        assert_eq!(table_len(&app, ListId::Library), None);
    }

    #[test]
    fn device_rows_are_inert_unless_ready_and_on_screen() {
        let device = |n: usize| crate::api::devices::DeviceSummary {
            id: format!("d{n}"),
            name: format!("d{n}"),
            kind: "Speaker".into(),
            is_active: false,
            volume_percent: None,
        };
        let mut app = app();
        app.nav.goto(Screen::Devices);
        app.nav.focus = Focus::Sidebar;
        for fetch in [
            Fetch::Loading,
            Fetch::Failed("boom".into()),
            Fetch::NotStarted,
        ] {
            app.devices.fetch = fetch;
            assert!(!select_row(&mut app, ListId::Devices, 0));
            assert_eq!(table_len(&app, ListId::Devices), None, "no wheel either");
            assert_eq!(app.nav.focus, Focus::Sidebar);
        }
        app.devices.fetch = Fetch::Ready(vec![device(0), device(1)]);
        assert!(!select_row(&mut app, ListId::Devices, 2), "out of range");
        assert!(select_row(&mut app, ListId::Devices, 1));
        assert_eq!(app.devices.selected, 1);
        // A double click is Activate, which presses Enter (transfer).
        assert_eq!(
            row_op(
                &Action::Select {
                    list: ListId::Devices,
                    row: 1
                },
                Gesture::Double
            ),
            Some(RowOp::Activate(ListId::Devices, 1))
        );
        app.nav.goto(Screen::Library);
        assert!(!select_row(&mut app, ListId::Devices, 0), "off screen");
    }

    #[test]
    fn search_rows_are_inert_while_searching_failed_empty_or_off_screen() {
        let mut app = app();
        app.nav.goto(Screen::Search);
        app.nav.focus = Focus::Sidebar;
        // Empty (typing clears the results), searching, failed.
        assert!(!select_row(&mut app, SEARCH_TRACKS, 0));
        assert_eq!(search_link_key(&app, 0), None);
        app.search.results = vec![track(0), track(1)];
        app.search.searching = true;
        assert!(!select_row(&mut app, SEARCH_TRACKS, 1));
        assert_eq!(search_link_key(&app, 0), None);
        app.search.searching = false;
        app.search.error = Some("rate limited".into());
        assert!(!select_row(&mut app, SEARCH_TRACKS, 1));
        assert_eq!(search_link_key(&app, 1), None);
        assert_eq!(app.nav.focus, Focus::Sidebar);
        app.search.error = None;
        assert!(!select_row(&mut app, SEARCH_TRACKS, 2), "out of range");
        assert!(select_row(&mut app, SEARCH_TRACKS, 1));
        assert_eq!(app.search.selected, 1);
        // The links have no cursor; a double click presses the key.
        assert!(!select_row(&mut app, SEARCH_LINKS, 0));
        assert_eq!(
            search_link_key(&app, 0),
            Some(KeyEvent::new(KeyCode::Right, KeyModifiers::ALT)),
            "artist"
        );
        assert_eq!(
            search_link_key(&app, 1),
            Some(KeyEvent::new(KeyCode::Right, KeyModifiers::CONTROL)),
            "album"
        );
        assert_eq!(search_link_key(&app, 2), None);
        assert_eq!(table_len(&app, ListId::Search(2)), None, "no third column");
        app.nav.goto(Screen::Library);
        assert!(!select_row(&mut app, SEARCH_TRACKS, 0), "off screen");
        assert_eq!(search_link_key(&app, 0), None);
    }

    // ---- Overlays (Task 10) ----

    use crate::state::{
        ConfirmAction, PendingConfirm, PlaylistPicker, QuickJump, QuickJumpKind, TextPrompt,
        TextPromptAction,
    };
    use crate::ui::{Hits, OverlayAction};

    /// The hit registry of one whole frame of `app` at `w`x`h`.
    fn frame_hits(w: u16, h: u16, app: &AppState) -> Hits {
        use ratatui::{Terminal, backend::TestBackend};
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        let mut scroll = crate::ui::ScrollState::default();
        let mut images = crate::ui::ImageState::default();
        terminal
            .draw(|f| crate::ui::render(f, app, &mut scroll, &mut images))
            .unwrap();
        scroll.hits
    }

    /// The first cell (row by row) whose registered action is `want`.
    fn cell_of(hits: &Hits, w: u16, h: u16, want: &Action) -> Option<(u16, u16)> {
        (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .find(|&(x, y)| hits.at(x, y) == Some(want))
    }

    fn overlay(a: OverlayAction) -> Action {
        Action::Overlay(a)
    }

    fn confirm_app() -> AppState {
        let mut app = app();
        app.pending_confirm = Some(PendingConfirm {
            message: "Quit spot-tui? y/n".into(),
            action: ConfirmAction::Quit,
        });
        app
    }

    fn picker_app() -> AppState {
        let mut app = app();
        app.library.playlists = Fetch::Ready((0..4).map(playlist).collect());
        app.playlist_picker = Some(PlaylistPicker {
            track_uri: "spotify:track:t".into(),
            selected: 0,
            filter: ListFilter::default(),
        });
        app
    }

    fn quick_jump_app() -> AppState {
        let mut app = app();
        app.quick_jump = Some(QuickJump {
            filter: ListFilter::default(),
            selected: 0,
        });
        app
    }

    fn prompt_app(initial: &str) -> AppState {
        let mut app = app();
        app.text_prompt = Some(TextPrompt::new(
            "New playlist name",
            initial,
            TextPromptAction::CreatePlaylist,
        ));
        app
    }

    #[test]
    fn click_outside_confirm_is_no() {
        let app = confirm_app();
        for (w, h) in [(160, 40), (80, 24)] {
            let hits = frame_hits(w, h, &app);
            // The top-left corner is well outside the centred box.
            let outside = hits.resolve(0, 0);
            assert_eq!(outside, Some(overlay(OverlayAction::Dismiss)), "{w}x{h}");
            let no = overlay(OverlayAction::ConfirmNo);
            assert!(cell_of(&hits, w, h, &no).is_some(), "No button {w}x{h}");
            let yes = overlay(OverlayAction::ConfirmYes);
            assert!(cell_of(&hits, w, h, &yes).is_some(), "Yes button {w}x{h}");
            for g in [Gesture::Click, Gesture::Double] {
                let op = overlay_op(outside.as_ref(), g, &app);
                assert_eq!(op, overlay_op(Some(&no), g, &app), "outside is No");
                assert_eq!(op, Some(OverlayOp::Key(KeyCode::Char('n'))));
                assert_eq!(
                    overlay_op(Some(&yes), g, &app),
                    Some(OverlayOp::Key(KeyCode::Char('y')))
                );
            }
        }
        // The wheel, a right click or a drag never answers a confirm.
        for g in [
            Gesture::ScrollUp,
            Gesture::ScrollDown,
            Gesture::Right,
            Gesture::Drag,
            Gesture::Release,
        ] {
            let dismiss = overlay(OverlayAction::Dismiss);
            assert_eq!(overlay_op(Some(&dismiss), g, &app), None, "{g:?}");
            let yes = overlay(OverlayAction::ConfirmYes);
            assert_eq!(overlay_op(Some(&yes), g, &app), None, "{g:?}");
        }
    }

    #[test]
    fn click_on_rail_while_overlay_open_does_nothing() {
        for app in [
            confirm_app(),
            picker_app(),
            quick_jump_app(),
            prompt_app("x"),
        ] {
            let hits = frame_hits(160, 40, &app);
            // The rail's cell is covered by the backdrop: at most a dismiss.
            assert_eq!(hits.at(1, 4), Some(&overlay(OverlayAction::Dismiss)));
            assert_eq!(hits.at(2, 38), Some(&overlay(OverlayAction::Dismiss)));
            // Whatever a stale registry says, nothing but an overlay target acts.
            for action in [
                Action::Goto(Screen::Queue),
                Action::Next,
                Action::PlayPause,
                Action::SetVolume(0.5),
                Action::Select {
                    list: ListId::Liked,
                    row: 0,
                },
                Action::OpenDrawer,
                Action::None,
            ] {
                for g in [
                    Gesture::Click,
                    Gesture::Double,
                    Gesture::ScrollDown,
                    Gesture::Drag,
                ] {
                    assert_eq!(overlay_op(Some(&action), g, &app), None, "{action:?} {g:?}");
                }
            }
            assert_eq!(overlay_op(None, Gesture::Click, &app), None);
        }
        // Another overlay's target, left over from an earlier frame, is inert.
        let app = picker_app();
        for stale in [
            OverlayAction::ConfirmYes,
            OverlayAction::PromptOk,
            OverlayAction::PromptCursor(0),
            OverlayAction::JumpRow(0),
        ] {
            assert_eq!(
                overlay_op(Some(&overlay(stale.clone())), Gesture::Click, &app),
                None,
                "{stale:?}"
            );
        }
    }

    #[test]
    fn click_picker_row_adds_that_playlist() {
        let mut app = picker_app();
        let hits = frame_hits(80, 24, &app);
        let row = overlay(OverlayAction::PickRow(2));
        let (x, y) = cell_of(&hits, 80, 24, &row).expect("row 2 is clickable");
        let action = hits.resolve(x, y);
        // A click selects only.
        let op = overlay_op(action.as_ref(), Gesture::Click, &app);
        assert_eq!(op, Some(OverlayOp::SelectRow(2)));
        assert_eq!(overlay_state_op(&mut app, op.unwrap()), None);
        assert_eq!(app.playlist_picker.as_ref().unwrap().selected, 2);
        // A double click selects, then presses Enter: the picker's own add.
        let op = overlay_op(action.as_ref(), Gesture::Double, &app);
        assert_eq!(op, Some(OverlayOp::ActivateRow(2)));
        app.playlist_picker.as_mut().unwrap().selected = 0;
        assert_eq!(
            overlay_state_op(&mut app, op.unwrap()),
            Some(KeyCode::Enter)
        );
        let want = app.picker_display()[2].1.uri.clone();
        assert_eq!(
            super::super::overlays::picker_choice(&app).map(|(uri, _)| uri),
            Some(want)
        );
        // The wheel moves the cursor as Up/Down do.
        assert_eq!(
            overlay_op(action.as_ref(), Gesture::ScrollDown, &app),
            Some(OverlayOp::Key(KeyCode::Down))
        );
        // Out of range, or the list not ready: inert.
        let far = overlay(OverlayAction::PickRow(4));
        assert_eq!(overlay_op(Some(&far), Gesture::Double, &app), None);
        app.library.playlists = Fetch::Loading;
        assert_eq!(overlay_op(action.as_ref(), Gesture::Click, &app), None);
        assert_eq!(overlay_op(action.as_ref(), Gesture::ScrollDown, &app), None);
        let hits = frame_hits(80, 24, &app);
        assert_eq!(
            cell_of(&hits, 80, 24, &overlay(OverlayAction::PickRow(0))),
            None
        );
    }

    #[test]
    fn click_quick_jump_row_jumps() {
        let mut app = quick_jump_app();
        let hits = frame_hits(80, 24, &app);
        let row = overlay(OverlayAction::JumpRow(3));
        let (x, y) = cell_of(&hits, 80, 24, &row).expect("row 3 is clickable");
        let action = hits.resolve(x, y);
        assert_eq!(
            overlay_op(action.as_ref(), Gesture::Click, &app),
            Some(OverlayOp::SelectRow(3))
        );
        let op = overlay_op(action.as_ref(), Gesture::Double, &app).unwrap();
        assert_eq!(op, OverlayOp::ActivateRow(3));
        assert_eq!(overlay_state_op(&mut app, op), Some(KeyCode::Enter));
        assert_eq!(app.quick_jump.as_ref().unwrap().selected, 3);
        // Row 3 of the empty-query palette is "[Go] Liked Songs".
        assert!(matches!(
            super::super::overlays::quick_jump_choice(&app),
            Some(QuickJumpKind::Screen(Screen::LikedSongs))
        ));
        let len = app.quick_jump_matches().len();
        let past = overlay(OverlayAction::JumpRow(len));
        assert_eq!(overlay_op(Some(&past), Gesture::Click, &app), None);
        // Outside the palette dismisses it, as Esc does.
        assert_eq!(
            overlay_op(Some(&overlay(OverlayAction::Dismiss)), Gesture::Click, &app),
            Some(OverlayOp::Key(KeyCode::Esc))
        );
    }

    #[test]
    fn click_in_prompt_field_places_the_cursor() {
        let mut app = prompt_app("hello");
        let hits = frame_hits(80, 24, &app);
        let (x, y) = (0..80)
            .flat_map(|x| (0..24).map(move |y| (x, y)))
            .find(|&(x, y)| {
                matches!(
                    hits.at(x, y),
                    Some(Action::Overlay(OverlayAction::PromptCursor(_)))
                )
            })
            .expect("the field is clickable");
        // The leftmost field cell is column 0; two to its right is column 2.
        assert_eq!(
            hits.resolve(x + 2, y),
            Some(overlay(OverlayAction::PromptCursor(2)))
        );
        let op = overlay_op(hits.resolve(x + 2, y).as_ref(), Gesture::Click, &app).unwrap();
        assert_eq!(op, OverlayOp::PlaceCursor(2));
        assert_eq!(overlay_state_op(&mut app, op), None);
        assert_eq!(app.text_prompt.as_ref().unwrap().cursor, 2);
        // Past the end of the text: the end.
        let op = overlay_op(hits.resolve(x + 30, y).as_ref(), Gesture::Click, &app).unwrap();
        overlay_state_op(&mut app, op);
        assert_eq!(app.text_prompt.as_ref().unwrap().cursor, 5);
        // OK and Cancel are Enter and Esc.
        for (button, key) in [
            (OverlayAction::PromptOk, KeyCode::Enter),
            (OverlayAction::PromptCancel, KeyCode::Esc),
        ] {
            let a = overlay(button);
            assert!(cell_of(&hits, 80, 24, &a).is_some(), "{a:?}");
            assert_eq!(
                overlay_op(Some(&a), Gesture::Click, &app),
                Some(OverlayOp::Key(key))
            );
        }
    }

    #[test]
    fn a_double_click_that_closed_an_overlay_does_not_reach_the_screen() {
        let mut k = Clicks::default();
        let t = Instant::now();
        assert_eq!(k.classify(&left(5, 5), t), Some(Gesture::Click));
        k.own_by_overlay();
        let second = k.classify(&left(5, 5), t + Duration::from_millis(100));
        assert_eq!(second, Some(Gesture::Double));
        assert!(
            k.swallow_after_overlay(Gesture::Double),
            "the second half is swallowed"
        );
        // A fresh click is the screen's again.
        let fresh = k.classify(&left(5, 5), t + Duration::from_secs(2)).unwrap();
        assert!(!k.swallow_after_overlay(fresh));
    }

    /// Runs `gestures` (none of them with an overlay open) the way the
    /// non-overlay branch of `route_mouse` does, after a dismissing click
    /// was taken by an overlay. Returns the seek steps and the actions that
    /// would reach `dispatch`.
    fn after_dismiss(
        app: &mut AppState,
        k: &mut Clicks,
        gestures: &[(Gesture, Action)],
    ) -> (Vec<SeekStep>, Vec<Action>) {
        let (mut steps, mut dispatched) = (Vec::new(), Vec::new());
        for (g, action) in gestures {
            if k.swallow_after_overlay(*g) {
                continue;
            }
            let origin = k.press_origin(*g, Some(action));
            match seek_step(app, origin.as_ref(), Some(action), *g) {
                SeekStep::Pass if button_acts(action, *g, origin.as_ref()) => {
                    dispatched.push(action.clone())
                }
                SeekStep::Pass => {}
                step => steps.push(step),
            }
        }
        (steps, dispatched)
    }

    fn dismissing_click(k: &mut Clicks) {
        let t = Instant::now();
        assert_eq!(k.classify(&left(60, 38), t), Some(Gesture::Click));
        k.own_by_overlay();
    }

    #[test]
    fn a_dismissing_press_dragged_over_the_volume_bar_changes_nothing() {
        let mut app = app();
        let mut k = Clicks::default();
        dismissing_click(&mut k);
        let vol = |f| (Gesture::Drag, Action::SetVolume(f));
        let (steps, dispatched) = after_dismiss(
            &mut app,
            &mut k,
            &[
                vol(0.2),
                vol(0.4),
                vol(0.6),
                (Gesture::Release, Action::SetVolume(0.6)),
            ],
        );
        assert!(steps.is_empty(), "{steps:?}");
        assert!(dispatched.is_empty(), "no volume change: {dispatched:?}");
    }

    #[test]
    fn a_dismissing_press_dragged_over_the_seek_bar_does_not_seek() {
        let mut app = app();
        let mut k = Clicks::default();
        dismissing_click(&mut k);
        let (steps, dispatched) = after_dismiss(
            &mut app,
            &mut k,
            &[
                (Gesture::Drag, Action::SeekTo(0.3)),
                (Gesture::Drag, Action::SeekTo(0.5)),
                (Gesture::Release, Action::SeekTo(0.5)),
            ],
        );
        assert!(steps.is_empty(), "no seek: {steps:?}");
        assert!(dispatched.is_empty());
        assert_eq!(app.seek_drag, None, "no thumb left held");
    }

    #[test]
    fn the_next_fresh_press_after_a_dismiss_works() {
        let mut app = app();
        let mut k = Clicks::default();
        dismissing_click(&mut k);
        after_dismiss(
            &mut app,
            &mut k,
            &[
                (Gesture::Drag, Action::SeekTo(0.3)),
                (Gesture::Release, Action::SeekTo(0.3)),
            ],
        );
        // A fresh press on the seek bar, elsewhere and later.
        let t = Instant::now() + Duration::from_secs(1);
        let g = k.classify(&left(40, 38), t).unwrap();
        let (steps, _) = after_dismiss(&mut app, &mut k, &[(g, Action::SeekTo(0.7))]);
        assert_eq!(steps, vec![SeekStep::Seek(0.7)]);
        // And a drag on the volume bar reaches dispatch.
        let g = k.classify(&left(70, 38), t).unwrap();
        let (_, dispatched) = after_dismiss(
            &mut app,
            &mut k,
            &[
                (g, Action::SetVolume(0.2)),
                (Gesture::Drag, Action::SetVolume(0.4)),
            ],
        );
        assert_eq!(
            dispatched,
            vec![Action::SetVolume(0.2), Action::SetVolume(0.4)]
        );
        // A lost Release cannot leave the mark stuck: the next press clears it.
        dismissing_click(&mut k);
        let g = k
            .classify(&left(10, 10), Instant::now() + Duration::from_secs(5))
            .unwrap();
        assert!(!k.swallow_after_overlay(g));
        assert!(!k.swallow_after_overlay(Gesture::Drag));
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

    // ---- Press origin, double clicks, volume (final review) ----

    /// Runs `events` the way the non-overlay half of `route_mouse` does: the
    /// press origin, `seek_step`, then whether `dispatch` would act. Returns
    /// the seeks sent and the actions that acted.
    fn route(
        app: &mut AppState,
        k: &mut Clicks,
        events: &[(Gesture, Option<Action>)],
    ) -> (Vec<f32>, Vec<Action>) {
        let (mut seeks, mut acted) = (Vec::new(), Vec::new());
        for (g, action) in events {
            let origin = k.press_origin(*g, action.as_ref());
            match seek_step(app, origin.as_ref(), action.as_ref(), *g) {
                SeekStep::Seek(f) => seeks.push(f),
                SeekStep::Held => {}
                SeekStep::Pass => {
                    if let Some(a) = action
                        && button_acts(a, *g, origin.as_ref())
                    {
                        acted.push(a.clone());
                    }
                }
            }
        }
        (seeks, acted)
    }

    fn seek(f: f32) -> Option<Action> {
        Some(Action::SeekTo(f))
    }

    #[test]
    fn a_lost_release_then_a_click_elsewhere_does_not_seek() {
        let mut app = app();
        let mut k = Clicks::default();
        let (seeks, acted) = route(
            &mut app,
            &mut k,
            &[
                (Gesture::Click, seek(0.2)),
                (Gesture::Drag, seek(0.5)),
                // The release is lost (the pointer left the window).
                (Gesture::Click, Some(Action::Next)),
                (Gesture::Release, Some(Action::Next)),
            ],
        );
        assert_eq!(seeks, vec![0.2], "only the click on the bar seeks");
        assert_eq!(acted, vec![Action::Next]);
        assert_eq!(app.seek_drag, None, "no thumb left held");
    }

    #[test]
    fn a_drag_that_starts_off_the_bar_does_not_seek() {
        let mut app = app();
        let mut k = Clicks::default();
        let (seeks, _) = route(
            &mut app,
            &mut k,
            &[
                (Gesture::Click, None),
                (Gesture::Drag, seek(0.3)),
                (Gesture::Drag, seek(0.6)),
                (Gesture::Release, seek(0.6)),
            ],
        );
        assert!(seeks.is_empty(), "{seeks:?}");
        assert_eq!(app.seek_drag, None, "the thumb never moved");
    }

    #[test]
    fn selecting_the_title_text_across_the_seek_bar_does_not_seek() {
        // The bottom bar's title registers nothing: a press there, dragged
        // across the seek bar and released past it.
        let mut app = app();
        let mut k = Clicks::default();
        let (seeks, acted) = route(
            &mut app,
            &mut k,
            &[
                (Gesture::Click, None),
                (Gesture::Drag, None),
                (Gesture::Drag, seek(0.1)),
                (Gesture::Drag, seek(0.4)),
                (Gesture::Drag, Some(Action::SetVolume(0.3))),
                (Gesture::Release, Some(Action::SetVolume(0.3))),
            ],
        );
        assert!(seeks.is_empty(), "{seeks:?}");
        assert!(acted.is_empty(), "no volume change either: {acted:?}");
    }

    #[test]
    fn a_drag_from_the_bar_still_seeks_once_at_the_last_bar_position() {
        let mut app = app();
        let mut k = Clicks::default();
        let (seeks, acted) = route(
            &mut app,
            &mut k,
            &[
                (Gesture::Click, seek(0.1)),
                (Gesture::Drag, seek(0.3)),
                (Gesture::Drag, None),
                (Gesture::Drag, Some(Action::Next)),
                (Gesture::Release, Some(Action::Next)),
            ],
        );
        assert_eq!(seeks, vec![0.1, 0.3]);
        assert!(acted.is_empty(), "{acted:?}");
        // The press is over: a later drag without a press does nothing.
        let (seeks, _) = route(&mut app, &mut k, &[(Gesture::Drag, seek(0.9))]);
        assert!(seeks.is_empty());
    }

    #[test]
    fn the_volume_bar_follows_only_a_drag_that_started_on_it() {
        let mut app = app();
        let mut k = Clicks::default();
        let vol = |f| Some(Action::SetVolume(f));
        let (_, acted) = route(
            &mut app,
            &mut k,
            &[
                (Gesture::Click, vol(0.2)),
                (Gesture::Drag, vol(0.4)),
                (Gesture::Drag, Some(Action::Next)),
                (Gesture::Release, vol(0.5)),
            ],
        );
        assert_eq!(
            acted,
            vec![Action::SetVolume(0.2), Action::SetVolume(0.4)],
            "a drag off the bar or the release does not press Next"
        );
        let (_, acted) = route(
            &mut app,
            &mut k,
            &[
                (Gesture::Click, seek(0.5)),
                (Gesture::Drag, vol(0.4)),
                (Gesture::Release, vol(0.4)),
            ],
        );
        assert!(acted.is_empty(), "started on the seek bar: {acted:?}");
    }

    #[test]
    fn a_right_press_is_not_the_origin_of_a_left_drag() {
        let mut app = app();
        let mut k = Clicks::default();
        let (seeks, _) = route(
            &mut app,
            &mut k,
            &[
                (Gesture::Right, seek(0.5)),
                (Gesture::Drag, seek(0.6)),
                (Gesture::Release, seek(0.6)),
            ],
        );
        assert!(seeks.is_empty(), "{seeks:?}");
    }

    /// The gestures one real double click produces on one cell.
    fn double_click() -> Vec<Gesture> {
        let mut k = Clicks::default();
        let t = Instant::now();
        [t, t + Duration::from_millis(100)]
            .into_iter()
            .filter_map(|at| k.classify(&left(9, 9), at))
            .collect()
    }

    #[test]
    fn a_double_click_presses_a_button_once() {
        assert_eq!(double_click(), vec![Gesture::Click, Gesture::Double]);
        for action in [
            Action::PlayPause,
            Action::ToggleShuffle,
            Action::ToggleRepeat,
            Action::ToggleLike,
            Action::OpenDrawer,
            Action::SortBy(0),
            Action::FilterFocus,
            Action::Goto(Screen::Queue),
            Action::OpenPlaylist("spotify:playlist:p".into()),
            Action::SetVolume(0.5),
            Action::Hero(HeroButton::Play),
            Action::Hero(HeroButton::Shuffle),
            Action::Hero(HeroButton::Save),
            Action::Hero(HeroButton::Follow),
            Action::Hero(HeroButton::ViewArtist),
        ] {
            assert!(
                button_acts(&action, Gesture::Click, None),
                "{action:?} click"
            );
            assert!(
                !button_acts(&action, Gesture::Double, None),
                "{action:?}: a double click must not press it again"
            );
            let presses = double_click()
                .into_iter()
                .filter(|g| button_acts(&action, *g, None))
                .count();
            assert_eq!(presses, 1, "{action:?}");
        }
    }

    #[test]
    fn next_prev_and_lyric_lines_act_on_each_click() {
        for action in [Action::Next, Action::Prev, Action::SeekToLine(2)] {
            for g in [Gesture::Click, Gesture::Double] {
                assert!(button_acts(&action, g, None), "{action:?} {g:?}");
            }
            for g in [Gesture::Right, Gesture::Drag, Gesture::Release] {
                assert!(!button_acts(&action, g, None), "{action:?} {g:?}");
            }
        }
    }

    #[test]
    fn a_panel_queue_row_skips_only_on_double_click() {
        for i in [0, 1, 3] {
            let row = Action::PlayQueueRow(i);
            assert!(
                !button_acts(&row, Gesture::Click, None),
                "a click never skips"
            );
            assert!(button_acts(&row, Gesture::Double, None));
            let skips: usize = double_click()
                .into_iter()
                .filter(|g| button_acts(&row, *g, None))
                .map(|_| crate::player::queue_row_skips(i))
                .sum();
            assert_eq!(skips, i + 1, "row {i}: one double click skips i+1");
        }
    }

    #[test]
    fn mouse_volume_clears_the_remembered_mute() {
        let mut app = app();
        app.muted_volume = Some(30_000);
        assert_eq!(mouse_volume(&mut app, 1.0), u16::MAX);
        assert_eq!(app.muted_volume, None, "un-muting is the mouse's now");
        assert_eq!(mouse_volume(&mut app, 0.0), 0);
        assert_eq!(mouse_volume(&mut app, 2.0), u16::MAX, "clamped");
    }

    #[test]
    fn a_rail_click_moves_the_rail_cursor_to_that_entry() {
        use crate::state::SIDEBAR_ENTRIES;
        let mut app = app();
        for (i, (_, screen)) in SIDEBAR_ENTRIES.iter().enumerate() {
            app.sidebar_sel = SIDEBAR_ENTRIES.len() + 3;
            rail_cursor(&mut app, *screen);
            assert_eq!(app.sidebar_sel, i, "{screen:?}");
        }
        // A screen that is not a rail entry leaves the cursor alone.
        app.sidebar_sel = 2;
        rail_cursor(&mut app, Screen::Help);
        assert_eq!(app.sidebar_sel, 2);
    }

    fn drawer_app(n: usize) -> AppState {
        let mut app = app();
        app.library.playlists = Fetch::Ready((0..n).map(playlist).collect());
        app.drawer_open = true;
        app.nav.focus = Focus::Main;
        app
    }

    #[test]
    fn the_wheel_over_the_drawer_maps_to_its_cursor() {
        for target in [
            Action::OpenPlaylist("spotify:playlist:1".into()),
            Action::Scroll(ScrollArea::Drawer),
        ] {
            assert_eq!(
                wheel_op(&target, Gesture::ScrollDown),
                Some(WheelOp::Drawer(true))
            );
            assert_eq!(
                wheel_op(&target, Gesture::ScrollUp),
                Some(WheelOp::Drawer(false))
            );
            assert_eq!(wheel_op(&target, Gesture::Click), None);
        }
        assert_eq!(wheel_op(&Action::Next, Gesture::ScrollDown), None);
    }

    #[test]
    fn the_wheel_over_the_drawer_moves_one_playlist_per_tick_clamped() {
        use crate::state::SIDEBAR_ENTRIES;
        let menu = SIDEBAR_ENTRIES.len();
        let mut app = drawer_app(3);
        app.sidebar_sel = 1;
        // From the rail: onto the first playlist, focus on the drawer.
        sidebar::wheel_drawer(&mut app, true);
        assert_eq!(app.sidebar_sel, menu);
        assert_eq!(app.nav.focus, Focus::Sidebar);
        sidebar::wheel_drawer(&mut app, true);
        assert_eq!(app.sidebar_sel, menu + 1);
        sidebar::wheel_drawer(&mut app, true);
        sidebar::wheel_drawer(&mut app, true);
        assert_eq!(app.sidebar_sel, menu + 2, "clamped at the last playlist");
        for _ in 0..5 {
            sidebar::wheel_drawer(&mut app, false);
        }
        assert_eq!(
            app.sidebar_sel, menu,
            "never up off the playlists onto the rail"
        );
        assert!(app.drawer_open);
        // No playlists: nothing to move to.
        let mut app = drawer_app(0);
        app.sidebar_sel = 2;
        sidebar::wheel_drawer(&mut app, true);
        assert_eq!(app.sidebar_sel, 2);
    }

    #[test]
    fn the_wheel_over_help_scrolls_it() {
        let help = Action::Scroll(ScrollArea::Help);
        assert_eq!(
            wheel_op(&help, Gesture::ScrollDown),
            Some(WheelOp::Help(KeyCode::Down))
        );
        assert_eq!(
            wheel_op(&help, Gesture::ScrollUp),
            Some(WheelOp::Help(KeyCode::Up))
        );
        assert_eq!(wheel_op(&help, Gesture::Click), None);
        assert!(!button_acts(&help, Gesture::Double, None));
        let mut offset = 0u16;
        for _ in 0..3 {
            let Some(WheelOp::Help(code)) = wheel_op(&help, Gesture::ScrollDown) else {
                panic!("help wheel");
            };
            assert!(browse::help_scroll(&mut offset, code));
        }
        assert_eq!(offset, 3);
        let Some(WheelOp::Help(code)) = wheel_op(&help, Gesture::ScrollUp) else {
            panic!("help wheel");
        };
        browse::help_scroll(&mut offset, code);
        assert_eq!(offset, 2);
    }

    #[test]
    fn help_registers_a_wheel_region_over_its_text() {
        let mut app = app();
        app.nav.goto(Screen::Help);
        let hits = frame_hits(160, 40, &app);
        assert!(
            cell_of(&hits, 160, 40, &Action::Scroll(ScrollArea::Help)).is_some(),
            "Help's body takes the wheel"
        );
    }
}
