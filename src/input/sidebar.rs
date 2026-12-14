//! Keys while the rail/drawer has focus (`Focus::Sidebar`). The cursor walks
//! `sidebar_rows`: its menu rows are the rail's entries, its playlist rows the
//! drawer's, so moving onto a playlist opens the drawer.

use super::{KeyCtx, common, go_to_screen, is_plain, is_shift_char};
use crate::pins;
use crate::state::{AppState, Focus, SIDEBAR_ENTRIES, Screen, SidebarRow, sidebar_rows};
use crossterm::event::{KeyCode, KeyEvent};

pub fn handle(ctx: &mut KeyCtx<'_>, key: KeyEvent) -> bool {
    match key.code {
        // `?` and `l` hand focus to the main pane like every other
        // sidebar activation; without that, Esc would do nothing in Help.
        KeyCode::Char('?') => {
            ctx.app.nav.push(Screen::Help);
            ctx.app.nav.focus = Focus::Main;
        }
        KeyCode::Char('l') => {
            ctx.app.nav.goto(Screen::Library);
            ctx.app.nav.focus = Focus::Main;
        }
        KeyCode::Char('/') => go_to_screen(ctx, Screen::Search),
        // Same shortcut as the Now Playing pane, which focus often isn't on.
        KeyCode::Char(_) if is_plain(key, 'q') && *ctx.app.nav.top() == Screen::NowPlaying => {
            go_to_screen(ctx, Screen::Queue)
        }
        KeyCode::Char(c) if is_shift_char(KeyCode::Char(c), key.modifiers, 'P', 'p') => {
            pin_selected_playlist(ctx)
        }
        KeyCode::Up => step(ctx.app, false),
        KeyCode::Down => step(ctx.app, true),
        // Esc or Left inside the open drawer closes it, back to the rail.
        KeyCode::Esc | KeyCode::Left if ctx.app.drawer_open => common::toggle_drawer(ctx.app),
        // Right drills into the selected row, like yazi/ranger.
        KeyCode::Enter | KeyCode::Right => activate_selected(ctx),
        _ => return false,
    }
    true
}

/// Up/Down on the rail and drawer: one row of `sidebar_rows`, clamped; moving
/// onto a playlist opens the drawer.
pub fn step(app: &mut AppState, down: bool) {
    if down {
        let rows = sidebar_rows(app).len();
        app.sidebar_sel = (app.sidebar_sel + 1).min(rows.saturating_sub(1));
        if app.sidebar_sel >= SIDEBAR_ENTRIES.len() {
            app.drawer_open = true;
        }
    } else {
        app.sidebar_sel = app.sidebar_sel.saturating_sub(1);
    }
}

/// The wheel over the open drawer: one playlist row per tick, as Up/Down
/// (`step`), but never up off the playlists onto the rail; from the rail it
/// lands on the first playlist. Focus moves to the rail/drawer, so the keys
/// carry on from there and the drawer scrolls to keep the cursor in view.
pub fn wheel_drawer(app: &mut AppState, down: bool) {
    let menu = SIDEBAR_ENTRIES.len();
    if sidebar_rows(app).len() <= menu {
        return;
    }
    app.nav.focus = Focus::Sidebar;
    if app.sidebar_sel < menu {
        app.sidebar_sel = menu;
    } else {
        step(app, down);
        app.sidebar_sel = app.sidebar_sel.max(menu);
    }
}

fn pin_selected_playlist(ctx: &mut KeyCtx<'_>) {
    let uri = match sidebar_rows(ctx.app).get(ctx.app.sidebar_sel) {
        Some(SidebarRow::Playlist(p)) => Some(p.uri.clone()),
        _ => None,
    };
    if let Some(uri) = uri {
        pins::toggle_in_place(&mut ctx.app.pinned_playlists, &uri);
        pins::save("playlists", &ctx.app.pinned_playlists);
    }
}

fn activate_selected(ctx: &mut KeyCtx<'_>) {
    // Resolved to an owned value first: the row borrows `app`, which the
    // action then mutates.
    enum Action {
        Goto(Screen),
        OpenPlaylist(crate::api::library::PlaylistSummary),
    }
    let action = match sidebar_rows(ctx.app).get(ctx.app.sidebar_sel) {
        Some(SidebarRow::Menu(_, screen)) => Some(Action::Goto(*screen)),
        Some(SidebarRow::Playlist(p)) => Some(Action::OpenPlaylist((*p).clone())),
        None => None,
    };
    match action {
        Some(Action::Goto(screen)) => {
            ctx.app.drawer_open = false;
            go_to_screen(ctx, screen);
        }
        Some(Action::OpenPlaylist(playlist)) => open_playlist(ctx, playlist),
        None => {}
    }
}

/// Opens `playlist` from the drawer (key or click): the drawer closes and the
/// main pane takes focus.
pub fn open_playlist(ctx: &mut KeyCtx<'_>, playlist: crate::api::library::PlaylistSummary) {
    ctx.app.drawer_open = false;
    ctx.svc.open_playlist_detail(ctx.app, playlist);
    ctx.app.nav.focus = Focus::Main;
}
