use std::path::PathBuf;
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::SystemTime;

use iced::widget::{button, container, overlay, pick_list, scrollable, text_editor, text_input};
use iced::{Background, Border, Color, Shadow, Theme, Vector};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Colors {
    pub canvas: Color,
    pub panel: Color,
    pub surface: Color,
    pub raised: Color,
    pub inset: Color,
    pub hover: Color,
    pub line: Color,
    pub line_soft: Color,
    pub text: Color,
    pub soft: Color,
    pub muted: Color,
    pub faint: Color,
    pub on_accent: Color,
    pub danger: Color,
    pub accent: Color,
    pub audio: Color,
    pub midi: Color,
    pub warm: Color,
    pub is_dark: bool,
}

pub const fn rgb(hex: u32) -> Color {
    Color::from_rgb8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const fn palette(c: [u32; 18], is_dark: bool) -> Colors {
    Colors {
        canvas: rgb(c[0]),
        panel: rgb(c[1]),
        surface: rgb(c[2]),
        raised: rgb(c[3]),
        inset: rgb(c[4]),
        hover: rgb(c[5]),
        line: rgb(c[6]),
        line_soft: rgb(c[7]),
        text: rgb(c[8]),
        soft: rgb(c[9]),
        muted: rgb(c[10]),
        faint: rgb(c[11]),
        on_accent: rgb(c[12]),
        danger: rgb(c[13]),
        accent: rgb(c[14]),
        audio: rgb(c[15]),
        midi: rgb(c[16]),
        warm: rgb(c[17]),
        is_dark,
    }
}

pub const PALETTES: &[(&str, Colors)] = &[
    (
        "Zest",
        palette(
            [
                0x121418, 0x1a1d23, 0x1f232a, 0x272c35, 0x0e1013, 0x2d333d, 0x343b46, 0x262b33, 0xe8eaee, 0xb4bbc6,
                0x8b93a0, 0x5d6572, 0x141413, 0xe66767, 0xc9e265, 0x63b3ff, 0xe879b5, 0xf0a040,
            ],
            true,
        ),
    ),
    (
        "Catppuccin",
        palette(
            [
                0x11111b, 0x181825, 0x1e1e2e, 0x282839, 0x0d0d15, 0x313244, 0x45475a, 0x2a2b3d, 0xcdd6f4, 0xa6adc8,
                0x9399b2, 0x6c7086, 0x11111b, 0xf38ba8, 0xcba6f7, 0x89b4fa, 0xf5c2e7, 0xfab387,
            ],
            true,
        ),
    ),
    (
        "Gruvbox",
        palette(
            [
                0x1d2021, 0x282828, 0x32302f, 0x3c3836, 0x181a1b, 0x45403d, 0x504945, 0x3c3836, 0xebdbb2, 0xbdae93,
                0xa89984, 0x7c6f64, 0x1d2021, 0xfb4934, 0xb8bb26, 0x83a598, 0xd3869b, 0xfe8019,
            ],
            true,
        ),
    ),
    (
        "Nord",
        palette(
            [
                0x242933, 0x2e3440, 0x343b49, 0x3b4252, 0x1f232c, 0x434c5e, 0x4c566a, 0x3b4252, 0xeceff4, 0xd8dee9,
                0xa5afc0, 0x6f7a8f, 0x242933, 0xbf616a, 0x88c0d0, 0x81a1c1, 0xb48ead, 0xd08770,
            ],
            true,
        ),
    ),
    (
        "Light",
        palette(
            [
                0xe4e7eb, 0xf1f3f5, 0xfafbfc, 0xffffff, 0xd9dde2, 0xe8ebef, 0xc3c9d1, 0xd9dde3, 0x1a1d23, 0x4b535e,
                0x646c78, 0x9aa1ad, 0xffffff, 0xc23434, 0x5d7a00, 0x2a78d6, 0xc2459a, 0xd9730d,
            ],
            false,
        ),
    ),
];

pub const DESKTOP: &str = "zesthue";

static CURRENT: RwLock<Colors> = RwLock::new(PALETTES[0].1);
static VERSION: AtomicU32 = AtomicU32::new(0);
static DARK: AtomicBool = AtomicBool::new(true);

pub fn version() -> u32 {
    VERSION.load(Relaxed)
}

pub fn set_dark(dark: bool) {
    DARK.store(dark, Relaxed);
}

fn desktop_file() -> Option<PathBuf> {
    let own = crate::settings::config_dir();
    let base = own.parent()?;
    ["zeststepper", "zestbay"].iter().map(|p| base.join(p).join("themes").join("zesthue.css")).find(|p| p.is_file())
}

pub fn desktop_changed() -> Option<SystemTime> {
    desktop_file()?.metadata().ok()?.modified().ok()
}

pub fn names() -> Vec<String> {
    let desktop = desktop_file().map(|_| DESKTOP);
    PALETTES.iter().map(|p| p.0).chain(desktop).map(String::from).collect()
}

fn read_desktop(text: &str, dark: bool) -> Option<Colors> {
    let block = |mode: &str| text.split_once(&format!("prefers-color-scheme: {mode}")).map(|t| t.1);
    let text = block(if dark { "dark" } else { "light" }).unwrap_or(text);
    let text = text.split("@media").next()?;
    let get = |name: &str| {
        let value = text.split(';').filter_map(|line| line.rsplit(['{', '\n']).next()?.trim().split_once(':'));
        let value = value.into_iter().find(|v| v.0.trim() == name)?.1.trim();
        let hex = value.strip_prefix('#').filter(|h| h.len() == 6)?;
        u32::from_str_radix(hex, 16).ok().map(rgb)
    };
    let panel = get("--bg-panel")?;
    let text = get("--text-primary")?;
    let muted = get("--text-muted")?;
    let accent = get("--accent")?;
    let canvas = get("--bg-canvas")?;
    let line = get("--border-strong")?;
    let raised = get("--bg-raised").unwrap_or(panel);
    let base = PALETTES[if dark { 0 } else { PALETTES.len() - 1 }].1;
    Some(Colors {
        canvas,
        panel,
        surface: get("--bg-surface").unwrap_or(panel),
        raised,
        inset: if dark { get("--bg-inset").unwrap_or(canvas) } else { canvas },
        hover: get("--bg-subtle").unwrap_or(raised),
        line,
        line_soft: get("--border-panel").unwrap_or(line),
        text,
        soft: get("--text-secondary").unwrap_or(text),
        muted,
        faint: mix(muted, panel, 0.35),
        on_accent: get("--text-on-accent").unwrap_or_else(|| readable_on(accent)),
        danger: get("--text-destructive").unwrap_or(base.danger),
        accent,
        audio: get("--sig-audio").unwrap_or(base.audio),
        midi: get("--sig-midi").unwrap_or(base.midi),
        warm: get("--sig-video").unwrap_or(base.warm),
        is_dark: dark,
    })
}

pub fn colors() -> Colors {
    CURRENT.read().map(|c| *c).unwrap_or(PALETTES[0].1)
}

pub fn choose(name: &str) {
    let desktop = (name == DESKTOP).then(|| read_desktop(&std::fs::read_to_string(desktop_file()?).ok()?, DARK.load(Relaxed))).flatten();
    let found = desktop.unwrap_or_else(|| PALETTES.iter().find(|p| p.0 == name).unwrap_or(&PALETTES[0]).1);
    if let Ok(mut current) = CURRENT.write() {
        *current = found;
    }
    VERSION.fetch_add(1, Relaxed);
}

pub fn iced_theme() -> Theme {
    let c = colors();
    Theme::custom(
        "ZestStepper",
        iced::theme::Palette {
            background: c.canvas,
            text: c.text,
            primary: c.accent,
            success: c.audio,
            warning: c.warm,
            danger: c.danger,
        },
    )
}

pub fn fade(color: Color, alpha: f32) -> Color {
    Color { a: color.a * alpha, ..color }
}

pub fn mix(a: Color, b: Color, amount: f32) -> Color {
    let part = |a: f32, b: f32| a + (b - a) * amount;
    Color { r: part(a.r, b.r), g: part(a.g, b.g), b: part(a.b, b.b), a: part(a.a, b.a) }
}

pub fn readable_on(color: Color) -> Color {
    let light = 0.299 * color.r + 0.587 * color.g + 0.114 * color.b;
    if light > 0.55 { rgb(0x111316) } else { Color::WHITE }
}

pub fn border(color: Color, radius: f32) -> Border {
    Border { color, width: 1.0, radius: radius.into() }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Plain,
    Raised,
    Accent,
    Danger,
    On,
    Row,
}

pub fn button_style(look: Look) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let c = colors();
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let disabled = status == button::Status::Disabled;
        let (background, text, edge) = match look {
            Look::Plain | Look::Row => (if hovered { c.hover } else { Color::TRANSPARENT }, c.soft, Color::TRANSPARENT),
            Look::Raised => (if hovered { c.hover } else { c.raised }, c.text, c.line),
            Look::Accent if disabled => (c.raised, c.faint, c.line),
            Look::Accent => (if hovered { mix(c.accent, c.text, 0.25) } else { c.accent }, c.on_accent, c.accent),
            Look::Danger => (if hovered { c.danger } else { fade(c.danger, 0.2) }, if hovered { Color::WHITE } else { c.danger }, c.danger),
            Look::On => (if hovered { fade(c.accent, 0.32) } else { fade(c.accent, 0.2) }, c.accent, fade(c.accent, 0.5)),
        };
        button::Style {
            background: Some(Background::Color(if disabled { fade(background, 0.4) } else { background })),
            text_color: if disabled { c.faint } else { text },
            border: border(edge, if look == Look::Row { 4.0 } else { 6.0 }),
            ..button::Style::default()
        }
    }
}

pub fn panel(_: &Theme) -> container::Style {
    let c = colors();
    container::Style { background: Some(c.panel.into()), text_color: Some(c.text), ..container::Style::default() }
}

pub fn surface(_: &Theme) -> container::Style {
    let c = colors();
    container::Style {
        background: Some(c.surface.into()),
        text_color: Some(c.text),
        border: border(c.line_soft, 6.0),
        ..container::Style::default()
    }
}

pub fn inset(_: &Theme) -> container::Style {
    let c = colors();
    container::Style {
        background: Some(c.inset.into()),
        text_color: Some(c.text),
        border: border(c.line_soft, 6.0),
        ..container::Style::default()
    }
}

pub fn popup(_: &Theme) -> container::Style {
    let c = colors();
    container::Style {
        background: Some(c.surface.into()),
        text_color: Some(c.text),
        border: border(c.line, 8.0),
        shadow: Shadow { color: fade(Color::BLACK, 0.45), offset: Vector::new(0.0, 6.0), blur_radius: 24.0 },
        ..container::Style::default()
    }
}

pub fn shade(_: &Theme) -> container::Style {
    container::Style { background: Some(fade(Color::BLACK, 0.5).into()), ..container::Style::default() }
}

pub fn input(_: &Theme, status: text_input::Status) -> text_input::Style {
    let c = colors();
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: c.inset.into(),
        border: border(if focused { c.accent } else { c.line }, 6.0),
        icon: c.muted,
        placeholder: c.faint,
        value: c.text,
        selection: fade(c.accent, 0.35),
    }
}

pub fn text_area(_: &Theme, status: text_editor::Status) -> text_editor::Style {
    let c = colors();
    let focused = matches!(status, text_editor::Status::Focused { .. });
    text_editor::Style {
        background: c.inset.into(),
        border: border(if focused { c.accent } else { c.line }, 6.0),
        placeholder: c.faint,
        value: c.text,
        selection: fade(c.accent, 0.35),
    }
}

pub fn pick(_: &Theme, status: pick_list::Status) -> pick_list::Style {
    let c = colors();
    let hovered = matches!(status, pick_list::Status::Hovered | pick_list::Status::Opened { .. });
    pick_list::Style {
        text_color: c.text,
        placeholder_color: c.muted,
        handle_color: c.muted,
        background: (if hovered { c.hover } else { c.raised }).into(),
        border: border(c.line, 6.0),
    }
}

pub fn pick_menu(_: &Theme) -> overlay::menu::Style {
    let c = colors();
    overlay::menu::Style {
        background: c.surface.into(),
        border: border(c.line, 6.0),
        text_color: c.text,
        selected_text_color: c.on_accent,
        selected_background: c.accent.into(),
        shadow: Shadow { color: fade(Color::BLACK, 0.4), offset: Vector::new(0.0, 4.0), blur_radius: 16.0 },
    }
}

pub fn scroll(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let c = colors();
    let mut style = scrollable::default(theme, status);
    let hovered = !matches!(status, scrollable::Status::Active { .. });
    for rail in [&mut style.vertical_rail, &mut style.horizontal_rail] {
        rail.background = None;
        rail.border = Border::default();
        rail.scroller.background = (if hovered { c.muted } else { c.line }).into();
        rail.scroller.border = Border { radius: 4.0.into(), ..Border::default() };
    }
    style.gap = None;
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_colours_are_read_for_both_modes() {
        let part = |mode: &str, panel: &str, accent: &str| format!(
            "@media (prefers-color-scheme: {mode}) {{\n  :root {{\n    --bg-canvas: #010203;\n    --bg-panel: {panel};\n    \
             --border-strong: #4b4736;\n    --text-primary: #eae2cb;\n    --text-muted: #96917c;\n    \
             --text-disabled: rgba(1, 2, 3, 0.7);\n    --accent: {accent};\n  }}\n}}\n"
        );
        let text = [part("dark", "#1f1c0d", "#e2c600"), part("light", "#fbf3dc", "#6c5e00")].concat();
        let dark = read_desktop(&text, true).unwrap();
        assert_eq!((dark.canvas, dark.panel, dark.accent, dark.is_dark), (rgb(0x010203), rgb(0x1f1c0d), rgb(0xe2c600), true));
        assert_eq!(dark.danger, PALETTES[0].1.danger);
        let light = read_desktop(&text, false).unwrap();
        assert_eq!((light.panel, light.accent, light.on_accent), (rgb(0xfbf3dc), rgb(0x6c5e00), Color::WHITE));
        assert!(read_desktop("--accent: red;", true).is_none() && read_desktop("", false).is_none());
    }
}
