use super::*;

pub(super) fn render_library_home(frame: &mut Frame, app: &AppState, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(area);
    frame.render_widget(
        Paragraph::new("Library").style(Style::default().add_modifier(Modifier::BOLD)),
        chunks[0],
    );
    let items: Vec<ListItem> = LIBRARY_ENTRIES
        .iter()
        .enumerate()
        .map(|(i, (label, _))| {
            if i == app.library.home_selected {
                ListItem::new(*label)
                    .style(Style::default().fg(ACCENT).add_modifier(Modifier::BOLD))
            } else {
                ListItem::new(*label)
            }
        })
        .collect();
    let mut state = ListState::default().with_selected(Some(app.library.home_selected));
    frame.render_stateful_widget(List::new(items), chunks[1], &mut state);
}

/// Not the shared `render_list_screen`: pinned tracks (a local-only feature, see
/// `pins.rs`) bubble to the top and get a marker glyph, which the generic renderer
/// has no notion of.
pub(super) fn render_playlist_detail(
    frame: &mut Frame,
    app: &AppState,
    list_state: &mut ListState,
    area: Rect,
) {
    let Some(pd) = &app.playlist_detail else {
        frame.render_widget(Paragraph::new("no playlist selected"), area);
        return;
    };
    let label = |t: &TrackResult| format!("{} \u{2014} {}", t.artist, t.title);
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(area);
    if pd.move_mode.is_some() {
        // Key hints live in the status bar (`render_status`); this row is one line with
        // no wrap.
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    pd.playlist.name.clone(),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Span::raw("  "),
                Span::styled(
                    "MOVE MODE",
                    Style::default().fg(WARN).add_modifier(Modifier::BOLD),
                ),
            ])),
            chunks[0],
        );
    } else {
        frame.render_widget(
            Paragraph::new(filter_header(&pd.playlist.name, &pd.filter))
                .style(Style::default().add_modifier(Modifier::BOLD)),
            chunks[0],
        );
    }
    match &pd.tracks {
        Fetch::NotStarted | Fetch::Loading => {
            render_loading(frame, chunks[1]);
        }
        Fetch::Failed(e) => {
            render_fetch_error(frame, chunks[1], e);
        }
        Fetch::Ready(items) => {
            // Move mode skips the pinned-first bubbling: it needs display position to equal
            // array position, whatever is pinned.
            let natural = filtered_sorted(items, &pd.filter, &label);
            if pd.move_mode.is_some() {
                // The moving row gets an arrow marker regardless of selection. `pd.selected` is a
                // real index into `natural` here, so the moving track's URI is looked up once.
                let moving_uri = natural.get(pd.selected).map(|(_, t)| t.uri.as_str());
                let move_line = |t: &TrackResult| {
                    let marker = if Some(t.uri.as_str()) == moving_uri {
                        "\u{2192} "
                    } else {
                        "  "
                    };
                    Line::from(vec![
                        Span::styled(marker, Style::default().fg(WARN)),
                        Span::raw(label(t)),
                    ])
                };
                render_display_list_lines(
                    frame,
                    chunks[1],
                    &natural,
                    pd.selected,
                    &move_line,
                    pd.filter.query.is_empty(),
                    list_state,
                );
            } else {
                let display = pinned_first(natural, &app.pinned_tracks, |t| t.uri.as_str());
                let pin_label = |t: &TrackResult| {
                    let marker = if app.pinned_tracks.contains(&t.uri) {
                        "* "
                    } else {
                        "  "
                    };
                    format!("{marker}{}", label(t))
                };
                render_display_list(
                    frame,
                    chunks[1],
                    &display,
                    pd.selected,
                    &pin_label,
                    pd.filter.query.is_empty(),
                    list_state,
                );
            }
        }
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

/// Connect devices: a plain list with the active one marked. `Shift+R`
/// refetches; unlike the queue this does not poll (see `DevicesState`).
pub(super) fn render_devices(
    frame: &mut Frame,
    app: &AppState,
    list_state: &mut ListState,
    area: Rect,
) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(area);
    frame.render_widget(
        Paragraph::new(screen_header_line(
            "Devices",
            Some("Enter transfer playback, Shift+R refresh"),
        )),
        chunks[0],
    );
    match &app.devices.fetch {
        Fetch::NotStarted | Fetch::Loading => {
            render_loading(frame, chunks[1]);
        }
        Fetch::Failed(e) => {
            render_fetch_error(frame, chunks[1], e);
        }
        Fetch::Ready(items) if items.is_empty() => {
            render_empty_state(
                frame,
                chunks[1],
                "no devices found",
                Some("open Spotify on another device, or press Shift+R to check again"),
            );
        }
        Fetch::Ready(items) => {
            // The active marker keeps its accent colour even on the selected row: a span with
            // its own colour patches over the row's selection style, which is why this uses
            // `render_display_list_lines` rather than the plain-string variant.
            let line = |d: &crate::api::devices::DeviceSummary| {
                let marker = if d.is_active { "\u{25cf} " } else { "  " };
                let volume = d
                    .volume_percent
                    .map(|v| format!(", {v}%"))
                    .unwrap_or_default();
                Line::from(vec![
                    Span::styled(marker, Style::default().fg(ACCENT)),
                    Span::raw(format!("{} ({}{volume})", d.name, d.kind)),
                ])
            };
            let display: Vec<(usize, &crate::api::devices::DeviceSummary)> =
                items.iter().enumerate().collect();
            render_display_list_lines(
                frame,
                chunks[1],
                &display,
                app.devices.selected,
                &line,
                true,
                list_state,
            );
        }
    }
}

/// Artist and Album detail share this shape: a styled one-row header over a plain
/// list of the entity's children. `fallback_title` is the header before the real
/// name is known (loading, error).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_detail_screen<D, T>(
    frame: &mut Frame,
    area: Rect,
    detail: &Fetch<D>,
    selected: usize,
    list_state: &mut ListState,
    fallback_title: &str,
    header: impl Fn(&D) -> Line<'static>,
    items: impl Fn(&D) -> &[T],
    label: impl Fn(&T) -> String,
    empty_headline: &str,
    empty_hint: Option<&str>,
) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(area);
    match detail {
        Fetch::NotStarted | Fetch::Loading => {
            frame.render_widget(
                Paragraph::new(screen_header_line(fallback_title, None)),
                chunks[0],
            );
            render_loading(frame, chunks[1]);
        }
        Fetch::Failed(e) => {
            frame.render_widget(
                Paragraph::new(screen_header_line(fallback_title, None)),
                chunks[0],
            );
            render_fetch_error(frame, chunks[1], e);
        }
        Fetch::Ready(d) => {
            frame.render_widget(Paragraph::new(header(d)), chunks[0]);
            let child_items = items(d);
            if child_items.is_empty() {
                render_empty_state(frame, chunks[1], empty_headline, empty_hint);
                return;
            }
            let display: Vec<(usize, &T)> = child_items.iter().enumerate().collect();
            render_display_list(
                frame, chunks[1], &display, selected, &label, true, list_state,
            );
        }
    }
}

/// Artist Detail: name and genres in the header, albums below. No top-tracks
/// section, since Spotify removed that endpoint (see `api::artist`).
pub(super) fn render_artist_detail(
    frame: &mut Frame,
    app: &AppState,
    list_state: &mut ListState,
    area: Rect,
) {
    let Some(state) = &app.artist_detail else {
        frame.render_widget(Paragraph::new("no artist selected"), area);
        return;
    };
    render_detail_screen(
        frame,
        area,
        &state.detail,
        state.selected,
        list_state,
        "Artist",
        |artist: &crate::api::artist::ArtistDetail| {
            let genres = (!artist.genres.is_empty()).then(|| artist.genres.join(", "));
            screen_header_line(&artist.name, genres.as_deref())
        },
        |artist: &crate::api::artist::ArtistDetail| artist.albums.as_slice(),
        |a: &crate::api::library::SavedAlbumSummary| a.name.clone(),
        "no albums for this artist",
        None,
    );
}

/// Album Detail: name and artist in the header, tracks below. `Enter` plays the
/// album as context from the selected track, as in Playlist Detail.
pub(super) fn render_album_detail(
    frame: &mut Frame,
    app: &AppState,
    list_state: &mut ListState,
    area: Rect,
) {
    let Some(state) = &app.album_detail else {
        frame.render_widget(Paragraph::new("no album selected"), area);
        return;
    };
    render_detail_screen(
        frame,
        area,
        &state.detail,
        state.selected,
        list_state,
        "Album",
        |album: &crate::api::album::AlbumDetail| {
            // Single-space em dash, matching every other track label.
            let meta = format!(
                "\u{2014} {} \u{00b7} {} tracks \u{00b7} v view artist",
                album.artist,
                album.tracks.len()
            );
            screen_header_line(&album.name, Some(&meta))
        },
        |album: &crate::api::album::AlbumDetail| album.tracks.as_slice(),
        |t: &TrackResult| format!("{} \u{2014} {}", t.artist, t.title),
        "no tracks on this album",
        None,
    );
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

pub(super) fn render_search(
    frame: &mut Frame,
    app: &AppState,
    list_state: &mut ListState,
    area: Rect,
) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(1)])
        .split(area);

    // The cursor renders at its real position: Left/Right move it mid-string.
    let query_line = format!("/ {}", cursor_text(&app.search.query, app.search.cursor));
    frame.render_widget(
        Paragraph::new(query_line).block(Block::default().borders(Borders::ALL).title("search")),
        chunks[0],
    );

    if app.search.searching {
        render_loading(frame, chunks[1]);
        return;
    }
    if let Some(err) = &app.search.error {
        render_fetch_error(frame, chunks[1], err);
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
        render_empty_state(frame, chunks[1], headline, None);
        return;
    }

    let items: Vec<ListItem> = app
        .search
        .results
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let text = format!("{} \u{2014} {} [{}]", t.artist, t.title, t.album);
            if i == app.search.selected {
                ListItem::new(text).style(Style::default().fg(ACCENT).add_modifier(Modifier::BOLD))
            } else {
                ListItem::new(text)
            }
        })
        .collect();
    list_state.select(Some(app.search.selected));
    frame.render_stateful_widget(List::new(items), chunks[1], list_state);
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
