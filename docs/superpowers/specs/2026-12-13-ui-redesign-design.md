# spot-tui UI redesign: rail, panel, mouse

Status: draft, awaiting approval. Mockups: the "spot-tui redesign directions" canvas (artboards F, E and "Screen map").

## Intent

The author keeps going back to the Spotify GUI because spot-tui feels unfamiliar and wastes space. On the Now Playing screen about 60% of the width is empty, and most list screens are the same. The goal is a layout that is familiar to a Spotify user, fills the width, and works with the mouse as well as the keyboard, so the keybinds are an accelerator and not a prerequisite.

## Goals

1. One shell on every screen: icon rail (left), main area, slim now-playing panel (right), bottom bar.
2. Now Playing becomes centred lyrics in the main area. All lyric lines are one size; the current line is bold with the existing word sweep; other lines stay readable (50-62% opacity equivalent, 40% at the far end).
3. List screens use full-width tables, so no screen leaves a large empty region.
4. Mouse support everywhere: click, double-click, right-click, wheel, drag-to-seek, volume drag.
5. Remove the fullscreen mode: the `f` key, `app.fullscreen`, the three `render_fullscreen*` paths, and the `scale_fullscreen` setting.
6. Keep every existing keybind except `f`.

## Non-goals

- Pixel parity with Spotify, hover animations, smooth scrolling.
- Drag-and-drop reordering.
- A card grid for Library (artboard C was rejected).
- A list-plus-preview layout (artboard D) on list screens, because the now-playing panel already occupies the right side. Dropped by my call, not stated by the author; reopen if wanted.
- New data. Columns only use fields the API layer already returns.

## Anti-goals

- A solid-filled UI. The author's terminal is transparent over a wallpaper; the design uses lines and colour on the terminal background, not filled panels.
- Breaking keyboard-only use. Every mouse action has a key path.
- Leaving mouse capture on after a crash.

## Constraints

- Rust 2024, ratatui + crossterm, ratatui-image for covers (see `CLAUDE.md`).
- Input stays per screen in `src/input/`; docs in `docs/`.
- `Nav` keeps `NowPlaying` as the permanent stack root (`src/state/nav.rs`).
- Mouse capture disables native text selection; Shift or Option selects. Document it.
- Cell grid only: no rounded corners, no pixel-fine controls beyond what graphics protocols give.

## Approaches considered

**Shell layout.**
- A. Three panes with an always-open sidebar plus right panel. Familiar, but the main area is only about 45% of a 160-column terminal.
- B. Icon rail, centred lyrics, cover column on the left. Good lyrics, but the cover and queue sit apart from the transport and nothing carries over to other screens.
- F (chosen). Icon rail, main area, slim right panel carrying cover, title, toggles and next-in-queue. Matches Spotify's now-playing view, keeps the same panel on every screen, leaves the main area about 70% wide.

**Other screens.**
- Columns (E, chosen). Maximum rows and information per screen. Cost: sparse screens (Followed Artists) stay sparse; mitigated by taller rows.
- List plus preview (D). Rejected: three columns once the panel is present, too tight under about 150 columns.
- Card grid (C). Rejected by the author.

**Mouse.**
- Hit-test registry rebuilt on every draw: each widget records its `Rect` and `Action` while rendering. Chosen: no layout duplication, and a stale entry is impossible because it is rebuilt every frame.
- Recompute layout in the input handler. Rejected: duplicates layout logic and drifts.

## Decisions (as agreed with the author)

- Chosen: layout F for Now Playing, E-style columns for list screens, no fullscreen.
- Screen mapping: see the "Screen map" artboard. Summary in the table below.
- Playlists leave the always-open sidebar and move to a drawer opened from the rail (key `b`; `p` is already previous track).
- The panel hides under about 110 columns, on Help, and with `\`.

| Screen | Template |
|---|---|
| Now Playing | Stage: centred lyrics |
| Search | Query: input, grouped results |
| Library, Devices, Help | List: large single-column rows |
| Liked Songs, Saved Albums, Followed Artists, Your Playlists, Queue | Table |
| Playlist, Album, Artist detail | Hero + table |
| Quick jump, Confirm, Text prompt, Playlist picker | Overlay |

## My calls (check these)

- Queue shows only the cover in the panel, since the queue is the main area.
- Help gains a Mouse section.
- Double-click is built by hand (crossterm has no event for it), 400 ms window.
- `scale_fullscreen` in an existing config is ignored with one log warning, not an error.
- Minimum widths: rail 6 columns, panel 34 columns, collapse at 110 columns total.

## Left to the builder

- Exact column widths and truncation per table.
- Icon glyphs (Nerd Font or plain Unicode; must degrade on plain fonts).
- How the drawer animates, or whether it does.
- Panel behaviour when the track has no cover.

## Build order (each step independently verifiable)

1. **Shell.** Rail, panel and bottom bar replace the sidebar and playbar; `f`, `fullscreen` and `scale_fullscreen` removed. Verify: `cargo build` clean with no fullscreen references left (`grep -ri fullscreen src docs` empty); Now Playing renders in a 160x40 `TestBackend`; existing tests pass.
2. **Lyrics sizing.** One lyric size, readable non-current lines. Verify: render test asserting the same font scale for every line.
3. **Mouse infrastructure.** Capture enable and disable in `TerminalGuard`, the panic hook, hit-test registry, click/double-click/wheel dispatch. Verify: a `TestBackend` test resolves a click at (x, y) to the expected `Action`; a forced panic leaves the shell clean.
4. **Bottom bar and panel controls.** Transport buttons, seek drag, volume drag, like/shuffle/repeat, queue rows. Verify: click tests per control, then a manual check against a playing track.
5. **Table screens.** Liked Songs, Saved Albums, Followed Artists, Your Playlists, Queue. Verify: per-screen render test and click-to-select/double-click-to-play tests.
6. **Hero screens.** Playlist, Album and Artist detail.
7. **List screens and Search.** Library, Devices, Help, Search.
8. **Overlays.** Click handling for the four overlays.
9. **Docs.** Update `docs/KEYBINDINGS.md`, `docs/CONFIGURATION.md`, `docs/architecture` and the README screenshots.

## Risks, ranked

1. **Hit-test drift or missing registrations.** A screen that forgets to register a region has dead clicks. Mitigation: a test that renders every `Screen` and asserts each visible control has an entry.
2. **Graphics protocol interference.** Kitty/Sixel images and mouse reporting share the terminal; the panel cover and big lyrics must not break click coordinates. Verify in the author's terminal before step 4.
3. **Terminal mouse quirks.** Terminal.app, tmux and SSH differ; any-motion tracking is noisy. Mitigation: use button and wheel events only, no hover.
4. **Narrow terminals.** Panel collapse and table truncation must hold at 80 columns.
5. **Lost features.** Fullscreen was a distraction-free mode. Accepted by the author.
6. **Stale config.** Users with `scale_fullscreen` set. Mitigated by the warning above.
