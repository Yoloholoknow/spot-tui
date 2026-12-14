//! The icon rail (left edge) and the playlists drawer that opens beside it.

use super::hit::{Hits, ScrollArea};
use super::*;

/// Width of the playlists drawer, clamped to the main area it covers.
pub(super) const DRAWER_WIDTH: u16 = 30;

/// Glyph and short label per rail destination. Plain Unicode, not Nerd Font
/// icons, and every glyph has a label under it, so a font missing a glyph still
/// leaves the entry readable.
fn rail_icon(screen: Screen) -> (&'static str, &'static str) {
    match screen {
        Screen::NowPlaying => ("\u{266a}", "Now"),
        Screen::Search => ("\u{2315}", "Find"),
        Screen::Library => ("\u{25a4}", "Lib"),
        Screen::LikedSongs => ("\u{2665}", "Liked"),
        Screen::Queue => ("\u{2261}", "Queue"),
        Screen::Devices => ("\u{25ce}", "Dev"),
        _ => ("\u{00b7}", ""),
    }
}

const DRAWER_ICON: (&str, &str) = ("\u{2630}", "Lists");

/// One rail entry: its glyph rows centred in `rect`, and the click target.
fn rail_item(
    frame: &mut Frame,
    hits: &mut Hits,
    rect: Rect,
    hit_rect: Rect,
    (glyph, label): (&str, &str),
    style: Style,
    action: Action,
) {
    let w = rect.width as usize;
    let line = |s: &str| {
        Paragraph::new(truncate_width(s, w))
            .alignment(Alignment::Center)
            .style(style)
    };
    if rect.height >= 2 {
        frame.render_widget(line(glyph), Rect { height: 1, ..rect });
        frame.render_widget(
            line(label),
            Rect {
                y: rect.y.saturating_add(1),
                height: 1,
                ..rect
            },
        );
    } else if rect.height == 1 {
        frame.render_widget(line(glyph), rect);
    }
    hits.add(hit_rect, action);
}

/// The icon rail: a drawer button, then one entry per `SIDEBAR_ENTRIES` row.
/// Those are `sidebar_rows` 0..6, so the keyboard cursor (`sidebar_sel`) sits
/// here while it is on a menu row.
pub(super) fn render_rail(frame: &mut Frame, app: &AppState, hits: &mut Hits, area: Rect) {
    if area.is_empty() {
        return;
    }
    let focused = app.nav.focus == Focus::Sidebar;
    let block = Block::default()
        .borders(Borders::RIGHT)
        .border_style(focus_border_style(focused));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    // One row down, so the first entry lines up with the main area's content
    // (which starts under its top rule) instead of with the rule.
    let inner = Rect {
        y: inner.y.saturating_add(1),
        height: inner.height.saturating_sub(1),
        ..inner
    };
    if inner.is_empty() {
        return;
    }

    let count = SIDEBAR_ENTRIES.len() as u16 + 1;
    // Glyph, label and a gap when there is room; glyph and label; glyph only.
    let step: u16 = if inner.height >= count * 3 {
        3
    } else if inner.height >= count * 2 {
        2
    } else {
        1
    };
    let item_h = step.min(2);
    let slot = |i: u16| -> Option<(Rect, Rect)> {
        let y = inner.y.saturating_add(i.saturating_mul(step));
        if y.saturating_add(item_h) > inner.bottom() {
            return None;
        }
        let r = Rect::new(inner.x, y, inner.width, item_h);
        // The click target spans the border column too.
        Some((r, Rect::new(area.x, y, area.width, item_h)))
    };

    if let Some((r, hit)) = slot(0) {
        let style = if app.drawer_open {
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };
        rail_item(frame, hits, r, hit, DRAWER_ICON, style, Action::OpenDrawer);
    }
    for (i, (_, screen)) in SIDEBAR_ENTRIES.iter().enumerate() {
        let Some((r, hit)) = slot(i as u16 + 1) else {
            break;
        };
        let mut style = Style::default();
        if app.nav.top() == screen {
            style = style.fg(ACCENT).add_modifier(Modifier::BOLD);
        }
        if focused && app.sidebar_sel == i {
            style = style.add_modifier(Modifier::REVERSED);
        }
        rail_item(
            frame,
            hits,
            r,
            hit,
            rail_icon(*screen),
            style,
            Action::Goto(*screen),
        );
    }
}

/// Where the drawer sits: the left edge of the main area, full height.
pub(super) fn drawer_rect(main: Rect) -> Rect {
    Rect {
        width: DRAWER_WIDTH.min(main.width),
        ..main
    }
}

/// The playlists drawer: the `SidebarRow::Playlist` rows of `sidebar_rows`,
/// drawn over the left of the main area.
pub(super) fn render_drawer(frame: &mut Frame, app: &AppState, hits: &mut Hits, area: Rect) {
    if area.is_empty() {
        return;
    }
    // Clear resets the cells to the terminal default (transparent), it does
    // not fill: the main screen underneath must not show through.
    frame.render_widget(Clear, area);
    // Swallow clicks on the drawer's empty space so they do not reach whatever
    // the main screen registered underneath; the wheel there moves the cursor.
    hits.add(area, Action::Scroll(ScrollArea::Drawer));

    let focused = app.nav.focus == Focus::Sidebar;
    let block = Block::default()
        .borders(Borders::RIGHT)
        .border_style(focus_border_style(focused));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.is_empty() {
        return;
    }
    let w = inner.width as usize;

    frame.render_widget(
        Paragraph::new(truncate_width("PLAYLISTS", w)).style(Style::default().fg(DIM)),
        Rect { height: 1, ..inner },
    );
    let list = Rect {
        y: inner.y.saturating_add(1),
        height: inner.height.saturating_sub(1),
        ..inner
    };
    if list.is_empty() {
        return;
    }

    let note = match &app.library.playlists {
        Fetch::Ready(items) if items.is_empty() => Some("No playlists"),
        Fetch::Ready(_) => None,
        Fetch::Failed(_) => Some("Couldn't load playlists"),
        Fetch::NotStarted | Fetch::Loading => Some("Loading\u{2026}"),
    };
    if let Some(note) = note {
        frame.render_widget(
            Paragraph::new(truncate_width(note, w)).style(Style::default().fg(DIM)),
            Rect { height: 1, ..list },
        );
        return;
    }

    let menu = SIDEBAR_ENTRIES.len();
    let rows = sidebar_rows(app);
    let playlists: Vec<(usize, &crate::api::library::PlaylistSummary)> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, row)| match row {
            SidebarRow::Playlist(p) => Some((i, *p)),
            SidebarRow::Menu(..) => None,
        })
        .collect();

    // Keep the keyboard cursor in view; stateless, so it scrolls only once
    // the cursor passes the bottom edge.
    let cursor = (focused && app.sidebar_sel >= menu).then(|| app.sidebar_sel - menu);
    let visible = list.height as usize;
    let offset = cursor.map_or(0, |c| (c + 1).saturating_sub(visible));

    let open_uri = (*app.nav.top() == Screen::PlaylistDetail)
        .then(|| {
            app.playlist_detail
                .as_ref()
                .map(|pd| pd.playlist.uri.as_str())
        })
        .flatten();

    for (row, (i, p)) in playlists.iter().skip(offset).take(visible).enumerate() {
        let y = list.y.saturating_add(row as u16);
        let marker = if app.pinned_playlists.contains(&p.uri) {
            "* "
        } else {
            "  "
        };
        let mut style = Style::default();
        if open_uri == Some(p.uri.as_str()) {
            style = style.fg(ACCENT).add_modifier(Modifier::BOLD);
        }
        if focused && app.sidebar_sel == *i {
            style = style.add_modifier(Modifier::REVERSED);
        }
        frame.render_widget(
            Paragraph::new(truncate_width(&format!("{marker}{}", p.name), w)).style(style),
            Rect::new(list.x, y, list.width, 1),
        );
        hits.add(
            Rect::new(area.x, y, area.width, 1),
            Action::OpenPlaylist(p.uri.clone()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};
    use std::collections::HashSet;

    fn app() -> AppState {
        AppState::new(false, HashSet::new(), HashSet::new(), 0)
    }

    fn draw(
        w: u16,
        h: u16,
        app: &AppState,
        f: impl Fn(&mut Frame, &AppState, &mut Hits, Rect),
    ) -> Hits {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        let mut hits = Hits::default();
        terminal
            .draw(|frame| {
                let area = frame.area();
                f(frame, app, &mut hits, area)
            })
            .unwrap();
        hits
    }

    fn actions_in(hits: &Hits, area: Rect) -> Vec<Action> {
        let mut out: Vec<Action> = Vec::new();
        for y in area.top()..area.bottom() {
            for x in area.left()..area.right() {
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
    fn rail_registers_six_goto_regions_and_a_drawer_button() {
        let app = app();
        let hits = draw(6, 21, &app, render_rail);
        let found = actions_in(&hits, Rect::new(0, 0, 6, 21));
        let gotos: Vec<Screen> = found
            .iter()
            .filter_map(|a| match a {
                Action::Goto(s) => Some(*s),
                _ => None,
            })
            .collect();
        let want: Vec<Screen> = SIDEBAR_ENTRIES.iter().map(|(_, s)| *s).collect();
        assert_eq!(gotos.len(), 6);
        for s in want {
            assert!(gotos.contains(&s), "missing Goto({s:?})");
        }
        assert!(found.contains(&Action::OpenDrawer));
    }

    #[test]
    fn rail_and_drawer_survive_tiny_areas() {
        let mut app = app();
        app.drawer_open = true;
        for (w, h) in [(0, 0), (1, 1), (6, 2), (6, 5), (3, 40)] {
            draw(w, h, &app, render_rail);
            draw(w, h, &app, render_drawer);
        }
    }

    #[test]
    fn drawer_registers_each_playlist_as_open_playlist() {
        let mut app = app();
        app.library.playlists = Fetch::Ready(vec![
            crate::api::library::PlaylistSummary {
                uri: "spotify:playlist:a".into(),
                name: "Alpha".into(),
                track_count: 1,
            },
            crate::api::library::PlaylistSummary {
                uri: "spotify:playlist:b".into(),
                name: "\u{65e5}\u{672c}\u{8a9e}\u{306e}\u{30d7}\u{30ec}\u{30a4}\u{30ea}\u{30b9}\u{30c8}\u{3067}\u{3059}".into(),
                track_count: 2,
            },
        ]);
        let hits = draw(20, 10, &app, render_drawer);
        let found = actions_in(&hits, Rect::new(0, 0, 20, 10));
        assert!(found.contains(&Action::OpenPlaylist("spotify:playlist:a".into())));
        assert!(found.contains(&Action::OpenPlaylist("spotify:playlist:b".into())));
    }
}
