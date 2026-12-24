//! Only for testing: `VoidPad.exe --snapshot <folder>` draws the window and the
//! pill in every state into BMP files.

use super::gfx::{Bitmap, Text};
use super::osd::{self, Message};
use super::paint::{self, Look, Symbol};
use crate::gesture::Gesture;
use crate::live::{Live, PadFrame};
use crate::settings::{HoldKey, Settings, SwipeAction, TapAction};
use crate::theme::{SystemColors, Theme, rgb};
use crate::view::*;

fn write(folder: &str, name: &str, b: &mut Bitmap, over: Option<u32>) {
    let (w, h) = (b.w, b.h);
    let mut data = Vec::with_capacity((w * h * 4) as usize + 54);
    data.extend(b"BM");
    data.extend((54 + (w * h * 4) as u32).to_le_bytes());
    data.extend([0; 4]);
    data.extend(54u32.to_le_bytes());
    data.extend(40u32.to_le_bytes());
    data.extend(w.to_le_bytes());
    data.extend((-h).to_le_bytes());
    data.extend([1, 0, 32, 0]);
    data.extend([0; 24]);
    for &p in b.pixels().iter() {
        let p = match over {
            // The pixels already have their transparency multiplied in.
            Some(back) => (0..3).fold(0u32, |sum, i| {
                let (c, b, a) = ((p >> (i * 8)) & 0xFF, (back >> (i * 8)) & 0xFF, p >> 24);
                sum | (c + b * (255 - a) / 255).min(255) << (i * 8)
            }),
            None => p,
        };
        data.extend(p.to_le_bytes());
    }
    let path = std::path::Path::new(folder).join(format!("{name}.bmp"));
    if let Err(e) = std::fs::write(&path, data) {
        eprintln!("{}: {e}", path.display());
    }
}

struct Scene {
    name: &'static str,
    model: Model,
    theme: Theme,
    scale: f32,
    act: fn(&mut View, &mut Live),
}

const NOW: u64 = 100_000;

pub fn run(folder: &str) {
    let _ = std::fs::create_dir_all(folder);
    let contrast = Theme::high_contrast(SystemColors {
        window: rgb(0x202020),
        text: rgb(0xFFFFFF),
        link: rgb(0x75E9FC),
        highlight: rgb(0x8EE3F0),
        highlight_text: rgb(0x263B50),
    });
    let model = || Model { startup: true, ..Model::default() };
    let changed = |f: fn(&mut Settings)| {
        let mut m = model();
        f(&mut m.settings);
        m
    };
    let nothing: fn(&mut View, &mut Live) = |_, _| {};
    let scene = |name, model, act| Scene { name, model, theme: Theme::LOGO, scale: 1.0, act };
    let mut scenes = vec![
        scene("ready", model(), nothing),
        scene("off", changed(|s| s.enabled = false), nothing),
        scene("hover", model(), |v, _| {
            let (x, y) = v.layout.rect(Control::Gesture(Gesture::SwipeRight)).center();
            v.pointer_at(Some((x, y)));
        }),
        scene("menu-key", model(), |v, _| {
            let _ = v.activate(Control::HoldKey, false);
        }),
        scene("menu-swipe", model(), |v, _| {
            let _ = v.activate(Control::Gesture(Gesture::SwipeRight), true);
        }),
        scene("menu-tap", model(), |v, _| {
            let _ = v.activate(Control::Gesture(Gesture::TwoFingerTap), false);
        }),
        scene("focus", model(), |v, _| {
            v.focus = Control::HoldKey;
            v.focus_visible = true;
        }),
        scene("focus-slider", model(), |v, _| {
            v.focus = Control::Sensitivity;
            v.focus_visible = true;
        }),
        scene("measuring", model(), |_, l| l.measure(NOW)),
        scene("no-touchpad", Model { touchpad: false, ..model() }, nothing),
        scene("not-listening", Model { listening: false, ..model() }, nothing),
        scene(
            "changed",
            changed(|s| {
                s.hold_key = HoldKey::RightShift;
                s.swipe_x = SwipeAction::Volume;
                s.swipe_y = SwipeAction::Nothing;
                s.tap = TapAction::Next;
                s.two_finger_tap = TapAction::PlayPause;
                s.swap_tracks = true;
                s.sensitivity = 10;
            }),
            nothing,
        ),
        scene("swiping", Model { held: true, ..model() }, |_, l| {
            for i in 0..12u32 {
                let k = i as f32 / 11.0;
                let at = (0.40 + 0.34 * k, 0.60 - 0.10 * (k * 1.6).sin());
                let mut f = PadFrame { count: 1, ..PadFrame::default() };
                f.fingers[0] = at;
                l.frame(NOW - 210 + i as u64 * 17, f);
            }
            l.fired(NOW - 20, Gesture::SwipeRight);
        }),
        scene("tapped", Model { held: true, result: Some("Paused: Midnight City by M83".into()), ..model() }, |_, l| {
            l.fired(NOW - 130, Gesture::Tap);
        }),
    ];
    for scale in [1.25, 1.5, 2.0] {
        let name = if scale == 1.25 { "ready-125" } else if scale == 1.5 { "ready-150" } else { "ready-200" };
        scenes.push(Scene { scale, ..scene(name, model(), nothing) });
    }
    let high = |s| Scene { theme: contrast, ..s };
    scenes.push(high(scene("contrast", model(), |v, _| {
        v.focus = Control::Gesture(Gesture::Tap);
        v.focus_visible = true;
    })));
    scenes.push(high(scene("contrast-menu", model(), |v, _| {
            let _ = v.activate(Control::Gesture(Gesture::SwipeUp), true);
        })));
    scenes.push(Scene { scale: 2.0, ..scene("swiping-200", scenes[12].model.clone(), scenes[12].act) });

    for s in scenes {
        let text = Text::new(s.scale, false);
        let mut view = View::new(s.model, &text);
        let mut live = Live::new(true);
        for c in Control::ALL {
            live.switch(0, c, view.model.is_on(c), true);
        }
        (s.act)(&mut view, &mut live);
        view.arrange(&text);
        let size = |v: f32| (v * s.scale).round() as i32;
        let Some(mut b) = Bitmap::new(size(WIDTH), size(HEIGHT)) else { continue };
        paint::background(b.dc, &s.theme, s.scale, view.model.settings.enabled);
        paint::foreground(b.dc, &Look { view: &view, live: &live, now: NOW, theme: &s.theme, text: &text });
        write(folder, s.name, &mut b, None);
    }

    // Where everything is, for tests that click.
    let text = Text::new(1.0, false);
    let mut places = String::new();
    let mut place = |name: String, r: Rect| {
        let (x, y) = r.center();
        places += &format!("{name} {x:.0} {y:.0}\n");
    };
    for c in Control::ALL {
        let mut v = View::new(model(), &text);
        place(format!("{c:?}"), v.layout.rect(c));
        if has_menu(c) {
            let _ = v.activate(c, false);
            v.arrange(&text);
            for (i, item) in menu_items(c).into_iter().enumerate() {
                place(format!("{c:?}/{}", item.replace(' ', "_")), v.layout.menu_item(i));
            }
        }
    }
    let _ = std::fs::write(std::path::Path::new(folder).join("places.txt"), places);

    let pill = |symbol, title: &str, detail: &str, level| Message {
        id: 0,
        symbol,
        title: title.into(),
        detail: detail.into(),
        level,
        stay_ms: 0,
    };
    let pills = [
        ("pill-volume", pill(Symbol::Speaker, "", "", Some(0.42)), &Theme::LOGO, 1.0),
        ("pill-volume-200", pill(Symbol::Speaker, "", "", Some(1.0)), &Theme::LOGO, 2.0),
        ("pill-muted", pill(Symbol::Muted, "", "", Some(0.42)), &Theme::LOGO, 1.0),
        ("pill-next", pill(Symbol::Next, "Midnight City", "M83", None), &Theme::LOGO, 1.0),
        ("pill-previous", pill(Symbol::Previous, "Previous track", "", None), &Theme::LOGO, 1.0),
        ("pill-playing", pill(Symbol::Play, "Playing", "Midnight City", None), &Theme::LOGO, 1.0),
        ("pill-paused-200", pill(Symbol::Pause, "Paused", "Midnight City", None), &Theme::LOGO, 2.0),
        (
            "pill-long",
            pill(Symbol::Next, "Symphony No. 9 in D minor, Op. 125: IV. Presto, Allegro assai", "Berliner Philharmoniker", None),
            &Theme::LOGO,
            1.0,
        ),
        ("pill-tray", pill(Symbol::Tray, "VoidPad is still on", "Open it from the tray, next to the clock", None), &Theme::LOGO, 1.0),
        ("pill-contrast", pill(Symbol::Next, "Midnight City", "M83", None), &contrast, 1.0),
    ];
    for (name, message, theme, scale) in pills {
        if let Some(mut b) = osd::draw(&message, theme, scale) {
            write(folder, name, &mut b, Some(0xFF5A_6B7C));
        }
    }
}
