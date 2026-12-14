//! The bottom bar: transport buttons, seek bar, volume bar, and the hint row.

use super::hit::Hits;
use super::*;
use unicode_width::UnicodeWidthStr;

// Two-cell glyphs from the Geometric Shapes block, so every button has the same
// width in any font (the media-control emoji fall back to wider glyphs).
const PREV: &str = "|\u{25c0}";
const NEXT: &str = "\u{25b6}|";
const PLAY: &str = "\u{25b6} ";
const PAUSE: &str = "\u{25ae}\u{25ae}";
const TRACK: &str = "\u{2501}";
const THUMB: &str = "\u{25cf}";
/// Each transport button's click target, wider than its one-column glyph.
const BUTTON_W: u16 = 4;
const VOLUME_BAR_W: u16 = 10;

/// Bottom of the shell: `area` is the bottom bar plus the hint row. From the
/// bottom up: the hint row, the transport row, a rule. At very small heights
/// the rule goes first, then the transport row.
pub(super) fn render_bottom(
    frame: &mut Frame,
    app: &AppState,
    hits: &mut Hits,
    area: Rect,
    hint: &str,
) {
    if area.is_empty() {
        return;
    }
    let row = |from_bottom: u16| Rect {
        y: area.bottom().saturating_sub(from_bottom),
        height: 1,
        ..area
    };
    render_hint(frame, app, row(1), hint);
    if area.height >= 2 {
        render_transport(frame, app, hits, row(2));
    }
    if area.height >= 3 {
        frame.render_widget(
            Block::default()
                .borders(Borders::TOP)
                .border_style(Style::default().fg(DIM)),
            row(3),
        );
    }
}

/// A seek or volume bar: `━` track, `●` thumb at `ratio`. The thumb sits in
/// the cell a click there resolves to (`Hits::resolve`), so clicking where it
/// is drawn leaves it in place.
fn bar(width: u16, ratio: f64, fill: Color) -> Line<'static> {
    let w = width as usize;
    if w == 0 {
        return Line::default();
    }
    let thumb = ((ratio.clamp(0.0, 1.0) * w as f64) as usize).min(w - 1);
    Line::from(vec![
        Span::styled(TRACK.repeat(thumb), Style::default().fg(fill)),
        Span::styled(THUMB, Style::default().fg(fill)),
        Span::styled(TRACK.repeat(w - thumb - 1), Style::default().fg(DIM)),
    ])
}

fn render_transport(frame: &mut Frame, app: &AppState, hits: &mut Hits, area: Rect) {
    if area.is_empty() {
        return;
    }
    let right = area.right();
    let mut x = area.x;
    // Places `text` at `x` if it fits and advances past it plus `gap`.
    let put = |frame: &mut Frame, x: &mut u16, w: u16, content: Line<'static>, gap: u16| {
        if w == 0 || x.saturating_add(w) > right {
            return None;
        }
        let r = Rect::new(*x, area.y, w, 1);
        frame.render_widget(Paragraph::new(content), r);
        *x = x.saturating_add(w).saturating_add(gap);
        Some(r)
    };

    let play = if app.playing == Some(true) {
        PAUSE
    } else {
        PLAY
    };
    for (glyph, action) in [
        (PREV, Action::Prev),
        (play, Action::PlayPause),
        (NEXT, Action::Next),
    ] {
        let content = Line::from(format!(" {glyph} ")).alignment(Alignment::Center);
        match put(frame, &mut x, BUTTON_W, content, 0) {
            Some(r) => hits.add(r, action),
            None => return,
        }
    }
    x = x.saturating_add(2);

    // like/shuffle/repeat live in the panel; with it hidden they sit here, when
    // there is room to keep the seek bar usable.
    if area.width >= 80 && !shell::panel_shown(area.width, app.panel_visible, *app.nav.top()) {
        for (glyph, style, action) in toggle_buttons(app) {
            let content = Line::from(format!(" {glyph} "))
                .alignment(Alignment::Center)
                .style(style);
            if let Some(r) = put(frame, &mut x, TOGGLE_W, content, 0) {
                hits.add(r, action);
            }
        }
        x = x.saturating_add(2);
    }

    // Volume goes on the right edge, so reserve it before the middle grows.
    let show_volume = area.width >= 60;
    let volume_w = if show_volume { 4 + VOLUME_BAR_W + 1 } else { 0 };
    let middle_right = right.saturating_sub(volume_w);

    let fill = if app.playing == Some(false) {
        DIM
    } else {
        ACCENT
    };
    let pos = format_mmss(app.position);
    let dur = format_mmss(app.duration);
    let pos_w = pos.width() as u16;
    let dur_w = dur.width() as u16;

    // Title: about a quarter of the row on wide terminals, none on narrow ones
    // (the panel or Now Playing shows it there).
    let title_w = if area.width >= 70 {
        (area.width / 4).min(36)
    } else {
        0
    };
    if title_w > 0 {
        let title = header(app, usize::MAX);
        let content = Line::from(truncate_width(&title, title_w as usize));
        put(frame, &mut x, title_w, content, 2);
    }

    // `pos ━━━●━━━ dur`: the bar takes what is left, rounded down to an even
    // width so its middle column resolves to exactly 0.5.
    let room = middle_right
        .saturating_sub(x)
        .saturating_sub(pos_w + 1 + 1 + dur_w + 2);
    let seek_w = room - room % 2;
    if seek_w >= 2 {
        put(
            frame,
            &mut x,
            pos_w,
            Line::from(pos).style(Style::default().fg(DIM)),
            1,
        );
        if let Some(r) = put(
            frame,
            &mut x,
            seek_w,
            bar(
                seek_w,
                app.seek_drag.map_or(progress_ratio(app), f64::from),
                fill,
            ),
            1,
        ) {
            hits.add(r, Action::SeekTo(0.0));
        }
        put(
            frame,
            &mut x,
            dur_w,
            Line::from(dur).style(Style::default().fg(DIM)),
            0,
        );
    }

    if show_volume {
        let mut vx = middle_right;
        put(
            frame,
            &mut vx,
            4,
            Line::from("vol ").style(Style::default().fg(DIM)),
            0,
        );
        let ratio = f64::from(app.volume) / f64::from(u16::MAX);
        if let Some(r) = put(
            frame,
            &mut vx,
            VOLUME_BAR_W,
            bar(VOLUME_BAR_W, ratio, ACCENT),
            0,
        ) {
            hits.add(r, Action::SetVolume(0.0));
        }
    }
}

/// The hint row. A mutation's result, then Playlist Detail's move mode, take
/// it over before the screen's key hints.
fn render_hint(frame: &mut Frame, app: &AppState, area: Rect, hint: &str) {
    // One column in, matching the transport row above.
    let area = Rect {
        x: area.x.saturating_add(1),
        width: area.width.saturating_sub(1),
        ..area
    };
    if area.is_empty() {
        return;
    }
    let w = area.width as usize;
    if let Some((message, is_error)) = &app.status {
        let color = if *is_error { DANGER } else { ACCENT };
        frame.render_widget(
            Paragraph::new(truncate_width(message, w)).style(Style::default().fg(color)),
            area,
        );
        return;
    }
    // Enter and Esc clear move mode before any mutation is dispatched, so no
    // result can land while this is showing.
    if *app.nav.top() == Screen::PlaylistDetail
        && app
            .playlist_detail
            .as_ref()
            .is_some_and(|pd| pd.move_mode.is_some())
    {
        let lead = "MOVE MODE";
        let rest = "  \u{2191}/\u{2193} relocate, g jump to position, Enter confirm, Esc cancel";
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    truncate_width(lead, w),
                    Style::default().fg(WARN).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    truncate_width(rest, w.saturating_sub(lead.width())),
                    Style::default().fg(DIM),
                ),
            ])),
            area,
        );
        return;
    }
    frame.render_widget(
        Paragraph::new(truncate_width(hint, w)).style(Style::default().fg(DIM)),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};
    use std::collections::HashSet;

    fn app() -> AppState {
        let mut app = AppState::new(false, HashSet::new(), HashSet::new(), u16::MAX / 2);
        app.playing = Some(true);
        app.track_artist = Some("Artist".into());
        app.track_title = Some("Title".into());
        app.position = Duration::from_secs(30);
        app.duration = Duration::from_secs(200);
        app
    }

    fn draw(w: u16, h: u16, app: &AppState) -> Hits {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        let mut hits = Hits::default();
        terminal
            .draw(|frame| {
                let area = frame.area();
                render_bottom(frame, app, &mut hits, area, "hint text")
            })
            .unwrap();
        hits
    }

    /// The cells of row `y` whose action matches `pred`, as (first x, count).
    fn span_of(hits: &Hits, w: u16, y: u16, pred: impl Fn(&Action) -> bool) -> Option<(u16, u16)> {
        let xs: Vec<u16> = (0..w)
            .filter(|&x| hits.at(x, y).is_some_and(&pred))
            .collect();
        Some((*xs.first()?, xs.len() as u16))
    }

    #[test]
    fn bottom_registers_prev_play_next_seek_and_volume() {
        let hits = draw(120, 3, &app());
        let row = 1;
        for want in [Action::Prev, Action::PlayPause, Action::Next] {
            assert!(
                span_of(&hits, 120, row, |a| *a == want).is_some(),
                "missing {want:?}"
            );
        }
        assert!(span_of(&hits, 120, row, |a| matches!(a, Action::SeekTo(_))).is_some());
        assert!(span_of(&hits, 120, row, |a| matches!(a, Action::SetVolume(_))).is_some());
    }

    #[test]
    fn seek_click_at_half_width_gives_seekto_0_5() {
        for w in [80u16, 81, 120, 157] {
            let hits = draw(w, 3, &app());
            let (x, len) = span_of(&hits, w, 1, |a| matches!(a, Action::SeekTo(_)))
                .expect("seek bar registered");
            assert_eq!(
                hits.resolve(x + len / 2, 1),
                Some(Action::SeekTo(0.5)),
                "w={w}"
            );
            assert_eq!(hits.resolve(x, 1), Some(Action::SeekTo(0.0)), "w={w}");
        }
    }

    #[test]
    fn volume_click_resolves_to_a_fraction() {
        let hits = draw(120, 3, &app());
        let (x, len) =
            span_of(&hits, 120, 1, |a| matches!(a, Action::SetVolume(_))).expect("volume bar");
        assert_eq!(hits.resolve(x, 1), Some(Action::SetVolume(0.0)));
        assert_eq!(
            hits.resolve(x + len - 1, 1),
            Some(Action::SetVolume(1.0)),
            "the last cell is full volume"
        );
    }

    #[test]
    fn a_seek_drag_moves_the_drawn_thumb() {
        let mut app = app();
        app.seek_drag = Some(0.0);
        let mut terminal = Terminal::new(TestBackend::new(120, 3)).unwrap();
        let mut hits = Hits::default();
        terminal
            .draw(|frame| {
                let area = frame.area();
                render_bottom(frame, &app, &mut hits, area, "")
            })
            .unwrap();
        let (x, _) = span_of(&hits, 120, 1, |a| matches!(a, Action::SeekTo(_))).unwrap();
        assert_eq!(terminal.backend().buffer()[(x, 1)].symbol(), THUMB);
    }

    #[test]
    fn toggles_sit_in_the_bar_only_when_the_panel_is_hidden() {
        let toggles = |hits: &Hits, w: u16| {
            [
                Action::ToggleLike,
                Action::ToggleShuffle,
                Action::ToggleRepeat,
            ]
            .map(|a| span_of(hits, w, 1, |x| *x == a).is_some())
        };
        // 120 wide with the panel visible: they live in the panel.
        assert_eq!(toggles(&draw(120, 3, &app()), 120), [false; 3]);
        let mut hidden = app();
        hidden.panel_visible = false;
        assert_eq!(toggles(&draw(120, 3, &hidden), 120), [true; 3]);
        // Narrow terminal: panel hidden by width.
        for w in [80u16, 81, 100] {
            let hits = draw(w, 3, &app());
            assert_eq!(toggles(&hits, w), [true; 3], "w={w}");
            let (x, len) =
                span_of(&hits, w, 1, |a| matches!(a, Action::SeekTo(_))).expect("seek bar kept");
            assert_eq!(hits.resolve(x + len / 2, 1), Some(Action::SeekTo(0.5)));
        }
        assert_eq!(toggles(&draw(70, 3, &app()), 70), [false; 3]);
    }

    #[test]
    fn bottom_survives_tiny_areas() {
        for (w, h) in [(0, 0), (1, 1), (40, 1), (40, 2), (10, 3), (40, 3), (80, 3)] {
            draw(w, h, &app());
        }
    }
}
