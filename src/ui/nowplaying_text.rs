//! Now-playing text helpers shared by the panel, bottom bar and Now Playing:
//! the title with its smart-shuffle marker, the "artist — title" header, the
//! "Playing from" context and the progress ratio.

use super::*;

/// The playing title, with the smart-shuffle sparkle when the track was added
/// by smart shuffle (so it is clear it is not in the playlist yet).
pub(super) fn marked_title(app: &AppState, title: &str) -> String {
    with_recommendation_marker(
        title.to_string(),
        app.current_track_uri
            .as_deref()
            .is_some_and(|u| recommended(app, u)),
    )
}

/// Marks a track smart shuffle added, as opposed to one from the playlist
/// itself. Only while smart shuffle is on, so a stale set never shows.
pub(super) fn recommended(app: &AppState, uri: &str) -> bool {
    app.smart_shuffle && librespot_connect::is_recommended(uri)
}

/// `text` with the sparkle prefix when `marked`.
pub(super) fn with_recommendation_marker(text: String, marked: bool) -> String {
    if marked {
        format!("\u{2726} {text}")
    } else {
        text
    }
}

/// "Playing from {label}" for the playlist, album or collection playback
/// started from, or `None` when there is no label (or only whitespace).
pub(super) fn playing_from(app: &AppState) -> Option<String> {
    let label = app.context_label.as_deref()?.trim();
    (!label.is_empty()).then(|| format!("Playing from {label}"))
}

pub(super) fn header(app: &AppState, max_chars: usize) -> String {
    match (&app.track_artist, &app.track_title) {
        (Some(a), Some(t)) => {
            let marked = app
                .current_track_uri
                .as_deref()
                .is_some_and(|u| recommended(app, u));
            truncate_ellipsis(
                &with_recommendation_marker(format!("{a} \u{2014} {t}"), marked),
                max_chars,
            )
        }
        // The bottom bar renders on every screen, so during a reconnect it must not say
        // "press / to search", which is only true when idle after launch.
        _ if matches!(app.lyrics, LyricsState::SessionEnded) => "reconnecting\u{2026}".to_string(),
        _ => "ready \u{2014} press / to search\u{2026}".to_string(),
    }
}

pub(super) fn progress_ratio(app: &AppState) -> f64 {
    if app.duration.is_zero() {
        return 0.0;
    }
    (app.position.as_secs_f64() / app.duration.as_secs_f64()).clamp(0.0, 1.0)
}

#[cfg(test)]
mod marker_tests {
    use super::*;

    #[test]
    fn a_recommendation_gets_the_sparkle_and_anything_else_is_untouched() {
        assert_eq!(
            with_recommendation_marker("A \u{2014} B".into(), true),
            "\u{2726} A \u{2014} B"
        );
        assert_eq!(
            with_recommendation_marker("A \u{2014} B".into(), false),
            "A \u{2014} B"
        );
    }
}
