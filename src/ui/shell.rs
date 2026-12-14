//! Shell geometry: icon rail, main area, now-playing panel, bottom bar, hint row.

use ratatui::layout::Rect;

use crate::state::Screen;

pub const RAIL_WIDTH: u16 = 10;
pub const PANEL_WIDTH: u16 = 46;
pub const PANEL_MIN_TERM_WIDTH: u16 = 110;
pub const BOTTOM_HEIGHT: u16 = 2;
pub const HINT_HEIGHT: u16 = 1;

/// Regions of the screen. `main` excludes the rail, panel and bottom rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShellAreas {
    pub rail: Rect,
    pub main: Rect,
    pub panel: Option<Rect>,
    pub bottom: Rect,
    pub hint: Rect,
}

/// Whether the now-playing panel is drawn at all.
pub fn panel_shown(width: u16, panel_visible: bool, screen: Screen) -> bool {
    panel_visible && screen != Screen::Help && width >= PANEL_MIN_TERM_WIDTH
}

pub fn shell_areas(area: Rect, panel_visible: bool, screen: Screen) -> ShellAreas {
    let footer = (BOTTOM_HEIGHT + HINT_HEIGHT).min(area.height);
    let body_h = area.height - footer;
    let hint_h = HINT_HEIGHT.min(footer);
    let bottom_h = footer - hint_h;

    let rail_w = RAIL_WIDTH.min(area.width);
    let show_panel = panel_shown(area.width, panel_visible, screen);
    let panel_w = if show_panel {
        PANEL_WIDTH.min(area.width.saturating_sub(rail_w))
    } else {
        0
    };
    let main_w = area.width.saturating_sub(rail_w).saturating_sub(panel_w);

    let rail = Rect::new(area.x, area.y, rail_w, body_h);
    let main = Rect::new(area.x.saturating_add(rail_w), area.y, main_w, body_h);
    let panel = show_panel.then(|| {
        Rect::new(
            area.x.saturating_add(rail_w).saturating_add(main_w),
            area.y,
            panel_w,
            body_h,
        )
    });
    let bottom = Rect::new(area.x, area.y.saturating_add(body_h), area.width, bottom_h);
    let hint = Rect::new(
        area.x,
        area.y.saturating_add(body_h).saturating_add(bottom_h),
        area.width,
        hint_h,
    );
    ShellAreas {
        rail,
        main,
        panel,
        bottom,
        hint,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn areas(w: u16, h: u16, vis: bool, s: Screen) -> ShellAreas {
        shell_areas(Rect::new(0, 0, w, h), vis, s)
    }

    #[test]
    fn panel_shows_at_110_columns() {
        let a = areas(110, 40, true, Screen::NowPlaying);
        let p = a.panel.expect("panel");
        assert_eq!(p.width, 46);
        assert_eq!(a.rail.width, 10);
        assert_eq!(a.main.width, 110 - 10 - 46);
        assert_eq!(a.bottom.height, 2);
        assert_eq!(a.hint.height, 1);
        assert_eq!(a.main.height, 37);
        assert_eq!(a.hint.y, 39);
    }

    #[test]
    fn panel_hidden_at_109_columns() {
        let a = areas(109, 40, true, Screen::NowPlaying);
        assert!(a.panel.is_none());
        assert_eq!(a.main.width, 109 - 10);
    }

    #[test]
    fn panel_hidden_on_help() {
        assert!(areas(150, 40, true, Screen::Help).panel.is_none());
    }

    #[test]
    fn panel_hidden_when_toggled_off() {
        assert!(areas(150, 40, false, Screen::NowPlaying).panel.is_none());
    }

    #[test]
    fn main_never_underflows_at_1x1() {
        for (w, h) in [(1, 1), (0, 0), (5, 2), (200, 1)] {
            let a = areas(w, h, true, Screen::NowPlaying);
            assert!(a.main.width <= w && a.main.height <= h);
        }
    }
}
