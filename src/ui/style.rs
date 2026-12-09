//! The drawing-sheet look of the widgets: square ink borders, lettering in
//! Barlow Condensed, figures in B612 Mono, the accent for what is chosen.

use iced::widget::{
    Column, Space, button, checkbox, column, container, pick_list, rich_text, row, scrollable,
    span, text, text_input,
};
use iced::{Background, Border, Color, Element, Font, Length, Padding, Shadow};
use sketch_draw::pen::{FIG, Ink, LETTER, LETTER_BOLD, PLOTTER, VELLUM};

use sketch_installer::model::{Msg, Tone};

/// The palette of the sheet, with the two colours the pen does not need.
#[derive(Debug, Clone, Copy)]
pub struct Colors {
    pub paper: Color,
    pub fill: Color,
    pub ink: Color,
    pub ink2: Color,
    pub hi: Color,
    pub ok: Color,
    pub pen: Ink,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    }
}

impl Colors {
    pub fn new(dark: bool) -> Self {
        let pen = if dark { PLOTTER } else { VELLUM };
        Self {
            paper: pen.paper,
            fill: if dark {
                rgb(0x11, 0x1A, 0x23)
            } else {
                rgb(0xE2, 0xEA, 0xF0)
            },
            ink: pen.ink,
            ink2: if dark {
                rgb(0x5E, 0x8F, 0xA3)
            } else {
                rgb(0x5F, 0x75, 0x91)
            },
            hi: pen.hi,
            ok: if dark {
                rgb(0x6F, 0xE3, 0xA8)
            } else {
                rgb(0x2F, 0x7D, 0x5B)
            },
            pen,
        }
    }

    pub fn tint(c: Color, a: f32) -> Color {
        Color { a: c.a * a, ..c }
    }
}

pub const LINE: f32 = 1.5;

/// A vertical scrollable in the look of the sheet: a thin ruled track with an
/// ink scroller that takes the accent while it is held, in place of the
/// grey bar of the default theme. The bar shows only when the content is
/// taller than the space.
pub fn scroll<'a, M: 'a>(
    c: &Colors,
    content: impl Into<Element<'a, M>>,
) -> scrollable::Scrollable<'a, M> {
    let c = *c;
    scrollable(content)
        .direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new()
                .width(3)
                .scroller_width(3)
                .spacing(8),
        ))
        .style(move |theme, status| {
            let held = match status {
                scrollable::Status::Hovered {
                    is_vertical_scrollbar_hovered,
                    ..
                } => is_vertical_scrollbar_hovered,
                scrollable::Status::Dragged {
                    is_vertical_scrollbar_dragged,
                    ..
                } => is_vertical_scrollbar_dragged,
                scrollable::Status::Active { .. } => false,
            };
            let rail = scrollable::Rail {
                background: Some(Colors::tint(c.ink, 0.12).into()),
                border: border(Color::TRANSPARENT, 0.0),
                scroller: scrollable::Scroller {
                    background: (if held { c.hi } else { c.ink2 }).into(),
                    border: border(Color::TRANSPARENT, 0.0),
                },
            };
            scrollable::Style {
                vertical_rail: rail,
                horizontal_rail: rail,
                ..scrollable::default(theme, status)
            }
        })
}

fn border(color: Color, width: f32) -> Border {
    Border {
        color,
        width,
        radius: 0.0.into(),
    }
}

pub fn h1<'a, M: 'a>(c: &Colors, s: &str) -> Element<'a, M> {
    text(s.to_string())
        .size(46)
        .font(LETTER_BOLD)
        .color(c.ink)
        .into()
}

pub fn sub<'a, M: 'a>(c: &Colors, s: &str) -> Element<'a, M> {
    text(s.to_uppercase()).size(14).color(c.ink2).into()
}

pub fn header<'a, M: 'a>(c: &Colors, title: &str, subtitle: &str) -> Element<'a, M> {
    column![h1(c, title), sub(c, subtitle)].spacing(4).into()
}

/// A field label, with a hint in figures on the right.
pub fn legend<'a, M: 'a>(c: &Colors, label: &str, hint: &str) -> Element<'a, M> {
    row![
        text(label.to_uppercase()).size(13).color(c.ink2),
        Space::new().width(Length::Fill),
        text(hint.to_string()).size(11).font(FIG).color(c.ink2),
    ]
    .spacing(10)
    .into()
}

pub fn msg<'a, M: 'a>(c: &Colors, m: &Msg) -> Element<'a, M> {
    let color = match m.tone {
        Tone::Note => c.ink2,
        Tone::Good => c.ok,
        Tone::Bad => c.hi,
    };
    text(m.text.clone()).size(12).font(FIG).color(color).into()
}

pub fn note<'a, M: 'a>(c: &Colors, s: impl Into<String>) -> Element<'a, M> {
    text(s.into()).size(12).font(FIG).color(c.ink2).into()
}

pub fn input<'a, M: Clone + 'a>(
    c: &Colors,
    value: &str,
    placeholder: &str,
    bad: bool,
    on_input: impl Fn(String) -> M + 'a,
) -> iced::widget::TextInput<'a, M> {
    let c = *c;
    text_input(placeholder, value)
        .id(super::focus::field_id())
        .on_input(on_input)
        .font(FIG)
        .size(16)
        .padding(Padding::from([8, 11]))
        .style(move |_, status| {
            let focused = matches!(status, text_input::Status::Focused { .. });
            text_input::Style {
                background: Background::Color(if bad {
                    Colors::tint(c.hi, 0.07)
                } else {
                    c.paper
                }),
                border: border(
                    if focused || bad { c.hi } else { c.ink },
                    if focused { 2.0 } else { LINE },
                ),
                icon: c.ink2,
                placeholder: Colors::tint(c.ink2, 0.6),
                value: c.ink,
                selection: Colors::tint(c.hi, 0.3),
            }
        })
}

/// A field: label with hint, the input, the message under it.
pub fn field<'a, M: 'a>(
    c: &Colors,
    label: &str,
    hint: &str,
    input: impl Into<Element<'a, M>>,
    m: Option<&Msg>,
) -> Element<'a, M> {
    let mut col = Column::new()
        .spacing(5)
        .push(legend(c, label, hint))
        .push(input);
    if let Some(m) = m {
        col = col.push(msg(c, m));
    }
    col.width(Length::Fill).into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Primary,
    Danger,
}

pub fn btn<'a, M: Clone + 'a>(
    c: &Colors,
    label: &str,
    kind: Kind,
    on: Option<M>,
) -> Element<'a, M> {
    let c = *c;
    let enabled = on.is_some();
    button(text(label.to_uppercase()).size(15))
        .padding(Padding::from([7, 14]))
        .on_press_maybe(on)
        .style(move |_, status| {
            let hover = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let (fg, edge, bg) = match kind {
                Kind::Plain => (c.ink, c.ink, if hover { Some(c.fill) } else { None }),
                Kind::Primary => (c.hi, c.hi, hover.then(|| Colors::tint(c.hi, 0.1))),
                Kind::Danger => (c.paper, c.hi, Some(c.hi)),
            };
            let a = if enabled { 1.0 } else { 0.45 };
            button::Style {
                background: bg.map(|b| Background::Color(Colors::tint(b, a))),
                text_color: Colors::tint(fg, a),
                border: border(Colors::tint(edge, a), LINE),
                shadow: Shadow::default(),
                snap: true,
            }
        })
        .into()
}

/// A choice button with a small second line: layouts, sizes, sources.
pub fn choice<'a, M: Clone + 'a>(
    c: &Colors,
    label: &str,
    small: &str,
    on: bool,
    enabled: bool,
    msg: M,
) -> Element<'a, M> {
    let c = *c;
    let small_color = if on { c.hi } else { c.ink2 };
    button(
        column![
            text(label.to_uppercase()).size(15),
            text(small.to_string())
                .size(10)
                .font(FIG)
                .color(Colors::tint(small_color, if enabled { 1.0 } else { 0.5 })),
        ]
        .spacing(1),
    )
    .padding(Padding::from([5, 10]))
    .on_press_maybe(enabled.then_some(msg))
    .style(move |_, status| {
        let hover = matches!(status, button::Status::Hovered);
        let a = if enabled { 1.0 } else { 0.38 };
        let (fg, edge, bg) = if on {
            (c.hi, c.hi, Some(Colors::tint(c.hi, 0.08)))
        } else {
            (c.ink, Colors::tint(c.ink, 0.4), hover.then_some(c.fill))
        };
        button::Style {
            background: bg.map(Background::Color),
            text_color: Colors::tint(fg, a),
            border: border(Colors::tint(edge, a), LINE),
            shadow: Shadow::default(),
            snap: true,
        }
    })
    .into()
}

pub fn check<'a, M: Clone + 'a>(
    c: &Colors,
    label: &str,
    on: bool,
    msg: Option<impl Fn(bool) -> M + 'a>,
) -> Element<'a, M> {
    let c = *c;
    let enabled = msg.is_some();
    checkbox(on)
        .label(label.to_string())
        .size(16)
        .text_size(14.5)
        .on_toggle_maybe(msg)
        .style(move |_, _| checkbox::Style {
            background: Background::Color(if on { c.hi } else { c.paper }),
            icon_color: c.paper,
            border: border(
                Colors::tint(
                    if on { c.hi } else { c.ink },
                    if enabled { 1.0 } else { 0.45 },
                ),
                LINE,
            ),
            text_color: Some(Colors::tint(c.ink, if enabled { 1.0 } else { 0.45 })),
        })
        .into()
}

pub fn select<'a, T, M>(
    c: &Colors,
    options: Vec<T>,
    selected: Option<T>,
    on: impl Fn(T) -> M + 'a,
) -> Element<'a, M>
where
    T: ToString + PartialEq + Clone + 'a,
    M: Clone + 'a,
{
    let c = *c;
    pick_list(options, selected, on)
        .font(FIG)
        .text_size(14)
        .padding(Padding::from([8, 11]))
        .width(Length::Fill)
        .style(move |_, status| pick_list::Style {
            text_color: c.ink,
            placeholder_color: c.ink2,
            handle_color: c.ink,
            background: Background::Color(c.paper),
            border: border(
                if matches!(status, pick_list::Status::Opened { .. }) {
                    c.hi
                } else {
                    c.ink
                },
                LINE,
            ),
        })
        .menu_style(move |_| iced::overlay::menu::Style {
            background: Background::Color(c.paper),
            border: border(c.ink, LINE),
            text_color: c.ink,
            selected_text_color: c.paper,
            selected_background: Background::Color(c.hi),
            shadow: Shadow::default(),
        })
        .into()
}

/// A box with an ink border.
pub fn boxed<'a, M: 'a>(
    c: &Colors,
    content: impl Into<Element<'a, M>>,
    edge: Color,
    pad: u16,
) -> Element<'a, M> {
    let paper = c.paper;
    container(content)
        .padding(pad)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(paper)),
            border: border(edge, LINE),
            ..Default::default()
        })
        .into()
}

/// A tinted, bordered cell: a row of a table that is chosen, blocked or missing.
pub fn cell<'a, M: 'a>(
    content: impl Into<Element<'a, M>>,
    bg: Option<Color>,
    edge: Option<Color>,
    pad: Padding,
) -> Element<'a, M> {
    container(content)
        .padding(pad)
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: bg.map(Background::Color),
            border: edge.map_or_else(Border::default, |e| border(e, LINE)),
            ..Default::default()
        })
        .into()
}

/// Generated Nix (or a file listing): comments in the second ink, strings
/// in the accent.
pub fn code<'a, M: 'a>(c: &Colors, lines: &[String], size: f32) -> Element<'a, M> {
    let mut spans: Vec<iced::widget::text::Span<'a, (), Font>> = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            spans.push(span("\n"));
        }
        if l.trim_start().starts_with('#') {
            spans.push(span(l.clone()).color(c.ink2));
            continue;
        }
        for (k, part) in l.split('"').enumerate() {
            if k % 2 == 1 {
                spans.push(span(format!("\"{part}\"")).color(c.hi));
            } else if !part.is_empty() {
                spans.push(span(part.to_string()).color(c.ink));
            }
        }
    }
    let body: Element<'a, M> = rich_text(spans)
        .font(FIG)
        .size(size)
        .line_height(1.5)
        .into();
    boxed(c, body, c.ink, 14)
}

/// Numbered notes beside a drawing.
pub fn callouts<'a, M: 'a>(c: &Colors, items: &[&str]) -> Element<'a, M> {
    let mut col = Column::new().spacing(8);
    for (i, s) in items.iter().enumerate() {
        let ink = c.ink;
        let n = container(text((i + 1).to_string()).size(11).font(FIG))
            .center_x(22)
            .center_y(22)
            .style(move |_| container::Style {
                border: Border {
                    color: ink,
                    width: 1.0,
                    radius: 11.0.into(),
                },
                ..Default::default()
            });
        col = col.push(row![n, text(s.to_string()).size(14).width(Length::Fill)].spacing(10));
    }
    col.into()
}

pub fn label<'a, M: 'a>(
    s: impl Into<String>,
    size: f32,
    font: Font,
    color: Color,
) -> Element<'a, M> {
    text(s.into()).size(size).font(font).color(color).into()
}

pub fn title<'a, M: 'a>(c: &Colors, s: &str) -> Element<'a, M> {
    text(s.to_string())
        .size(18)
        .font(LETTER_BOLD)
        .color(c.ink)
        .into()
}

pub fn caption<'a, M: 'a>(c: &Colors, s: &str) -> Element<'a, M> {
    text(s.to_uppercase())
        .size(12.5)
        .font(LETTER)
        .color(c.ink2)
        .into()
}
