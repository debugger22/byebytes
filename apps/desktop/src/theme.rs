//! Colours and type, for dark and light.

use gpui::{App, Background, BoxShadow, Hsla, Rgba, SharedString, WindowAppearance, linear_color_stop, linear_gradient, point, px, rgb};
use std::borrow::Cow;

pub const UI: &str = "Funnel Sans";
pub const MONO: &str = "Geist Mono";

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub dark: bool,
    pub bg: Hsla,
    pub ground: Hsla,
    pub ink: Hsla,
    pub ink2: Hsla,
    pub line: Hsla,
    pub stay: Hsla,
    pub kept: Hsla,
    pub free: Hsla,
    /// From and to, for what rebuilds itself, downloads again, and needs a look.
    pub groups: [(u32, u32); 3],
    pub marks: [Hsla; 3],
    pub button: (u32, u32),
    pub on_button: Hsla,
    pub button_glow: Hsla,
    pub glow: f32,
    pub raise: Hsla,
    pub solid: Hsla,
    pub hover: Hsla,
    pub amber_text: Hsla,
    pub pink_text: Hsla,
    pub selected: Hsla,
    pub code: Hsla,
    pub code_ink: Hsla,
    /// Two soft lights behind the page, for before and after a cleanup.
    pub hot: [Hsla; 2],
    pub cool: [Hsla; 2],
    pub hot_ground: Hsla,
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
    pub fn of(appearance: WindowAppearance) -> Self {
        if matches!(appearance, WindowAppearance::Dark | WindowAppearance::VibrantDark) { Self::dark() } else { Self::light() }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            bg: hex(0x17163A),
            ground: hex(0x0C2C46),
            hot_ground: hex(0x3A1436),
            ink: hex(0xF6F3FF),
            ink2: hex(0xBDB9DC),
            line: faint(0xFFFFFF, 0.13),
            stay: hex(0x3B3B6B),
            kept: hex(0xC9C4F2),
            free: hex(0x56568C),
            groups: [(0xFF9466, 0xFF3D8F), (0x7B6DFF, 0x24CDF2), (0xFFB938, 0xFFE07A)],
            marks: [hex(0xFF5C93), hex(0x4AA3FA), hex(0xFFC24D)],
            button: (0xFF9466, 0xFF4D94),
            on_button: hex(0x240A1C),
            button_glow: faint(0xFF4D94, 0.38),
            glow: 0.45,
            raise: faint(0xFFFFFF, 0.06),
            solid: hex(0x232250),
            hover: faint(0xFFFFFF, 0.08),
            amber_text: hex(0xFFC766),
            pink_text: hex(0xFF9DBF),
            selected: faint(0xFF5C93, 0.18),
            code: faint(0x06061C, 0.5),
            code_ink: hex(0xF6F3FF),
            hot: [faint(0xFF5C78, 0.34), faint(0xFF9466, 0.20)],
            cool: [faint(0x24CDF2, 0.30), faint(0x50E6BE, 0.16)],
        }
    }

    pub fn light() -> Self {
        Self {
            dark: false,
            bg: hex(0xF6F5FC),
            ground: hex(0xDDF3FB),
            hot_ground: hex(0xFFE1DC),
            ink: hex(0x1B1740),
            ink2: hex(0x565176),
            line: faint(0x1B1740, 0.13),
            stay: hex(0xCFCDE4),
            kept: hex(0x6A6499),
            free: hex(0xB1AECF),
            groups: [(0xFF7A45, 0xE3177C), (0x5B4DF0, 0x08A6DE), (0xEE9A00, 0xF9C431)],
            marks: [hex(0xDB2A74), hex(0x2F7BE6), hex(0xE08A00)],
            button: (0xC93A14, 0xD31872),
            on_button: hex(0xFFFFFF),
            button_glow: faint(0xD31872, 0.26),
            glow: 0.25,
            raise: hex(0xFFFFFF),
            solid: hex(0xFFFFFF),
            hover: faint(0x1B1740, 0.06),
            amber_text: hex(0x8F5000),
            pink_text: hex(0xB8135F),
            selected: faint(0xDB2A74, 0.10),
            code: hex(0x1B1740),
            code_ink: hex(0xF6F5FC),
            hot: [faint(0xFF7A5A, 0.30), faint(0xFFBE78, 0.30)],
            cool: [faint(0x08A6DE, 0.24), faint(0x3CD2AA, 0.20)],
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
