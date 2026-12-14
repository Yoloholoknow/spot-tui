use super::*;

/// Library home (template L): the four library entries, then the pinned
/// playlists, as large rows. Enter, or a double click, opens the row.
pub(super) fn render_library_home(frame: &mut Frame, app: &AppState, hits: &mut Hits, area: Rect) {
    if area.is_empty() {
        return;
    }
    frame.render_widget(
        Paragraph::new(screen_header_line("Library", None)),
        Rect { height: 1, ..area },
    );
    let lib = &app.library;
    let count = |n: Option<usize>, unit: &str| match n {
        Some(1) => format!("1 {unit}"),
        Some(n) => format!("{n} {unit}s"),
        None => String::new(),
    };
    fn ready_len<T>(f: &Fetch<Vec<T>>) -> Option<usize> {
        match f {
            Fetch::Ready(v) => Some(v.len()),
            _ => None,
        }
    }
    let pinned = app.library_home_pinned();
    let details: Vec<String> = [
        count(ready_len(&lib.liked_songs), "song"),
        count(ready_len(&lib.saved_albums), "album"),
        count(ready_len(&lib.followed_artists), "artist"),
        count(ready_len(&lib.playlists), "playlist"),
    ]
    .into_iter()
    .chain(
        pinned
            .iter()
            .map(|p| format!("Pinned playlist{SEP}{}", songs(p.track_count as usize))),
    )
    .collect();
    let titles = LIBRARY_ENTRIES
        .iter()
        .map(|(label, _)| *label)
        .chain(pinned.iter().map(|p| p.name.as_str()));
    let rows: Vec<ListRow> = titles
        .zip(&details)
        .map(|(title, detail)| ListRow {
            title,
            detail,
            active: false,
        })
        .collect();
    let selected = lib.home_selected.min(rows.len() - 1);
    render_list_rows(
        frame,
        &rows,
        ListId::Library,
        selected,
        hits,
        below(area, 2),
    );
}

/// `area` without its top `n` rows.
fn below(area: Rect, n: u16) -> Rect {
    let n = n.min(area.height);
    Rect {
        y: area.y + n,
        height: area.height - n,
        ..area
    }
}

/// Track tables on the detail screens: position, title, artist, album. The
/// model has no duration or date added, so the mock's Time and Added columns
/// are absent. The filter's `o` sort is by artist, so that header sorts.
const DETAIL_TRACK_COLUMNS: [Column; 4] = [
    Column {
        title: "#",
        width: ColWidth::Fixed(4),
        sortable: false,
    },
    Column {
        title: "Title",
        width: ColWidth::Fill(3),
        sortable: false,
    },
    Column {
        title: "Artist",
        width: ColWidth::Fill(2),
        sortable: true,
    },
    Column {
        title: "Album",
        width: ColWidth::Fill(2),
        sortable: false,
    },
];

/// Album tracks: no album column (it is the album) and no sort.
const ALBUM_TRACK_COLUMNS: [Column; 3] = [
    Column {
        sortable: false,
        ..DETAIL_TRACK_COLUMNS[0]
    },
    Column {
        sortable: false,
        ..DETAIL_TRACK_COLUMNS[1]
    },
    Column {
        sortable: false,
        ..DETAIL_TRACK_COLUMNS[2]
    },
];

const SEP: &str = " \u{2022} ";

fn songs(n: usize) -> String {
    if n == 1 {
        "1 song".to_string()
    } else {
        format!("{n} songs")
    }
}

/// A detail screen's body while its fetch is not ready: loading or the error.
fn render_unready_body<T>(frame: &mut Frame, area: Rect, fetch: &Fetch<T>) {
    match fetch {
        Fetch::Failed(e) => render_fetch_error(frame, area, e),
        _ => render_loading(frame, area),
    }
}

/// Playlist Detail: the hero over the track table. Pinned tracks (a
/// local-only feature, see `pins.rs`) bubble to the top with the gutter's pin
/// marker. Move mode (reordering, key-only) shows array order with an arrow
/// on the moving row and no buttons; the mouse leaves it alone (see
/// `input::mouse`). The model has no owner or duration, so the meta line is
/// the song count only.
pub(super) fn render_playlist_detail(
    frame: &mut Frame,
    app: &AppState,
    images: &mut ImageState,
    state: &mut ListState,
    hits: &mut Hits,
    area: Rect,
) {
    let Some(pd) = &app.playlist_detail else {
        frame.render_widget(Paragraph::new("no playlist selected"), area);
        return;
    };
    let ready = matches!(pd.tracks, Fetch::Ready(_));
    let count = match &pd.tracks {
        Fetch::Ready(items) => items.len(),
        _ => pd.playlist.track_count as usize,
    };
    let meta = songs(count);
    let buttons = [
        ("\u{25b6} Play", Action::Hero(HeroButton::Play)),
        (SHUFFLE_LABEL, Action::Hero(HeroButton::Shuffle)),
    ];
    let moving = pd.move_mode.is_some();
    let hero = HeroView {
        kind: "Playlist",
        title: &pd.playlist.name,
        meta: &meta,
        buttons: if ready && !moving { &buttons } else { &[] },
        shuffle_on: app.shuffle,
        art: HeroArt {
            artist: &pd.playlist.name,
            album: &pd.playlist.name,
            uri: None,
        },
    };
    let rest = render_hero(frame, hero, images, hits, area);
    if !ready {
        render_unready_body(frame, rest, &pd.tracks);
        return;
    }
    let display = app.playlist_detail_display();
    let rows: Vec<Vec<String>> = display
        .iter()
        .enumerate()
        .map(|(k, (i, t))| {
            // In move mode `selected` is the moving track's array index,
            // which is also its display row.
            let pos = if moving && k == pd.selected {
                "\u{2192}".to_string()
            } else {
                (i + 1).to_string()
            };
            vec![pos, t.title.clone(), t.artist.clone(), t.album.clone()]
        })
        .collect();
    let pinned: Vec<usize> = display
        .iter()
        .enumerate()
        .filter(|(_, (_, t))| app.pinned_tracks.contains(&t.uri))
        .map(|(k, _)| k)
        .collect();
    let title = if moving {
        "MOVE MODE".to_string()
    } else {
        filter_header("Songs", &pd.filter)
    };
    let view = TableView {
        title: &title,
        list: ListId::PlaylistDetail,
        columns: &DETAIL_TRACK_COLUMNS,
        rows: &rows,
        selected: pd.selected,
        playing: playing_row(app, display.iter().map(|(_, t)| t.uri.as_str())),
        pinned: &pinned,
    };
    if moving {
        // Key hints live in the hint row; the title only names the mode.
        render_table(frame, view, state, hits, rest);
        frame.render_widget(
            Paragraph::new(title).style(Style::default().fg(WARN).add_modifier(Modifier::BOLD)),
            Rect {
                height: rest.height.min(1),
                ..rest
            },
        );
    } else {
        render_library_table(frame, view, &pd.filter, state, hits, rest);
    }
}

/// The title row and a loading or error body for a table screen whose list
/// is not ready. Returns whether it drew (the list is not `Ready`).
fn render_unready<T>(frame: &mut Frame, area: Rect, title: &str, fetch: &Fetch<T>) -> bool {
    let body = match fetch {
        Fetch::Ready(_) => return false,
        _ => table_body(area),
    };
    frame.render_widget(
        Paragraph::new(title.to_string()).style(Style::default().add_modifier(Modifier::BOLD)),
        Rect {
            height: area.height.min(1),
            ..area
        },
    );
    match fetch {
        Fetch::Failed(e) => render_fetch_error(frame, body, e),
        _ => render_loading(frame, body),
    }
    true
}

/// Draws a filterable library table: the rows, or an empty state under the
/// header, and a click on the title row starts the filter (as `/` does).
fn render_library_table(
    frame: &mut Frame,
    view: TableView<'_>,
    filter: &ListFilter,
    state: &mut ListState,
    hits: &mut Hits,
    area: Rect,
) {
    let empty = view.rows.is_empty();
    render_table(frame, view, state, hits, area);
    if empty {
        let msg = if filter.query.is_empty() {
            "nothing here yet"
        } else {
            "no matches"
        };
        render_empty_state(frame, table_body(area), msg, None);
    }
    hits.add(
        Rect {
            height: area.height.min(1),
            ..area
        },
        Action::FilterFocus,
    );
}

/// The display row of the playing track among `uris`, if listed. The playing
/// URI may be a bare id or a full `spotify:track:` URI.
fn playing_row<'a>(app: &AppState, uris: impl Iterator<Item = &'a str>) -> Option<usize> {
    let id = |u: &str| u.rsplit(':').next().unwrap_or_default().to_string();
    let want = id(app.current_track_uri.as_deref()?);
    uris.into_iter().position(|u| id(u) == want)
}

fn artist_title(t: &TrackResult) -> String {
    format!("{} \u{2014} {}", t.artist, t.title)
}

/// Track tables (Liked Songs, Queue): position, track, album. The model has no
/// duration or date added, so the mock's Added and Time columns are absent.
const TRACK_COLUMNS: [Column; 3] = [
    Column {
        title: "#",
        width: ColWidth::Fixed(4),
        sortable: false,
    },
    Column {
        title: "Artist \u{2014} Title",
        width: ColWidth::Fill(3),
        sortable: true,
    },
    Column {
        title: "Album",
        width: ColWidth::Fill(2),
        sortable: false,
    },
];

/// The queue cannot be sorted, so no header there registers `SortBy`.
const QUEUE_COLUMNS: [Column; 3] = [
    Column {
        sortable: false,
        ..TRACK_COLUMNS[0]
    },
    Column {
        sortable: false,
        ..TRACK_COLUMNS[1]
    },
    Column {
        sortable: false,
        ..TRACK_COLUMNS[2]
    },
];

pub(super) fn render_liked_songs(
    frame: &mut Frame,
    app: &AppState,
    state: &mut ListState,
    hits: &mut Hits,
    area: Rect,
) {
    let filter = &app.library.liked_songs_filter;
    let title = filter_header("Liked Songs", filter);
    if render_unready(frame, area, &title, &app.library.liked_songs) {
        return;
    }
    let display = app.liked_display();
    let rows: Vec<Vec<String>> = display
        .iter()
        .enumerate()
        .map(|(i, (_, t))| vec![(i + 1).to_string(), artist_title(t), t.album.clone()])
        .collect();
    let view = TableView {
        title: &title,
        list: ListId::Liked,
        columns: &TRACK_COLUMNS,
        rows: &rows,
        selected: app.library.liked_songs_selected,
        playing: playing_row(app, display.iter().map(|(_, t)| t.uri.as_str())),
        pinned: &[],
    };
    render_library_table(frame, view, filter, state, hits, area);
}

/// No year or track count in the model, so just title and artist.
pub(super) fn render_saved_albums(
    frame: &mut Frame,
    app: &AppState,
    state: &mut ListState,
    hits: &mut Hits,
    area: Rect,
) {
    const COLUMNS: [Column; 2] = [
        Column {
            title: "Title",
            width: ColWidth::Fill(3),
            sortable: true,
        },
        Column {
            title: "Artist",
            width: ColWidth::Fill(2),
            sortable: false,
        },
    ];
    let filter = &app.library.saved_albums_filter;
    let title = filter_header("Saved Albums", filter);
    if render_unready(frame, area, &title, &app.library.saved_albums) {
        return;
    }
    let rows: Vec<Vec<String>> = app
        .saved_albums_display()
        .iter()
        .map(|(_, a)| vec![a.name.clone(), a.artist.clone()])
        .collect();
    let view = TableView {
        title: &title,
        list: ListId::Albums,
        columns: &COLUMNS,
        rows: &rows,
        selected: app.library.saved_albums_selected,
        playing: None,
        pinned: &[],
    };
    render_library_table(frame, view, filter, state, hits, area);
}

/// One column of two-row entries. The model has no genres or follower counts,
/// so the second row is a dim "Artist" caption, as Spotify shows.
pub(super) fn render_followed_artists(
    frame: &mut Frame,
    app: &AppState,
    state: &mut ListState,
    hits: &mut Hits,
    area: Rect,
) {
    const COLUMNS: [Column; 1] = [Column {
        title: "Name",
        width: ColWidth::Fill(1),
        sortable: true,
    }];
    let filter = &app.library.followed_artists_filter;
    let title = filter_header("Followed Artists", filter);
    if render_unready(frame, area, &title, &app.library.followed_artists) {
        return;
    }
    let rows: Vec<Vec<String>> = app
        .followed_artists_display()
        .iter()
        .map(|(_, a)| vec![format!("{}\nArtist", a.name)])
        .collect();
    let view = TableView {
        title: &title,
        list: ListId::Artists,
        columns: &COLUMNS,
        rows: &rows,
        selected: app.library.followed_artists_selected,
        playing: None,
        pinned: &[],
    };
    render_library_table(frame, view, filter, state, hits, area);
}

/// Pinned playlists (local-only, since the Web API exposes no pinning) come
/// first and carry the gutter's pin marker.
pub(super) fn render_your_playlists(
    frame: &mut Frame,
    app: &AppState,
    state: &mut ListState,
    hits: &mut Hits,
    area: Rect,
) {
    const COLUMNS: [Column; 2] = [
        Column {
            title: "Name",
            width: ColWidth::Fill(1),
            sortable: true,
        },
        Column {
            title: "Tracks",
            width: ColWidth::Fixed(6),
            sortable: false,
        },
    ];
    let filter = &app.library.playlists_filter;
    let title = filter_header("Your Playlists", filter);
    if render_unready(frame, area, &title, &app.library.playlists) {
        return;
    }
    let display = app.playlists_display();
    let rows: Vec<Vec<String>> = display
        .iter()
        .map(|(_, p)| vec![p.name.clone(), p.track_count.to_string()])
        .collect();
    let pinned: Vec<usize> = display
        .iter()
        .enumerate()
        .filter(|(_, (_, p))| app.pinned_playlists.contains(&p.uri))
        .map(|(i, _)| i)
        .collect();
    let view = TableView {
        title: &title,
        list: ListId::Playlists,
        columns: &COLUMNS,
        rows: &rows,
        selected: app.library.playlists_selected,
        playing: None,
        pinned: &pinned,
    };
    render_library_table(frame, view, filter, state, hits, area);
}

/// The Connect queue: a "now playing" line above the table of what is up
/// next. A pure view: the Web API has no remove or reorder endpoint for the
/// queue (see `api::queue`), and no sort or filter either.
pub(super) fn render_queue(
    frame: &mut Frame,
    app: &AppState,
    state: &mut ListState,
    hits: &mut Hits,
    area: Rect,
) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
        ])
        .split(area);
    frame.render_widget(
        Paragraph::new(screen_header_line("Queue", Some("auto-refreshing"))),
        chunks[0],
    );
    let summary = match &app.queue.fetch {
        Fetch::Ready(summary) => summary,
        Fetch::Failed(e) => {
            render_fetch_error(frame, chunks[1].union(chunks[2]), e);
            return;
        }
        Fetch::NotStarted | Fetch::Loading => {
            render_loading(frame, chunks[1].union(chunks[2]));
            return;
        }
    };
    let now_playing = Line::from(vec![
        Span::styled("now playing  ", Style::default().fg(DIM)),
        Span::styled(
            match &summary.currently_playing {
                Some(t) => with_recommendation_marker(artist_title(t), recommended(app, &t.uri)),
                None => "(nothing)".to_string(),
            },
            Style::default().fg(ACCENT),
        ),
    ]);
    frame.render_widget(Paragraph::new(now_playing), chunks[1]);
    let rows: Vec<Vec<String>> = summary
        .queue
        .iter()
        .enumerate()
        .map(|(i, t)| {
            vec![
                (i + 1).to_string(),
                with_recommendation_marker(artist_title(t), recommended(app, &t.uri)),
                t.album.clone(),
            ]
        })
        .collect();
    let view = TableView {
        title: "Next up",
        list: ListId::Queue,
        columns: &QUEUE_COLUMNS,
        rows: &rows,
        selected: app.queue.selected,
        playing: None,
        pinned: &[],
    };
    render_table(frame, view, state, hits, chunks[2]);
    if rows.is_empty() {
        render_empty_state(frame, table_body(chunks[2]), "queue is empty", None);
    }
}

/// Connect devices (template L): one large row per device, the active one
/// marked. Enter, or a double click, transfers playback; `Shift+R` refetches
/// (unlike the queue this does not poll, see `DevicesState`).
pub(super) fn render_devices(frame: &mut Frame, app: &AppState, hits: &mut Hits, area: Rect) {
    if area.is_empty() {
        return;
    }
    frame.render_widget(
        Paragraph::new(screen_header_line(
            "Devices",
            Some("Enter transfer playback, Shift+R refresh"),
        )),
        Rect { height: 1, ..area },
    );
    let body = below(area, 2);
    match &app.devices.fetch {
        Fetch::NotStarted | Fetch::Loading => render_loading(frame, body),
        Fetch::Failed(e) => render_fetch_error(frame, body, e),
        Fetch::Ready(items) if items.is_empty() => {
            render_empty_state(
                frame,
                body,
                "no devices found",
                Some("open Spotify on another device, or press Shift+R to check again"),
            );
        }
        Fetch::Ready(items) => {
            let details: Vec<String> = items
                .iter()
                .map(|d| {
                    let mut s = d.kind.clone();
                    if let Some(v) = d.volume_percent {
                        s.push_str(&format!("{SEP}{v}%"));
                    }
                    if d.is_active {
                        s.push_str(&format!("{SEP}playing here"));
                    }
                    s
                })
                .collect();
            let rows: Vec<ListRow> = items
                .iter()
                .zip(&details)
                .map(|(d, detail)| ListRow {
                    title: &d.name,
                    detail,
                    active: d.is_active,
                })
                .collect();
            let selected = app.devices.selected.min(rows.len() - 1);
            render_list_rows(frame, &rows, ListId::Devices, selected, hits, body);
        }
    }
}

/// Artist Detail: the hero (name, genres, album count) over the albums
/// table. The model has no follower count or artist image, and no top tracks
/// (Spotify removed that endpoint, see `api::artist`), so the mock's Top
/// tracks section is absent and the albums carry the screen. Follow is
/// Shift+F; there is no key to play an artist, so no Play button.
pub(super) fn render_artist_detail(
    frame: &mut Frame,
    app: &AppState,
    images: &mut ImageState,
    state: &mut ListState,
    hits: &mut Hits,
    area: Rect,
) {
    const COLUMNS: [Column; 2] = [
        Column {
            title: "Title",
            width: ColWidth::Fill(3),
            sortable: false,
        },
        Column {
            title: "Artist",
            width: ColWidth::Fill(2),
            sortable: false,
        },
    ];
    let Some(detail) = &app.artist_detail else {
        frame.render_widget(Paragraph::new("no artist selected"), area);
        return;
    };
    let artist = match &detail.detail {
        Fetch::Ready(artist) => artist,
        unready => {
            let hero = HeroView {
                kind: "Artist",
                title: "Artist",
                meta: "",
                buttons: &[],
                shuffle_on: app.shuffle,
                art: HeroArt {
                    artist: "",
                    album: "",
                    uri: None,
                },
            };
            let rest = render_hero(frame, hero, images, hits, area);
            render_unready_body(frame, rest, unready);
            return;
        }
    };
    let albums = match artist.albums.len() {
        1 => "1 album".to_string(),
        n => format!("{n} albums"),
    };
    let meta = if artist.genres.is_empty() {
        albums
    } else {
        format!("{}{SEP}{albums}", artist.genres.join(", "))
    };
    let buttons = [("Follow", Action::Hero(HeroButton::Follow))];
    let hero = HeroView {
        kind: "Artist",
        title: &artist.name,
        meta: &meta,
        buttons: &buttons,
        shuffle_on: app.shuffle,
        art: HeroArt {
            artist: &artist.name,
            album: &artist.name,
            uri: None,
        },
    };
    let rest = render_hero(frame, hero, images, hits, area);
    let rows: Vec<Vec<String>> = artist
        .albums
        .iter()
        .map(|a| vec![a.name.clone(), a.artist.clone()])
        .collect();
    let view = TableView {
        title: "Albums",
        list: ListId::ArtistAlbums,
        columns: &COLUMNS,
        rows: &rows,
        selected: detail.selected,
        playing: None,
        pinned: &[],
    };
    render_table(frame, view, state, hits, rest);
    if rows.is_empty() {
        render_empty_state(frame, table_body(rest), "no albums for this artist", None);
    }
}

/// Album Detail: the hero (artist, song count) over the track table. `Enter`
/// (and Play) plays the album as context from the selected track, as in
/// Playlist Detail. The model has no year, cover URL or durations; the cover
/// is the real one only while one of this album's tracks is playing (the only
/// decoded cover there is), otherwise the monogram placeholder.
pub(super) fn render_album_detail(
    frame: &mut Frame,
    app: &AppState,
    images: &mut ImageState,
    state: &mut ListState,
    hits: &mut Hits,
    area: Rect,
) {
    let Some(detail) = &app.album_detail else {
        frame.render_widget(Paragraph::new("no album selected"), area);
        return;
    };
    let album = match &detail.detail {
        Fetch::Ready(album) => album,
        unready => {
            let hero = HeroView {
                kind: "Album",
                title: "Album",
                meta: "",
                buttons: &[],
                shuffle_on: app.shuffle,
                art: HeroArt {
                    artist: "",
                    album: "",
                    uri: None,
                },
            };
            let rest = render_hero(frame, hero, images, hits, area);
            render_unready_body(frame, rest, unready);
            return;
        }
    };
    let meta = format!("{}{SEP}{}", album.artist, songs(album.tracks.len()));
    let buttons = [
        ("\u{25b6} Play", Action::Hero(HeroButton::Play)),
        (SHUFFLE_LABEL, Action::Hero(HeroButton::Shuffle)),
        ("Save", Action::Hero(HeroButton::Save)),
        ("Artist", Action::Hero(HeroButton::ViewArtist)),
    ];
    let playing = playing_row(app, album.tracks.iter().map(|t| t.uri.as_str()));
    let hero = HeroView {
        kind: "Album",
        title: &album.name,
        meta: &meta,
        buttons: &buttons,
        shuffle_on: app.shuffle,
        art: HeroArt {
            artist: &album.artist,
            album: &album.name,
            uri: playing.and(app.current_track_uri.as_deref()),
        },
    };
    let rest = render_hero(frame, hero, images, hits, area);
    let rows: Vec<Vec<String>> = album
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| vec![(i + 1).to_string(), t.title.clone(), t.artist.clone()])
        .collect();
    let view = TableView {
        title: "Songs",
        list: ListId::AlbumDetail,
        columns: &ALBUM_TRACK_COLUMNS,
        rows: &rows,
        selected: detail.selected,
        playing,
        pinned: &[],
    };
    render_table(frame, view, state, hits, rest);
    if rows.is_empty() {
        render_empty_state(frame, table_body(rest), "no tracks on this album", None);
    }
}

/// Renders `query` with a block cursor at char index `cursor`: the app's one
/// text-input convention, used by every filter box, Search and the overlays.
pub(super) fn cursor_text(query: &str, cursor: usize) -> String {
    let byte_pos = query
        .char_indices()
        .nth(cursor)
        .map(|(b, _)| b)
        .unwrap_or(query.len());
    let (before, after) = query.split_at(byte_pos);
    format!("{before}\u{2588}{after}")
}

/// The screen-header row: bold title with an optional secondary fact beside it in
/// `DIM`, instead of cramming key hints into the title.
pub(super) fn screen_header_line(title: &str, meta: Option<&str>) -> Line<'static> {
    let mut spans = vec![Span::styled(
        title.to_string(),
        Style::default().add_modifier(Modifier::BOLD),
    )];
    if let Some(meta) = meta {
        spans.push(Span::styled(format!("  {meta}"), Style::default().fg(DIM)));
    }
    Line::from(spans)
}

/// `/` (start typing a filter) shows the live query with a cursor, same
/// convention as the global Search screen's own query line. Otherwise
/// shows whatever filter/sort is currently applied, if any.
pub(super) fn filter_header(title: &str, filter: &ListFilter) -> String {
    if filter.editing {
        // Cursor renders at its real position, same as Search's own
        // query line -- Left/Right move it mid-string here too.
        format!("{title}  /{}", cursor_text(&filter.query, filter.cursor))
    } else if !filter.query.is_empty() || filter.sort_alpha {
        let mut parts = Vec::new();
        if !filter.query.is_empty() {
            parts.push(format!("filter: \"{}\"", filter.query));
        }
        if filter.sort_alpha {
            parts.push("A-Z".to_string());
        }
        format!("{title}  ({})", parts.join(", "))
    } else {
        title.to_string()
    }
}

/// Like `render_display_list`, but rows are `Line`s, so a screen can colour one
/// span (a pin, playing or moving marker) independently of selection. ratatui
/// patches a span's own colour over the row's base style, so a styled marker
/// keeps its colour on the selected row while unstyled spans follow selection.
pub(super) fn render_display_list_lines<T>(
    frame: &mut Frame,
    area: Rect,
    display: &[(usize, &T)],
    selected: usize,
    line: &impl Fn(&T) -> Line<'static>,
    filter_empty: bool,
    list_state: &mut ListState,
) {
    if display.is_empty() {
        let msg = if filter_empty {
            "nothing here yet"
        } else {
            "no matches"
        };
        render_empty_state(frame, area, msg, None);
        return;
    }
    let list_items: Vec<ListItem> = display
        .iter()
        .enumerate()
        .map(|(i, (_, it))| {
            let text = line(it);
            if i == selected {
                ListItem::new(text).style(Style::default().fg(ACCENT).add_modifier(Modifier::BOLD))
            } else {
                ListItem::new(text)
            }
        })
        .collect();
    // Only `.selected` is set, keeping the `.offset` from the previous frame, so
    // ratatui scrolls only when the selection would leave the viewport.
    list_state.select(Some(selected));
    frame.render_stateful_widget(List::new(list_items), area, list_state);
}

pub(super) fn render_display_list<T>(
    frame: &mut Frame,
    area: Rect,
    display: &[(usize, &T)],
    selected: usize,
    label: &impl Fn(&T) -> String,
    filter_empty: bool,
    list_state: &mut ListState,
) {
    render_display_list_lines(
        frame,
        area,
        display,
        selected,
        &|it: &T| Line::from(label(it)),
        filter_empty,
        list_state,
    );
}

/// Results narrower than this show only the Tracks column.
const SEARCH_TWO_COLUMN_MIN_WIDTH: u16 = 60;

/// Search (template Q): the query field, the result-kind chip, then the
/// results in two columns: the tracks, and the selected track's artist and
/// album. Search only returns tracks (`api::search`) and has no key to switch
/// result kind, so the one chip, Tracks, is a label and not a button. The
/// artist and album rows open them on a double click, as Alt+Right and
/// Ctrl+Right do. A click on the query field focuses it, as Tab does.
pub(super) fn render_search(frame: &mut Frame, app: &AppState, hits: &mut Hits, area: Rect) {
    if area.is_empty() {
        return;
    }
    // The cursor renders at its real position: Left/Right move it mid-string.
    let field = Rect {
        height: 3.min(area.height),
        ..area
    };
    let query_line = format!("/ {}", cursor_text(&app.search.query, app.search.cursor));
    frame.render_widget(
        Paragraph::new(query_line).block(Block::default().borders(Borders::ALL).title("Search")),
        field,
    );
    hits.add(field, Action::FilterFocus);
    let rest = below(area, field.height);
    if rest.is_empty() {
        return;
    }
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::raw(" "),
            Span::styled(
                SEARCH_CHIPS[0],
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
            ),
        ])),
        Rect { height: 1, ..rest },
    );
    let body = below(rest, 2);

    if app.search.searching {
        render_loading(frame, body);
        return;
    }
    if let Some(err) = &app.search.error {
        render_fetch_error(frame, body, err);
        return;
    }
    if app.search.results.is_empty() {
        let headline = if !app.search.client_ready {
            "search not ready yet (loading Spotify auth\u{2026})"
        } else if app.search.query.is_empty() {
            "type a query, then Enter to search, Esc to cancel"
        } else {
            // Distinct from the empty-query message: it explains why Up/Down do nothing yet
            // (a Web API call is still to be made, not a local list to narrow).
            "press Enter to search \u{2014} this hits Spotify directly, not a live filter like Library's /"
        };
        render_empty_state(frame, body, headline, None);
        return;
    }

    let (tracks_area, links_area) = if body.width >= SEARCH_TWO_COLUMN_MIN_WIDTH {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Fill(2),
                Constraint::Length(2),
                Constraint::Fill(1),
            ])
            .split(body);
        (cols[0], Some(cols[2]))
    } else {
        (body, None)
    };

    let results = &app.search.results;
    let details: Vec<String> = results
        .iter()
        .map(|t| format!("{}{SEP}{}", t.artist, t.album))
        .collect();
    let rows: Vec<ListRow> = results
        .iter()
        .zip(&details)
        .map(|(t, detail)| ListRow {
            title: &t.title,
            detail,
            active: app.current_track_uri.as_deref() == Some(t.uri.as_str()),
        })
        .collect();
    let selected = app.search.selected.min(rows.len() - 1);
    // The chip above already says Tracks; the heading gives the count.
    let count = match rows.len() {
        1 => "1 result".to_string(),
        n => format!("{n} results"),
    };
    render_column(frame, &count, tracks_area);
    render_list_rows(
        frame,
        &rows,
        SEARCH_TRACKS,
        selected,
        hits,
        below(tracks_area, 1),
    );

    if let (Some(area), Some(track)) = (links_area, results.get(selected)) {
        render_column(frame, "Artist & album", area);
        let links = [
            ListRow {
                title: &track.artist,
                detail: "Artist  Alt+\u{2192}",
                active: false,
            },
            ListRow {
                title: &track.album,
                detail: "Album  Ctrl+\u{2192}",
                active: false,
            },
        ];
        // No cursor: these rows open, they are not a list to move through.
        render_list_rows(
            frame,
            &links,
            SEARCH_LINKS,
            usize::MAX,
            hits,
            below(area, 1),
        );
    }
}

/// The result kinds Search can show, as chips. Only tracks exist.
pub(super) const SEARCH_CHIPS: [&str; 1] = ["Tracks"];

/// A results column's dim heading row.
fn render_column(frame: &mut Frame, title: &str, area: Rect) {
    frame.render_widget(
        Paragraph::new(truncate_width(title, usize::from(area.width)))
            .style(Style::default().fg(DIM)),
        Rect {
            height: 1.min(area.height),
            ..area
        },
    );
}

#[cfg(test)]
mod cursor_text_tests {
    use super::*;

    #[test]
    fn cursor_at_zero_leads() {
        assert_eq!(cursor_text("hello", 0), "\u{2588}hello");
    }

    #[test]
    fn cursor_mid_string_splits_there() {
        assert_eq!(cursor_text("hello", 2), "he\u{2588}llo");
    }

    #[test]
    fn cursor_past_the_end_trails() {
        assert_eq!(cursor_text("hello", 99), "hello\u{2588}");
    }

    #[test]
    fn char_boundary_safe_on_multibyte_text() {
        // Same real fixture the SearchState cursor tests already use --
        // chars are 0:友 1:人 2:A 3:君, so cursor=2 sits immediately
        // before 'A', not mid-codepoint.
        assert_eq!(
            cursor_text("\u{53cb}\u{4eba}A\u{541b}", 2),
            "\u{53cb}\u{4eba}\u{2588}A\u{541b}"
        );
    }
}

#[cfg(test)]
pub(in crate::ui) mod hero_screen_tests {
    use super::*;
    use crate::api::library::{PlaylistSummary, SavedAlbumSummary};
    use crate::state::{AlbumDetailState, ArtistDetailState, PlaylistDetailState};
    use ratatui::{Terminal, backend::TestBackend};
    use std::collections::HashSet;

    pub(in crate::ui) fn track(n: usize) -> TrackResult {
        TrackResult {
            uri: format!("spotify:track:{n}"),
            title: format!("\u{65e5}\u{672c}\u{8a9e} title {n}"),
            artist: format!("artist {n}"),
            album: format!("album {n}"),
            artist_uri: String::new(),
            album_uri: String::new(),
        }
    }

    pub(in crate::ui) fn playlist_app(tracks: Fetch<Vec<TrackResult>>) -> AppState {
        let pinned: HashSet<String> = ["spotify:track:2".to_string()].into();
        let mut app = AppState::new(false, HashSet::new(), pinned, 0);
        app.nav.goto(Screen::PlaylistDetail);
        app.playlist_detail = Some(PlaylistDetailState {
            playlist: PlaylistSummary {
                uri: "spotify:playlist:p".into(),
                name: "Road trip".into(),
                track_count: 4,
            },
            tracks,
            selected: 0,
            filter: ListFilter::default(),
            move_mode: None,
        });
        app
    }

    pub(in crate::ui) fn album_app(detail: Fetch<crate::api::album::AlbumDetail>) -> AppState {
        let mut app = AppState::new(false, HashSet::new(), HashSet::new(), 0);
        app.nav.goto(Screen::AlbumDetail);
        app.album_detail = Some(AlbumDetailState {
            album_uri: "spotify:album:a".into(),
            detail,
            selected: 0,
        });
        app
    }

    pub(in crate::ui) fn album() -> crate::api::album::AlbumDetail {
        crate::api::album::AlbumDetail {
            uri: "spotify:album:a".into(),
            name: "Blue".into(),
            artist: "Joni".into(),
            artist_uri: "spotify:artist:j".into(),
            tracks: (0..3).map(track).collect(),
        }
    }

    pub(in crate::ui) fn artist_app(detail: Fetch<crate::api::artist::ArtistDetail>) -> AppState {
        let mut app = AppState::new(false, HashSet::new(), HashSet::new(), 0);
        app.nav.goto(Screen::ArtistDetail);
        app.artist_detail = Some(ArtistDetailState {
            artist_uri: "spotify:artist:j".into(),
            detail,
            selected: 0,
        });
        app
    }

    pub(in crate::ui) fn artist() -> crate::api::artist::ArtistDetail {
        crate::api::artist::ArtistDetail {
            uri: "spotify:artist:j".into(),
            name: "Joni".into(),
            genres: vec!["folk".into()],
            albums: (0..3)
                .map(|n| SavedAlbumSummary {
                    uri: format!("spotify:album:{n}"),
                    name: format!("record {n}"),
                    artist: "Joni".into(),
                })
                .collect(),
        }
    }

    fn draw(w: u16, h: u16, app: &AppState) -> (Hits, ratatui::buffer::Buffer) {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        let mut scroll = ScrollState::default();
        let mut images = ImageState::default();
        terminal
            .draw(|f| render(f, app, &mut scroll, &mut images))
            .unwrap();
        (scroll.hits, terminal.backend().buffer().clone())
    }

    fn any_hit(hits: &Hits, w: u16, h: u16, pred: impl Fn(&Action) -> bool) -> bool {
        (0..h).any(|y| (0..w).any(|x| hits.at(x, y).is_some_and(&pred)))
    }

    /// The `y` of the row whose text contains `needle`.
    fn row_of(buf: &ratatui::buffer::Buffer, needle: &str) -> Option<u16> {
        (0..buf.area.height).find(|&y| {
            let line: String = (0..buf.area.width)
                .map(|x| buf[(x, y)].symbol().to_string())
                .collect();
            line.contains(needle)
        })
    }

    /// The gutter marker of the table row with `needle`: the first column
    /// (left of the needle) holding `▶` or `*`, else a space.
    fn marker_of(buf: &ratatui::buffer::Buffer, needle: &str) -> String {
        let y = row_of(buf, needle).unwrap_or_else(|| panic!("{needle} not drawn"));
        (0..buf.area.width)
            .map(|x| buf[(x, y)].symbol())
            .find(|s| *s == "\u{25b6}" || *s == "*")
            .unwrap_or(" ")
            .to_string()
    }

    #[test]
    fn playlist_detail_marks_pinned_rows_and_the_playing_row() {
        let mut app = playlist_app(Fetch::Ready((0..4).map(track).collect()));
        app.current_track_uri = Some("spotify:track:3".into());
        let (_, buf) = draw(160, 40, &app);
        assert_eq!(marker_of(&buf, "title 2"), "*", "pinned");
        assert_eq!(marker_of(&buf, "title 3"), "\u{25b6}", "playing");
        assert_eq!(marker_of(&buf, "title 0"), " ");
        // Pinned first: track 2 is drawn above track 0.
        assert!(row_of(&buf, "title 2") < row_of(&buf, "title 0"));
        assert!(row_of(&buf, "Road trip").is_some(), "hero title");
    }

    #[test]
    fn move_mode_still_uses_array_order() {
        let mut app = playlist_app(Fetch::Ready((0..4).map(track).collect()));
        // Normal: pinned first.
        let order: Vec<usize> = app.playlist_detail_display().iter().map(|e| e.0).collect();
        assert_eq!(order, vec![2, 0, 1, 3]);
        if let Some(pd) = &mut app.playlist_detail {
            pd.move_mode = Some(1);
            pd.selected = 1;
        }
        let order: Vec<usize> = app.playlist_detail_display().iter().map(|e| e.0).collect();
        assert_eq!(order, vec![0, 1, 2, 3]);
        let (hits, buf) = draw(160, 40, &app);
        let rows: Vec<u16> = (0..4)
            .map(|n| row_of(&buf, &format!("title {n}")).unwrap())
            .collect();
        assert!(
            rows.windows(2).all(|w| w[0] < w[1]),
            "array order: {rows:?}"
        );
        assert!(row_of(&buf, "MOVE MODE").is_some());
        // Move mode is key-only: no hero buttons, and row targets are inert
        // (see `input::mouse`), so none of them matter here.
        assert!(!any_hit(&hits, 160, 40, |a| matches!(a, Action::Hero(_))));
    }

    #[test]
    fn hero_screens_register_rows_and_buttons() {
        let cases: [(AppState, ListId, &[HeroButton]); 3] = [
            (
                playlist_app(Fetch::Ready((0..3).map(track).collect())),
                ListId::PlaylistDetail,
                &[HeroButton::Play, HeroButton::Shuffle],
            ),
            (
                album_app(Fetch::Ready(album())),
                ListId::AlbumDetail,
                &[
                    HeroButton::Play,
                    HeroButton::Shuffle,
                    HeroButton::Save,
                    HeroButton::ViewArtist,
                ],
            ),
            (
                artist_app(Fetch::Ready(artist())),
                ListId::ArtistAlbums,
                &[HeroButton::Follow],
            ),
        ];
        for (app, list, buttons) in cases {
            for (w, h) in [(160, 40), (80, 24)] {
                let (hits, _) = draw(w, h, &app);
                for row in 0..3 {
                    assert!(
                        any_hit(&hits, w, h, |a| *a == Action::Select { list, row }),
                        "{list:?} {w}x{h} select {row}"
                    );
                    assert!(
                        any_hit(&hits, w, h, |a| *a == Action::Activate { list, row }),
                        "{list:?} {w}x{h} activate {row}"
                    );
                }
                for b in buttons {
                    assert!(
                        any_hit(&hits, w, h, |a| *a == Action::Hero(*b)),
                        "{list:?} {w}x{h} {b:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn hero_screens_register_no_rows_or_buttons_until_ready() {
        let apps = [
            playlist_app(Fetch::Loading),
            playlist_app(Fetch::Failed("boom".into())),
            album_app(Fetch::Loading),
            album_app(Fetch::Failed("boom".into())),
            artist_app(Fetch::Loading),
            artist_app(Fetch::Failed("boom".into())),
        ];
        for app in apps {
            let (hits, _) = draw(160, 40, &app);
            assert!(!any_hit(&hits, 160, 40, |a| matches!(
                a,
                Action::Select { .. } | Action::Activate { .. } | Action::Hero(_)
            )));
        }
    }

    #[test]
    fn hero_screens_render_at_every_size_without_panicking() {
        let apps = [
            playlist_app(Fetch::Ready((0..30).map(track).collect())),
            album_app(Fetch::Ready(album())),
            artist_app(Fetch::Ready(artist())),
            playlist_app(Fetch::Loading),
            album_app(Fetch::Failed("boom".into())),
            artist_app(Fetch::NotStarted),
        ];
        for app in &apps {
            for (w, h) in [(160, 40), (80, 24), (40, 10), (1, 1)] {
                draw(w, h, app);
            }
        }
    }

    #[test]
    fn album_hero_shows_artist_and_song_count() {
        let app = album_app(Fetch::Ready(album()));
        let (_, buf) = draw(160, 40, &app);
        assert!(row_of(&buf, "Joni \u{2022} 3 songs").is_some());
        assert!(row_of(&buf, "Blue").is_some());
    }

    #[test]
    fn artist_hero_shows_genres_and_the_albums_table() {
        let app = artist_app(Fetch::Ready(artist()));
        let (_, buf) = draw(160, 40, &app);
        assert!(row_of(&buf, "folk \u{2022} 3 albums").is_some());
        assert!(row_of(&buf, "record 2").is_some());
    }
}

#[cfg(test)]
pub(in crate::ui) mod list_screen_tests {
    use super::*;
    use crate::api::devices::DeviceSummary;
    use crate::api::library::PlaylistSummary;
    use ratatui::{Terminal, backend::TestBackend};
    use std::collections::HashSet;

    fn draw(w: u16, h: u16, app: &AppState) -> (Hits, ratatui::buffer::Buffer) {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        let mut scroll = ScrollState::default();
        let mut images = ImageState::default();
        terminal
            .draw(|f| render(f, app, &mut scroll, &mut images))
            .unwrap();
        (scroll.hits, terminal.backend().buffer().clone())
    }

    fn any_hit(hits: &Hits, w: u16, h: u16, want: &Action) -> bool {
        (0..h).any(|y| (0..w).any(|x| hits.at(x, y) == Some(want)))
    }

    fn row_of(buf: &ratatui::buffer::Buffer, needle: &str) -> Option<(u16, u16)> {
        (0..buf.area.height).find_map(|y| {
            let cells: Vec<&str> = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
            let line: String = cells.concat();
            let byte = line.find(needle)?;
            // Cell index of the match (every cell here is one byte or one symbol).
            let x = cells
                .iter()
                .scan(0, |acc, c| {
                    let at = *acc;
                    *acc += c.len();
                    Some(at)
                })
                .position(|at| at == byte)?;
            Some((x as u16, y))
        })
    }

    fn playlist(n: usize) -> PlaylistSummary {
        PlaylistSummary {
            uri: format!("spotify:playlist:{n}"),
            name: format!("mix {n}"),
            track_count: 10,
        }
    }

    pub(in crate::ui) fn library_app() -> AppState {
        let pinned: HashSet<String> =
            ["spotify:playlist:1".into(), "spotify:playlist:3".into()].into();
        let mut app = AppState::new(false, pinned, HashSet::new(), 0);
        app.nav.goto(Screen::Library);
        app.library.playlists = Fetch::Ready((0..4).map(playlist).collect());
        app
    }

    pub(in crate::ui) fn device(n: usize, active: bool) -> DeviceSummary {
        DeviceSummary {
            id: format!("d{n}"),
            name: format!("speaker {n}"),
            kind: "Speaker".into(),
            is_active: active,
            volume_percent: Some(40),
        }
    }

    pub(in crate::ui) fn devices_app(fetch: Fetch<Vec<DeviceSummary>>) -> AppState {
        let mut app = AppState::new(false, HashSet::new(), HashSet::new(), 0);
        app.nav.goto(Screen::Devices);
        app.devices.fetch = fetch;
        app
    }

    fn track(n: usize) -> TrackResult {
        TrackResult {
            uri: format!("spotify:track:{n}"),
            title: format!("\u{65e5}\u{672c}\u{8a9e}\u{306e}\u{6b4c} song {n}"),
            artist: format!("artist {n}"),
            album: format!("album {n}"),
            artist_uri: String::new(),
            album_uri: String::new(),
        }
    }

    pub(in crate::ui) fn search_app() -> AppState {
        let mut app = AppState::new(false, HashSet::new(), HashSet::new(), 0);
        app.nav.goto(Screen::Search);
        app.search.client_ready = true;
        app.search.query = "song".into();
        app.search.cursor = 4;
        app.search.results = (0..3).map(track).collect();
        app
    }

    #[test]
    fn library_home_registers_four_activate_regions_plus_pinned_playlists() {
        let app = library_app();
        for (w, h) in [(160, 40), (80, 24)] {
            let (hits, buf) = draw(w, h, &app);
            for row in 0..6 {
                let list = ListId::Library;
                assert!(
                    any_hit(&hits, w, h, &Action::Activate { list, row }),
                    "{w}x{h}: activate {row}"
                );
                assert!(any_hit(&hits, w, h, &Action::Select { list, row }));
            }
            assert!(!any_hit(
                &hits,
                w,
                h,
                &Action::Select {
                    list: ListId::Library,
                    row: 6
                }
            ));
            for label in [
                "Liked Songs",
                "Saved Albums",
                "Followed Artists",
                "Your Playlists",
            ] {
                assert!(row_of(&buf, label).is_some(), "{label}");
            }
            // Pinned playlists only, in the drawer's order.
            let (_, y1) = row_of(&buf, "mix 1").expect("pinned mix 1");
            let (_, y3) = row_of(&buf, "mix 3").expect("pinned mix 3");
            assert!(y1 < y3);
            assert!(row_of(&buf, "mix 0").is_none(), "unpinned not listed");
            // The row's click target is where its title is drawn.
            let (x, y) = row_of(&buf, "Saved Albums").unwrap();
            assert_eq!(
                hits.at(x, y),
                Some(&Action::Select {
                    list: ListId::Library,
                    row: 1
                })
            );
        }
    }

    #[test]
    fn library_home_without_playlists_has_just_the_four_entries() {
        let mut app = library_app();
        app.library.playlists = Fetch::Loading;
        let (hits, _) = draw(160, 40, &app);
        let list = ListId::Library;
        assert!(any_hit(&hits, 160, 40, &Action::Activate { list, row: 3 }));
        assert!(!any_hit(&hits, 160, 40, &Action::Activate { list, row: 4 }));
    }

    #[test]
    fn devices_click_registers_transfer() {
        let app = devices_app(Fetch::Ready(vec![device(0, false), device(1, true)]));
        let (hits, buf) = draw(160, 40, &app);
        let (x, y) = row_of(&buf, "speaker 1").expect("drawn");
        // A double click on either target activates (Enter: transfer playback).
        assert_eq!(
            hits.at(x, y),
            Some(&Action::Select {
                list: ListId::Devices,
                row: 1
            })
        );
        assert!(any_hit(
            &hits,
            160,
            40,
            &Action::Activate {
                list: ListId::Devices,
                row: 1
            }
        ));
        // The active device is marked in its gutter.
        let marker = (0..x).map(|cx| buf[(cx, y)].symbol()).collect::<String>();
        assert!(marker.contains('\u{25cf}'), "{marker:?}");
    }

    #[test]
    fn devices_register_no_rows_until_ready() {
        for fetch in [
            Fetch::NotStarted,
            Fetch::Loading,
            Fetch::Failed("boom".into()),
            Fetch::Ready(Vec::new()),
        ] {
            let (hits, _) = draw(160, 40, &devices_app(fetch));
            let rows = (0..40).any(|y| {
                (0..160).any(|x| {
                    matches!(
                        hits.at(x, y),
                        Some(Action::Select { .. } | Action::Activate { .. })
                    )
                })
            });
            assert!(!rows);
        }
    }

    #[test]
    fn search_chips_register_filters() {
        // Search returns only tracks and has no key to switch result kind, so
        // the one chip is a label: it must not register an action. The query
        // field registers focus (as Tab), and both result columns register rows.
        let app = search_app();
        let (hits, buf) = draw(160, 40, &app);
        let (x, y) = row_of(&buf, SEARCH_CHIPS[0]).expect("chip drawn");
        assert_eq!(
            hits.at(x, y),
            None,
            "a chip with no key path is not clickable"
        );
        let (qx, qy) = row_of(&buf, "/ song").expect("query drawn");
        assert_eq!(hits.at(qx, qy), Some(&Action::FilterFocus));
        for row in 0..3 {
            let list = SEARCH_TRACKS;
            assert!(any_hit(&hits, 160, 40, &Action::Select { list, row }));
        }
        // The links column, right of the tracks: its rows hold the selected
        // track's artist, then its album (both also appear in the tracks'
        // detail lines, so look only right of the column heading).
        let (lx, _) = row_of(&buf, "Artist & album").expect("links heading");
        let right_of = |needle: &str| {
            (0..40u16).find_map(|y| {
                (lx..160u16)
                    .find(|&x| {
                        let s: String = (x..160).map(|cx| buf[(cx, y)].symbol()).collect();
                        s.starts_with(needle)
                    })
                    .map(|x| (x, y))
            })
        };
        let (ax, ay) = right_of("artist 0").expect("selected track's artist link");
        let (bx, by) = right_of("album 0").expect("album link");
        assert!(ay < by);
        assert_eq!(
            hits.at(ax, ay),
            Some(&Action::Select {
                list: SEARCH_LINKS,
                row: 0
            })
        );
        assert_eq!(
            hits.at(bx, by),
            Some(&Action::Select {
                list: SEARCH_LINKS,
                row: 1
            })
        );
        // The tracks column comes first.
        let (tx, _) = row_of(&buf, "song 0").unwrap();
        assert!(tx < ax);
    }

    #[test]
    fn search_keeps_its_loading_empty_and_error_states() {
        let mut app = search_app();
        app.search.searching = true;
        let (hits, buf) = draw(160, 40, &app);
        assert!(row_of(&buf, "loading").is_some());
        assert!(!any_hit(
            &hits,
            160,
            40,
            &Action::Select {
                list: SEARCH_TRACKS,
                row: 0
            }
        ));
        let mut app = search_app();
        app.search.error = Some("rate limited".into());
        let (_, buf) = draw(160, 40, &app);
        assert!(row_of(&buf, "rate limited").is_some());
        let mut app = search_app();
        app.search.results.clear();
        let (hits, buf) = draw(160, 40, &app);
        assert!(row_of(&buf, "press Enter to search").is_some());
        assert!(!any_hit(
            &hits,
            160,
            40,
            &Action::Select {
                list: SEARCH_LINKS,
                row: 0
            }
        ));
    }

    #[test]
    fn list_screens_draw_no_colour_fills() {
        let screens = [
            library_app(),
            devices_app(Fetch::Ready(vec![device(0, true)])),
            search_app(),
        ];
        for app in screens {
            let (_, buf) = draw(160, 40, &app);
            // The main area (rail and panel excluded) has no background colour.
            for y in 0..37 {
                for x in 6..126 {
                    assert_eq!(buf[(x, y)].bg, ratatui::style::Color::Reset, "({x},{y})");
                }
            }
        }
    }

    #[test]
    fn list_screens_render_at_every_size_without_panicking() {
        let mut help = AppState::new(false, HashSet::new(), HashSet::new(), 0);
        help.nav.goto(Screen::Help);
        let apps = [
            library_app(),
            devices_app(Fetch::Ready((0..30).map(|n| device(n, n == 3)).collect())),
            devices_app(Fetch::Loading),
            search_app(),
            help,
        ];
        for mut app in apps {
            for (w, h) in [(160, 40), (80, 24), (40, 10), (1, 1)] {
                app.devices.selected = 29;
                app.library.home_selected = 5;
                app.search.selected = 2;
                draw(w, h, &app);
            }
        }
    }
}
