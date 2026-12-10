#![windows_subsystem = "windows"]

mod boot_logo;
mod boot_logo_store;
mod config;
mod events;
mod hardware;
mod m3_canvas;
mod ui;
mod worker;
mod wmi;

use std::env;
use std::process;

use windows::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows::Win32::System::Console::{
    ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE,
};

use hardware::{
    GpuMode, KB_COLOR_PRESETS, KbEffect, KbLightingState, OperationMode, PredatorController,
};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();

    if args.is_empty()
        || args
            .iter()
            .all(|a| matches!(a.as_str(), "--tray" | "--minimized" | "--no-elevate"))
    {
        let start_in_tray = args
            .iter()
            .any(|a| matches!(a.as_str(), "--tray" | "--minimized"));
        let no_elevate = args.iter().any(|a| a == "--no-elevate");
        if let Err(err) = ui::run_gui(start_in_tray, no_elevate) {
            eprintln!("Error: {err}");
            process::exit(1);
        }
        return;
    }

    attach_parent_console_if_needed();
    if let Err(err) = run_cli(&args) {
        let code = err.code().0 as u32;
        if code == 0x8007_0005 || code == 0x8004_1003 {
            eprintln!("Error: Run the terminal as Administrator to control WMI.");
        } else {
            eprintln!("Error: {err}");
        }
        process::exit(1);
    }
}

fn attach_parent_console_if_needed() {
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        let needs_attach = match h {
            Ok(handle) => handle.is_invalid() || handle == INVALID_HANDLE_VALUE || handle.0.is_null(),
            Err(_) => true,
        };
        if needs_attach {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

fn run_cli(args: &[String]) -> windows::core::Result<()> {
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("status");

    match cmd {
        "status" => cmd_status(),
        "mode" => {
            let arg = args
                .get(1)
                .ok_or_else(|| usage_err("mode <quiet|balanced|performance|turbo|eco>"))?;
            let mode = OperationMode::parse(arg).ok_or_else(|| {
                usage_err("mode must be one of: quiet, balanced, performance, turbo, eco")
            })?;
            let ctrl = PredatorController::connect()?;
            ctrl.set_mode(mode)?;
            let actual = ctrl.get_mode()?;
            println!(
                "Mode set -> {} (verified: {})",
                mode.display_name(),
                actual.display_name()
            );
            Ok(())
        }
        "fan" => cmd_fan(&args[1..]),
        "kb" => cmd_kb(&args[1..]),
        "setting" => cmd_setting(&args[1..]),
        "listen" => {
            let secs = match args.get(1) {
                Some(s) => Some(s.parse::<u64>().map_err(|_| usage_err("listen [seconds]"))?),
                None => None,
            };
            events::run_cli_listener(secs)
        }
        "-h" | "--help" | "help" => {
            print_help();
            Ok(())
        }
        other => Err(usage_err(&format!("Invalid command: {other}"))),
    }
}

fn cmd_status() -> windows::core::Result<()> {
    let ctrl = PredatorController::connect()?;
    let snap = ctrl.read_snapshot()?;
    let allowed: Vec<&str> = snap
        .power
        .allowed_modes(snap.mode_cap)
        .iter()
        .map(|m| m.display_name())
        .collect();

    println!("=== Predator PHN16-71 Status ===");
    println!(
        "Power        : AC={} | BatteryBoost={}",
        if snap.power.ac_online { "Online" } else { "Battery" },
        if snap.power.battery_boost { "OK" } else { "Low" }
    );
    println!(
        "Mode         : {} (cap=0x{:02X}, allowed=[{}])",
        snap.mode.display_name(),
        snap.mode_cap,
        allowed.join(", ")
    );
    println!(
        "Fan CPU      : {} (custom={}%, rpm={})",
        snap.fan.cpu_behavior.display_name(),
        snap.fan.cpu_custom_pct,
        snap.fan.cpu_rpm
    );
    println!(
        "Fan GPU      : {} (custom={}%, rpm={})",
        snap.fan.gpu_behavior.display_name(),
        snap.fan.gpu_custom_pct,
        snap.fan.gpu_rpm
    );
    match snap.kb_lighting {
        Some(kb) if kb.brightness == 0 => {
            println!("KB Lighting  : OFF ({})", kb.effect.display_name());
        }
        Some(kb) => {
            println!(
                "KB Lighting  : {} (brightness={}%, color=#{:02X}{:02X}{:02X})",
                kb.effect.display_name(),
                kb.brightness,
                kb.color[0],
                kb.color[1],
                kb.color[2]
            );
        }
        None => println!("KB Lighting  : Unavailable"),
    }
    println!("--- Personal Settings ---");
    println!(
        "Battery 80%  : {} (supported={})",
        on_off(snap.settings.battery_limit_80.enabled),
        snap.settings.battery_limit_80.supported
    );
    println!(
        "USB Charging : {} (cutoff={}%)",
        on_off(snap.settings.usb_charging.enabled),
        snap.settings.usb_charging.cutoff_pct
    );
    println!("Boot Sound   : {}", on_off(snap.settings.boot_sound));
    println!(
        "KB Backlight : 30s={} (brightness={})",
        on_off(snap.settings.kb_backlight_30s),
        snap.settings.kb_brightness
    );
    println!(
        "GPU Mode     : {} (cap=0x{:02X}, restart required on change)",
        snap.settings.gpu_mode.display_name(),
        snap.settings.gpu_mode_cap
    );
    println!("Sticky Keys  : {}", on_off(snap.settings.sticky_keys));
    println!(
        "LCD Overdrive: {}",
        if snap.settings.lcd_overdrive_supported { "Supported" } else { "Unsupported" }
    );
    Ok(())
}

fn cmd_fan(args: &[String]) -> windows::core::Result<()> {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("");
    let ctrl = PredatorController::connect()?;
    match sub {
        "auto" => ctrl.set_fan_auto()?,
        "max" => ctrl.set_fan_max()?,
        "custom" => {
            let cpu_arg = args
                .get(1)
                .ok_or_else(|| usage_err("fan custom <cpu: 0..100|auto> <gpu: 0..100|auto>"))?;
            let gpu_arg = args
                .get(2)
                .ok_or_else(|| usage_err("fan custom <cpu: 0..100|auto> <gpu: 0..100|auto>"))?;
            let cpu_pct = parse_fan_pct(cpu_arg)?;
            let gpu_pct = parse_fan_pct(gpu_arg)?;
            ctrl.set_fan_custom(cpu_pct, gpu_pct)?;
        }
        _ => return Err(usage_err("fan <auto|max|custom <cpu> <gpu>>")),
    }
    let fan = ctrl.get_fan_state()?;
    println!(
        "Fan verified -> CPU: {} ({}%, {} RPM) | GPU: {} ({}%, {} RPM)",
        fan.cpu_behavior.display_name(),
        fan.cpu_custom_pct,
        fan.cpu_rpm,
        fan.gpu_behavior.display_name(),
        fan.gpu_custom_pct,
        fan.gpu_rpm
    );
    Ok(())
}

fn cmd_kb(args: &[String]) -> windows::core::Result<()> {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("");
    let ctrl = PredatorController::connect()?;
    let cur = ctrl.get_kb_lighting().unwrap_or_default();

    let next = if sub.eq_ignore_ascii_case("off") {
        KbLightingState {
            brightness: 0,
            ..cur
        }
    } else if sub.eq_ignore_ascii_case("brightness") {
        let val = args
            .get(1)
            .ok_or_else(|| usage_err("kb brightness <0..100|off|low|med|high>"))?;
        let br = parse_kb_brightness(val)?;
        KbLightingState {
            brightness: br,
            ..cur
        }
    } else if let Some(eff) = KbEffect::parse(sub) {
        let br = match args.get(1) {
            Some(s) => parse_kb_brightness(s)?,
            None => {
                if cur.brightness == 0 {
                    100
                } else {
                    cur.brightness
                }
            }
        };
        let col = match args.get(2) {
            Some(s) => parse_kb_color(s)?,
            None => cur.color,
        };
        KbLightingState {
            effect: eff,
            brightness: br,
            color: col,
            ..cur
        }
    } else {
        return Err(usage_err(
            "kb <off|brightness <0..100|low|med|high>|<static|breathing|wave|neon|shifting|zoom|meteor|twinkling> [brightness] [color]>",
        ));
    };

    ctrl.set_kb_lighting(next)?;
    let verified = ctrl.get_kb_lighting()?;
    println!(
        "KB Lighting verified -> {} (brightness={}%, color=#{:02X}{:02X}{:02X})",
        verified.effect.display_name(),
        verified.brightness,
        verified.color[0],
        verified.color[1],
        verified.color[2]
    );
    Ok(())
}

fn parse_kb_brightness(s: &str) -> windows::core::Result<u8> {
    match s.trim().to_ascii_lowercase().as_str() {
        "off" => Ok(0),
        "low" => Ok(35),
        "med" | "medium" => Ok(70),
        "high" | "max" => Ok(100),
        other => {
            let v = other
                .parse::<u8>()
                .map_err(|_| usage_err("Keyboard brightness must be 0..100 or off/low/med/high"))?;
            if v > 100 {
                return Err(usage_err("Keyboard brightness must be within 0..100"));
            }
            Ok(v)
        }
    }
}

fn parse_kb_color(s: &str) -> windows::core::Result<[u8; 3]> {
    for &(name, rgb) in &KB_COLOR_PRESETS {
        if s.trim().eq_ignore_ascii_case(name) {
            return Ok(rgb);
        }
    }
    let hex = s.trim().trim_start_matches('#');
    if hex.len() == 6 && hex.is_ascii() {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&hex[0..2], 16),
            u8::from_str_radix(&hex[2..4], 16),
            u8::from_str_radix(&hex[4..6], 16),
        ) {
            return Ok([r, g, b]);
        }
    }
    Err(usage_err(
        "Color must be <cyan|blue|red|green|amber|white> or an RRGGBB hex code",
    ))
}

fn cmd_setting(args: &[String]) -> windows::core::Result<()> {
    let key = args.first().map(|s| s.as_str()).unwrap_or("");
    let val = args.get(1).map(|s| s.as_str()).unwrap_or("");

    match key {
        "battery-limit" => {
            let en = parse_on_off(val)?;
            let ctrl = PredatorController::connect()?;
            ctrl.set_battery_limit_80(en)?;
            let st = ctrl.get_battery_limit_80()?;
            println!("Battery 80% Limit -> {}", on_off(st.enabled));
        }
        "usb-charge" => {
            let en = parse_on_off(val)?;
            let pct = match args.get(2) {
                Some(s) => Some(
                    s.parse::<u8>()
                        .map_err(|_| usage_err("setting usb-charge <on|off> [10|20|30]"))?,
                ),
                None => None,
            };
            let ctrl = PredatorController::connect()?;
            ctrl.set_usb_charging(en, pct)?;
            let st = ctrl.get_usb_charging()?;
            println!(
                "Power-off USB Charging -> {} (cutoff={}%)",
                on_off(st.enabled),
                st.cutoff_pct
            );
        }
        "boot-sound" => {
            let en = parse_on_off(val)?;
            let ctrl = PredatorController::connect()?;
            ctrl.set_boot_sound(en)?;
            let st = ctrl.get_boot_sound()?;
            println!("Boot Sound & Animation -> {}", on_off(st));
        }
        "kb-30s" => {
            let en = parse_on_off(val)?;
            let ctrl = PredatorController::connect()?;
            ctrl.set_kb_backlight_30s(en)?;
            let (st, br) = ctrl.get_kb_backlight_30s()?;
            println!("KB Backlight 30s -> {} (brightness={})", on_off(st), br);
        }
        "sticky-keys" => {
            let en = parse_on_off(val)?;
            PredatorController::set_sticky_keys(en)?;
            let st = PredatorController::get_sticky_keys()?;
            println!("Sticky Keys -> {}", on_off(st));
        }
        "gpu-mode" => {
            let mode =
                GpuMode::parse(val).ok_or_else(|| usage_err("setting gpu-mode <optimus|dgpu|auto>"))?;
            let ctrl = PredatorController::connect()?;
            ctrl.set_gpu_mode(mode)?;
            let actual = ctrl.get_gpu_mode()?;
            println!(
                "GPU Mode -> {} (verified: {}, restart required to take effect)",
                mode.display_name(),
                actual.display_name()
            );
        }
        _ => {
            return Err(usage_err(
                "setting <battery-limit|usb-charge|boot-sound|kb-30s|sticky-keys|gpu-mode> ...",
            ))
        }
    }
    Ok(())
}

fn parse_on_off(s: &str) -> windows::core::Result<bool> {
    match s.trim().to_ascii_lowercase().as_str() {
        "on" | "1" | "true" | "enable" => Ok(true),
        "off" | "0" | "false" | "disable" => Ok(false),
        _ => Err(usage_err("Value must be <on|off>")),
    }
}

fn parse_fan_pct(s: &str) -> windows::core::Result<Option<u8>> {
    if s.eq_ignore_ascii_case("auto") {
        return Ok(None);
    }
    let v = s
        .parse::<u8>()
        .map_err(|_| usage_err("Fan speed must be 0..100 or auto"))?;
    if v > 100 {
        return Err(usage_err("Fan speed must be within 0..100"));
    }
    Ok(Some(v))
}

fn on_off(v: bool) -> &'static str {
    if v { "ON" } else { "OFF" }
}

fn usage_err(msg: &str) -> windows::core::Error {
    windows::core::Error::new(windows::core::HRESULT(-1), msg.to_string())
}

fn print_help() {
    println!(
        "predator-lite (PHN16-71)\n\
         Usage:\n\
         \tpredator-lite                  (Open GUI + System Tray)\n\
         \tpredator-lite --tray           (Start minimized in System Tray)\n\
         \tpredator-lite status\n\
         \tpredator-lite mode <quiet|balanced|performance|turbo|eco>\n\
         \tpredator-lite fan <auto|max|custom <cpu:0..100|auto> <gpu:0..100|auto>>\n\
         \tpredator-lite kb <off|brightness <val>|<static|breathing|wave|neon> [brightness] [color]>\n\
         \tpredator-lite setting battery-limit <on|off>\n\
         \tpredator-lite setting usb-charge <on|off> [10|20|30]\n\
         \tpredator-lite setting boot-sound <on|off>\n\
         \tpredator-lite setting kb-30s <on|off>\n\
         \tpredator-lite setting sticky-keys <on|off>\n\
         \tpredator-lite setting gpu-mode <optimus|dgpu|auto>\n\
         \tpredator-lite listen [seconds]"
    );
}
