//! Template T: the full-width table the list screens share (Liked Songs,
//! Saved Albums, Followed Artists, Your Playlists, Queue).
//!
//! Layout, top to bottom: a bold title row, a dim header row, then the rows.
//! Each row starts with a two-cell gutter holding the playing (`▶`) or pinned
//! (`*`) marker. The gutter registers `Activate` and the rest of the row
//! `Select`, but both mean the same to the mouse (`input::mouse::row_op`): a
//! click selects the row, a double click activates it (as Enter does). A
//! single click never plays or skips. The cursor is reverse video, never a
//! colour fill: the terminal background shows through everywhere else.

use super::hit::{Action, Hits, ListId};
use super::theme::{ACCENT, DIM, truncate_width};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{ListState, Paragraph};
use unicode_width::UnicodeWidthStr;

/// One table column. `sortable` columns' header cells register `SortBy`.
pub struct Column {
    pub title: &'static str,
    pub width: ColWidth,
    pub sortable: bool,
}

/// `Fixed(n)` is `n` cells; `Fill(w)` shares what is left by weight `w`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColWidth {
    Fixed(u16),
    Fill(u16),
}

/// What one table shows. `rows[i][c]` is column `c` of display row `i`; a
/// cell may hold a second line after a `\n` (drawn dim), which makes every row
/// of the table two cells tall. `selected`, `playing` and `pinned` are display
/// row indices.
pub struct TableView<'a> {
    pub title: &'a str,
    pub list: ListId,
    pub columns: &'a [Column],
    pub rows: &'a [Vec<String>],
    pub selected: usize,
    pub playing: Option<usize>,
    pub pinned: &'a [usize],
}

/// Cells before the first column: the marker and a space.
const GUTTER: u16 = 2;
/// Cells between two columns.
const COL_GAP: u16 = 1;
/// A `Fill` column narrower than this sheds the right-most `Fixed` column
/// (then, with several `Fill` columns, the right-most of those) instead.
const MIN_FILL: u16 = 12;
/// Title and header rows above the body.
pub(super) const TABLE_CHROME: u16 = 2;

/// The body under the title and header rows, where an empty-state message
/// goes when a screen has no rows to show.
pub(super) fn table_body(area: Rect) -> Rect {
    let chrome = TABLE_CHROME.min(area.height);
    Rect {
        y: area.y + chrome,
        height: area.height - chrome,
        ..area
    }
}

/// `(column index, x offset from the first column, width)` for each column
/// kept at `width` total cells (gutter included).
fn layout_columns(columns: &[Column], width: u16) -> Vec<(usize, u16, u16)> {
    let avail = width.saturating_sub(GUTTER);
    if avail == 0 {
        return Vec::new();
    }
    let mut keep: Vec<usize> = (0..columns.len()).collect();
    let fill_space = |keep: &[usize]| -> i32 {
        let fixed: i32 = keep
            .iter()
            .map(|&i| match columns[i].width {
                ColWidth::Fixed(n) => i32::from(n),
                ColWidth::Fill(_) => 0,
            })
            .sum();
        let gaps = i32::from(COL_GAP) * (keep.len() as i32 - 1).max(0);
        i32::from(avail) - fixed - gaps
    };
    let is_fill = |i: usize| matches!(columns[i].width, ColWidth::Fill(_));
    loop {
        let fills = keep.iter().filter(|&&i| is_fill(i)).count() as i32;
        if fill_space(&keep) >= i32::from(MIN_FILL) * fills {
            break;
        }
        if let Some(pos) = keep.iter().rposition(|&i| !is_fill(i)) {
            keep.remove(pos);
        } else if fills > 1 {
            let pos = keep.iter().rposition(|&i| is_fill(i)).unwrap_or(0);
            keep.remove(pos);
        } else {
            break;
        }
    }
    let space = fill_space(&keep).max(0) as u32;
    let total_weight: u32 = keep
        .iter()
        .map(|&i| match columns[i].width {
            ColWidth::Fill(w) => u32::from(w.max(1)),
            ColWidth::Fixed(_) => 0,
        })
        .sum();
    let last_fill = keep.iter().rposition(|&i| is_fill(i));
    let mut given = 0u32;
    let mut out = Vec::with_capacity(keep.len());
    let mut x = 0u16;
    for (k, &i) in keep.iter().enumerate() {
        let w = match columns[i].width {
            ColWidth::Fixed(n) => n,
            ColWidth::Fill(weight) => {
                let share = if Some(k) == last_fill {
                    space - given
                } else {
                    space * u32::from(weight.max(1)) / total_weight.max(1)
                };
                given += share;
                share as u16
            }
        };
        let w = w.min(avail.saturating_sub(x));
        if w == 0 {
            break;
        }
        out.push((i, x, w));
        x = x.saturating_add(w).saturating_add(COL_GAP);
        if x >= avail {
            break;
        }
    }
    out
}

/// `text` cut to `width` display cells and padded to exactly that width.
fn fit(text: &str, width: u16) -> String {
    let mut s = truncate_width(text, usize::from(width));
    let pad = usize::from(width).saturating_sub(s.width());
    s.extend(std::iter::repeat_n(' ', pad));
    s
}

/// Keeps `selected` in view, moving the persisted offset only when it would
/// leave the viewport (as `List` does), and never past the last full page.
fn scroll_offset(state: &mut ListState, selected: usize, len: usize, visible: usize) -> usize {
    let mut offset = state.offset();
    if selected < offset {
        offset = selected;
    } else if visible > 0 && selected >= offset + visible {
        offset = selected + 1 - visible;
    }
    offset = offset.min(len.saturating_sub(visible));
    state.select(Some(selected));
    *state.offset_mut() = offset;
    offset
}

pub(super) fn render_table(
    frame: &mut Frame,
    view: TableView<'_>,
    state: &mut ListState,
    hits: &mut Hits,
    area: Rect,
) {
    if area.is_empty() {
        return;
    }
    let row_at = |dy: u16| Rect {
        y: area.y + dy,
        height: 1,
        ..area
    };
    frame.render_widget(
        Paragraph::new(truncate_width(view.title, usize::from(area.width)))
            .style(Style::default().add_modifier(Modifier::BOLD)),
        row_at(0),
    );
    if area.height < TABLE_CHROME {
        return;
    }
    let cols = layout_columns(view.columns, area.width);
    let col_x = |x: u16| area.x + GUTTER + x;

    // Header.
    let header = row_at(1);
    let mut spans = vec![Span::raw(" ".repeat(usize::from(GUTTER.min(area.width))))];
    for (k, &(i, _, w)) in cols.iter().enumerate() {
        if k > 0 {
            spans.push(Span::raw(" ".repeat(usize::from(COL_GAP))));
        }
        spans.push(Span::raw(fit(view.columns[i].title, w)));
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().fg(DIM)),
        header,
    );
    for &(i, x, w) in &cols {
        if view.columns[i].sortable {
            hits.add(
                Rect {
                    x: col_x(x),
                    width: w,
                    ..header
                },
                Action::SortBy(i),
            );
        }
    }

    // Body.
    let body = table_body(area);
    let row_h = view
        .rows
        .iter()
        .flat_map(|r| r.iter())
        .map(|c| c.lines().count().clamp(1, 2) as u16)
        .max()
        .unwrap_or(1);
    let visible = usize::from(body.height / row_h);
    if view.rows.is_empty() || visible == 0 {
        return;
    }
    let selected = view.selected.min(view.rows.len() - 1);
    let offset = scroll_offset(state, selected, view.rows.len(), visible);
    for (k, row) in view.rows.iter().enumerate().skip(offset).take(visible) {
        let rect = Rect {
            y: body.y + (k - offset) as u16 * row_h,
            height: row_h,
            ..body
        };
        let playing = view.playing == Some(k);
        let marker = if playing {
            "\u{25b6}"
        } else if view.pinned.contains(&k) {
            "*"
        } else {
            " "
        };
        let lead = if k == selected { "\u{258c}" } else { " " };
        let text_style = if playing {
            Style::default().fg(ACCENT)
        } else {
            Style::default()
        };
        let lines: Vec<Line> = (0..row_h)
            .map(|l| {
                let gutter = if l == 0 {
                    format!("{lead}{marker}")
                } else {
                    format!("{lead} ")
                };
                let mut spans = vec![Span::styled(
                    fit(&gutter, GUTTER),
                    Style::default().fg(ACCENT),
                )];
                for (n, &(i, _, w)) in cols.iter().enumerate() {
                    if n > 0 {
                        spans.push(Span::raw(" ".repeat(usize::from(COL_GAP))));
                    }
                    let cell = row.get(i).map(String::as_str).unwrap_or("");
                    let text = cell.lines().nth(usize::from(l)).unwrap_or("");
                    let style = if l == 0 {
                        text_style
                    } else {
                        Style::default().fg(DIM)
                    };
                    spans.push(Span::styled(fit(text, w), style));
                }
                Line::from(spans)
            })
            .collect();
        let row_style = if k == selected {
            Style::default().add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };
        frame.render_widget(Paragraph::new(lines).style(row_style), rect);

        let list = view.list;
        let gutter_w = GUTTER.min(rect.width);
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
    use ratatui::{Terminal, backend::TestBackend};

    const COLS: [Column; 3] = [
        Column {
            title: "#",
            width: ColWidth::Fixed(4),
            sortable: false,
        },
        Column {
            title: "Title",
            width: ColWidth::Fill(3),
            sortable: true,
        },
        Column {
            title: "Time",
            width: ColWidth::Fixed(5),
            sortable: false,
        },
    ];

    fn rows(n: usize) -> Vec<Vec<String>> {
        (0..n)
            .map(|i| vec![(i + 1).to_string(), format!("song {i}"), "3:00".into()])
            .collect()
    }

    /// Renders a table filling a `w`x`h` terminal; returns hits and the buffer.
    fn draw(
        w: u16,
        h: u16,
        columns: &[Column],
        rows: &[Vec<String>],
        selected: usize,
    ) -> (Hits, ratatui::buffer::Buffer) {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        let mut hits = Hits::default();
        let mut state = ListState::default();
        terminal
            .draw(|f| {
                let view = TableView {
                    title: "Liked Songs",
                    list: ListId::Liked,
                    columns,
                    rows,
                    selected,
                    playing: Some(1),
                    pinned: &[2],
                };
                render_table(f, view, &mut state, &mut hits, f.area());
            })
            .unwrap();
        let buf = terminal.backend().buffer().clone();
        (hits, buf)
    }

    fn row_text(buf: &ratatui::buffer::Buffer, y: u16) -> String {
        (0..buf.area.width)
            .map(|x| buf[(x, y)].symbol().to_string())
            .collect()
    }

    #[test]
    fn rows_register_select_and_activate_actions_with_their_index() {
        let (hits, _) = draw(60, 10, &COLS, &rows(3), 0);
        // Rows start under the title and header rows.
        for row in 0..3 {
            let y = TABLE_CHROME + row as u16;
            assert_eq!(
                hits.at(0, y),
                Some(&Action::Activate {
                    list: ListId::Liked,
                    row
                }),
                "gutter of row {row}"
            );
            assert_eq!(
                hits.at(20, y),
                Some(&Action::Select {
                    list: ListId::Liked,
                    row
                }),
                "body of row {row}"
            );
        }
        // Below the last row nothing is registered.
        assert_eq!(hits.at(20, TABLE_CHROME + 3), None);
    }

    #[test]
    fn rows_follow_the_scroll_offset() {
        // 10 rows, 3 visible: selecting row 9 scrolls so it is the last visible.
        let (hits, buf) = draw(60, TABLE_CHROME + 3, &COLS, &rows(10), 9);
        assert_eq!(
            hits.at(20, TABLE_CHROME + 2),
            Some(&Action::Select {
                list: ListId::Liked,
                row: 9
            })
        );
        assert!(row_text(&buf, TABLE_CHROME + 2).contains("song 9"));
        let cell = &buf[(20, TABLE_CHROME + 2)];
        assert_eq!(
            buf[(0, TABLE_CHROME + 2)].symbol(),
            "\u{258c}",
            "cursor bar"
        );
        assert!(cell.modifier.contains(Modifier::BOLD), "cursor row");
        assert!(!cell.modifier.contains(Modifier::REVERSED));
        assert_eq!(cell.bg, ratatui::style::Color::Reset, "no colour fill");
    }

    #[test]
    fn markers_show_playing_and_pinned_rows() {
        let (_, buf) = draw(60, 10, &COLS, &rows(3), 0);
        assert_eq!(buf[(1, TABLE_CHROME + 1)].symbol(), "\u{25b6}");
        assert_eq!(buf[(1, TABLE_CHROME + 2)].symbol(), "*");
        assert_eq!(buf[(1, TABLE_CHROME)].symbol(), " ");
        // The cursor row (0) has the bar beside its marker.
        assert_eq!(buf[(0, TABLE_CHROME)].symbol(), "\u{258c}");
    }

    #[test]
    fn header_cells_register_sortby() {
        let (hits, buf) = draw(60, 10, &COLS, &rows(3), 0);
        let header = row_text(&buf, 1);
        assert!(header.contains("Title"), "{header}");
        let title_x = header.find("Title").unwrap() as u16;
        assert_eq!(hits.at(title_x, 1), Some(&Action::SortBy(1)));
        // `#` and `Time` are not sortable.
        assert_eq!(hits.at(GUTTER, 1), None);
        assert_eq!(hits.at(58, 1), None);
    }

    #[test]
    fn empty_rows_register_no_row_actions() {
        let (hits, _) = draw(60, 10, &COLS, &[], 0);
        for y in TABLE_CHROME..10 {
            for x in 0..60 {
                assert!(
                    !matches!(
                        hits.at(x, y),
                        Some(Action::Select { .. } | Action::Activate { .. })
                    ),
                    "({x},{y})"
                );
            }
        }
    }

    #[test]
    fn cjk_title_truncates_by_display_width() {
        let cols = [
            Column {
                title: "Title",
                width: ColWidth::Fill(1),
                sortable: false,
            },
            Column {
                title: "Time",
                width: ColWidth::Fixed(4),
                sortable: false,
            },
        ];
        // Gutter 2 + fill 12 + gap 1 + 4.
        let w = GUTTER + MIN_FILL + COL_GAP + 4;
        let title =
            "\u{65e5}\u{672c}\u{8a9e}\u{306e}\u{30bf}\u{30a4}\u{30c8}\u{30eb}\u{3067}\u{3059}";
        let rows = vec![vec![title.to_string(), "3:45".to_string()]];
        let (_, buf) = draw(w, 5, &cols, &rows, 0);
        let line = row_text(&buf, TABLE_CHROME);
        assert!(line.contains('\u{2026}'), "{line}");
        // The time column starts exactly where layout puts it: nothing overran.
        let time_x = GUTTER + MIN_FILL + COL_GAP;
        let time: String = (time_x..w)
            .map(|x| buf[(x, TABLE_CHROME)].symbol().to_string())
            .collect();
        assert_eq!(time, "3:45");
    }

    #[test]
    fn zero_width_area_renders_nothing() {
        let mut terminal = Terminal::new(TestBackend::new(20, 5)).unwrap();
        let mut hits = Hits::default();
        let mut state = ListState::default();
        let data = rows(3);
        terminal
            .draw(|f| {
                for area in [Rect::new(0, 0, 0, 5), Rect::new(0, 0, 20, 0)] {
                    let view = TableView {
                        title: "t",
                        list: ListId::Liked,
                        columns: &COLS,
                        rows: &data,
                        selected: 0,
                        playing: None,
                        pinned: &[],
                    };
                    render_table(f, view, &mut state, &mut hits, area);
                }
            })
            .unwrap();
        for y in 0..5 {
            for x in 0..20 {
                assert_eq!(hits.at(x, y), None);
            }
        }
        assert!(row_text(terminal.backend().buffer(), 0).trim().is_empty());
    }

    #[test]
    fn tiny_sizes_never_panic() {
        for (w, h) in [(1, 1), (2, 2), (3, 3), (10, 4), (40, 10)] {
            draw(w, h, &COLS, &rows(30), 29);
        }
    }

    #[test]
    fn narrow_tables_drop_the_rightmost_fixed_column_first() {
        // 2 + 4 + 1 + 12 + 1 + 5 = 25 fits all three; 24 does not.
        let all: Vec<usize> = layout_columns(&COLS, 25).iter().map(|c| c.0).collect();
        assert_eq!(all, vec![0, 1, 2]);
        let narrow: Vec<usize> = layout_columns(&COLS, 24).iter().map(|c| c.0).collect();
        assert_eq!(narrow, vec![0, 1]);
        assert_eq!(layout_columns(&COLS, 2), Vec::new());
    }

    #[test]
    fn two_row_cells_make_two_row_rows() {
        let cols = [Column {
            title: "Artist",
            width: ColWidth::Fill(1),
            sortable: true,
        }];
        let rows = vec![vec!["A\nArtist".to_string()], vec!["B\nArtist".to_string()]];
        let (hits, buf) = draw(30, 10, &cols, &rows, 0);
        let sel = |row| {
            Some(Action::Select {
                list: ListId::Liked,
                row,
            })
        };
        assert_eq!(hits.at(10, TABLE_CHROME).cloned(), sel(0));
        assert_eq!(hits.at(10, TABLE_CHROME + 1).cloned(), sel(0));
        assert_eq!(hits.at(10, TABLE_CHROME + 2).cloned(), sel(1));
        assert!(row_text(&buf, TABLE_CHROME + 1).contains("Artist"));
        assert!(row_text(&buf, TABLE_CHROME + 2).contains('B'));
    }
}
