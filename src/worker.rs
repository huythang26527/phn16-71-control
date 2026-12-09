use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::config::AppConfig;
use crate::events::{parse_apge_event, HardwareEvent};
use crate::hardware::{
    FanBehavior, FanState, GpuMode, HardwareSnapshot, KbLightingState, OperationMode,
    PredatorController,
};
use crate::wmi::WmiClient;

pub const WM_APP_STATE_UPDATED: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;

#[derive(Debug, Clone)]
pub enum WorkerCmd {
    RefreshAll,
    RefreshRpm,
    SetMode(OperationMode),
    CycleMode,
    SyncPowerMode,
    HandleResume,
    SetFanAuto,
    SetFanMax,
    SetFanCustom { cpu: Option<u8>, gpu: Option<u8> },
    SetKbLighting(KbLightingState),
    SetBatteryLimit(bool),
    SetUsbCharging { enable: bool, cutoff_pct: Option<u8> },
    SetBootSound(bool),
    SetKbBacklight30s(bool),
    SetStickyKeys(bool),
    SetGpuMode(GpuMode),
    SetRestoreOnStartWake(bool),
    SetAutoSwitchAcDc(bool),
    Shutdown,
}

#[derive(Debug, Clone)]
pub struct UiSnapshot {
    pub snapshot: Option<HardwareSnapshot>,
    pub config: AppConfig,
    pub status_text: String,
    pub last_error: Option<String>,
}

impl Default for UiSnapshot {
    fn default() -> Self {
        Self {
            snapshot: None,
            config: AppConfig::default(),
            status_text: "Connecting to WMI...".to_string(),
            last_error: None,
        }
    }
}

pub struct WorkerHandle {
    tx: mpsc::Sender<WorkerCmd>,
    pub state: Arc<Mutex<UiSnapshot>>,
    stop_flag: Arc<AtomicBool>,
    worker_join: Option<JoinHandle<()>>,
    event_join: Option<JoinHandle<()>>,
}

impl WorkerHandle {
    pub fn start(hwnd: HWND) -> Self {
        let (tx, rx) = mpsc::channel::<WorkerCmd>();
        let initial_cfg = AppConfig::load();
        let state = Arc::new(Mutex::new(UiSnapshot {
            config: initial_cfg.clone(),
            ..Default::default()
        }));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let hwnd_raw = hwnd.0 as isize;

        let state_worker = Arc::clone(&state);
        let stop_worker = Arc::clone(&stop_flag);
        let worker_join = thread::spawn(move || {
            run_worker_loop(rx, state_worker, stop_worker, initial_cfg, hwnd_raw);
        });

        let tx_events = tx.clone();
        let stop_events = Arc::clone(&stop_flag);
        let event_join = thread::spawn(move || {
            run_apge_event_loop(tx_events, stop_events);
        });

        Self {
            tx,
            state,
            stop_flag,
            worker_join: Some(worker_join),
            event_join: Some(event_join),
        }
    }

    pub fn send(&self, cmd: WorkerCmd) {
        let _ = self.tx.send(cmd);
    }

    pub fn shutdown(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        let _ = self.tx.send(WorkerCmd::Shutdown);
        if let Some(h) = self.worker_join.take() {
            let _ = h.join();
        }
        if let Some(h) = self.event_join.take() {
            let _ = h.join();
        }
    }
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn post_state_updated(hwnd_raw: isize) {
    if hwnd_raw != 0 {
        unsafe {
            let _ = PostMessageW(
                HWND(hwnd_raw as *mut std::ffi::c_void),
                WM_APP_STATE_UPDATED,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

fn is_wmi_disconnect_err(err: &windows::core::Error) -> bool {
    matches!(
        err.code().0 as u32,
        0x8007_06BA | 0x8004_1015 | 0x8001_0108 | 0x8007_06BE
    )
}

fn is_access_denied_err(err: &windows::core::Error) -> bool {
    matches!(err.code().0 as u32, 0x8007_0005 | 0x8004_1003)
}

fn format_wmi_err(err: &windows::core::Error) -> String {
    if is_access_denied_err(err) {
        "Run as Administrator to control WMI".to_string()
    } else {
        format!("{err}")
    }
}

fn sleep_interruptible(stop: &AtomicBool, total_ms: u64, step_ms: u64) -> bool {
    let mut elapsed = 0u64;
    while elapsed < total_ms {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        let chunk = step_ms.min(total_ms - elapsed);
        thread::sleep(Duration::from_millis(chunk));
        elapsed += chunk;
    }
    !stop.load(Ordering::Relaxed)
}

fn connect_with_retry(
    rx: &mpsc::Receiver<WorkerCmd>,
    state: &Arc<Mutex<UiSnapshot>>,
    hwnd_raw: isize,
) -> Option<PredatorController> {
    const MAX_ATTEMPTS: usize = 10;
    for attempt in 0..MAX_ATTEMPTS {
        match PredatorController::connect() {
            Ok(c) => return Some(c),
            Err(e) => {
                if is_access_denied_err(&e) || attempt + 1 == MAX_ATTEMPTS {
                    if let Ok(mut s) = state.lock() {
                        let msg = format_wmi_err(&e);
                        s.status_text = msg.clone();
                        s.last_error = Some(msg);
                    }
                    post_state_updated(hwnd_raw);
                    return None;
                }
                if let Ok(mut s) = state.lock() {
                    s.status_text = format!(
                        "Waiting for WMI service ({}/{})...",
                        attempt + 1,
                        MAX_ATTEMPTS
                    );
                }
                post_state_updated(hwnd_raw);
                match rx.recv_timeout(Duration::from_millis(1500)) {
                    Ok(WorkerCmd::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                        return None;
                    }
                    Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
        }
    }
    None
}

fn fan_matches_config(fan: &FanState, cfg: &AppConfig, target_fan: FanBehavior) -> bool {
    if fan.cpu_behavior != target_fan || fan.gpu_behavior != target_fan {
        return false;
    }
    if target_fan == FanBehavior::Custom {
        return fan.cpu_custom_pct == cfg.cpu_fan_pct.min(100)
            && fan.gpu_custom_pct == cfg.gpu_fan_pct.min(100);
    }
    true
}

fn apply_saved_profile(
    c: &PredatorController,
    cfg: &AppConfig,
    snap: &HardwareSnapshot,
) -> windows::core::Result<Option<HardwareSnapshot>> {
    let mut changed = false;

    let target_mode = if snap.power.ac_online {
        cfg.ac_mode
    } else {
        cfg.dc_mode
    };
    if let Some(mode) = target_mode {
        let allowed = snap.power.allowed_modes(snap.mode_cap);
        if allowed.contains(&mode) && mode != snap.mode {
            c.set_mode(mode)?;
            changed = true;
            thread::sleep(Duration::from_millis(150));
        }
    }

    if let Some(target_fan) = cfg.fan_mode {
        let current_fan = if changed { c.get_fan_state()? } else { snap.fan };
        if !fan_matches_config(&current_fan, cfg, target_fan) {
            match target_fan {
                FanBehavior::Auto => c.set_fan_auto()?,
                FanBehavior::Max => c.set_fan_max()?,
                FanBehavior::Custom => {
                    c.set_fan_custom(Some(cfg.cpu_fan_pct.min(100)), Some(cfg.gpu_fan_pct.min(100)))?
                }
            }
            changed = true;
        }
    }

    if let Some(eff) = cfg.kb_effect {
        if let Some(cur_kb) = snap.kb_lighting {
            let target_col = cfg.kb_color.unwrap_or([0, 212, 255]);
            let target_br = cfg.kb_brightness.min(100);
            let matches = cur_kb.brightness == target_br
                && cur_kb.effect == eff
                && (!eff.uses_color() || target_br == 0 || cur_kb.color == target_col);
            if !matches {
                let target_kb = KbLightingState {
                    effect: eff,
                    brightness: target_br,
                    color: target_col,
                    ..cur_kb
                };
                if c.set_kb_lighting(target_kb).is_ok() {
                    changed = true;
                }
            }
        }
    }

    if changed {
        Ok(Some(c.read_snapshot()?))
    } else {
        Ok(None)
    }
}

fn sync_power_mode(
    c: &PredatorController,
    cfg: &AppConfig,
) -> windows::core::Result<(HardwareSnapshot, String)> {
    let cap = c.get_mode_capability()?;
    let power = c.get_power_state()?;
    let current = c.get_mode()?;
    let allowed = power.allowed_modes(cap);

    let mut note = if power.ac_online {
        "Power: AC connected".to_string()
    } else {
        "Power: On battery".to_string()
    };

    let preferred = if cfg.auto_switch_ac_dc {
        if power.ac_online {
            cfg.ac_mode
        } else {
            cfg.dc_mode
        }
    } else {
        None
    };

    if let Some(pref) = preferred {
        if allowed.contains(&pref) && pref != current {
            c.set_mode(pref)?;
            note = format!("{note} · Mode → {}", pref.display_name());
        } else if !allowed.is_empty() && !allowed.contains(&current) {
            let fallback = pick_fallback_mode(&allowed);
            c.set_mode(fallback)?;
            note = format!("{note} · Mode → {}", fallback.display_name());
        }
    } else if !allowed.is_empty() && !allowed.contains(&current) {
        let fallback = pick_fallback_mode(&allowed);
        c.set_mode(fallback)?;
        note = format!("{note} · Mode → {}", fallback.display_name());
    }

    let snap = c.read_snapshot()?;
    Ok((snap, note))
}

fn pick_fallback_mode(allowed: &[OperationMode]) -> OperationMode {
    if allowed.contains(&OperationMode::Balanced) {
        OperationMode::Balanced
    } else {
        allowed[0]
    }
}

fn save_mode_for_power(cfg: &mut AppConfig, snap: &HardwareSnapshot) {
    if snap.power.ac_online {
        cfg.ac_mode = Some(snap.mode);
    } else {
        cfg.dc_mode = Some(snap.mode);
    }
    let _ = cfg.save();
}

fn run_worker_loop(
    rx: mpsc::Receiver<WorkerCmd>,
    state: Arc<Mutex<UiSnapshot>>,
    stop_flag: Arc<AtomicBool>,
    mut cfg: AppConfig,
    hwnd_raw: isize,
) {
    let mut ctrl = connect_with_retry(&rx, &state, hwnd_raw);

    if let Some(ref c) = ctrl {
        match c.read_snapshot() {
            Ok(mut snap) => {
                let mut msg = "Predator key: Show/Hide · Mode key: Cycle mode".to_string();
                if cfg.restore_on_start && cfg.has_saved_profile() {
                    match apply_saved_profile(c, &cfg, &snap) {
                        Ok(Some(updated)) => {
                            snap = updated;
                            msg = "Saved profile restored".to_string();
                        }
                        Ok(None) => {}
                        Err(e) => {
                            msg = format_wmi_err(&e);
                        }
                    }
                }
                if let Ok(mut s) = state.lock() {
                    s.snapshot = Some(snap);
                    s.config = cfg.clone();
                    s.status_text = msg;
                    s.last_error = None;
                }
            }
            Err(e) => {
                if is_wmi_disconnect_err(&e) {
                    ctrl = None;
                }
                if let Ok(mut s) = state.lock() {
                    let msg = format_wmi_err(&e);
                    s.status_text = msg.clone();
                    s.last_error = Some(msg);
                }
            }
        }
        post_state_updated(hwnd_raw);
    }

    while let Ok(cmd) = rx.recv() {
        if matches!(cmd, WorkerCmd::Shutdown) || stop_flag.load(Ordering::Relaxed) {
            break;
        }

        // Local-only config updates don't require WMI connection
        match &cmd {
            WorkerCmd::SetRestoreOnStartWake(en) => {
                cfg.restore_on_start = *en;
                cfg.restore_on_wake = *en;
                let _ = cfg.save();
                if let Ok(mut s) = state.lock() {
                    s.config = cfg.clone();
                    s.status_text = format!("Restore on start/wake → {}", on_off(*en));
                }
                post_state_updated(hwnd_raw);
                continue;
            }
            WorkerCmd::SetAutoSwitchAcDc(en) => {
                cfg.auto_switch_ac_dc = *en;
                let _ = cfg.save();
                if let Ok(mut s) = state.lock() {
                    s.config = cfg.clone();
                    s.status_text = format!("Auto-switch mode on AC/battery → {}", on_off(*en));
                }
                post_state_updated(hwnd_raw);
                continue;
            }
            _ => {}
        }

        if matches!(cmd, WorkerCmd::HandleResume) {
            if !sleep_interruptible(&stop_flag, 1500, 150) {
                break;
            }
            ctrl = None;
        }

        if ctrl.is_none() {
            match PredatorController::connect() {
                Ok(c) => ctrl = Some(c),
                Err(e) => {
                    if let Ok(mut s) = state.lock() {
                        let msg = format_wmi_err(&e);
                        s.status_text = msg.clone();
                        s.last_error = Some(msg);
                    }
                    post_state_updated(hwnd_raw);
                    continue;
                }
            }
        }

        let Some(ref c) = ctrl else {
            continue;
        };

        let mut drop_conn = false;
        let map_wmi_err = |e: windows::core::Error, drop_flag: &mut bool| -> String {
            if is_wmi_disconnect_err(&e) {
                *drop_flag = true;
            }
            format_wmi_err(&e)
        };

        let result: Result<(Option<HardwareSnapshot>, Option<String>), String> = match cmd {
            WorkerCmd::RefreshAll => c
                .read_snapshot()
                .map(|snap| (Some(snap), Some("Status updated".to_string())))
                .map_err(|e| map_wmi_err(e, &mut drop_conn)),
            WorkerCmd::RefreshRpm => {
                refresh_light(c, &state).map_err(|e| map_wmi_err(e, &mut drop_conn))
            }
            WorkerCmd::SetMode(mode) => c
                .set_mode(mode)
                .and_then(|()| c.read_snapshot())
                .map(|snap| {
                    save_mode_for_power(&mut cfg, &snap);
                    (Some(snap), Some(format!("Mode → {}", mode.display_name())))
                })
                .map_err(|e| map_wmi_err(e, &mut drop_conn)),
            WorkerCmd::CycleMode => (|| -> windows::core::Result<_> {
                let cap = c.get_mode_capability()?;
                let power = c.get_power_state()?;
                let current = c.get_mode()?;
                let next = power.next_mode(current, cap);
                c.set_mode(next)?;
                let snap = c.read_snapshot()?;
                save_mode_for_power(&mut cfg, &snap);
                Ok((Some(snap), Some(format!("Mode → {}", next.display_name()))))
            })()
            .map_err(|e| map_wmi_err(e, &mut drop_conn)),
            WorkerCmd::SyncPowerMode => sync_power_mode(c, &cfg)
                .map(|(snap, note)| (Some(snap), Some(note)))
                .map_err(|e| map_wmi_err(e, &mut drop_conn)),
            WorkerCmd::HandleResume => (|| -> windows::core::Result<_> {
                let (mut snap, mut note) = sync_power_mode(c, &cfg)?;
                if cfg.restore_on_wake && cfg.has_saved_profile() {
                    if let Some(updated) = apply_saved_profile(c, &cfg, &snap)? {
                        snap = updated;
                        note = "Profile restored after wake".to_string();
                    }
                }
                Ok((Some(snap), Some(note)))
            })()
            .map_err(|e| map_wmi_err(e, &mut drop_conn)),
            WorkerCmd::SetFanAuto => c
                .set_fan_auto()
                .and_then(|()| c.read_snapshot())
                .map(|snap| {
                    cfg.fan_mode = Some(FanBehavior::Auto);
                    let _ = cfg.save();
                    (Some(snap), Some("Fan → Auto".to_string()))
                })
                .map_err(|e| map_wmi_err(e, &mut drop_conn)),
            WorkerCmd::SetFanMax => c
                .set_fan_max()
                .and_then(|()| c.read_snapshot())
                .map(|snap| {
                    cfg.fan_mode = Some(FanBehavior::Max);
                    let _ = cfg.save();
                    (Some(snap), Some("Fan → Max".to_string()))
                })
                .map_err(|e| map_wmi_err(e, &mut drop_conn)),
            WorkerCmd::SetFanCustom { cpu, gpu } => c
                .set_fan_custom(cpu, gpu)
                .and_then(|()| c.read_snapshot())
                .map(|snap| {
                    cfg.fan_mode = Some(FanBehavior::Custom);
                    cfg.cpu_fan_pct = snap.fan.cpu_custom_pct.min(100);
                    cfg.gpu_fan_pct = snap.fan.gpu_custom_pct.min(100);
                    let _ = cfg.save();
                    let msg = format!(
                        "Fan → Custom {}% / {}%",
                        snap.fan.cpu_custom_pct, snap.fan.gpu_custom_pct
                    );
                    (Some(snap), Some(msg))
                })
                .map_err(|e| map_wmi_err(e, &mut drop_conn)),
            WorkerCmd::SetKbLighting(kb) => c
                .set_kb_lighting(kb)
                .and_then(|()| c.read_snapshot())
                .map(|snap| {
                    cfg.kb_effect = Some(kb.effect);
                    cfg.kb_brightness = kb.brightness.min(100);
                    cfg.kb_color = Some(kb.color);
                    let _ = cfg.save();
                    let msg = if kb.brightness == 0 {
                        "Keyboard LED → Off".to_string()
                    } else {
                        format!(
                            "Keyboard LED → {} ({}%)",
                            kb.effect.display_name(),
                            kb.brightness.min(100)
                        )
                    };
                    (Some(snap), Some(msg))
                })
                .map_err(|e| map_wmi_err(e, &mut drop_conn)),
            WorkerCmd::SetBatteryLimit(en) => c
                .set_battery_limit_80(en)
                .and_then(|()| c.read_snapshot())
                .map(|snap| {
                    (
                        Some(snap),
                        Some(format!("Battery 80% Limit → {}", on_off(en))),
                    )
                })
                .map_err(|e| map_wmi_err(e, &mut drop_conn)),
            WorkerCmd::SetUsbCharging { enable, cutoff_pct } => c
                .set_usb_charging(enable, cutoff_pct)
                .and_then(|()| c.read_snapshot())
                .map(|snap| {
                    let msg = format!(
                        "USB Charging → {} ({}%)",
                        on_off(snap.settings.usb_charging.enabled),
                        snap.settings.usb_charging.cutoff_pct
                    );
                    (Some(snap), Some(msg))
                })
                .map_err(|e| map_wmi_err(e, &mut drop_conn)),
            WorkerCmd::SetBootSound(en) => c
                .set_boot_sound(en)
                .and_then(|()| c.read_snapshot())
                .map(|snap| (Some(snap), Some(format!("Boot Sound → {}", on_off(en)))))
                .map_err(|e| map_wmi_err(e, &mut drop_conn)),
            WorkerCmd::SetKbBacklight30s(en) => c
                .set_kb_backlight_30s(en)
                .and_then(|()| c.read_snapshot())
                .map(|snap| {
                    (
                        Some(snap),
                        Some(format!("KB Backlight 30s → {}", on_off(en))),
                    )
                })
                .map_err(|e| map_wmi_err(e, &mut drop_conn)),
            WorkerCmd::SetStickyKeys(en) => PredatorController::set_sticky_keys(en)
                .and_then(|()| c.read_snapshot())
                .map(|snap| (Some(snap), Some(format!("Sticky Keys → {}", on_off(en)))))
                .map_err(|e| map_wmi_err(e, &mut drop_conn)),
            WorkerCmd::SetGpuMode(mode) => c
                .set_gpu_mode(mode)
                .and_then(|()| c.read_snapshot())
                .map(|snap| {
                    (
                        Some(snap),
                        Some(format!("GPU mode → {} (restart required)", mode.display_name())),
                    )
                })
                .map_err(|e| map_wmi_err(e, &mut drop_conn)),
            WorkerCmd::SetRestoreOnStartWake(_)
            | WorkerCmd::SetAutoSwitchAcDc(_)
            | WorkerCmd::Shutdown => unreachable!(),
        };

        if drop_conn {
            ctrl = None;
        }

        if let Ok(mut s) = state.lock() {
            s.config = cfg.clone();
            match result {
                Ok((maybe_snap, maybe_msg)) => {
                    if let Some(snap) = maybe_snap {
                        s.snapshot = Some(snap);
                    }
                    if let Some(msg) = maybe_msg {
                        s.status_text = msg;
                    }
                    s.last_error = None;
                }
                Err(err_msg) => {
                    s.status_text = err_msg.clone();
                    s.last_error = Some(err_msg);
                }
            }
        }
        post_state_updated(hwnd_raw);
    }
}

fn refresh_light(
    c: &PredatorController,
    state: &Arc<Mutex<UiSnapshot>>,
) -> windows::core::Result<(Option<HardwareSnapshot>, Option<String>)> {
    let existing = state.lock().ok().and_then(|s| s.snapshot.clone());
    match existing {
        Some(mut snap) => {
            snap.mode = c.get_mode()?;
            snap.power = c.get_power_state()?;
            snap.fan = c.get_fan_state()?;
            snap.settings.sticky_keys = PredatorController::get_sticky_keys()?;
            Ok((Some(snap), None))
        }
        None => {
            let snap = c.read_snapshot()?;
            Ok((Some(snap), None))
        }
    }
}

fn run_apge_event_loop(tx: mpsc::Sender<WorkerCmd>, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Relaxed) {
        let Ok(client) = WmiClient::connect() else {
            if !sleep_interruptible(&stop, 3000, 200) {
                break;
            }
            continue;
        };
        let Ok(stream) = client.open_apge_event_stream() else {
            if !sleep_interruptible(&stop, 3000, 200) {
                break;
            }
            continue;
        };

        while !stop.load(Ordering::Relaxed) {
            match WmiClient::poll_apge_event(&stream, 400) {
                Ok(Some(detail)) => match parse_apge_event(&detail) {
                    Some(HardwareEvent::ModeButtonPressed) => {
                        let _ = tx.send(WorkerCmd::CycleMode);
                    }
                    Some(HardwareEvent::AcStatusChanged | HardwareEvent::BatteryBoostChanged) => {
                        let _ = tx.send(WorkerCmd::SyncPowerMode);
                    }
                    _ => {}
                },
                Ok(None) => {}
                Err(_) => break,
            }
        }

        if stop.load(Ordering::Relaxed) {
            break;
        }
        if !sleep_interruptible(&stop, 2000, 200) {
            break;
        }
    }
}

fn on_off(v: bool) -> &'static str {
    if v { "ON" } else { "OFF" }
}
