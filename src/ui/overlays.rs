use super::*;

/// A `Rect` of `width` x `height` centered within `area`, clamped so it
/// never exceeds `area` on a narrow/short terminal.
pub(super) fn centered_rect(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    let x = area.x + (area.width.saturating_sub(width)) / 2;
    let y = area.y + (area.height.saturating_sub(height)) / 2;
    Rect {
        x,
        y,
        width,
        height,
    }
}

// Shared overlay dimensions: one width for the two list overlays (picker, quick
// jump) so they read as a system, and one horizontal padding for all four.
pub(super) const OVERLAY_LIST_WIDTH: u16 = 50;
pub(super) const OVERLAY_LIST_HEIGHT: u16 = 16;
pub(super) const OVERLAY_PROMPT_WIDTH: u16 = 50;
pub(super) const OVERLAY_PROMPT_HEIGHT: u16 = 3; // 1 content row + 2 borders -- no vertical padding
pub(super) const OVERLAY_CONFIRM_MIN_WIDTH: u16 = 24;
pub(super) const OVERLAY_CONFIRM_MAX_WIDTH: u16 = 70;
/// Horizontal only: a blank row costs real height in a short list overlay, while
/// side padding keeps text off the border.
pub(super) const OVERLAY_PAD_X: u16 = 1;
/// Borders plus horizontal padding: everything between an overlay's outer width
/// and its text width. The confirm overlay predicts its wrapped height by hand
/// (the others get padding from `Block::inner`), so this is the single source for
/// its width clamp and `wrapped_line_count`. If vertical padding is added, the
/// `+ 2` in `render_confirm_overlay`'s height must become `+ 4`, or long messages
/// clip.
pub(super) const OVERLAY_CHROME_X: u16 = 2 + 2 * OVERLAY_PAD_X;

pub(super) fn render_text_prompt_overlay(frame: &mut Frame, hits: &mut Hits, prompt: &TextPrompt) {
    let area = centered_rect(frame.area(), OVERLAY_PROMPT_WIDTH, OVERLAY_PROMPT_HEIGHT);
    register_backdrop(hits, frame.area(), area);
    frame.render_widget(Clear, area);
    let text = cursor_text(&prompt.query, prompt.cursor);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ACCENT))
        .padding(Padding::horizontal(OVERLAY_PAD_X))
        .title(prompt.title.clone());
    let field = block.inner(area);
    frame.render_widget(Paragraph::new(text).block(block), area);
    // A click in the field moves the cursor there; `Hits::resolve` fills in
    // the column and `prompt_cursor_for_column` turns it into a char index.
    hits.add(field, Action::Overlay(OverlayAction::PromptCursor(0)));
    render_border_buttons(
        frame,
        hits,
        area,
        &[
            (
                " Esc cancel ",
                Style::default().fg(DIM),
                OverlayAction::PromptCancel,
            ),
            (
                " Enter OK ",
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                OverlayAction::PromptOk,
            ),
        ],
    );
}

/// The char index a click on display column `col` of the prompt's field
/// puts the cursor at. The field draws `cursor_text`: the query with a
/// one-cell cursor glyph at char index `cursor`, so the glyph's own column
/// keeps the cursor where it is. A click on either half of a wide (CJK)
/// character lands before it; past the end of the text lands at the end.
pub fn prompt_cursor_for_column(query: &str, cursor: usize, col: usize) -> usize {
    use unicode_width::UnicodeWidthChar;
    let len = query.chars().count();
    let cursor = cursor.min(len);
    let mut x = 0;
    for (i, c) in query.chars().enumerate() {
        if i == cursor {
            if col == x {
                return cursor;
            }
            x += 1;
        }
        let w = c.width().unwrap_or(0);
        if col < x + w {
            return i;
        }
        x += w;
    }
    len
}

/// An overlay's backdrop: `Dismiss` over the whole frame, so a click
/// anywhere outside the box closes it (Esc; `n` on a confirm), then the box
/// itself as inert, so a click on its border or padding does nothing. The
/// overlay's own controls are registered after this and sit on top.
fn register_backdrop(hits: &mut Hits, frame_area: Rect, box_area: Rect) {
    hits.add(frame_area, Action::Overlay(OverlayAction::Dismiss));
    hits.add(box_area, Action::None);
}

/// Draws `buttons` right-aligned in the bottom border of `area`, one border
/// cell apart, and registers each as a target. All or none: when the border
/// cannot hold every button with its corners intact, none is drawn, and the
/// keys (and a click outside, for the cancel) still work.
fn render_border_buttons(
    frame: &mut Frame,
    hits: &mut Hits,
    area: Rect,
    buttons: &[(&str, Style, OverlayAction)],
) {
    use unicode_width::UnicodeWidthStr;
    if area.height < 2 || buttons.is_empty() {
        return;
    }
    let total: usize = buttons
        .iter()
        .map(|(label, ..)| label.width())
        .sum::<usize>()
        + buttons.len()
        - 1;
    // Two corners, plus one plain border cell on each side.
    if total > usize::from(area.width.saturating_sub(4)) {
        return;
    }
    let y = area.bottom() - 1;
    let mut x = area.right() - 2 - total as u16;
    for (label, style, action) in buttons {
        let rect = Rect::new(x, y, label.width() as u16, 1);
        frame.render_widget(Paragraph::new(Span::styled(*label, *style)), rect);
        hits.add(rect, Action::Overlay(action.clone()));
        x += rect.width + 1;
    }
}

/// Registers one target per visible row of a list overlay's body: `row(i)`
/// for display index `i`, starting at the list's scroll `offset`.
fn register_overlay_rows(
    hits: &mut Hits,
    body: Rect,
    offset: usize,
    len: usize,
    row: impl Fn(usize) -> OverlayAction,
) {
    for (line, i) in (offset..len).take(usize::from(body.height)).enumerate() {
        let rect = Rect {
            y: body.y + line as u16,
            height: 1,
            ..body
        };
        hits.add(rect, Action::Overlay(row(i)));
    }
}

/// Greedy word-wrap, close enough to `Paragraph`'s `Wrap` to predict it:
/// ratatui cannot report a paragraph's wrapped lines before rendering, so both
/// count and content are computed here. A word longer than `width` gets its own
/// line instead of being split.
pub(super) fn wrap_words(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if current.is_empty() {
            current.push_str(word);
        } else if current.chars().count() + 1 + word.chars().count() <= width {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(std::mem::take(&mut current));
            current.push_str(word);
        }
    }
    if !current.is_empty() || lines.is_empty() {
        lines.push(current);
    }
    lines
}

pub(super) fn wrapped_line_count(text: &str, width: u16) -> u16 {
    (wrap_words(text, width as usize).len() as u16).max(1)
}

#[cfg(test)]
mod wrap_words_tests {
    use super::*;

    #[test]
    fn fits_on_one_line() {
        assert_eq!(
            wrap_words("Quit spot-tui? y/n", 60),
            vec!["Quit spot-tui? y/n".to_string()]
        );
    }

    #[test]
    fn wraps_into_the_exact_pieces() {
        let text = "aaaa aaaa aaaa aaaa aaaa";
        assert_eq!(
            wrap_words(text, 10),
            vec![
                "aaaa aaaa".to_string(),
                "aaaa aaaa".to_string(),
                "aaaa".to_string()
            ]
        );
    }

    #[test]
    fn a_word_longer_than_the_width_gets_its_own_line_not_split() {
        assert_eq!(
            wrap_words("supercalifragilisticexpialidocious", 10),
            vec!["supercalifragilisticexpialidocious".to_string()]
        );
    }

    #[test]
    fn empty_text_is_one_empty_line_not_zero() {
        assert_eq!(wrap_words("", 20), vec![String::new()]);
    }
}

/// A `Fetch::Failed` message in a bordered box rather than a bare line: API
/// errors are common enough to deserve a legible state of their own.
pub(super) fn render_fetch_error(frame: &mut Frame, area: Rect, message: &str) {
    frame.render_widget(
        Paragraph::new(format!("failed to load: {message}"))
            .style(Style::default().fg(DANGER))
            .wrap(Wrap { trim: true })
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(DANGER)),
            ),
        area,
    );
}

/// The app's one loading state -- previously inlined separately at every
/// call site with three different treatments (bare default-color text,
/// bare text in the body while a bold "loading…" sat in the header row,
/// or nothing styled at all). One dim, lowercase, wordless-except-the-
/// ellipsis line, matching `render_fetch_error`'s own restraint.
pub(super) fn render_loading(frame: &mut Frame, area: Rect) {
    frame.render_widget(
        Paragraph::new("loading\u{2026}").style(Style::default().fg(DIM)),
        area,
    );
}

/// A designed empty state: a dim headline naming what's absent, then an
/// optional fainter-in-spirit (same DIM color, second line) hint naming
/// the actual key that fixes it. `hint` is `None` where no key genuinely
/// applies -- never a fabricated "press X" that would be a lie at that
/// call site. Lowercase throughout, matching the mockup's own copy
/// convention (`ui.rs`'s existing "no matches"/"nothing here yet" now
/// route through this instead of being bare unstyled strings).
pub(super) fn render_empty_state(
    frame: &mut Frame,
    area: Rect,
    headline: &str,
    hint: Option<&str>,
) {
    let mut lines = vec![Line::from(Span::styled(
        headline.to_string(),
        Style::default().fg(DIM),
    ))];
    if let Some(hint) = hint {
        lines.push(Line::from(Span::styled(
            hint.to_string(),
            Style::default().fg(DIM),
        )));
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), area);
}

pub(super) fn render_confirm_overlay(frame: &mut Frame, hits: &mut Hits, confirm: &PendingConfirm) {
    let frame_area = frame.area();
    // Messages wrap and the box grows to fit: long ones (a duplicate-track
    // warning naming both the track and the playlist) would otherwise run off
    // both edges.
    let max_width = frame_area
        .width
        .saturating_sub(4)
        .clamp(OVERLAY_CONFIRM_MIN_WIDTH, OVERLAY_CONFIRM_MAX_WIDTH);
    let width =
        (confirm.message.chars().count() as u16 + 4).clamp(OVERLAY_CONFIRM_MIN_WIDTH, max_width);
    let inner_width = width.saturating_sub(OVERLAY_CHROME_X);
    let height = (wrapped_line_count(&confirm.message, inner_width) + 2).min(frame_area.height);
    let area = centered_rect(frame_area, width, height);
    let color = match confirm.action.severity() {
        ConfirmSeverity::Danger => DANGER,
        ConfirmSeverity::Warn => WARN,
        ConfirmSeverity::Neutral => ACCENT,
    };
    register_backdrop(hits, frame_area, area);
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(confirm.message.clone())
            .alignment(Alignment::Center)
            .style(Style::default().fg(color))
            .wrap(Wrap { trim: true })
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(color))
                    .padding(Padding::horizontal(OVERLAY_PAD_X)),
            ),
        area,
    );
    // In the bottom border, so the box keeps its height: `y` and `n`.
    render_border_buttons(
        frame,
        hits,
        area,
        &[
            (
                " y Yes ",
                Style::default().fg(color).add_modifier(Modifier::BOLD),
                OverlayAction::ConfirmYes,
            ),
            (" n No ", Style::default(), OverlayAction::ConfirmNo),
        ],
    );
}

#[cfg(test)]
mod confirm_overlay_tests {
    use super::*;

    #[test]
    fn short_message_fits_on_one_line() {
        assert_eq!(wrapped_line_count("Quit spot-tui? y/n", 60), 1);
    }

    #[test]
    fn long_message_wraps_to_the_expected_number_of_lines() {
        // 5 words of 4 chars each ("aaaa" x5) at width 10 fits "aaaa aaaa"
        // (9 chars) per line, one word per line beyond that -- 3 lines.
        let text = "aaaa aaaa aaaa aaaa aaaa";
        assert_eq!(wrapped_line_count(text, 10), 3);
    }

    #[test]
    fn a_word_longer_than_the_width_still_counts_as_one_line() {
        assert_eq!(
            wrapped_line_count("supercalifragilisticexpialidocious", 10),
            1
        );
    }

    #[test]
    fn empty_message_is_one_line_not_zero() {
        assert_eq!(wrapped_line_count("", 20), 1);
    }
}

/// Whether `playlist_uri` is known to already contain `track_uri`, per
/// `AppState::playlist_membership`. "Unknown" is a distinct third answer, not
/// "no": an incomplete cache must never claim a track is absent from a
/// playlist nobody has looked inside.
pub(super) fn playlist_has_track(
    membership: &std::collections::HashMap<String, std::collections::HashSet<String>>,
    playlist_uri: &str,
    track_uri: &str,
) -> bool {
    membership
        .get(playlist_uri)
        .is_some_and(|tracks| tracks.contains(track_uri))
}

#[cfg(test)]
mod playlist_has_track_tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    #[test]
    fn known_member_returns_true() {
        let mut membership = HashMap::new();
        membership.insert("p1".to_string(), HashSet::from(["t1".to_string()]));
        assert!(playlist_has_track(&membership, "p1", "t1"));
    }

    #[test]
    fn known_playlist_without_this_track_returns_false_not_a_confirmed_claim() {
        let mut membership = HashMap::new();
        membership.insert("p1".to_string(), HashSet::from(["t2".to_string()]));
        assert!(!playlist_has_track(&membership, "p1", "t1"));
    }

    #[test]
    fn never_checked_playlist_returns_false() {
        let membership = HashMap::new();
        assert!(!playlist_has_track(&membership, "p1", "t1"));
    }
}

/// Draws the shared shape both list-style overlays (picker, quick jump)
/// use -- `Clear`, a bordered+padded block with a title, and the live
/// filter line with a real mid-string cursor (previously trailing-only
/// on both, which actively lied: both key handlers already support real
/// `Left`/`Right` cursor movement) -- and hands back the `Rect` the
/// caller should draw its own genuinely-different body into.
/// Deliberately stops at the chrome: the picker has real `Fetch`-state
/// arms of its own and quick jump doesn't, so pushing that into a shared
/// enum would be more machinery than the duplication it removes.
pub(super) fn filter_overlay_body(
    frame: &mut Frame,
    hits: &mut Hits,
    title: &str,
    filter: &ListFilter,
) -> Rect {
    let area = centered_rect(frame.area(), OVERLAY_LIST_WIDTH, OVERLAY_LIST_HEIGHT);
    register_backdrop(hits, frame.area(), area);
    frame.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ACCENT))
        .padding(Padding::horizontal(OVERLAY_PAD_X))
        .title(title.to_string());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(1)])
        .split(inner);
    frame.render_widget(
        Paragraph::new(format!("/{}", cursor_text(&filter.query, filter.cursor))),
        chunks[0],
    );
    chunks[1]
}

pub(super) fn render_playlist_picker_overlay(
    frame: &mut Frame,
    app: &AppState,
    hits: &mut Hits,
    picker: &PlaylistPicker,
    list_state: &mut ListState,
) {
    let body = filter_overlay_body(frame, hits, "Add to playlist", &picker.filter);

    let label = |p: &crate::api::library::PlaylistSummary| p.name.clone();
    match &app.library.playlists {
        Fetch::NotStarted | Fetch::Loading => {
            render_loading(frame, body);
        }
        Fetch::Failed(e) => {
            render_fetch_error(frame, body, e);
        }
        Fetch::Ready(items) if items.is_empty() => {
            render_empty_state(
                frame,
                body,
                "no playlists yet",
                Some("press c to create one"),
            );
        }
        Fetch::Ready(items) => {
            let ordered = pinned_first(
                filtered_sorted(items, &picker.filter, &label),
                &app.pinned_playlists,
                |p| p.uri.as_str(),
            );
            // Two fixed marker columns, never overlapping: pin first
            // (unchanged), membership second. The membership marker only
            // ever makes a *positive* claim -- "known absent" and "never
            // checked" both render blank, so an incomplete cache can
            // never state something false. Plain text, not a styled
            // `Span` -- `render_display_list` already colors the whole
            // selected row ACCENT+BOLD, so this inherits that for free
            // instead of needing its own color (and risking the same
            // pin-marker-vs-selection clash already fixed once this
            // session by making selection win).
            let pin_label = |p: &crate::api::library::PlaylistSummary| {
                let pin = if app.pinned_playlists.contains(&p.uri) {
                    "*"
                } else {
                    " "
                };
                let member =
                    if playlist_has_track(&app.playlist_membership, &p.uri, &picker.track_uri) {
                        "\u{2713}"
                    } else {
                        " "
                    };
                format!("{pin}{member} {}", label(p))
            };
            render_display_list(
                frame,
                body,
                &ordered,
                picker.selected,
                &pin_label,
                picker.filter.query.is_empty(),
                list_state,
            );
            register_overlay_rows(
                hits,
                body,
                list_state.offset(),
                ordered.len(),
                OverlayAction::PickRow,
            );
        }
    }
}

#[cfg(test)]
mod overlay_click_tests {

    use super::*;
    use ratatui::{Terminal, backend::TestBackend};
    use std::collections::HashSet;

    const SIZES: [(u16, u16); 4] = [(160, 40), (80, 24), (40, 10), (1, 1)];

    fn app() -> AppState {
        AppState::new(false, HashSet::new(), HashSet::new(), 0)
    }

    fn draw(w: u16, h: u16, app: &AppState) -> Hits {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        let mut scroll = ScrollState::default();
        let mut images = ImageState::default();
        terminal
            .draw(|f| render(f, app, &mut scroll, &mut images))
            .unwrap();
        scroll.hits
    }

    fn cells(w: u16, h: u16) -> impl Iterator<Item = (u16, u16)> {
        (0..h).flat_map(move |y| (0..w).map(move |x| (x, y)))
    }

    fn has(hits: &Hits, w: u16, h: u16, pred: impl Fn(&OverlayAction) -> bool) -> bool {
        cells(w, h).any(|(x, y)| matches!(hits.at(x, y), Some(Action::Overlay(a)) if pred(a)))
    }

    /// Every cell is an overlay target or inert: nothing underneath shows through.
    fn assert_sealed(hits: &Hits, w: u16, h: u16, name: &str) {
        for (x, y) in cells(w, h) {
            assert!(
                matches!(hits.at(x, y), Some(Action::Overlay(_) | Action::None)),
                "{name} {w}x{h}: ({x},{y}) is {:?}",
                hits.at(x, y)
            );
        }
    }

    fn apps() -> Vec<(&'static str, AppState)> {
        let mut confirm = app();
        confirm.pending_confirm = Some(PendingConfirm {
            message: "Delete \u{65e5}\u{672c}\u{8a9e} playlist? This cannot be undone. y/n".into(),
            action: ConfirmAction::Quit,
        });
        let mut prompt = app();
        prompt.text_prompt = Some(TextPrompt::new(
            "Rename playlist",
            "\u{65e5}\u{672c}\u{8a9e} mix",
            TextPromptAction::CreatePlaylist,
        ));
        let mut picker = app();
        picker.library.playlists = Fetch::Ready(
            (0..30)
                .map(|n| crate::api::library::PlaylistSummary {
                    uri: format!("spotify:playlist:{n}"),
                    name: format!("\u{65e5}\u{672c} list {n}"),
                    track_count: 1,
                })
                .collect(),
        );
        picker.playlist_picker = Some(PlaylistPicker {
            track_uri: "spotify:track:t".into(),
            selected: 0,
            filter: ListFilter::default(),
        });
        let mut jump = app();
        jump.quick_jump = Some(QuickJump {
            filter: ListFilter::default(),
            selected: 0,
        });
        vec![
            ("confirm", confirm),
            ("prompt", prompt),
            ("picker", picker),
            ("quick jump", jump),
        ]
    }

    #[test]
    fn every_overlay_renders_its_targets_at_every_size() {
        for (name, app) in apps() {
            for (w, h) in SIZES {
                let hits = draw(w, h, &app);
                assert_sealed(&hits, w, h, name);
                if (w, h) == (1, 1) {
                    continue;
                }
                // At 40x10 the 50x16 list box fills the frame: no outside.
                let big = w >= 80;
                if big {
                    assert_eq!(
                        hits.at(0, 0),
                        Some(&Action::Overlay(OverlayAction::Dismiss)),
                        "{name} {w}x{h}: outside dismisses"
                    );
                }
                match name {
                    "confirm" if big => {
                        assert!(has(&hits, w, h, |a| *a == OverlayAction::ConfirmYes));
                        assert!(has(&hits, w, h, |a| *a == OverlayAction::ConfirmNo));
                    }
                    "prompt" => {
                        assert!(has(&hits, w, h, |a| matches!(
                            a,
                            OverlayAction::PromptCursor(_)
                        )));
                        if big {
                            assert!(has(&hits, w, h, |a| *a == OverlayAction::PromptOk));
                            assert!(has(&hits, w, h, |a| *a == OverlayAction::PromptCancel));
                        }
                    }
                    "picker" => {
                        assert!(has(&hits, w, h, |a| *a == OverlayAction::PickRow(0)));
                        assert!(!has(&hits, w, h, |a| *a == OverlayAction::PickRow(30)));
                    }
                    "quick jump" => {
                        assert!(has(&hits, w, h, |a| *a == OverlayAction::JumpRow(0)));
                    }
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn list_rows_follow_the_scroll_offset() {
        let (_, mut app) = apps().remove(2);
        app.playlist_picker.as_mut().unwrap().selected = 29;
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        let mut scroll = ScrollState::default();
        let mut images = ImageState::default();
        terminal
            .draw(|f| render(f, &app, &mut scroll, &mut images))
            .unwrap();
        let hits = &scroll.hits;
        assert!(has(hits, 80, 24, |a| *a == OverlayAction::PickRow(29)));
        assert!(!has(hits, 80, 24, |a| *a == OverlayAction::PickRow(0)));
        // The selected (last) row sits on the body's last line.
        let row_y = cells(80, 24)
            .find(|&(x, y)| hits.at(x, y) == Some(&Action::Overlay(OverlayAction::PickRow(29))))
            .map(|(_, y)| y)
            .unwrap();
        let below = cells(80, 24)
            .filter(|&(_, y)| y == row_y + 1)
            .any(|(x, y)| {
                matches!(
                    hits.at(x, y),
                    Some(Action::Overlay(OverlayAction::PickRow(_)))
                )
            });
        assert!(!below);
    }

    #[test]
    fn a_resize_while_open_lands_on_the_new_layout() {
        let (_, app) = apps().remove(0);
        let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
        let mut scroll = ScrollState::default();
        let mut images = ImageState::default();
        terminal
            .draw(|f| render(f, &app, &mut scroll, &mut images))
            .unwrap();
        let yes = Action::Overlay(OverlayAction::ConfirmYes);
        let old = cells(160, 40).find(|&(x, y)| scroll.hits.at(x, y) == Some(&yes));
        terminal.backend_mut().resize(80, 24);
        terminal.resize(Rect::new(0, 0, 80, 24)).unwrap();
        terminal
            .draw(|f| render(f, &app, &mut scroll, &mut images))
            .unwrap();
        let new = cells(80, 24).find(|&(x, y)| scroll.hits.at(x, y) == Some(&yes));
        assert!(old.is_some() && new.is_some());
        assert_ne!(old, new, "the button moved with the box");
        // Nothing of the old layout is left beyond the new frame.
        assert_eq!(scroll.hits.at(150, 35), None);
    }

    #[test]
    fn prompt_column_maps_to_a_char_index_cjk_safe() {
        // "日本語" with the cursor at the end draws "日本語█".
        let q = "\u{65e5}\u{672c}\u{8a9e}";
        let at = |cursor, col| prompt_cursor_for_column(q, cursor, col);
        assert_eq!([at(3, 0), at(3, 1)], [0, 0], "both halves of 日");
        assert_eq!([at(3, 2), at(3, 3)], [1, 1]);
        assert_eq!([at(3, 4), at(3, 5)], [2, 2]);
        assert_eq!([at(3, 6), at(3, 7), at(3, 40)], [3, 3, 3], "the end");
        // Cursor after 日 draws "日█本語": the glyph takes column 2.
        assert_eq!(at(1, 1), 0);
        assert_eq!(at(1, 2), 1, "the cursor glyph keeps the cursor");
        assert_eq!([at(1, 3), at(1, 4)], [1, 1], "本");
        assert_eq!([at(1, 5), at(1, 6)], [2, 2], "語");
        assert_eq!(at(1, 7), 3);
        // Empty field: always 0.
        assert_eq!(prompt_cursor_for_column("", 0, 9), 0);
        // A stale cursor past the end never yields an index past it.
        assert_eq!(prompt_cursor_for_column("ab", 9, 9), 2);
    }
}

/// The quick-jump palette. Shares `filter_overlay_body` with the playlist
/// picker, over the pool `quick_jump_entries` rebuilds from live `AppState`
/// each frame, so a fetch landing while it is open shows up at once.
pub(super) fn render_quick_jump_overlay(
    frame: &mut Frame,
    app: &AppState,
    hits: &mut Hits,
    qj: &QuickJump,
    list_state: &mut ListState,
) {
    let body = filter_overlay_body(frame, hits, "Quick jump", &qj.filter);
    let entries = quick_jump_entries(app, &qj.filter);
    let label = |e: &QuickJumpEntry| e.label.clone();
    let display = filtered_sorted(&entries, &qj.filter, &label);
    render_display_list(
        frame,
        body,
        &display,
        qj.selected,
        &label,
        qj.filter.query.is_empty(),
        list_state,
    );
    if !display.is_empty() {
        register_overlay_rows(
            hits,
            body,
            list_state.offset(),
            display.len(),
            OverlayAction::JumpRow,
        );
    }
}
