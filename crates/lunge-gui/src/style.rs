//! Presentation helpers: status colors and human-readable durations.

use eframe::egui::{Color32, Visuals};
use lunge_core::cache::SessionState;
use lunge_core::settings::Tag;
use lunge_core::time::Duration;

/// The logo's background navy, used for the header bar in both themes.
pub const BRAND_NAVY: Color32 = Color32::from_rgb(20, 27, 53);

/// Accent for a provider's sidebar header. A generic orange (deliberately
/// not AWS's brand color, so nothing implies endorsement); text on it is
/// near-black for contrast in both themes.
pub const PROVIDER_ACCENT: Color32 = Color32::from_rgb(232, 135, 48);
pub const PROVIDER_ACCENT_HOVER: Color32 = Color32::from_rgb(242, 155, 75);

/// A pop-up's background and border: a step away from the panel behind it, so
/// its edges are easy to find in either theme.
pub fn popup_fill(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(42, 45, 54)
    } else {
        Color32::WHITE
    }
}

pub fn popup_border(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(112, 120, 144)
    } else {
        Color32::from_rgb(128, 136, 156)
    }
}

/// Background of every other row in a table. egui's default stripe is too
/// faint to follow a wide row across; this is a step further from the panel
/// background in each theme, with a slight cool tint.
pub fn table_stripe(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(40, 43, 50)
    } else {
        Color32::from_rgb(234, 238, 244)
    }
}

/// Status color, tuned per theme for contrast. Always shown next to a text
/// label: color is never the only signal.
pub fn status_color(state: &SessionState, dark: bool) -> Color32 {
    let (on_dark, on_light) = match state {
        SessionState::Live { .. } => ((74, 222, 128), (21, 128, 61)),
        SessionState::Renewable { .. } => ((96, 165, 250), (29, 78, 216)),
        SessionState::Expired { .. } => ((248, 113, 113), (185, 28, 28)),
        SessionState::NotLoggedIn => ((156, 163, 175), (75, 85, 99)),
        SessionState::Unreadable(_) => ((251, 191, 36), (180, 83, 9)),
    };
    let (r, g, b) = if dark { on_dark } else { on_light };
    Color32::from_rgb(r, g, b)
}

/// An account tag's color, tuned per theme: light on dark, deep on light.
/// Always shown with the tag's name, so color is never the only signal.
pub fn tag_color(tag: Tag, dark: bool) -> Color32 {
    let (on_dark, on_light) = match tag {
        Tag::Production => ((248, 113, 113), (185, 28, 28)),
        Tag::Staging => ((251, 146, 60), (194, 65, 12)),
        Tag::Development => ((96, 165, 250), (29, 78, 216)),
        Tag::Test => ((192, 132, 252), (126, 34, 206)),
        Tag::Sandbox => ((45, 212, 191), (15, 118, 110)),
    };
    let (r, g, b) = if dark { on_dark } else { on_light };
    Color32::from_rgb(r, g, b)
}

/// A tagged row's background: the panel color tinted toward the tag, light
/// enough that the row's text keeps its contrast. It replaces the stripe.
pub fn tag_row_fill(tag: Tag, visuals: &Visuals) -> Color32 {
    let strength = if visuals.dark_mode { 0.24 } else { 0.14 };
    visuals
        .panel_fill
        .lerp_to_gamma(tag_color(tag, visuals.dark_mode), strength)
}

/// Text on a solid tag-colored badge.
pub fn tag_badge_text(dark: bool) -> Color32 {
    if dark {
        Color32::from_rgb(28, 25, 23)
    } else {
        Color32::WHITE
    }
}

pub fn success_color(dark: bool) -> Color32 {
    status_color(
        &SessionState::Live {
            expires_at: lunge_core::time::OffsetDateTime::UNIX_EPOCH,
        },
        dark,
    )
}

pub fn error_color(dark: bool) -> Color32 {
    status_color(
        &SessionState::Expired {
            expired_at: lunge_core::time::OffsetDateTime::UNIX_EPOCH,
        },
        dark,
    )
}

/// A path the way people write it: `~/…` under the home folder, except on
/// Windows, where `~` means little to most people.
pub fn display_path(path: &std::path::Path) -> String {
    if !cfg!(windows)
        && let Some(home) = std::env::home_dir()
        && let Ok(rest) = path.strip_prefix(&home)
    {
        return format!("~/{}", rest.display());
    }
    path.display().to_string()
}

/// Compact duration: "2d 4h", "7h 12m", "12m", "under a minute".
pub fn human_duration(d: Duration) -> String {
    let minutes = d.whole_minutes().max(0);
    let (days, hours, mins) = (minutes / 1440, (minutes / 60) % 24, minutes % 60);
    match (days, hours, mins) {
        (0, 0, 0) => "under a minute".into(),
        (0, 0, m) => format!("{m}m"),
        (0, h, m) => format!("{h}h {m}m"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_duration_formats() {
        assert_eq!(human_duration(Duration::seconds(30)), "under a minute");
        assert_eq!(human_duration(Duration::minutes(12)), "12m");
        assert_eq!(human_duration(Duration::minutes(7 * 60 + 12)), "7h 12m");
        assert_eq!(human_duration(Duration::hours(52)), "2d 4h");
        assert_eq!(human_duration(Duration::minutes(-5)), "under a minute");
    }
}
