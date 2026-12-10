use std::ffi::c_void;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::ptr;
use std::time::{Duration, Instant};

use windows::core::{PCWSTR, Result, w};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT,
    POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    CreateBitmap, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS,
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DeleteObject,
    EndPaint, FF_SWISS, GetMonitorInfoW, HFONT, HGDIOBJ, InvalidateRect, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromWindow, OUT_DEFAULT_PRECIS, PAINTSTRUCT, ScreenToClient,
};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, ReleaseCapture, SetCapture,
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, UnregisterHotKey, VK_ESCAPE, VK_LEFT, VK_RETURN,
    VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    NOTIFY_ICON_MESSAGE, ShellExecuteW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, AppendMenuW, ChangeWindowMessageFilterEx, CreateIconIndirect,
    CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowW, GetClientRect, GetCursorPos, GetForegroundWindow, GetMessageW,
    GetWindowRect, HICON, HTCLIENT, HWND_TOP,
    ICONINFO, ICON_BIG, ICON_SMALL, IDC_ARROW, IDC_HAND, IDYES, IMAGE_ICON, IsIconic,
    IsWindowVisible, KillTimer, LR_DEFAULTCOLOR, LoadCursorW, LoadImageW, MB_ICONQUESTION,
    MB_YESNO, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG,
    MSGFLT_ALLOW,
    MB_DEFBUTTON2, MB_ICONERROR, MB_OK, MessageBoxW, PBT_APMPOWERSTATUSCHANGE,
    PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SPI_GETWORKAREA,
    SW_HIDE, SW_RESTORE, SW_SHOW, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER,
    SWP_NOSIZE, SendMessageW, SetCursor, SetForegroundWindow, SetTimer, SetWindowPos, ShowWindow,
    SystemParametersInfoW, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, TrackPopupMenu,
    TranslateMessage, WM_APP, WM_CAPTURECHANGED, WM_CLOSE, WM_COMMAND, WM_CONTEXTMENU, WM_CREATE,
    WM_DESTROY, WM_DPICHANGED, WM_ENDSESSION, WM_ERASEBKGND, WM_HOTKEY, WM_INPUT, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_POWERBROADCAST, WM_RBUTTONUP,
    WM_SETCURSOR, WM_SETICON, WM_TIMER, WNDCLASSW, WS_CAPTION, WS_EX_APPWINDOW, WS_MINIMIZEBOX,
    WS_OVERLAPPED, WS_SYSMENU,
};

use crate::boot_logo::choose_image;
use crate::config::AppConfig;
use crate::events::{HardwareEvent, parse_raw_input, register_predator_raw_input};
use crate::hardware::{
    FanBehavior, GpuMode, HardwareSnapshot, KB_COLOR_PRESETS, KB_DEFAULT_SPEED, KbEffect, OperationMode,
};
use crate::m3_canvas::{
    COL_BATTERY_CONTAINER, COL_CARD, COL_ON_BATTERY_CONTAINER, COL_ON_PRIMARY,
    COL_ON_PRIMARY_CONTAINER, COL_ON_SECONDARY_CONTAINER, COL_ON_SURFACE, COL_ON_SURFACE_VARIANT,
    COL_ON_TERTIARY_CONTAINER, COL_OUTLINE, COL_OUTLINE_VARIANT, COL_PRIMARY,
    COL_PRIMARY_CONTAINER, COL_SECONDARY_CONTAINER, COL_STATE_HOVER, COL_STATE_PRESSED,
    COL_SURFACE, COL_SURFACE_HIGH, COL_SURFACE_HIGHEST, COL_TERTIARY, COL_TERTIARY_CONTAINER,
    Canvas, Rgba,
};
use crate::worker::{UiSnapshot, WM_APP_STATE_UPDATED, WorkerCmd, WorkerHandle};

const WINDOW_CLASS: PCWSTR = w!("PredatorLiteMainWindow");
const WINDOW_TITLE: PCWSTR = w!("Predator Lite");

const WM_APP_TRAY: u32 = WM_APP + 2;
const WM_APP_SHOW_WINDOW: u32 = WM_APP + 3;
const TIMER_REFRESH_ID: usize = 1;
const HOTKEY_TOGGLE_ID: i32 = 1;
const TRAY_UID: u32 = 1;

const WIN_W: i32 = 448;

const KB_BRIGHTNESS_PRESETS: [(&str, u8); 4] =
    [("Off", 0), ("Low", 35), ("Med", 70), ("High", 100)];

const KB_SPEED_LABELS: [&str; 9] = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];

const IDM_TRAY_TOGGLE: usize = 2001;
const IDM_TRAY_MODE_QUIET: usize = 2010;
const IDM_TRAY_MODE_ECO: usize = 2011;
const IDM_TRAY_MODE_BALANCED: usize = 2012;
const IDM_TRAY_MODE_PERF: usize = 2013;
const IDM_TRAY_MODE_TURBO: usize = 2014;
const IDM_TRAY_FAN_AUTO: usize = 2020;
const IDM_TRAY_FAN_MAX: usize = 2021;
const IDM_TRAY_FAN_CUSTOM: usize = 2022;
const IDM_TRAY_OPT_RESTORE: usize = 2030;
const IDM_TRAY_OPT_ACDC: usize = 2031;
const IDM_TRAY_KB_OFF: usize = 2040;
const IDM_TRAY_KB_STATIC: usize = 2041;
const IDM_TRAY_KB_BREATH: usize = 2042;
const IDM_TRAY_KB_WAVE: usize = 2043;
const IDM_TRAY_KB_NEON: usize = 2044;
const IDM_TRAY_EXIT: usize = 2099;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Performance,
    Advanced,
}

impl Page {
    fn height(self) -> i32 {
        match self {
            Self::Performance => 358,
            Self::Advanced => 656,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HitTarget {
    Tab(Page),
    ModeSlot0,
    ModeBalanced,
    ModePerf,
    ModeTurbo,
    FanAuto,
    FanMax,
    FanCustom,
    SliderCpu,
    SliderGpu,
    KbEffect(KbEffect),
    KbColor(usize),
    KbBrightness(u8),
    KbSpeed(u8),
    SettingBattery,
    SettingUsb,
    UsbCutoff(u8),
    SettingBoot,
    SettingKb30,
    SettingSticky,
    BtnChooseBootLogo,
    BtnRestoreBootLogo,
    GpuOptimus,
    GpuAuto,
    GpuNvidia,
    BtnRefresh,
    BtnExit,
}

impl HitTarget {
    fn is_on_page(self, page: Page) -> bool {
        match self {
            Self::Tab(_) | Self::BtnRefresh | Self::BtnExit => true,
            Self::ModeSlot0
            | Self::ModeBalanced
            | Self::ModePerf
            | Self::ModeTurbo
            | Self::FanAuto
            | Self::FanMax
            | Self::FanCustom
            | Self::SliderCpu
            | Self::SliderGpu => page == Page::Performance,
            _ => page == Page::Advanced,
        }
    }
}

const FOCUS_ORDER: &[HitTarget] = &[
    HitTarget::Tab(Page::Performance),
    HitTarget::Tab(Page::Advanced),
    HitTarget::ModeSlot0,
    HitTarget::ModeBalanced,
    HitTarget::ModePerf,
    HitTarget::ModeTurbo,
    HitTarget::FanAuto,
    HitTarget::FanMax,
    HitTarget::FanCustom,
    HitTarget::SliderCpu,
    HitTarget::SliderGpu,
    HitTarget::KbEffect(KbEffect::Static),
    HitTarget::KbEffect(KbEffect::Breathing),
    HitTarget::KbEffect(KbEffect::Wave),
    HitTarget::KbEffect(KbEffect::Neon),
    HitTarget::KbColor(0),
    HitTarget::KbColor(1),
    HitTarget::KbColor(2),
    HitTarget::KbColor(3),
    HitTarget::KbColor(4),
    HitTarget::KbColor(5),
    HitTarget::KbBrightness(0),
    HitTarget::KbBrightness(35),
    HitTarget::KbBrightness(70),
    HitTarget::KbBrightness(100),
    HitTarget::KbSpeed(1),
    HitTarget::KbSpeed(2),
    HitTarget::KbSpeed(3),
    HitTarget::KbSpeed(4),
    HitTarget::KbSpeed(5),
    HitTarget::KbSpeed(6),
    HitTarget::KbSpeed(7),
    HitTarget::KbSpeed(8),
    HitTarget::KbSpeed(9),
    HitTarget::SettingBattery,
    HitTarget::SettingUsb,
    HitTarget::UsbCutoff(10),
    HitTarget::UsbCutoff(20),
    HitTarget::UsbCutoff(30),
    HitTarget::SettingBoot,
    HitTarget::SettingKb30,
    HitTarget::SettingSticky,
    HitTarget::BtnChooseBootLogo,
    HitTarget::BtnRestoreBootLogo,
    HitTarget::GpuOptimus,
    HitTarget::GpuAuto,
    HitTarget::GpuNvidia,
    HitTarget::BtnRefresh,
    HitTarget::BtnExit,
];

struct Layout {
    dpi: i32,
    header_title: RECT,
    header_chip: RECT,
    tab_bar: RECT,
    tab_segs: [RECT; 2],

    card_perf: RECT,
    perf_title: RECT,
    perf_hint: RECT,
    perf_bar: RECT,
    perf_segs: [RECT; 4],

    card_fans: RECT,
    fans_title: RECT,
    fans_rpm: RECT,
    fans_bar: RECT,
    fans_segs: [RECT; 3],
    cpu_label: RECT,
    cpu_track: RECT,
    cpu_pct: RECT,
    gpu_label: RECT,
    gpu_track: RECT,
    gpu_pct: RECT,

    card_kb: RECT,
    kb_title: RECT,
    kb_hint: RECT,
    kb_bar: RECT,
    kb_segs: [RECT; 4],
    kb_swatches: [RECT; 6],
    kb_bright_chips: [RECT; 4],
    kb_speed_label: RECT,
    kb_speed_bar: RECT,
    kb_speed_segs: [RECT; 9],

    card_settings: RECT,
    settings_title: RECT,
    row_battery: RECT,
    switch_battery: RECT,
    div_1: RECT,
    row_usb: RECT,
    row_usb_label: RECT,
    switch_usb: RECT,
    usb_sub_label: RECT,
    chip_usb_10: RECT,
    chip_usb_20: RECT,
    chip_usb_30: RECT,
    div_2: RECT,
    row_boot: RECT,
    switch_boot: RECT,
    div_3: RECT,
    row_kb30: RECT,
    switch_kb30: RECT,
    div_4: RECT,
    row_sticky: RECT,
    switch_sticky: RECT,
    div_5: RECT,
    boot_logo_title: RECT,
    boot_logo_hint: RECT,
    btn_choose_boot_logo: RECT,
    btn_restore_boot_logo: RECT,

    card_gpu: RECT,
    gpu_title: RECT,
    gpu_hint: RECT,
    gpu_bar: RECT,
    gpu_segs: [RECT; 3],

    footer_status: RECT,
    btn_refresh: RECT,
    btn_exit: RECT,
}

impl Layout {
    fn new(dpi: i32, page: Page) -> Self {
        let s = |v: i32| (v * dpi + 48) / 96;
        let r = |l: i32, t: i32, ri: i32, b: i32| RECT {
            left: s(l),
            top: s(t),
            right: s(ri),
            bottom: s(b),
        };

        let make_kb_swatches = || -> [RECT; 6] {
            let mut out = [RECT::default(); 6];
            for (i, slot) in out.iter_mut().enumerate() {
                let left = 32 + (i as i32) * 28;
                *slot = r(left, 170, left + 24, 194);
            }
            out
        };

        Self {
            dpi,
            header_title: r(18, 10, 294, 38),
            header_chip: r(310, 12, 432, 36),
            tab_bar: r(16, 46, 432, 80),
            tab_segs: segments::<2>(r, 16, 46, 432, 80),

            card_perf: r(16, 90, 432, 166),
            perf_title: r(32, 98, 220, 118),
            perf_hint: r(220, 98, 416, 118),
            perf_bar: r(32, 122, 416, 156),
            perf_segs: segments::<4>(r, 32, 122, 416, 156),

            card_fans: r(16, 174, 432, 312),
            fans_title: r(32, 182, 140, 202),
            fans_rpm: r(140, 182, 416, 202),
            fans_bar: r(32, 206, 416, 240),
            fans_segs: segments::<3>(r, 32, 206, 416, 240),
            cpu_label: r(32, 246, 72, 274),
            cpu_track: r(76, 246, 362, 274),
            cpu_pct: r(366, 246, 416, 274),
            gpu_label: r(32, 278, 72, 306),
            gpu_track: r(76, 278, 362, 306),
            gpu_pct: r(366, 278, 416, 306),

            card_kb: r(16, 90, 432, 244),
            kb_title: r(32, 98, 210, 118),
            kb_hint: r(210, 98, 416, 118),
            kb_bar: r(32, 122, 416, 156),
            kb_segs: segments::<4>(r, 32, 122, 416, 156),
            kb_swatches: make_kb_swatches(),
            kb_bright_chips: [
                r(212, 170, 260, 194),
                r(264, 170, 312, 194),
                r(316, 170, 364, 194),
                r(368, 170, 416, 194),
            ],

            kb_speed_label: r(32, 204, 136, 230),
            kb_speed_bar: r(140, 204, 416, 230),
            kb_speed_segs: segments::<9>(r, 140, 204, 416, 230),

            card_settings: r(16, 252, 432, 530),
            settings_title: r(32, 260, 260, 278),
            row_battery: r(22, 280, 426, 314),
            switch_battery: r(368, 284, 416, 310),
            div_1: r(32, 314, 416, 315),
            row_usb: r(22, 315, 426, 346),
            row_usb_label: r(32, 318, 354, 344),
            switch_usb: r(368, 319, 416, 345),
            usb_sub_label: r(32, 348, 180, 370),
            chip_usb_10: r(234, 348, 290, 370),
            chip_usb_20: r(297, 348, 353, 370),
            chip_usb_30: r(360, 348, 416, 370),
            div_2: r(32, 375, 416, 376),
            row_boot: r(22, 376, 426, 410),
            switch_boot: r(368, 380, 416, 406),
            div_3: r(32, 410, 416, 411),
            row_kb30: r(22, 411, 426, 445),
            switch_kb30: r(368, 415, 416, 441),
            div_4: r(32, 445, 416, 446),
            row_sticky: r(22, 446, 426, 480),
            switch_sticky: r(368, 450, 416, 476),
            div_5: r(32, 480, 416, 481),
            boot_logo_title: r(32, 484, 252, 504),
            boot_logo_hint: r(32, 503, 252, 522),
            btn_choose_boot_logo: r(256, 489, 336, 519),
            btn_restore_boot_logo: r(344, 489, 416, 519),

            card_gpu: r(16, 538, 432, 610),
            gpu_title: r(32, 546, 200, 564),
            gpu_hint: r(230, 546, 416, 564),
            gpu_bar: r(32, 568, 416, 602),
            gpu_segs: segments::<3>(r, 32, 568, 416, 602),

            footer_status: r(18, page.height() - 38, 276, page.height() - 10),
            btn_refresh: r(282, page.height() - 38, 360, page.height() - 10),
            btn_exit: r(368, page.height() - 38, 432, page.height() - 10),
        }
    }

    fn s(&self, v: i32) -> i32 {
        (v * self.dpi + 48) / 96
    }
}

fn segments<const N: usize>(
    rect: impl Fn(i32, i32, i32, i32) -> RECT,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> [RECT; N] {
    let edge = |index: usize| left + (right - left) * index as i32 / N as i32;
    std::array::from_fn(|index| rect(edge(index), top, edge(index + 1), bottom))
}

struct AppUi {
    page: Page,
    layout: Layout,
    hfont_title: HFONT,
    hfont_section: HFONT,
    hfont_body: HFONT,
    hfont_label: HFONT,
    hfont_small: HFONT,
    icon_big: HICON,
    icon_small: HICON,
    tray_icon: HICON,
    taskbar_created_msg: u32,
    worker: Option<WorkerHandle>,
    ui_snapshot: UiSnapshot,
    cpu_slider_val: u8,
    gpu_slider_val: u8,
    last_kb_brightness: u8,
    last_kb_color: [u8; 3],
    dragging_slider: Option<HitTarget>,
    hovered: Option<HitTarget>,
    pressed: Option<HitTarget>,
    focused: Option<HitTarget>,
    tracking_mouse: bool,
    canvas: Option<Canvas>,
    last_predator_key: Option<Instant>,
    last_resume: Option<Instant>,
    hotkey_registered: bool,
    tray_added: bool,
}

impl AppUi {
    fn new(hinst: HINSTANCE, dpi: i32, taskbar_created_msg: u32) -> Self {
        unsafe {
            let icon_big =
                load_embedded_icon(hinst, 32).unwrap_or_else(|| create_predator_tray_icon());
            let icon_small =
                load_embedded_icon(hinst, 16).unwrap_or_else(|| create_predator_tray_icon());
            let tray_icon =
                load_embedded_icon(hinst, 32).unwrap_or_else(|| create_predator_tray_icon());
            Self {
                page: Page::default(),
                layout: Layout::new(dpi, Page::default()),
                hfont_title: create_ui_font(dpi, 18, 600, w!("Segoe UI Variable Display")),
                hfont_section: create_ui_font(dpi, 13, 600, w!("Segoe UI Variable Text")),
                hfont_body: create_ui_font(dpi, 13, 400, w!("Segoe UI Variable Text")),
                hfont_label: create_ui_font(dpi, 12, 500, w!("Segoe UI Variable Text")),
                hfont_small: create_ui_font(dpi, 11, 400, w!("Segoe UI Variable Text")),
                icon_big,
                icon_small,
                tray_icon,
                taskbar_created_msg,
                worker: None,
                ui_snapshot: UiSnapshot {
                    config: AppConfig::load(),
                    ..Default::default()
                },
                cpu_slider_val: 60,
                gpu_slider_val: 60,
                last_kb_brightness: 100,
                last_kb_color: KB_COLOR_PRESETS[0].1,
                dragging_slider: None,
                hovered: None,
                pressed: None,
                focused: None,
                tracking_mouse: false,
                canvas: None,
                last_predator_key: None,
                last_resume: None,
                hotkey_registered: false,
                tray_added: false,
            }
        }
    }

    fn apply_dpi(&mut self, dpi: i32) {
        unsafe {
            for f in [
                self.hfont_title,
                self.hfont_section,
                self.hfont_body,
                self.hfont_label,
                self.hfont_small,
            ] {
                if !f.0.is_null() {
                    let _ = DeleteObject(HGDIOBJ(f.0));
                }
            }
            self.layout = Layout::new(dpi, self.page);
            self.hfont_title = create_ui_font(dpi, 18, 600, w!("Segoe UI Variable Display"));
            self.hfont_section = create_ui_font(dpi, 13, 600, w!("Segoe UI Variable Text"));
            self.hfont_body = create_ui_font(dpi, 13, 400, w!("Segoe UI Variable Text"));
            self.hfont_label = create_ui_font(dpi, 12, 500, w!("Segoe UI Variable Text"));
            self.hfont_small = create_ui_font(dpi, 11, 400, w!("Segoe UI Variable Text"));
            self.canvas.take();
        }
    }

    fn snapshot(&self) -> Option<&HardwareSnapshot> {
        self.ui_snapshot.snapshot.as_ref()
    }

    fn send_cmd(&self, cmd: WorkerCmd) {
        if let Some(ref w) = self.worker {
            w.send(cmd);
        }
    }

    fn is_target_enabled(&self, target: HitTarget) -> bool {
        if !target.is_on_page(self.page) {
            return false;
        }
        if matches!(target, HitTarget::Tab(_) | HitTarget::BtnRefresh | HitTarget::BtnExit) {
            return true;
        }
        if matches!(target, HitTarget::BtnChooseBootLogo | HitTarget::BtnRestoreBootLogo) {
            return self.worker.is_some();
        }
        let Some(sn) = self.snapshot() else {
            return false;
        };
        let allowed = sn.power.allowed_modes(sn.mode_cap);
        let slot0_mode = if sn.power.ac_online {
            OperationMode::Quiet
        } else {
            OperationMode::Eco
        };
        match target {
            HitTarget::ModeSlot0 => allowed.contains(&slot0_mode),
            HitTarget::ModeBalanced => allowed.contains(&OperationMode::Balanced),
            HitTarget::ModePerf => allowed.contains(&OperationMode::Performance),
            HitTarget::ModeTurbo => allowed.contains(&OperationMode::Turbo),
            HitTarget::KbEffect(_) | HitTarget::KbColor(_) | HitTarget::KbBrightness(_) => {
                sn.kb_lighting.is_some()
            }
            HitTarget::KbSpeed(_) => sn.kb_lighting.is_some_and(|kb| kb.effect.uses_speed()),
            HitTarget::SettingBattery => sn.settings.battery_limit_80.supported,
            HitTarget::UsbCutoff(_) => sn.settings.usb_charging.enabled,
            _ => true,
        }
    }

    fn hit_test(&self, x: i32, y: i32) -> Option<HitTarget> {
        FOCUS_ORDER.iter().copied().find(|&target| {
            target.is_on_page(self.page) && pt_in_rect(self.target_rect(target), x, y)
        })
    }

    fn target_rect(&self, target: HitTarget) -> RECT {
        let l = &self.layout;
        match target {
            HitTarget::Tab(Page::Performance) => l.tab_segs[0],
            HitTarget::Tab(Page::Advanced) => l.tab_segs[1],
            HitTarget::ModeSlot0 => l.perf_segs[0],
            HitTarget::ModeBalanced => l.perf_segs[1],
            HitTarget::ModePerf => l.perf_segs[2],
            HitTarget::ModeTurbo => l.perf_segs[3],
            HitTarget::FanAuto => l.fans_segs[0],
            HitTarget::FanMax => l.fans_segs[1],
            HitTarget::FanCustom => l.fans_segs[2],
            HitTarget::SliderCpu => l.cpu_track,
            HitTarget::SliderGpu => l.gpu_track,
            HitTarget::KbEffect(KbEffect::Static) => l.kb_segs[0],
            HitTarget::KbEffect(KbEffect::Breathing) => l.kb_segs[1],
            HitTarget::KbEffect(KbEffect::Wave) => l.kb_segs[2],
            HitTarget::KbEffect(_) => l.kb_segs[3],
            HitTarget::KbColor(idx) => l.kb_swatches[idx.min(l.kb_swatches.len() - 1)],
            HitTarget::KbBrightness(0) => l.kb_bright_chips[0],
            HitTarget::KbBrightness(1..=45) => l.kb_bright_chips[1],
            HitTarget::KbBrightness(46..=80) => l.kb_bright_chips[2],
            HitTarget::KbBrightness(_) => l.kb_bright_chips[3],
            HitTarget::KbSpeed(speed) => l.kb_speed_segs[usize::from(speed - 1)],
            HitTarget::SettingBattery => l.row_battery,
            HitTarget::SettingUsb => l.row_usb,
            HitTarget::UsbCutoff(10) => l.chip_usb_10,
            HitTarget::UsbCutoff(20) => l.chip_usb_20,
            HitTarget::UsbCutoff(_) => l.chip_usb_30,
            HitTarget::SettingBoot => l.row_boot,
            HitTarget::SettingKb30 => l.row_kb30,
            HitTarget::SettingSticky => l.row_sticky,
            HitTarget::BtnChooseBootLogo => l.btn_choose_boot_logo,
            HitTarget::BtnRestoreBootLogo => l.btn_restore_boot_logo,
            HitTarget::GpuOptimus => l.gpu_segs[0],
            HitTarget::GpuAuto => l.gpu_segs[1],
            HitTarget::GpuNvidia => l.gpu_segs[2],
            HitTarget::BtnRefresh => l.btn_refresh,
            HitTarget::BtnExit => l.btn_exit,
        }
    }

    fn slider_pct_from_x(&self, target: HitTarget, x: i32) -> u8 {
        let rc = if target == HitTarget::SliderCpu {
            self.layout.cpu_track
        } else {
            self.layout.gpu_track
        };
        let pad = self.layout.s(4);
        let tl = rc.left + pad;
        let tr = rc.right - pad;
        let span = (tr - tl).max(1);
        let rel = (x - tl).clamp(0, span);
        ((rel * 100 + span / 2) / span).clamp(0, 100) as u8
    }
}

impl Drop for AppUi {
    fn drop(&mut self) {
        unsafe {
            self.canvas.take();
            for f in [
                self.hfont_title,
                self.hfont_section,
                self.hfont_body,
                self.hfont_label,
                self.hfont_small,
            ] {
                if !f.0.is_null() {
                    let _ = DeleteObject(HGDIOBJ(f.0));
                }
            }
            for icon in [self.icon_big, self.icon_small, self.tray_icon] {
                if !icon.0.is_null() {
                    let _ = DestroyIcon(icon);
                }
            }
        }
    }
}

fn pt_in_rect(rc: RECT, x: i32, y: i32) -> bool {
    x >= rc.left && x < rc.right && y >= rc.top && y < rc.bottom
}

fn lparam_xy(lparam: LPARAM) -> (i32, i32) {
    let raw = lparam.0 as u32;
    let x = (raw & 0xFFFF) as u16 as i16 as i32;
    let y = ((raw >> 16) & 0xFFFF) as u16 as i16 as i32;
    (x, y)
}

unsafe fn load_embedded_icon(hinst: HINSTANCE, size: i32) -> Option<HICON> {
    let h = LoadImageW(
        hinst,
        PCWSTR(1 as *const u16),
        IMAGE_ICON,
        size,
        size,
        LR_DEFAULTCOLOR,
    )
    .ok()?;
    if h.0.is_null() {
        None
    } else {
        Some(HICON(h.0))
    }
}

unsafe fn is_process_elevated() -> bool {
    let mut token = HANDLE::default();
    if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
        return false;
    }
    let mut elev = TOKEN_ELEVATION::default();
    let mut ret_len = 0u32;
    let ok = GetTokenInformation(
        token,
        TokenElevation,
        Some((&mut elev as *mut TOKEN_ELEVATION).cast::<c_void>()),
        size_of::<TOKEN_ELEVATION>() as u32,
        &mut ret_len,
    )
    .is_ok();
    let _ = CloseHandle(token);
    ok && elev.TokenIsElevated != 0
}

unsafe fn relaunch_elevated(start_in_tray: bool) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let exe_w: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let params = if start_in_tray {
        w!("--tray --no-elevate")
    } else {
        w!("--no-elevate")
    };
    let res = ShellExecuteW(
        None,
        w!("runas"),
        PCWSTR(exe_w.as_ptr()),
        params,
        PCWSTR::null(),
        SW_SHOWNORMAL,
    );
    (res.0 as usize) > 32
}

pub fn run_gui(start_in_tray: bool, no_elevate: bool) -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        if let Ok(existing) = FindWindowW(WINDOW_CLASS, None) {
            if !existing.0.is_null() {
                let _ = PostMessageW(existing, WM_APP_SHOW_WINDOW, WPARAM(0), LPARAM(0));
                return Ok(());
            }
        }

        if !no_elevate && !is_process_elevated() && relaunch_elevated(start_in_tray) {
            return Ok(());
        }

        let _mutex = CreateMutexW(None, false, w!("Local\\PredatorLiteSingleInstance"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(existing) = FindWindowW(WINDOW_CLASS, None) {
                if !existing.0.is_null() {
                    let _ = PostMessageW(existing, WM_APP_SHOW_WINDOW, WPARAM(0), LPARAM(0));
                }
            }
            return Ok(());
        }

        let hinstance: HINSTANCE = GetModuleHandleW(PCWSTR::null())?.into();
        let class_icon = load_embedded_icon(hinstance, 32).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            hIcon: class_icon,
            lpszClassName: WINDOW_CLASS,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let ex_style = WS_EX_APPWINDOW;
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: WIN_W,
            bottom: Page::default().height(),
        };
        let _ = AdjustWindowRectEx(&mut rect, style, false, ex_style);

        let start_param = Box::into_raw(Box::new(start_in_tray)).cast::<c_void>();
        let hwnd = CreateWindowExW(
            ex_style,
            WINDOW_CLASS,
            WINDOW_TITLE,
            style,
            100,
            100,
            rect.right - rect.left,
            rect.bottom - rect.top,
            None,
            None,
            hinstance,
            Some(start_param),
        )?;

        if !start_in_tray {
            show_and_position_window(hwnd);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if !class_icon.0.is_null() {
            let _ = DestroyIcon(class_icon);
        }
    }
    Ok(())
}

unsafe fn get_ui<'a>(hwnd: HWND) -> Option<&'a mut AppUi> {
    let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
        hwnd,
        windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
    ) as *mut AppUi;
    if ptr.is_null() {
        None
    } else {
        Some(&mut *ptr)
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(ui) = get_ui(hwnd) {
        if ui.taskbar_created_msg != 0 && msg == ui.taskbar_created_msg {
            add_or_update_tray(hwnd, ui, NIM_ADD);
            return LRESULT(0);
        }
    }

    match msg {
        WM_CREATE => {
            let cs = &*(lparam.0 as *const windows::Win32::UI::WindowsAndMessaging::CREATESTRUCTW);
            let start_in_tray = if cs.lpCreateParams.is_null() {
                false
            } else {
                *Box::from_raw(cs.lpCreateParams.cast::<bool>())
            };

            let dpi = GetDpiForWindow(hwnd) as i32;
            let dpi = if dpi > 0 { dpi } else { 96 };
            let taskbar_msg = RegisterWindowMessageW(w!("TaskbarCreated"));
            let mut ui = Box::new(AppUi::new(cs.hInstance, dpi, taskbar_msg));

            let _ = ChangeWindowMessageFilterEx(hwnd, WM_APP_SHOW_WINDOW, MSGFLT_ALLOW, None);
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                WPARAM(ICON_BIG as usize),
                LPARAM(ui.icon_big.0 as isize),
            );
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                WPARAM(ICON_SMALL as usize),
                LPARAM(ui.icon_small.0 as isize),
            );

            if ui.ui_snapshot.config.hotkey_ctrl_alt_p {
                ui.hotkey_registered = RegisterHotKey(
                    hwnd,
                    HOTKEY_TOGGLE_ID,
                    MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                    b'P' as u32,
                )
                .is_ok();
            }

            apply_dark_dwm(hwnd);
            resize_for_dpi(hwnd, dpi, ui.page);

            let _ = register_predator_raw_input(hwnd);
            add_or_update_tray(hwnd, &mut ui, NIM_ADD);

            let worker = WorkerHandle::start(hwnd);
            ui.worker = Some(worker);

            windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
                Box::into_raw(ui) as isize,
            );

            if !start_in_tray {
                let _ = SetTimer(hwnd, TIMER_REFRESH_ID, 2000, None);
            }
            LRESULT(0)
        }
        WM_APP_STATE_UPDATED => {
            if let Some(ui) = get_ui(hwnd) {
                let latest = ui
                    .worker
                    .as_ref()
                    .and_then(|w| w.state.lock().ok().map(|s| s.clone()));
                if let Some(s) = latest {
                    ui.ui_snapshot = s;
                    if ui.dragging_slider.is_none() {
                        if let Some(sn) = ui.ui_snapshot.snapshot.as_ref() {
                            ui.cpu_slider_val = sn.fan.cpu_custom_pct.min(100);
                            ui.gpu_slider_val = sn.fan.gpu_custom_pct.min(100);
                        }
                    }
                    if let Some(kb) = ui.ui_snapshot.snapshot.as_ref().and_then(|s| s.kb_lighting) {
                        if kb.brightness > 0 {
                            ui.last_kb_brightness = kb.brightness.min(100);
                        }
                        if kb.color != [0, 0, 0] {
                            ui.last_kb_color = kb.color;
                        }
                    }
                    add_or_update_tray(hwnd, ui, NIM_MODIFY);
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_APP_SHOW_WINDOW => {
            reopen_window(hwnd);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_REFRESH_ID && IsWindowVisible(hwnd).as_bool() {
                if let Some(ui) = get_ui(hwnd) {
                    ui.send_cmd(WorkerCmd::RefreshRpm);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(ui) = get_ui(hwnd) {
                if !ui.tracking_mouse {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    if TrackMouseEvent(&mut tme).is_ok() {
                        ui.tracking_mouse = true;
                    }
                }
                let (x, y) = lparam_xy(lparam);
                if let Some(slider) = ui.dragging_slider {
                    let val = ui.slider_pct_from_x(slider, x);
                    let changed = if slider == HitTarget::SliderCpu {
                        let old = ui.cpu_slider_val;
                        ui.cpu_slider_val = val;
                        old != val
                    } else {
                        let old = ui.gpu_slider_val;
                        ui.gpu_slider_val = val;
                        old != val
                    };
                    if changed {
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                } else {
                    let hit = ui.hit_test(x, y).filter(|&t| ui.is_target_enabled(t));
                    if hit != ui.hovered {
                        ui.hovered = hit;
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Some(ui) = get_ui(hwnd) {
                ui.tracking_mouse = false;
                if ui.hovered.is_some() || (ui.pressed.is_some() && ui.dragging_slider.is_none()) {
                    ui.hovered = None;
                    if ui.dragging_slider.is_none() {
                        ui.pressed = None;
                    }
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if ((lparam.0 as u32) & 0xFFFF) == HTCLIENT {
                if let Some(ui) = get_ui(hwnd) {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let _ = ScreenToClient(hwnd, &mut pt);
                    let over_interactive = ui.dragging_slider.is_some()
                        || ui
                            .hit_test(pt.x, pt.y)
                            .is_some_and(|t| ui.is_target_enabled(t));
                    let cursor_id = if over_interactive { IDC_HAND } else { IDC_ARROW };
                    if let Ok(cur) = LoadCursorW(None, cursor_id) {
                        SetCursor(cur);
                        return LRESULT(1);
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONDOWN => {
            let need_capture = if let Some(ui) = get_ui(hwnd) {
                let (x, y) = lparam_xy(lparam);
                if let Some(target) = ui.hit_test(x, y).filter(|&t| ui.is_target_enabled(t)) {
                    ui.focused = None;
                    ui.pressed = Some(target);
                    if matches!(target, HitTarget::SliderCpu | HitTarget::SliderGpu) {
                        ui.dragging_slider = Some(target);
                        let val = ui.slider_pct_from_x(target, x);
                        if target == HitTarget::SliderCpu {
                            ui.cpu_slider_val = val;
                        } else {
                            ui.gpu_slider_val = val;
                        }
                    }
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if need_capture {
                let _ = SetCapture(hwnd);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let to_activate = if let Some(ui) = get_ui(hwnd) {
                let (x, y) = lparam_xy(lparam);
                let dragged = ui.dragging_slider.take();
                let pressed = ui.pressed.take();
                if let Some(slider) = dragged {
                    let val = ui.slider_pct_from_x(slider, x);
                    if slider == HitTarget::SliderCpu {
                        ui.cpu_slider_val = val;
                    } else {
                        ui.gpu_slider_val = val;
                    }
                    ui.send_cmd(WorkerCmd::SetFanCustom {
                        cpu: Some(ui.cpu_slider_val),
                        gpu: Some(ui.gpu_slider_val),
                    });
                    None
                } else if let Some(p) = pressed {
                    let released_hit = ui.hit_test(x, y);
                    if released_hit == Some(p) && ui.is_target_enabled(p) {
                        Some(p)
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };
            let _ = ReleaseCapture();
            let _ = InvalidateRect(hwnd, None, false);
            if let Some(target) = to_activate {
                activate_target(hwnd, target);
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if let Some(ui) = get_ui(hwnd) {
                if ui.dragging_slider.is_some() || ui.pressed.is_some() {
                    ui.dragging_slider = None;
                    ui.pressed = None;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_INPUT => {
            if let Some(ev) = parse_raw_input(lparam) {
                enum InputAction {
                    None,
                    Toggle,
                    Refresh,
                }
                let act = if let Some(ui) = get_ui(hwnd) {
                    match ev {
                        HardwareEvent::PredatorSenseKey => {
                            let now = Instant::now();
                            let allow = ui
                                .last_predator_key
                                .map(|prev| now.duration_since(prev) >= Duration::from_millis(350))
                                .unwrap_or(true);
                            if allow {
                                ui.last_predator_key = Some(now);
                                InputAction::Toggle
                            } else {
                                InputAction::None
                            }
                        }
                        HardwareEvent::KbBacklight30sChanged(_)
                        | HardwareEvent::KbBrightnessChanged => InputAction::Refresh,
                        _ => InputAction::None,
                    }
                } else {
                    InputAction::None
                };
                match act {
                    InputAction::Toggle => toggle_window_from_hotkey(hwnd),
                    InputAction::Refresh => {
                        if let Some(ui) = get_ui(hwnd) {
                            ui.send_cmd(WorkerCmd::RefreshAll);
                        }
                    }
                    InputAction::None => {}
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_HOTKEY => {
            if wparam.0 == HOTKEY_TOGGLE_ID as usize {
                toggle_window_from_hotkey(hwnd);
            }
            LRESULT(0)
        }
        WM_APP_TRAY => {
            let ev_code = (lparam.0 as u32) & 0xFFFF;
            match ev_code {
                WM_LBUTTONUP => toggle_window(hwnd),
                WM_RBUTTONUP | WM_CONTEXTMENU => show_tray_menu(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            handle_tray_command(hwnd, id);
            LRESULT(0)
        }
        WM_PAINT => {
            if let Some(ui) = get_ui(hwnd) {
                paint_window(hwnd, ui);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_DPICHANGED => {
            if let Some(ui) = get_ui(hwnd) {
                let new_dpi = (wparam.0 & 0xFFFF) as i32;
                if new_dpi > 0 {
                    ui.apply_dpi(new_dpi);
                    resize_for_dpi(hwnd, new_dpi, ui.page);
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            if let Some(ui) = get_ui(hwnd) {
                let ev = wparam.0 as u32;
                if ev == PBT_APMRESUMEAUTOMATIC || ev == PBT_APMRESUMESUSPEND {
                    let now = Instant::now();
                    let allow = ui
                        .last_resume
                        .map(|prev| now.duration_since(prev) >= Duration::from_secs(3))
                        .unwrap_or(true);
                    if allow {
                        ui.last_resume = Some(now);
                        ui.send_cmd(WorkerCmd::HandleResume);
                    }
                } else if ev == PBT_APMPOWERSTATUSCHANGE {
                    ui.send_cmd(WorkerCmd::SyncPowerMode);
                }
            }
            LRESULT(1)
        }
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                if let Some(ui) = get_ui(hwnd) {
                    remove_tray_icon(hwnd, ui);
                    if let Some(mut w) = ui.worker.take() {
                        w.shutdown();
                    }
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            enum KeyAction {
                Unhandled,
                Handled,
                Activate(HitTarget),
            }
            let act = if let Some(ui) = get_ui(hwnd) {
                let vk = wparam.0 as u16;
                if vk == VK_ESCAPE.0 {
                    KeyAction::Handled
                } else if vk == VK_TAB.0 {
                    let shift = (GetKeyState(VK_SHIFT.0 as i32) & -0x8000i16) != 0;
                    advance_focus(ui, shift);
                    let _ = InvalidateRect(hwnd, None, false);
                    KeyAction::Handled
                } else if vk == VK_SPACE.0 || vk == VK_RETURN.0 {
                    match ui.focused.filter(|&f| ui.is_target_enabled(f)) {
                        Some(f) => KeyAction::Activate(f),
                        None => KeyAction::Unhandled,
                    }
                } else if vk == VK_LEFT.0 || vk == VK_RIGHT.0 {
                    if let Some(HitTarget::Tab(page)) = ui.focused {
                        let next = match page {
                            Page::Performance => Page::Advanced,
                            Page::Advanced => Page::Performance,
                        };
                        KeyAction::Activate(HitTarget::Tab(next))
                    } else if let Some(f @ (HitTarget::SliderCpu | HitTarget::SliderGpu)) = ui.focused {
                        let delta: i16 = if vk == VK_RIGHT.0 { 5 } else { -5 };
                        if f == HitTarget::SliderCpu {
                            ui.cpu_slider_val = (ui.cpu_slider_val as i16 + delta).clamp(0, 100) as u8;
                        } else {
                            ui.gpu_slider_val = (ui.gpu_slider_val as i16 + delta).clamp(0, 100) as u8;
                        }
                        ui.send_cmd(WorkerCmd::SetFanCustom {
                            cpu: Some(ui.cpu_slider_val),
                            gpu: Some(ui.gpu_slider_val),
                        });
                        let _ = InvalidateRect(hwnd, None, false);
                        KeyAction::Handled
                    } else {
                        KeyAction::Unhandled
                    }
                } else {
                    KeyAction::Unhandled
                }
            } else {
                KeyAction::Unhandled
            };
            match act {
                KeyAction::Handled => {
                    if wparam.0 as u16 == VK_ESCAPE.0 {
                        hide_window(hwnd);
                    }
                    return LRESULT(0);
                }
                KeyAction::Activate(t) => {
                    activate_target(hwnd, t);
                    return LRESULT(0);
                }
                KeyAction::Unhandled => {}
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            hide_window(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(hwnd, TIMER_REFRESH_ID);
            let ptr = windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
                0,
            ) as *mut AppUi;
            if !ptr.is_null() {
                let mut ui = Box::from_raw(ptr);
                if ui.hotkey_registered {
                    let _ = UnregisterHotKey(hwnd, HOTKEY_TOGGLE_ID);
                }
                remove_tray_icon(hwnd, &mut ui);
                if let Some(mut w) = ui.worker.take() {
                    w.shutdown();
                }
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn advance_focus(ui: &mut AppUi, backwards: bool) {
    let enabled: Vec<HitTarget> = FOCUS_ORDER
        .iter()
        .copied()
        .filter(|&t| ui.is_target_enabled(t))
        .collect();
    if enabled.is_empty() {
        ui.focused = None;
        return;
    }
    let next_idx = match ui.focused.and_then(|f| enabled.iter().position(|&t| t == f)) {
        Some(idx) => {
            if backwards {
                (idx + enabled.len() - 1) % enabled.len()
            } else {
                (idx + 1) % enabled.len()
            }
        }
        None if backwards => enabled.len() - 1,
        None => 0,
    };
    ui.focused = Some(enabled[next_idx]);
}

unsafe fn activate_target(hwnd: HWND, target: HitTarget) {
    match target {
        HitTarget::Tab(page) => switch_page(hwnd, page),
        HitTarget::BtnChooseBootLogo => match choose_image(hwnd) {
            Ok(Some(path)) => {
                let msg = format!(
                    concat!(
                        "Use \"{}\" as your boot logo?\n\n",
                        "Restart Windows with boot animation enabled to see the new image."
                    ),
                    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy(),
                );
                if confirm_boot_logo(hwnd, &msg) {
                    if let Some(ui) = get_ui(hwnd) {
                        ui.send_cmd(WorkerCmd::SetBootLogo(path));
                    }
                }
            }
            Ok(None) => {}
            Err(error) => {
                let msg: Vec<u16> = error.message().encode_utf16().chain(Some(0)).collect();
                let _ = MessageBoxW(hwnd, PCWSTR(msg.as_ptr()), w!("Boot logo"), MB_OK | MB_ICONERROR);
            }
        },
        HitTarget::BtnRestoreBootLogo => {
            if confirm_boot_logo(hwnd, "Restore the default Acer boot logo?") {
                if let Some(ui) = get_ui(hwnd) {
                    ui.send_cmd(WorkerCmd::RestoreDefaultBootLogo);
                }
            }
        }
        HitTarget::BtnExit => {
            let _ = DestroyWindow(hwnd);
        }
        HitTarget::GpuOptimus | HitTarget::GpuAuto | HitTarget::GpuNvidia => {
            let mode = match target {
                HitTarget::GpuOptimus => GpuMode::Optimus,
                HitTarget::GpuAuto => GpuMode::AutomaticSelect,
                _ => GpuMode::NvidiaGpuOnly,
            };
            let current = get_ui(hwnd)
                .and_then(|ui| ui.snapshot())
                .map(|s| s.settings.gpu_mode);
            if current == Some(mode) {
                return;
            }
            let msg = format!(
                "Switching GPU mode to \"{}\" requires a restart to take effect.\n\nApply now?",
                mode.display_name()
            );
            let wide: Vec<u16> = msg.encode_utf16().chain(Some(0)).collect();
            let ans = MessageBoxW(
                hwnd,
                PCWSTR(wide.as_ptr()),
                w!("Confirm GPU mode change"),
                MB_YESNO | MB_ICONQUESTION,
            );
            if ans == IDYES {
                if let Some(ui) = get_ui(hwnd) {
                    ui.send_cmd(WorkerCmd::SetGpuMode(mode));
                }
            }
        }
        _ => {
            let Some(ui) = get_ui(hwnd) else {
                return;
            };
            match target {
                HitTarget::ModeSlot0 => {
                    let m = if ui.snapshot().map(|s| s.power.ac_online).unwrap_or(true) {
                        OperationMode::Quiet
                    } else {
                        OperationMode::Eco
                    };
                    ui.send_cmd(WorkerCmd::SetMode(m));
                }
                HitTarget::ModeBalanced => ui.send_cmd(WorkerCmd::SetMode(OperationMode::Balanced)),
                HitTarget::ModePerf => ui.send_cmd(WorkerCmd::SetMode(OperationMode::Performance)),
                HitTarget::ModeTurbo => ui.send_cmd(WorkerCmd::SetMode(OperationMode::Turbo)),
                HitTarget::FanAuto => ui.send_cmd(WorkerCmd::SetFanAuto),
                HitTarget::FanMax => ui.send_cmd(WorkerCmd::SetFanMax),
                HitTarget::FanCustom => ui.send_cmd(WorkerCmd::SetFanCustom {
                    cpu: Some(ui.cpu_slider_val),
                    gpu: Some(ui.gpu_slider_val),
                }),
                HitTarget::SliderCpu | HitTarget::SliderGpu => {}
                HitTarget::KbEffect(effect) => {
                    let mut kb = ui
                        .snapshot()
                        .and_then(|s| s.kb_lighting)
                        .unwrap_or_default();
                    kb.effect = effect;
                    kb.direction = 2;
                    if kb.brightness == 0 {
                        kb.brightness = ui.last_kb_brightness.max(35);
                    }
                    if effect.uses_color() && kb.color == [0, 0, 0] {
                        kb.color = ui.last_kb_color;
                    }
                    ui.send_cmd(WorkerCmd::SetKbLighting(kb));
                }
                HitTarget::KbColor(idx) => {
                    let color = KB_COLOR_PRESETS[idx.min(KB_COLOR_PRESETS.len() - 1)].1;
                    ui.last_kb_color = color;
                    let mut kb = ui
                        .snapshot()
                        .and_then(|s| s.kb_lighting)
                        .unwrap_or_default();
                    kb.color = color;
                    if !kb.effect.uses_color() {
                        kb.effect = KbEffect::Static;
                    }
                    if kb.brightness == 0 {
                        kb.brightness = ui.last_kb_brightness.max(35);
                    }
                    ui.send_cmd(WorkerCmd::SetKbLighting(kb));
                }
                HitTarget::KbBrightness(pct) => {
                    if pct > 0 {
                        ui.last_kb_brightness = pct;
                    }
                    let mut kb = ui
                        .snapshot()
                        .and_then(|s| s.kb_lighting)
                        .unwrap_or_default();
                    kb.brightness = pct;
                    if pct > 0 && kb.effect.uses_color() && kb.color == [0, 0, 0] {
                        kb.color = ui.last_kb_color;
                    }
                    ui.send_cmd(WorkerCmd::SetKbLighting(kb));
                }
                HitTarget::KbSpeed(speed) => ui.send_cmd(WorkerCmd::SetKbSpeed(speed)),
                HitTarget::SettingBattery => {
                    let cur = ui
                        .snapshot()
                        .map(|s| s.settings.battery_limit_80.enabled)
                        .unwrap_or(false);
                    ui.send_cmd(WorkerCmd::SetBatteryLimit(!cur));
                }
                HitTarget::SettingUsb => {
                    let cur = ui
                        .snapshot()
                        .map(|s| s.settings.usb_charging.enabled)
                        .unwrap_or(false);
                    ui.send_cmd(WorkerCmd::SetUsbCharging {
                        enable: !cur,
                        cutoff_pct: None,
                    });
                }
                HitTarget::UsbCutoff(pct) => {
                    ui.send_cmd(WorkerCmd::SetUsbCharging {
                        enable: true,
                        cutoff_pct: Some(pct),
                    });
                }
                HitTarget::SettingBoot => {
                    let cur = ui.snapshot().map(|s| s.settings.boot_sound).unwrap_or(false);
                    ui.send_cmd(WorkerCmd::SetBootSound(!cur));
                }
                HitTarget::SettingKb30 => {
                    let cur = ui
                        .snapshot()
                        .map(|s| s.settings.kb_backlight_30s)
                        .unwrap_or(false);
                    ui.send_cmd(WorkerCmd::SetKbBacklight30s(!cur));
                }
                HitTarget::SettingSticky => {
                    let cur = ui.snapshot().map(|s| s.settings.sticky_keys).unwrap_or(false);
                    ui.send_cmd(WorkerCmd::SetStickyKeys(!cur));
                }
                HitTarget::BtnRefresh => ui.send_cmd(WorkerCmd::RefreshAll),
                HitTarget::Tab(_)
                | HitTarget::BtnChooseBootLogo
                | HitTarget::BtnRestoreBootLogo
                | HitTarget::BtnExit
                | HitTarget::GpuOptimus
                | HitTarget::GpuAuto
                | HitTarget::GpuNvidia => {}
            }
        }
    }
}

unsafe fn confirm_boot_logo(hwnd: HWND, message: &str) -> bool {
    let wide: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
    MessageBoxW(
        hwnd,
        PCWSTR(wide.as_ptr()),
        w!("Boot logo"),
        MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
    ) == IDYES
}

unsafe fn handle_tray_command(hwnd: HWND, id: i32) {
    if id == IDM_TRAY_TOGGLE as i32 {
        toggle_window(hwnd);
        return;
    }
    if id == IDM_TRAY_EXIT as i32 {
        let _ = DestroyWindow(hwnd);
        return;
    }
    let Some(ui) = get_ui(hwnd) else {
        return;
    };
    match id {
        x if x == IDM_TRAY_MODE_QUIET as i32 => ui.send_cmd(WorkerCmd::SetMode(OperationMode::Quiet)),
        x if x == IDM_TRAY_MODE_ECO as i32 => ui.send_cmd(WorkerCmd::SetMode(OperationMode::Eco)),
        x if x == IDM_TRAY_MODE_BALANCED as i32 => {
            ui.send_cmd(WorkerCmd::SetMode(OperationMode::Balanced))
        }
        x if x == IDM_TRAY_MODE_PERF as i32 => {
            ui.send_cmd(WorkerCmd::SetMode(OperationMode::Performance))
        }
        x if x == IDM_TRAY_MODE_TURBO as i32 => ui.send_cmd(WorkerCmd::SetMode(OperationMode::Turbo)),
        x if x == IDM_TRAY_FAN_AUTO as i32 => ui.send_cmd(WorkerCmd::SetFanAuto),
        x if x == IDM_TRAY_FAN_MAX as i32 => ui.send_cmd(WorkerCmd::SetFanMax),
        x if x == IDM_TRAY_FAN_CUSTOM as i32 => ui.send_cmd(WorkerCmd::SetFanCustom {
            cpu: Some(ui.cpu_slider_val),
            gpu: Some(ui.gpu_slider_val),
        }),
        x if x == IDM_TRAY_OPT_RESTORE as i32 => {
            let cur = ui.ui_snapshot.config.restore_on_start || ui.ui_snapshot.config.restore_on_wake;
            ui.send_cmd(WorkerCmd::SetRestoreOnStartWake(!cur));
        }
        x if x == IDM_TRAY_OPT_ACDC as i32 => {
            let cur = ui.ui_snapshot.config.auto_switch_ac_dc;
            ui.send_cmd(WorkerCmd::SetAutoSwitchAcDc(!cur));
        }
        x if x == IDM_TRAY_KB_OFF as i32 => {
            let mut kb = ui
                .snapshot()
                .and_then(|s| s.kb_lighting)
                .unwrap_or_default();
            kb.brightness = 0;
            ui.send_cmd(WorkerCmd::SetKbLighting(kb));
        }
        x if x == IDM_TRAY_KB_STATIC as i32
            || x == IDM_TRAY_KB_BREATH as i32
            || x == IDM_TRAY_KB_WAVE as i32
            || x == IDM_TRAY_KB_NEON as i32 =>
        {
            let eff = if x == IDM_TRAY_KB_STATIC as i32 {
                KbEffect::Static
            } else if x == IDM_TRAY_KB_BREATH as i32 {
                KbEffect::Breathing
            } else if x == IDM_TRAY_KB_WAVE as i32 {
                KbEffect::Wave
            } else {
                KbEffect::Neon
            };
            let mut kb = ui
                .snapshot()
                .and_then(|s| s.kb_lighting)
                .unwrap_or_default();
            kb.effect = eff;
            kb.direction = 2;
            if kb.brightness == 0 {
                kb.brightness = ui.last_kb_brightness.max(35);
            }
            if eff.uses_color() && kb.color == [0, 0, 0] {
                kb.color = ui.last_kb_color;
            }
            ui.send_cmd(WorkerCmd::SetKbLighting(kb));
        }
        _ => {}
    }
}

unsafe fn toggle_window(hwnd: HWND) {
    if IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
        hide_window(hwnd);
    } else {
        reopen_window(hwnd);
    }
}

unsafe fn toggle_window_from_hotkey(hwnd: HWND) {
    if GetForegroundWindow() == hwnd && IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
        hide_window(hwnd);
    } else {
        reopen_window(hwnd);
    }
}

unsafe fn reopen_window(hwnd: HWND) {
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
        switch_page(hwnd, Page::default());
    }
    show_and_position_window(hwnd);
    if let Some(ui) = get_ui(hwnd) {
        ui.send_cmd(WorkerCmd::RefreshAll);
    }
    let _ = SetTimer(hwnd, TIMER_REFRESH_ID, 2000, None);
}

unsafe fn switch_page(hwnd: HWND, page: Page) {
    let Some(ui) = get_ui(hwnd) else {
        return;
    };
    ui.focused = match ui.focused {
        Some(HitTarget::Tab(_)) => Some(HitTarget::Tab(page)),
        _ => None,
    };
    if ui.page == page {
        let _ = InvalidateRect(hwnd, None, false);
        return;
    }
    let dpi = ui.layout.dpi;
    ui.page = page;
    ui.layout = Layout::new(dpi, page);
    ui.hovered = None;
    ui.pressed = None;
    resize_for_dpi(hwnd, dpi, page);
    let _ = InvalidateRect(hwnd, None, false);
}

unsafe fn hide_window(hwnd: HWND) {
    let _ = KillTimer(hwnd, TIMER_REFRESH_ID);
    let _ = ShowWindow(hwnd, SW_HIDE);
}

unsafe fn show_and_position_window(hwnd: HWND) {
    let mut win_rc = RECT::default();
    let _ = GetWindowRect(hwnd, &mut win_rc);
    let w = win_rc.right - win_rc.left;
    let h = win_rc.bottom - win_rc.top;

    let mut work = RECT::default();
    if SystemParametersInfoW(
        SPI_GETWORKAREA,
        0,
        Some((&mut work as *mut RECT).cast::<c_void>()),
        Default::default(),
    )
    .is_ok()
    {
        let margin = 14;
        let x = (work.right - w - margin).max(work.left);
        let y = (work.bottom - h - margin).max(work.top);
        let _ = SetWindowPos(hwnd, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER);
    }

    if IsIconic(hwnd).as_bool() {
        let _ = ShowWindow(hwnd, SW_RESTORE);
    } else {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    if !SetForegroundWindow(hwnd).as_bool() {
        // Windows may deny keyboard focus to a background hotkey handler.
        let _ = SetWindowPos(
            hwnd,
            HWND_TOP,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

unsafe fn apply_dark_dwm(hwnd: HWND) {
    let dark: i32 = 1;
    let corner: i32 = DWMWCP_ROUND.0;
    let caption: u32 = COL_SURFACE.to_colorref().0;
    let border: u32 = COL_OUTLINE_VARIANT.to_colorref().0;
    let text: u32 = COL_ON_SURFACE.to_colorref().0;

    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        (&dark as *const i32).cast::<c_void>(),
        size_of::<i32>() as u32,
    );
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        (&corner as *const i32).cast::<c_void>(),
        size_of::<i32>() as u32,
    );
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_CAPTION_COLOR,
        (&caption as *const u32).cast::<c_void>(),
        size_of::<u32>() as u32,
    );
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_BORDER_COLOR,
        (&border as *const u32).cast::<c_void>(),
        size_of::<u32>() as u32,
    );
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_TEXT_COLOR,
        (&text as *const u32).cast::<c_void>(),
        size_of::<u32>() as u32,
    );
}

unsafe fn resize_for_dpi(hwnd: HWND, dpi: i32, page: Page) {
    let scale = |v: i32| (v * dpi + 48) / 96;
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let ex_style = WS_EX_APPWINDOW;
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: scale(WIN_W),
        bottom: scale(page.height()),
    };
    if AdjustWindowRectExForDpi(&mut rect, style, false, ex_style, dpi as u32).is_err() {
        let _ = AdjustWindowRectEx(&mut rect, style, false, ex_style);
    }
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    let mut window = RECT::default();
    let _ = GetWindowRect(hwnd, &mut window);
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let screen = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    let (x, y) = if GetMonitorInfoW(screen, &mut monitor).as_bool() {
        let work = monitor.rcWork;
        (
            window.left.clamp(work.left, (work.right - width).max(work.left)),
            window.top.clamp(work.top, (work.bottom - height).max(work.top)),
        )
    } else {
        (window.left, window.top)
    };
    let _ = SetWindowPos(
        hwnd,
        None,
        x,
        y,
        width,
        height,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
}

struct SegItem {
    target: HitTarget,
    rc: RECT,
    label: &'static str,
    selected: bool,
    enabled: bool,
    tertiary: bool,
}

unsafe fn paint_window(hwnd: HWND, ui: &mut AppUi) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);

    let mut client = RECT::default();
    let _ = GetClientRect(hwnd, &mut client);
    let w = (client.right - client.left).max(0);
    let h = (client.bottom - client.top).max(0);

    if w > 0 && h > 0 {
        let needs_new = ui.canvas.as_ref().map(|c| !c.matches_size(w, h)).unwrap_or(true);
        if needs_new {
            ui.canvas = Canvas::new(hdc, w, h);
        }
        if ui.canvas.is_some() {
            render_m3_frame(ui);
            if let Some(ref c) = ui.canvas {
                c.present(hdc);
            }
        }
    }

    let _ = EndPaint(hwnd, &ps);
}

fn render_m3_frame(ui: &mut AppUi) {
    let l = &ui.layout;
    let s = |v: i32| l.s(v);
    let sn = ui.ui_snapshot.snapshot.as_ref();
    let is_performance = ui.page == Page::Performance;
    let tab_items = [
        SegItem {
            target: HitTarget::Tab(Page::Performance),
            rc: l.tab_segs[0],
            label: "Performance & Fan",
            selected: is_performance,
            enabled: true,
            tertiary: false,
        },
        SegItem {
            target: HitTarget::Tab(Page::Advanced),
            rc: l.tab_segs[1],
            label: "Advanced",
            selected: !is_performance,
            enabled: true,
            tertiary: false,
        },
    ];

    let ac_online = sn.map(|s| s.power.ac_online).unwrap_or(true);
    let slot0_mode = if ac_online {
        OperationMode::Quiet
    } else {
        OperationMode::Eco
    };
    let slot0_label = if ac_online { "Quiet" } else { "Eco" };

    let perf_items = [
        SegItem {
            target: HitTarget::ModeSlot0,
            rc: l.perf_segs[0],
            label: slot0_label,
            selected: sn.is_some_and(|x| x.mode == slot0_mode),
            enabled: ui.is_target_enabled(HitTarget::ModeSlot0),
            tertiary: false,
        },
        SegItem {
            target: HitTarget::ModeBalanced,
            rc: l.perf_segs[1],
            label: "Balanced",
            selected: sn.is_some_and(|x| x.mode == OperationMode::Balanced),
            enabled: ui.is_target_enabled(HitTarget::ModeBalanced),
            tertiary: false,
        },
        SegItem {
            target: HitTarget::ModePerf,
            rc: l.perf_segs[2],
            label: "Performance",
            selected: sn.is_some_and(|x| x.mode == OperationMode::Performance),
            enabled: ui.is_target_enabled(HitTarget::ModePerf),
            tertiary: false,
        },
        SegItem {
            target: HitTarget::ModeTurbo,
            rc: l.perf_segs[3],
            label: "Turbo",
            selected: sn.is_some_and(|x| x.mode == OperationMode::Turbo),
            enabled: ui.is_target_enabled(HitTarget::ModeTurbo),
            tertiary: true,
        },
    ];

    let all_auto = sn.is_some_and(|x| {
        x.fan.cpu_behavior == FanBehavior::Auto && x.fan.gpu_behavior == FanBehavior::Auto
    });
    let all_max = sn.is_some_and(|x| {
        x.fan.cpu_behavior == FanBehavior::Max && x.fan.gpu_behavior == FanBehavior::Max
    });
    let any_custom = sn.is_some_and(|x| {
        x.fan.cpu_behavior == FanBehavior::Custom || x.fan.gpu_behavior == FanBehavior::Custom
    });

    let fan_items = [
        SegItem {
            target: HitTarget::FanAuto,
            rc: l.fans_segs[0],
            label: "Auto",
            selected: all_auto,
            enabled: true,
            tertiary: false,
        },
        SegItem {
            target: HitTarget::FanMax,
            rc: l.fans_segs[1],
            label: "Max",
            selected: all_max,
            enabled: true,
            tertiary: true,
        },
        SegItem {
            target: HitTarget::FanCustom,
            rc: l.fans_segs[2],
            label: "Custom",
            selected: any_custom,
            enabled: true,
            tertiary: false,
        },
    ];

    let gpu_items = [
        SegItem {
            target: HitTarget::GpuOptimus,
            rc: l.gpu_segs[0],
            label: "Optimus",
            selected: sn.is_some_and(|x| x.settings.gpu_mode == GpuMode::Optimus),
            enabled: true,
            tertiary: false,
        },
        SegItem {
            target: HitTarget::GpuAuto,
            rc: l.gpu_segs[1],
            label: "Auto Select",
            selected: sn.is_some_and(|x| x.settings.gpu_mode == GpuMode::AutomaticSelect),
            enabled: true,
            tertiary: false,
        },
        SegItem {
            target: HitTarget::GpuNvidia,
            rc: l.gpu_segs[2],
            label: "NVIDIA Only",
            selected: sn.is_some_and(|x| x.settings.gpu_mode == GpuMode::NvidiaGpuOnly),
            enabled: true,
            tertiary: false,
        },
    ];

    let kb_state = sn.and_then(|x| x.kb_lighting);
    let kb_en = kb_state.is_some();
    let kb_eff = kb_state.map(|k| k.effect);
    let kb_bright = kb_state.map(|k| k.brightness).unwrap_or(0);
    let kb_color = kb_state.map(|k| k.color).unwrap_or([0, 0, 0]);
    let kb_bright_idx: Option<usize> = kb_state.map(|k| match k.brightness {
        0 => 0,
        1..=45 => 1,
        46..=80 => 2,
        _ => 3,
    });
    let kb_items = [
        SegItem {
            target: HitTarget::KbEffect(KbEffect::Static),
            rc: l.kb_segs[0],
            label: "Static",
            selected: kb_en && kb_bright > 0 && kb_eff == Some(KbEffect::Static),
            enabled: kb_en,
            tertiary: false,
        },
        SegItem {
            target: HitTarget::KbEffect(KbEffect::Breathing),
            rc: l.kb_segs[1],
            label: "Breathing",
            selected: kb_en && kb_bright > 0 && kb_eff == Some(KbEffect::Breathing),
            enabled: kb_en,
            tertiary: false,
        },
        SegItem {
            target: HitTarget::KbEffect(KbEffect::Wave),
            rc: l.kb_segs[2],
            label: "Wave",
            selected: kb_en && kb_bright > 0 && kb_eff == Some(KbEffect::Wave),
            enabled: kb_en,
            tertiary: false,
        },
        SegItem {
            target: HitTarget::KbEffect(KbEffect::Neon),
            rc: l.kb_segs[3],
            label: "Neon",
            selected: kb_en && kb_bright > 0 && kb_eff == Some(KbEffect::Neon),
            enabled: kb_en,
            tertiary: false,
        },
    ];

    let kb_speed = kb_state
        .and_then(|kb| kb.animation_speed())
        .or(ui.ui_snapshot.config.kb_speed)
        .unwrap_or(KB_DEFAULT_SPEED);
    let speed_items = std::array::from_fn::<_, 9, _>(|index| {
        let speed = index as u8 + 1;
        let target = HitTarget::KbSpeed(speed);
        let enabled = ui.is_target_enabled(target);
        SegItem {
            target,
            rc: l.kb_speed_segs[index],
            label: KB_SPEED_LABELS[index],
            selected: enabled && speed == kb_speed,
            enabled,
            tertiary: false,
        }
    });

    let cpu_custom_active = sn.is_some_and(|x| x.fan.cpu_behavior == FanBehavior::Custom);
    let gpu_custom_active = sn.is_some_and(|x| x.fan.gpu_behavior == FanBehavior::Custom);

    let batt_on = sn.is_some_and(|x| x.settings.battery_limit_80.enabled);
    let batt_en = ui.is_target_enabled(HitTarget::SettingBattery);
    let usb_on = sn.is_some_and(|x| x.settings.usb_charging.enabled);
    let usb_cutoff = sn.map(|x| x.settings.usb_charging.cutoff_pct).unwrap_or(30);
    let boot_on = sn.is_some_and(|x| x.settings.boot_sound);
    let kb30_on = sn.is_some_and(|x| x.settings.kb_backlight_30s);
    let sticky_on = sn.is_some_and(|x| x.settings.sticky_keys);

    let (ac_text, ac_bg, ac_fg) = match sn {
        Some(x) if x.power.ac_online => ("AC Online", COL_PRIMARY_CONTAINER, COL_ON_PRIMARY_CONTAINER),
        Some(_) => ("On Battery", COL_BATTERY_CONTAINER, COL_ON_BATTERY_CONTAINER),
        None => ("Connecting...", COL_SURFACE_HIGH, COL_ON_SURFACE_VARIANT),
    };

    let mut tab_w = [0i32; 2];
    let mut speed_w = [0i32; 9];
    let mut perf_w = [0i32; 4];
    let mut fan_w = [0i32; 3];
    let mut kb_w = [0i32; 4];
    let mut gpu_w = [0i32; 3];
    let chip_w = {
        let c = ui.canvas.as_ref().expect("canvas present");
        for (i, item) in tab_items.iter().enumerate() {
            tab_w[i] = c.measure_text_width(ui.hfont_label, item.label);
        }
        for (i, item) in speed_items.iter().enumerate() {
            speed_w[i] = c.measure_text_width(ui.hfont_small, item.label);
        }
        for (i, item) in perf_items.iter().enumerate() {
            perf_w[i] = c.measure_text_width(ui.hfont_label, item.label);
        }
        for (i, item) in fan_items.iter().enumerate() {
            fan_w[i] = c.measure_text_width(ui.hfont_label, item.label);
        }
        for (i, item) in kb_items.iter().enumerate() {
            kb_w[i] = c.measure_text_width(ui.hfont_label, item.label);
        }
        for (i, item) in gpu_items.iter().enumerate() {
            gpu_w[i] = c.measure_text_width(ui.hfont_label, item.label);
        }
        [
            c.measure_text_width(ui.hfont_small, "10%"),
            c.measure_text_width(ui.hfont_small, "20%"),
            c.measure_text_width(ui.hfont_small, "30%"),
        ]
    };

    let usb_chips = [
        (10u8, l.chip_usb_10, chip_w[0]),
        (20u8, l.chip_usb_20, chip_w[1]),
        (30u8, l.chip_usb_30, chip_w[2]),
    ];

    let boot_logo_enabled = ui.is_target_enabled(HitTarget::BtnChooseBootLogo);
    let hovered = ui.hovered;
    let pressed = ui.pressed;
    let dragging = ui.dragging_slider;
    let focused = ui.focused.filter(|&target| ui.is_target_enabled(target));
    let cpu_val = ui.cpu_slider_val;
    let gpu_val = ui.gpu_slider_val;

    let draw_row_state = |canvas: &mut Canvas, target: HitTarget, rc: RECT, enabled: bool| {
        if !enabled {
            return;
        }
        let r_row = s(10) as f32;
        if pressed == Some(target) {
            canvas.fill_rounded_rect(rc, r_row, COL_STATE_PRESSED);
        } else if hovered == Some(target) {
            canvas.fill_rounded_rect(rc, r_row, COL_STATE_HOVER);
        }
    };

    let c = ui.canvas.as_mut().expect("canvas present");

    // === PASS A: Analytical SDF Vector Shapes ===
    c.begin_vector_pass();
    c.clear(COL_SURFACE);

    c.fill_rounded_rect(l.header_chip, s(12) as f32, ac_bg);

    draw_segmented_bar(
        c,
        l.tab_bar,
        &tab_items,
        &tab_w,
        hovered,
        pressed,
        s(17) as f32,
        s(9) as f32,
        s(2) as f32,
        s(1) as f32,
    );

    let r_card = s(16) as f32;
    if is_performance {
        c.fill_rounded_rect(l.card_perf, r_card, COL_CARD);
        c.fill_rounded_rect(l.card_fans, r_card, COL_CARD);

        draw_segmented_bar(
            c,
            l.perf_bar,
            &perf_items,
            &perf_w,
            hovered,
            pressed,
            s(17) as f32,
            s(9) as f32,
            s(2) as f32,
            s(1) as f32,
        );
        draw_segmented_bar(
            c,
            l.fans_bar,
            &fan_items,
            &fan_w,
            hovered,
            pressed,
            s(17) as f32,
            s(9) as f32,
            s(2) as f32,
            s(1) as f32,
        );
        draw_m3_slider(
            c,
            l.cpu_track,
            cpu_val,
            cpu_custom_active || dragging == Some(HitTarget::SliderCpu),
            hovered == Some(HitTarget::SliderCpu),
            dragging == Some(HitTarget::SliderCpu),
            l,
        );
        draw_m3_slider(
            c,
            l.gpu_track,
            gpu_val,
            gpu_custom_active || dragging == Some(HitTarget::SliderGpu),
            hovered == Some(HitTarget::SliderGpu),
            dragging == Some(HitTarget::SliderGpu),
            l,
        );
    } else {
        c.fill_rounded_rect(l.card_kb, r_card, COL_CARD);
        c.fill_rounded_rect(l.card_settings, r_card, COL_CARD);
        c.fill_rounded_rect(l.card_gpu, r_card, COL_CARD);

        draw_segmented_bar(
            c,
            l.kb_bar,
            &kb_items,
            &kb_w,
            hovered,
            pressed,
            s(17) as f32,
            s(9) as f32,
            s(2) as f32,
            s(1) as f32,
        );
        draw_segmented_bar(
            c,
            l.gpu_bar,
            &gpu_items,
            &gpu_w,
            hovered,
            pressed,
            s(17) as f32,
            s(9) as f32,
            s(2) as f32,
            s(1) as f32,
        );

        draw_segmented_bar(
            c,
            l.kb_speed_bar,
            &speed_items,
            &speed_w,
            hovered,
            pressed,
            s(13) as f32,
            s(7) as f32,
            s(2) as f32,
            s(1) as f32,
        );

        // Keyboard lighting color swatches & brightness chips
        let kb_color_active = kb_en && kb_bright > 0 && kb_eff.is_some_and(|e| e.uses_color());
        for (idx, (&(_, rgb), &sw_rc)) in KB_COLOR_PRESETS
            .iter()
            .zip(l.kb_swatches.iter())
            .enumerate()
        {
            let target = HitTarget::KbColor(idx);
            let cx = (sw_rc.left + sw_rc.right) as f32 * 0.5;
            let cy = (sw_rc.top + sw_rc.bottom) as f32 * 0.5;
            let sel = kb_color_active && kb_color == rgb;
            let base_col = Rgba::rgb(rgb[0], rgb[1], rgb[2]);
            let fill_col = if kb_en {
                base_col
            } else {
                base_col.with_alpha(96)
            };
            if kb_en && (pressed == Some(target) || hovered == Some(target)) {
                let halo = if pressed == Some(target) {
                    COL_STATE_PRESSED
                } else {
                    COL_STATE_HOVER
                };
                c.fill_circle(cx, cy, s(12) as f32, halo);
            }
            if sel {
                c.fill_circle(cx, cy, s(11) as f32, COL_ON_SURFACE);
                c.fill_circle(cx, cy, s(9) as f32, COL_CARD);
                c.fill_circle(cx, cy, s(7) as f32, fill_col);
            } else {
                c.fill_circle(cx, cy, s(9) as f32, fill_col);
            }
        }

        let r_kb_chip = s(8) as f32;
        for (idx, (&(_, pct), &chip_rc)) in KB_BRIGHTNESS_PRESETS
            .iter()
            .zip(l.kb_bright_chips.iter())
            .enumerate()
        {
            let target = HitTarget::KbBrightness(pct);
            let sel = kb_en && kb_bright_idx == Some(idx);
            if sel {
                c.fill_rounded_rect(chip_rc, r_kb_chip, COL_SECONDARY_CONTAINER);
                if pressed == Some(target) {
                    c.fill_rounded_rect(chip_rc, r_kb_chip, COL_STATE_PRESSED);
                } else if hovered == Some(target) {
                    c.fill_rounded_rect(chip_rc, r_kb_chip, COL_STATE_HOVER);
                }
            } else {
                if kb_en {
                    if pressed == Some(target) {
                        c.fill_rounded_rect(chip_rc, r_kb_chip, COL_STATE_PRESSED);
                    } else if hovered == Some(target) {
                        c.fill_rounded_rect(chip_rc, r_kb_chip, COL_STATE_HOVER);
                    }
                }
                let border = if kb_en {
                    COL_OUTLINE_VARIANT
                } else {
                    COL_ON_SURFACE.with_alpha(31)
                };
                c.stroke_rounded_rect(chip_rc, r_kb_chip, s(1).max(1) as f32, border);
            }
        }

        draw_row_state(c, HitTarget::SettingBattery, l.row_battery, batt_en);
        draw_m3_switch(
            c,
            l.switch_battery,
            batt_on,
            batt_en,
            hovered == Some(HitTarget::SettingBattery),
            pressed == Some(HitTarget::SettingBattery),
            l,
        );
        c.fill_rect(l.div_1, COL_OUTLINE_VARIANT);

        draw_row_state(c, HitTarget::SettingUsb, l.row_usb, true);
        draw_m3_switch(
            c,
            l.switch_usb,
            usb_on,
            true,
            hovered == Some(HitTarget::SettingUsb),
            pressed == Some(HitTarget::SettingUsb),
            l,
        );

        for (pct, chip_rc, tw) in usb_chips {
            let target = HitTarget::UsbCutoff(pct);
            draw_m3_filter_chip(
                c,
                chip_rc,
                usb_on && usb_cutoff == pct,
                usb_on,
                hovered == Some(target),
                pressed == Some(target),
                tw,
                l,
            );
        }
        c.fill_rect(l.div_2, COL_OUTLINE_VARIANT);

        draw_row_state(c, HitTarget::SettingBoot, l.row_boot, true);
        draw_m3_switch(
            c,
            l.switch_boot,
            boot_on,
            true,
            hovered == Some(HitTarget::SettingBoot),
            pressed == Some(HitTarget::SettingBoot),
            l,
        );
        c.fill_rect(l.div_3, COL_OUTLINE_VARIANT);

        draw_row_state(c, HitTarget::SettingKb30, l.row_kb30, true);
        draw_m3_switch(
            c,
            l.switch_kb30,
            kb30_on,
            true,
            hovered == Some(HitTarget::SettingKb30),
            pressed == Some(HitTarget::SettingKb30),
            l,
        );
        c.fill_rect(l.div_4, COL_OUTLINE_VARIANT);

        draw_row_state(c, HitTarget::SettingSticky, l.row_sticky, true);
        draw_m3_switch(
            c,
            l.switch_sticky,
            sticky_on,
            true,
            hovered == Some(HitTarget::SettingSticky),
            pressed == Some(HitTarget::SettingSticky),
            l,
        );


        c.fill_rect(l.div_5, COL_OUTLINE_VARIANT);
        for (target, rc) in [
            (HitTarget::BtnChooseBootLogo, l.btn_choose_boot_logo),
            (HitTarget::BtnRestoreBootLogo, l.btn_restore_boot_logo),
        ] {
            c.fill_rounded_rect(rc, s(10) as f32, COL_SURFACE_HIGH);
            draw_row_state(c, target, rc, boot_logo_enabled);
            c.stroke_rounded_rect(rc, s(10) as f32, s(1).max(1) as f32, COL_OUTLINE_VARIANT);
        }
    }

    let r_btn = s(14) as f32;
    c.fill_rounded_rect(l.btn_refresh, r_btn, COL_SECONDARY_CONTAINER);
    if pressed == Some(HitTarget::BtnRefresh) {
        c.fill_rounded_rect(l.btn_refresh, r_btn, COL_STATE_PRESSED);
    } else if hovered == Some(HitTarget::BtnRefresh) {
        c.fill_rounded_rect(l.btn_refresh, r_btn, COL_STATE_HOVER);
    }

    c.fill_rounded_rect(l.btn_exit, r_btn, COL_SURFACE_HIGH);
    if pressed == Some(HitTarget::BtnExit) {
        c.fill_rounded_rect(l.btn_exit, r_btn, COL_STATE_PRESSED);
    } else if hovered == Some(HitTarget::BtnExit) {
        c.fill_rounded_rect(l.btn_exit, r_btn, COL_STATE_HOVER);
    }
    c.stroke_rounded_rect(l.btn_exit, r_btn, s(1).max(1) as f32, COL_OUTLINE_VARIANT);

    if let Some(foc) = focused {
        let frc = ui.target_rect(foc);
        let r_foc = match foc {
            HitTarget::Tab(_)
            | HitTarget::ModeSlot0
            | HitTarget::ModeBalanced
            | HitTarget::ModePerf
            | HitTarget::ModeTurbo => s(17) as f32,
            HitTarget::FanAuto | HitTarget::FanMax | HitTarget::FanCustom => s(17) as f32,
            HitTarget::KbEffect(_) => s(17) as f32,
            HitTarget::KbColor(_) => s(12) as f32,
            HitTarget::KbBrightness(_) | HitTarget::KbSpeed(_) => s(8) as f32,
            HitTarget::GpuOptimus | HitTarget::GpuAuto | HitTarget::GpuNvidia => s(17) as f32,
            HitTarget::UsbCutoff(_) => s(8) as f32,
            HitTarget::BtnRefresh | HitTarget::BtnExit => s(14) as f32,
            _ => s(10) as f32,
        };
        ui.canvas
            .as_mut()
            .expect("canvas")
            .stroke_rounded_rect(frc, r_foc, s(2).max(1) as f32, COL_PRIMARY);
    }

    // Reborrow immutably for Pass B ClearType text
    let c = ui.canvas.as_ref().expect("canvas present");
    c.draw_text(
        ui.hfont_title,
        COL_ON_SURFACE,
        "Predator Helios Neo 16",
        l.header_title,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );
    c.draw_text(
        ui.hfont_small,
        ac_fg,
        ac_text,
        l.header_chip,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );

    draw_segmented_labels(c, ui.hfont_label, &tab_items, &tab_w, s(14));
    if is_performance {
        c.draw_text(
            ui.hfont_section,
            COL_ON_SURFACE,
            "Performance",
            l.perf_title,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        if let Some(x) = sn {
            let (hint, hint_col) = if x.power.ac_online && !x.power.battery_boost {
                ("Battery < 40%", COL_TERTIARY)
            } else {
                (x.mode.display_name(), COL_ON_SURFACE_VARIANT)
            };
            c.draw_text(
                ui.hfont_small,
                hint_col,
                hint,
                l.perf_hint,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
            );
        }
        draw_segmented_labels(c, ui.hfont_label, &perf_items, &perf_w, s(14));

        c.draw_text(
            ui.hfont_section,
            COL_ON_SURFACE,
            "Fans",
            l.fans_title,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        let rpm_text = match sn {
            Some(x) => format!("CPU {} RPM  ·  GPU {} RPM", x.fan.cpu_rpm, x.fan.gpu_rpm),
            None => "CPU -- RPM  ·  GPU -- RPM".to_string(),
        };
        c.draw_text(
            ui.hfont_small,
            COL_ON_SURFACE_VARIANT,
            &rpm_text,
            l.fans_rpm,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
        );
        draw_segmented_labels(c, ui.hfont_label, &fan_items, &fan_w, s(14));

        c.draw_text(
            ui.hfont_body,
            COL_ON_SURFACE_VARIANT,
            "CPU",
            l.cpu_label,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        c.draw_text(
            ui.hfont_label,
            if cpu_custom_active || dragging == Some(HitTarget::SliderCpu) {
                COL_ON_SURFACE
            } else {
                COL_ON_SURFACE_VARIANT
            },
            &format!("{}%", cpu_val),
            l.cpu_pct,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
        );
        c.draw_text(
            ui.hfont_body,
            COL_ON_SURFACE_VARIANT,
            "GPU",
            l.gpu_label,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        c.draw_text(
            ui.hfont_label,
            if gpu_custom_active || dragging == Some(HitTarget::SliderGpu) {
                COL_ON_SURFACE
            } else {
                COL_ON_SURFACE_VARIANT
            },
            &format!("{}%", gpu_val),
            l.gpu_pct,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
        );
    } else {
        c.draw_text(
            ui.hfont_section,
            COL_ON_SURFACE,
            "Keyboard lighting",
            l.kb_title,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        let kb_hint_text = match (sn, kb_state) {
            (None, _) => String::new(),
            (Some(_), None) => "Unavailable".to_string(),
            (Some(_), Some(kb)) if kb.brightness == 0 => "Off".to_string(),
            (Some(_), Some(kb)) => format!("{}  ·  {}%", kb.effect.display_name(), kb.brightness),
        };
        if !kb_hint_text.is_empty() {
            c.draw_text(
                ui.hfont_small,
                COL_ON_SURFACE_VARIANT,
                &kb_hint_text,
                l.kb_hint,
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
            );
        }
        draw_segmented_labels(c, ui.hfont_label, &kb_items, &kb_w, s(14));
        for (idx, (&(lbl, _), &chip_rc)) in KB_BRIGHTNESS_PRESETS
            .iter()
            .zip(l.kb_bright_chips.iter())
            .enumerate()
        {
            let sel = kb_en && kb_bright_idx == Some(idx);
            let col = if !kb_en {
                COL_ON_SURFACE.with_alpha(97)
            } else if sel {
                COL_ON_SECONDARY_CONTAINER
            } else {
                COL_ON_SURFACE_VARIANT
            };
            c.draw_text(
                ui.hfont_small,
                col,
                lbl,
                chip_rc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }

        c.draw_text(
            ui.hfont_body,
            if kb_eff.is_some_and(KbEffect::uses_speed) {
                COL_ON_SURFACE
            } else {
                COL_ON_SURFACE.with_alpha(97)
            },
            "Effect speed",
            l.kb_speed_label,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        draw_segmented_labels(c, ui.hfont_small, &speed_items, &speed_w, s(11));

        c.draw_text(
            ui.hfont_section,
            COL_ON_SURFACE,
            "Device settings",
            l.settings_title,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        let row_label_rc = |row: RECT| RECT {
            left: row.left + s(10),
            top: row.top,
            right: row.right - s(66),
            bottom: row.bottom,
        };
        c.draw_text(
            ui.hfont_body,
            if batt_en {
                COL_ON_SURFACE
            } else {
                COL_ON_SURFACE.with_alpha(97)
            },
            "Battery charge limit (80%)",
            row_label_rc(l.row_battery),
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        c.draw_text(
            ui.hfont_body,
            COL_ON_SURFACE,
            "Power-off USB charging",
            l.row_usb_label,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        c.draw_text(
            ui.hfont_small,
            if usb_on {
                COL_ON_SURFACE_VARIANT
            } else {
                COL_ON_SURFACE.with_alpha(97)
            },
            "Cutoff battery",
            l.usb_sub_label,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        for (pct, chip_rc, tw) in usb_chips {
            let lbl = match pct {
                10 => "10%",
                20 => "20%",
                _ => "30%",
            };
            let sel = usb_on && usb_cutoff == pct;
            let col = if !usb_on {
                COL_ON_SURFACE.with_alpha(97)
            } else if sel {
                COL_ON_SECONDARY_CONTAINER
            } else {
                COL_ON_SURFACE_VARIANT
            };
            let tx_rc = if sel {
                let ck_pad = s(12);
                let group_w = ck_pad + tw;
                let gx = (chip_rc.left + chip_rc.right - group_w) / 2 + ck_pad;
                RECT {
                    left: gx,
                    top: chip_rc.top,
                    right: chip_rc.right,
                    bottom: chip_rc.bottom,
                }
            } else {
                chip_rc
            };
            c.draw_text(
                ui.hfont_small,
                col,
                lbl,
                tx_rc,
                if sel { DT_LEFT } else { DT_CENTER } | DT_VCENTER | DT_SINGLELINE,
            );
        }
        c.draw_text(
            ui.hfont_body,
            COL_ON_SURFACE,
            "Boot animation & sound",
            row_label_rc(l.row_boot),
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        c.draw_text(
            ui.hfont_body,
            COL_ON_SURFACE,
            "Keyboard backlight 30s",
            row_label_rc(l.row_kb30),
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        c.draw_text(
            ui.hfont_body,
            COL_ON_SURFACE,
            "Sticky Keys",
            row_label_rc(l.row_sticky),
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );

        c.draw_text(
            ui.hfont_body,
            COL_ON_SURFACE,
            "Boot logo",
            l.boot_logo_title,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        c.draw_text(
            ui.hfont_small,
            COL_ON_SURFACE_VARIANT,
            "JPEG/GIF · 1024 × 640 max · <35 MB",
            l.boot_logo_hint,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        let boot_button_fg = if boot_logo_enabled {
            COL_ON_SURFACE
        } else {
            COL_ON_SURFACE.with_alpha(97)
        };
        for (label, rc) in [
            ("Choose…", l.btn_choose_boot_logo),
            ("Restore", l.btn_restore_boot_logo),
        ] {
            c.draw_text(
                ui.hfont_label,
                boot_button_fg,
                label,
                rc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }

        c.draw_text(
            ui.hfont_section,
            COL_ON_SURFACE,
            "GPU mode",
            l.gpu_title,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        c.draw_text(
            ui.hfont_small,
            COL_ON_SURFACE_VARIANT,
            "Restart required",
            l.gpu_hint,
            DT_RIGHT | DT_VCENTER | DT_SINGLELINE,
        );
        draw_segmented_labels(c, ui.hfont_label, &gpu_items, &gpu_w, s(14));
    }

    let foot_col = if ui.ui_snapshot.last_error.is_some() {
        COL_TERTIARY
    } else {
        COL_ON_SURFACE_VARIANT
    };
    c.draw_text(
        ui.hfont_small,
        foot_col,
        &ui.ui_snapshot.status_text,
        l.footer_status,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );
    c.draw_text(
        ui.hfont_label,
        COL_ON_SECONDARY_CONTAINER,
        "Refresh",
        l.btn_refresh,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
    c.draw_text(
        ui.hfont_label,
        COL_ON_SURFACE_VARIANT,
        "Exit",
        l.btn_exit,
        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_segmented_bar(
    c: &mut Canvas,
    bar_rc: RECT,
    items: &[SegItem],
    text_widths: &[i32],
    hovered: Option<HitTarget>,
    pressed: Option<HitTarget>,
    outer_r: f32,
    check_sz: f32,
    check_stroke: f32,
    divider_w: f32,
) {
    c.fill_rounded_rect(bar_rc, outer_r, COL_SURFACE_HIGH);

    let last = items.len().saturating_sub(1);
    for (idx, (item, &tw)) in items.iter().zip(text_widths.iter()).enumerate() {
        let (rtl, rtr, rbr, rbl) = if idx == 0 {
            (outer_r, 0.0, 0.0, outer_r)
        } else if idx == last {
            (0.0, outer_r, outer_r, 0.0)
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };

        if item.selected {
            let fill = if item.tertiary {
                COL_TERTIARY_CONTAINER
            } else {
                COL_SECONDARY_CONTAINER
            };
            c.fill_rounded_rect_corners(item.rc, rtl, rtr, rbr, rbl, fill);
        }

        if item.enabled {
            if pressed == Some(item.target) {
                c.fill_rounded_rect_corners(item.rc, rtl, rtr, rbr, rbl, COL_STATE_PRESSED);
            } else if hovered == Some(item.target) {
                c.fill_rounded_rect_corners(item.rc, rtl, rtr, rbr, rbl, COL_STATE_HOVER);
            }
        }

        if item.selected {
            let ck_gap = check_sz + 4.0;
            let seg_w = (item.rc.right - item.rc.left) as f32;
            let group_w = ck_gap + (tw as f32);
            let start_x = (item.rc.left as f32) + ((seg_w - group_w) * 0.5).max(6.0);
            let ck_cx = start_x + check_sz * 0.45;
            let ck_cy = (item.rc.top + item.rc.bottom) as f32 * 0.5;
            let fg = if item.tertiary {
                COL_ON_TERTIARY_CONTAINER
            } else {
                COL_ON_SECONDARY_CONTAINER
            };
            c.draw_checkmark(ck_cx, ck_cy, check_sz, check_stroke.max(1.5), fg);
        }
    }

    let div_i = (divider_w as i32).max(1);
    for item in items.iter().take(last) {
        c.fill_rect(
            RECT {
                left: item.rc.right,
                top: bar_rc.top + 1,
                right: item.rc.right + div_i,
                bottom: bar_rc.bottom - 1,
            },
            COL_OUTLINE_VARIANT,
        );
    }

    c.stroke_rounded_rect(bar_rc, outer_r, divider_w.max(1.0), COL_OUTLINE_VARIANT);
}

fn draw_segmented_labels(
    c: &Canvas,
    font: HFONT,
    items: &[SegItem],
    text_widths: &[i32],
    check_span: i32,
) {
    for (item, &tw) in items.iter().zip(text_widths.iter()) {
        let fg = if !item.enabled {
            COL_ON_SURFACE.with_alpha(97)
        } else if item.selected {
            if item.tertiary {
                COL_ON_TERTIARY_CONTAINER
            } else {
                COL_ON_SECONDARY_CONTAINER
            }
        } else {
            COL_ON_SURFACE_VARIANT
        };

        if item.selected {
            let seg_w = item.rc.right - item.rc.left;
            let group_w = check_span + tw;
            let start_x = item.rc.left + ((seg_w - group_w) / 2).max(6);
            let rc = RECT {
                left: start_x + check_span,
                top: item.rc.top,
                right: item.rc.right,
                bottom: item.rc.bottom,
            };
            c.draw_text(font, fg, item.label, rc, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
        } else {
            c.draw_text(
                font,
                fg,
                item.label,
                item.rc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }
    }
}

fn draw_m3_slider(
    c: &mut Canvas,
    rc: RECT,
    val: u8,
    active: bool,
    hovered: bool,
    dragging: bool,
    l: &Layout,
) {
    let pad = l.s(4);
    let track_l = rc.left + pad;
    let track_r = rc.right - pad;
    let span = (track_r - track_l).max(1);
    let hx = track_l + ((span * (val.min(100) as i32)) / 100);
    let cy = (rc.top + rc.bottom) / 2;

    let track_h = l.s(12).max(8);
    let track_t = cy - track_h / 2;
    let track_b = track_t + track_h;
    let r_end = (track_h as f32) * 0.5;
    let r_inner = l.s(2).max(1) as f32;

    let handle_w = if dragging {
        l.s(3).max(2)
    } else if hovered {
        l.s(5).max(4)
    } else {
        l.s(4).max(3)
    };
    let handle_h = if dragging { l.s(26) } else { l.s(24) }.max(16);
    let gap = l.s(5).max(3);

    let active_col = if active { COL_PRIMARY } else { COL_OUTLINE };
    let inactive_col = COL_SURFACE_HIGHEST;

    let act_r = hx - handle_w / 2 - gap;
    if act_r - track_l >= l.s(4) {
        c.fill_rounded_rect_corners(
            RECT {
                left: track_l,
                top: track_t,
                right: act_r,
                bottom: track_b,
            },
            r_end,
            r_inner,
            r_inner,
            r_end,
            active_col,
        );
    }

    let inact_l = hx + (handle_w - handle_w / 2) + gap;
    if track_r - inact_l >= l.s(4) {
        c.fill_rounded_rect_corners(
            RECT {
                left: inact_l,
                top: track_t,
                right: track_r,
                bottom: track_b,
            },
            r_inner,
            r_end,
            r_end,
            r_inner,
            inactive_col,
        );
        if track_r - inact_l >= l.s(12) {
            c.fill_circle(
                (track_r - l.s(6)) as f32,
                cy as f32,
                l.s(2).max(1) as f32,
                active_col,
            );
        }
    }

    if hovered || dragging {
        let halo_r = l.s(14) as f32;
        let halo = active_col.with_alpha(if dragging { 42 } else { 24 });
        c.fill_circle(hx as f32, cy as f32, halo_r, halo);
    }

    let handle_rc = RECT {
        left: hx - handle_w / 2,
        top: cy - handle_h / 2,
        right: hx - handle_w / 2 + handle_w,
        bottom: cy - handle_h / 2 + handle_h,
    };
    c.fill_rounded_rect(handle_rc, (handle_w as f32) * 0.5, active_col);
}

fn draw_m3_switch(
    c: &mut Canvas,
    rc: RECT,
    on: bool,
    enabled: bool,
    hovered: bool,
    pressed: bool,
    l: &Layout,
) {
    let h = (rc.bottom - rc.top) as f32;
    let r = h * 0.5;
    let cy = (rc.top + rc.bottom) as f32 * 0.5;

    let cx = if on {
        rc.right as f32 - r
    } else {
        rc.left as f32 + r
    };

    if on {
        let track_col = if enabled {
            COL_PRIMARY
        } else {
            COL_ON_SURFACE.with_alpha(31)
        };
        c.fill_rounded_rect(rc, r, track_col);
        if enabled && (hovered || pressed) {
            c.fill_circle(
                cx,
                cy,
                l.s(17) as f32,
                COL_PRIMARY.with_alpha(if pressed { 40 } else { 24 }),
            );
        }
        let thumb_col = if enabled { COL_ON_PRIMARY } else { COL_SURFACE };
        let thumb_r = l.s(10).max(7) as f32;
        c.fill_circle(cx, cy, thumb_r, thumb_col);
        let ck_col = if enabled {
            COL_PRIMARY
        } else {
            COL_ON_SURFACE.with_alpha(97)
        };
        c.draw_checkmark(cx, cy, l.s(10) as f32, l.s(2).max(1) as f32, ck_col);
    } else {
        let track_col = if enabled {
            COL_SURFACE_HIGHEST
        } else {
            COL_SURFACE_HIGH.with_alpha(31)
        };
        let border_col = if enabled {
            COL_OUTLINE
        } else {
            COL_ON_SURFACE.with_alpha(31)
        };
        c.fill_rounded_rect(rc, r, track_col);
        c.stroke_rounded_rect(rc, r, l.s(2).max(1) as f32, border_col);
        if enabled && (hovered || pressed) {
            c.fill_circle(
                cx,
                cy,
                l.s(17) as f32,
                COL_ON_SURFACE.with_alpha(if pressed { 32 } else { 20 }),
            );
        }
        let thumb_col = if enabled {
            COL_OUTLINE
        } else {
            COL_ON_SURFACE.with_alpha(97)
        };
        let thumb_r = if hovered || pressed {
            l.s(8)
        } else {
            l.s(7)
        }
        .max(5) as f32;
        c.fill_circle(cx, cy, thumb_r, thumb_col);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_m3_filter_chip(
    c: &mut Canvas,
    rc: RECT,
    selected: bool,
    enabled: bool,
    hovered: bool,
    pressed: bool,
    text_w: i32,
    l: &Layout,
) {
    let r = l.s(8) as f32;
    if selected {
        let bg = if enabled {
            COL_SECONDARY_CONTAINER
        } else {
            COL_ON_SURFACE.with_alpha(31)
        };
        c.fill_rounded_rect(rc, r, bg);
        if enabled {
            if pressed {
                c.fill_rounded_rect(rc, r, COL_STATE_PRESSED);
            } else if hovered {
                c.fill_rounded_rect(rc, r, COL_STATE_HOVER);
            }
        }
        let ck_pad = l.s(12);
        let group_w = ck_pad + text_w;
        let gx = (rc.left + rc.right - group_w) / 2;
        let ck_sz = l.s(8) as f32;
        let ck_cx = (gx as f32) + ck_sz * 0.5;
        let ck_cy = (rc.top + rc.bottom) as f32 * 0.5;
        let fg = if enabled {
            COL_ON_SECONDARY_CONTAINER
        } else {
            COL_ON_SURFACE.with_alpha(97)
        };
        c.draw_checkmark(ck_cx, ck_cy, ck_sz, l.s(2).max(1) as f32, fg);
    } else {
        if enabled {
            if pressed {
                c.fill_rounded_rect(rc, r, COL_STATE_PRESSED);
            } else if hovered {
                c.fill_rounded_rect(rc, r, COL_STATE_HOVER);
            }
        }
        let border = if enabled {
            COL_OUTLINE_VARIANT
        } else {
            COL_ON_SURFACE.with_alpha(31)
        };
        c.stroke_rounded_rect(rc, r, l.s(1).max(1) as f32, border);
    }
}

unsafe fn create_ui_font(dpi: i32, pt: i32, weight: i32, face: PCWSTR) -> HFONT {
    let height = -((pt * dpi + 48) / 96);
    CreateFontW(
        height,
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        CLEARTYPE_QUALITY.0 as u32,
        (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
        face,
    )
}

unsafe fn add_or_update_tray(hwnd: HWND, ui: &mut AppUi, msg_id: NOTIFY_ICON_MESSAGE) {
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_UID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_APP_TRAY,
        hIcon: ui.tray_icon,
        ..Default::default()
    };

    let tip = match ui.snapshot() {
        Some(sn) => {
            let fan_lbl = if sn.fan.cpu_behavior == sn.fan.gpu_behavior {
                sn.fan.cpu_behavior.display_name().to_string()
            } else {
                format!(
                    "{}/{}",
                    sn.fan.cpu_behavior.display_name(),
                    sn.fan.gpu_behavior.display_name()
                )
            };
            format!("Predator Lite — {} | Fan {}", sn.mode.display_name(), fan_lbl)
        }
        None => "Predator Lite".to_string(),
    };

    for (dst, src) in nid.szTip.iter_mut().zip(tip.encode_utf16().take(127)) {
        *dst = src;
    }

    let op = if ui.tray_added && msg_id == NIM_MODIFY {
        NIM_MODIFY
    } else {
        NIM_ADD
    };
    if Shell_NotifyIconW(op, &nid).as_bool() {
        ui.tray_added = true;
    }
}

unsafe fn remove_tray_icon(hwnd: HWND, ui: &mut AppUi) {
    if ui.tray_added {
        let nid = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_UID,
            ..Default::default()
        };
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        ui.tray_added = false;
    }
}

unsafe fn show_tray_menu(hwnd: HWND) {
    let Ok(menu) = CreatePopupMenu() else {
        return;
    };

    if let Some(ui) = get_ui(hwnd) {
        let visible = IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool();
        let toggle_lbl = if visible {
            w!("Hide Predator Lite")
        } else {
            w!("Open Predator Lite")
        };
        let _ = AppendMenuW(menu, MF_STRING, IDM_TRAY_TOGGLE, toggle_lbl);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

        if let Some(sn) = ui.snapshot() {
            let allowed = sn.power.allowed_modes(sn.mode_cap);
            let mode_items: &[(OperationMode, usize, PCWSTR)] = if sn.power.ac_online {
                &[
                    (OperationMode::Quiet, IDM_TRAY_MODE_QUIET, w!("Mode: Quiet")),
                    (OperationMode::Balanced, IDM_TRAY_MODE_BALANCED, w!("Mode: Balanced")),
                    (OperationMode::Performance, IDM_TRAY_MODE_PERF, w!("Mode: Performance")),
                    (OperationMode::Turbo, IDM_TRAY_MODE_TURBO, w!("Mode: Turbo")),
                ]
            } else {
                &[
                    (OperationMode::Eco, IDM_TRAY_MODE_ECO, w!("Mode: Eco")),
                    (OperationMode::Balanced, IDM_TRAY_MODE_BALANCED, w!("Mode: Balanced")),
                ]
            };
            for &(m, cmd_id, lbl) in mode_items {
                let mut flags = MF_STRING;
                if sn.mode == m {
                    flags |= MF_CHECKED;
                } else {
                    flags |= MF_UNCHECKED;
                }
                if !allowed.contains(&m) {
                    flags |= MF_GRAYED;
                }
                let _ = AppendMenuW(menu, flags, cmd_id, lbl);
            }
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

            let all_auto =
                sn.fan.cpu_behavior == FanBehavior::Auto && sn.fan.gpu_behavior == FanBehavior::Auto;
            let all_max =
                sn.fan.cpu_behavior == FanBehavior::Max && sn.fan.gpu_behavior == FanBehavior::Max;
            let any_custom = sn.fan.cpu_behavior == FanBehavior::Custom
                || sn.fan.gpu_behavior == FanBehavior::Custom;
            let _ = AppendMenuW(
                menu,
                MF_STRING | if all_auto { MF_CHECKED } else { MF_UNCHECKED },
                IDM_TRAY_FAN_AUTO,
                w!("Fan: Auto"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING | if all_max { MF_CHECKED } else { MF_UNCHECKED },
                IDM_TRAY_FAN_MAX,
                w!("Fan: Max"),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING | if any_custom { MF_CHECKED } else { MF_UNCHECKED },
                IDM_TRAY_FAN_CUSTOM,
                w!("Fan: Custom"),
            );
            if let Some(kb) = sn.kb_lighting {
                if let Ok(kb_menu) = CreatePopupMenu() {
                    let kb_items: &[(bool, usize, PCWSTR)] = &[
                        (kb.brightness == 0, IDM_TRAY_KB_OFF, w!("Off")),
                        (
                            kb.brightness > 0 && kb.effect == KbEffect::Static,
                            IDM_TRAY_KB_STATIC,
                            w!("Static"),
                        ),
                        (
                            kb.brightness > 0 && kb.effect == KbEffect::Breathing,
                            IDM_TRAY_KB_BREATH,
                            w!("Breathing"),
                        ),
                        (
                            kb.brightness > 0 && kb.effect == KbEffect::Wave,
                            IDM_TRAY_KB_WAVE,
                            w!("Wave"),
                        ),
                        (
                            kb.brightness > 0 && kb.effect == KbEffect::Neon,
                            IDM_TRAY_KB_NEON,
                            w!("Neon"),
                        ),
                    ];
                    for &(checked, cmd_id, lbl) in kb_items {
                        let _ = AppendMenuW(
                            kb_menu,
                            MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED },
                            cmd_id,
                            lbl,
                        );
                    }
                    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                    let _ = AppendMenuW(menu, MF_POPUP, kb_menu.0 as usize, w!("Keyboard LED"));
                }
            }
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        }

        let restore_on =
            ui.ui_snapshot.config.restore_on_start || ui.ui_snapshot.config.restore_on_wake;
        let _ = AppendMenuW(
            menu,
            MF_STRING | if restore_on { MF_CHECKED } else { MF_UNCHECKED },
            IDM_TRAY_OPT_RESTORE,
            w!("Auto-Restore on Boot/Wake"),
        );
        let _ = AppendMenuW(
            menu,
            MF_STRING
                | if ui.ui_snapshot.config.auto_switch_ac_dc {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                },
            IDM_TRAY_OPT_ACDC,
            w!("Auto-Switch AC/Battery Mode"),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, IDM_TRAY_EXIT, w!("Exit"));
    }

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let _ = TrackPopupMenu(
        menu,
        TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        0,
        hwnd,
        None,
    );
    let _ = DestroyMenu(menu);
}

unsafe fn create_predator_tray_icon() -> HICON {
    const W: i32 = 32;
    const H: i32 = 32;

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: W,
            biHeight: -H,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut bits_ptr: *mut c_void = ptr::null_mut();
    let Ok(hbm_color) = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) else {
        return HICON::default();
    };
    if bits_ptr.is_null() {
        let _ = DeleteObject(HGDIOBJ(hbm_color.0));
        return HICON::default();
    }

    let pixels = std::slice::from_raw_parts_mut(bits_ptr.cast::<u32>(), (W * H) as usize);
    for y in 0..H {
        for x in 0..W {
            let idx = (y * W + x) as usize;
            let in_box = (2..30).contains(&x) && (2..30).contains(&y);
            if !in_box {
                pixels[idx] = 0x0000_0000;
                continue;
            }
            let corner = (x <= 3 || x >= 28) && (y <= 3 || y >= 28);
            if corner {
                pixels[idx] = 0x0000_0000;
                continue;
            }
            let is_border = x == 2 || x == 29 || y == 2 || y == 29;
            if is_border {
                pixels[idx] = 0xFF00_B4D8;
                continue;
            }
            let stem = (9..=12).contains(&x) && (7..=24).contains(&y);
            let top_bar = (9..=21).contains(&x) && (7..=10).contains(&y);
            let mid_bar = (9..=21).contains(&x) && (14..=17).contains(&y);
            let right_arc = (19..=22).contains(&x) && (8..=16).contains(&y);
            if stem || top_bar || mid_bar || right_arc {
                pixels[idx] = if (10..=11).contains(&x) || (8..=9).contains(&y) {
                    0xFFEB_F0F8
                } else {
                    0xFF00_B4D8
                };
            } else {
                pixels[idx] = 0xFF14_171D;
            }
        }
    }

    let mask_bytes = [0u8; (W * H / 8) as usize];
    let hbm_mask = CreateBitmap(W, H, 1, 1, Some(mask_bytes.as_ptr().cast::<c_void>()));
    let ii = ICONINFO {
        fIcon: true.into(),
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: hbm_mask,
        hbmColor: hbm_color,
    };
    let hicon = CreateIconIndirect(&ii).unwrap_or_default();
    let _ = DeleteObject(HGDIOBJ(hbm_color.0));
    let _ = DeleteObject(HGDIOBJ(hbm_mask.0));
    hicon
}
