//! Now Playing's Stage: the lyric sheet, big and centred, in the main area.
//! The panel beside it carries the cover, title and artist; when the panel is
//! hidden (narrow terminal, `\`), a compact title/artist header takes its place
//! here so what is playing stays visible.

use super::*;

/// Every lyric line is drawn at one size (`BigLyrics::scale_compact`, or the
/// terminal's own font when the image path is unavailable); the current line is
/// bold and swept, the rest fade by distance (`lyric_tier_color`). A click on a
/// synced line seeks to it (`Action::SeekToLine`), registered after the lyrics
/// are drawn and covering exactly the rows they occupy.
pub(super) fn render_stage(
    frame: &mut Frame,
    app: &AppState,
    images: &mut ImageState,
    hits: &mut Hits,
    area: Rect,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let panel = panel_shown(frame.area().width, app.panel_visible, Screen::NowPlaying);
    let playing = app.track_artist.is_some() && app.track_title.is_some();
    let area = if panel && playing {
        area
    } else {
        render_stage_header(frame, app, area)
    };
    if area.height == 0 {
        return;
    }
    let lyrics_area = render_lyrics_credit(frame, app, area, Alignment::Center);
    let synced = matches!(&app.lyrics, LyricsState::Synced(lines) if !lines.is_empty());
    if render_big_lyrics(frame, app, images, lyrics_area, Alignment::Center) {
        if synced {
            let cell = real_cell_size(images.picker.as_ref());
            for (i, rect) in images.big_lyrics.line_rects(lyrics_area, cell) {
                // Odd body lines are the blank spacers `body_lines` interleaves.
                if i % 2 == 0 {
                    hits.add(rect, Action::SeekToLine(i / 2));
                }
            }
        }
        return;
    }
    render_stage_text(frame, app, hits, lyrics_area, synced);
}

/// Rows the Stage header takes with its "Playing from" row: title, artist,
/// context, blank.
const STAGE_HEADER_WITH_CONTEXT: u16 = 4;

/// What is playing, for when the panel is not there to say it: the title
/// (bold) over artist and album (dim) and, when known and there is room,
/// "Playing from {label}" (dim), centred, then a blank row. Nothing
/// loaded: the one-line idle/reconnecting header instead. Returns the area left
/// below it.
fn render_stage_header(frame: &mut Frame, app: &AppState, area: Rect) -> Rect {
    let w = usize::from(area.width);
    let centered = |text: String, style: Style| {
        Paragraph::new(text)
            .alignment(Alignment::Center)
            .style(style)
    };
    let bold = Style::default().add_modifier(Modifier::BOLD);
    let mut rows: Vec<Paragraph<'static>> = Vec::new();
    match (&app.track_artist, &app.track_title) {
        (Some(artist), Some(title)) => {
            rows.push(centered(truncate_width(&marked_title(app, title), w), bold));
            let artist_album = match &app.track_album {
                Some(al) => format!("{artist} \u{2014} {al}"),
                None => artist.clone(),
            };
            rows.push(centered(
                truncate_width(&artist_album, w),
                Style::default().fg(DIM),
            ));
            // Only when the lyrics keep at least two rows below the header.
            if let Some(context) = playing_from(app)
                && area.height >= STAGE_HEADER_WITH_CONTEXT + 2
            {
                rows.push(centered(
                    truncate_width(&context, w),
                    Style::default().fg(DIM),
                ));
            }
        }
        _ => rows.push(centered(header(app, w), bold)),
    }
    let used = (rows.len() as u16 + 1).min(area.height);
    for (k, row) in rows.into_iter().enumerate().take(usize::from(used)) {
        frame.render_widget(
            row,
            Rect {
                y: area.y + k as u16,
                height: 1,
                ..area
            },
        );
    }
    Rect {
        y: area.y + used,
        height: area.height - used,
        ..area
    }
}

/// The Stage in the terminal's own font, used when the image path is not
/// available. Lines are wrapped by display width (`wrap_styled`) and each row
/// drawn in a rect exactly its width, centred, with the current line's middle at
/// the area's middle. A status message with no current line is centred
/// vertically when it fits, else shown from the top.
fn render_stage_text(frame: &mut Frame, app: &AppState, hits: &mut Hits, area: Rect, synced: bool) {
    let rows: Vec<(usize, Line<'static>)> = body_lines(app)
        .iter()
        .enumerate()
        .flat_map(|(i, line)| {
            wrap_styled(line, area.width)
                .into_iter()
                .map(move |row| (i, row))
        })
        .collect();
    let height = i64::from(area.height);
    let total = rows.len() as i64;
    let first = match current_body_line_row(app) {
        Some(current) => {
            let before = rows.iter().take_while(|(i, _)| *i < current).count() as i64;
            let own = rows.iter().filter(|(i, _)| *i == current).count() as i64;
            before + own / 2 - height / 2
        }
        None if total < height => -((height - total) / 2),
        None => 0,
    };
    for (k, (i, row)) in rows.into_iter().enumerate() {
        let y = k as i64 - first;
        if !(0..height).contains(&y) {
            continue;
        }
        let width = (row.width().min(usize::from(area.width))) as u16;
        if width == 0 {
            continue;
        }
        let rect = Rect {
            x: area.x + (area.width - width) / 2,
            y: area.y + y as u16,
            width,
            height: 1,
        };
        frame.render_widget(Paragraph::new(row), rect);
        // Synced sheets only: odd body lines are spacers, and unsynced text has
        // no timestamps to seek to.
        if synced && i % 2 == 0 {
            hits.add(rect, Action::SeekToLine(i / 2));
        }
    }
}

/// Splits off the last row of a lyrics pane for the credit line. Fewer than
/// three rows and the credit gives way instead: two rows of lyrics is the
/// least worth keeping.
pub(super) fn credit_split(area: Rect, has_credit: bool) -> (Rect, Option<Rect>) {
    if !has_credit || area.height < 3 {
        return (area, None);
    }
    let lyrics = Rect {
        height: area.height - 1,
        ..area
    };
    let credit = Rect {
        y: area.y + area.height - 1,
        height: 1,
        ..area
    };
    (lyrics, Some(credit))
}

/// Draws the dim "where these lyrics came from" line (when there is one)
/// and returns the area left for the lyrics themselves.
pub(super) fn render_lyrics_credit(
    frame: &mut Frame,
    app: &AppState,
    area: Rect,
    alignment: Alignment,
) -> Rect {
    let (lyrics, credit_area) = credit_split(area, app.lyrics_credit.is_some());
    if let (Some(credit_area), Some(credit)) = (credit_area, app.lyrics_credit.as_deref()) {
        let text = truncate_ellipsis(credit, credit_area.width as usize);
        frame.render_widget(
            Paragraph::new(text)
                .style(Style::default().fg(DIM))
                .alignment(alignment),
            credit_area,
        );
    }
    lyrics
}

#[cfg(test)]
mod credit_split_tests {
    use super::*;

    fn area(height: u16) -> Rect {
        Rect {
            x: 4,
            y: 10,
            width: 60,
            height,
        }
    }

    #[test]
    fn no_credit_leaves_the_lyrics_area_untouched() {
        assert_eq!(credit_split(area(20), false), (area(20), None));
    }

    #[test]
    fn a_credit_takes_exactly_the_last_row() {
        let (lyrics, credit) = credit_split(area(20), true);
        assert_eq!(
            lyrics,
            Rect {
                height: 19,
                ..area(20)
            }
        );
        assert_eq!(
            credit,
            Some(Rect {
                x: 4,
                y: 29,
                width: 60,
                height: 1
            })
        );
    }

    #[test]
    fn the_two_never_overlap_and_together_fill_the_area() {
        let (lyrics, credit) = credit_split(area(12), true);
        let credit = credit.unwrap();
        assert_eq!(lyrics.y + lyrics.height, credit.y);
        assert_eq!(credit.y + credit.height, area(12).y + area(12).height);
    }

    #[test]
    fn a_pane_too_short_to_spare_a_row_shows_lyrics_only() {
        // Two rows of lyrics is the least worth keeping; below that the
        // credit gives way rather than squeezing the lyrics out.
        assert_eq!(credit_split(area(2), true), (area(2), None));
        assert_eq!(credit_split(area(0), true), (area(0), None));
        assert!(credit_split(area(3), true).1.is_some());
    }
}

#[cfg(test)]
pub(in crate::ui) mod stage_tests {
    use super::*;
    use crate::lyrics::LyricLine;
    use ratatui::{Terminal, backend::TestBackend, buffer::Buffer};

    pub(in crate::ui) fn synced(texts: &[&str]) -> LyricsState {
        LyricsState::Synced(
            texts
                .iter()
                .enumerate()
                .map(|(i, t)| LyricLine {
                    timestamp: Duration::from_secs(10 * i as u64 + 5),
                    text: (*t).to_string(),
                    words: Vec::new(),
                })
                .collect(),
        )
    }

    pub(in crate::ui) fn app_with(lyrics: LyricsState, current: Option<usize>) -> AppState {
        let mut app = AppState::new(false, Default::default(), Default::default(), 0);
        app.track_artist = Some("Some Artist".into());
        app.track_title = Some("Some Title".into());
        app.duration = Duration::from_secs(200);
        app.lyrics = lyrics;
        app.current_line = current;
        app
    }

    fn draw(w: u16, h: u16, app: &AppState, images: &mut ImageState) -> (Hits, Buffer) {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        let mut hits = Hits::default();
        let buf = terminal
            .draw(|f| {
                let area = f.area();
                render_stage(f, app, images, &mut hits, area);
            })
            .unwrap()
            .buffer
            .clone();
        (hits, buf)
    }

    fn row_text(buf: &Buffer, y: u16) -> String {
        (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect()
    }

    /// Column and row where `needle` starts (ASCII text only).
    fn find(buf: &Buffer, needle: &str) -> Option<(u16, u16)> {
        (0..buf.area.height).find_map(|y| row_text(buf, y).find(needle).map(|x| (x as u16, y)))
    }

    fn kitty_images(scale: f32) -> Option<ImageState> {
        #[allow(deprecated)]
        let mut picker =
            ratatui_image::picker::Picker::from_fontsize(ratatui_image::FontSize::new(18, 40));
        picker.set_protocol_type(ratatui_image::picker::ProtocolType::Kitty);
        Some(ImageState {
            picker: Some(picker),
            big_lyrics: BigLyrics::with_system_fonts(scale)?,
            ..ImageState::default()
        })
    }

    const SHEET: [&str; 7] = [
        "alpha one",
        "bravo two",
        "charlie three",
        "delta four",
        "echo five",
        "\u{591c}\u{306b}\u{99c6}\u{3051}\u{308b}",
        "a much longer closing line that has to wrap across more than one row here, even on a wide stage",
    ];

    #[test]
    fn every_lyric_line_uses_the_same_font_scale() {
        // The image path: each wrapped row of every line, current or not, is
        // laid out at the one `scale_compact` size (cell height 40 px * 1.3).
        let Some(mut images) = kitty_images(1.3) else {
            return;
        };
        for current in [0, 3, 6] {
            let app = app_with(synced(&SHEET), Some(current));
            draw(80, 30, &app, &mut images);
            let sizes = images.big_lyrics.line_font_px();
            assert!(sizes.len() >= SHEET.len(), "every line laid out: {sizes:?}");
            for px in sizes {
                assert!((px - 40.0 * 1.3).abs() < 1e-3, "line at {px}px");
            }
        }
        // The text fallback: one terminal row per wrapped row for every line,
        // so no line is drawn larger or smaller than another.
        let app = app_with(synced(&SHEET), Some(2));
        let (_, buf) = draw(80, 30, &app, &mut ImageState::default());
        for text in ["alpha one", "bravo two", "charlie three", "delta four"] {
            let (_, y) = find(&buf, text).expect(text);
            assert!(!row_text(&buf, y + 1).contains(text));
        }
    }

    #[test]
    fn non_current_lines_are_not_dimmer_than_the_far_tier_floor() {
        // xterm grey ramp: index 232 + k is 8 + 10k.
        fn level(c: Color) -> u32 {
            match c {
                Color::Indexed(i @ 232..=255) => 8 + 10 * u32::from(i - 232),
                Color::White => 255,
                other => panic!("not a grey tier: {other:?}"),
            }
        }
        assert_eq!(lyric_tier_color(0), ACCENT);
        assert_eq!(lyric_tier_color(1), Color::Indexed(247), "neighbours ~62%");
        assert_eq!(lyric_tier_color(2), Color::Indexed(244), "mid 50%");
        assert_eq!(lyric_tier_color(3), Color::Indexed(244), "mid 50%");
        assert_eq!(lyric_tier_color(4), Color::Indexed(242), "far ~40%");
        let mut previous = u32::MAX;
        for d in 1..200 {
            let l = level(lyric_tier_color(d));
            assert!(
                l * 100 >= 40 * 255,
                "distance {d}: {l}/255 below the 40% floor"
            );
            assert!(l <= previous, "fades with distance");
            previous = l;
        }
        // And the Stage really draws them: the far line is not `DIM`.
        let app = app_with(synced(&SHEET), Some(0));
        let (_, buf) = draw(80, 30, &app, &mut ImageState::default());
        let (x, y) = find(&buf, "echo five").expect("far line shown");
        assert_eq!(buf[(x, y)].fg, lyric_tier_color(4));
        let (x, y) = find(&buf, "alpha one").expect("current line shown");
        assert!(buf[(x, y)].modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn clicking_a_lyric_line_registers_seektoline() {
        let app = app_with(synced(&SHEET), Some(2));
        let (hits, buf) = draw(80, 30, &app, &mut ImageState::default());
        for (i, text) in SHEET.iter().take(5).enumerate() {
            let (x, y) = find(&buf, text).expect(text);
            let len = text.len() as u16;
            for k in 0..len {
                assert_eq!(hits.at(x + k, y), Some(&Action::SeekToLine(i)), "{text}");
            }
            // Exactly the rendered text: nothing either side, nothing on the spacer.
            assert_eq!(hits.at(x - 1, y), None, "{text} left edge");
            assert_eq!(hits.at(x + len, y), None, "{text} right edge");
            assert_eq!(hits.at(x, y + 1), None, "{text} spacer row");
        }
        // A wrapped line registers each of its rows, and the CJK line its
        // display width (two columns per character).
        let mut wrapped_rows = 0;
        let mut cjk_cells = 0;
        for y in 0..30 {
            for x in 0..80 {
                match hits.at(x, y) {
                    Some(Action::SeekToLine(6)) => {
                        wrapped_rows +=
                            u16::from(x == 0 || hits.at(x - 1, y) != Some(&Action::SeekToLine(6)))
                    }
                    Some(Action::SeekToLine(5)) => cjk_cells += 1,
                    _ => {}
                }
            }
        }
        assert_eq!(
            wrapped_rows, 2,
            "the long line wraps to two rows at 80 columns"
        );
        assert_eq!(cjk_cells, 10);

        // The image path registers the lines it drew, inside the area only.
        if let Some(mut images) = kitty_images(1.3) {
            let (hits, _) = draw(80, 30, &app, &mut images);
            let lines: std::collections::BTreeSet<usize> = (0..30)
                .flat_map(|y| (0..80).map(move |x| (x, y)))
                .filter_map(|(x, y)| match hits.at(x, y) {
                    Some(Action::SeekToLine(i)) => Some(*i),
                    _ => None,
                })
                .collect();
            assert!(lines.contains(&2), "current line clickable: {lines:?}");
            // Every registered rect is a drawn lyric row: within the area, and
            // only synced line indices.
            assert!(lines.iter().all(|i| *i < SHEET.len()));
            assert!(hits.resolve(79, 29).is_none());
        }
    }

    #[test]
    fn lines_without_timestamps_or_lyrics_register_no_seek() {
        for lyrics in [
            LyricsState::Plain("one\ntwo\nthree".into()),
            LyricsState::Loading,
            LyricsState::NotFound,
            LyricsState::Idle,
            LyricsState::Instrumental,
            LyricsState::SessionEnded,
            LyricsState::Synced(Vec::new()),
        ] {
            let app = app_with(lyrics, None);
            let (hits, _) = draw(80, 30, &app, &mut ImageState::default());
            for y in 0..30 {
                for x in 0..80 {
                    assert_eq!(hits.at(x, y), None);
                }
            }
        }
        let (_, buf) = draw(
            80,
            30,
            &app_with(LyricsState::Loading, None),
            &mut ImageState::default(),
        );
        assert!(find(&buf, "fetching lyrics").is_some());
    }

    #[test]
    fn the_stage_survives_tiny_areas() {
        let app = app_with(synced(&SHEET), Some(3));
        for (w, h) in [(0, 0), (1, 1), (2, 1), (40, 10), (10, 3)] {
            let mut terminal = Terminal::new(TestBackend::new(w.max(1), h.max(1))).unwrap();
            let mut hits = Hits::default();
            terminal
                .draw(|f| {
                    let area = Rect::new(0, 0, w, h);
                    render_stage(f, &app, &mut ImageState::default(), &mut hits, area);
                })
                .unwrap();
        }
    }

    #[test]
    fn a_hidden_panel_puts_playing_from_in_the_stage_header() {
        let mut app = app_with(synced(&SHEET), Some(0));
        app.context_label = Some("Road Trip".into());
        // 100 columns: panel hidden, so the Stage header carries it.
        let (hits, buf) = draw(100, 30, &app, &mut ImageState::default());
        let (_, artist_y) = find(&buf, "Some Artist").expect("artist row");
        let (x, y) = find(&buf, "Playing from Road Trip").expect("context row");
        assert_eq!(y, artist_y + 1);
        assert_eq!(buf[(x, y)].fg, DIM);
        assert!((0..100).all(|x| hits.at(x, y).is_none()));
        // Panel shown: the panel says it, the Stage does not.
        let (_, buf) = draw(160, 30, &app, &mut ImageState::default());
        assert!(find(&buf, "Playing from").is_none());
        // No label, or an empty one: no row.
        app.context_label = Some(String::new());
        let (_, buf) = draw(100, 30, &app, &mut ImageState::default());
        assert!(find(&buf, "Playing from").is_none());
        // Too short to spare the row: dropped, not squeezed.
        app.context_label = Some("Road Trip".into());
        for h in [1, 2, 3, 4, 5] {
            let (_, buf) = draw(100, h, &app, &mut ImageState::default());
            assert!(find(&buf, "Playing from").is_none(), "height {h}");
        }
    }

    #[test]
    fn a_long_cjk_playing_from_label_in_the_stage_header_truncates_by_display_width() {
        use unicode_width::UnicodeWidthChar;
        let mut app = app_with(synced(&SHEET), Some(0));
        app.context_label = Some("\u{591c}\u{306b}\u{99c6}\u{3051}\u{308b}".repeat(8));
        let (_, buf) = draw(40, 20, &app, &mut ImageState::default());
        let row = (0..20)
            .map(|y| row_text(&buf, y))
            .find(|r| r.contains("Playing from"))
            .expect("context row");
        assert!(row.contains('\u{2026}'), "truncated: {row}");
        // The test buffer shows a wide character's second cell as a space, so
        // the display width is counted from the characters themselves.
        let wide = row.chars().filter(|c| c.width() == Some(2)).count();
        let shown = "Playing from ".len() + 2 * wide + 1;
        assert!(wide > 0 && shown <= 40, "{shown} columns: {row}");
    }

    #[test]
    fn a_hidden_panel_puts_title_and_artist_on_the_stage() {
        // 100 columns: under the panel's 110-column threshold.
        let app = app_with(synced(&SHEET), Some(0));
        let (_, buf) = draw(100, 30, &app, &mut ImageState::default());
        assert!(find(&buf, "Some Title").is_some());
        assert!(find(&buf, "Some Artist").is_some());
        // Wide enough for the panel: it carries them, the Stage does not.
        let (_, buf) = draw(160, 30, &app, &mut ImageState::default());
        assert!(find(&buf, "Some Title").is_none());
    }
}
