use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;

use windows::Win32::Foundation::{COLORREF, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DRAW_TEXT_FORMAT, DT_NOPREFIX, DeleteDC, DeleteObject, DrawTextW, GdiFlush,
    GetTextExtentPoint32W, HBITMAP, HDC, HFONT, HGDIOBJ, SRCCOPY, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    pub const fn to_colorref(self) -> COLORREF {
        COLORREF((self.r as u32) | ((self.g as u32) << 8) | ((self.b as u32) << 16))
    }
}

// Material Design 3 Dark Tonal Palette — Glacial Cyan Seed
pub const COL_SURFACE: Rgba = Rgba::rgb(16, 20, 23);
pub const COL_CARD: Rgba = Rgba::rgb(28, 32, 36);
pub const COL_SURFACE_HIGH: Rgba = Rgba::rgb(38, 43, 48);
pub const COL_SURFACE_HIGHEST: Rgba = Rgba::rgb(49, 54, 60);

pub const COL_PRIMARY: Rgba = Rgba::rgb(127, 212, 255);
pub const COL_ON_PRIMARY: Rgba = Rgba::rgb(0, 53, 71);
pub const COL_PRIMARY_CONTAINER: Rgba = Rgba::rgb(0, 77, 96);
pub const COL_ON_PRIMARY_CONTAINER: Rgba = Rgba::rgb(197, 231, 255);

pub const COL_SECONDARY_CONTAINER: Rgba = Rgba::rgb(52, 73, 85);
pub const COL_ON_SECONDARY_CONTAINER: Rgba = Rgba::rgb(207, 230, 244);

pub const COL_TERTIARY: Rgba = Rgba::rgb(255, 179, 180);
pub const COL_TERTIARY_CONTAINER: Rgba = Rgba::rgb(115, 34, 41);
pub const COL_ON_TERTIARY_CONTAINER: Rgba = Rgba::rgb(255, 218, 217);

pub const COL_BATTERY_CONTAINER: Rgba = Rgba::rgb(66, 51, 20);
pub const COL_ON_BATTERY_CONTAINER: Rgba = Rgba::rgb(242, 194, 101);

pub const COL_ON_SURFACE: Rgba = Rgba::rgb(224, 227, 232);
pub const COL_ON_SURFACE_VARIANT: Rgba = Rgba::rgb(191, 200, 206);
pub const COL_OUTLINE: Rgba = Rgba::rgb(137, 146, 152);
pub const COL_OUTLINE_VARIANT: Rgba = Rgba::rgb(63, 72, 78);

pub const COL_STATE_HOVER: Rgba = Rgba::rgba(224, 227, 232, 20);
pub const COL_STATE_PRESSED: Rgba = Rgba::rgba(224, 227, 232, 32);

pub struct Canvas {
    hdc: HDC,
    hbm: HBITMAP,
    old_hbm: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl Canvas {
    pub fn new(ref_hdc: HDC, width: i32, height: i32) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        unsafe {
            let hdc = CreateCompatibleDC(ref_hdc);
            if hdc.0.is_null() {
                return None;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height, // top-down BGRA
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits_ptr: *mut c_void = ptr::null_mut();
            let Ok(hbm) = CreateDIBSection(ref_hdc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
            else {
                let _ = DeleteDC(hdc);
                return None;
            };
            if hbm.0.is_null() || bits_ptr.is_null() {
                if !hbm.0.is_null() {
                    let _ = DeleteObject(HGDIOBJ(hbm.0));
                }
                let _ = DeleteDC(hdc);
                return None;
            }
            let old_hbm = SelectObject(hdc, HGDIOBJ(hbm.0));
            Some(Self {
                hdc,
                hbm,
                old_hbm,
                bits: bits_ptr.cast::<u8>(),
                width,
                height,
            })
        }
    }

    pub fn matches_size(&self, w: i32, h: i32) -> bool {
        self.width == w && self.height == h
    }

    pub fn begin_vector_pass(&self) {
        unsafe {
            let _ = GdiFlush();
        }
    }

    pub fn clear(&mut self, c: Rgba) {
        let total = (self.width as usize) * (self.height as usize);
        let px = unsafe { std::slice::from_raw_parts_mut(self.bits, total * 4) };
        for chunk in px.chunks_exact_mut(4) {
            chunk[0] = c.b;
            chunk[1] = c.g;
            chunk[2] = c.r;
            chunk[3] = 255;
        }
    }

    #[inline]
    fn blend_pixel(&mut self, x: i32, y: i32, c: Rgba, cov: f32) {
        if x < 0 || y < 0 || x >= self.width || y >= self.height || cov <= 0.0 || c.a == 0 {
            return;
        }
        let alpha = ((c.a as f32) * (1.0 / 255.0) * cov).clamp(0.0, 1.0);
        if alpha <= 0.0 {
            return;
        }
        let idx = ((y * self.width + x) * 4) as usize;
        unsafe {
            let p = self.bits.add(idx);
            if alpha >= 0.999 {
                *p = c.b;
                *p.add(1) = c.g;
                *p.add(2) = c.r;
                *p.add(3) = 255;
            } else {
                let inv = 1.0 - alpha;
                let db = *p as f32;
                let dg = *p.add(1) as f32;
                let dr = *p.add(2) as f32;
                *p = (db * inv + (c.b as f32) * alpha + 0.5).clamp(0.0, 255.0) as u8;
                *p.add(1) = (dg * inv + (c.g as f32) * alpha + 0.5).clamp(0.0, 255.0) as u8;
                *p.add(2) = (dr * inv + (c.r as f32) * alpha + 0.5).clamp(0.0, 255.0) as u8;
                *p.add(3) = 255;
            }
        }
    }

    pub fn fill_rect(&mut self, rc: RECT, c: Rgba) {
        if c.a == 0 {
            return;
        }
        let x0 = rc.left.max(0);
        let y0 = rc.top.max(0);
        let x1 = rc.right.min(self.width);
        let y1 = rc.bottom.min(self.height);
        for y in y0..y1 {
            for x in x0..x1 {
                self.blend_pixel(x, y, c, 1.0);
            }
        }
    }

    pub fn fill_rounded_rect(&mut self, rc: RECT, radius: f32, c: Rgba) {
        self.fill_rounded_rect_corners(rc, radius, radius, radius, radius, c);
    }

    pub fn fill_rounded_rect_corners(
        &mut self,
        rc: RECT,
        r_tl: f32,
        r_tr: f32,
        r_br: f32,
        r_bl: f32,
        c: Rgba,
    ) {
        if c.a == 0 || rc.right <= rc.left || rc.bottom <= rc.top {
            return;
        }
        let x0_f = rc.left as f32;
        let y0_f = rc.top as f32;
        let x1_f = rc.right as f32;
        let y1_f = rc.bottom as f32;
        let cx = (x0_f + x1_f) * 0.5;
        let cy = (y0_f + y1_f) * 0.5;
        let hx = (x1_f - x0_f) * 0.5;
        let hy = (y1_f - y0_f) * 0.5;
        let max_r = hx.min(hy);

        let x0 = (rc.left - 1).max(0);
        let y0 = (rc.top - 1).max(0);
        let x1 = (rc.right + 1).min(self.width);
        let y1 = (rc.bottom + 1).min(self.height);

        for y in y0..y1 {
            let py = (y as f32 + 0.5) - cy;
            for x in x0..x1 {
                let px = (x as f32 + 0.5) - cx;
                let r = if px < 0.0 {
                    if py < 0.0 { r_tl } else { r_bl }
                } else if py < 0.0 {
                    r_tr
                } else {
                    r_br
                }
                .clamp(0.0, max_r);

                let qx = px.abs() - (hx - r);
                let qy = py.abs() - (hy - r);
                let sdf = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
                let cov = smooth_coverage(sdf);
                if cov > 0.0 {
                    self.blend_pixel(x, y, c, cov);
                }
            }
        }
    }

    pub fn stroke_rounded_rect(&mut self, rc: RECT, radius: f32, thickness: f32, c: Rgba) {
        if c.a == 0 || thickness <= 0.0 || rc.right <= rc.left || rc.bottom <= rc.top {
            return;
        }
        let x0_f = rc.left as f32;
        let y0_f = rc.top as f32;
        let x1_f = rc.right as f32;
        let y1_f = rc.bottom as f32;
        let cx = (x0_f + x1_f) * 0.5;
        let cy = (y0_f + y1_f) * 0.5;
        let hx = (x1_f - x0_f) * 0.5;
        let hy = (y1_f - y0_f) * 0.5;
        let r = radius.clamp(0.0, hx.min(hy));
        let half_t = thickness * 0.5;

        let x0 = (rc.left - 2).max(0);
        let y0 = (rc.top - 2).max(0);
        let x1 = (rc.right + 2).min(self.width);
        let y1 = (rc.bottom + 2).min(self.height);

        for y in y0..y1 {
            let py = (y as f32 + 0.5) - cy;
            for x in x0..x1 {
                let px = (x as f32 + 0.5) - cx;
                let qx = px.abs() - (hx - r);
                let qy = py.abs() - (hy - r);
                let outer_sdf = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
                let ring_sdf = (outer_sdf + half_t).abs() - half_t;
                let cov = smooth_coverage(ring_sdf);
                if cov > 0.0 {
                    self.blend_pixel(x, y, c, cov);
                }
            }
        }
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, c: Rgba) {
        if c.a == 0 || r <= 0.0 {
            return;
        }
        let x0 = ((cx - r - 1.5).floor() as i32).max(0);
        let y0 = ((cy - r - 1.5).floor() as i32).max(0);
        let x1 = ((cx + r + 1.5).ceil() as i32).min(self.width);
        let y1 = ((cy + r + 1.5).ceil() as i32).min(self.height);

        for y in y0..y1 {
            let dy = (y as f32 + 0.5) - cy;
            for x in x0..x1 {
                let dx = (x as f32 + 0.5) - cx;
                let sdf = dx.hypot(dy) - r;
                let cov = smooth_coverage(sdf);
                if cov > 0.0 {
                    self.blend_pixel(x, y, c, cov);
                }
            }
        }
    }

    pub fn draw_checkmark(&mut self, cx: f32, cy: f32, size: f32, thickness: f32, c: Rgba) {
        if c.a == 0 || size <= 0.0 || thickness <= 0.0 {
            return;
        }
        let p0x = cx - 0.36 * size;
        let p0y = cy + 0.02 * size;
        let p1x = cx - 0.09 * size;
        let p1y = cy + 0.28 * size;
        let p2x = cx + 0.38 * size;
        let p2y = cy - 0.24 * size;
        let half_t = thickness * 0.5;

        let min_x = p0x.min(p1x).min(p2x) - half_t - 1.5;
        let max_x = p0x.max(p1x).max(p2x) + half_t + 1.5;
        let min_y = p0y.min(p1y).min(p2y) - half_t - 1.5;
        let max_y = p0y.max(p1y).max(p2y) + half_t + 1.5;

        let x0 = (min_x.floor() as i32).max(0);
        let y0 = (min_y.floor() as i32).max(0);
        let x1 = (max_x.ceil() as i32).min(self.width);
        let y1 = (max_y.ceil() as i32).min(self.height);

        for y in y0..y1 {
            let py = y as f32 + 0.5;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let d1 = dist_to_segment(px, py, p0x, p0y, p1x, p1y);
                let d2 = dist_to_segment(px, py, p1x, p1y, p2x, p2y);
                let sdf = d1.min(d2) - half_t;
                let cov = smooth_coverage(sdf);
                if cov > 0.0 {
                    self.blend_pixel(x, y, c, cov);
                }
            }
        }
    }

    pub fn measure_text_width(&self, font: HFONT, text: &str) -> i32 {
        if text.is_empty() {
            return 0;
        }
        unsafe {
            let old_f = SelectObject(self.hdc, HGDIOBJ(font.0));
            let wide: Vec<u16> = text.encode_utf16().collect();
            let mut sz = SIZE::default();
            let _ = GetTextExtentPoint32W(self.hdc, &wide, &mut sz);
            let _ = SelectObject(self.hdc, old_f);
            sz.cx
        }
    }

    pub fn draw_text(
        &self,
        font: HFONT,
        color: Rgba,
        text: &str,
        mut rc: RECT,
        flags: DRAW_TEXT_FORMAT,
    ) {
        if text.is_empty() {
            return;
        }
        unsafe {
            let _ = SetBkMode(self.hdc, TRANSPARENT);
            let old_f = SelectObject(self.hdc, HGDIOBJ(font.0));
            let _ = SetTextColor(self.hdc, color.to_colorref());
            let mut wide: Vec<u16> = text.encode_utf16().collect();
            let _ = DrawTextW(self.hdc, &mut wide, &mut rc, flags | DT_NOPREFIX);
            let _ = SelectObject(self.hdc, old_f);
        }
    }

    pub fn present(&self, dst_hdc: HDC) {
        unsafe {
            let _ = BitBlt(
                dst_hdc,
                0,
                0,
                self.width,
                self.height,
                self.hdc,
                0,
                0,
                SRCCOPY,
            );
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            if !self.hdc.0.is_null() {
                if !self.old_hbm.0.is_null() {
                    let _ = SelectObject(self.hdc, self.old_hbm);
                }
                if !self.hbm.0.is_null() {
                    let _ = DeleteObject(HGDIOBJ(self.hbm.0));
                }
                let _ = DeleteDC(self.hdc);
            }
        }
    }
}

#[inline]
fn smooth_coverage(sdf: f32) -> f32 {
    let t = ((0.6 - sdf) * (1.0 / 1.2)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn dist_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let len_sq = vx * vx + vy * vy;
    if len_sq <= 1e-6 {
        return (px - ax).hypot(py - ay);
    }
    let t = (((px - ax) * vx + (py - ay) * vy) / len_sq).clamp(0.0, 1.0);
    (px - (ax + t * vx)).hypot(py - (ay + t * vy))
}
