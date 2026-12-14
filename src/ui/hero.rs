//! Template H: the hero header the detail screens share (Playlist, Album,
//! Artist). A cover square at the left; beside it a dim kind label, the bold
//! title, a dim meta line and a row of buttons. The screen's table goes in
//! the area `render_hero` returns, below the header.
//!
//! Degrades in steps so nothing underflows: under `COVER_MIN_H` rows or
//! `COVER_MIN_W` columns the cover and kind label go first (title, meta,
//! buttons stay); under `META_MIN_H` rows the meta line goes too; a one-row
//! area keeps only the title.

use super::hit::{Action, HeroButton, Hits};
use super::theme::{ACCENT, DIM, truncate_width};
use super::{ImageState, real_cell_size, render_art, square_width_cells};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

/// What the cover square shows: the real cover when `uri` is the playing
/// track's (the only decoded cover there is), otherwise the monogram
/// placeholder seeded by `artist` and `album`, as in the panel.
pub struct HeroArt<'a> {
    pub artist: &'a str,
    pub album: &'a str,
    pub uri: Option<&'a str>,
}

pub struct HeroView<'a> {
    pub kind: &'a str,
    pub title: &'a str,
    pub meta: &'a str,
    pub buttons: &'a [(&'a str, Action)],
    /// Whether shuffle is on, for the Shuffle toggle's style.
    pub shuffle_on: bool,
    pub art: HeroArt<'a>,
}

/// The Shuffle button's label: the shuffle glyph, as on the panel's toggle.
/// It toggles the mode (`s`); it does not start shuffled playback.
pub const SHUFFLE_LABEL: &str = "\u{21c4} Shuffle";

/// Smallest area that keeps the cover.
const COVER_MIN_H: u16 = 12;
const COVER_MIN_W: u16 = 50;
/// Rows of the header when the cover shows (the cover's height).
const COVER_ROWS: u16 = 7;
/// Without the cover, the meta line needs this many rows of area.
const META_MIN_H: u16 = 6;
/// Cells between the cover and the text, and between two buttons.
const GAP: u16 = 2;

pub(super) fn render_hero(
    frame: &mut Frame,
    view: HeroView<'_>,
    images: &mut ImageState,
    hits: &mut Hits,
    area: Rect,
) -> Rect {
    if area.is_empty() {
        return Rect { height: 0, ..area };
    }
    let row = |x: u16, y: u16, width: u16| Rect::new(x, y, width, 1);
    let (header_h, rows) = if area.height >= COVER_MIN_H && area.width >= COVER_MIN_W {
        let cell = real_cell_size(images.picker.as_ref());
        let cover_w = square_width_cells(COVER_ROWS, cell).min(area.width / 3);
        let cover = Rect::new(area.x, area.y, cover_w, COVER_ROWS);
        let art = &view.art;
        render_art(frame, art.uri, images, art.artist, art.album, cover);
        // Text sits beside the cover, bottom-aligned with it: kind, title,
        // meta, a blank row, buttons.
        let x = area.x + cover_w + GAP;
        let width = area.right().saturating_sub(x);
        let top = area.y + COVER_ROWS - 5;
        let rows = [
            Some((row(x, top, width), Part::Kind)),
            Some((row(x, top + 1, width), Part::Title)),
            Some((row(x, top + 2, width), Part::Meta)),
            Some((row(x, top + 4, width), Part::Buttons)),
        ];
        // One blank row between the header and what follows.
        (COVER_ROWS + 1, rows)
    } else {
        let (x, w) = (area.x, area.width);
        let at = |n: u16| row(x, area.y + n, w);
        match area.height {
            1 => (1, [Some((at(0), Part::Title)), None, None, None]),
            h if h < META_MIN_H => (
                2,
                [
                    Some((at(0), Part::Title)),
                    Some((at(1), Part::Buttons)),
                    None,
                    None,
                ],
            ),
            _ => (
                3,
                [
                    Some((at(0), Part::Title)),
                    Some((at(1), Part::Meta)),
                    Some((at(2), Part::Buttons)),
                    None,
                ],
            ),
        }
    };
    for (rect, part) in rows.into_iter().flatten() {
        if rect.is_empty() {
            continue;
        }
        let w = usize::from(rect.width);
        let text = |s: &str, style: Style| Paragraph::new(truncate_width(s, w)).style(style);
        match part {
            Part::Kind => frame.render_widget(text(view.kind, Style::default().fg(DIM)), rect),
            Part::Title => frame.render_widget(
                text(view.title, Style::default().add_modifier(Modifier::BOLD)),
                rect,
            ),
            Part::Meta => frame.render_widget(text(view.meta, Style::default().fg(DIM)), rect),
            Part::Buttons => render_buttons(frame, view.buttons, view.shuffle_on, hits, rect),
        }
    }
    let header_h = header_h.min(area.height);
    Rect {
        y: area.y + header_h,
        height: area.height - header_h,
        ..area
    }
}

#[derive(Clone, Copy)]
enum Part {
    Kind,
    Title,
    Meta,
    Buttons,
}

/// The button row, left to right, the first (the primary action) in the
/// accent colour. Shuffle is a toggle and shows its state: accent while
/// shuffle is on, dim while off. A button that does not fit whole is left
/// out, so every registered rect is exactly its drawn label.
fn render_buttons(
    frame: &mut Frame,
    buttons: &[(&str, Action)],
    shuffle_on: bool,
    hits: &mut Hits,
    rect: Rect,
) {
    let mut x = rect.x;
    for (i, (label, action)) in buttons.iter().enumerate() {
        let width = u16::try_from(label.width()).unwrap_or(u16::MAX);
        if width == 0 || x.saturating_add(width) > rect.right() {
            break;
        }
        let button = Rect { x, width, ..rect };
        let bold = Style::default().add_modifier(Modifier::BOLD);
        let style = match action {
            Action::Hero(HeroButton::Shuffle) if shuffle_on => bold.fg(ACCENT),
            Action::Hero(HeroButton::Shuffle) => Style::default().fg(DIM),
            _ if i == 0 => bold.fg(ACCENT),
            _ => bold,
        };
        frame.render_widget(Paragraph::new(*label).style(style), button);
        hits.add(button, action.clone());
        x = x.saturating_add(width).saturating_add(GAP);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    const BUTTONS: [(&str, Action); 2] = [
        ("\u{25b6} Play", Action::Hero(HeroButton::Play)),
        (SHUFFLE_LABEL, Action::Hero(HeroButton::Shuffle)),
    ];

    /// Draws a hero filling a `w`x`h` terminal; returns hits, the returned
    /// rest area and the buffer.
    fn draw(w: u16, h: u16) -> (Hits, Rect, ratatui::buffer::Buffer) {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        let mut hits = Hits::default();
        let mut images = ImageState::default();
        let mut rest = Rect::default();
        terminal
            .draw(|f| {
                let view = HeroView {
                    kind: "Playlist",
                    title: "\u{65e5}\u{672c}\u{8a9e} Mix",
                    meta: "12 songs",
                    buttons: &BUTTONS,
                    shuffle_on: false,
                    art: HeroArt {
                        artist: "a",
                        album: "b",
                        uri: None,
                    },
                };
                rest = render_hero(f, view, &mut images, &mut hits, f.area());
            })
            .unwrap();
        let buf = terminal.backend().buffer().clone();
        (hits, rest, buf)
    }

    fn row_text(buf: &ratatui::buffer::Buffer, y: u16) -> String {
        (0..buf.area.width)
            .map(|x| buf[(x, y)].symbol().to_string())
            .collect()
    }

    fn find(buf: &ratatui::buffer::Buffer, needle: &str) -> Option<(u16, u16)> {
        (0..buf.area.height).find_map(|y| {
            let cells: Vec<&str> = (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect();
            let first = needle.chars().next()?.to_string();
            (0..cells.len()).find_map(|x| {
                let hit = cells[x] == first && cells[x..].concat().starts_with(needle);
                hit.then_some((x as u16, y))
            })
        })
    }

    #[test]
    fn hero_buttons_register_their_actions() {
        for (w, h) in [(120, 30), (40, 10)] {
            let (hits, _, buf) = draw(w, h);
            for (label, action) in &BUTTONS {
                let (x, y) = find(&buf, label).unwrap_or_else(|| panic!("{label} at {w}x{h}"));
                let width = label.width() as u16;
                for dx in 0..width {
                    assert_eq!(hits.at(x + dx, y), Some(action), "{label} +{dx} at {w}x{h}");
                }
                assert_ne!(hits.at(x + width, y), Some(action), "{label} ends");
            }
        }
    }

    #[test]
    fn hero_returns_the_area_below_the_header() {
        // With the cover: its rows plus one blank row.
        let (_, rest, buf) = draw(120, 30);
        assert_eq!(rest, Rect::new(0, COVER_ROWS + 1, 120, 30 - COVER_ROWS - 1));
        assert!(row_text(&buf, 0).contains('\u{250c}'), "cover border drawn");
        assert!(row_text(&buf, rest.y).trim().is_empty(), "rest left blank");
        // Without (too short): title, meta, buttons.
        let (_, rest, buf) = draw(120, 10);
        assert_eq!(rest, Rect::new(0, 3, 120, 7));
        assert!(row_text(&buf, 0).contains("Mix"));
        assert!(row_text(&buf, 1).contains("12 songs"));
        assert!(!row_text(&buf, 0).contains("Playlist"), "kind dropped");
        // Without (too narrow).
        let (_, rest, _) = draw(40, 30);
        assert_eq!(rest, Rect::new(0, 3, 40, 27));
        // Too short for the meta line.
        let (_, rest, buf) = draw(60, 4);
        assert_eq!(rest, Rect::new(0, 2, 60, 2));
        assert!(row_text(&buf, 1).contains("Play"));
        // One row: title only, nothing left.
        let (hits, rest, _) = draw(60, 1);
        assert_eq!(rest.height, 0);
        assert_eq!(hits.at(0, 0), None);
    }

    #[test]
    fn hero_title_truncates_by_display_width() {
        let (_, _, buf) = draw(8, 3);
        let line = row_text(&buf, 0);
        assert!(line.contains('\u{2026}'), "{line}");
    }

    #[test]
    fn hero_never_panics_at_tiny_sizes() {
        for (w, h) in [
            (1, 1),
            (2, 2),
            (5, 3),
            (40, 10),
            (49, 12),
            (50, 12),
            (50, 11),
        ] {
            let (_, rest, _) = draw(w, h);
            assert!(rest.bottom() <= h && rest.right() <= w, "{w}x{h}: {rest:?}");
        }
    }

    #[test]
    fn hero_draws_no_colour_fills_anywhere() {
        // The cover placeholder included: a transparent terminal shows
        // through every cell.
        let (_, _, buf) = draw(120, 30);
        for y in 0..30 {
            for x in 0..120 {
                assert_eq!(buf[(x, y)].bg, ratatui::style::Color::Reset, "({x},{y})");
            }
        }
    }

    #[test]
    fn the_shuffle_button_reads_as_a_toggle() {
        for on in [false, true] {
            let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
            let mut hits = Hits::default();
            let mut images = ImageState::default();
            let buttons = [
                ("\u{25b6} Play", Action::Hero(HeroButton::Play)),
                (SHUFFLE_LABEL, Action::Hero(HeroButton::Shuffle)),
            ];
            terminal
                .draw(|f| {
                    let view = HeroView {
                        kind: "Album",
                        title: "t",
                        meta: "m",
                        buttons: &buttons,
                        shuffle_on: on,
                        art: HeroArt {
                            artist: "a",
                            album: "b",
                            uri: None,
                        },
                    };
                    render_hero(f, view, &mut images, &mut hits, f.area());
                })
                .unwrap();
            let buf = terminal.backend().buffer().clone();
            let (x, y) = find(&buf, "\u{21c4} Shuffle").expect("labelled as the shuffle toggle");
            let fg = buf[(x, y)].fg;
            if on {
                assert_eq!(fg, ACCENT, "on: accent");
            } else {
                assert_eq!(fg, DIM, "off: dim");
            }
        }
    }
}
