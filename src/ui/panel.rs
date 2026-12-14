//! The now-playing panel: cover, title and artist, like/shuffle/repeat
//! toggles, and the next few queue rows.

use super::hit::{Action, Hits};
use super::*;
use crate::state::{Fetch, RepeatMode, ShuffleMode};

/// Each toggle's click target, wider than its one-column glyph.
pub(super) const TOGGLE_W: u16 = 3;

/// The like, shuffle and repeat buttons as `(glyph, style, action)`. On/off is
/// foreground colour and weight only. Shared with the bottom bar, which shows
/// them when the panel is hidden.
pub(super) fn toggle_buttons(app: &AppState) -> [(&'static str, Style, Action); 3] {
    let on = Style::default().fg(ACCENT).add_modifier(Modifier::BOLD);
    let off = Style::default().fg(DIM);
    let liked = if app.current_track_liked() == Some(true) {
        on
    } else {
        off
    };
    let shuffle = match ShuffleMode::from_flags(app.shuffle, app.smart_shuffle) {
        ShuffleMode::Off => off,
        ShuffleMode::On => Style::default().fg(ACCENT),
        ShuffleMode::Smart => on,
    };
    let repeat = match app.repeat {
        RepeatMode::Off => off,
        RepeatMode::Context => Style::default().fg(ACCENT),
        RepeatMode::Track => on.add_modifier(Modifier::UNDERLINED),
    };
    [
        ("\u{2665}", liked, Action::ToggleLike),
        ("\u{21c4}", shuffle, Action::ToggleShuffle),
        ("\u{21bb}", repeat, Action::ToggleRepeat),
    ]
}

/// `area` is the panel's full rect. Top to bottom: cover, title, artist,
/// "Playing from" (when known), the toggles, then "up next" rows. Each part is dropped when the height runs out.
/// `cover_only` (the Queue screen already lists the queue) omits the rows.
pub(super) fn render_panel(
    frame: &mut Frame,
    app: &AppState,
    images: &mut ImageState,
    hits: &mut Hits,
    area: Rect,
    cover_only: bool,
) {
    // A dim rule down the left edge and along the top, continuing the main
    // area's top rule, so the panel reads as its own column.
    let block = Block::default()
        .borders(Borders::LEFT | Borders::TOP)
        .border_style(Style::default().fg(DIM))
        .padding(Padding::horizontal(1));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.is_empty() {
        return;
    }
    let (Some(title), Some(artist)) = (&app.track_title, &app.track_artist) else {
        frame.render_widget(
            Paragraph::new(truncate_width("nothing playing", inner.width as usize))
                .style(Style::default().fg(DIM)),
            Rect { height: 1, ..inner },
        );
        return;
    };

    // Cover, only when it can be a real square and still leave the text rows.
    const TEXT_ROWS: u16 = 3;
    let square = square_height_cells(inner.width, real_cell_size(images.picker.as_ref()));
    let art_h = square.min(inner.height.saturating_sub(TEXT_ROWS));
    let mut y = inner.y;
    if art_h >= square.min(5) && art_h >= 3 {
        let art_w = if art_h < square {
            // Height-limited: keep it square by narrowing instead.
            square_width_cells(art_h, real_cell_size(images.picker.as_ref())).min(inner.width)
        } else {
            inner.width
        };
        let art = Rect::new(inner.x, y, art_w, art_h);
        let album = app.track_album.as_deref().unwrap_or(title);
        render_art(
            frame,
            app.current_track_uri.as_deref(),
            images,
            artist,
            album,
            art,
        );
        y = y.saturating_add(art_h);
    }
    let bottom = inner.bottom();
    let row = |y: u16| Rect::new(inner.x, y, inner.width, 1);
    let w = inner.width as usize;

    if y < bottom {
        frame.render_widget(
            Paragraph::new(truncate_width(title, w))
                .style(Style::default().add_modifier(Modifier::BOLD)),
            row(y),
        );
        y += 1;
    }
    if y < bottom {
        frame.render_widget(
            Paragraph::new(truncate_width(artist, w)).style(Style::default().fg(DIM)),
            row(y),
        );
        y += 1;
    }
    // Only with a row to spare below it, so the toggles are never pushed out.
    if let Some(context) = playing_from(app)
        && y.saturating_add(1) < bottom
    {
        frame.render_widget(
            Paragraph::new(truncate_width(&context, w)).style(Style::default().fg(DIM)),
            row(y),
        );
        y += 1;
    }
    if y < bottom {
        let mut x = inner.x;
        for (glyph, style, action) in toggle_buttons(app) {
            if x.saturating_add(TOGGLE_W) > inner.right() {
                break;
            }
            let r = Rect::new(x, y, TOGGLE_W, 1);
            frame.render_widget(Paragraph::new(format!("{glyph}  ")).style(style), r);
            hits.add(r, action);
            x += TOGGLE_W;
        }
        y += 1;
    }
    if cover_only {
        return;
    }
    let Fetch::Ready(summary) = &app.queue.fetch else {
        return;
    };
    if summary.queue.is_empty() || y.saturating_add(1) >= bottom {
        return;
    }
    // A blank row, then the header, then the rows that fit.
    y += 1;
    frame.render_widget(
        Paragraph::new(truncate_width("up next", w)).style(Style::default().fg(DIM)),
        row(y),
    );
    y += 1;
    for (i, t) in summary.queue.iter().enumerate() {
        if y >= bottom {
            break;
        }
        let label = format!("{} \u{2014} {}", t.artist, t.title);
        let label = with_recommendation_marker(label, recommended(app, &t.uri));
        frame.render_widget(Paragraph::new(truncate_width(&label, w)), row(y));
        hits.add(row(y), Action::PlayQueueRow(i));
        y += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::queue::QueueSummary;
    use crate::api::search::TrackResult;
    use ratatui::{Terminal, backend::TestBackend};
    use std::collections::HashSet;

    fn track(n: usize) -> TrackResult {
        TrackResult {
            uri: format!("spotify:track:{n}"),
            title: format!("Song {n}"),
            artist: format!("Band {n}"),
            album: "Album".into(),
            artist_uri: String::new(),
            album_uri: String::new(),
        }
    }

    fn app(queued: usize) -> AppState {
        let mut app = AppState::new(false, HashSet::new(), HashSet::new(), 0);
        app.playing = Some(true);
        app.track_title = Some("Now Title".into());
        app.track_artist = Some("Now Artist".into());
        app.track_album = Some("Now Album".into());
        app.queue.fetch = Fetch::Ready(QueueSummary {
            currently_playing: None,
            queue: (0..queued).map(track).collect(),
        });
        app
    }

    fn draw(w: u16, h: u16, app: &AppState, cover_only: bool) -> (Hits, String) {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        let mut hits = Hits::default();
        let mut images = ImageState::default();
        terminal
            .draw(|f| render_panel(f, app, &mut images, &mut hits, f.area(), cover_only))
            .unwrap();
        let buf = terminal.backend().buffer();
        let text = (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        (hits, text)
    }

    fn actions(hits: &Hits, w: u16, h: u16) -> Vec<Action> {
        let mut out: Vec<Action> = Vec::new();
        for y in 0..h {
            for x in 0..w {
                if let Some(a) = hits.at(x, y)
                    && !out.contains(a)
                {
                    out.push(a.clone());
                }
            }
        }
        out
    }

    #[test]
    fn panel_lists_next_queue_rows_and_registers_playqueuerow() {
        let (hits, text) = draw(34, 40, &app(6), false);
        let acts = actions(&hits, 34, 40);
        for i in 0..6 {
            assert!(acts.contains(&Action::PlayQueueRow(i)), "row {i}");
            assert!(text.contains(&format!("Song {i}")), "text {i}");
        }
        // Rows stop where the height does: a short panel shows fewer.
        let (short_hits, short_text) = draw(34, 24, &app(30), false);
        let short = actions(&short_hits, 34, 24);
        assert!(short.contains(&Action::PlayQueueRow(0)));
        assert!(!short.contains(&Action::PlayQueueRow(29)));
        assert!(!short_text.contains("Song 29"));
        for a in [
            Action::ToggleLike,
            Action::ToggleShuffle,
            Action::ToggleRepeat,
        ] {
            assert!(acts.contains(&a), "missing {a:?}");
        }
        assert!(text.contains("Now Title") && text.contains("Now Artist"));
    }

    #[test]
    fn cover_only_registers_no_queue_rows() {
        let (hits, text) = draw(34, 40, &app(6), true);
        let acts = actions(&hits, 34, 40);
        assert!(!acts.iter().any(|a| matches!(a, Action::PlayQueueRow(_))));
        assert!(!text.contains("Song 0"));
        assert!(acts.contains(&Action::ToggleLike));
    }

    #[test]
    fn panel_with_no_track_shows_the_idle_text_and_no_actions() {
        let mut app = AppState::new(false, HashSet::new(), HashSet::new(), 0);
        app.queue.fetch = Fetch::NotStarted;
        let (hits, text) = draw(34, 20, &app, false);
        assert!(text.contains("nothing playing"));
        assert!(actions(&hits, 34, 20).is_empty());
    }

    #[test]
    fn panel_shows_playing_from_under_the_artist_when_set() {
        let mut with = app(0);
        with.context_label = Some("Road Trip".into());
        let (hits, text) = draw(34, 40, &with, false);
        let rows: Vec<&str> = text.lines().collect();
        let artist = rows.iter().position(|r| r.contains("Now Artist")).unwrap();
        assert!(
            rows[artist + 1].contains("Playing from Road Trip"),
            "{text}"
        );
        // Display only: the row is not a click target.
        let y = (artist + 1) as u16;
        assert!((0..34).all(|x| hits.at(x, y).is_none()));

        for label in [None, Some(String::new()), Some("   ".into())] {
            let mut without = app(0);
            without.context_label = label;
            let (_, text) = draw(34, 40, &without, false);
            assert!(!text.contains("Playing from"), "{text}");
        }
    }

    #[test]
    fn a_long_cjk_playing_from_label_truncates_by_display_width() {
        use unicode_width::UnicodeWidthChar;
        let mut a = app(0);
        a.context_label = Some("\u{591c}\u{306b}\u{99c6}\u{3051}\u{308b}".repeat(8));
        let (_, text) = draw(34, 40, &a, false);
        let row = text
            .lines()
            .find(|r| r.contains("Playing from"))
            .expect("row shown");
        assert!(row.contains('\u{2026}'), "truncated: {row}");
        // The test buffer shows a wide character's second cell as a space, so
        // the display width is counted from the characters themselves.
        let wide = row.chars().filter(|c| c.width() == Some(2)).count();
        let shown = "Playing from ".len() + 2 * wide + 1;
        // Inner width is 32 (one column of margin each side).
        assert!(wide > 0 && shown <= 32, "{shown} columns: {row}");
    }

    #[test]
    fn panel_survives_tiny_areas() {
        for (w, h) in [(0, 0), (1, 1), (34, 5), (34, 1), (3, 40), (34, 12)] {
            for cover_only in [false, true] {
                draw(w, h, &app(6), cover_only);
                let mut labelled = app(6);
                labelled.context_label = Some("\u{591c}\u{306b}".repeat(20));
                draw(w, h, &labelled, cover_only);
                draw(
                    w,
                    h,
                    &AppState::new(false, HashSet::new(), HashSet::new(), 0),
                    cover_only,
                );
            }
        }
    }
}
