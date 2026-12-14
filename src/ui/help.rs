use super::*;

/// Fixed key column width: an aligned key column makes a dense reference
/// scannable, so this is the one place that breaks the spacing grid.
pub(super) const HELP_KEY_WIDTH: usize = 14;
/// Below this main-area width Help is one scrolling column instead of two: two
/// columns need roughly 118 terminal columns once the rail is counted.
pub(super) const HELP_TWO_COLUMN_MIN_WIDTH: u16 = 96;
/// From this main-area width Help is three columns (about 46 cells each). The
/// panel is hidden on Help, so a 160-column terminal gives 154.
pub(super) const HELP_THREE_COLUMN_MIN_WIDTH: u16 = 144;
/// Blank cells between two Help columns.
const HELP_COLUMN_GAP: u16 = 4;

/// Keep in sync with the key handlers in `input/`. Search is excluded from
/// opening Help with `?` (every printable key must reach the query box), so
/// the reference does not claim `?` works everywhere.
pub(super) const HELP_SECTIONS: &[(&str, &[(&str, &str)])] = &[
    (
        "Global",
        &[
            ("Tab", "switch focus between the rail and the main area"),
            (
                "Esc",
                "back one level; at the root, focus moves to the rail",
            ),
            ("?", "this screen (not while typing in Search or a filter)"),
            (
                "Shift+Q",
                "quit -- asks \"Quit spot-tui? y/n\" first by default; set confirm_quit = false in config.toml for immediate quit (not while typing in Search). Plain q is add-to-queue, not quit -- see Queue below",
            ),
            (
                "Ctrl+C",
                "quit immediately, never confirms -- works everywhere, including while typing",
            ),
            (
                "Space / n / p / + / -",
                "play-pause / next / previous / volume -- works from any screen, including while browsing a list, not just Now Playing (not while typing in Search)",
            ),
            (
                "m",
                "mute / unmute -- restores the exact volume it muted, not a fixed default. Works from any screen except Playlist Detail, where m already means enter move-mode (not while typing in Search)",
            ),
            (
                "/",
                "jump to Search (Sidebar, Now Playing) or open a list's filter",
            ),
            ("l", "jump to Library"),
            ("b", "open / close the playlists drawer"),
            ("\\", "show / hide the now-playing panel"),
            (
                "Ctrl+P",
                "quick jump -- search any playlist/liked track/artist/album/device/screen by name and jump straight to it (or choose Sign out) (works even mid-query on Search; press again to close)",
            ),
            (
                "t",
                "toggle romanized lyrics: Japanese, Chinese and Korean lyrics shown in Latin letters instead of their own script (kanji read in context, pinyin with tone marks, Revised Romanization for Korean). Works from any screen (not while typing in Search or a filter); the word-by-word highlight keeps moving. Works for unsynced lyrics too (without the word-by-word highlight, which needs synced lyrics). Set romanize_lyrics = true in config.toml to start with it on",
            ),
            (
                "s",
                "cycle shuffle like Spotify's own button: off, then shuffle, then smart shuffle, then off. Works from any screen (not while typing in Search or a filter). Shuffle stays on when you start a different playlist or album. Smart shuffle mixes recommended songs from outside the playlist into the order, like Spotify's own apps (playlists only)",
            ),
            (
                "r",
                "cycle repeat: off, then the whole album/playlist, then this one song, then off",
            ),
            (
                "(toggle icons)",
                "the now-playing panel shows \u{2665} (liked), \u{21c4} (shuffle) and \u{21bb} (repeat); when the panel is hidden they sit in the bottom bar if it has room. Dim is off, accent is on, bold is smart shuffle, bold underlined is repeat this song",
            ),
        ],
    ),
    (
        "Mouse",
        &[
            (
                "click",
                "select a row; press a button: the rail's screen icons and playlists drawer, play/pause, previous, next, \u{2665}, \u{21c4}, \u{21bb}",
            ),
            (
                "double-click",
                "play or open the row, as Enter does: play a track, open a playlist, album or artist, transfer playback to a device, skip to a panel queue row; a single click never plays or skips",
            ),
            (
                "wheel",
                "move through the list under the pointer, as \u{2191} / \u{2193}; over the playlists drawer, its cursor; over this help, scroll it",
            ),
            (
                "drag",
                "the seek bar seeks where you let go; the volume bar follows the drag",
            ),
            (
                "click (more)",
                "a lyric line seeks to it; a sortable column header sorts (o); a list's title opens its filter (/); Search's query field takes your typing",
            ),
            (
                "overlays",
                "a click outside closes one, as Esc does (No on a confirm); a confirm's and a prompt's border buttons are clickable, as their keys (y / n, Enter / Esc); in a list a click selects and a double-click chooses; a click in a prompt's text moves the cursor there",
            ),
            (
                "b / \\",
                "keys for the playlists drawer and the now-playing panel (the drawer is also on the rail)",
            ),
            (
                "Shift+drag",
                "select text: the app captures the mouse, so a plain drag does not select. Hold Shift (Option in macOS Terminal and iTerm2) while dragging",
            ),
        ],
    ),
    (
        "Now Playing",
        &[
            ("\u{2190} / \u{2192}", "seek \u{00b1}5s"),
            ("q", "open the Queue"),
            ("\u{2191} / \u{2193}", "volume (same as +/-)"),
            ("v", "open the currently-playing track's album"),
            ("Shift+V", "open the currently-playing track's artist"),
        ],
    ),
    (
        "Rail and playlists drawer (Now Playing, Search, Library, Liked Songs, Queue, Devices, then your playlists)",
        &[
            ("\u{2191} / \u{2193}", "move cursor"),
            ("Enter / \u{2192}", "open the selected entry or playlist"),
            ("Esc", "does nothing further here -- already at the root"),
            ("Shift+P", "pin / unpin the selected playlist"),
        ],
    ),
    (
        "Library lists (Liked Songs, Saved Albums, Followed Artists, Your Playlists, Playlist Detail)",
        &[
            ("\u{2191} / \u{2193}", "move selection"),
            ("Enter", "play the selected track"),
            (
                "Enter / \u{2192}",
                "open (Your Playlists \u{2192} Playlist Detail only)",
            ),
            ("\u{2190}", "back to Sidebar (same as Esc)"),
            ("/", "open this list's filter (live-narrows as you type)"),
            (
                "Esc",
                "if a filter is applied (even after Enter, not actively typing), clears it first; press again to leave",
            ),
            ("o", "toggle alphabetical sort"),
            ("Shift+P", "pin / unpin (Your Playlists, Playlist Detail)"),
        ],
    ),
    (
        "Playlist CRUD",
        &[
            (
                "c",
                "create a new playlist -- works from any screen except Search",
            ),
            (
                "Shift+R",
                "rename -- Your Playlists: the selected playlist; Playlist Detail: the open playlist",
            ),
            (
                "d",
                "remove, always confirms first -- Your Playlists: delete the playlist; Playlist Detail: remove the selected track",
            ),
            (
                "Shift+D",
                "delete the open playlist itself, always confirms first -- Playlist Detail only",
            ),
            (
                "a",
                "add a track to a playlist (opens the picker) -- Liked Songs, Playlist Detail, and Now Playing (the currently playing track)",
            ),
            (
                "(duplicate check)",
                "the picker warns and asks first if the target playlist already has that track, rather than silently adding a second copy",
            ),
            (
                "m",
                "reorder tracks (Playlist Detail only) -- requires no filter/sort active; pinned tracks are fine",
            ),
        ],
    ),
    (
        "Like, Follow, Save",
        &[
            (
                "Shift+L",
                "like/unlike the selected (or currently playing) track -- Playlist Detail/Queue/Album Detail always like; Now Playing toggles (the \u{2665} beside the shuffle/repeat icons shows the state); Liked Songs always unlike, and confirms first (Ctrl+Up from Search, since every letter there has to reach the query box)",
            ),
            (
                "Shift+F",
                "follow/unfollow -- Artist Detail always follows; Followed Artists always unfollows and confirms first",
            ),
            (
                "Shift+S",
                "save/unsave the album -- Album Detail always saves; Saved Albums always unsaves and confirms first",
            ),
        ],
    ),
    (
        "Queue",
        &[
            ("\u{2191} / \u{2193}", "move selection among what's up next"),
            (
                "a",
                "add the selected queued track to a playlist -- the public Web API has no remove or reorder for the queue itself",
            ),
            (
                "q",
                "add the selected track to the queue -- from Liked Songs, Playlist Detail, or Album Detail (Alt+\u{2193} from Search, where every letter types into the query box)",
            ),
            (
                "refreshes",
                "automatically every 5s while this screen is open",
            ),
        ],
    ),
    (
        "Devices",
        &[
            ("\u{2191} / \u{2193}", "move selection"),
            (
                "Enter",
                "transfer playback here (keeps current play/pause state)",
            ),
            ("Shift+R", "refresh the device list"),
        ],
    ),
    (
        "Artist Detail (Followed Artists, or `v`/Ctrl+\u{2192} from a track)",
        &[
            (
                "\u{2191} / \u{2193}",
                "move selection among the artist's albums",
            ),
            ("Enter / \u{2192}", "open the selected album"),
            (
                "(no top tracks)",
                "Spotify removed the artist-top-tracks endpoint -- not something this app is choosing to skip",
            ),
        ],
    ),
    (
        "Album Detail (Saved Albums, an artist's album list, or `v` from a track)",
        &[
            (
                "\u{2191} / \u{2193}",
                "move selection among the album's tracks",
            ),
            (
                "Enter",
                "play the album as context, starting from the selected track",
            ),
            ("a", "add the selected track to a playlist"),
            ("v", "view this album's artist"),
        ],
    ),
    (
        "View an item's artist/album",
        &[
            (
                "v",
                "open the selected track's album -- Liked Songs, Playlist Detail, Queue, Now Playing (the currently-playing track; on Album Detail, opens the album's own artist instead -- there's no separate album to open from inside one)",
            ),
            (
                "Shift+V",
                "open the selected track's artist -- Liked Songs, Playlist Detail, Queue, Album Detail, Now Playing",
            ),
            (
                "Ctrl+\u{2192} / Alt+\u{2192}",
                "open the selected result's album / artist -- Search only (plain letters all type into the query box there)",
            ),
            (
                "Ctrl+\u{2193}",
                "add the selected result to a playlist -- Search only, opens the picker without needing to play or leave first",
            ),
            (
                "Enter / \u{2192}",
                "open the album from Saved Albums; open the artist from Followed Artists",
            ),
        ],
    ),
    (
        "Move mode (Playlist Detail, after `m`)",
        &[
            (
                "\u{2191} / \u{2193}",
                "relocate the track one slot at a time, locally -- no network call per keystroke",
            ),
            (
                "g",
                "jump the track straight to a typed position (1 = top) instead of nudging it slot by slot -- still local, still confirmed or cancelled with Enter/Esc afterward",
            ),
            (
                "Enter",
                "confirm -- one reorder call for the net displacement",
            ),
            ("Esc", "cancel -- walks the track back to where it started"),
        ],
    ),
    (
        "Prompt / confirm / picker overlays",
        &[
            (
                "Enter",
                "prompt: submit. picker: add to the selected playlist. confirm: same as y",
            ),
            ("y / n", "confirm: y does it, n cancels"),
            ("Esc", "cancel and close, no exceptions"),
            (
                "\u{2190} / \u{2192}",
                "prompt: move the cursor within the text. picker: move the cursor within its filter",
            ),
            ("\u{2191} / \u{2193}", "picker: move the selected playlist"),
            (
                "any letter/number",
                "picker: narrows the list by name -- always live, no separate key to start typing",
            ),
            (
                "Backspace",
                "picker: delete the character before the cursor in its filter",
            ),
        ],
    ),
    (
        "While typing (a filter, or Search's query)",
        &[
            (
                "\u{2191} / \u{2193}",
                "move the highlighted track (filters only -- keeps working while typing)",
            ),
            ("\u{2190} / \u{2192}", "move the cursor within the text"),
            ("Backspace", "delete the character before the cursor"),
            (
                "Enter",
                "commit (Search: run the search; filters: stop editing, keep the narrowed list)",
            ),
            (
                "Esc",
                "Search: back. Filters: stop editing AND clear the filter back to the full list",
            ),
        ],
    ),
    (
        "Help screen (this one)",
        &[
            ("\u{2191} / \u{2193}", "scroll one row"),
            ("PageUp / PageDown", "scroll ten rows"),
        ],
    ),
];

/// One section's lines: an accent bold title, then a row per binding with the key
/// padded to `HELP_KEY_WIDTH` and the description dim. Wrapped by hand with a
/// hanging indent so continuation lines stay under the description, which also
/// makes the rendered height exactly `lines.len()`, which the scroll clamp in
/// `render_help` relies on.
pub(super) fn help_section_lines(
    title: &str,
    rows: &[(&str, &str)],
    width: usize,
) -> Vec<Line<'static>> {
    let mut lines = vec![Line::from(Span::styled(
        title.to_string(),
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
    ))];
    let desc_width = width.saturating_sub(HELP_KEY_WIDTH + 1).max(1);
    let indent = " ".repeat(HELP_KEY_WIDTH + 1);
    for (key, desc) in rows {
        let wrapped = wrap_words(desc, desc_width);
        for (i, piece) in wrapped.into_iter().enumerate() {
            if i == 0 {
                lines.push(Line::from(vec![
                    Span::raw(format!("{key:<HELP_KEY_WIDTH$} ")),
                    Span::styled(piece, Style::default().fg(DIM)),
                ]));
            } else {
                lines.push(Line::from(vec![
                    Span::raw(indent.clone()),
                    Span::styled(piece, Style::default().fg(DIM)),
                ]));
            }
        }
    }
    lines
}

/// Where each column after the first starts (a section index), chosen so the
/// `columns` columns have as equal a rendered height as possible (sections run
/// 2 to 10 rows, so an even section count is not an even height). Greedy:
/// column `c` ends once the running height reaches `c / columns` of the total.
pub(super) fn help_column_splits(section_heights: &[usize], columns: usize) -> Vec<usize> {
    let total: usize = section_heights.iter().sum();
    let mut splits = Vec::new();
    let mut running = 0;
    let mut i = 0;
    for c in 1..columns.max(1) {
        let target = total * c / columns;
        while i < section_heights.len() && (running < target || running == 0) {
            running += section_heights[i];
            i += 1;
        }
        splits.push(i);
    }
    splits
}

/// Help: one, two or three columns by width, all scrolled together. The
/// panel is hidden on this screen (`shell::panel_shown`), so it gets the width.
/// Help is read, not clicked: its whole area is one wheel-only region that
/// scrolls it as Up/Down do.
pub(super) fn render_help(frame: &mut Frame, hits: &mut Hits, area: Rect, offset: &mut u16) {
    if area.is_empty() {
        return;
    }
    hits.add(area, Action::Scroll(ScrollArea::Help));
    frame.render_widget(
        Paragraph::new(screen_header_line("Keybinds", None)),
        Rect { height: 1, ..area },
    );
    let body_area = Rect {
        y: area.y + 1,
        height: area.height - 1,
        ..area
    };
    let columns: u16 = if body_area.width >= HELP_THREE_COLUMN_MIN_WIDTH {
        3
    } else if body_area.width >= HELP_TWO_COLUMN_MIN_WIDTH {
        2
    } else {
        1
    };
    let gaps = HELP_COLUMN_GAP * (columns - 1);
    let col_width = body_area.width.saturating_sub(gaps) / columns;

    let section_lines: Vec<Vec<Line>> = HELP_SECTIONS
        .iter()
        .map(|&(title, rows)| help_section_lines(title, rows, usize::from(col_width)))
        .collect();
    let section_heights: Vec<usize> = section_lines.iter().map(Vec::len).collect();
    let mut bounds = vec![0];
    bounds.extend(help_column_splits(&section_heights, usize::from(columns)));
    bounds.push(section_lines.len());

    let build_column = |sections: &[Vec<Line<'static>>]| -> Vec<Line<'static>> {
        let mut out = Vec::new();
        for lines in sections {
            if !out.is_empty() {
                out.push(Line::from(""));
            }
            out.extend(lines.iter().cloned());
        }
        out
    };
    let built: Vec<Vec<Line>> = bounds
        .windows(2)
        .map(|w| build_column(&section_lines[w[0]..w[1]]))
        .collect();
    let tallest = built.iter().map(Vec::len).max().unwrap_or(0) as u16;
    let max_offset = tallest.saturating_sub(body_area.height);
    *offset = (*offset).min(max_offset);

    for (c, lines) in built.into_iter().enumerate() {
        let x = body_area.x + c as u16 * (col_width + HELP_COLUMN_GAP);
        let rect = Rect {
            x,
            width: col_width,
            ..body_area
        };
        frame.render_widget(Paragraph::new(lines).scroll((*offset, 0)), rect);
    }
}

#[cfg(test)]
mod help_column_split_tests {
    use super::*;

    #[test]
    fn balances_by_real_height_not_section_count() {
        // total=21, half=10.5 -- splitting after the 3rd section (15 vs
        // 6) is closer to even than after the 2nd (5 vs 16) despite
        // being an uneven *section* count either way.
        assert_eq!(help_column_splits(&[2, 3, 10, 4, 2], 2), vec![3]);
    }

    #[test]
    fn even_heights_split_down_the_middle() {
        assert_eq!(help_column_splits(&[5, 5, 5, 5], 2), vec![2]);
    }

    #[test]
    fn no_sections_is_a_no_op_split() {
        assert_eq!(help_column_splits(&[], 2), vec![0]);
    }

    #[test]
    fn a_single_section_all_goes_in_column_one() {
        assert_eq!(help_column_splits(&[5], 2), vec![1]);
    }
}

#[cfg(test)]
mod help_screen_tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};
    use std::collections::HashSet;

    fn draw_help(w: u16, h: u16) -> ratatui::buffer::Buffer {
        let mut app = AppState::new(false, HashSet::new(), HashSet::new(), 0);
        app.nav.goto(Screen::Help);
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        let mut scroll = ScrollState::default();
        let mut images = ImageState::default();
        terminal
            .draw(|f| render(f, &app, &mut scroll, &mut images))
            .unwrap();
        terminal.backend().buffer().clone()
    }

    #[test]
    fn help_hides_the_panel() {
        let area = Rect::new(0, 0, 200, 50);
        assert!(shell::shell_areas(area, true, Screen::Help).panel.is_none());
        assert!(
            shell::shell_areas(area, true, Screen::Library)
                .panel
                .is_some()
        );
        // So the main area gets the full width beside the rail.
        let main = shell::shell_areas(area, true, Screen::Help).main;
        assert_eq!(main.width, 200 - shell::RAIL_WIDTH);
    }

    #[test]
    fn help_lists_the_mouse_section() {
        let mouse = HELP_SECTIONS
            .iter()
            .find(|(title, _)| *title == "Mouse")
            .map(|(_, rows)| *rows)
            .expect("a Mouse section");
        let text: String = mouse
            .iter()
            .map(|(k, d)| format!("{k} {d}\n"))
            .collect::<String>()
            .to_lowercase();
        for needle in [
            "double-click",
            "wheel",
            "drag",
            "seek",
            "volume",
            "rail",
            "drawer",
            "panel",
            "shift",
            "option",
        ] {
            assert!(text.contains(needle), "{needle}");
        }
        // Right click does nothing yet (see `input::mouse::row_op`), so Help
        // must not claim it.
        assert!(!text.contains("right-click") && !text.contains("right click"));
        // Every section's text is current: no playbar, no fullscreen.
        for (title, rows) in HELP_SECTIONS {
            for (k, d) in *rows {
                let all = format!("{title} {k} {d}").to_lowercase();
                assert!(!all.contains("playbar"), "{all}");
                assert!(!all.contains("fullscreen"), "{all}");
            }
        }
        // And it is drawn.
        let buf = draw_help(160, 120);
        let drawn = (0..buf.area.height).any(|y| {
            (0..buf.area.width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
                .contains("Mouse")
        });
        assert!(drawn);
    }

    #[test]
    fn help_uses_three_columns_when_wide() {
        // 160 wide: rail 10, no panel, 150 for Help.
        let buf = draw_help(160, 40);
        let width = 150u16;
        let col = (width - 2 * HELP_COLUMN_GAP) / 3;
        // Rows 1.. down to the bottom bar (the last three rows).
        let body = 1..37u16;
        for c in 1..3u16 {
            let start = 10 + c * (col + HELP_COLUMN_GAP);
            for x in start - HELP_COLUMN_GAP..start {
                assert!(
                    body.clone().all(|y| buf[(x, y)].symbol() == " "),
                    "gap before column {c} at x={x}"
                );
            }
            assert!(
                body.clone().any(|y| buf[(start, y)].symbol() != " "),
                "column {c} has text"
            );
        }
        assert_eq!(help_column_splits(&[4, 4, 4, 4, 4, 4], 3), vec![2, 4]);
    }

    #[test]
    fn help_renders_at_every_size_without_panicking() {
        for (w, h) in [(160, 40), (120, 30), (80, 24), (40, 10), (1, 1)] {
            draw_help(w, h);
        }
    }
}
