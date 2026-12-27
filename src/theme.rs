//! The colours of the window and the feedback pill, taken from the VoidPad
//! logo: ice blue sky, navy ink, the bright title-bar blue, and the green hill.
//! In Windows' high contrast mode the user's own colours are used instead.

/// 0xAARRGGBB, as GDI+ wants it.
pub type Color = u32;

pub const fn rgb(hex: u32) -> Color {
    0xFF00_0000 | hex
}

pub const fn alpha(c: Color, a: u8) -> Color {
    (c & 0x00FF_FFFF) | ((a as u32) << 24)
}

fn channel(c: Color, shift: u32) -> f32 {
    ((c >> shift) & 0xFF) as f32
}

/// Mixes two opaque colours: 0 is all `a`, 1 is all `b`.
pub fn mix(a: Color, b: Color, k: f32) -> Color {
    let k = k.clamp(0.0, 1.0);
    let m = |s| ((channel(a, s) + (channel(b, s) - channel(a, s)) * k).round() as u32) << s;
    0xFF00_0000 | m(16) | m(8) | m(0)
}

/// Makes a colour more transparent.
pub fn fade(c: Color, k: f32) -> Color {
    alpha(c, (channel(c, 24) * k.clamp(0.0, 1.0)).round() as u8)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Theme {
    pub high_contrast: bool,

    // Window
    pub sky_top: Color,
    pub sky_bottom: Color,
    pub hill: [Color; 3],
    pub hill_off: [Color; 3],
    pub title_bar: Color,
    pub title_text: Color,

    // Text
    pub ink: Color,
    pub ink2: Color,
    pub ink3: Color,
    pub link: Color,

    // Controls
    pub accent: Color,
    pub accent_pressed: Color,
    pub on_accent: Color,
    pub track: Color,
    pub line: Color,
    pub switch_fill: Color,
    pub switch_line: Color,
    pub focus: Color,

    // Cards and the pad
    pub card: Color,
    pub card_line: Color,
    pub shadow: Color,
    pub pad_top: Color,
    pub pad_bottom: Color,
    pub pad_off: Color,
    pub pad_line: Color,
    pub ripple: Color,
    pub halo: Color,
    pub plate: Color,

    // The key
    pub key: Color,
    pub key_line: Color,
    pub key_edge: Color,

    // Menus
    pub menu: Color,
    pub menu_line: Color,
    pub menu_hover: Color,
    pub menu_hover_text: Color,

    // Status and feedback
    pub good: Color,
    pub warn: Color,
    pub pill: Color,
    pub pill_line: Color,
    pub tile_muted: Color,
}

impl Theme {
    pub const LOGO: Theme = Theme {
        high_contrast: false,

        sky_top: rgb(0xEAF1FE),
        sky_bottom: rgb(0xD3E1FC),
        hill: [rgb(0xA9CB35), rgb(0x8DB82A), rgb(0x6FA324)],
        hill_off: [rgb(0xBCC8E4), rgb(0xB0BEDE), rgb(0xA5B4D7)],
        title_bar: rgb(0x0867F6),
        title_text: rgb(0xFFFFFF),

        ink: rgb(0x1B2136),
        ink2: rgb(0x46527A),
        ink3: rgb(0x535F88),
        link: rgb(0x0A52CC),

        accent: rgb(0x0867F6),
        accent_pressed: rgb(0x0A52CC),
        on_accent: rgb(0xFFFFFF),
        track: rgb(0xBAC8EA),
        line: rgb(0xC3D0EE),
        switch_fill: rgb(0xFFFFFF),
        switch_line: rgb(0x7886AE),
        focus: rgb(0x1B2136),

        card: rgb(0xF3F7FF),
        card_line: rgb(0xFFFFFF),
        shadow: rgb(0x3A62C4),
        pad_top: rgb(0xCFDAFA),
        pad_bottom: rgb(0xBECCF6),
        pad_off: rgb(0xD9E1F6),
        pad_line: rgb(0xFFFFFF),
        ripple: rgb(0xA4B0EE),
        halo: rgb(0xDDE5FC),
        plate: alpha(0xFFFFFF, 0x99),

        key: rgb(0xFFFFFF),
        key_line: rgb(0xC9D5F1),
        key_edge: rgb(0xA9B9E2),

        menu: rgb(0xFFFFFF),
        menu_line: rgb(0xD5DFF6),
        menu_hover: rgb(0xE8EFFE),
        menu_hover_text: rgb(0x1B2136),

        good: rgb(0x3F8410),
        warn: rgb(0x9A5B00),
        pill: rgb(0xEFF4FF),
        pill_line: rgb(0xFFFFFF),
        tile_muted: rgb(0x46527A),
    };

    /// Built from the colours the user chose in Windows' contrast theme.
    pub fn high_contrast(c: SystemColors) -> Theme {
        Theme {
            high_contrast: true,

            sky_top: c.window,
            sky_bottom: c.window,
            hill: [c.window; 3],
            hill_off: [c.window; 3],
            title_bar: c.window,
            title_text: c.text,

            ink: c.text,
            ink2: c.text,
            ink3: c.text,
            link: c.link,

            accent: c.highlight,
            accent_pressed: c.highlight,
            on_accent: c.highlight_text,
            track: c.text,
            line: c.text,
            switch_fill: c.window,
            switch_line: c.text,
            focus: c.text,

            card: c.window,
            card_line: c.text,
            shadow: c.window,
            pad_top: c.window,
            pad_bottom: c.window,
            pad_off: c.window,
            pad_line: c.text,
            ripple: c.window,
            halo: c.window,
            plate: c.window,

            key: c.window,
            key_line: c.text,
            key_edge: c.text,

            menu: c.window,
            menu_line: c.text,
            menu_hover: c.highlight,
            menu_hover_text: c.highlight_text,

            good: c.highlight,
            warn: c.text,
            pill: c.window,
            pill_line: c.text,
            tile_muted: c.highlight,
        }
    }
}

/// The colours of a Windows contrast theme.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SystemColors {
    pub window: Color,
    pub text: Color,
    pub link: Color,
    pub highlight: Color,
    pub highlight_text: Color,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Color) -> f32 {
        let f = |s| {
            let v = channel(c, s) / 255.0;
            if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(16) + 0.7152 * f(8) + 0.0722 * f(0)
    }

    /// WCAG contrast ratio, 1 to 21.
    fn contrast(a: Color, b: Color) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn contrast_is_measured_correctly() {
        assert!((contrast(rgb(0), rgb(0xFFFFFF)) - 21.0).abs() < 0.01);
        assert!((contrast(rgb(0x777777), rgb(0xFFFFFF)) - 4.48).abs() < 0.01);
    }

    #[test]
    fn text_is_easy_to_read_everywhere_it_appears() {
        let t = Theme::LOGO;
        let text = [
            ("ink on the sky", t.ink, t.sky_bottom),
            ("ink on the pad", t.ink, t.pad_bottom),
            ("ink on a card", t.ink, t.card),
            ("ink on the switched-off pad", t.ink, t.pad_off),
            ("captions on the pad", t.ink2, t.pad_bottom),
            ("captions on a card", t.ink2, t.card),
            ("status text", t.ink2, t.sky_bottom),
            ("hints", t.ink3, t.sky_bottom),
            ("links", t.link, t.sky_bottom),
            ("the pressed key", t.on_accent, t.accent),
            ("menu items", t.ink, t.menu),
            ("the menu item under the pointer", t.menu_hover_text, t.menu_hover),
            ("menu titles", t.ink2, t.menu),
            ("the pill", t.ink, t.pill),
            ("captions on the pill", t.ink2, t.pill),
        ];
        for (what, a, b) in text {
            assert!(contrast(a, b) >= 4.5, "{what}: {:.2}", contrast(a, b));
        }
    }

    #[test]
    fn controls_stand_out_from_what_is_behind_them() {
        let t = Theme::LOGO;
        let shapes = [
            ("switch, on", t.accent, t.card),
            ("switch, on, in the header", t.accent, t.sky_top),
            ("switch, off", t.switch_line, t.card),
            ("knob, off", t.switch_line, t.switch_fill),
            ("slider", t.accent, t.card),
            ("arrows on the pad", t.accent, t.pad_bottom),
            ("glyph on a tile", t.on_accent, t.accent),
            ("glyph on the muted tile", t.on_accent, t.tile_muted),
            ("focus ring", t.focus, t.pad_bottom),
            ("focus ring on a card", t.focus, t.card),
            ("status dot", t.good, t.sky_bottom),
            ("warning dot", t.warn, t.sky_bottom),
            ("held pad outline", t.accent, t.sky_bottom),
        ];
        for (what, a, b) in shapes {
            assert!(contrast(a, b) >= 3.0, "{what}: {:.2}", contrast(a, b));
        }
    }

    #[test]
    fn mixing_and_fading() {
        assert_eq!(mix(rgb(0x000000), rgb(0xFFFFFF), 0.5), rgb(0x808080));
        assert_eq!(mix(rgb(0x123456), rgb(0xFFFFFF), 0.0), rgb(0x123456));
        assert_eq!(mix(rgb(0x123456), rgb(0xABCDEF), 7.0), rgb(0xABCDEF));
        assert_eq!(fade(rgb(0x123456), 0.5), 0x8012_3456);
        assert_eq!(fade(0x8012_3456, 0.5), 0x4012_3456);
    }

    #[test]
    fn a_contrast_theme_uses_only_the_users_colors() {
        let c = SystemColors { window: rgb(0x000000), text: rgb(0xFFFFFF), link: rgb(0xFFFF00), highlight: rgb(0x1AEBFF), highlight_text: rgb(0x000001) };
        let t = Theme::high_contrast(c);
        assert!(t.high_contrast);
        let used = [t.sky_top, t.ink, t.ink2, t.ink3, t.link, t.accent, t.on_accent, t.card, t.card_line, t.pad_top, t.pad_line, t.key, t.key_line, t.menu, t.menu_hover, t.menu_hover_text, t.pill, t.focus];
        assert!(used.iter().all(|u| [c.window, c.text, c.link, c.highlight, c.highlight_text].contains(u)));
        assert_ne!(t.ink, t.sky_top);
        assert_ne!(t.on_accent, t.accent);
    }
}
