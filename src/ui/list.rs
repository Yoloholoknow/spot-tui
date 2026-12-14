//! Template L: large single-column rows (Library home, Devices, and the
//! Search result columns).
//!
//! Each row is a title with a dim detail under it (or beside it when the area
//! is too short for two-cell rows), after a two-cell gutter holding the active
//! marker (`●`). As in the table template (`table.rs`), the gutter registers
//! `Activate` and the rest of the row `Select`, and both mean the same to the
//! mouse (`input::mouse::row_op`): a click selects, a double click activates
//! (as Enter does). The cursor is reverse video, never a colour fill.

use super::hit::{Action, Hits, ListId};
use super::theme::{ACCENT, DIM, truncate_width};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

/// One row: `title` on top, `detail` dim (may be empty), `active` marked.
pub struct ListRow<'a> {
    pub title: &'a str,
    pub detail: &'a str,
    pub active: bool,
}

/// Cells before the title: the active marker and a space.
const GUTTER: u16 = 2;
const ACTIVE_MARKER: &str = "\u{25cf}";
/// The cursor row's gutter bar.
const CURSOR_BAR: &str = "\u{258c}";
/// Two-cell rows need room for at least this many cell rows, else every row
/// is one cell with the detail beside the title.
const TALL_ROWS_MIN_HEIGHT: u16 = 4;

/// The first row shown: the page holding `selected`, pulled back so the last
/// page is full. Stateless (the signature has no `ListState`), and paging
/// rather than "keep the cursor on the bottom edge", so moving up inside a
/// page does not scroll.
fn page_offset(selected: usize, len: usize, visible: usize) -> usize {
    if visible == 0 || len == 0 {
        return 0;
    }
    let page = selected.min(len - 1) / visible * visible;
    page.min(len.saturating_sub(visible))
}

/// Draws `rows` into `area` with the cursor on `selected` (no cursor when it
/// is out of range) and registers each visible row's click targets.
pub(super) fn render_list_rows(
    frame: &mut Frame,
    rows: &[ListRow<'_>],
    list: ListId,
    selected: usize,
    hits: &mut Hits,
    area: Rect,
) {
    if area.is_empty() || rows.is_empty() {
        return;
    }
    let tall = area.height >= TALL_ROWS_MIN_HEIGHT && rows.iter().any(|r| !r.detail.is_empty());
    let row_h: u16 = if tall { 2 } else { 1 };
    let visible = usize::from(area.height / row_h);
    let offset = page_offset(selected, rows.len(), visible);
    let gutter_w = GUTTER.min(area.width);
    let text_w = usize::from(area.width - gutter_w);
    for (k, row) in rows.iter().enumerate().skip(offset).take(visible) {
        let rect = Rect {
            y: area.y + (k - offset) as u16 * row_h,
            height: row_h,
            ..area
        };
        let marker = if row.active { ACTIVE_MARKER } else { " " };
        // The cursor is a bar in the gutter and bold text, not a filled or
        // inverted row: it has to read on a transparent terminal.
        let lead = if k == selected { CURSOR_BAR } else { " " };
        let gutter = Span::styled(
            format!(
                "{lead}{marker:<width$}",
                width = usize::from(gutter_w).saturating_sub(1)
            ),
            Style::default().fg(ACCENT),
        );
        let title_style = if row.active {
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)
        } else {
            Style::default().add_modifier(Modifier::BOLD)
        };
        let title = truncate_width(row.title, text_w);
        let dim = Style::default().fg(DIM);
        let lines = if tall {
            vec![
                Line::from(vec![gutter, Span::styled(title, title_style)]),
                Line::from(vec![
                    Span::styled(
                        format!("{lead:<width$}", width = usize::from(gutter_w)),
                        Style::default().fg(ACCENT),
                    ),
                    Span::styled(truncate_width(row.detail, text_w), dim),
                ]),
            ]
        } else {
            let room = text_w.saturating_sub(title.width());
            let mut spans = vec![gutter, Span::styled(title, title_style)];
            if !row.detail.is_empty() && room > 2 {
                spans.push(Span::styled(
                    format!("  {}", truncate_width(row.detail, room - 2)),
                    dim,
                ));
            }
            vec![Line::from(spans)]
        };
        let row_style = if k == selected {
            Style::default().add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };
        frame.render_widget(Paragraph::new(lines).style(row_style), rect);
        hits.add(
            Rect {
                width: gutter_w,
                ..rect
            },
            Action::Activate { list, row: k },
        );
        hits.add(
            Rect {
                x: rect.x + gutter_w,
                width: rect.width - gutter_w,
                ..rect
            },
            Action::Select { list, row: k },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::buffer::Buffer;
    use ratatui::style::Color;
    use ratatui::{Terminal, backend::TestBackend};

    fn draw(w: u16, h: u16, rows: &[ListRow<'_>], selected: usize) -> (Hits, Buffer) {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        let mut hits = Hits::default();
        terminal
            .draw(|f| render_list_rows(f, rows, ListId::Devices, selected, &mut hits, f.area()))
            .unwrap();
        (hits, terminal.backend().buffer().clone())
    }

    fn row_text(buf: &Buffer, y: u16) -> String {
        (0..buf.area.width)
            .map(|x| buf[(x, y)].symbol().to_string())
            .collect()
    }

    fn named(names: &[&'static str]) -> Vec<ListRow<'static>> {
        names
            .iter()
            .map(|n| ListRow {
                title: n,
                detail: "detail",
                active: false,
            })
            .collect()
    }

    const TEN: [&str; 10] = ["r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9"];

    #[test]
    fn rows_register_select_and_activate_with_their_index() {
        let rows = named(&["a", "b", "c"]);
        let (hits, buf) = draw(30, 10, &rows, 0);
        for row in 0..3usize {
            let y = row as u16 * 2;
            for dy in 0..2 {
                assert_eq!(
                    hits.at(0, y + dy),
                    Some(&Action::Activate {
                        list: ListId::Devices,
                        row
                    }),
                    "gutter of row {row}"
                );
                assert_eq!(
                    hits.at(10, y + dy),
                    Some(&Action::Select {
                        list: ListId::Devices,
                        row
                    }),
                    "body of row {row}"
                );
            }
        }
        assert_eq!(hits.at(10, 6), None, "below the last row");
        assert!(row_text(&buf, 1).contains("detail"), "detail under title");
    }

    #[test]
    fn the_cursor_is_a_gutter_bar_and_bold_without_a_fill() {
        let rows = named(&["a", "b"]);
        let (_, buf) = draw(20, 6, &rows, 1);
        assert_eq!(buf[(0, 2)].symbol(), CURSOR_BAR);
        assert_eq!(buf[(0, 0)].symbol(), " ");
        let cell = &buf[(5, 2)];
        assert!(cell.modifier.contains(Modifier::BOLD));
        assert_eq!(cell.bg, Color::Reset, "no colour fill");
        // Never inverted, and out of range: no bar at all.
        let (_, buf) = draw(20, 6, &rows, usize::MAX);
        for y in 0..6 {
            assert_ne!(buf[(0, y)].symbol(), CURSOR_BAR);
            assert!(!buf[(5, y)].modifier.contains(Modifier::REVERSED));
        }
    }

    #[test]
    fn the_active_row_is_marked() {
        let rows = [
            ListRow {
                title: "Kitchen",
                detail: "",
                active: false,
            },
            ListRow {
                title: "Laptop",
                detail: "",
                active: true,
            },
        ];
        let (_, buf) = draw(20, 6, &rows, 0);
        assert_eq!(buf[(1, 0)].symbol(), " ");
        assert_eq!(buf[(1, 1)].symbol(), ACTIVE_MARKER);
    }

    #[test]
    fn the_selected_row_stays_visible() {
        let rows = named(&TEN);
        // 6 cell rows of 2-cell rows: 3 visible.
        for sel in 0..10usize {
            let (hits, buf) = draw(20, 6, &rows, sel);
            let shown = (0..3u16).any(|i| {
                hits.at(5, i * 2)
                    == Some(&Action::Select {
                        list: ListId::Devices,
                        row: sel,
                    })
            });
            assert!(shown, "row {sel} on screen");
            assert!((0..6).any(|y| row_text(&buf, y).contains(&format!("r{sel}"))));
        }
        assert_eq!(page_offset(9, 10, 3), 7, "last page is full");
        assert_eq!(page_offset(4, 10, 3), 3);
        assert_eq!(
            page_offset(5, 10, 3),
            3,
            "moving up in a page does not scroll"
        );
    }

    #[test]
    fn short_areas_put_the_detail_beside_the_title() {
        let rows = named(&["a", "b", "c"]);
        let (hits, buf) = draw(30, 3, &rows, 0);
        assert!(
            row_text(&buf, 0).contains("a  detail"),
            "{}",
            row_text(&buf, 0)
        );
        assert_eq!(
            hits.at(10, 2),
            Some(&Action::Select {
                list: ListId::Devices,
                row: 2
            })
        );
    }

    #[test]
    fn cjk_titles_truncate_by_display_width() {
        let title = "\u{65e5}\u{672c}\u{8a9e}\u{306e}\u{30bf}\u{30a4}\u{30c8}\u{30eb}";
        let rows = [ListRow {
            title,
            detail: "\u{30c7}\u{30d0}\u{30a4}\u{30b9}\u{306e}\u{8a73}\u{7d30}",
            active: true,
        }];
        // An 11-cell area inside a wider buffer: nothing may spill past it.
        let mut terminal = Terminal::new(TestBackend::new(20, 4)).unwrap();
        let mut hits = Hits::default();
        let area = Rect::new(0, 0, 11, 4);
        terminal
            .draw(|f| render_list_rows(f, &rows, ListId::Devices, 0, &mut hits, area))
            .unwrap();
        let buf = terminal.backend().buffer();
        for y in 0..2 {
            assert!(
                row_text(buf, y).contains('\u{2026}'),
                "{}",
                row_text(buf, y)
            );
            for x in 11..20 {
                assert_eq!(buf[(x, y)].symbol(), " ", "spilled at ({x},{y})");
            }
        }
    }

    #[test]
    fn tiny_and_zero_areas_never_panic() {
        let rows = named(&TEN);
        for (w, h) in [(1, 1), (2, 1), (3, 2), (1, 5), (40, 10)] {
            draw(w, h, &rows, 9);
        }
        let mut terminal = Terminal::new(TestBackend::new(10, 4)).unwrap();
        let mut hits = Hits::default();
        terminal
            .draw(|f| {
                for area in [Rect::new(0, 0, 0, 4), Rect::new(0, 0, 10, 0)] {
                    render_list_rows(f, &rows, ListId::Library, 3, &mut hits, area);
                }
                render_list_rows(f, &[], ListId::Library, 0, &mut hits, f.area());
            })
            .unwrap();
        for y in 0..4 {
            for x in 0..10 {
                assert_eq!(hits.at(x, y), None);
            }
        }
    }
}
