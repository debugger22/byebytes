//! Colours and type, for dark and light.

use bb_engine::bb_store::Shade;
use gpui::{App, Background, BoxShadow, Hsla, Rgba, SharedString, WindowAppearance, linear_color_stop, linear_gradient, point, px, rgb};
use std::borrow::Cow;

pub const UI: &str = "Funnel Sans";
pub const MONO: &str = "Geist Mono";

/// Every size of type there is. A page has one title, a few headings, and the rest is text.
pub const HUGE: f32 = 66.;
pub const TITLE: f32 = 48.;
pub const HEADING: f32 = 24.;
/// The sentence below a title, and the one big button.
pub const LEAD: f32 = 16.;
pub const TEXT: f32 = 15.;
pub const SMALL: f32 = 14.;
/// Only on the tiles of the map.
pub const TILE: f32 = 13.;
/// The code font looks larger than the other one, so it is set a little smaller.
pub const CODE: f32 = 13.5;

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub dark: bool,
    pub bg: Hsla,
    /// The page is a little lighter at the top.
    pub ground: Hsla,
    pub ink: Hsla,
    pub ink2: Hsla,
    pub line: Hsla,
    pub stay: Hsla,
    pub kept: Hsla,
    pub free: Hsla,
    /// From and to, for what rebuilds itself, downloads again, and needs a look.
    pub groups: [(u32, u32); 3],
    /// Words on those.
    pub on_tile: Hsla,
    pub marks: [Hsla; 3],
    pub button: (u32, u32),
    pub on_button: Hsla,
    pub button_shadow: Hsla,
    pub raise: Hsla,
    pub solid: Hsla,
    pub hover: Hsla,
    /// The one of a few choices that is on.
    pub chosen: Hsla,
    pub on_chosen: Hsla,
    pub amber_text: Hsla,
    pub link: Hsla,
    pub selected: Hsla,
    pub code: Hsla,
    pub code_ink: Hsla,
}

fn hex(color: u32) -> Hsla {
    rgb(color).into()
}

fn faint(color: u32, alpha: f32) -> Hsla {
    hex(color).opacity(alpha)
}

/// Between two colours, by their red, green and blue.
pub fn mix(a: u32, b: u32, t: f32) -> Hsla {
    let (a, b): (Rgba, Rgba) = (rgb(a), rgb(b));
    let f = |x: f32, y: f32| x + (y - x) * t.clamp(0.0, 1.0);
    Rgba { r: f(a.r, b.r), g: f(a.g, b.g), b: f(a.b, b.b), a: 1.0 }.into()
}

pub fn lighter(color: Hsla, t: f32) -> Hsla {
    let c: Rgba = color.into();
    let f = |x: f32| x + (1.0 - x) * t;
    Rgba { r: f(c.r), g: f(c.g), b: f(c.b), a: c.a }.into()
}

pub fn gradient(angle: f32, from: impl Into<Hsla>, to: impl Into<Hsla>) -> Background {
    linear_gradient(angle, linear_color_stop(from.into(), 0.0), linear_color_stop(to.into(), 1.0))
}

pub fn glow(color: Hsla, blur: f32, down: f32) -> Vec<BoxShadow> {
    vec![BoxShadow { color, offset: point(px(0.), px(down)), blur_radius: px(blur), spread_radius: px(0.), inset: false }]
}

impl Theme {
    pub fn of(shade: Shade, computer: WindowAppearance) -> Self {
        let dark = match shade {
            Shade::Dark => true,
            Shade::Light => false,
            Shade::Computer => matches!(computer, WindowAppearance::Dark | WindowAppearance::VibrantDark),
        };
        if dark { Self::dark() } else { Self::light() }
    }

    /// Made for looking at in the evening: no pure white, no pure black, and no colour at full strength.
    pub fn dark() -> Self {
        Self {
            dark: true,
            bg: hex(0x121316),
            ground: hex(0x1A1B1F),
            ink: hex(0xE3E2DD),
            ink2: hex(0x9B9DA5),
            line: faint(0xFFFFFF, 0.08),
            stay: hex(0x2A2C32),
            kept: hex(0x9FA3B0),
            free: hex(0x50535C),
            groups: [(0xD49B7F, 0xBE7676), (0x7F88BE, 0x73A9B8), (0xC4A062, 0xD8C28F)],
            on_tile: hex(0x15161A),
            marks: [hex(0xCB887A), hex(0x7B9CC2), hex(0xCBAC71)],
            button: (0xD9A289, 0xC98783),
            on_button: hex(0x1D1312),
            button_shadow: faint(0x000000, 0.30),
            raise: faint(0xFFFFFF, 0.04),
            solid: hex(0x1F2125),
            hover: faint(0xFFFFFF, 0.06),
            chosen: hex(0x3B3E46),
            on_chosen: hex(0xF0EFEA),
            amber_text: hex(0xD6B77F),
            link: hex(0xDDA294),
            selected: faint(0xCB887A, 0.14),
            code: faint(0x000000, 0.32),
            code_ink: hex(0xE3E2DD),
        }
    }

    pub fn light() -> Self {
        Self {
            dark: false,
            bg: hex(0xF4F4F2),
            ground: hex(0xFBFBFA),
            ink: hex(0x1B1C20),
            ink2: hex(0x5B5E66),
            line: faint(0x1B1C20, 0.12),
            stay: hex(0xD6D7DB),
            kept: hex(0x71747E),
            free: hex(0xACAFB7),
            groups: [(0xD58A6C, 0xC06468), (0x7F8ACB, 0x62A3B8), (0xC99B4B, 0xD6B568)],
            on_tile: hex(0x15161A),
            marks: [hex(0xB4574E), hex(0x4673AB), hex(0xAC7D2C)],
            button: (0xB3533E, 0xA44853),
            on_button: hex(0xFFFFFF),
            button_shadow: faint(0x1B1C20, 0.16),
            raise: hex(0xFFFFFF),
            solid: hex(0xFFFFFF),
            hover: faint(0x1B1C20, 0.06),
            chosen: hex(0x2B2D33),
            on_chosen: hex(0xFFFFFF),
            amber_text: hex(0x7C5813),
            link: hex(0x9A4136),
            selected: faint(0xB4574E, 0.10),
            code: hex(0x212328),
            code_ink: hex(0xF1F1EE),
        }
    }

    pub fn group(&self, group: usize) -> (u32, u32) {
        self.groups.get(group).copied().unwrap_or((0x888888, 0xAAAAAA))
    }

    pub fn mark(&self, group: usize) -> Hsla {
        self.marks.get(group).copied().unwrap_or(self.ink2)
    }

    pub fn swatch(&self, group: usize) -> Background {
        let (from, to) = self.group(group);
        gradient(135.0, hex(from), hex(to))
    }

    pub fn main_button(&self) -> Background {
        gradient(100.0, hex(self.button.0), hex(self.button.1))
    }
}

pub fn add_fonts(cx: &App) {
    let fonts: [&'static [u8]; 6] = [
        include_bytes!("../fonts/FunnelSans-Regular.ttf"),
        include_bytes!("../fonts/FunnelSans-Medium.ttf"),
        include_bytes!("../fonts/FunnelSans-SemiBold.ttf"),
        include_bytes!("../fonts/FunnelSans-Bold.ttf"),
        include_bytes!("../fonts/GeistMono-Regular.ttf"),
        include_bytes!("../fonts/GeistMono-SemiBold.ttf"),
    ];
    // Without them, the system's own font is used.
    let _ = cx.text_system().add_fonts(fonts.map(Cow::Borrowed).to_vec());
}

pub fn ui() -> SharedString {
    UI.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How far apart two colours are, from 1 to 21, the way web pages are checked.
    fn contrast(ink: Hsla, below: Hsla) -> f32 {
        let light = |color: Hsla| {
            let c: Rgba = color.into();
            let f = |x: f32| if x <= 0.040_45 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) };
            0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
        };
        let (a, b) = (light(ink), light(below));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn everything_can_be_read() {
        for t in [Theme::dark(), Theme::light()] {
            let on = |over: Hsla, below: Hsla| below.blend(over);
            let pages = [t.bg, t.ground, on(t.raise, t.ground), on(t.hover, t.ground), on(t.selected, t.ground), t.solid];
            for (name, ink) in [("ink", t.ink), ("ink2", t.ink2), ("link", t.link), ("amber", t.amber_text)] {
                for page in pages {
                    assert!(contrast(ink, page) >= 4.5, "{name}, dark: {}, {}", t.dark, contrast(ink, page));
                }
            }
            for below in [hex(t.button.0), hex(t.button.1)] {
                assert!(contrast(t.on_button, below) >= 4.5, "button, dark: {}, {}", t.dark, contrast(t.on_button, below));
            }
            for color in t.groups.iter().flat_map(|(a, b)| [hex(*a), hex(*b)]) {
                assert!(contrast(t.on_tile, color) >= 4.5, "tile, dark: {}, {}", t.dark, contrast(t.on_tile, color));
            }
            assert!(contrast(t.on_chosen, t.chosen) >= 4.5 && contrast(t.code_ink, on(t.code, t.bg)) >= 4.5);
            // Tiles, bars and ticks.
            for mark in t.marks {
                assert!(contrast(mark, t.bg) >= 3.0, "mark, dark: {}, {}", t.dark, contrast(mark, t.bg));
            }
        }
    }

    #[test]
    fn dark_unless_someone_chose_something_else() {
        use WindowAppearance::{Dark, Light};
        assert!(Theme::of(Shade::default(), Light).dark && Theme::of(Shade::Dark, Light).dark && !Theme::of(Shade::Light, Dark).dark);
        assert!(Theme::of(Shade::Computer, Dark).dark && !Theme::of(Shade::Computer, Light).dark);
    }
}
