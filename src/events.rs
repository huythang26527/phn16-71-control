use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::core::{PCWSTR, Result, w};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWHID, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RAWKEYBOARD,
    RID_INPUT, RIDEV_INPUTSINK, RIM_TYPEHID, RIM_TYPEKEYBOARD, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, HWND_MESSAGE, MSG,
    PM_REMOVE, PeekMessageW, RegisterClassW, RI_KEY_BREAK, RI_KEY_E0, TranslateMessage,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_INPUT, WNDCLASSW,
};

use crate::wmi::WmiClient;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardwareEvent {
    PredatorSenseKey,
    ModeButtonPressed,
    AcStatusChanged,
    BatteryBoostChanged,
    KbBacklight30sChanged(bool),
    KbBrightnessChanged,
}

pub fn parse_apge_event(detail: &[u8]) -> Option<HardwareEvent> {
    let kind = *detail.first()?;
    match kind {
        0x07 => {
            let sub = *detail.get(1)?;
            if sub == 0x04 || sub == 0x05 {
                Some(HardwareEvent::ModeButtonPressed)
            } else {
                None
            }
        }
        0x08 => Some(HardwareEvent::AcStatusChanged),
        0x09 => Some(HardwareEvent::BatteryBoostChanged),
        _ => None,
    }
}

pub fn register_predator_raw_input(hwnd: HWND) -> Result<()> {
    let devices = [
        RAWINPUTDEVICE {
            usUsagePage: 0x0088,
            usUsage: 0x0001,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: hwnd,
        },
        RAWINPUTDEVICE {
            usUsagePage: 0x0001,
            usUsage: 0x0006,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: hwnd,
        },
    ];
    unsafe { RegisterRawInputDevices(&devices, size_of::<RAWINPUTDEVICE>() as u32) }
}

pub fn parse_raw_input(lparam: LPARAM) -> Option<HardwareEvent> {
    let hraw = HRAWINPUT(lparam.0 as *mut c_void);
    let mut size = 0u32;
    let hdr_size = size_of::<RAWINPUTHEADER>() as u32;

    unsafe {
        if GetRawInputData(hraw, RID_INPUT, None, &mut size, hdr_size) != 0 || size == 0 {
            return None;
        }
        // GetRawInputData requires a DWORD-aligned buffer.
        let capacity = size as usize;
        let mut buf = vec![0u32; capacity.div_ceil(size_of::<u32>())];
        let copied = GetRawInputData(
            hraw,
            RID_INPUT,
            Some(buf.as_mut_ptr().cast::<c_void>()),
            &mut size,
            hdr_size,
        );
        if copied == u32::MAX || copied < hdr_size || copied as usize > capacity {
            return None;
        }
        // The initialized buffer contains at least `copied` bytes.
        let bytes = std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), copied as usize);
        parse_raw_input_bytes(bytes)
    }
}

fn parse_raw_input_bytes(bytes: &[u8]) -> Option<HardwareEvent> {
    let kind_offset = offset_of!(RAWINPUTHEADER, dwType);
    let kind = u32::from_le_bytes(bytes.get(kind_offset..kind_offset + 4)?.try_into().ok()?);
    let data = bytes.get(offset_of!(RAWINPUT, data)..)?;

    if kind == RIM_TYPEKEYBOARD.0 {
        let keyboard = data.get(..size_of::<RAWKEYBOARD>())?;
        let key_offset = offset_of!(RAWKEYBOARD, MakeCode);
        let flags_offset = offset_of!(RAWKEYBOARD, Flags);
        let key = u16::from_le_bytes(keyboard[key_offset..key_offset + 2].try_into().ok()?);
        let flags = u16::from_le_bytes(keyboard[flags_offset..flags_offset + 2].try_into().ok()?);
        return (key == 0x75 && (u32::from(flags) & (RI_KEY_E0 | RI_KEY_BREAK)) == RI_KEY_E0)
            .then_some(HardwareEvent::PredatorSenseKey);
    }

    if kind != RIM_TYPEHID.0 {
        return None;
    }

    let report_size = u32::from_le_bytes(data.get(..4)?.try_into().ok()?) as usize;
    let report_count = u32::from_le_bytes(data.get(4..8)?.try_into().ok()?) as usize;
    let reports = data.get(offset_of!(RAWHID, bRawData)..)?;
    if report_size < 4 || report_count == 0 || report_count > reports.len() / report_size {
        return None;
    }

    let mut backlight_event = None;
    for report in reports.chunks_exact(report_size).take(report_count) {
        let value = u32::from_le_bytes(report[..4].try_into().ok()?);
        // A packet can carry several reports. Preserve the key press when it shares a packet.
        let event = match value & 0x00FF_FF00 {
            0x00FF_8100 => return Some(HardwareEvent::PredatorSenseKey),
            0x00FF_7C00 | 0x00FF_7D00 => Some(HardwareEvent::KbBrightnessChanged),
            0x00FF_8900 => Some(HardwareEvent::KbBacklight30sChanged(false)),
            0x00FF_8A00 => Some(HardwareEvent::KbBacklight30sChanged(true)),
            _ => None,
        };
        backlight_event = backlight_event.or(event);
    }
    backlight_event
}

#[cfg(test)]
mod raw_input_tests {
    use super::*;

    #[test]
    fn finds_the_predator_press_after_another_hid_report() {
        let mut input = vec![0; offset_of!(RAWINPUT, data)];
        input[..4].copy_from_slice(&RIM_TYPEHID.0.to_le_bytes());
        input.extend_from_slice(&4u32.to_le_bytes());
        input.extend_from_slice(&3u32.to_le_bytes());
        input.extend_from_slice(&[0, 0, 0, 0, 0, 0x7c, 0xff, 0, 0, 0x81, 0xff, 0]);

        assert_eq!(
            parse_raw_input_bytes(&input),
            Some(HardwareEvent::PredatorSenseKey)
        );
    }

    #[test]
    fn recognizes_the_predator_hid_key_only_in_complete_reports() {
        let mut input = vec![0; offset_of!(RAWINPUT, data)];
        input[..4].copy_from_slice(&RIM_TYPEHID.0.to_le_bytes());
        input.extend_from_slice(&4u32.to_le_bytes());
        input.extend_from_slice(&1u32.to_le_bytes());
        input.extend_from_slice(&[0, 0x81, 0xff, 0]);

        assert_eq!(parse_raw_input_bytes(&input), Some(HardwareEvent::PredatorSenseKey));
        assert_eq!(parse_raw_input_bytes(&input[..input.len() - 1]), None);
    }
}

unsafe extern "system" fn listener_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_INPUT {
        if let Some(ev) = parse_raw_input(lparam) {
            println!("[RawInput] {ev:?}");
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

pub fn run_cli_listener(duration_secs: Option<u64>) -> Result<()> {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_wmi = Arc::clone(&stop);

    let (tx_ready, rx_ready) = std::sync::mpsc::channel::<Result<()>>();
    let wmi_thread = std::thread::spawn(move || {
        let init = (|| -> Result<_> {
            let client = WmiClient::connect()?;
            let stream = client.open_apge_event_stream()?;
            Ok(stream)
        })();
        let stream = match init {
            Ok(s) => {
                let _ = tx_ready.send(Ok(()));
                s
            }
            Err(e) => {
                let _ = tx_ready.send(Err(e));
                return;
            }
        };

        while !stop_wmi.load(Ordering::Relaxed) {
            match WmiClient::poll_apge_event(&stream, 250) {
                Ok(Some(detail)) => {
                    if let Some(ev) = parse_apge_event(&detail) {
                        println!("[APGeEvent] {ev:?} (raw={detail:02X?})");
                    } else {
                        println!("[APGeEvent] raw={detail:02X?}");
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    eprintln!("[APGeEvent] poll error: {e}");
                    break;
                }
            }
        }
    });

    rx_ready
        .recv()
        .map_err(|_| windows::core::Error::new(windows::core::HRESULT(-1), "WMI thread exited"))??;

    let hwnd = unsafe {
        let hinstance = GetModuleHandleW(PCWSTR::null())?;
        let class_name = w!("PredatorLiteRawListener");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(listener_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("PredatorLiteListener"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            hinstance,
            None,
        )?
    };

    register_predator_raw_input(hwnd)?;
    println!("Listening for PredatorSense key, Mode button, AC & KB30s events...");

    let deadline = duration_secs.map(|s| Instant::now() + Duration::from_secs(s));
    let mut msg = MSG::default();
    loop {
        if let Some(end) = deadline {
            if Instant::now() >= end {
                break;
            }
        }
        unsafe {
            while PeekMessageW(&mut msg, hwnd, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    stop.store(true, Ordering::Relaxed);
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    let _ = wmi_thread.join();
    Ok(())
}
