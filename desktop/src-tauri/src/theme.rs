//! The window follows the theme chosen in Picsou, which the system knows nothing about: a member
//! who sets Picsou to dark under a light macOS kept a white title bar over a dark page.
//!
//! The page tells the shell its choice on every load and every change; the shell keeps it in the
//! data folder, so that the next launch opens in the right colours before any page has loaded.

use std::path::Path;

use serde::Deserialize;
use tauri::ipc::CapabilityBuilder;
use tauri::window::Color;
use tauri::{AppHandle, Manager, Theme};

/// Holds `light`, `dark` or `system`.
const THEME_FILE: &str = "theme";

/// The page's own background in each theme (`--background`, frontend/src/index.css): the title bar
/// shows the window's colour, so the two read as one surface.
const LIGHT_CANVAS: Color = Color(0xFF, 0xFF, 0xFF, 0xFF);
const DARK_CANVAS: Color = Color(0x1B, 0x1B, 0x1B, 0xFF);

/// Settings, Appearance: the three values the page stores (frontend/src/lib/theme.ts).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Choice {
    Light,
    Dark,
    System,
}

impl Choice {
    fn name(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }

    /// What the window is told; `None` leaves it to the system.
    fn forced(self) -> Option<Theme> {
        match self {
            Self::Light => Some(Theme::Light),
            Self::Dark => Some(Theme::Dark),
            Self::System => None,
        }
    }

    /// The last choice; the system's theme when there is none, as in the page.
    fn read(data: &Path) -> Self {
        match std::fs::read_to_string(data.join(THEME_FILE)) {
            Ok(name) if name.trim() == "light" => Self::Light,
            Ok(name) if name.trim() == "dark" => Self::Dark,
            _ => Self::System,
        }
    }

    /// Written on a change only: every page load says its theme again.
    fn write(self, data: &Path) -> std::io::Result<()> {
        if Self::read(data) == self {
            return Ok(());
        }
        std::fs::write(data.join(THEME_FILE), self.name())
    }
}

fn canvas(theme: Theme) -> Color {
    match theme {
        Theme::Dark => DARK_CANVAS,
        _ => LIGHT_CANVAS,
    }
}

/// Paints the main window in the canvas of the theme it is in: the title bar on macOS, and what
/// shows before a page paints, so that the window never flashes black or white.
pub fn paint(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let theme = window.theme().unwrap_or(Theme::Light);
        let _ = window.set_background_color(Some(canvas(theme)));
    }
}

fn apply(app: &AppHandle, choice: Choice) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_theme(choice.forced());
    }
    paint(app);
}

/// Opens the window in the theme of the last session.
pub fn restore(app: &AppHandle, data: &Path) {
    apply(app, Choice::read(data));
}

/// Runtime IPC capability for the theme command, scoped to the exact loopback port bound by
/// `supervisor::start` like the others.
pub fn capability(port: u16) -> CapabilityBuilder {
    CapabilityBuilder::new("desktop-theme")
        .local(false)
        .remote(format!("http://{}:{port}", crate::supervisor::LOOPBACK))
        .window("main")
        .permission("allow-set-desktop-theme")
}

/// Called by the page with the theme it just applied.
#[tauri::command]
pub fn set_desktop_theme(app: AppHandle, theme: Choice) -> Result<(), String> {
    apply(&app, theme);
    let data = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    theme.write(&data).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_outlives_the_session() {
        let data = std::env::temp_dir().join(format!("picsou-theme-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&data).unwrap();
        assert_eq!(Choice::read(&data), Choice::System);
        for choice in [Choice::Dark, Choice::Light, Choice::System] {
            choice.write(&data).unwrap();
            assert_eq!(Choice::read(&data), choice);
        }
        std::fs::write(data.join(THEME_FILE), "sepia").unwrap();
        assert_eq!(Choice::read(&data), Choice::System);
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn the_page_and_the_shell_name_the_themes_alike() {
        let page = include_str!("../../../frontend/src/lib/theme.ts");
        assert!(page.contains("export type Theme = 'light' | 'dark' | 'system'"));
        for choice in [Choice::Light, Choice::Dark, Choice::System] {
            let read: Choice = serde_json::from_value(choice.name().into()).unwrap();
            assert_eq!(read, choice);
        }
        assert!(serde_json::from_value::<Choice>("sepia".into()).is_err());
    }

    #[test]
    fn only_a_chosen_theme_overrides_the_system() {
        assert_eq!(Choice::System.forced(), None);
        assert_eq!(Choice::Dark.forced(), Some(Theme::Dark));
        assert_eq!(Choice::Light.forced(), Some(Theme::Light));
    }

    /// The title bar and the page are one surface only while the two colours are the same.
    #[test]
    fn the_window_has_the_colour_of_the_page() {
        /// `oklch(<lightness> 0 0)`, a grey, as the sRGB level a screen shows.
        fn level(oklch: &str) -> u8 {
            let lightness: f64 = oklch.strip_suffix(" 0 0)").unwrap().parse().unwrap();
            let linear = lightness.powi(3);
            ((1.055 * linear.powf(1.0 / 2.4) - 0.055) * 255.0).round() as u8
        }
        let css = include_str!("../../../frontend/src/index.css");
        let pages: Vec<u8> = css
            .lines()
            .filter_map(|line| line.trim().strip_prefix("--background: oklch("))
            .map(|value| level(value.trim_end_matches(';')))
            .collect();
        // `:root`, then `.dark`.
        assert_eq!(pages, [LIGHT_CANVAS.0, DARK_CANVAS.0]);
        for Color(r, g, b, _) in [LIGHT_CANVAS, DARK_CANVAS] {
            assert!(r == g && g == b);
        }
    }

    #[test]
    fn the_title_bar_shows_the_colour_of_the_window() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["app"]["windows"][0]["titleBarStyle"], "Transparent");
    }
}
