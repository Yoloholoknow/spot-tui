//! Keys shared by (almost) every screen. Reached only when the focused
//! screen's own handler did not consume the key.

use super::{KeyCtx, is_plain, shift};
use crate::api::library::PlaylistSummary;
use crate::player::{SEEK_STEP_MS, mute_toggle, seek_target_ms};
use crate::state::{
    AppState, ConfirmAction, Focus, PendingConfirm, SIDEBAR_ENTRIES, Screen, TextPrompt,
    TextPromptAction, sidebar_rows,
};
use crate::terminal::tmux_toggle_zoom;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::time::Instant;

pub fn handle(ctx: &mut KeyCtx<'_>, key: KeyEvent) {
    if layout_key(ctx.app, key) {
        if ctx.app.drawer_open {
            ctx.svc.ensure_loaded(ctx.app, Screen::YourPlaylists);
        }
        return;
    }
    match key.code {
        KeyCode::Char(_) if shift(key, 'Q') => ctx.quit = true,
        KeyCode::Char('?') if *ctx.app.nav.top() != Screen::Help => ctx.app.nav.push(Screen::Help),
        KeyCode::Char(' ') => {
            let _ = ctx.spirc.play_pause();
        }
        KeyCode::Char('n') => {
            let _ = ctx.spirc.next();
        }
        KeyCode::Char('p') => {
            let _ = ctx.spirc.prev();
        }
        KeyCode::Char('+') => {
            let _ = ctx.spirc.volume_up();
        }
        KeyCode::Char('-') => {
            let _ = ctx.spirc.volume_down();
        }
        KeyCode::Char('m') => toggle_mute(ctx),
        KeyCode::Char('f') => toggle_or_enter_fullscreen(ctx),
        // `goto`, not `push`, so repeated presses never pile up depth.
        KeyCode::Char('l') => ctx.app.nav.goto(Screen::Library),
        KeyCode::Char('c') => new_playlist_prompt(ctx),
        _ => {}
    }
}

/// Shell layout keys: `b` the playlists drawer, `\` the now-playing panel.
/// Pure over `AppState` so it can be tested without a player. Returns whether
/// the key was one of them.
pub fn layout_key(app: &mut AppState, key: KeyEvent) -> bool {
    let ctrl_alt = key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    if is_plain(key, 'b') {
        toggle_drawer(app);
    } else if key.code == KeyCode::Char('\\') && !ctrl_alt {
        app.panel_visible = !app.panel_visible;
    } else {
        return false;
    }
    true
}

/// Opens or closes the playlists drawer. Opening hands the keyboard to it
/// (focus on the rail/drawer, cursor on the first playlist), so arrows move
/// through playlists straight away; closing with the cursor inside it moves
/// the cursor back to the rail entry for the screen on show.
pub fn toggle_drawer(app: &mut AppState) {
    let menu = SIDEBAR_ENTRIES.len();
    app.drawer_open = !app.drawer_open;
    if app.drawer_open {
        app.nav.focus = Focus::Sidebar;
        if app.sidebar_sel < menu && sidebar_rows(app).len() > menu {
            app.sidebar_sel = menu;
        }
    } else if app.sidebar_sel >= menu {
        app.sidebar_sel = rail_index(app);
    }
}

/// The drawer belongs to the rail's focus: once focus is on Main (Tab, a key
/// jump, a click on a rail entry, a quick-jump result...) it closes, so it can
/// never hide Main's cursor or field. Run once after every input event, the
/// single funnel all of those paths pass through.
pub fn settle_drawer(app: &mut AppState) {
    if app.nav.focus == Focus::Main {
        app.drawer_open = false;
    }
}

/// The rail entry for the screen on show, or Now Playing's.
pub fn rail_index(app: &AppState) -> usize {
    SIDEBAR_ENTRIES
        .iter()
        .position(|(_, s)| s == app.nav.top())
        .unwrap_or(0)
}

pub fn new_playlist_prompt(ctx: &mut KeyCtx<'_>) {
    ctx.app.text_prompt = Some(TextPrompt::new(
        "New playlist name",
        "",
        TextPromptAction::CreatePlaylist,
    ));
}

pub fn toggle_mute(ctx: &mut KeyCtx<'_>) {
    let target = mute_toggle(ctx.app.volume, &mut ctx.app.muted_volume);
    let _ = ctx.spirc.set_volume(target);
}

/// Already on Now Playing: toggles fullscreen in place. Anywhere else: jumps
/// straight to the fullscreen view, since flipping the flag would have no
/// visible effect until Now Playing was reached some other way.
pub fn toggle_or_enter_fullscreen(ctx: &mut KeyCtx<'_>) {
    if *ctx.app.nav.top() == Screen::NowPlaying {
        ctx.app.fullscreen = !ctx.app.fullscreen;
    } else {
        ctx.app.fullscreen = true;
        ctx.app.nav.goto(Screen::NowPlaying);
    }
    tmux_toggle_zoom();
}

/// Seeks by `direction` (+1 / -1) steps from the live playback position.
pub fn seek(ctx: &mut KeyCtx<'_>, direction: i64) {
    let target = seek_target_ms(
        ctx.tracker.progress_ms(Instant::now()) as i64,
        direction * SEEK_STEP_MS,
        ctx.app.duration.as_millis() as i64,
    );
    let _ = ctx.spirc.set_position_ms(target);
}

pub fn rename_prompt(ctx: &mut KeyCtx<'_>, playlist: PlaylistSummary) {
    ctx.app.text_prompt = Some(TextPrompt::new(
        "Rename playlist",
        playlist.name.clone(),
        TextPromptAction::RenamePlaylist(playlist),
    ));
}

/// Always confirms: deleting a playlist is hard to reverse.
pub fn delete_confirm(ctx: &mut KeyCtx<'_>, playlist: PlaylistSummary) {
    ctx.app.pending_confirm = Some(PendingConfirm {
        message: format!("Delete playlist \"{}\"? y/n", playlist.name),
        action: ConfirmAction::DeletePlaylist(playlist),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn app() -> AppState {
        AppState::new(false, HashSet::new(), HashSet::new(), 0)
    }

    fn key(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }

    #[test]
    fn b_toggles_the_drawer() {
        let mut app = app();
        assert!(!app.drawer_open);
        assert!(layout_key(&mut app, key('b')));
        assert!(app.drawer_open);
        assert!(layout_key(&mut app, key('b')));
        assert!(!app.drawer_open);
        // Ctrl+B is not `b`.
        let ctrl = KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL);
        assert!(!layout_key(&mut app, ctrl));
        assert!(!app.drawer_open);
    }

    /// Each path that hands focus to Main, as it leaves `AppState`, followed
    /// by the after-input funnel `handle_key`/`handle_mouse` run.
    #[test]
    fn drawer_closes_when_focus_moves_to_main() {
        type FocusPath = (&'static str, fn(&mut AppState));
        let paths: [FocusPath; 4] = [
            ("Tab", |app| app.nav.toggle_focus()),
            ("key jump (l)", |app| {
                app.nav.goto(Screen::Library);
                app.nav.focus = Focus::Main;
            }),
            ("mouse Goto / go_to_screen", |app| {
                app.nav.goto(Screen::Search);
                app.nav.focus = Focus::Main;
            }),
            ("help (?)", |app| {
                app.nav.push(Screen::Help);
                app.nav.focus = Focus::Main;
            }),
        ];
        for (name, path) in paths {
            let mut app = app();
            assert!(layout_key(&mut app, key('b')));
            assert!(app.drawer_open && app.nav.focus == Focus::Sidebar);
            settle_drawer(&mut app);
            assert!(app.drawer_open, "{name}: open while the drawer has focus");
            path(&mut app);
            settle_drawer(&mut app);
            assert!(!app.drawer_open, "{name}: drawer left open over Main");
        }
    }

    #[test]
    fn backslash_toggles_the_panel() {
        let mut app = app();
        assert!(app.panel_visible);
        assert!(layout_key(&mut app, key('\\')));
        assert!(!app.panel_visible);
        assert!(layout_key(&mut app, key('\\')));
        assert!(app.panel_visible);
    }
}
