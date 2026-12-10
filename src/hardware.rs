use std::ffi::c_void;
use std::mem::size_of;

use windows::core::{Error, HRESULT, Result};
use windows::Win32::UI::Accessibility::{STICKYKEYS, STICKYKEYS_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETSTICKYKEYS, SPI_SETSTICKYKEYS, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE,
    SystemParametersInfoW,
};

use crate::wmi::WmiClient;

const SKF_STICKYKEYSON_FLAG: u32 = 0x0000_0001;
const SKF_HOTKEYACTIVE_FLAG: u32 = 0x0000_0004;
const SKF_TOGGLE_MASK: u32 = SKF_STICKYKEYSON_FLAG | SKF_HOTKEYACTIVE_FLAG;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum OperationMode {
    Quiet = 0x00,
    Balanced = 0x01,
    Performance = 0x04,
    Turbo = 0x05,
    Eco = 0x06,
}

impl OperationMode {
    pub fn from_wire(val: u8) -> Option<Self> {
        match val {
            0x00 => Some(Self::Quiet),
            0x01 => Some(Self::Balanced),
            0x04 => Some(Self::Performance),
            0x05 => Some(Self::Turbo),
            0x06 => Some(Self::Eco),
            _ => None,
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "quiet" => Some(Self::Quiet),
            "balanced" | "default" => Some(Self::Balanced),
            "performance" | "extreme" => Some(Self::Performance),
            "turbo" => Some(Self::Turbo),
            "eco" => Some(Self::Eco),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Quiet => "Quiet",
            Self::Balanced => "Balanced",
            Self::Performance => "Performance",
            Self::Turbo => "Turbo",
            Self::Eco => "Eco",
        }
    }

    pub fn as_config_str(self) -> &'static str {
        match self {
            Self::Quiet => "quiet",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
            Self::Turbo => "turbo",
            Self::Eco => "eco",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerState {
    pub ac_online: bool,
    pub battery_boost: bool,
}

impl PowerState {
    pub fn allowed_modes(self, cap_mask: u8) -> Vec<OperationMode> {
        let candidates: &[OperationMode] = if self.ac_online && self.battery_boost {
            &[
                OperationMode::Quiet,
                OperationMode::Balanced,
                OperationMode::Performance,
                OperationMode::Turbo,
            ]
        } else if self.ac_online {
            &[OperationMode::Quiet, OperationMode::Balanced]
        } else {
            &[OperationMode::Eco, OperationMode::Balanced]
        };

        candidates
            .iter()
            .copied()
            .filter(|&m| (cap_mask & (1u8 << (m as u8))) != 0)
            .collect()
    }

    pub fn next_mode(self, current: OperationMode, cap_mask: u8) -> OperationMode {
        let allowed = self.allowed_modes(cap_mask);
        if allowed.is_empty() {
            return OperationMode::Balanced;
        }
        match allowed.iter().position(|&m| m == current) {
            Some(idx) => allowed[(idx + 1) % allowed.len()],
            None => allowed[0],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FanBehavior {
    Auto = 1,
    Max = 2,
    Custom = 3,
}

impl FanBehavior {
    pub fn from_bits(bits: u8) -> Option<Self> {
        match bits & 0x03 {
            1 => Some(Self::Auto),
            2 => Some(Self::Max),
            3 => Some(Self::Custom),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Max => "Max",
            Self::Custom => "Custom",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "max" => Some(Self::Max),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }

    pub fn as_config_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Max => "max",
            Self::Custom => "custom",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FanState {
    pub cpu_behavior: FanBehavior,
    pub gpu_behavior: FanBehavior,
    pub cpu_custom_pct: u8,
    pub gpu_custom_pct: u8,
    pub cpu_rpm: u16,
    pub gpu_rpm: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum GpuMode {
    Optimus = 1,
    NvidiaGpuOnly = 2,
    AutomaticSelect = 3,
}

impl GpuMode {
    pub fn from_wire(val: u8) -> Option<Self> {
        match val {
            1 => Some(Self::Optimus),
            2 => Some(Self::NvidiaGpuOnly),
            3 => Some(Self::AutomaticSelect),
            _ => None,
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "optimus" => Some(Self::Optimus),
            "dgpu" | "nvidia" | "nvidia-only" => Some(Self::NvidiaGpuOnly),
            "auto" | "automatic" | "automatic-select" => Some(Self::AutomaticSelect),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Optimus => "Optimus",
            Self::NvidiaGpuOnly => "NVIDIA GPU Only",
            Self::AutomaticSelect => "Automatic Select",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsbChargingState {
    pub enabled: bool,
    pub cutoff_pct: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryLimitState {
    pub supported: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PersonalSettings {
    pub battery_limit_80: BatteryLimitState,
    pub usb_charging: UsbChargingState,
    pub boot_sound: bool,
    pub kb_backlight_30s: bool,
    pub kb_brightness: u8,
    pub gpu_mode: GpuMode,
    pub gpu_mode_cap: u8,
    pub sticky_keys: bool,
    pub lcd_overdrive_supported: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum KbEffect {
    Static = 0,
    Breathing = 1,
    Neon = 2,
    Wave = 3,
    Shifting = 4,
    Zoom = 5,
    Meteor = 6,
    Twinkling = 7,
}

impl KbEffect {
    pub fn from_wire(val: u8) -> Option<Self> {
        match val {
            0 => Some(Self::Static),
            1 => Some(Self::Breathing),
            2 => Some(Self::Neon),
            3 => Some(Self::Wave),
            4 => Some(Self::Shifting),
            5 => Some(Self::Zoom),
            6 => Some(Self::Meteor),
            7 => Some(Self::Twinkling),
            _ => None,
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "static" => Some(Self::Static),
            "breathing" | "breath" => Some(Self::Breathing),
            "neon" => Some(Self::Neon),
            "wave" => Some(Self::Wave),
            "shifting" => Some(Self::Shifting),
            "zoom" => Some(Self::Zoom),
            "meteor" => Some(Self::Meteor),
            "twinkling" | "twinkle" => Some(Self::Twinkling),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Static => "Static",
            Self::Breathing => "Breathing",
            Self::Neon => "Neon",
            Self::Wave => "Wave",
            Self::Shifting => "Shifting",
            Self::Zoom => "Zoom",
            Self::Meteor => "Meteor",
            Self::Twinkling => "Twinkling",
        }
    }

    pub fn as_config_str(self) -> &'static str {
        match self {
            Self::Static => "static",
            Self::Breathing => "breathing",
            Self::Neon => "neon",
            Self::Wave => "wave",
            Self::Shifting => "shifting",
            Self::Zoom => "zoom",
            Self::Meteor => "meteor",
            Self::Twinkling => "twinkling",
        }
    }

    pub fn uses_color(self) -> bool {
        !matches!(self, Self::Neon | Self::Wave)
    }

    pub fn uses_speed(self) -> bool {
        !matches!(self, Self::Static | Self::Breathing)
    }
}

pub const KB_SPEED_LEVELS: std::ops::RangeInclusive<u8> = 1..=9;
pub const KB_DEFAULT_SPEED: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KbLightingState {
    pub effect: KbEffect,
    pub speed: u8,
    pub brightness: u8,
    pub direction: u8,
    pub color: [u8; 3],
}

impl KbLightingState {
    pub fn animation_speed(self) -> Option<u8> {
        (self.effect.uses_speed() && KB_SPEED_LEVELS.contains(&self.speed)).then_some(self.speed)
    }
}

impl Default for KbLightingState {
    fn default() -> Self {
        Self {
            effect: KbEffect::Static,
            speed: KB_DEFAULT_SPEED,
            brightness: 100,
            direction: 2,
            color: [0, 212, 255],
        }
    }
}

pub const KB_COLOR_PRESETS: [(&str, [u8; 3]); 6] = [
    ("Cyan", [0, 212, 255]),
    ("Blue", [41, 121, 255]),
    ("Red", [255, 46, 67]),
    ("Green", [0, 230, 118]),
    ("Amber", [255, 179, 0]),
    ("White", [240, 244, 248]),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HardwareSnapshot {
    pub mode_cap: u8,
    pub mode: OperationMode,
    pub power: PowerState,
    pub fan: FanState,
    pub kb_lighting: Option<KbLightingState>,
    pub settings: PersonalSettings,
}

pub struct PredatorController {
    wmi: WmiClient,
}

impl PredatorController {
    pub fn connect() -> Result<Self> {
        Ok(Self {
            wmi: WmiClient::connect()?,
        })
    }

    pub fn read_snapshot(&self) -> Result<HardwareSnapshot> {
        let mode_cap = self.get_mode_capability()?;
        let mode = self.get_mode()?;
        let power = self.get_power_state()?;
        let fan = self.get_fan_state()?;
        let battery_limit_80 = self.get_battery_limit_80()?;
        let usb_charging = self.get_usb_charging()?;
        let boot_sound = self.get_boot_sound()?;
        let (kb_backlight_30s, kb_brightness) = self.get_kb_backlight_30s()?;
        let gpu_mode = self.get_gpu_mode()?;
        let gpu_mode_cap = self.get_gpu_mode_cap()?;
        let sticky_keys = Self::get_sticky_keys()?;
        let lcd_overdrive_supported = self.get_lcd_overdrive_supported();
        let kb_lighting = self.get_kb_lighting().ok();

        Ok(HardwareSnapshot {
            mode_cap,
            mode,
            power,
            fan,
            kb_lighting,
            settings: PersonalSettings {
                battery_limit_80,
                usb_charging,
                boot_sound,
                kb_backlight_30s,
                kb_brightness,
                gpu_mode,
                gpu_mode_cap,
                sticky_keys,
                lcd_overdrive_supported,
            },
        })
    }

    pub fn get_mode_capability(&self) -> Result<u8> {
        let out = self.wmi.exec_gaming_get("GetGamingMiscSetting", 0x0A)?;
        check_status_u64("GetGamingMiscSetting(0x0A)", out)?;
        Ok(((out >> 8) & 0xFF) as u8)
    }

    pub fn get_mode(&self) -> Result<OperationMode> {
        let out = self.wmi.exec_gaming_get("GetGamingMiscSetting", 0x0B)?;
        check_status_u64("GetGamingMiscSetting(0x0B)", out)?;
        let raw = ((out >> 8) & 0xFF) as u8;
        OperationMode::from_wire(raw).ok_or_else(|| {
            Error::new(HRESULT(-1), format!("Unknown OperationMode wire id: 0x{raw:02X}"))
        })
    }

    pub fn get_power_state(&self) -> Result<PowerState> {
        let ac_out = self.wmi.exec_apge_get(0x0A)?;
        check_status_u64("APGeAction::GetFunction(0x0A)", ac_out)?;
        let ac_online = ((ac_out >> 8) & 0x01) != 0;

        let boost_out = self.wmi.exec_gaming_get("GetGamingSysInfo", 0x0002)?;
        check_status_u64("GetGamingSysInfo(0x0002)", boost_out)?;
        let battery_boost = ((boost_out >> 40) & 0xFF) == 1;

        Ok(PowerState {
            ac_online,
            battery_boost,
        })
    }

    pub fn set_mode(&self, mode: OperationMode) -> Result<()> {
        let cap = self.get_mode_capability()?;
        let power = self.get_power_state()?;
        let allowed = power.allowed_modes(cap);
        if !allowed.contains(&mode) {
            let allowed_names: Vec<&str> = allowed.iter().map(|m| m.display_name()).collect();
            return Err(Error::new(
                HRESULT(-1),
                format!(
                    "Mode {} is not valid for the current power state (AC={}, BatteryBoost={}). Allowed: {}",
                    mode.display_name(),
                    power.ac_online,
                    power.battery_boost,
                    allowed_names.join(", ")
                ),
            ));
        }
        let input = ((mode as u64) << 8) | 0x0B;
        let out = self.wmi.exec_gaming_set("SetGamingMiscSetting", input)?;
        check_status_u32("SetGamingMiscSetting(mode)", out)?;
        let _ = self.sync_turbo_button_led(mode);
        Ok(())
    }

    fn sync_turbo_button_led(&self, mode: OperationMode) -> Result<()> {
        let fan_out = self.wmi.exec_gaming_get("GetGamingFanBehavior", 0x0009)?;
        if (fan_out & 0xFF) != 0 {
            return Ok(());
        }
        let cpu_max = ((fan_out >> 8) & 0x03) == 2;
        let gpu_max = ((fan_out >> 14) & 0x03) == 2;

        if mode == OperationMode::Turbo && cpu_max && gpu_max {
            let _ = self.wmi.exec_gaming_set("SetGamingLEDBehavior", 0x10001);
            let _ = self.wmi.exec_gaming_set("SetGamingMiscSetting", 0x0101);
        } else if let Ok(led_out) = self.wmi.exec_gaming_get("GetGamingLEDBehavior", 0x0001) {
            if (led_out & 0xFF) == 0 && (((led_out >> 8) & 0x03) == 1) {
                let _ = self.wmi.exec_gaming_set("SetGamingLEDBehavior", 0x00001);
                let _ = self.wmi.exec_gaming_set("SetGamingMiscSetting", 0x0001);
            }
        }
        Ok(())
    }

    pub fn get_fan_state(&self) -> Result<FanState> {
        let fb = self.wmi.exec_gaming_get("GetGamingFanBehavior", 0x0009)?;
        check_status_u64("GetGamingFanBehavior(0x0009)", fb)?;
        let cpu_behavior = FanBehavior::from_bits(((fb >> 8) & 0x03) as u8).ok_or_else(|| {
            Error::new(HRESULT(-1), format!("Invalid CPU fan behavior bits in 0x{fb:X}"))
        })?;
        let gpu_behavior = FanBehavior::from_bits(((fb >> 14) & 0x03) as u8).ok_or_else(|| {
            Error::new(HRESULT(-1), format!("Invalid GPU fan behavior bits in 0x{fb:X}"))
        })?;

        let cpu_spd = self.wmi.exec_gaming_get("GetGamingFanSpeed", 1)?;
        check_status_u64("GetGamingFanSpeed(1)", cpu_spd)?;
        let gpu_spd = self.wmi.exec_gaming_get("GetGamingFanSpeed", 4)?;
        check_status_u64("GetGamingFanSpeed(4)", gpu_spd)?;

        let cpu_rpm_raw = self.wmi.exec_gaming_get("GetGamingSysInfo", 0x0201)?;
        check_status_u64("GetGamingSysInfo(0x0201)", cpu_rpm_raw)?;
        let gpu_rpm_raw = self.wmi.exec_gaming_get("GetGamingSysInfo", 0x0601)?;
        check_status_u64("GetGamingSysInfo(0x0601)", gpu_rpm_raw)?;

        Ok(FanState {
            cpu_behavior,
            gpu_behavior,
            cpu_custom_pct: ((cpu_spd >> 8) & 0xFF) as u8,
            gpu_custom_pct: ((gpu_spd >> 8) & 0xFF) as u8,
            cpu_rpm: ((cpu_rpm_raw >> 8) & 0xFFFF) as u16,
            gpu_rpm: ((gpu_rpm_raw >> 8) & 0xFFFF) as u16,
        })
    }

    pub fn set_fan_auto(&self) -> Result<()> {
        let out = self.wmi.exec_gaming_set("SetGamingFanBehavior", 0x0041_0009)?;
        check_status_u32("SetGamingFanBehavior(Auto)", out)?;
        if let Ok(mode) = self.get_mode() {
            let _ = self.sync_turbo_button_led(mode);
        }
        Ok(())
    }

    pub fn set_fan_max(&self) -> Result<()> {
        let out = self.wmi.exec_gaming_set("SetGamingFanBehavior", 0x0082_0009)?;
        check_status_u32("SetGamingFanBehavior(Max)", out)?;
        if let Ok(mode) = self.get_mode() {
            let _ = self.sync_turbo_button_led(mode);
        }
        Ok(())
    }

    pub fn set_fan_custom(&self, cpu_pct: Option<u8>, gpu_pct: Option<u8>) -> Result<()> {
        let cpu_mode: u64 = if cpu_pct.is_some() { 3 } else { 1 };
        let gpu_mode: u64 = if gpu_pct.is_some() { 3 } else { 1 };
        let mode_bits = cpu_mode | (gpu_mode << 6);
        let behavior_in = (mode_bits << 16) | 0x0009;

        // AcerAgentService always sets FanBehavior before FanSpeed.
        let out = self.wmi.exec_gaming_set("SetGamingFanBehavior", behavior_in)?;
        check_status_u32("SetGamingFanBehavior(Custom)", out)?;

        if let Some(pct) = cpu_pct {
            let clamped = pct.min(100) as u64;
            let spd_out = self
                .wmi
                .exec_gaming_set("SetGamingFanSpeed", (clamped << 8) | 1)?;
            check_status_u32("SetGamingFanSpeed(CPU)", spd_out)?;
        }
        if let Some(pct) = gpu_pct {
            let clamped = pct.min(100) as u64;
            let spd_out = self
                .wmi
                .exec_gaming_set("SetGamingFanSpeed", (clamped << 8) | 4)?;
            check_status_u32("SetGamingFanSpeed(GPU)", spd_out)?;
        }
        if let Ok(mode) = self.get_mode() {
            let _ = self.sync_turbo_button_led(mode);
        }
        Ok(())
    }

    pub fn get_battery_limit_80(&self) -> Result<BatteryLimitState> {
        let (list, status, ret) = self.wmi.get_battery_health_status()?;
        if ret.first().copied().unwrap_or(1) != 0 {
            return Err(Error::new(
                HRESULT(-1),
                format!("GetBatteryHealthControlStatus returned error: {ret:?}"),
            ));
        }
        Ok(BatteryLimitState {
            supported: (list & 0x01) != 0,
            enabled: status.first().copied().unwrap_or(0) != 0,
        })
    }

    pub fn set_battery_limit_80(&self, enable: bool) -> Result<()> {
        let ret = self.wmi.set_battery_health_control(1, u8::from(enable))?;
        if ret != 0 {
            return Err(Error::new(
                HRESULT(-1),
                format!("SetBatteryHealthControl failed: uReturn=0x{ret:04X}"),
            ));
        }
        Ok(())
    }

    pub fn get_usb_charging(&self) -> Result<UsbChargingState> {
        let out = self.wmi.exec_apge_get(0x04)?;
        check_status_u64("APGeAction::GetFunction(0x04)", out)?;
        let flag = ((out >> 8) & 0xFF) as u8;
        let cutoff_pct = ((out >> 16) & 0xFF) as u8;
        Ok(UsbChargingState {
            enabled: flag == 0x0F,
            cutoff_pct,
        })
    }

    pub fn set_usb_charging(&self, enable: bool, cutoff_pct: Option<u8>) -> Result<()> {
        let pct = match cutoff_pct {
            Some(p) => p,
            None => self.get_usb_charging().map(|s| s.cutoff_pct).unwrap_or(30),
        };
        if !matches!(pct, 10 | 20 | 30) {
            return Err(Error::new(
                HRESULT(-1),
                format!("USB charging cutoff must be 10, 20 or 30 (got {pct})"),
            ));
        }
        let flag: u64 = if enable { 0x0F } else { 0x1F };
        let input = ((pct as u64) << 16) | (flag << 8) | 0x04;
        let out = self.wmi.exec_apge_set(input)?;
        check_status_u32("APGeAction::SetFunction(USBCharge)", out)
    }

    pub fn get_boot_sound(&self) -> Result<bool> {
        let out = self.wmi.exec_gaming_get("GetGamingMiscSetting", 0x06)?;
        check_status_u64("GetGamingMiscSetting(0x06)", out)?;
        Ok(((out >> 8) & 0xFF) != 0)
    }

    pub fn set_boot_sound(&self, enable: bool) -> Result<()> {
        let input = if enable { 0x0106 } else { 0x0006 };
        let out = self.wmi.exec_gaming_set("SetGamingMiscSetting", input)?;
        check_status_u32("SetGamingMiscSetting(BootSound)", out)
    }

    pub fn get_kb_backlight_30s(&self) -> Result<(bool, u8)> {
        let out = self.wmi.exec_apge_get(0x0008_8401)?;
        check_status_u64("APGeAction::GetFunction(0x00088401)", out)?;
        let brightness = ((out >> 32) & 0xFF) as u8;
        let timeout_flag = ((out >> 40) & 0xFF) as u8;
        Ok((timeout_flag == 0x1E, brightness))
    }

    pub fn set_kb_backlight_30s(&self, enable: bool) -> Result<()> {
        let brightness = self
            .get_kb_backlight_30s()
            .map(|(_, b)| b)
            .unwrap_or(0x64);
        let timeout_bits: u64 = if enable { 0x1E00 } else { 0x0000 };
        let input = ((timeout_bits | (brightness as u64)) << 32) | 0x0008_8402;
        let out = self.wmi.exec_apge_set(input)?;
        check_status_u32("APGeAction::SetFunction(KB30s)", out)
    }

    pub fn get_kb_lighting(&self) -> Result<KbLightingState> {
        let (ret, bytes) = self.wmi.exec_gaming_get_bytes("GetGamingKBBacklight", 1)?;
        if ret != 0 || bytes.len() < 8 {
            return Err(Error::new(
                HRESULT(-1),
                format!(
                    "GetGamingKBBacklight failed: gmReturn=0x{ret:02X}, len={}",
                    bytes.len()
                ),
            ));
        }
        let effect = KbEffect::from_wire(bytes[0]).unwrap_or(KbEffect::Static);
        let speed = bytes[1];
        let brightness = bytes[2].min(100);
        let direction = bytes[4];
        let mut color = [bytes[5], bytes[6], bytes[7]];

        if effect == KbEffect::Static && color == [0, 0, 0] && brightness > 0 {
            if let Ok(z1) = self.wmi.exec_gaming_get("GetGamingRgbKb", 1) {
                if (z1 & 0xFF) == 0 {
                    let r = ((z1 >> 8) & 0xFF) as u8;
                    let g = ((z1 >> 16) & 0xFF) as u8;
                    let b = ((z1 >> 24) & 0xFF) as u8;
                    if [r, g, b] != [0, 0, 0] {
                        color = [r, g, b];
                    }
                }
            }
        }

        Ok(KbLightingState {
            effect,
            speed,
            brightness,
            direction,
            color,
        })
    }

    pub fn set_kb_lighting(&self, state: KbLightingState) -> Result<()> {
        let brightness = state.brightness.min(100);
        let speed = if state.effect.uses_speed() {
            state
                .speed
                .clamp(*KB_SPEED_LEVELS.start(), *KB_SPEED_LEVELS.end())
        } else {
            0
        };
        let dir = match (state.effect, state.direction) {
            (KbEffect::Wave | KbEffect::Shifting, d @ (1 | 2)) => d,
            (KbEffect::Wave | KbEffect::Shifting, _) => 2,
            _ => 0,
        };
        let [r, g, b] = if state.effect.uses_color() {
            state.color
        } else {
            [0, 0, 0]
        };

        let payload = [
            state.effect as u8,
            speed,
            brightness,
            0,
            dir,
            r,
            g,
            b,
            3,
            1,
            0,
            0,
            0,
            0,
            0,
            0,
        ];
        let out = self
            .wmi
            .exec_gaming_set_bytes("SetGamingKBBacklight", &payload)?;
        check_status_u32("SetGamingKBBacklight", out)?;

        if state.effect == KbEffect::Static && brightness > 0 {
            for zone in [1u64, 2, 4, 8] {
                let arg = ((b as u64) << 24) | ((g as u64) << 16) | ((r as u64) << 8) | zone;
                let z_out = self.wmi.exec_gaming_set("SetGamingRgbKb", arg)?;
                check_status_u32("SetGamingRgbKb", z_out)?;
            }
        }
        Ok(())
    }

    pub fn get_gpu_mode_cap(&self) -> Result<u8> {
        let out = self.wmi.exec_gaming_get("GetGamingMiscSetting", 0x09)?;
        check_status_u64("GetGamingMiscSetting(0x09)", out)?;
        Ok(((out >> 8) & 0xFF) as u8)
    }

    pub fn get_gpu_mode(&self) -> Result<GpuMode> {
        let out = self.wmi.exec_gaming_get("GetGamingMiscSetting", 0x02)?;
        check_status_u64("GetGamingMiscSetting(0x02)", out)?;
        let raw = ((out >> 8) & 0xFF) as u8;
        GpuMode::from_wire(raw)
            .ok_or_else(|| Error::new(HRESULT(-1), format!("Unknown GPU mode wire value: {raw}")))
    }

    pub fn set_gpu_mode(&self, mode: GpuMode) -> Result<()> {
        let input = ((mode as u64) << 8) | 0x02;
        let out = self.wmi.exec_gaming_set("SetGamingMiscSetting", input)?;
        check_status_u32("SetGamingMiscSetting(GpuMode)", out)
    }

    pub fn get_lcd_overdrive_supported(&self) -> bool {
        self.wmi
            .exec_gaming_get("GetGamingProfile", 0)
            .map(|out| ((out >> 48) & 0xFF) != 0xFF)
            .unwrap_or(false)
    }

    pub fn get_sticky_keys() -> Result<bool> {
        let mut sk = STICKYKEYS {
            cbSize: size_of::<STICKYKEYS>() as u32,
            dwFlags: STICKYKEYS_FLAGS(0),
        };
        unsafe {
            SystemParametersInfoW(
                SPI_GETSTICKYKEYS,
                sk.cbSize,
                Some((&mut sk as *mut STICKYKEYS).cast::<c_void>()),
                Default::default(),
            )?;
        }
        Ok((sk.dwFlags.0 & SKF_TOGGLE_MASK) == SKF_TOGGLE_MASK)
    }

    pub fn set_sticky_keys(enable: bool) -> Result<()> {
        let mut sk = STICKYKEYS {
            cbSize: size_of::<STICKYKEYS>() as u32,
            dwFlags: STICKYKEYS_FLAGS(0),
        };
        unsafe {
            SystemParametersInfoW(
                SPI_GETSTICKYKEYS,
                sk.cbSize,
                Some((&mut sk as *mut STICKYKEYS).cast::<c_void>()),
                Default::default(),
            )?;
            if enable {
                sk.dwFlags = STICKYKEYS_FLAGS(sk.dwFlags.0 | SKF_TOGGLE_MASK);
            } else {
                sk.dwFlags = STICKYKEYS_FLAGS(sk.dwFlags.0 & !SKF_TOGGLE_MASK);
            }
            SystemParametersInfoW(
                SPI_SETSTICKYKEYS,
                sk.cbSize,
                Some((&mut sk as *mut STICKYKEYS).cast::<c_void>()),
                SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
            )?;
        }
        Ok(())
    }
}

fn check_status_u64(label: &str, out: u64) -> Result<()> {
    let st = (out & 0xFF) as u8;
    if st != 0 {
        return Err(Error::new(
            HRESULT(-1),
            format!("{label} failed with WMI status=0x{st:02X} (raw=0x{out:016X})"),
        ));
    }
    Ok(())
}

fn check_status_u32(label: &str, out: u32) -> Result<()> {
    let st = (out & 0xFF) as u8;
    if st != 0 {
        return Err(Error::new(
            HRESULT(-1),
            format!("{label} failed with WMI status=0x{st:02X} (raw=0x{out:08X})"),
        ));
    }
    Ok(())
}
