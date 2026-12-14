use super::*;

/// What a lyric line shows: its romanization (text and re-timed words) when
/// romanized lyrics are on and this line has one, else the native line. A
/// romanized line whose words couldn't be re-timed is drawn whole rather than
/// swept with the native words, which would colour the wrong text.
pub(super) fn display_line<'a>(
    line: &'a crate::lyrics::LyricLine,
    roman: Option<&'a crate::lyrics::romanize::RomanLine>,
    romanize: bool,
) -> (&'a str, &'a [crate::lyrics::WordSeg]) {
    match roman {
        Some(roman) if romanize => (roman.text.as_str(), roman.words.as_slice()),
        _ => (line.text.as_str(), line.words.as_slice()),
    }
}

/// The text lines of unsynced lyrics as they should be shown: romanized where
/// romanization is on and a line has one, native otherwise. Blank lines stay
/// so the layout doesn't shift, and a result that doesn't line up with the
/// text (a different number of lines) is ignored rather than misplaced.
pub(super) fn plain_display_lines(
    text: &str,
    roman: Option<&[Option<crate::lyrics::romanize::RomanLine>]>,
    romanize: bool,
) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let roman = roman.filter(|r| romanize && r.len() == lines.len());
    lines
        .iter()
        .enumerate()
        .map(|(i, native)| {
            roman
                .and_then(|r| r[i].as_ref())
                .map_or_else(|| (*native).to_string(), |r| r.text.clone())
        })
        .collect()
}

/// Whether the current line is drawn word by word (its colours change as it is
/// sung), as `body_lines` decides: a synced sheet whose shown line has word timing.
pub(super) fn current_line_has_words(app: &AppState) -> bool {
    let LyricsState::Synced(lines) = &app.lyrics else {
        return false;
    };
    let current = app.current_line.unwrap_or(0);
    let Some(line) = lines.get(current) else {
        return false;
    };
    let romanized = app
        .romanized_lines
        .as_deref()
        .filter(|r| r.len() == lines.len());
    let (_, words) = display_line(
        line,
        romanized.and_then(|r| r[current].as_ref()),
        app.romanize_lyrics,
    );
    !words.is_empty()
}

/// The voice's place along the current line (see `sweep_playhead`), shifted by the
/// word-sync lead like the colours are. `None` when the line is not swept word by
/// word, or its words overlap.
pub(super) fn current_playhead(app: &AppState) -> Option<f32> {
    let LyricsState::Synced(lines) = &app.lyrics else {
        return None;
    };
    let current = app.current_line.unwrap_or(0);
    let line = lines.get(current)?;
    let romanized = app
        .romanized_lines
        .as_deref()
        .filter(|r| r.len() == lines.len());
    let (_, words) = display_line(
        line,
        romanized.and_then(|r| r[current].as_ref()),
        app.romanize_lyrics,
    );
    if words.is_empty() {
        return None;
    }
    sweep_playhead(words, (app.position + app.word_sync_lead).as_secs_f64())
}

pub(super) fn body_lines(app: &AppState) -> Vec<Line<'static>> {
    match &app.lyrics {
        // `header()` and the bottom bar's idle text already say "press / to search", so
        // this says something specific to the lyrics area instead of repeating it.
        LyricsState::Idle => vec![Line::from("nothing playing yet")],
        // The app reconnects on its own with backoff, so this only reports that it is
        // happening.
        LyricsState::SessionEnded => vec![
            Line::from("session disconnected -- reconnecting\u{2026}"),
            Line::from("no need to restart, this usually clears in a few seconds"),
        ],
        LyricsState::Loading => vec![Line::from("fetching lyrics\u{2026}")],
        LyricsState::Instrumental => vec![Line::from("\u{266a} instrumental")],
        LyricsState::NotFound => vec![Line::from("no lyrics found")],
        LyricsState::Plain(text) => vec![Line::from("(unsynced)")]
            .into_iter()
            .chain(
                plain_display_lines(text, app.romanized_lines.as_deref(), app.romanize_lyrics)
                    .into_iter()
                    .map(Line::from),
            )
            .collect(),
        // Shows the whole sheet, like Spotify's own lyrics view; Now Playing's stage
        // (`render_stage_text`, or big lyrics) scrolls it to keep the current line at
        // its middle. A blank line follows every real one for line height, so each
        // real line occupies two rows and `current_body_line_row` doubles the
        // current-line index.
        LyricsState::Synced(lines) => {
            if lines.is_empty() {
                return vec![Line::from("no lyrics found")];
            }
            let current = app.current_line.unwrap_or(0);
            let mut out = Vec::with_capacity(lines.len() * 2);
            let romanized = app
                .romanized_lines
                .as_deref()
                .filter(|r| r.len() == lines.len());
            for (i, line) in lines.iter().enumerate() {
                let (shown, words) = display_line(
                    line,
                    romanized.and_then(|r| r[i].as_ref()),
                    app.romanize_lyrics,
                );
                let text = if shown.is_empty() {
                    "\u{266a}".to_string()
                } else {
                    shown.to_string()
                };
                let styled = if i == current && !words.is_empty() {
                    // Word-by-word: same text, coloured by how far the voice
                    // has got. Sung = accent, still to come = white, both bold
                    // so nothing shifts as the sweep passes.
                    let sung = Style::default().fg(ACCENT).add_modifier(Modifier::BOLD);
                    let unsung = Style::default()
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD);
                    Line::from(
                        sweep_runs(words, (app.position + app.word_sync_lead).as_secs_f64())
                            .into_iter()
                            .map(|(run, fill)| {
                                Span::styled(run, if fill == Fill::Sung { sung } else { unsung })
                            })
                            .collect::<Vec<_>>(),
                    )
                } else if i == current {
                    Line::from(Span::styled(
                        text,
                        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
                    ))
                } else {
                    Line::from(Span::styled(
                        text,
                        Style::default().fg(lyric_tier_color(i.abs_diff(current))),
                    ))
                };
                out.push(styled);
                out.push(Line::from(""));
            }
            out
        }
    }
}

/// A four-tier fade by distance from the current line, on the xterm grey ramp
/// (index 232 + k is level 8 + 10k): neighbours about 62%, the next two 50%, and
/// everything further about 40% of white -- dimmer with distance, never so dim
/// that the sheet stops being readable. Indexed, like `ACCENT`, so it survives
/// tmux-256color. Every lyric line is the same size; only colour separates them.
pub(super) fn lyric_tier_color(distance: usize) -> Color {
    match distance {
        0 => ACCENT,
        1 => Color::Indexed(247),     // 158/255, ~62%
        2..=3 => Color::Indexed(244), // 128/255, 50%
        _ => Color::Indexed(242),     // 108/255, ~42%: the floor, not below 40%
    }
}

/// Whether a stretch of the current line has been sung yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    Sung,
    Unsung,
}

/// The current line as contiguous runs of sung / unsung text at `pos_secs`,
/// for word-by-word highlighting. Inside the word being sung, the sung part
/// is `floor(fraction * chars)` characters -- a real sweep, since a terminal
/// can colour per character -- and a word's trailing space is only sung once
/// the word is finished. Each segment is judged on its own clock, so a
/// background vocal that overlaps the lead sweeps independently. The runs
/// always concatenate to exactly the segments' text (the renderer must never
/// change what is drawn or how it wraps), and adjacent runs with the same
/// fill are merged.
pub fn sweep_runs(words: &[crate::lyrics::WordSeg], pos_secs: f64) -> Vec<(String, Fill)> {
    fn push(runs: &mut Vec<(String, Fill)>, text: &str, fill: Fill) {
        if text.is_empty() {
            return;
        }
        match runs.last_mut() {
            Some((last, last_fill)) if *last_fill == fill => last.push_str(text),
            _ => runs.push((text.to_string(), fill)),
        }
    }

    let mut runs = Vec::new();
    for word in words {
        if pos_secs >= word.end && pos_secs >= word.start {
            push(&mut runs, &word.text, Fill::Sung);
        } else if pos_secs <= word.start {
            push(&mut runs, &word.text, Fill::Unsung);
        } else {
            let body = word.text.trim_end();
            let chars = body.chars().count();
            let fraction = (pos_secs - word.start) / (word.end - word.start);
            let sung = ((fraction * chars as f64).floor() as usize).min(chars);
            let split = body.char_indices().nth(sung).map_or(body.len(), |(i, _)| i);
            push(&mut runs, &word.text[..split], Fill::Sung);
            push(&mut runs, &word.text[split..], Fill::Unsung);
        }
    }
    runs
}

/// Where the voice is along the line, as a fractional character index (`k.f` means
/// `k` characters done and a fraction `f` through the next), for a smooth edge
/// instead of `sweep_runs`' whole characters. `None` when the words overlap in time
/// (a background vocal sweeping on its own clock), which one edge cannot describe.
pub fn sweep_playhead(words: &[crate::lyrics::WordSeg], pos_secs: f64) -> Option<f32> {
    let mut offset = 0usize;
    let mut previous_end = f64::NEG_INFINITY;
    let mut head = None;
    for word in words {
        if word.start < previous_end - 1e-3 {
            return None;
        }
        previous_end = previous_end.max(word.end);
        let all = word.text.chars().count();
        if head.is_none() {
            if pos_secs >= word.end {
                // Done: counts in full, trailing space included.
            } else if pos_secs <= word.start {
                head = Some(offset as f32);
            } else {
                let body = word.text.trim_end().chars().count();
                let fraction = (pos_secs - word.start) / (word.end - word.start);
                head = Some(offset as f32 + (fraction * body as f64) as f32);
            }
        }
        offset += all;
    }
    Some(head.unwrap_or(offset as f32))
}

/// True while a word sweep is actually moving: playing, and the current line
/// has word timing. Only then does the event loop redraw faster than its
/// normal tick, so nothing else (line-level lyrics, paused playback) pays for
/// the extra frames.
pub fn word_sweep_active(
    lyrics: &LyricsState,
    current_line: Option<usize>,
    playing: Option<bool>,
) -> bool {
    if playing != Some(true) {
        return false;
    }
    match (lyrics, current_line) {
        (LyricsState::Synced(lines), Some(i)) => {
            lines.get(i).is_some_and(|line| !line.words.is_empty())
        }
        _ => false,
    }
}

/// Only `Synced` has a current line to centre on; every other state renders from
/// the top. The index is doubled because `body_lines` interleaves a blank spacer
/// after every real line.
pub(super) fn current_body_line_row(app: &AppState) -> Option<usize> {
    match &app.lyrics {
        LyricsState::Synced(lines) if !lines.is_empty() => Some(app.current_line.unwrap_or(0) * 2),
        _ => None,
    }
}

/// Greedy wrap of one styled line into rows no wider than `width` terminal
/// columns, measured by display width so CJK text (two columns a character)
/// never overruns. Breaks after spaces and wide characters, mid-word only when a
/// word alone is too wide; spaces at a break are dropped. Each character keeps
/// its span's style, so a swept line wraps with its colours. A blank line is one
/// empty row, so spacers keep their height.
pub(super) fn wrap_styled(line: &Line<'static>, width: u16) -> Vec<Line<'static>> {
    use unicode_width::UnicodeWidthChar;
    let chars: Vec<(char, Style)> = line
        .spans
        .iter()
        .flat_map(|s| {
            s.content
                .chars()
                .map(move |c| (c, line.style.patch(s.style)))
        })
        .collect();
    let widths: Vec<usize> = chars.iter().map(|(c, _)| c.width().unwrap_or(0)).collect();
    let max_w = usize::from(width).max(1);

    let mut ranges = Vec::new();
    let (mut start, mut used, mut last_break) = (0usize, 0usize, None::<usize>);
    for i in 0..chars.len() {
        let c = chars[i].0;
        if used + widths[i] > max_w && i > start && c != ' ' {
            let brk = last_break.filter(|&b| b > start).unwrap_or(i);
            ranges.push((start, brk));
            start = brk;
            used = widths[start..i].iter().sum();
            last_break = None;
        }
        used += widths[i];
        if c == ' ' || widths[i] > 1 {
            last_break = Some(i + 1);
        }
    }
    if start < chars.len() {
        ranges.push((start, chars.len()));
    }

    let rows: Vec<Line<'static>> = ranges
        .into_iter()
        .filter_map(|(from, to)| {
            let from = from + chars[from..to].iter().position(|(c, _)| *c != ' ')?;
            let to = from + chars[from..to].iter().rposition(|(c, _)| *c != ' ')? + 1;
            let mut spans: Vec<Span<'static>> = Vec::new();
            let mut run = String::new();
            let mut style = chars[from].1;
            for &(c, s) in &chars[from..to] {
                if s != style && !run.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut run), style));
                }
                style = s;
                run.push(c);
            }
            spans.push(Span::styled(run, style));
            Some(Line::from(spans))
        })
        .collect();
    if rows.is_empty() {
        vec![Line::from("")]
    } else {
        rows
    }
}

#[cfg(test)]
mod wrap_styled_tests {
    use super::*;

    fn texts(rows: &[Line<'static>]) -> Vec<String> {
        rows.iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect()
    }

    #[test]
    fn fits_on_one_row() {
        assert_eq!(
            texts(&wrap_styled(&Line::from("hello there"), 20)),
            ["hello there"]
        );
    }

    #[test]
    fn wraps_at_spaces_and_drops_them() {
        assert_eq!(
            texts(&wrap_styled(&Line::from("aaaa bbbb cccc"), 9)),
            ["aaaa bbbb", "cccc"]
        );
    }

    #[test]
    fn an_overlong_word_is_split() {
        assert_eq!(
            texts(&wrap_styled(&Line::from("abcdefgh"), 3)),
            ["abc", "def", "gh"]
        );
    }

    #[test]
    fn wide_text_wraps_by_display_width() {
        let rows = wrap_styled(&Line::from("\u{591c}\u{306b}\u{99c6}\u{3051}\u{308b}"), 4);
        assert_eq!(
            texts(&rows),
            ["\u{591c}\u{306b}", "\u{99c6}\u{3051}", "\u{308b}"]
        );
        assert!(rows.iter().all(|r| r.width() <= 4));
    }

    #[test]
    fn styles_follow_their_characters_across_rows() {
        let line = Line::from(vec![
            Span::styled("sung ", Style::default().fg(ACCENT)),
            Span::styled("not yet", Style::default().fg(Color::White)),
        ]);
        let rows = wrap_styled(&line, 8);
        assert_eq!(texts(&rows), ["sung not", "yet"]);
        assert_eq!(rows[0].spans[0].style.fg, Some(ACCENT));
        assert_eq!(rows[0].spans[1].style.fg, Some(Color::White));
        assert_eq!(rows[1].spans[0].style.fg, Some(Color::White));
    }

    #[test]
    fn a_blank_line_is_one_empty_row() {
        assert_eq!(texts(&wrap_styled(&Line::from(""), 10)), [""]);
        assert_eq!(texts(&wrap_styled(&Line::from("   "), 10)), [""]);
    }
}

#[cfg(test)]
mod sweep_tests {
    use super::*;
    use crate::lyrics::WordSeg;

    fn seg(text: &str, start: f64, end: f64) -> WordSeg {
        WordSeg {
            text: text.to_string(),
            start,
            end,
        }
    }

    fn hi_there() -> Vec<WordSeg> {
        vec![seg("hi ", 1.0, 1.4), seg("there", 1.4, 2.0)]
    }

    fn run(text: &str, fill: Fill) -> (String, Fill) {
        (text.to_string(), fill)
    }

    fn joined(runs: &[(String, Fill)]) -> String {
        runs.iter().map(|(t, _)| t.as_str()).collect()
    }

    #[test]
    fn before_the_first_word_the_whole_line_is_unsung() {
        assert_eq!(
            sweep_runs(&hi_there(), 0.5),
            vec![run("hi there", Fill::Unsung)]
        );
        assert_eq!(
            sweep_runs(&hi_there(), 1.0),
            vec![run("hi there", Fill::Unsung)]
        );
    }

    #[test]
    fn after_the_last_word_the_whole_line_is_sung() {
        assert_eq!(
            sweep_runs(&hi_there(), 2.0),
            vec![run("hi there", Fill::Sung)]
        );
        assert_eq!(
            sweep_runs(&hi_there(), 60.0),
            vec![run("hi there", Fill::Sung)]
        );
    }

    #[test]
    fn inside_a_word_that_fraction_of_its_characters_is_sung() {
        // "there" is 1.4..2.0; at 1.7 it is half done: floor(0.5 * 5) = 2 chars.
        assert_eq!(
            sweep_runs(&hi_there(), 1.7),
            vec![run("hi th", Fill::Sung), run("ere", Fill::Unsung)]
        );
    }

    #[test]
    fn the_playhead_moves_smoothly_through_a_word_and_across_words() {
        let words = vec![seg("hi ", 1.0, 1.4), seg("there", 1.4, 2.0)];
        assert_eq!(sweep_playhead(&words, 0.0), Some(0.0));
        // Halfway through "hi" (2 letters): 1.0 characters in.
        let half = sweep_playhead(&words, 1.2).unwrap();
        assert!((half - 1.0).abs() < 1e-4, "{half}");
        let quarter = sweep_playhead(&words, 1.1).unwrap();
        assert!((quarter - 0.5).abs() < 1e-4, "{quarter}");
        // Between words, and after the last: whole words behind it.
        assert_eq!(sweep_playhead(&words, 1.4), Some(3.0));
        let into_there = sweep_playhead(&words, 1.7).unwrap();
        assert!((into_there - 5.5).abs() < 1e-3, "{into_there}");
        assert_eq!(sweep_playhead(&words, 9.0), Some(8.0));
    }

    #[test]
    fn the_playhead_agrees_with_the_whole_characters_sweep_runs_colours() {
        let words = vec![seg("hello ", 0.0, 1.0), seg("world", 1.0, 2.0)];
        for t in [0.1, 0.45, 0.9, 1.0, 1.3, 1.99] {
            let sung: usize = sweep_runs(&words, t)
                .iter()
                .filter(|(_, fill)| *fill == Fill::Sung)
                .map(|(text, _)| text.chars().count())
                .sum();
            let head = sweep_playhead(&words, t).unwrap();
            assert_eq!(head.floor() as usize, sung, "at {t}s the head is {head}");
        }
    }

    #[test]
    fn overlapping_words_have_no_single_playhead() {
        let words = vec![seg("lead ", 0.0, 2.0), seg("echo", 1.0, 3.0)];
        assert_eq!(sweep_playhead(&words, 1.5), None);
    }

    #[test]
    fn a_word_s_trailing_space_is_not_sung_until_the_word_is_finished() {
        let words = vec![seg("hi ", 1.0, 1.4), seg("there", 1.4, 2.0)];
        // Half through "hi": floor(0.5 * 2) = 1 char of "hi", the space still unsung.
        assert_eq!(
            sweep_runs(&words, 1.2),
            vec![run("h", Fill::Sung), run("i there", Fill::Unsung)]
        );
        // Exactly at the end of "hi ": the space is sung with it.
        assert_eq!(
            sweep_runs(&words, 1.4),
            vec![run("hi ", Fill::Sung), run("there", Fill::Unsung)]
        );
    }

    #[test]
    fn multibyte_text_is_split_on_characters_not_bytes() {
        let words = vec![seg("\u{3053}\u{3093}\u{306b}\u{3061}\u{306f}", 0.0, 1.0)];
        assert_eq!(
            sweep_runs(&words, 0.5),
            vec![
                run("\u{3053}\u{3093}", Fill::Sung),
                run("\u{306b}\u{3061}\u{306f}", Fill::Unsung)
            ]
        );
    }

    #[test]
    fn a_zero_length_word_flips_at_its_start() {
        let words = vec![seg("a ", 1.0, 1.0), seg("b", 2.0, 2.0)];
        assert_eq!(sweep_runs(&words, 0.9), vec![run("a b", Fill::Unsung)]);
        assert_eq!(
            sweep_runs(&words, 1.0),
            vec![run("a ", Fill::Sung), run("b", Fill::Unsung)]
        );
        assert_eq!(sweep_runs(&words, 2.0), vec![run("a b", Fill::Sung)]);
    }

    #[test]
    fn an_overlapping_background_vocal_sweeps_on_its_own_clock() {
        // The background starts while the lead is still going.
        let words = vec![seg("Hey ", 1.0, 1.4), seg("(Oh)", 1.1, 1.9)];
        assert_eq!(
            sweep_runs(&words, 1.5),
            vec![run("Hey (O", Fill::Sung), run("h)", Fill::Unsung)]
        );
    }

    #[test]
    fn the_runs_always_re_form_the_line_whatever_the_position() {
        let words = vec![
            seg("I ", 27.395, 27.549),
            seg("been ", 27.549, 27.74),
            seg("try", 27.74, 27.908),
            seg("na ", 27.908, 28.077),
            seg("call", 28.077, 28.96),
        ];
        let text: String = words.iter().map(|w| w.text.as_str()).collect();
        let mut pos = 26.0;
        while pos < 30.0 {
            assert_eq!(joined(&sweep_runs(&words, pos)), text, "at {pos}");
            pos += 0.037;
        }
    }

    #[test]
    fn neighbouring_runs_with_the_same_fill_are_merged() {
        let runs = sweep_runs(&hi_there(), 60.0);
        assert_eq!(runs.len(), 1);
    }

    #[test]
    fn no_words_no_runs() {
        assert!(sweep_runs(&[], 5.0).is_empty());
    }
}

#[cfg(test)]
mod sweep_active_tests {
    use super::*;
    use crate::lyrics::{LyricLine, WordSeg};
    use std::time::Duration;

    fn line(words: bool) -> LyricLine {
        LyricLine {
            timestamp: Duration::from_secs(1),
            text: "hi".to_string(),
            words: if words {
                vec![WordSeg {
                    text: "hi".to_string(),
                    start: 1.0,
                    end: 2.0,
                }]
            } else {
                Vec::new()
            },
        }
    }

    #[test]
    fn active_only_while_playing_a_line_that_has_words() {
        let lyrics = LyricsState::Synced(vec![line(true)]);
        assert!(word_sweep_active(&lyrics, Some(0), Some(true)));
    }

    #[test]
    fn paused_or_stopped_needs_no_faster_redraw() {
        let lyrics = LyricsState::Synced(vec![line(true)]);
        assert!(!word_sweep_active(&lyrics, Some(0), Some(false)));
        assert!(!word_sweep_active(&lyrics, Some(0), None));
    }

    #[test]
    fn a_line_level_sync_never_speeds_up_the_redraw() {
        let lyrics = LyricsState::Synced(vec![line(false)]);
        assert!(!word_sweep_active(&lyrics, Some(0), Some(true)));
    }

    #[test]
    fn only_the_current_line_counts() {
        let lyrics = LyricsState::Synced(vec![line(false), line(true)]);
        assert!(!word_sweep_active(&lyrics, Some(0), Some(true)));
        assert!(word_sweep_active(&lyrics, Some(1), Some(true)));
    }

    #[test]
    fn no_current_line_or_other_lyric_states_are_inactive() {
        let lyrics = LyricsState::Synced(vec![line(true)]);
        assert!(!word_sweep_active(&lyrics, None, Some(true)));
        assert!(!word_sweep_active(
            &LyricsState::Loading,
            Some(0),
            Some(true)
        ));
        assert!(!word_sweep_active(
            &LyricsState::Synced(vec![line(true)]),
            Some(9),
            Some(true)
        ));
    }
}

#[cfg(test)]
mod display_line_tests {
    use super::*;
    use crate::lyrics::romanize::RomanLine;
    use crate::lyrics::{LyricLine, WordSeg};
    use std::time::Duration;

    fn seg(text: &str) -> WordSeg {
        WordSeg {
            text: text.to_string(),
            start: 1.0,
            end: 2.0,
        }
    }

    fn native() -> LyricLine {
        LyricLine {
            timestamp: Duration::from_secs(1),
            text: "\u{541b}".to_string(),
            words: vec![seg("\u{541b}")],
        }
    }

    fn roman() -> RomanLine {
        RomanLine {
            text: "kimi".to_string(),
            words: vec![seg("kimi")],
        }
    }

    #[test]
    fn the_native_line_shows_when_romanization_is_off() {
        let (line, roman) = (native(), roman());
        assert_eq!(
            display_line(&line, Some(&roman), false),
            ("\u{541b}", &line.words[..])
        );
    }

    #[test]
    fn the_romanized_line_and_its_words_replace_it_when_on() {
        let (line, roman) = (native(), roman());
        assert_eq!(
            display_line(&line, Some(&roman), true),
            ("kimi", &roman.words[..])
        );
    }

    #[test]
    fn a_line_with_no_romanization_stays_native_even_when_on() {
        let line = native();
        assert_eq!(
            display_line(&line, None, true),
            ("\u{541b}", &line.words[..])
        );
    }

    #[test]
    fn a_romanized_line_without_re_timed_words_is_drawn_whole_not_swept() {
        // Falling back to the native words would sweep the wrong text.
        let line = native();
        let plain = RomanLine {
            text: "kimi".to_string(),
            words: Vec::new(),
        };
        let (text, words) = display_line(&line, Some(&plain), true);
        assert_eq!(text, "kimi");
        assert!(words.is_empty());
    }
}

#[cfg(test)]
mod plain_display_tests {
    use super::*;
    use crate::lyrics::romanize::RomanLine;

    fn roman(text: &str) -> Option<RomanLine> {
        Some(RomanLine {
            text: text.to_string(),
            words: Vec::new(),
        })
    }

    #[test]
    fn native_text_shows_when_romanization_is_off() {
        let r = vec![roman("kimi")];
        assert_eq!(
            plain_display_lines("\u{541b}", Some(&r), false),
            vec!["\u{541b}"]
        );
    }

    #[test]
    fn romanized_lines_replace_native_ones_when_on() {
        let r = vec![roman("kimi"), None, roman("sayonara")];
        assert_eq!(
            plain_display_lines(
                "\u{541b}\nStay\n\u{3055}\u{3088}\u{306a}\u{3089}",
                Some(&r),
                true
            ),
            vec!["kimi", "Stay", "sayonara"]
        );
    }

    #[test]
    fn blank_lines_are_kept_so_the_layout_does_not_shift() {
        let r = vec![roman("kimi"), None, roman("nani")];
        assert_eq!(
            plain_display_lines("\u{541b}\n\n\u{4f55}", Some(&r), true),
            vec!["kimi", "", "nani"]
        );
    }

    #[test]
    fn nothing_computed_yet_shows_native_text() {
        assert_eq!(plain_display_lines("a\nb", None, true), vec!["a", "b"]);
    }

    #[test]
    fn a_result_that_does_not_line_up_is_ignored_rather_than_misplaced() {
        // Defensive: entries for a different number of lines than the text has.
        let r = vec![roman("kimi")];
        assert_eq!(
            plain_display_lines("a\nb\nc", Some(&r), true),
            vec!["a", "b", "c"]
        );
    }
}

#[cfg(test)]
mod connect_state_tests {
    use super::*;
    use std::collections::HashSet;

    fn app_with(lyrics: LyricsState) -> AppState {
        let mut app = AppState::new(false, HashSet::new(), HashSet::new(), 0);
        app.lyrics = lyrics;
        app
    }

    fn text(lines: &[Line<'static>]) -> String {
        lines
            .iter()
            .flat_map(|l| l.spans.iter().map(|s| s.content.as_ref()))
            .collect()
    }

    #[test]
    fn a_dropped_session_still_says_it_is_reconnecting() {
        let shown = text(&body_lines(&app_with(LyricsState::SessionEnded)));
        assert!(shown.contains("reconnecting"));
    }
}
