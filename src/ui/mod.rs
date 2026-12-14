//! ratatui rendering: the shell (icon rail, main area, now-playing panel,
//! bottom bar; see `shell`) around the screen on show; Now Playing's main area
//! is the lyric Stage (`now_playing`).

mod art;
mod big_lyrics;
mod bottom;
mod help;
mod hero;
mod hit;
mod list;
mod lyrics_view;
mod now_playing;
mod nowplaying_text;
mod overlays;
mod panel;
mod rail;
mod screens;
mod shell;
mod table;
mod theme;

use self::art::*;
pub use self::big_lyrics::BigLyrics;
use self::big_lyrics::render_big_lyrics;
use self::bottom::*;
use self::help::*;
use self::hero::*;
pub use self::hit::{
    Action, HeroButton, Hits, ListId, OverlayAction, SEARCH_LINKS, SEARCH_TRACKS, ScrollArea,
};
use self::list::*;
pub use self::lyrics_view::word_sweep_active;
use self::lyrics_view::*;
use self::now_playing::*;
use self::nowplaying_text::*;
pub use self::overlays::prompt_cursor_for_column;
use self::overlays::*;
use self::panel::*;
use self::rail::*;
use self::screens::*;
pub use self::shell::panel_shown;
use self::table::*;
use self::theme::*;

use crate::api::search::TrackResult;
use crate::state::*;
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Clear, List, ListItem, ListState, Padding, Paragraph, Wrap,
};
use std::time::Duration;

/// Persisted scroll offsets, one per list. Kept across frames because a fresh
/// `ListState` each frame (offset 0) makes ratatui re-pin the highlight to the
/// bottom edge on every render once the list is longer than the screen;
/// persisting the offset lets the viewport move only when the selection leaves
/// it. A separate struct from `AppState` so rendering can mutate one of these
/// while reading other `AppState` fields, which one struct would not allow.
#[derive(Default)]
pub struct ScrollState {
    pub liked_songs: ListState,
    pub saved_albums: ListState,
    pub followed_artists: ListState,
    pub playlists: ListState,
    pub playlist_detail: ListState,
    pub playlist_picker: ListState,
    pub quick_jump: ListState,
    pub queue: ListState,
    pub artist_detail: ListState,
    pub album_detail: ListState,
    /// Help's scroll offset in rendered rows, a plain `u16` for `Paragraph::scroll`:
    /// Help is read, not navigated item by item. Clamped inside `render_help` against
    /// the real height, so key handlers can change it blindly.
    pub help: u16,
    /// Click targets registered during the current frame.
    pub hits: hit::Hits,
}

/// Album art state, threaded through `render` like `ScrollState` (it is mutable
/// render-side cache, not application state).
///
/// `picker` is set once at startup; `None` means no graphics protocol is
/// available, and `render_art` then only draws the placeholder.
///
/// `cover_image` is the playing track's decoded cover with its URI.
/// `sized_covers` caches the protocol-encoded image per `(uri, width, height)`,
/// built lazily by `render_art`. A single shared protocol would re-encode and,
/// on Kitty, fully retransmit the image whenever its render size changed, so
/// every resize (or a cover shown at two sizes) lagged and could corrupt the
/// display. One entry per size seen avoids that after the first visit to each.
#[derive(Default)]
pub struct ImageState {
    pub picker: Option<ratatui_image::picker::Picker>,
    pub cover_image: Option<(String, image::DynamicImage)>,
    pub sized_covers: Vec<(String, u16, u16, ratatui_image::protocol::StatefulProtocol)>,
    /// One-shot retransmit: armed when the first sized cover is built, fired
    /// `STARTUP_RETRANSMIT_DELAY` later by clearing the cache so the next render
    /// re-encodes and retransmits. This does automatically what skipping a track and
    /// back does by hand to fix a blank first cover. The delay is a judgment call, not
    /// a proven-safe value: 700 ms was tried and corrupted every later cover in
    /// Ghostty, which was still settling the first transmission. If blank art
    /// returns, widen it; if corruption returns, it is still too short.
    pub startup_retransmit_at: Option<std::time::Instant>,
    pub startup_retransmit_done: bool,
    /// The prefetched next track's decoded cover, keyed by its URI. Separate from
    /// `cover_image` so a background prefetch can never replace what is on screen.
    /// Moved into `cover_image` when that track actually starts.
    pub prewarmed_cover: Option<(String, image::DynamicImage)>,
    /// Lyrics rendered as an image; see `big_lyrics`.
    pub big_lyrics: BigLyrics,
}

/// Delay between the first cover transmission and the one-shot retransmit; see
/// `ImageState::startup_retransmit_at`.
pub const STARTUP_RETRANSMIT_DELAY: std::time::Duration = std::time::Duration::from_millis(2000);

/// How many `(track, size)` encoded protocols `ImageState` keeps: more than the
/// handful of sizes a session produces (panel cover, resizes), so eviction is
/// rare.
pub const SIZED_COVER_CACHE_CAP: usize = 4;

pub const STARTUP_SPINNER: [char; 10] = [
    '\u{280B}', '\u{2819}', '\u{2839}', '\u{2838}', '\u{283C}', '\u{2834}', '\u{2826}', '\u{2827}',
    '\u{2807}', '\u{280F}',
];

/// Drawn while the first connect resolves (several seconds: AP resolution, auth,
/// first track load). It also holds off the first frame with real album art:
/// drawn too early after entering the alternate screen, Ghostty's kitty-graphics
/// subsystem is not ready and the first cover renders blank.
pub fn render_startup(frame: &mut Frame, tick: usize) {
    let area = frame.area();
    let spinner = STARTUP_SPINNER[tick % STARTUP_SPINNER.len()];
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(1),
        ])
        .split(area);
    frame.render_widget(
        Paragraph::new("spot-tui")
            .alignment(Alignment::Center)
            .style(Style::default().add_modifier(Modifier::BOLD).fg(ACCENT)),
        rows[1],
    );
    frame.render_widget(
        Paragraph::new(format!("{spinner} connecting to spotify\u{2026}"))
            .alignment(Alignment::Center)
            .style(Style::default().fg(DIM)),
        rows[2],
    );
}

/// Shown whenever there is no stored login: first run, after signing out, or
/// when Spotify rejected the stored one. `note` says why.
pub fn render_signed_out(frame: &mut Frame, note: Option<&str>) {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(1),
        ])
        .split(frame.area());
    let centered = |text: String, style: Style| {
        Paragraph::new(text)
            .alignment(Alignment::Center)
            .style(style)
    };
    frame.render_widget(
        centered(
            "spot-tui".to_string(),
            Style::default().add_modifier(Modifier::BOLD).fg(ACCENT),
        ),
        rows[1],
    );
    frame.render_widget(
        centered(
            "Sign in to Spotify to start listening".to_string(),
            Style::default(),
        ),
        rows[2],
    );
    if let Some(note) = note {
        frame.render_widget(
            centered(note.to_string(), Style::default().fg(DIM)),
            rows[3],
        );
    }
    frame.render_widget(
        centered(
            "Enter  sign in     q  quit".to_string(),
            Style::default().fg(DIM),
        ),
        rows[5],
    );
}

/// Columns of padding on each side of the main area's content.
const MAIN_PAD: u16 = 2;

pub fn render(
    frame: &mut Frame,
    app: &AppState,
    scroll: &mut ScrollState,
    images: &mut ImageState,
) {
    // Rebuilt every frame, so a click can only ever hit what is on screen now.
    scroll.hits.clear();
    let area = frame.area();
    let shell = shell::shell_areas(area, app.panel_visible, *app.nav.top());

    render_rail(frame, app, &mut scroll.hits, shell.rail);

    let main_block = Block::default()
        .borders(Borders::TOP)
        .border_style(focus_border_style(app.nav.focus == Focus::Main));
    let main_area = main_block.inner(shell.main);
    frame.render_widget(main_block, shell.main);
    // Breathing room between the rail's rule and the content, and before the
    // panel's rule.
    let main_area = Rect {
        x: main_area.x.saturating_add(MAIN_PAD),
        width: main_area.width.saturating_sub(MAIN_PAD * 2),
        ..main_area
    };

    match app.nav.top() {
        Screen::Search => render_search(frame, app, &mut scroll.hits, main_area),
        Screen::NowPlaying => render_stage(frame, app, images, &mut scroll.hits, main_area),
        Screen::Library => render_library_home(frame, app, &mut scroll.hits, main_area),
        Screen::LikedSongs => render_liked_songs(
            frame,
            app,
            &mut scroll.liked_songs,
            &mut scroll.hits,
            main_area,
        ),
        Screen::SavedAlbums => render_saved_albums(
            frame,
            app,
            &mut scroll.saved_albums,
            &mut scroll.hits,
            main_area,
        ),
        Screen::FollowedArtists => render_followed_artists(
            frame,
            app,
            &mut scroll.followed_artists,
            &mut scroll.hits,
            main_area,
        ),
        Screen::YourPlaylists => render_your_playlists(
            frame,
            app,
            &mut scroll.playlists,
            &mut scroll.hits,
            main_area,
        ),
        Screen::PlaylistDetail => render_playlist_detail(
            frame,
            app,
            images,
            &mut scroll.playlist_detail,
            &mut scroll.hits,
            main_area,
        ),
        Screen::Help => render_help(frame, &mut scroll.hits, main_area, &mut scroll.help),
        Screen::Queue => render_queue(frame, app, &mut scroll.queue, &mut scroll.hits, main_area),
        Screen::Devices => render_devices(frame, app, &mut scroll.hits, main_area),
        Screen::ArtistDetail => render_artist_detail(
            frame,
            app,
            images,
            &mut scroll.artist_detail,
            &mut scroll.hits,
            main_area,
        ),
        Screen::AlbumDetail => render_album_detail(
            frame,
            app,
            images,
            &mut scroll.album_detail,
            &mut scroll.hits,
            main_area,
        ),
    }
    if let Some(panel) = shell.panel {
        let cover_only = *app.nav.top() == Screen::Queue;
        render_panel(frame, app, images, &mut scroll.hits, panel, cover_only);
    }
    if app.drawer_open {
        render_drawer(frame, app, &mut scroll.hits, drawer_rect(shell.main));
    }
    let footer = Rect {
        y: shell.bottom.y,
        height: shell.bottom.height.saturating_add(shell.hint.height),
        ..area
    };
    render_bottom(frame, app, &mut scroll.hits, footer, &hint_text(app));
    render_overlays(
        frame,
        app,
        &mut scroll.playlist_picker,
        &mut scroll.quick_jump,
        &mut scroll.hits,
    );
}

/// The hint row's key reminder for whichever pane has focus. On the rail it
/// also names the entry under the cursor, since the icons alone are terse.
fn hint_text(app: &AppState) -> String {
    const KEYS: &str = "b playlists  \\ panel  ? help";
    if app.nav.focus == Focus::Main {
        return format!("Esc back  Tab rail  {KEYS}");
    }
    match sidebar_rows(app).get(app.sidebar_sel) {
        Some(SidebarRow::Menu(label, _)) => {
            format!("{label}  \u{b7}  \u{2191}/\u{2193} move  Enter open  Tab main  {KEYS}")
        }
        _ => {
            format!("\u{2191}/\u{2193} move  Enter open  Shift+P pin  Esc close  Tab main  {KEYS}")
        }
    }
}

/// Draws the active overlay, if any, over everything else this frame, so it is
/// called last. Its targets are registered last too, so they sit on top of
/// everything the frame registered before; its backdrop covers the whole
/// frame, so no click reaches the screen underneath.
pub fn render_overlays(
    frame: &mut Frame,
    app: &AppState,
    picker_list_state: &mut ListState,
    quick_jump_list_state: &mut ListState,
    hits: &mut Hits,
) {
    if let Some(confirm) = &app.pending_confirm {
        render_confirm_overlay(frame, hits, confirm);
    } else if let Some(prompt) = &app.text_prompt {
        render_text_prompt_overlay(frame, hits, prompt);
    } else if let Some(picker) = &app.playlist_picker {
        render_playlist_picker_overlay(frame, app, hits, picker, picker_list_state);
    } else if let Some(qj) = &app.quick_jump {
        render_quick_jump_overlay(frame, app, hits, qj, quick_jump_list_state);
    }
}

#[cfg(test)]
mod shell_render_tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};
    use std::collections::HashSet;

    const SCREENS: [Screen; 13] = [
        Screen::NowPlaying,
        Screen::Search,
        Screen::Library,
        Screen::LikedSongs,
        Screen::SavedAlbums,
        Screen::FollowedArtists,
        Screen::YourPlaylists,
        Screen::PlaylistDetail,
        Screen::Help,
        Screen::Queue,
        Screen::Devices,
        Screen::ArtistDetail,
        Screen::AlbumDetail,
    ];

    fn frame_hits(w: u16, h: u16, app: &AppState) -> Hits {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        let mut scroll = ScrollState::default();
        let mut images = ImageState::default();
        terminal
            .draw(|f| render(f, app, &mut scroll, &mut images))
            .unwrap();
        scroll.hits
    }

    #[test]
    fn every_screen_renders_at_tiny_and_large_sizes_without_panicking() {
        for drawer in [false, true] {
            for screen in SCREENS {
                let mut app = AppState::new(false, HashSet::new(), HashSet::new(), 0);
                app.drawer_open = drawer;
                app.nav.goto(screen);
                for (w, h) in [(1, 1), (6, 3), (40, 10), (80, 24), (160, 40)] {
                    frame_hits(w, h, &app);
                }
            }
        }
    }

    #[test]
    fn a_frame_registers_rail_and_transport_targets() {
        let app = AppState::new(false, HashSet::new(), HashSet::new(), 0);
        let hits = frame_hits(160, 40, &app);
        // Rail column, and the transport row (second from the bottom).
        assert!(matches!(hits.at(1, 4), Some(Action::Goto(_))));
        assert_eq!(hits.at(2, 38), Some(&Action::Prev));
    }

    fn any_hit(hits: &Hits, w: u16, h: u16, pred: impl Fn(&Action) -> bool) -> bool {
        (0..h).any(|y| (0..w).any(|x| hits.at(x, y).is_some_and(&pred)))
    }

    fn track(n: usize) -> TrackResult {
        TrackResult {
            uri: format!("spotify:track:{n}"),
            title: format!("\u{65e5}\u{672c}\u{8a9e} title {n}"),
            artist: format!("artist {n}"),
            album: format!("album {n}"),
            artist_uri: String::new(),
            album_uri: String::new(),
        }
    }

    /// An app on `screen` with that screen's list `Ready` with three rows.
    fn ready_app(screen: Screen) -> (AppState, ListId) {
        use crate::api::library::{FollowedArtist, PlaylistSummary, SavedAlbumSummary};
        let mut app = AppState::new(false, HashSet::new(), HashSet::new(), 0);
        app.nav.goto(screen);
        let list = match screen {
            Screen::LikedSongs => {
                app.library.liked_songs = Fetch::Ready((0..3).map(track).collect());
                ListId::Liked
            }
            Screen::SavedAlbums => {
                app.library.saved_albums = Fetch::Ready(
                    (0..3)
                        .map(|n| SavedAlbumSummary {
                            uri: format!("spotify:album:{n}"),
                            name: format!("album {n}"),
                            artist: "x".into(),
                        })
                        .collect(),
                );
                ListId::Albums
            }
            Screen::FollowedArtists => {
                app.library.followed_artists = Fetch::Ready(
                    (0..3)
                        .map(|n| FollowedArtist {
                            uri: format!("spotify:artist:{n}"),
                            name: format!("artist {n}"),
                        })
                        .collect(),
                );
                ListId::Artists
            }
            Screen::YourPlaylists => {
                app.library.playlists = Fetch::Ready(
                    (0..3)
                        .map(|n| PlaylistSummary {
                            uri: format!("spotify:playlist:{n}"),
                            name: format!("list {n}"),
                            track_count: 10,
                        })
                        .collect(),
                );
                ListId::Playlists
            }
            Screen::Queue => {
                app.queue.fetch = Fetch::Ready(crate::api::queue::QueueSummary {
                    currently_playing: Some(track(9)),
                    queue: (0..3).map(track).collect(),
                });
                ListId::Queue
            }
            _ => unreachable!(),
        };
        (app, list)
    }

    const TABLE_SCREENS: [Screen; 5] = [
        Screen::LikedSongs,
        Screen::SavedAlbums,
        Screen::FollowedArtists,
        Screen::YourPlaylists,
        Screen::Queue,
    ];

    #[test]
    fn table_screens_register_row_header_and_title_targets() {
        for screen in TABLE_SCREENS {
            // 160 columns shows the panel; 80 hides it.
            for (w, h) in [(160, 40), (80, 24)] {
                let (app, list) = ready_app(screen);
                let hits = frame_hits(w, h, &app);
                for row in 0..3 {
                    assert!(
                        any_hit(&hits, w, h, |a| *a == Action::Select { list, row }),
                        "{screen:?} {w}x{h} select {row}"
                    );
                    assert!(
                        any_hit(&hits, w, h, |a| *a == Action::Activate { list, row }),
                        "{screen:?} {w}x{h} activate {row}"
                    );
                }
                let filterable = screen != Screen::Queue;
                assert_eq!(
                    any_hit(&hits, w, h, |a| matches!(a, Action::SortBy(_))),
                    filterable,
                    "{screen:?} sort"
                );
                assert_eq!(
                    any_hit(&hits, w, h, |a| *a == Action::FilterFocus),
                    filterable,
                    "{screen:?} filter"
                );
            }
        }
    }

    #[test]
    fn table_screens_register_no_rows_while_loading() {
        for screen in TABLE_SCREENS {
            let mut app = AppState::new(false, HashSet::new(), HashSet::new(), 0);
            app.nav.goto(screen);
            let hits = frame_hits(160, 40, &app);
            assert!(!any_hit(&hits, 160, 40, |a| matches!(
                a,
                Action::Select { .. }
                    | Action::Activate { .. }
                    | Action::SortBy(_)
                    | Action::FilterFocus
            )));
        }
    }

    #[test]
    fn ready_table_screens_render_at_tiny_sizes_without_panicking() {
        for screen in TABLE_SCREENS {
            let (app, _) = ready_app(screen);
            for (w, h) in [(1, 1), (6, 3), (40, 10)] {
                frame_hits(w, h, &app);
            }
        }
    }

    /// Fails to compile when a `Screen` variant is added without updating
    /// `SCREENS`, so the coverage tests below cannot silently skip it.
    fn screen_index(screen: Screen) -> usize {
        match screen {
            Screen::NowPlaying => 0,
            Screen::Search => 1,
            Screen::Library => 2,
            Screen::LikedSongs => 3,
            Screen::SavedAlbums => 4,
            Screen::FollowedArtists => 5,
            Screen::YourPlaylists => 6,
            Screen::PlaylistDetail => 7,
            Screen::Help => 8,
            Screen::Queue => 9,
            Screen::Devices => 10,
            Screen::ArtistDetail => 11,
            Screen::AlbumDetail => 12,
        }
    }

    /// An app on `screen` with its data `Ready`, built by the fixtures the
    /// per-screen tests already use. Help has no data; NowPlaying gets synced
    /// lyrics so its lines are clickable.
    fn loaded_app(screen: Screen) -> AppState {
        use super::now_playing::stage_tests as np;
        use super::screens::{hero_screen_tests as hero, list_screen_tests as list};
        match screen {
            s if TABLE_SCREENS.contains(&s) => ready_app(s).0,
            Screen::Library => list::library_app(),
            Screen::Devices => list::devices_app(Fetch::Ready(vec![
                list::device(0, true),
                list::device(1, false),
            ])),
            Screen::Search => list::search_app(),
            Screen::PlaylistDetail => {
                hero::playlist_app(Fetch::Ready((0..4).map(hero::track).collect()))
            }
            Screen::AlbumDetail => hero::album_app(Fetch::Ready(hero::album())),
            Screen::ArtistDetail => hero::artist_app(Fetch::Ready(hero::artist())),
            Screen::NowPlaying => np::app_with(np::synced(&["one", "two", "three"]), Some(1)),
            _ => {
                let mut app = AppState::new(false, HashSet::new(), HashSet::new(), 0);
                app.nav.goto(screen);
                app
            }
        }
    }

    /// Actions that belong to the rail, panel and bottom bar, not a screen.
    fn is_chrome(a: &Action) -> bool {
        matches!(
            a,
            Action::None
                | Action::Scroll(ScrollArea::Drawer)
                | Action::Goto(_)
                | Action::PlayPause
                | Action::Next
                | Action::Prev
                | Action::SeekTo(_)
                | Action::SetVolume(_)
                | Action::ToggleShuffle
                | Action::ToggleRepeat
                | Action::ToggleLike
                | Action::PlayQueueRow(_)
        )
    }

    /// Hits that lie inside the main area and are not shell chrome.
    fn main_area_hits(w: u16, h: u16, app: &AppState) -> Vec<Action> {
        let main =
            shell::shell_areas(Rect::new(0, 0, w, h), app.panel_visible, *app.nav.top()).main;
        frame_hits(w, h, app)
            .entries()
            .iter()
            .filter(|(r, a)| !r.is_empty() && main.contains(r.as_position()) && !is_chrome(a))
            .map(|(_, a)| a.clone())
            .collect()
    }

    #[test]
    fn every_screen_registers_at_least_one_action() {
        for (i, screen) in SCREENS.into_iter().enumerate() {
            assert_eq!(screen_index(screen), i, "SCREENS order");
            let app = loaded_app(screen);
            let main = main_area_hits(160, 40, &app);
            if screen == Screen::Help {
                // Help is read-only: its main area is one wheel-only region.
                assert_eq!(
                    main,
                    vec![Action::Scroll(ScrollArea::Help)],
                    "Help main area"
                );
            } else {
                assert!(!main.is_empty(), "{screen:?} main area registered nothing");
            }
        }
    }

    #[test]
    fn no_screen_draws_a_solid_fill() {
        // The terminal may be transparent: every cell keeps its default
        // background, covers' placeholders, the panel and the drawer included.
        for screen in SCREENS {
            let mut app = loaded_app(screen);
            app.track_title = Some("Title".into());
            app.track_artist = Some("Artist".into());
            for drawer in [false, true] {
                app.drawer_open = drawer;
                let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
                let mut scroll = ScrollState::default();
                let mut images = ImageState::default();
                terminal
                    .draw(|f| render(f, &app, &mut scroll, &mut images))
                    .unwrap();
                let buf = terminal.backend().buffer();
                for y in 0..40 {
                    for x in 0..160 {
                        assert_eq!(
                            buf[(x, y)].bg,
                            ratatui::style::Color::Reset,
                            "{screen:?} drawer={drawer} ({x},{y})"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn every_loaded_screen_renders_at_small_sizes_without_panicking() {
        for screen in SCREENS {
            let app = loaded_app(screen);
            for (w, h) in [(80, 24), (40, 10), (1, 1)] {
                frame_hits(w, h, &app);
            }
        }
    }

    #[test]
    fn hits_are_rebuilt_each_frame_not_accumulated() {
        let app = AppState::new(false, HashSet::new(), HashSet::new(), 0);
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        let mut scroll = ScrollState::default();
        let mut images = ImageState::default();
        scroll.hits.add(Rect::new(70, 5, 5, 5), Action::Next);
        terminal
            .draw(|f| render(f, &app, &mut scroll, &mut images))
            .unwrap();
        assert_ne!(scroll.hits.at(72, 7), Some(&Action::Next));
    }
}
