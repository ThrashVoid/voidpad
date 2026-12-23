#![allow(dead_code)]
//! Tiny safe-ish wrapper over the GDI+ flat API: anti-aliased shapes and text
//! for the settings window and the on-screen feedback pill.

use super::util::wide;
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::Graphics::GdiPlus::*;

pub fn startup() -> usize {
    let mut token = 0usize;
    let input = GdiplusStartupInput {
        GdiplusVersion: 1,
        DebugEventCallback: 0,
        SuppressBackgroundThread: 0,
        SuppressExternalCodecs: 1,
    };
    unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) };
    token
}

pub fn shutdown(token: usize) {
    if token != 0 {
        unsafe { GdiplusShutdown(token) };
    }
}

pub const fn argb(a: u8, r: u8, g: u8, b: u8) -> u32 {
    ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}
pub const fn rgb(hex: u32) -> u32 {
    0xFF00_0000 | hex
}
pub fn with_alpha(c: u32, a: f32) -> u32 {
    let base = ((c >> 24) & 0xFF) as f32;
    let na = (base * a.clamp(0.0, 1.0)).round() as u32;
    (na << 24) | (c & 0x00FF_FFFF)
}
/// Linear mix of two ARGB colours.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |s: u32| -> u32 {
        let x = ((a >> s) & 0xFF) as f32;
        let y = ((b >> s) & 0xFF) as f32;
        ((x + (y - x) * t).round() as u32) << s
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}

pub struct Font {
    family: *mut GpFontFamily,
    font: *mut GpFont,
}

impl Font {
    /// Tries each family name in turn, so Windows 11's Segoe UI Variable is
    /// used where it exists and Segoe UI elsewhere.
    pub fn new(families: &[&str], px: f32, bold: bool) -> Option<Font> {
        for name in families {
            let w = wide(name);
            let mut fam = std::ptr::null_mut();
            unsafe {
                if GdipCreateFontFamilyFromName(w.as_ptr(), std::ptr::null_mut(), &mut fam) == 0 && !fam.is_null() {
                    let mut font = std::ptr::null_mut();
                    let style = if bold { FontStyleBold } else { FontStyleRegular };
                    let mut st = GdipCreateFont(fam, px, style, UnitPixel, &mut font);
                    if st != 0 && bold {
                        st = GdipCreateFont(fam, px, FontStyleRegular, UnitPixel, &mut font);
                    }
                    if st == 0 && !font.is_null() {
                        return Some(Font { family: fam, font });
                    }
                    GdipDeleteFontFamily(fam);
                }
            }
        }
        None
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteFont(self.font);
            GdipDeleteFontFamily(self.family);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Near,
    Center,
    Far,
}

pub struct Canvas {
    g: *mut GpGraphics,
}

impl Canvas {
    pub fn from_hdc(hdc: HDC, cleartype: bool) -> Option<Canvas> {
        let mut g = std::ptr::null_mut();
        unsafe {
            if GdipCreateFromHDC(hdc, &mut g) != 0 || g.is_null() {
                return None;
            }
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias8x8);
            GdipSetPixelOffsetMode(g, PixelOffsetModeHighQuality);
            GdipSetTextRenderingHint(
                g,
                if cleartype { TextRenderingHintClearTypeGridFit } else { TextRenderingHintAntiAliasGridFit },
            );
        }
        Some(Canvas { g })
    }

    /// Wraps a GDI+ graphics object drawing into a bitmap with alpha.
    pub fn from_graphics(g: *mut GpGraphics) -> Option<Canvas> {
        if g.is_null() {
            return None;
        }
        unsafe {
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias8x8);
            GdipSetPixelOffsetMode(g, PixelOffsetModeHighQuality);
            GdipSetTextRenderingHint(g, TextRenderingHintAntiAliasGridFit);
        }
        Some(Canvas { g })
    }

    pub fn clear(&self, c: u32) {
        unsafe { GdipGraphicsClear(self.g, c) };
    }

    fn rr_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut GpPath {
        let mut p = std::ptr::null_mut();
        unsafe {
            GdipCreatePath(0, &mut p);
            let r = r.min(w / 2.0).min(h / 2.0).max(0.01);
            let d = r * 2.0;
            GdipAddPathArc(p, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(p, x + w - d, y, d, d, 270.0, 90.0);
            GdipAddPathArc(p, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(p, x, y + h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(p);
        }
        p
    }

    pub fn fill_rrect(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: u32) {
        unsafe {
            let p = Self::rr_path(x, y, w, h, r);
            let mut b = std::ptr::null_mut();
            GdipCreateSolidFill(c, &mut b);
            GdipFillPath(self.g, b as *mut GpBrush, p);
            GdipDeleteBrush(b as *mut GpBrush);
            GdipDeletePath(p);
        }
    }

    /// Vertical or diagonal gradient fill of a rounded rectangle.
    pub fn fill_rrect_gradient(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c1: u32, c2: u32, horizontal: bool) {
        unsafe {
            let p = Self::rr_path(x, y, w, h, r);
            let rect = RectF { X: x - 1.0, Y: y - 1.0, Width: w + 2.0, Height: h + 2.0 };
            let mut b = std::ptr::null_mut();
            // LinearGradientModeHorizontal = 0, Vertical = 1, ForwardDiagonal = 2
            GdipCreateLineBrushFromRect(&rect, c1, c2, if horizontal { 0 } else { 2 }, WrapModeTileFlipXY, &mut b);
            GdipFillPath(self.g, b as *mut GpBrush, p);
            GdipDeleteBrush(b as *mut GpBrush);
            GdipDeletePath(p);
        }
    }

    pub fn stroke_rrect(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: u32, width: f32) {
        unsafe {
            let p = Self::rr_path(x, y, w, h, r);
            let mut pen = std::ptr::null_mut();
            GdipCreatePen1(c, width, UnitPixel, &mut pen);
            GdipDrawPath(self.g, pen, p);
            GdipDeletePen(pen);
            GdipDeletePath(p);
        }
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, r: f32, c: u32) {
        unsafe {
            let mut b = std::ptr::null_mut();
            GdipCreateSolidFill(c, &mut b);
            GdipFillEllipse(self.g, b as *mut GpBrush, cx - r, cy - r, r * 2.0, r * 2.0);
            GdipDeleteBrush(b as *mut GpBrush);
        }
    }

    pub fn stroke_circle(&self, cx: f32, cy: f32, r: f32, c: u32, width: f32) {
        unsafe {
            let mut pen = std::ptr::null_mut();
            GdipCreatePen1(c, width, UnitPixel, &mut pen);
            GdipDrawEllipse(self.g, pen, cx - r, cy - r, r * 2.0, r * 2.0);
            GdipDeletePen(pen);
        }
    }

    pub fn arc(&self, cx: f32, cy: f32, r: f32, start: f32, sweep: f32, c: u32, width: f32) {
        unsafe {
            let mut pen = std::ptr::null_mut();
            GdipCreatePen1(c, width, UnitPixel, &mut pen);
            GdipSetPenLineCap197819(pen, LineCapRound, LineCapRound, 0);
            GdipDrawArc(self.g, pen, cx - r, cy - r, r * 2.0, r * 2.0, start, sweep);
            GdipDeletePen(pen);
        }
    }

    pub fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, c: u32, width: f32) {
        unsafe {
            let mut pen = std::ptr::null_mut();
            GdipCreatePen1(c, width, UnitPixel, &mut pen);
            GdipSetPenLineCap197819(pen, LineCapRound, LineCapRound, 0);
            GdipDrawLine(self.g, pen, x1, y1, x2, y2);
            GdipDeletePen(pen);
        }
    }

    pub fn polygon(&self, pts: &[(f32, f32)], c: u32) {
        let v: Vec<PointF> = pts.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect();
        unsafe {
            let mut b = std::ptr::null_mut();
            GdipCreateSolidFill(c, &mut b);
            GdipFillPolygon(self.g, b as *mut GpBrush, v.as_ptr(), v.len() as i32, 0);
            GdipDeleteBrush(b as *mut GpBrush);
        }
    }

    pub fn rect(&self, x: f32, y: f32, w: f32, h: f32, c: u32) {
        unsafe {
            let mut b = std::ptr::null_mut();
            GdipCreateSolidFill(c, &mut b);
            GdipFillRectangle(self.g, b as *mut GpBrush, x, y, w, h);
            GdipDeleteBrush(b as *mut GpBrush);
        }
    }

    /// Single-line text in a box, trimmed with an ellipsis if it does not fit.
    pub fn text(&self, s: &str, font: &Font, x: f32, y: f32, w: f32, h: f32, c: u32, halign: Align) {
        let ws: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let mut fmt = std::ptr::null_mut();
            GdipCreateStringFormat(0, 0, &mut fmt);
            let a = match halign {
                Align::Near => 0,
                Align::Center => StringAlignmentCenter,
                Align::Far => 2,
            };
            GdipSetStringFormatAlign(fmt, a);
            GdipSetStringFormatLineAlign(fmt, StringAlignmentCenter);
            GdipSetStringFormatFlags(fmt, StringFormatFlagsNoWrap);
            GdipSetStringFormatTrimming(fmt, StringTrimmingEllipsisCharacter);
            let mut b = std::ptr::null_mut();
            GdipCreateSolidFill(c, &mut b);
            let r = RectF { X: x, Y: y, Width: w, Height: h };
            GdipDrawString(self.g, ws.as_ptr(), ws.len() as i32, font.font, &r, fmt, b as *const GpBrush);
            GdipDeleteBrush(b as *mut GpBrush);
            GdipDeleteStringFormat(fmt);
        }
    }

    pub fn measure(&self, s: &str, font: &Font) -> f32 {
        let ws: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let mut fmt = std::ptr::null_mut();
            GdipCreateStringFormat(0, 0, &mut fmt);
            GdipSetStringFormatFlags(fmt, StringFormatFlagsNoWrap);
            let layout = RectF { X: 0.0, Y: 0.0, Width: 10000.0, Height: 1000.0 };
            let mut out = RectF { X: 0.0, Y: 0.0, Width: 0.0, Height: 0.0 };
            GdipMeasureString(self.g, ws.as_ptr(), ws.len() as i32, font.font, &layout, fmt, &mut out, std::ptr::null_mut(), std::ptr::null_mut());
            GdipDeleteStringFormat(fmt);
            out.Width
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe { GdipDeleteGraphics(self.g) };
    }
}

// ---- Glyphs drawn as shapes, so they look the same on every Windows build ----

pub fn glyph_play(c: &Canvas, cx: f32, cy: f32, s: f32, col: u32) {
    c.polygon(&[(cx - s * 0.32, cy - s * 0.42), (cx + s * 0.45, cy), (cx - s * 0.32, cy + s * 0.42)], col);
}

pub fn glyph_pause(c: &Canvas, cx: f32, cy: f32, s: f32, col: u32) {
    let w = s * 0.22;
    let h = s * 0.8;
    c.fill_rrect(cx - s * 0.32, cy - h / 2.0, w, h, w * 0.3, col);
    c.fill_rrect(cx + s * 0.1, cy - h / 2.0, w, h, w * 0.3, col);
}

pub fn glyph_play_pause(c: &Canvas, cx: f32, cy: f32, s: f32, col: u32) {
    glyph_play(c, cx - s * 0.22, cy, s * 0.75, col);
    let w = s * 0.12;
    let h = s * 0.6;
    c.fill_rrect(cx + s * 0.2, cy - h / 2.0, w, h, w * 0.3, col);
    c.fill_rrect(cx + s * 0.4, cy - h / 2.0, w, h, w * 0.3, col);
}

pub fn glyph_next(c: &Canvas, cx: f32, cy: f32, s: f32, col: u32) {
    let h = s * 0.7;
    c.polygon(&[(cx - s * 0.38, cy - h / 2.0), (cx + s * 0.18, cy), (cx - s * 0.38, cy + h / 2.0)], col);
    let w = s * 0.14;
    c.fill_rrect(cx + s * 0.22, cy - h / 2.0, w, h, w * 0.35, col);
}

pub fn glyph_prev(c: &Canvas, cx: f32, cy: f32, s: f32, col: u32) {
    let h = s * 0.7;
    c.polygon(&[(cx + s * 0.38, cy - h / 2.0), (cx - s * 0.18, cy), (cx + s * 0.38, cy + h / 2.0)], col);
    let w = s * 0.14;
    c.fill_rrect(cx - s * 0.36, cy - h / 2.0, w, h, w * 0.35, col);
}

pub fn glyph_volume(c: &Canvas, cx: f32, cy: f32, s: f32, col: u32, up: bool) {
    let x0 = cx - s * 0.42;
    c.fill_rrect(x0, cy - s * 0.15, s * 0.2, s * 0.3, s * 0.04, col);
    c.polygon(&[(x0 + s * 0.12, cy - s * 0.15), (x0 + s * 0.42, cy - s * 0.4), (x0 + s * 0.42, cy + s * 0.4), (x0 + s * 0.12, cy + s * 0.15)], col);
    let sw = (s * 0.09).max(1.2);
    c.arc(cx + s * 0.02, cy, s * 0.2, -45.0, 90.0, col, sw);
    if up {
        c.arc(cx + s * 0.02, cy, s * 0.38, -45.0, 90.0, col, sw);
    }
}

/// VoidPad's mark: a dark tile with a glowing ring and a play notch.
pub fn logo(c: &Canvas, x: f32, y: f32, s: f32) {
    c.fill_rrect_gradient(x, y, s, s, s * 0.24, rgb(0x2A2440), rgb(0x0B0C12), false);
    c.stroke_rrect(x + 0.5, y + 0.5, s - 1.0, s - 1.0, s * 0.24, argb(40, 255, 255, 255), 1.0);
    let (cx, cy) = (x + s / 2.0, y + s / 2.0);
    let r = s * 0.3;
    c.stroke_circle(cx, cy, r, argb(60, 155, 140, 255), s * 0.13);
    c.arc(cx, cy, r, 200.0, 250.0, rgb(0xA89BFF), s * 0.075);
    c.arc(cx, cy, r, 60.0, 90.0, rgb(0x6EE7F2), s * 0.075);
    glyph_play(c, cx + s * 0.02, cy, s * 0.26, rgb(0xF4F4F8));
}
