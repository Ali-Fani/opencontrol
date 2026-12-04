use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::theme::{AccentPreset, ThemePreset};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiteSettings {
    pub lite_hardware_acceleration: bool,
    pub lite_close_to_tray: bool,
    pub theme_preset: ThemePreset,
    pub accent: AccentPreset,
    pub chart_refresh_fps: u32,
}

impl Default for LiteSettings {
    fn default() -> Self {
        Self {
            lite_hardware_acceleration: false,
            lite_close_to_tray: true,
            theme_preset: ThemePreset::MidnightIndigo,
            accent: AccentPreset::Indigo,
            chart_refresh_fps: 15,
        }
    }
}

pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("OpenControl"))
}

pub fn ui_settings_path() -> Option<PathBuf> {
    data_dir().map(|d| d.join("ui_settings.json"))
}

pub fn load_settings() -> LiteSettings {
    match ui_settings_path() {
        Some(path) => load_from_path(&path),
        None => LiteSettings::default(),
    }
}

pub fn load_from_path(path: &Path) -> LiteSettings {
    let Ok(raw) = fs::read_to_string(path) else {
        return LiteSettings::default();
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) else {
        return LiteSettings::default();
    };
    let lite_hardware_acceleration = map
        .get("lite_hardware_acceleration")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let lite_close_to_tray = map
        .get("lite_close_to_tray")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let theme_preset = map
        .get("theme_preset")
        .and_then(|v| v.as_str())
        .and_then(ThemePreset::from_name)
        .unwrap_or(ThemePreset::MidnightIndigo);
    let accent = map
        .get("accent")
        .and_then(|v| v.as_str())
        .and_then(AccentPreset::from_name)
        .unwrap_or_else(|| theme_preset.default_accent());
    let chart_refresh_fps = match map.get("chart_refresh_mode").and_then(|v| v.as_str()) {
        Some("powerSaver") => 1,
        Some("balanced") => 15,
        Some("smooth") => 30,
        Some("native") => 60,
        _ => 15,
    };
    LiteSettings {
        lite_hardware_acceleration,
        lite_close_to_tray,
        theme_preset,
        accent,
        chart_refresh_fps,
    }
}

pub fn save_lite_hardware_acceleration(enabled: bool) -> std::io::Result<()> {
    save_key("lite_hardware_acceleration", Value::Bool(enabled))
}

pub fn save_lite_close_to_tray(enabled: bool) -> std::io::Result<()> {
    save_key("lite_close_to_tray", Value::Bool(enabled))
}

pub fn save_theme_and_accent(preset: ThemePreset, accent: AccentPreset) -> std::io::Result<()> {
    let _ = save_key("theme_preset", Value::String(preset.name().to_string()));
    save_key("accent", Value::String(accent.name().to_string()))
}

pub fn save_chart_refresh_fps(fps: u32) -> std::io::Result<()> {
    let mode = match fps {
        1 => "powerSaver",
        15 => "balanced",
        30 => "smooth",
        _ => "native",
    };
    save_key("chart_refresh_mode", Value::String(mode.to_string()))
}

fn save_key(key: &str, value: Value) -> std::io::Result<()> {
    let Some(path) = ui_settings_path() else {
        return Ok(());
    };
    save_key_at(&path, key, value)
}

pub fn save_key_at(path: &Path, key: &str, value: Value) -> std::io::Result<()> {
    let mut map: Map<String, Value> = match fs::read_to_string(path) {
        Ok(raw) => match serde_json::from_str::<Value>(&raw) {
            Ok(Value::Object(existing)) => existing,
            _ => Map::new(),
        },
        Err(_) => Map::new(),
    };

    map.insert(key.to_string(), value);

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let serialized = serde_json::to_string_pretty(&Value::Object(map))
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;

    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, serialized.as_bytes())?;
    if fs::rename(&tmp_path, path).is_err() {
        fs::write(path, serialized.as_bytes())?;
        let _ = fs::remove_file(&tmp_path);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_returns_defaults() {
        let path =
            std::env::temp_dir().join(format!("oc_lite_missing_{}.json", std::process::id()));
        let _ = fs::remove_file(&path);
        let s = load_from_path(&path);
        assert!(!s.lite_hardware_acceleration);
        assert!(s.lite_close_to_tray);
        assert_eq!(s.theme_preset, ThemePreset::MidnightIndigo);
        assert_eq!(s.accent, AccentPreset::Indigo);
        assert_eq!(s.chart_refresh_fps, 15);
    }

    #[test]
    fn malformed_json_returns_defaults() {
        let path =
            std::env::temp_dir().join(format!("oc_lite_malformed_{}.json", std::process::id()));
        fs::write(&path, "{not valid json").unwrap();
        let s = load_from_path(&path);
        assert!(!s.lite_hardware_acceleration);
        assert_eq!(s.theme_preset, ThemePreset::MidnightIndigo);
        assert_eq!(s.chart_refresh_fps, 15);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn parses_all_themes_accents_and_tray_setting() {
        let path = std::env::temp_dir().join(format!("oc_lite_parse_{}.json", std::process::id()));
        fs::write(
            &path,
            r#"{"theme_preset":"nordFrost","accent":"cyan","lite_hardware_acceleration":true,"lite_close_to_tray":false,"chart_refresh_mode":"smooth"}"#,
        )
        .unwrap();
        let s = load_from_path(&path);
        assert!(s.lite_hardware_acceleration);
        assert!(!s.lite_close_to_tray);
        assert_eq!(s.theme_preset, ThemePreset::NordFrost);
        assert_eq!(s.accent, AccentPreset::Cyan);
        assert_eq!(s.chart_refresh_fps, 30);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn save_preserves_unrelated_flutter_keys() {
        let path =
            std::env::temp_dir().join(format!("oc_lite_preserve_{}.json", std::process::id()));
        fs::write(
            &path,
            r#"{"theme_preset":"midnightIndigo","refresh_interval_ms":1000,"chart_refresh_mode":"balanced"}"#,
        )
        .unwrap();

        save_key_at(&path, "lite_hardware_acceleration", Value::Bool(true)).unwrap();
        save_key_at(&path, "lite_close_to_tray", Value::Bool(false)).unwrap();
        let updated: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(updated["theme_preset"], "midnightIndigo");
        assert_eq!(updated["refresh_interval_ms"], 1000);
        assert_eq!(updated["lite_hardware_acceleration"], true);
        assert_eq!(updated["lite_close_to_tray"], false);
        let _ = fs::remove_file(&path);
    }
}
