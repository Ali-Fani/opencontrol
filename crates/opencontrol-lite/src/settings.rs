use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiteSettings {
    pub lite_hardware_acceleration: bool,
    pub dark_mode: bool,
}

impl Default for LiteSettings {
    fn default() -> Self {
        Self {
            lite_hardware_acceleration: false,
            dark_mode: true,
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
    let dark_mode = match map.get("theme_preset").and_then(|v| v.as_str()) {
        Some("daylightClean") => false,
        _ => true,
    };
    LiteSettings {
        lite_hardware_acceleration,
        dark_mode,
    }
}

pub fn save_lite_hardware_acceleration(enabled: bool) -> std::io::Result<()> {
    let Some(path) = ui_settings_path() else {
        return Ok(());
    };
    save_lite_hardware_acceleration_at(&path, enabled)
}

pub fn save_lite_hardware_acceleration_at(path: &Path, enabled: bool) -> std::io::Result<()> {
    let mut map: Map<String, Value> = match fs::read_to_string(path) {
        Ok(raw) => match serde_json::from_str::<Value>(&raw) {
            Ok(Value::Object(existing)) => existing,
            _ => Map::new(),
        },
        Err(_) => Map::new(),
    };

    map.insert(
        "lite_hardware_acceleration".to_string(),
        Value::Bool(enabled),
    );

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
        let path = std::env::temp_dir().join(format!(
            "oc_lite_missing_{}.json",
            std::process::id()
        ));
        let _ = fs::remove_file(&path);
        let s = load_from_path(&path);
        assert!(!s.lite_hardware_acceleration);
        assert!(s.dark_mode);
    }

    #[test]
    fn malformed_json_returns_defaults() {
        let path = std::env::temp_dir().join(format!(
            "oc_lite_malformed_{}.json",
            std::process::id()
        ));
        fs::write(&path, "{not valid json").unwrap();
        let s = load_from_path(&path);
        assert!(!s.lite_hardware_acceleration);
        assert!(s.dark_mode);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn parses_daylight_clean_and_hardware_acceleration() {
        let path = std::env::temp_dir().join(format!(
            "oc_lite_parse_{}.json",
            std::process::id()
        ));
        fs::write(
            &path,
            r#"{"theme_preset":"daylightClean","lite_hardware_acceleration":true,"chart_refresh_mode":"fps30"}"#,
        )
        .unwrap();
        let s = load_from_path(&path);
        assert!(s.lite_hardware_acceleration);
        assert!(!s.dark_mode);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn save_preserves_unrelated_flutter_keys() {
        let path = std::env::temp_dir().join(format!(
            "oc_lite_preserve_{}.json",
            std::process::id()
        ));
        fs::write(
            &path,
            r#"{"theme_preset":"midnightIndigo","refresh_interval_ms":1000,"chart_refresh_mode":"fps15"}"#,
        )
        .unwrap();

        save_lite_hardware_acceleration_at(&path, true).unwrap();
        let updated: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(updated["theme_preset"], "midnightIndigo");
        assert_eq!(updated["refresh_interval_ms"], 1000);
        assert_eq!(updated["chart_refresh_mode"], "fps15");
        assert_eq!(updated["lite_hardware_acceleration"], true);
        let _ = fs::remove_file(&path);
    }
}
