use crate::State;
use rune::{Color, El, Family, Icon, TextEdit, TextStyle, Tx, text, text_input};

#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub bg: Color,
    pub sidebar: Color,
    pub card: Color,
    pub field: Color,
    pub ink: Color,
    pub muted: Color,
    pub line: Color,
    pub accent: Color,
    pub red: Color,
    pub green: Color,
    pub orange: Color,
    pub soft: Color,
    pub hover: Color,
    pub dark: bool,
}

impl Palette {
    pub fn new(dark: bool) -> Self {
        let pick = |light, night| Color::srgb(if dark { night } else { light });
        Self {
            bg: pick(0xf8f9fb, 0x1c1c1f),
            sidebar: pick(0xedeff3, 0x25262a),
            card: pick(0xffffff, 0x28292e),
            field: pick(0xffffff, 0x34353b),
            ink: pick(0x1c1c20, 0xf5f5f7),
            muted: pick(0x656972, 0xa9adb7),
            line: pick(0xdfe1e6, 0x414248),
            accent: pick(0x006bdd, 0x409cff),
            green: pick(0x158049, 0x47cd84),
            red: pick(0xc43131, 0xff736f),
            orange: pick(0xb15d00, 0xffb454),
            soft: pick(0xdcecff, 0x204064),
            hover: pick(0xe6e9ef, 0x393b43),
            dark,
        }
    }
}

thread_local! {
    static FONT_OFFSET: std::cell::Cell<f32> = const { std::cell::Cell::new(0.) };
    static UI_FAMILY: std::cell::Cell<Family> = const { std::cell::Cell::new(Family::Sans) };
    static CODE_FAMILY: std::cell::Cell<Family> = const { std::cell::Cell::new(Family::Mono) };
}

pub const UI_FONTS: &[&str] = &[
    "System",
    "Helvetica Neue",
    "Avenir Next",
    "Arial",
    "Georgia",
    "Verdana",
    "Trebuchet MS",
    "Apple SD Gothic Neo",
    "Hiragino Sans",
];
pub const CODE_FONTS: &[&str] = &[
    "System",
    "Menlo",
    "Monaco",
    "Courier New",
    "SF Mono",
    "Andale Mono",
    "Courier",
    "JetBrains Mono",
    "Fira Code",
    "Source Code Pro",
];

pub fn set_typography(layout: &crate::layout::Layout) {
    FONT_OFFSET.set(layout.font_size.clamp(10, 20) as f32 - 13.);
    let family = |fonts: &[&str], index: usize, fallback| {
        fonts
            .get(index)
            .filter(|_| index != 0)
            .map_or(fallback, |name| Family::intern(name))
    };
    UI_FAMILY.set(family(UI_FONTS, layout.font_family, Family::Sans));
    CODE_FAMILY.set(family(CODE_FONTS, layout.mono_family, Family::Mono));
}

pub fn code_style(size: f32) -> TextStyle {
    TextStyle::new(size, 400.).family(CODE_FAMILY.get())
}

pub fn label(value: impl Into<String>, px: f32, color: Color) -> El {
    text(value.into())
        .font(TextStyle::new(px + FONT_OFFSET.get(), 400.).family(UI_FAMILY.get()))
        .color(color)
        .truncate()
}

pub fn bold(value: impl Into<String>, px: f32, color: Color) -> El {
    text(value.into())
        .font(TextStyle::new(px + FONT_OFFSET.get(), 600.).family(UI_FAMILY.get()))
        .color(color)
        .truncate()
}

pub fn mono(value: impl Into<String>, px: f32, color: Color) -> El {
    text(value.into())
        .font(code_style(px + FONT_OFFSET.get()))
        .color(color)
        .truncate()
}

pub const CONTROL_HEIGHT: f32 = 30.;

pub fn control_row() -> El {
    rune::row().center_y()
}

pub fn button(
    key: impl Into<String>,
    title: impl Into<String>,
    p: Palette,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let title = title.into();
    control_row()
        .key(key.into())
        .role("button")
        .focusable(true)
        .label(title.clone())
        .h(CONTROL_HEIGHT)
        .px(11.)
        .center()
        .radius(7.)
        .fill(p.field)
        .border(1., p.line)
        .hover(p.hover)
        .press_scale(0.98)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            action(s);
            s.finish_action(tx);
        })
        .child(
            text(title)
                .font(TextStyle::new(12.5, 500.).family(UI_FAMILY.get()))
                .color(p.ink),
        )
}

pub fn choice(
    key: impl Into<String>,
    title: impl Into<String>,
    selected: bool,
    p: Palette,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let title = title.into();
    control_row()
        .key(key.into())
        .role("button")
        .label(title.clone())
        .focusable(true)
        .checked(selected)
        .h(26.)
        .px(10.)
        .radius(6.)
        .center()
        .fill(if selected {
            p.card
        } else {
            rune::Color::TRANSPARENT
        })
        .border(
            1.,
            if selected {
                p.line
            } else {
                rune::Color::TRANSPARENT
            },
        )
        .hover(p.hover)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            action(s);
            s.finish_action(tx);
        })
        .child(
            text(title)
                .font(
                    TextStyle::new(12., if selected { 600. } else { 450. }).family(UI_FAMILY.get()),
                )
                .color(if selected { p.accent } else { p.muted }),
        )
}

pub fn group(p: Palette) -> El {
    rune::col()
        .padding(15.)
        .radius(12.)
        .border(1., p.line)
        .fill(p.card)
        .gap(11.)
}

pub fn primary(
    key: impl Into<String>,
    title: impl Into<String>,
    p: Palette,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let fill = if p.dark {
        Color::srgb(0x096fda)
    } else {
        p.accent
    };
    button(
        key,
        title,
        Palette {
            field: fill,
            ink: Color::WHITE,
            line: fill,
            hover: Color::srgb(0x005bbb),
            ..p
        },
        action,
    )
}

pub fn danger(
    key: impl Into<String>,
    title: impl Into<String>,
    p: Palette,
    action: impl Fn(&mut State) + 'static,
) -> El {
    button(
        key,
        title,
        Palette {
            ink: p.red,
            hover: p.red.alpha(0.1),
            ..p
        },
        action,
    )
}

pub fn tool(
    key: impl Into<String>,
    name: &str,
    title: &str,
    p: Palette,
    action: impl Fn(&mut State) + 'static,
) -> El {
    control_row()
        .key(key.into())
        .role("button")
        .focusable(true)
        .label(title.to_owned())
        .help(title.to_owned())
        .size(CONTROL_HEIGHT, CONTROL_HEIGHT)
        .center()
        .radius(7.)
        .hover(p.hover)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            action(s);
            s.finish_action(tx);
        })
        .child(icon(name, 17., p.ink))
}

pub fn field(
    key: &'static str,
    input: &TextEdit,
    placeholder: &str,
    p: Palette,
    get: fn(&mut State) -> &mut TextEdit,
) -> El {
    control_row()
        .h(CONTROL_HEIGHT)
        .gap(6.)
        .min_w(44.)
        .px(9.)
        .fill(p.field)
        .border(1., p.line)
        .radius(8.)
        .child(
            text_input(input, TextStyle::new(13., 400.).family(UI_FAMILY.get()))
                .key(key)
                .label(placeholder.to_owned())
                .placeholder(placeholder, p.muted)
                .color(p.ink)
                .single_line()
                .grow(1.)
                .min_w(0.)
                .on_edit(get),
        )
}

pub fn brand(px: f32) -> El {
    static MARK: Icon = Icon::svg("branchquay", include_str!("../icons/icon.svg"));
    rune::icon(&MARK, px)
}

pub fn icon(name: &str, px: f32, color: Color) -> El {
    macro_rules! line {
        ($id:literal,$d:literal) => {{
            static SYMBOL:Icon=Icon{name:$id,view:24.,body:concat!(r#"<path fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" d=""#,$d,r#""/>"#)};
            &SYMBOL
        }};
    }
    let symbol = match name {
        "alert" => line!(
            "alert",
            "M21 12A9 9 0 1 1 3 12A9 9 0 0 1 21 12ZM12 7.5V12.5M12 16H12.01"
        ),
        "timer" => line!(
            "timer",
            "M9 2H15M12 2V5M18 7L20 5M12 9V13L15 15M20 13A8 8 0 1 1 4 13A8 8 0 1 1 20 13"
        ),
        "timer-off" => line!(
            "timer-off",
            "M3 3L21 21M9 2H15M12 2V5M18 7L20 5M9 6A8 8 0 0 1 19 16M5 9A8 8 0 0 0 16 20"
        ),
        "log" => line!("log", "M5 5H19M5 10H19M5 15H15M5 20H12"),
        "pin" => line!("pin", "M14 3L21 10L18 11L14 15V20L4 10H9L13 6ZM9 15L3 21"),
        "expand" => line!("expand", "M14 4H20V10M20 4L14 10M4 14V20H10M4 20L10 14"),
        "restore" => line!("restore", "M14 4V10H20M14 10L20 4M4 14H10V20M10 14L4 20"),
        "capture" => line!(
            "capture",
            "M20 12A8 8 0 1 1 4 12A8 8 0 1 1 20 12M15 12A3 3 0 1 1 9 12A3 3 0 1 1 15 12"
        ),
        "down" => line!("down", "M6 9L12 15L18 9"),
        "reset" => line!("reset", "M5 5L5 11L11 11M5 10A8 8 0 1 1 6 17"),
        "keyboard" => line!(
            "keyboard",
            "M3 5H21V19H3ZM7 9H7.1M12 9H12.1M17 9H17.1M7 12H7.1M12 12H12.1M17 12H17.1M8 15H16"
        ),
        "mail" => line!(
            "mail",
            "M5 4H19Q22 4 22 7V17Q22 20 19 20H5Q2 20 2 17V7Q2 4 5 4ZM3 6L12 13L21 6"
        ),
        "projects" => line!(
            "projects",
            "M5 4H9Q10 4 10 5V9Q10 10 9 10H5Q4 10 4 9V5Q4 4 5 4ZM15 4H19Q20 4 20 5V9Q20 10 19 10H15Q14 10 14 9V5Q14 4 15 4ZM5 14H9Q10 14 10 15V19Q10 20 9 20H5Q4 20 4 19V15Q4 14 5 14ZM15 14H19Q20 14 20 15V19Q20 20 19 20H15Q14 20 14 19V15Q14 14 15 14Z"
        ),
        "folder" => line!(
            "folder",
            "M3 18V6Q3 4 5 4H10L12.5 7H19Q21 7 21 9V18Q21 20 19 20H5Q3 20 3 18ZM3 10H21"
        ),
        "server" => line!(
            "server",
            "M5 4H19Q21 4 21 6V9Q21 11 19 11H5Q3 11 3 9V6Q3 4 5 4ZM5 13H19Q21 13 21 15V18Q21 20 19 20H5Q3 20 3 18V15Q3 13 5 13ZM7 7.5H8M7 16.5H8"
        ),
        "traffic" => line!("traffic", "M2 13H6L10 4L14 20L17 10L19 13H22"),
        "settings" => line!(
            "settings",
            "M3 7H7M12 7H21M3 17H13M18 17H21M12 7A2.5 2.5 0 1 1 7 7A2.5 2.5 0 1 1 12 7M18 17A2.5 2.5 0 1 1 13 17A2.5 2.5 0 1 1 18 17"
        ),
        "refresh" => line!("refresh", "M20 9A8.5 8.5 0 1 0 20 15M20 4V9H15"),
        "plus" => line!("plus", "M12 4V20M4 12H20"),
        "minus" => line!("minus", "M4 12H20"),
        "close" => line!("close", "M6 6L18 18M6 18L18 6"),
        "fit" => line!("fit", "M4 9V4H9M15 4H20V9M20 15V20H15M9 20H4V15"),
        "sidebar" => line!(
            "sidebar",
            "M5 4H19Q21 4 21 6V18Q21 20 19 20H5Q3 20 3 18V6Q3 4 5 4ZM10 4V20"
        ),
        "link" => line!(
            "link",
            "M10 13A5 5 0 0 0 17 13L20 10A5 5 0 0 0 13 3L11 5M14 11A5 5 0 0 0 7 11L4 14A5 5 0 0 0 11 21L13 19"
        ),
        "external" => line!(
            "external",
            "M14 4H20V10M20 4L11 13M10 5H6Q4 5 4 7V18Q4 20 6 20H17Q19 20 19 18V14"
        ),
        "database" => line!(
            "database",
            "M4 6C4 1 20 1 20 6C20 11 4 11 4 6ZM4 6V18C4 23 20 23 20 18V6M4 12C4 17 20 17 20 12"
        ),
        "box" => line!(
            "box",
            "M12 2.5L21 7.5V17L12 22L3 17V7.5ZM3 7.5L12 12.5L21 7.5M12 12.5V22M7.5 5L16.5 10"
        ),
        "terminal" => line!(
            "terminal",
            "M4 4H20Q22 4 22 6V18Q22 20 20 20H4Q2 20 2 18V6Q2 4 4 4ZM6 9L9 12L6 15M12 15H17"
        ),
        "check" => line!("check", "M4 12L10 18L20 6"),
        "eye" => line!(
            "eye",
            "M2 12Q12 -3 22 12Q12 27 2 12ZM15 12A3 3 0 1 1 9 12A3 3 0 1 1 15 12"
        ),
        "search" => line!(
            "search",
            "M17 10.5A6.5 6.5 0 1 1 4 10.5A6.5 6.5 0 1 1 17 10.5M15 15L21 21"
        ),
        "star" => line!(
            "star",
            "M12 3L14.8 8.8L21 9.7L16.5 14L17.6 20.3L12 17.3L6.4 20.3L7.5 14L3 9.7L9.2 8.8Z"
        ),
        "pause" => line!("pause", "M7 5V19M17 5V19"),
        "export" => line!("export", "M12 3V15M7 10L12 15L17 10M4 15V20H20V15"),
        "play" => line!("play", "M7 4L20 12L7 20Z"),
        "stop" => line!("stop", "M5 5H19V19H5Z"),
        "trash" => line!(
            "trash",
            "M3 6H21M9 6V3H15V6M6 6L7 21H17L18 6M10 10V17M14 10V17"
        ),
        "copy" => line!("copy", "M9 8H19V21H9ZM5 16H4V3H14V4"),
        "back" => line!("back", "M15 5L8 12L15 19"),
        "selector" => line!("selector", "M7 9L12 4L17 9M7 15L12 20L17 15"),
        "chevron" => line!("chevron", "M9 5L16 12L9 19"),
        "branch" => line!(
            "branch",
            "M6 3V17M18 7C18 13 6 9 6 17M8.5 18A2.5 2.5 0 1 1 3.5 18A2.5 2.5 0 1 1 8.5 18M20.5 5A2.5 2.5 0 1 1 15.5 5A2.5 2.5 0 1 1 20.5 5"
        ),
        "web" => line!(
            "web",
            "M21 12A9 9 0 1 1 3 12A9 9 0 1 1 21 12M3 12H21M12 3C6 8 6 16 12 21C18 16 18 8 12 3"
        ),
        _ => line!(
            "info",
            "M21 12A9 9 0 1 1 3 12A9 9 0 1 1 21 12M12 11V16M12 7V7.5"
        ),
    };
    rune::icon(symbol, px).color(color)
}

#[cfg(test)]
mod typography_tests {
    use super::*;
    #[test]
    fn typography_switches_and_restores_system_fonts() {
        let mut layout = crate::layout::Layout::default();
        set_typography(&layout);
        assert_eq!(code_style(13.).family, Family::Mono);
        layout.mono_family = 1;
        layout.font_family = 2;
        set_typography(&layout);
        assert_eq!(code_style(13.).family, Family::intern("Menlo"));
        assert_eq!(UI_FAMILY.get(), Family::intern("Avenir Next"));
        set_typography(&crate::layout::Layout::default());
    }
}
