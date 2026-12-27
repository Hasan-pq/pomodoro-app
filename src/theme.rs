//! Tema yönetimi: koyu/açık paletler ve sistem temasının tespiti.

use std::path::PathBuf;

use gpui::{Hsla, Rgba, hsla, rgb, rgba};

use crate::models::ThemeMode;
use crate::{Phase, SettingKind};

/// Arayüzde kullanılan tüm renkler. `Copy` olduğu için render sırasında
/// serbestçe kopyalanip closure'lara taşınabilir.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub bg: Rgba,
    pub sidebar: Rgba,
    pub panel: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub panel_border: Rgba,
    pub chip_bg: Rgba,
    pub chip_border: Rgba,
    pub hover_bg: Rgba,
    pub subtle_bg: Rgba,
    pub subtle_border: Rgba,
    pub track: Rgba,
    pub dot_off: Rgba,
    pub control_bg: Rgba,
    pub control_hover: Rgba,
    pub switch_off: Rgba,
    pub hint: Rgba,
    pub tab_bar_bg: Rgba,
    pub input_bg: Rgba,
    pub input_border: Rgba,
    pub shadow: Hsla,
    pub focus_accent: Rgba,
    pub focus_gradient_end: Rgba,
    pub short_accent: Rgba,
    pub long_accent: Rgba,
    pub interval_accent: Rgba,
    pub danger: Rgba,
}

impl Palette {
    pub fn dark() -> Self {
        Self {
            dark: true,
            bg: rgb(0x0b0e17),
            sidebar: rgb(0x10141f),
            panel: rgb(0x141927),
            text: rgb(0xf4f6fb),
            muted: rgb(0x8d97ad),
            panel_border: rgba(0xffffff0f),
            chip_bg: rgba(0xffffff0a),
            chip_border: rgba(0xffffff14),
            hover_bg: rgba(0xffffff12),
            subtle_bg: rgba(0xffffff05),
            subtle_border: rgba(0xffffff0a),
            track: rgba(0xffffff12),
            dot_off: rgba(0xffffff1f),
            control_bg: rgba(0xffffff0a),
            control_hover: rgba(0xffffff1a),
            switch_off: rgba(0xffffff24),
            hint: rgba(0xffffff55),
            tab_bar_bg: rgba(0x00000038),
            input_bg: rgb(0x0c1019),
            input_border: rgb(0x262d3f),
            shadow: hsla(0.0, 0.0, 0.0, 0.45),
            focus_accent: rgb(0xff6b6b),
            focus_gradient_end: rgb(0xff9a5c),
            short_accent: rgb(0x34d399),
            long_accent: rgb(0x60a5fa),
            interval_accent: rgb(0xa78bfa),
            danger: rgb(0xf87171),
        }
    }

    pub fn light() -> Self {
        Self {
            dark: false,
            bg: rgb(0xeef2f8),
            sidebar: rgb(0xffffff),
            panel: rgb(0xffffff),
            text: rgb(0x0f172a),
            muted: rgb(0x64748b),
            panel_border: rgba(0x0f172a0f),
            chip_bg: rgba(0x0f172a08),
            chip_border: rgba(0x0f172a12),
            hover_bg: rgba(0x0f172a0d),
            subtle_bg: rgba(0x0f172a04),
            subtle_border: rgba(0x0f172a0d),
            track: rgba(0x0f172a12),
            dot_off: rgba(0x0f172a22),
            control_bg: rgba(0x0f172a08),
            control_hover: rgba(0x0f172a13),
            switch_off: rgba(0x0f172a26),
            hint: rgba(0x0f172a66),
            tab_bar_bg: rgba(0x0f172a07),
            input_bg: rgb(0xffffff),
            input_border: rgb(0xcbd5e1),
            shadow: hsla(0.0, 0.0, 0.0, 0.1),
            focus_accent: rgb(0xe5484d),
            focus_gradient_end: rgb(0xf97316),
            short_accent: rgb(0x059669),
            long_accent: rgb(0x2563eb),
            interval_accent: rgb(0x7c3aed),
            danger: rgb(0xdc2626),
        }
    }

    /// Seçili tema moduna göre somut paleti döner (`System` için sistem tercihine bakar).
    pub fn for_mode(mode: ThemeMode, system_dark: bool) -> Self {
        match mode {
            ThemeMode::Light => Self::light(),
            ThemeMode::Dark => Self::dark(),
            ThemeMode::System => {
                if system_dark {
                    Self::dark()
                } else {
                    Self::light()
                }
            }
        }
    }

    /// Renkli (accent) zeminlerin üzerine yazılacak metin rengi.
    pub fn on_accent(&self) -> Rgba {
        if self.dark {
            rgb(0x0b0d12)
        } else {
            rgb(0xffffff)
        }
    }

    pub fn phase_accent(&self, phase: Phase) -> Rgba {
        match phase {
            Phase::Focus => self.focus_accent,
            Phase::ShortBreak => self.short_accent,
            Phase::LongBreak => self.long_accent,
        }
    }

    pub fn setting_accent(&self, kind: SettingKind) -> Rgba {
        match kind {
            SettingKind::Focus => self.focus_accent,
            SettingKind::ShortBreak => self.short_accent,
            SettingKind::LongBreak => self.long_accent,
            SettingKind::Interval => self.interval_accent,
            SettingKind::DailyGoal => self.short_accent,
        }
    }
}

/// Sistemin koyu temayı tercih edip etmediğini tespit eder.
/// GNOME/KDE gibi ortamlarda `gsettings` / `kdeglobals` üzerinden bakar;
/// anlaşılamazsa güvenli varsayılan olarak koyu temayı seçer.
pub fn system_prefers_dark() -> bool {
    if let Ok(theme) = std::env::var("GTK_THEME") {
        let theme = theme.to_lowercase();
        if theme.contains("dark") {
            return true;
        }
        if theme.contains("light") {
            return false;
        }
    }

    if let Some(output) = gsettings(&["get", "org.gnome.desktop.interface", "color-scheme"]) {
        if output.contains("prefer-dark") {
            return true;
        }
        if output.contains("prefer-light") {
            return false;
        }
    }

    if let Some(output) = gsettings(&["get", "org.gnome.desktop.interface", "gtk-theme"]) {
        let output = output.to_lowercase();
        if output.contains("dark") {
            return true;
        }
        if output.contains("light") {
            return false;
        }
    }

    if let Some(color_scheme) = kde_color_scheme() {
        let scheme = color_scheme.to_lowercase();
        if scheme.contains("dark") {
            return true;
        }
        if scheme.contains("light") {
            return false;
        }
    }

    true
}

fn gsettings(args: &[&str]) -> Option<String> {
    let output = std::process::Command::new("gsettings")
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn kde_color_scheme() -> Option<String> {
    let path: PathBuf = dirs::config_dir()?.join("kdeglobals");
    let contents = std::fs::read_to_string(path).ok()?;
    for line in contents.lines() {
        if let Some(value) = line.strip_prefix("ColorScheme=") {
            return Some(value.to_string());
        }
    }
    None
}
