use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::hardware::{FanBehavior, KbEffect, OperationMode, KB_SPEED_LEVELS};

const CONFIG_FILE_NAME: &str = "predator-lite.ini";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    pub ac_mode: Option<OperationMode>,
    pub dc_mode: Option<OperationMode>,
    pub fan_mode: Option<FanBehavior>,
    pub cpu_fan_pct: u8,
    pub gpu_fan_pct: u8,
    pub kb_effect: Option<KbEffect>,
    pub kb_brightness: u8,
    pub kb_color: Option<[u8; 3]>,
    pub kb_speed: Option<u8>,
    pub restore_on_start: bool,
    pub restore_on_wake: bool,
    pub auto_switch_ac_dc: bool,
    pub hotkey_ctrl_alt_p: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            ac_mode: None,
            dc_mode: None,
            fan_mode: None,
            cpu_fan_pct: 60,
            gpu_fan_pct: 60,
            kb_effect: None,
            kb_brightness: 100,
            kb_color: None,
            kb_speed: None,
            restore_on_start: true,
            restore_on_wake: true,
            auto_switch_ac_dc: true,
            hotkey_ctrl_alt_p: true,
        }
    }
}

impl AppConfig {
    pub fn load() -> Self {
        let path = resolve_config_path();
        if let Ok(text) = fs::read_to_string(&path) {
            return Self::parse_ini(&text);
        }

        // If installed under Program Files and a portable INI sits next to the exe,
        // import it seamlessly on first load.
        if let Some(portable_path) = exe_dir_config_path() {
            if portable_path != path {
                if let Ok(text) = fs::read_to_string(&portable_path) {
                    return Self::parse_ini(&text);
                }
            }
        }

        Self::default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = resolve_config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, self.to_ini())
    }

    pub fn has_saved_profile(&self) -> bool {
        self.ac_mode.is_some()
            || self.dc_mode.is_some()
            || self.fan_mode.is_some()
            || self.kb_effect.is_some()
    }

    pub fn parse_ini(text: &str) -> Self {
        let mut cfg = Self::default();
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') || line.starts_with('[') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            match key.as_str() {
                "ac_mode" => cfg.ac_mode = OperationMode::parse(val),
                "dc_mode" => cfg.dc_mode = OperationMode::parse(val),
                "fan_mode" => cfg.fan_mode = FanBehavior::parse(val),
                "cpu_fan_pct" => {
                    if let Ok(p) = val.parse::<u8>() {
                        cfg.cpu_fan_pct = p.min(100);
                    }
                }
                "gpu_fan_pct" => {
                    if let Ok(p) = val.parse::<u8>() {
                        cfg.gpu_fan_pct = p.min(100);
                    }
                }
                "kb_effect" => cfg.kb_effect = KbEffect::parse(val),
                "kb_brightness" => {
                    if let Ok(b) = val.parse::<u8>() {
                        cfg.kb_brightness = b.min(100);
                    }
                }
                "kb_color" => {
                    if let Some(rgb) = parse_hex_rgb(val) {
                        cfg.kb_color = Some(rgb);
                    }
                }
                "kb_speed" => {
                    if let Ok(speed) = val.parse::<u8>() {
                        if KB_SPEED_LEVELS.contains(&speed) {
                            cfg.kb_speed = Some(speed);
                        }
                    }
                }
                "restore_on_start" => {
                    if let Some(b) = parse_bool(val) {
                        cfg.restore_on_start = b;
                    }
                }
                "restore_on_wake" => {
                    if let Some(b) = parse_bool(val) {
                        cfg.restore_on_wake = b;
                    }
                }
                "auto_switch_ac_dc" => {
                    if let Some(b) = parse_bool(val) {
                        cfg.auto_switch_ac_dc = b;
                    }
                }
                "hotkey_ctrl_alt_p" => {
                    if let Some(b) = parse_bool(val) {
                        cfg.hotkey_ctrl_alt_p = b;
                    }
                }
                _ => {}
            }
        }
        cfg
    }

    pub fn to_ini(&self) -> String {
        let mut out = String::from("# Predator Lite (PHN16-71) configuration\n");
        if let Some(m) = self.ac_mode {
            out.push_str(&format!("ac_mode={}\n", m.as_config_str()));
        }
        if let Some(m) = self.dc_mode {
            out.push_str(&format!("dc_mode={}\n", m.as_config_str()));
        }
        if let Some(f) = self.fan_mode {
            out.push_str(&format!("fan_mode={}\n", f.as_config_str()));
        }
        out.push_str(&format!("cpu_fan_pct={}\n", self.cpu_fan_pct.min(100)));
        out.push_str(&format!("gpu_fan_pct={}\n", self.gpu_fan_pct.min(100)));
        if let Some(eff) = self.kb_effect {
            out.push_str(&format!("kb_effect={}\n", eff.as_config_str()));
        }
        out.push_str(&format!("kb_brightness={}\n", self.kb_brightness.min(100)));
        if let Some([r, g, b]) = self.kb_color {
            out.push_str(&format!("kb_color={r:02X}{g:02X}{b:02X}\n"));
        }
        if let Some(speed) = self.kb_speed {
            out.push_str(&format!("kb_speed={speed}\n"));
        }
        out.push_str(&format!("restore_on_start={}\n", self.restore_on_start));
        out.push_str(&format!("restore_on_wake={}\n", self.restore_on_wake));
        out.push_str(&format!("auto_switch_ac_dc={}\n", self.auto_switch_ac_dc));
        out.push_str(&format!("hotkey_ctrl_alt_p={}\n", self.hotkey_ctrl_alt_p));
        out
    }
}

fn parse_bool(s: &str) -> Option<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn parse_hex_rgb(s: &str) -> Option<[u8; 3]> {
    let hex = s.trim().trim_start_matches('#');
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

fn exe_dir_config_path() -> Option<PathBuf> {
    env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(CONFIG_FILE_NAME)))
}

fn is_under_dir(path: &Path, root_env: &str) -> bool {
    let Some(root) = env::var_os(root_env) else {
        return false;
    };
    let p_norm = path.to_string_lossy().to_ascii_lowercase();
    let r_norm = Path::new(&root)
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase();
    !r_norm.is_empty()
        && (p_norm == r_norm
            || p_norm.starts_with(&(r_norm.clone() + "\\"))
            || p_norm.starts_with(&(r_norm + "/")))
}

pub fn resolve_config_path() -> PathBuf {
    if let Ok(exe_path) = env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            let system_installed = is_under_dir(exe_dir, "ProgramFiles")
                || is_under_dir(exe_dir, "ProgramFiles(x86)")
                || is_under_dir(exe_dir, "SystemRoot");
            if !system_installed {
                return exe_dir.join(CONFIG_FILE_NAME);
            }
        }
    }

    if let Some(prog_data) = env::var_os("ProgramData") {
        return PathBuf::from(prog_data)
            .join("PredatorLite")
            .join(CONFIG_FILE_NAME);
    }

    exe_dir_config_path().unwrap_or_else(|| PathBuf::from(CONFIG_FILE_NAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_round_trip() {
        let cfg = AppConfig::default();
        let ini = cfg.to_ini();
        let parsed = AppConfig::parse_ini(&ini);
        assert_eq!(cfg, parsed);
    }

    #[test]
    fn full_profile_round_trip() {
        let cfg = AppConfig {
            ac_mode: Some(OperationMode::Turbo),
            dc_mode: Some(OperationMode::Eco),
            fan_mode: Some(FanBehavior::Custom),
            cpu_fan_pct: 75,
            gpu_fan_pct: 80,
            kb_effect: Some(KbEffect::Wave),
            kb_brightness: 70,
            kb_color: Some([0, 212, 255]),
            kb_speed: Some(8),
            restore_on_start: true,
            restore_on_wake: false,
            auto_switch_ac_dc: false,
            hotkey_ctrl_alt_p: true,
        };
        let ini = cfg.to_ini();
        let parsed = AppConfig::parse_ini(&ini);
        assert_eq!(cfg, parsed);
    }

    #[test]
    fn parse_clamps_and_ignores_unknown_lines() {
        let raw = "\
            # comment\n\
            ; semicolon comment\n\
            [Section]\n\
            unknown_key = foo\n\
            ac_mode = performance\n\
            dc_mode = balanced\n\
            fan_mode = max\n\
            cpu_fan_pct = 250\n\
            gpu_fan_pct = invalid\n\
            restore_on_start = false\n\
            auto_switch_ac_dc = 0\n\
        ";
        let parsed = AppConfig::parse_ini(raw);
        assert_eq!(parsed.ac_mode, Some(OperationMode::Performance));
        assert_eq!(parsed.dc_mode, Some(OperationMode::Balanced));
        assert_eq!(parsed.fan_mode, Some(FanBehavior::Max));
        assert_eq!(parsed.cpu_fan_pct, 100);
        assert_eq!(parsed.gpu_fan_pct, 60);
        assert!(!parsed.restore_on_start);
        assert!(parsed.restore_on_wake);
        assert!(!parsed.auto_switch_ac_dc);
    }

    #[test]
    fn empty_input_returns_defaults() {
        assert_eq!(AppConfig::parse_ini(""), AppConfig::default());
    }

    #[test]
    fn kb_lighting_config_round_trip_and_invalid_hex() {
        let ini = "kb_effect=breathing\nkb_brightness=180\nkb_color=#ff2e43\n";
        let parsed = AppConfig::parse_ini(ini);
        assert_eq!(parsed.kb_effect, Some(KbEffect::Breathing));
        assert_eq!(parsed.kb_brightness, 100);
        assert_eq!(parsed.kb_color, Some([0xFF, 0x2E, 0x43]));
        assert_eq!(parsed.kb_speed, None);
        assert!(parsed.has_saved_profile());

        let bad = AppConfig::parse_ini("kb_effect=unknown\nkb_color=zzzzzz\nkb_speed=10\n");
        assert_eq!(bad.kb_effect, None);
        assert_eq!(bad.kb_color, None);
        assert_eq!(bad.kb_speed, None);
    }
}
