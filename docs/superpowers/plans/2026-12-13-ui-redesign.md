# UI Redesign Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the sidebar/playbar chrome with an icon rail, a slim now-playing panel and a bottom bar on every screen, add mouse support, and remove fullscreen mode.

**Architecture:** A pure `shell_areas` function splits the frame into rail, main, panel and bottom areas. Each render function registers clickable `Rect`s into a per-frame `Hits` registry (rebuilt every draw, held in `ScrollState`). `input::handle_mouse` resolves a click to an `Action` through that registry. Screens use four shared templates (table, hero, list, query) so layout code exists once.

**Tech Stack:** Rust 2024 (MSRV 1.88), ratatui, crossterm (mouse events), ratatui-image, unicode-width.

**Spec:** `docs/superpowers/specs/2026-12-13-ui-redesign-design.md`. Mockups: the "spot-tui redesign directions" canvas (boards F, E, G to U and "Screen map").

## Global Constraints

- Rust 2024, MSRV 1.88; `cargo clippy` and `cargo fmt --check` clean at every commit; `[patch.crates-io]` in `Cargo.toml` untouched.
- Panel is 34 columns wide and is hidden when the terminal is under 110 columns, on Help, or after `\`.
- Rail is 6 columns wide; bottom area is 3 rows (one border row, one transport row, one hint row).
- Playlists drawer key is `b` (`p` stays previous track). Panel toggle key is `\`.
- Double-click window is 400 ms, built by hand.
- No solid background fills on panels or rows: the user's terminal is transparent. Use borders, foreground colour and `Modifier::REVERSED` only on the keyboard cursor.
- Every mouse action has a keyboard path; every existing keybind survives except `f`.
- A config containing `scale_fullscreen` must still load; it is ignored with one `log::warn!`.
- Mouse capture is disabled in `TerminalGuard::drop` and in the panic hook.

## Review Focus

- Terminal narrower than 80 columns or shorter than 20 rows: no panic and no zero-size `Rect` arithmetic underflow.
- A list that is still loading or failed (`Fetch::Loading` / `Fetch::Error`) receives a click: nothing happens.
- Clicks after a resize land on the new layout, never a stale region.
- An open overlay swallows clicks, including clicks on the rail and bottom bar.
- CJK and emoji titles truncate by display width, not by `char` count.

---

## File Structure

| File | Responsibility |
|---|---|
| `src/ui/shell.rs` (new) | `shell_areas`: frame to rail/main/panel/bottom `Rect`s |
| `src/ui/hit.rs` (new) | `Action`, `Hits` registry |
| `src/ui/rail.rs` (new) | Icon rail and playlists drawer (replaces `render_sidebar`) |
| `src/ui/bottom.rs` (new) | Transport, seek, volume, hint row (replaces `render_playbar`) |
| `src/ui/panel.rs` (new) | Now-playing panel |
| `src/ui/table.rs` (new) | Shared table template |
| `src/ui/hero.rs` (new) | Shared hero header template |
| `src/input/mouse.rs` (new) | `handle_mouse`, gesture classifier, double-click tracker |
| `src/ui/now_playing.rs` | Reduced to the Stage layout; fullscreen paths deleted |
| `src/ui/screens.rs` | List and detail screens move onto templates |
| `src/terminal.rs`, `src/runtime.rs` | Mouse capture, `Event::Mouse` routing |

---

### Task 1: Shell geometry

**Files:**
- Create: `src/ui/shell.rs`
- Modify: `src/ui/mod.rs` (add `mod shell;`)
- Test: inline `#[cfg(test)]` in `src/ui/shell.rs`

**Interfaces:**
- Produces: `pub struct ShellAreas { pub rail: Rect, pub main: Rect, pub panel: Option<Rect>, pub bottom: Rect, pub hint: Rect }` and `pub fn shell_areas(area: Rect, panel_visible: bool, screen: Screen) -> ShellAreas`.

- [ ] **Step 1: Write failing tests** `panel_shows_at_110_columns`, `panel_hidden_at_109_columns`, `panel_hidden_on_help`, `panel_hidden_when_toggled_off`, `main_never_underflows_at_1x1`. Assert widths: rail 6, panel 34, bottom height 2, hint height 1, and `main.width == area.width - 6 - 34` when the panel shows.
- [ ] **Step 2: Run** `cargo test shell_areas` — expect FAIL (function undefined).
- [ ] **Step 3: Implement** `shell_areas` with `saturating_sub` throughout; `Layout` is optional, plain `Rect` arithmetic is fine.
- [ ] **Step 4: Run** `cargo test shell_areas` — expect PASS.
- [ ] **Step 5: Commit** `feat(ui): shell geometry`.

### Task 2: Hit-test registry

**Files:**
- Create: `src/ui/hit.rs`
- Modify: `src/ui/mod.rs` (`ScrollState` gains `pub hits: Hits`)
- Test: inline

**Interfaces:**
- Produces: `pub enum Action { Goto(Screen), OpenDrawer, PlayPause, Next, Prev, SeekTo(f32), SetVolume(f32), ToggleShuffle, ToggleRepeat, ToggleLike, Select { list: ListId, row: usize }, Activate { list: ListId, row: usize }, PlayQueueRow(usize), SortBy(usize), FilterFocus, OpenPlaylist(String), Overlay(OverlayAction), None }`, `pub enum ListId { Liked, Albums, Artists, Playlists, PlaylistDetail, AlbumDetail, ArtistTracks, ArtistAlbums, Queue, Devices, Search(u8), Library }`, `pub struct Hits`, `Hits::clear(&mut self)`, `Hits::add(&mut self, rect: Rect, action: Action)`, `Hits::at(&self, x: u16, y: u16) -> Option<&Action>` (later additions win, so overlays registered last take precedence).
- `OverlayAction` is defined in Task 10; until then declare it as an empty-variant placeholder enum with one variant `Dismiss`.

- [ ] **Step 1: Write failing tests** `at_returns_none_outside_every_rect`, `later_registration_wins_on_overlap`, `clear_empties_the_registry`, `zero_size_rect_never_matches`.
- [ ] **Step 2: Run** `cargo test hit::` — FAIL.
- [ ] **Step 3: Implement** as above; `at` iterates in reverse.
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** `feat(ui): hit-test registry`.

### Task 3: Mouse capture and event routing

**Files:**
- Create: `src/input/mouse.rs`
- Modify: `src/terminal.rs` (`TerminalGuard::new/drop`, `install_panic_hook`), `src/runtime.rs:510` (add `Event::Mouse`), `src/input/mod.rs` (export, `mod mouse;`)
- Test: inline in `mouse.rs`

**Interfaces:**
- Consumes: `Hits::at`, `Action`.
- Produces: `pub fn handle_mouse(ctx: &mut KeyCtx<'_>, ev: MouseEvent)`; `pub enum Gesture { Click, Double, Right, ScrollUp, ScrollDown, Drag, Release }`; `pub struct Clicks`, `Clicks::classify(&mut self, ev: &MouseEvent, now: Instant) -> Option<Gesture>`; `pub const DOUBLE_CLICK: Duration = Duration::from_millis(400)`.
- `KeyCtx` gains `pub hits: &'a Hits` and `pub clicks: &'a mut Clicks`.

- [ ] **Step 1: Write failing tests** `two_clicks_at_the_same_cell_within_400ms_are_double`, `two_clicks_at_different_cells_are_not_double`, `a_click_after_401ms_is_single`, `right_button_is_right`, `wheel_maps_to_scroll`.
- [ ] **Step 2: Run** `cargo test mouse::` — FAIL.
- [ ] **Step 3: Implement** `Clicks::classify` and `handle_mouse` (looks up `ctx.hits.at`, dispatches `Action` through a `fn dispatch(ctx, Action, Gesture)` that later tasks extend). Add `EnableMouseCapture` after `EnableFocusChange`; add `DisableMouseCapture` first in `drop` and in the panic hook.
- [ ] **Step 4: Run** `cargo test` — PASS. Manual: run the app, press a key after a click, confirm no crash; then `kill -ABRT` and confirm the shell has no mouse garbage after `reset`-free return.
- [ ] **Step 5: Commit** `feat(input): mouse capture and gesture classifier`.

### Task 4: Rail, drawer and bottom bar

**Files:**
- Create: `src/ui/rail.rs`, `src/ui/bottom.rs`
- Modify: `src/ui/mod.rs` (`render` uses `shell_areas`; delete `render_sidebar`, `render_playbar`, `render_status` call sites), `src/state/app.rs` (`panel_visible: bool`, `drawer_open: bool`), `src/input/common.rs` (`b`, `\`), `src/input/sidebar.rs` (becomes the drawer handler)
- Test: `src/ui/rail.rs`, `src/ui/bottom.rs` inline using `TestBackend`

**Interfaces:**
- Produces: `pub(super) fn render_rail(frame: &mut Frame, app: &AppState, hits: &mut Hits, area: Rect)`, `pub(super) fn render_drawer(frame: &mut Frame, app: &AppState, hits: &mut Hits, area: Rect)`, `pub(super) fn render_bottom(frame: &mut Frame, app: &AppState, hits: &mut Hits, area: Rect, hint: &str)`.
- Consumes: `sidebar_rows(app)` from `src/state/nav.rs` (unchanged; the drawer lists its `SidebarRow::Playlist` rows).

- [ ] **Step 1: Write failing tests** `rail_registers_six_goto_regions_and_a_drawer_button`, `bottom_registers_prev_play_next_seek_and_volume`, `seek_click_at_half_width_gives_seekto_0_5`, `b_toggles_the_drawer`, `backslash_toggles_the_panel`.
- [ ] **Step 2: Run** — FAIL.
- [ ] **Step 3: Implement** the three renderers and the two key handlers; the seek and volume bars use `━` for the track and `●` for the thumb, as in the mockups. `dispatch` handles `Goto`, `PlayPause`, `Next`, `Prev`, `SeekTo`, `SetVolume`, `OpenDrawer` using the same `player.rs` functions the keys use.
- [ ] **Step 4: Run** `cargo test` — PASS; `cargo run`, click each rail icon and transport button.
- [ ] **Step 5: Commit** `feat(ui): icon rail, playlists drawer, bottom bar`.

### Task 5: Now-playing panel

**Files:**
- Create: `src/ui/panel.rs`
- Modify: `src/ui/mod.rs` (call it when `ShellAreas.panel` is `Some`)
- Test: inline

**Interfaces:**
- Consumes: `render_art` from `src/ui/art.rs`, `Hits`.
- Produces: `pub(super) fn render_panel(frame: &mut Frame, app: &AppState, images: &mut ImageState, hits: &mut Hits, area: Rect, cover_only: bool)`.

- [ ] **Step 1: Write failing tests** `panel_lists_next_queue_rows_and_registers_playqueuerow`, `cover_only_registers_no_queue_rows`, `panel_with_no_track_shows_the_idle_text_and_no_actions`.
- [ ] **Step 2: Run** — FAIL.
- [ ] **Step 3: Implement**: cover (square via `square_height_cells`), title, artist, like/shuffle/repeat toggles (registered), then up to 4 queue rows. `cover_only` is true when `screen == Screen::Queue`.
- [ ] **Step 4: Run** — PASS; manual check with a playing track.
- [ ] **Step 5: Commit** `feat(ui): now-playing panel`.

### Task 6: Stage Now Playing and fullscreen removal

**Files:**
- Modify: `src/ui/now_playing.rs` (delete `render_fullscreen*`, `render_now_playing_hero`; add `render_stage`), `src/ui/lyrics_view.rs`, `src/ui/big_lyrics.rs`, `src/ui/playbar.rs` (delete now-unused helpers), `src/state/app.rs:48` (remove `fullscreen`), `src/input/common.rs:32,53-60`, `src/input/sidebar.rs:17`, `src/config.rs`, `src/ui/help.rs`, `docs/KEYBINDINGS.md`, `docs/CONFIGURATION.md`
- Test: `src/ui/now_playing.rs` and `src/config.rs` inline

**Interfaces:**
- Produces: `pub(super) fn render_stage(frame: &mut Frame, app: &AppState, images: &mut ImageState, hits: &mut Hits, area: Rect)`; `Action::SeekToLine(usize)` added to `Action`.

- [ ] **Step 1: Write failing tests** `every_lyric_line_uses_the_same_font_scale`, `non_current_lines_are_not_dimmer_than_the_far_tier_floor` (assert the colour tier values: near 62%, mid 50%, far 40% equivalents in `lyric_tier_color`), `clicking_a_lyric_line_registers_seektoline`, `config_with_scale_fullscreen_still_loads`.
- [ ] **Step 2: Run** — FAIL.
- [ ] **Step 3: Implement** `render_stage` using the existing `render_big_lyrics` and the single `scale_compact` value as the one lyric scale; remove every fullscreen reference. Config keeps a deprecated optional field only to log the warning.
- [ ] **Step 4: Run** `cargo test`, then `grep -ri fullscreen src docs README.md` — expect no matches except the deprecation warning and the CHANGELOG line.
- [ ] **Step 5: Commit** `refactor(ui): remove fullscreen, one lyric size`.

### Task 7: Table template and table screens

**Files:**
- Create: `src/ui/table.rs`
- Modify: `src/ui/screens.rs` (Liked Songs, Saved Albums, Followed Artists, Your Playlists, Queue), `src/ui/mod.rs`
- Test: inline in `table.rs`

**Interfaces:**
- Produces: `pub struct Column { pub title: &'static str, pub width: ColWidth }`, `pub enum ColWidth { Fixed(u16), Fill(u16) }`, `pub struct TableView<'a> { pub title: &'a str, pub list: ListId, pub columns: &'a [Column], pub rows: &'a [Vec<String>], pub selected: usize, pub playing: Option<usize>, pub pinned: &'a [usize] }`, `pub(super) fn render_table(frame: &mut Frame, view: TableView<'_>, state: &mut ListState, hits: &mut Hits, area: Rect)`.
- Truncation uses `unicode_width`.

- [ ] **Step 1: Write failing tests** `rows_register_select_and_activate_actions_with_their_index`, `header_cells_register_sortby`, `empty_rows_register_no_row_actions`, `cjk_title_truncates_by_display_width`, `zero_width_area_renders_nothing`.
- [ ] **Step 2: Run** — FAIL.
- [ ] **Step 3: Implement** `render_table`; migrate the five screens to build a `TableView` (Your Playlists columns: Name, Tracks from `track_count`; Followed Artists: one column with a two-row height).
- [ ] **Step 4: Run** `cargo test` — PASS; manual: click and double-click on each of the five screens.
- [ ] **Step 5: Commit** `feat(ui): table template, five screens migrated`.

### Task 8: Hero template and detail screens

**Files:**
- Create: `src/ui/hero.rs`
- Modify: `src/ui/screens.rs` (`render_playlist_detail`, `render_album_detail`, `render_artist_detail`)
- Test: inline

**Interfaces:**
- Consumes: `render_table`, `render_art`.
- Produces: `pub struct HeroView<'a> { pub kind: &'a str, pub title: &'a str, pub meta: &'a str, pub buttons: &'a [(&'a str, Action)] }`, `pub(super) fn render_hero(frame: &mut Frame, view: HeroView<'_>, images: &mut ImageState, hits: &mut Hits, area: Rect) -> Rect` (returns the remaining area below the header).

- [ ] **Step 1: Write failing tests** `hero_buttons_register_their_actions`, `hero_returns_the_area_below_the_header`, `playlist_detail_marks_pinned_rows_and_the_playing_row`, `move_mode_still_uses_array_order` (regression for `playlist_detail_display`).
- [ ] **Step 2: Run** — FAIL.
- [ ] **Step 3: Implement** the three screens on `render_hero` plus `render_table`; Artist detail adds a Top tracks table and an Albums strip registering `Action::Activate { list: ListId::ArtistAlbums, row }`.
- [ ] **Step 4: Run** `cargo test` — PASS.
- [ ] **Step 5: Commit** `feat(ui): hero template for playlist, album, artist`.

### Task 9: List template, Search, Help

**Files:**
- Modify: `src/ui/screens.rs` (`render_library_home`, `render_devices`, `render_search`), `src/ui/help.rs` (three columns, Mouse section)
- Test: inline

**Interfaces:**
- Produces: `pub(super) fn render_list_rows(frame: &mut Frame, rows: &[ListRow<'_>], list: ListId, selected: usize, hits: &mut Hits, area: Rect)` with `pub struct ListRow<'a> { pub title: &'a str, pub detail: &'a str, pub active: bool }`.

- [ ] **Step 1: Write failing tests** `library_home_registers_four_activate_regions_plus_pinned_playlists`, `devices_click_registers_transfer`, `search_chips_register_filters`, `help_hides_the_panel` (assert `shell_areas(.., Screen::Help).panel.is_none()`), `help_lists_the_mouse_section`.
- [ ] **Step 2: Run** — FAIL.
- [ ] **Step 3: Implement** the three screens; Search results become two columns (Tracks, then Artists/Albums/Playlists).
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** `feat(ui): list template, search and help layouts`.

### Task 10: Overlay clicks

**Files:**
- Modify: `src/ui/overlays.rs`, `src/input/mouse.rs`, `src/ui/hit.rs` (`OverlayAction`)
- Test: inline in `overlays.rs`

**Interfaces:**
- Produces: `pub enum OverlayAction { Dismiss, ConfirmYes, ConfirmNo, PromptOk, PromptCancel, PromptCursor(usize), PickRow(usize), JumpRow(usize) }`.
- `handle_mouse` consults overlays first: when any overlay is open only `Action::Overlay(_)` regions registered by it are honoured; every other click does nothing, and a click outside the box dismisses it (Confirm counts it as No).

- [ ] **Step 1: Write failing tests** `click_outside_confirm_is_no`, `click_on_rail_while_overlay_open_does_nothing`, `click_picker_row_adds_that_playlist`, `click_quick_jump_row_jumps`, `click_in_prompt_field_places_the_cursor`.
- [ ] **Step 2: Run** — FAIL.
- [ ] **Step 3: Implement** registration in each overlay renderer and the dispatch in `mouse.rs`.
- [ ] **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** `feat(input): mouse support for overlays`.

### Task 11: Coverage test and docs

**Files:**
- Create: `tests/every_screen_has_hit_regions.rs` (or an inline test in `src/ui/mod.rs` if the crate has no lib target)
- Modify: `docs/KEYBINDINGS.md`, `docs/CONFIGURATION.md`, `docs/architecture` page, `README.md`

- [ ] **Step 1: Write the test** `every_screen_registers_at_least_one_action`: loop over all 13 `Screen` variants on a 160x40 `TestBackend` with a loaded `AppState` fixture and assert `scroll.hits` is non-empty; a second test renders each at 80x24 and 40x10 and asserts no panic.
- [ ] **Step 2: Run** `cargo test every_screen` — expect PASS once Tasks 1-10 are done; fix any screen that fails.
- [ ] **Step 3: Update docs**: remove `f`, add `b` and `\`, document the mouse, the Shift/Option text-selection note, and the `scale_fullscreen` deprecation; refresh screenshots.
- [ ] **Step 4: Run** `cargo test && cargo clippy -- -D warnings && cargo fmt --check` — all clean.
- [ ] **Step 5: Commit** `docs: mouse, drawer, panel; fullscreen removed`.

---

## Self-review notes

- **Spec coverage:** shell (T1, T4, T5), lyric sizing (T6), tables (T7), hero (T8), list/search/help (T9), overlays (T10), mouse infra (T2, T3), fullscreen removal (T6), docs (T11). Every one of the 17 mapped screens is covered by T6-T10.
- **Types:** `Action`, `ListId`, `Hits` are defined in T2 and used unchanged in T3-T10; `OverlayAction` has a placeholder in T2 and its real definition in T10.
- **Order risk:** T6 deletes fullscreen after T4 and T5 exist, so the app never loses its big-lyrics view without a replacement.
- **Key collisions:** grep of `src/input` found no existing binding for `b` or `\`, so both are free.
