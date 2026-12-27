//! Drawing: GDI+ for smooth shapes and GDI for text, because Windows' own text
//! is sharper. All positions are in 96-DPI pixels; `Canvas` and `Text` scale them.

use super::util::wide;
use crate::theme::Color;
use crate::view::{Measure, Rect, Style};
use crate::wordmark::Step;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{POINT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Graphics::GdiPlus::*;

const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E_200B;

pub fn startup() -> usize {
    let mut token = 0usize;
    let input =
        GdiplusStartupInput { GdiplusVersion: 1, DebugEventCallback: 0, SuppressBackgroundThread: 0, SuppressExternalCodecs: 1 };
    unsafe { GdiplusStartup(&mut token, &input, null_mut()) };
    token
}

pub fn shutdown(token: usize) {
    if token != 0 {
        unsafe { GdiplusShutdown(token) };
    }
}

pub fn colorref(c: Color) -> u32 {
    ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF)
}

// ---- Pictures in memory ------------------------------------------------------

/// A 32-bit picture that GDI, GDI+ and the program itself can draw on.
pub struct Bitmap {
    pub dc: HDC,
    handle: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    pub w: i32,
    pub h: i32,
}

impl Bitmap {
    pub fn new(w: i32, h: i32) -> Option<Bitmap> {
        let (w, h) = (w.max(1), h.max(1));
        unsafe {
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top row first
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..info.bmiHeader
            };
            let dc = CreateCompatibleDC(null_mut());
            let mut bits = null_mut();
            let handle = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if dc.is_null() || handle.is_null() || bits.is_null() {
                DeleteObject(handle);
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, handle);
            Some(Bitmap { dc, handle, old, bits: bits as _, w, h })
        }
    }

    pub fn pixels(&mut self) -> &mut [u32] {
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize)
        }
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.handle);
            DeleteDC(self.dc);
        }
    }
}

// ---- Shapes --------------------------------------------------------------------

struct Path(*mut GpPath);

impl Path {
    fn new() -> Path {
        let mut p = null_mut();
        // 1 = winding, so that overlapping outlines stay filled.
        unsafe { GdipCreatePath(1, &mut p) };
        Path(p)
    }
    fn rounded(r: Rect, radius: f32) -> Path {
        let p = Path::new();
        let d = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.01) * 2.0;
        unsafe {
            GdipAddPathArc(p.0, r.x, r.y, d, d, 180.0, 90.0);
            GdipAddPathArc(p.0, r.right() - d, r.y, d, d, 270.0, 90.0);
            GdipAddPathArc(p.0, r.right() - d, r.bottom() - d, d, d, 0.0, 90.0);
            GdipAddPathArc(p.0, r.x, r.bottom() - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(p.0);
        }
        p
    }
}

impl Drop for Path {
    fn drop(&mut self) {
        unsafe { GdipDeletePath(self.0) };
    }
}

struct Brush(*mut GpBrush);

impl Brush {
    fn solid(c: Color) -> Brush {
        let mut b = null_mut();
        unsafe { GdipCreateSolidFill(c, &mut b) };
        Brush(b as _)
    }
    /// Colours from one point to another, evenly spread or at the given places.
    fn gradient(from: (f32, f32), to: (f32, f32), stops: &[(f32, Color)]) -> Brush {
        let (a, b) = (PointF { X: from.0, Y: from.1 }, PointF { X: to.0, Y: to.1 });
        let mut brush = null_mut();
        let places: Vec<f32> = stops.iter().map(|s| s.0).collect();
        let colors: Vec<u32> = stops.iter().map(|s| s.1).collect();
        unsafe {
            GdipCreateLineBrush(&a, &b, colors[0], colors[colors.len() - 1], WrapModeTileFlipXY, &mut brush);
            GdipSetLinePresetBlend(brush, colors.as_ptr(), places.as_ptr(), colors.len() as i32);
        }
        Brush(brush as _)
    }
}

impl Drop for Brush {
    fn drop(&mut self) {
        unsafe { GdipDeleteBrush(self.0) };
    }
}

struct Pen(*mut GpPen);

impl Pen {
    /// A round pen. Its width scales with everything else.
    fn new(c: Color, width: f32) -> Pen {
        let mut p = null_mut();
        unsafe {
            GdipCreatePen1(c, width, UnitWorld, &mut p);
            GdipSetPenLineCap197819(p, LineCapRound, LineCapRound, DashCapFlat);
            GdipSetPenLineJoin(p, LineJoinRound);
        }
        Pen(p)
    }
}

impl Drop for Pen {
    fn drop(&mut self) {
        unsafe { GdipDeletePen(self.0) };
    }
}

pub struct Canvas {
    g: *mut GpGraphics,
    image: *mut GpBitmap,
    scale: f32,
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            GdipFlush(self.g, FlushIntentionSync);
            GdipDeleteGraphics(self.g);
            if !self.image.is_null() {
                GdipDisposeImage(self.image as _);
            }
        }
    }
}

impl Canvas {
    pub fn new(dc: HDC, scale: f32) -> Option<Canvas> {
        let mut g = null_mut();
        unsafe {
            GdiFlush();
            GdipCreateFromHDC(dc, &mut g);
            Canvas::with(g, null_mut(), scale)
        }
    }

    /// Draws on a picture and keeps how see-through it is.
    pub fn see_through(b: &mut Bitmap, scale: f32) -> Option<Canvas> {
        let (mut image, mut g) = (null_mut(), null_mut());
        let (w, h) = (b.w, b.h);
        let bits = b.pixels().as_mut_ptr() as *const u8;
        unsafe {
            GdipCreateBitmapFromScan0(w, h, w * 4, PIXEL_FORMAT_32BPP_PARGB, bits, &mut image);
            GdipGetImageGraphicsContext(image as _, &mut g);
            Canvas::with(g, image, scale)
        }
    }

    unsafe fn with(g: *mut GpGraphics, image: *mut GpBitmap, scale: f32) -> Option<Canvas> {
        unsafe {
            if g.is_null() {
                if !image.is_null() {
                    GdipDisposeImage(image as _);
                }
                return None;
            }
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias8x8);
            GdipSetPixelOffsetMode(g, PixelOffsetModeHighQuality);
            GdipScaleWorldTransform(g, scale, scale, MatrixOrderPrepend);
        }
        Some(Canvas { g, image, scale })
    }

    /// Moves the edges onto whole pixels, so that straight lines are sharp.
    fn snap(&self, r: Rect) -> Rect {
        let s = |v: f32| (v * self.scale).round() / self.scale;
        Rect::new(s(r.x), s(r.y), s(r.right()) - s(r.x), s(r.bottom()) - s(r.y))
    }

    fn fill(&self, p: &Path, b: &Brush) {
        unsafe { GdipFillPath(self.g, b.0, p.0) };
    }

    /// Fills everything with transparent black.
    pub fn clear(&self) {
        unsafe { GdipGraphicsClear(self.g, 0) };
    }

    pub fn rect(&self, r: Rect, c: Color) {
        let r = self.snap(r);
        let b = Brush::solid(c);
        unsafe { GdipFillRectangle(self.g, b.0, r.x, r.y, r.w, r.h) };
    }

    /// Fills a rectangle with colours from top to bottom.
    pub fn sky(&self, r: Rect, top: Color, bottom: Color) {
        let b = Brush::gradient((0.0, r.y - 1.0), (0.0, r.bottom() + 1.0), &[(0.0, top), (1.0, bottom)]);
        unsafe { GdipFillRectangle(self.g, b.0, r.x, r.y, r.w, r.h) };
    }

    pub fn rounded(&self, r: Rect, radius: f32, c: Color) {
        self.fill(&Path::rounded(self.snap(r), radius), &Brush::solid(c));
    }

    /// The same, but not moved onto whole pixels. For symbols.
    pub fn rounded_free(&self, r: Rect, radius: f32, c: Color) {
        self.fill(&Path::rounded(r, radius), &Brush::solid(c));
    }

    /// Only lets what is drawn inside this rectangle through.
    pub fn within(&self, r: Rect, draw: impl FnOnce()) {
        let r = self.snap(r);
        unsafe {
            GdipSetClipRect(self.g, r.x, r.y, r.w, r.h, CombineModeReplace);
            draw();
            GdipResetClip(self.g);
        }
    }

    /// `from` and `to` are where the first and the last colour are.
    pub fn rounded_gradient(&self, r: Rect, radius: f32, from: (f32, f32), to: (f32, f32), stops: &[(f32, Color)]) {
        self.fill(&Path::rounded(self.snap(r), radius), &Brush::gradient(from, to, stops));
    }

    /// Draws a border inside the rectangle.
    pub fn border(&self, r: Rect, radius: f32, c: Color, width: f32) {
        let r = self.snap(r);
        let w = (width * self.scale).round().max(1.0) / self.scale;
        let (path, pen) = (Path::rounded(r.grow(-w / 2.0), radius - w / 2.0), Pen::new(c, w));
        unsafe { GdipDrawPath(self.g, pen.0, path.0) };
    }

    /// A soft shadow below a rounded rectangle.
    pub fn shadow(&self, r: Rect, radius: f32, c: Color, strength: f32, blur: f32, drop: f32) {
        // Many faint layers add up to a smooth edge.
        let n = (blur * 1.5).max(6.0) as i32;
        let r = self.snap(r);
        for i in 0..n {
            let k = i as f32 / (n - 1) as f32; // 0 outside, 1 inside
            let grow = blur * (1.0 - k) - blur * 0.35 * k;
            let a = strength / n as f32 * (0.35 + 1.3 * k);
            let layer = Rect { y: r.y + drop, ..r }.grow(grow);
            let c = crate::theme::alpha(c, (a * 255.0).round().max(1.0) as u8);
            self.fill(&Path::rounded(layer, (radius + grow).max(1.0)), &Brush::solid(c));
        }
    }

    pub fn circle(&self, (x, y): (f32, f32), r: f32, c: Color) {
        let b = Brush::solid(c);
        unsafe { GdipFillEllipse(self.g, b.0, x - r, y - r, r * 2.0, r * 2.0) };
    }

    pub fn ring(&self, (x, y): (f32, f32), r: f32, c: Color, width: f32) {
        let pen = Pen::new(c, width);
        unsafe { GdipDrawEllipse(self.g, pen.0, x - r, y - r, r * 2.0, r * 2.0) };
    }

    /// Angles in degrees, clockwise from the right.
    pub fn arc(&self, (x, y): (f32, f32), r: f32, from: f32, to: f32, c: Color, width: f32) {
        let pen = Pen::new(c, width);
        unsafe { GdipDrawArc(self.g, pen.0, x - r, y - r, r * 2.0, r * 2.0, from, to - from) };
    }

    pub fn line(&self, points: &[(f32, f32)], c: Color, width: f32) {
        let pen = Pen::new(c, width);
        let p: Vec<PointF> = points.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect();
        unsafe { GdipDrawLines(self.g, pen.0, p.as_ptr(), p.len() as i32) };
    }

    /// A filled shape with slightly rounded corners.
    pub fn shape(&self, points: &[(f32, f32)], c: Color, soft: f32) {
        let p: Vec<PointF> = points.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect();
        let (brush, pen) = (Brush::solid(c), Pen::new(c, soft));
        unsafe {
            GdipFillPolygon(self.g, brush.0, p.as_ptr(), p.len() as i32, 0);
            GdipDrawPolygon(self.g, pen.0, p.as_ptr(), p.len() as i32);
        }
    }

    /// A tail that starts as a point and gets wider and stronger towards its end.
    pub fn tail(&self, points: &[(f32, f32)], width: f32, c: Color) {
        let mut p: Vec<(f32, f32)> = vec![];
        for &q in points {
            if p.last().is_none_or(|l| (l.0 - q.0).hypot(l.1 - q.1) > 1.0) {
                p.push(q);
            }
        }
        let (Some(&start), Some(&end)) = (p.first(), p.last()) else { return };
        if (start.0 - end.0).hypot(start.1 - end.1) < 4.0 {
            return;
        }
        let n = p.len();
        // One side there, the other side back, so that nothing is painted twice.
        let side = |i: usize, s: f32| {
            let (a, b) = (p[i.saturating_sub(1)], p[(i + 1).min(n - 1)]);
            let len = (b.0 - a.0).hypot(b.1 - a.1).max(0.01);
            let half = width * i as f32 / (n - 1) as f32 * s;
            PointF { X: p[i].0 - (b.1 - a.1) / len * half, Y: p[i].1 + (b.0 - a.0) / len * half }
        };
        let around: Vec<PointF> = (0..n).map(|i| side(i, 1.0)).chain((0..n).rev().map(|i| side(i, -1.0))).collect();
        let brush = Brush::gradient(start, end, &[(0.0, crate::theme::alpha(c, 0)), (1.0, c)]);
        unsafe { GdipFillPolygon(self.g, brush.0, around.as_ptr(), around.len() as i32, 1) };
    }

    /// Fills outlines such as the wordmark, scaled by `k` and moved to `at`.
    pub fn outline(&self, steps: &[Step], at: (f32, f32), k: f32, fill: &[(f32, Color)], across: (f32, f32)) {
        let path = Path::new();
        let p = |(x, y): (f32, f32)| (at.0 + x * k, at.1 + y * k);
        let mut pen = (0.0, 0.0);
        for s in steps {
            unsafe {
                match *s {
                    Step::Move(to) => {
                        GdipClosePathFigure(path.0);
                        pen = p(to);
                    }
                    Step::Line(to) => {
                        let to = p(to);
                        GdipAddPathLine(path.0, pen.0, pen.1, to.0, to.1);
                        pen = to;
                    }
                    Step::Curve(c) => {
                        let [a, b, to] = c.map(p);
                        GdipAddPathBezier(path.0, pen.0, pen.1, a.0, a.1, b.0, b.1, to.0, to.1);
                        pen = to;
                    }
                }
            }
        }
        unsafe { GdipClosePathFigure(path.0) };
        match fill {
            [(_, c)] => self.fill(&path, &Brush::solid(*c)),
            _ => self.fill(&path, &Brush::gradient((across.0, 0.0), (across.1, 0.0), fill)),
        }
    }
}

// ---- Text ------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// The fonts for one scale.
pub struct Text {
    fonts: [HFONT; Style::ALL.len()],
    dc: HDC,
    pub scale: f32,
}

impl Text {
    /// `smooth` is for text on see-through windows, where ClearType cannot work.
    pub fn new(scale: f32, smooth: bool) -> Text {
        let font = |s: Style| {
            let (name, weight) = if s.semibold() { ("Segoe UI Semibold", 600) } else { ("Segoe UI", 400) };
            let quality = if smooth { ANTIALIASED_QUALITY } else { CLEARTYPE_QUALITY };
            let height = -(s.size() * scale).round().max(1.0) as i32;
            let (charset, family) = (DEFAULT_CHARSET as u32, (DEFAULT_PITCH | FF_SWISS) as u32);
            unsafe { CreateFontW(height, 0, 0, 0, weight, 0, 0, 0, charset, 0, 0, quality as u32, family, wide(name).as_ptr()) }
        };
        Text { fonts: Style::ALL.map(font), dc: unsafe { CreateCompatibleDC(null_mut()) }, scale }
    }

    fn font(&self, s: Style) -> HFONT {
        self.fonts[Style::ALL.iter().position(|&a| a == s).unwrap_or(0)]
    }

    #[allow(clippy::too_many_arguments)]
    /// `y` is the baseline. For centred and right-aligned text, `x` is the middle or the end.
    pub fn draw(&self, dc: HDC, text: &str, x: f32, y: f32, style: Style, c: Color, align: Align) {
        let w: Vec<u16> = text.encode_utf16().collect();
        let along = match align {
            Align::Left => TA_LEFT,
            Align::Center => TA_CENTER,
            Align::Right => TA_RIGHT,
        };
        unsafe {
            let old = SelectObject(dc, self.font(style));
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, colorref(c));
            SetTextAlign(dc, TA_BASELINE | along);
            let (x, y) = ((x * self.scale).round() as i32, (y * self.scale).round() as i32);
            TextOutW(dc, x, y, w.as_ptr(), w.len() as i32);
            SelectObject(dc, old);
        }
    }

    /// Shortens the text with "…" if it is too wide.
    pub fn fit(&self, text: &str, style: Style, width: f32) -> String {
        if self.width(text, style) <= width {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        let short = |n: usize| chars[..n].iter().collect::<String>().trim_end().to_string() + "…";
        let (mut lo, mut hi) = (0, chars.len());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if self.width(&short(mid), style) <= width { lo = mid } else { hi = mid - 1 }
        }
        short(lo)
    }
}

impl Measure for Text {
    fn width(&self, text: &str, style: Style) -> f32 {
        let w: Vec<u16> = text.encode_utf16().collect();
        let mut size = SIZE { cx: 0, cy: 0 };
        unsafe {
            SelectObject(self.dc, self.font(style));
            GetTextExtentPoint32W(self.dc, w.as_ptr(), w.len() as i32, &mut size);
        }
        size.cx as f32 / self.scale
    }
}

impl Drop for Text {
    fn drop(&mut self) {
        unsafe {
            DeleteDC(self.dc);
            for f in self.fonts {
                DeleteObject(f);
            }
        }
    }
}

/// Copies part of one picture onto another.
pub fn copy(to: HDC, from: HDC, at: POINT, w: i32, h: i32) {
    unsafe { BitBlt(to, at.x, at.y, w, h, from, at.x, at.y, SRCCOPY) };
}
