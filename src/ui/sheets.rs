//! The views of the film, the seven sheets and the recovery sheet, with
//! their drawings.

use std::fmt;

use iced::widget::canvas::{self, Geometry};
use iced::widget::{
    Column, Row, Space, button, canvas as canvas_w, column, container, row, scrollable, text,
    text_editor,
};
use iced::{Alignment, Color, Element, Length, Padding, Rectangle, Renderer, Theme, mouse};
use sketch_draw::pen::{self, Align, FIG, Fit, LETTER, LETTER_BOLD, Pen};

use sketch_installer::backend::Mode;
use sketch_installer::error::Error;
use sketch_installer::hostgen::{self, Data};
use sketch_installer::install::{POINT_OF_NO_RETURN, Step};
use sketch_installer::model::backup::{self, Target};
use sketch_installer::model::disks::{Disk, EspSize, Layout, size_text};
use sketch_installer::model::hardware as hw;
use sketch_installer::model::kernel::{self, Arch, Kernel, Machine};
use sketch_installer::model::network::{
    EapMethod, Found, HiddenSecurity, IfaceKind, Inner, IpMode, KillSwitch, Security, WgSource,
};
use sketch_installer::model::operator::{KEYBOARDS, LOCALES, Root, ZONES};
use sketch_installer::model::{Msg, Sheet, Tone};

use super::film::{self, Content, Phase, Stage};
use super::frame::{Block, RAIL};
use super::style::{self, Colors, Kind};
use super::{
    App, Counter, FieldId, Loaded, Message, Screen, StepState, Test, Tile, mono, tile_button,
};

type El<'a> = Element<'a, Message>;

const ICONS: [&str; 7] = [
    "user", "disk", "kernel", "wifi", "backup", "review", "install",
];

// ---------------------------------------------------------------- frame

pub fn block(app: &App) -> Block {
    let host = if app.choices.operator.host_name.is_empty() {
        "—".to_string()
    } else {
        app.choices.operator.host_name.clone()
    };
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    let sheet = |title: &str, n: usize, units: &str, notes: &[&str]| Block {
        title: title.into(),
        sheet: format!("{n} / 7"),
        k1: "HOST".into(),
        v1: host.clone(),
        scale: "1 : 1".into(),
        units: units.into(),
        notes: s(notes),
    };
    match &app.screen {
        Screen::Film => film_block(film::phase(app.film_ms())),
        Screen::Still(c) => match c {
            Content::Fold => film_block(Phase::Prologue),
            Content::Scene(i) => film_block(Phase::Scene(*i)),
            Content::Finale { .. } => film_block(Phase::Finale),
        },
        Screen::Recovery(_) => Block {
            title: "RECOVERY".into(),
            sheet: "—".into(),
            k1: "HOST".into(),
            v1: host,
            scale: "—".into(),
            units: "UNITS: —".into(),
            notes: s(&[
                "The installer stopped on an internal error.",
                "The log is saved; nothing more is written.",
            ]),
        },
        Screen::Sheet(sh) => match sh {
            Sheet::Operator => sheet(
                "OPERATOR",
                1,
                "UNITS: CHARACTERS · BIT",
                &[
                    "Every field can be changed again before the install starts.",
                    "The password never leaves this machine; only its hash is stored.",
                ],
            ),
            Sheet::Disks => sheet(
                "DISKS",
                2,
                "UNITS: TB · BIT",
                &[
                    "Nothing is erased until the last sheet; this sheet only plans.",
                    "The passphrase is asked at every boot. Nobody can recover it if it is lost.",
                ],
            ),
            Sheet::Kernel => sheet(
                "KERNEL",
                3,
                "UNITS: FEATURE LEVELS",
                &[
                    "The installer reads the CPU and offers only kernels it can run.",
                    "The scheduler is fixed: scx_lavd; the Control Panel switches it later.",
                ],
            ),
            Sheet::Network => sheet(
                "NETWORK",
                4,
                "UNITS: % · GHz",
                &[
                    "A network lets the install download the parts this stick lacks; without one it uses only the stick.",
                    "Choose no network to skip this sheet; connect later from the top bar.",
                ],
            ),
            Sheet::Backup => sheet(
                "BACKUP",
                5,
                "UNITS: COPIES · TIME",
                &[
                    "Local copies are always on; how many is your choice.",
                    "Skip the remote now and add it in the Control Panel later.",
                ],
            ),
            Sheet::Review => sheet(
                "REVIEW",
                6,
                "UNITS: —",
                &[
                    "Nothing has been written yet. Change any row with its link.",
                    "Install erases the listed disks; it cannot be undone.",
                ],
            ),
            Sheet::Install => sheet(
                "INSTALL",
                7,
                "UNITS: % · GiB · min",
                &[
                    "Keep the machine on and plugged in until the last step.",
                    "The log is saved to /persist/var/log/sketch-install.log.",
                ],
            ),
        },
    }
}

fn film_block(p: Phase) -> Block {
    let s = |v: [&str; 2]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    match p {
        Phase::Prologue => Block {
            title: "FOLD".into(),
            sheet: "0 / 7".into(),
            k1: "ERA".into(),
            v1: "—".into(),
            scale: "4 : 1".into(),
            units: "UNITS: YEARS · mm · BIT".into(),
            notes: s([
                "A sheet of paper, folded into a plane.",
                "It flies ahead through each era. Skip film or Esc goes straight to the installer.",
            ]),
        },
        Phase::Scene(i) => {
            let sc = film::scene(i);
            Block {
                title: sc.title.into(),
                sheet: format!("{} / 7", i + 1),
                k1: "ERA".into(),
                v1: sc.era.into(),
                scale: sc.scale.into(),
                units: "UNITS: YEARS · mm · BIT".into(),
                notes: s(sc.notes),
            }
        }
        Phase::Finale | Phase::Done => Block {
            title: "SKETCH LINUX".into(),
            sheet: "—".into(),
            k1: "ERA".into(),
            v1: "NOW".into(),
            scale: "1 : 1".into(),
            units: "UNITS: YEARS · mm · BIT".into(),
            notes: s([
                "The next sheets set up this computer.",
                "Nothing is written to a disk until the last sheet.",
            ]),
        },
    }
}

/// The rail of tiles at the left. It measures its height and takes compact
/// tiles when the full ones do not fit, so that it never needs a scrollbar.
/// Only on a screen too short even for compact tiles does it scroll, with the
/// mouse wheel and without a visible bar.
pub fn rail(app: &App) -> El<'_> {
    iced::widget::responsive(move |size| {
        let tiles = rail_tiles(app).len() as f32;
        let fits = |tile: Tile, gap: f32| {
            tiles * tile.height() + (tiles - 1.0).max(0.0) * gap <= size.height
        };
        let (tile, gap) = if fits(Tile::FULL, 10.0) {
            (Tile::FULL, 10.0)
        } else {
            (Tile::COMPACT, 6.0)
        };
        let col = rail_column(app, tile, gap);
        if fits(tile, gap) {
            container(col).height(Length::Fill).into()
        } else {
            scrollable(col)
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::hidden(),
                ))
                .height(Length::Fill)
                .into()
        }
    })
    .into()
}

/// One tile of the rail: icon, label, whether it is the current one, whether
/// it can be pressed, and what pressing it does.
type RailTile = (&'static str, String, bool, bool, Option<Message>);

fn rail_tiles(app: &App) -> Vec<RailTile> {
    let mut tiles: Vec<RailTile> = Vec::new();
    match &app.screen {
        Screen::Film | Screen::Still(_) => {
            let current = match &app.screen {
                Screen::Film => match film::phase(app.film_ms()) {
                    Phase::Scene(i) => Some(i),
                    _ => None,
                },
                Screen::Still(Content::Scene(i)) => Some(*i),
                _ => None,
            };
            for (i, sc) in film::SCENES.iter().enumerate() {
                tiles.push((sc.icon, sc.era.to_string(), current == Some(i), true, None));
            }
        }
        _ => {
            let current = match app.screen {
                Screen::Sheet(s) => Some(s),
                _ => None,
            };
            let installing = app.install.is_some();
            for (i, s) in Sheet::ALL.iter().enumerate() {
                let enabled = if installing {
                    *s == Sheet::Install
                } else {
                    *s != Sheet::Install
                };
                let icon = ICONS.get(i).copied().unwrap_or("review");
                tiles.push((
                    icon,
                    format!("S{}", i + 1),
                    current == Some(*s),
                    enabled,
                    enabled.then_some(Message::Go(*s)),
                ));
            }
        }
    }
    tiles.push((
        "terminal",
        "TERM".to_string(),
        false,
        true,
        Some(Message::Terminal),
    ));
    tiles.push((
        "power",
        "POWER".to_string(),
        app.power_menu,
        true,
        Some(Message::PowerMenu(!app.power_menu)),
    ));
    tiles
}

fn rail_column(app: &App, tile: Tile, gap: f32) -> Column<'_, Message> {
    let c = &app.c;
    let tiles = rail_tiles(app);
    let last = tiles.len().saturating_sub(2);
    let mut col = Column::new().spacing(gap).width(RAIL - 20.0);
    for (i, (icon, label, on, enabled, msg)) in tiles.into_iter().enumerate() {
        // TERM and POWER sit at the bottom.
        if i == last {
            col = col.push(Space::new().height(Length::Fill));
        }
        col = col.push(tile_button(c, tile, icon, &label, on, enabled, msg));
    }
    col
}

pub fn power_menu(app: &App) -> El<'_> {
    let c = &app.c;
    let body = column![
        style::title(c, "POWER"),
        style::note(
            c,
            "Turning the machine off now leaves the disks as they are."
        ),
        row![
            style::btn(c, "Restart", Kind::Plain, Some(Message::Reboot)),
            style::btn(c, "Power off", Kind::Plain, Some(Message::PowerOff)),
            style::btn(c, "Back", Kind::Primary, Some(Message::PowerMenu(false))),
        ]
        .spacing(10),
    ]
    .spacing(10);
    container(container(style::boxed(c, body, c.ink, 14)).width(420))
        .align_left(Length::Fill)
        .align_bottom(Length::Fill)
        .into()
}

pub fn main(app: &App) -> El<'_> {
    match &app.screen {
        Screen::Film => film_view(app, film::film_frame(app.film_ms()), Some(app.film_ms())),
        Screen::Still(c) => film_view(app, film::still(*c), None),
        Screen::Recovery(what) => recovery(app, what),
        Screen::Sheet(s) => match s {
            Sheet::Operator => operator(app),
            Sheet::Disks => disks(app),
            Sheet::Kernel => kernel_sheet(app),
            Sheet::Network => network(app),
            Sheet::Backup => backup_sheet(app),
            Sheet::Review => review(app),
            Sheet::Install => install(app),
        },
    }
}

/// Why a sheet cannot be left yet, if it cannot.
pub fn blocker(app: &App, s: Sheet) -> Option<String> {
    let Some((disks, _, found)) = app.input() else {
        return Some("The machine is still being read. Wait a moment.".into());
    };
    let ch = &app.choices;
    match s {
        Sheet::Operator => {
            (!ch.operator.check().ok).then(|| "Fill in the marked fields first.".into())
        }
        Sheet::Disks => {
            let c = ch.storage.check(&disks, &app.tpm);
            (!c.ok).then(|| {
                if ch.storage.picked.is_empty() {
                    "Pick at least one disk first.".to_string()
                } else if c.layout.is_bad() {
                    c.layout.text.clone()
                } else {
                    "Set the disk passphrase first.".to_string()
                }
            })
        }
        Sheet::Kernel => None,
        Sheet::Network => (!ch.network.check(&found).ok).then(|| {
            "Finish the marked fields, or click the chosen network again to choose none.".into()
        }),
        Sheet::Backup => ch
            .backup
            .check(ch.network.online(&found))
            .blocker
            .map(str::to_string),
        Sheet::Review | Sheet::Install => None,
    }
}

// ---------------------------------------------------------------- pieces

fn split<'a>(c: &Colors, form: impl Into<El<'a>>, aside: impl Into<El<'a>>) -> El<'a> {
    style::scroll(
        c,
        row![
            container(form.into()).width(Length::FillPortion(105)),
            container(aside.into()).width(Length::FillPortion(95)),
        ]
        .spacing(40)
        .padding(Padding {
            right: 14.0,
            ..Padding::ZERO
        }),
    )
    .height(Length::Fill)
    .into()
}

fn status_text(app: &App, sheet: Sheet, complete: bool, extra: &str) -> El<'static> {
    let c = &app.c;
    match &app.status_bad {
        Some(b) => style::label(b.clone(), 12.0, FIG, c.hi),
        None => {
            let n = sheet.index() + 1;
            let s = if complete {
                format!("Sheet {n} of 7 · complete{extra}")
            } else {
                format!("Sheet {n} of 7{extra}")
            };
            style::label(s, 12.0, FIG, c.ink2)
        }
    }
}

fn actions<'a>(app: &App, status: El<'a>, buttons: Vec<El<'a>>) -> El<'a> {
    let mut r = Row::new()
        .spacing(12)
        .align_y(Alignment::Center)
        .push(container(status).width(Length::Fill));
    if app.cfg.backend.mode() != Mode::Real {
        r = r.push(style::label("DRY RUN", 12.0, FIG, app.c.hi));
    }
    if let Some(e) = &app.action_error {
        r = r.push(style::label(e.to_string(), 12.0, FIG, app.c.hi));
    }
    for b in buttons {
        r = r.push(b);
    }
    column![
        canvas_w(Rule { color: app.c.ink2 })
            .width(Length::Fill)
            .height(2),
        r
    ]
    .spacing(12)
    .into()
}

fn sheet_view<'a>(app: &App, title: &str, sub: &str, body: El<'a>, actions: El<'a>) -> El<'a> {
    column![style::header(&app.c, title, sub), body, actions]
        .spacing(16)
        .into()
}

fn pair<'a>(a: El<'a>, b: El<'a>) -> El<'a> {
    row![a, b].spacing(14).into()
}

/// The width of the right-hand column, for drawings with a fixed aspect.
fn aside_width(app: &App) -> f32 {
    let main =
        app.size.width - 2.0 * (super::frame::PAD_X + super::frame::ZONE) - RAIL - 70.0 - 14.0;
    ((main - 40.0) * 0.95 / 2.0).max(200.0)
}

fn figure<'a, P: canvas::Program<Message> + 'a>(app: &App, p: P, w: f32, h: f32) -> El<'a> {
    let width = aside_width(app);
    canvas_w(p).width(Length::Fill).height(width * h / w).into()
}

#[derive(Debug, Clone, PartialEq)]
struct Opt {
    i: usize,
    label: String,
}

impl fmt::Display for Opt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

fn loading<'a>(app: &App, what: &str) -> El<'a> {
    style::note(&app.c, format!("Reading {what}…"))
}

fn failed<'a>(app: &App, e: &Error) -> El<'a> {
    error_box(
        app,
        "COULD NOT READ THIS MACHINE",
        e,
        None,
        vec![style::btn(
            &app.c,
            "Read again",
            Kind::Primary,
            Some(Message::Rescan),
        )],
    )
}

fn error_box<'a>(
    app: &App,
    title: &str,
    e: &Error,
    state: Option<&str>,
    buttons: Vec<El<'a>>,
) -> El<'a> {
    let c = &app.c;
    let mut col = Column::new()
        .spacing(6)
        .push(style::label(title.to_string(), 17.0, LETTER_BOLD, c.hi))
        .push(style::caption(c, "What happened"))
        .push(text(e.to_string()).size(14));
    if let Some(s) = state {
        col = col
            .push(style::caption(c, "The disks now"))
            .push(text(s.to_string()).size(14));
    }
    col = col
        .push(style::caption(c, "What to do"))
        .push(text(e.advice().to_string()).size(14));
    if let Some(t) = e.output_tail()
        && !t.trim().is_empty()
    {
        col = col.push(style::label(t, 11.0, FIG, c.ink2));
    }
    if !buttons.is_empty() {
        col = col.push(Row::from_vec(buttons).spacing(10));
    }
    style::boxed(c, col, c.hi, 12)
}

// ---------------------------------------------------------------- film

fn film_view(app: &App, frame: film::Frame, t: Option<f32>) -> El<'_> {
    let c = &app.c;
    let (title, sub) = match app.screen {
        Screen::Still(Content::Fold) => (
            "SKETCH".to_string(),
            "Every machine starts as a drawing".to_string(),
        ),
        Screen::Still(Content::Scene(i)) => (
            film::scene(i).title.to_string(),
            film::scene(i).sub.to_string(),
        ),
        Screen::Still(Content::Finale { .. }) => {
            ("SKETCH LINUX".into(), "Now draw your own machine".into())
        }
        _ => match film::phase(t.unwrap_or(0.0)) {
            Phase::Prologue => ("SKETCH".into(), "Every machine starts as a drawing".into()),
            Phase::Scene(i) => (
                film::scene(i).title.to_string(),
                film::scene(i).sub.to_string(),
            ),
            _ => ("SKETCH LINUX".into(), "Now draw your own machine".into()),
        },
    };
    let ms = t.unwrap_or(match app.screen {
        Screen::Still(Content::Scene(i)) => film::PROLOGUE + (i + 1) as f32 * film::SCENE,
        Screen::Still(Content::Fold) => 0.0,
        _ => film::TOTAL,
    });
    let secs = (ms / 1000.0) as u32;
    let bar = row![
        mono(format!("00:{secs:02}"), 12.0, c.ink2),
        canvas_w(Track {
            c: *c,
            f: (ms / film::TOTAL).clamp(0.0, 1.0)
        })
        .width(Length::Fill)
        .height(9),
        style::btn(c, "Skip film", Kind::Plain, Some(Message::SkipFilm)),
    ]
    .spacing(14)
    .align_y(Alignment::Center);
    column![
        style::header(c, &title, &sub),
        canvas_w(Stage { frame, ink: c.pen })
            .width(Length::Fill)
            .height(Length::Fill),
        bar,
    ]
    .spacing(10)
    .into()
}

struct Track {
    c: Colors,
    f: f32,
}

impl canvas::Program<Message> for Track {
    type State = ();
    fn draw(
        &self,
        _: &(),
        r: &Renderer,
        _: &Theme,
        b: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = pen::frame(r, b);
        {
            let mut p = Pen::new(
                &mut frame,
                self.c.pen,
                Fit {
                    scale: 1.0,
                    origin: iced::Vector::ZERO,
                },
            );
            p.line(0.0, 4.5, b.width, 4.5, self.c.ink2, 1.0);
            for i in 0..7 {
                let x = (film::PROLOGUE + i as f32 * film::SCENE) / film::TOTAL * b.width;
                p.line(x, 0.0, x, 9.0, self.c.ink2, 1.0);
            }
            p.fill_rect(0.0, 2.0, b.width * self.f, 5.0, self.c.hi);
        }
        vec![frame.into_geometry()]
    }
}

/// The dashed line above the actions.
struct Rule {
    color: Color,
}

impl canvas::Program<Message> for Rule {
    type State = ();
    fn draw(
        &self,
        _: &(),
        r: &Renderer,
        _: &Theme,
        b: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = pen::frame(r, b);
        {
            let mut p = Pen::new(
                &mut frame,
                sketch_draw::pen::VELLUM,
                Fit {
                    scale: 1.0,
                    origin: iced::Vector::ZERO,
                },
            );
            p.dashed(0.0, 1.0, b.width, 1.0, self.color, 1.0);
        }
        vec![frame.into_geometry()]
    }
}

// ---------------------------------------------------------------- sheet 1

/// The password strength as a dimension line: a hatched bar over a scale.
struct Strength {
    c: Colors,
    bits: u32,
    weak_below: u32,
}

impl canvas::Program<Message> for Strength {
    type State = ();
    fn draw(
        &self,
        _: &(),
        r: &Renderer,
        _: &Theme,
        b: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = pen::frame(r, b);
        {
            let c = &self.c;
            let mut p = Pen::new(
                &mut frame,
                c.pen,
                Fit {
                    scale: 1.0,
                    origin: iced::Vector::ZERO,
                },
            );
            let w = (b.width - 76.0).max(10.0);
            let f = (self.bits as f32 / 100.0).min(1.0);
            let edge = if self.bits < self.weak_below {
                c.hi
            } else {
                c.ink
            };
            if f > 0.0 {
                p.hatch(0.0, 4.0, w * f, 8.0, 4.0, c.ink, 1.0);
                p.rect(0.0, 4.0, w * f, 8.0, edge, 1.0);
            }
            p.line(0.0, 16.0, w, 16.0, c.ink2, 1.0);
            for i in 0..5 {
                let x = w * i as f32 / 4.0;
                p.line(x, 12.0, x, 20.0, c.ink2, 1.0);
            }
            p.text(
                w + 10.0,
                16.0,
                format!("≈ {} BIT", self.bits),
                11.0,
                FIG,
                c.ink2,
                Align::Left,
            );
        }
        vec![frame.into_geometry()]
    }
}

fn strength<'a>(app: &App, bits: u32, weak_below: u32) -> El<'a> {
    canvas_w(Strength {
        c: app.c,
        bits,
        weak_below,
    })
    .width(Length::Fill)
    .height(22)
    .into()
}

fn bad(m: &Msg) -> bool {
    m.tone == Tone::Bad
}

fn operator(app: &App) -> El<'_> {
    let c = &app.c;
    let o = &app.choices.operator;
    let chk = o.check();
    let kb: Vec<Opt> = KEYBOARDS
        .iter()
        .enumerate()
        .map(|(i, k)| Opt {
            i,
            label: k.name.into(),
        })
        .collect();
    let zones: Vec<Opt> = ZONES
        .iter()
        .enumerate()
        .map(|(i, z)| Opt {
            i,
            label: z.unwrap_or("Automatic").into(),
        })
        .collect();
    let locs: Vec<Opt> = LOCALES
        .iter()
        .enumerate()
        .map(|(i, l)| Opt {
            i,
            label: l.name.into(),
        })
        .collect();
    let sel = |v: &[Opt], i: usize| v.get(i).cloned();
    let region_msg = format!(
        "Keyboard {} applies to the installed system; type the passwords below with the keyboard as it works now. Dates and numbers look like {}.{}",
        o.keyboard().name,
        o.locale().sample,
        if o.zone().is_none() {
            " The time zone follows the location once a network is up."
        } else {
            ""
        }
    );
    let region = column![
        style::legend(c, "Region", "the installer itself stays in English for now"),
        row![
            column![
                style::caption(c, "Keyboard"),
                style::select(c, kb.clone(), sel(&kb, o.keyboard), |x: Opt| {
                    Message::Keyboard(x.i)
                })
            ]
            .spacing(5)
            .width(Length::FillPortion(11)),
            column![
                style::caption(c, "Time zone"),
                style::select(c, zones.clone(), sel(&zones, o.zone), |x: Opt| {
                    Message::Zone(x.i)
                })
            ]
            .spacing(5)
            .width(Length::FillPortion(12)),
            column![
                style::caption(c, "Formats"),
                style::select(c, locs.clone(), sel(&locs, o.locale), |x: Opt| {
                    Message::Locale(x.i)
                })
            ]
            .spacing(5)
            .width(Length::FillPortion(10)),
        ]
        .spacing(10),
        style::note(c, region_msg),
    ]
    .spacing(5);
    let pw = column![
        style::legend(c, "Password", ""),
        style::input(
            c,
            o.password.expose(),
            "",
            bad(&chk.password),
            Message::Password
        )
        .secure(true),
        strength(app, chk.bits, 50),
        style::msg(c, &chk.password),
    ]
    .spacing(5);
    let form = column![
        region,
        style::field(
            c,
            "Full name",
            "shown at login",
            style::input(
                c,
                &o.full_name,
                "Ada Lovelace",
                bad(&chk.full_name),
                Message::FullName
            ),
            Some(&chk.full_name)
        ),
        pair(
            style::field(
                c,
                "User name",
                "a–z 0–9 _ -",
                style::input(
                    c,
                    &o.user_name,
                    "ada",
                    bad(&chk.user_name),
                    Message::UserName
                ),
                Some(&chk.user_name)
            ),
            style::field(
                c,
                "Machine name",
                "on the network",
                style::input(
                    c,
                    &o.host_name,
                    "analytical",
                    bad(&chk.host_name),
                    Message::HostName
                ),
                Some(&chk.host_name)
            ),
        ),
        pair(
            pw.into(),
            style::field(
                c,
                "Repeat password",
                "",
                style::input(
                    c,
                    o.password2.expose(),
                    "",
                    bad(&chk.password2),
                    Message::Password2
                )
                .secure(true),
                Some(&chk.password2)
            ),
        ),
        column![
            style::legend(c, "Root account", ""),
            row![
                style::choice(
                    c,
                    "Locked · use sudo",
                    "no root password",
                    o.root == Root::Locked,
                    true,
                    Message::Root(Root::Locked)
                ),
                style::choice(
                    c,
                    "Same password",
                    "as the administrator",
                    o.root == Root::Same,
                    true,
                    Message::Root(Root::Same)
                ),
            ]
            .spacing(8),
        ]
        .spacing(5),
    ]
    .spacing(14);
    let host = if o.host_name.is_empty() {
        "machine"
    } else {
        &o.host_name
    };
    let user = if o.user_name.is_empty() {
        "you"
    } else {
        &o.user_name
    };
    let mut lines = vec!["# Sheet 1 · Operator".to_string()];
    if let Some((d, m, f)) = app.input() {
        lines.extend(app.hostgen_input(&d, &m, &f).operator_lines());
    }
    lines.push(String::new());
    lines.push(format!("# /persist/secrets/{user}.hash   (yescrypt, 600)"));
    lines.push(if o.root == Root::Same {
        "# /persist/secrets/root.hash  (same password)".into()
    } else {
        "# root: locked, no hash written".into()
    });
    let aside = column![
        style::title(c, "DETAIL A — WHAT THIS SHEET WRITES"),
        style::caption(c, &format!("hosts/{host}/default.nix · updated as you type")),
        style::code(c, &lines, 12.5),
        style::callouts(c, &[
            "The password is stored only as a yescrypt hash, in /persist/secrets, mode 600.",
            "The administrator can use sudo, change the network, and approve the computer-use agent.",
            "Guests and more users come later, from the control panel.",
        ]),
    ]
    .spacing(10);
    let acts = actions(
        app,
        status_text(app, Sheet::Operator, chk.ok, ""),
        vec![
            style::btn(c, "Replay film", Kind::Plain, Some(Message::ReplayFilm)),
            style::btn(
                c,
                "Next sheet · Disks →",
                Kind::Primary,
                Some(Message::Next),
            ),
        ],
    );
    sheet_view(
        app,
        "OPERATOR",
        "Who uses this machine · the first account is its administrator",
        split(c, form, aside),
        acts,
    )
}

// ---------------------------------------------------------------- sheet 2

fn tag<'a>(s: &str, color: Color) -> El<'a> {
    let col = color;
    container(text(s.to_uppercase()).size(11).color(col))
        .padding(Padding::from([1, 6]))
        .style(move |_| container::Style {
            border: iced::Border {
                color: col,
                width: 1.0,
                radius: 0.0.into(),
            },
            ..Default::default()
        })
        .into()
}

fn disk_row<'a>(app: &App, d: &Disk) -> El<'a> {
    let c = &app.c;
    let at = d
        .by_id
        .as_ref()
        .and_then(|id| app.choices.storage.picked.iter().position(|p| p == id));
    let blocked = d.blocked();
    let mark = if blocked.is_some() {
        "—"
    } else if at.is_some() {
        "■"
    } else {
        "□"
    };
    let name_color = if at.is_some() {
        c.hi
    } else if blocked.is_some() {
        c.ink2
    } else {
        c.ink
    };
    let mut name =
        Row::new()
            .spacing(6)
            .push(style::label(d.dev.clone(), 15.0, LETTER_BOLD, name_color));
    if let Some(i) = at {
        name = name.push(style::label(format!("disk{i}"), 11.0, FIG, c.hi));
    }
    let holds_color = if blocked.is_some() {
        c.ink2
    } else if d.has_data {
        c.hi
    } else {
        Colors::tint(c.ink, 0.6)
    };
    let holds = blocked.clone().unwrap_or_else(|| d.holds.clone());
    let body = row![
        style::label(mark, 16.0, FIG, if at.is_some() { c.hi } else { c.ink2 }),
        column![
            name,
            style::label(
                d.by_id
                    .clone()
                    .unwrap_or_else(|| "no /dev/disk/by-id name".into()),
                10.5,
                FIG,
                c.ink2
            )
        ]
        .width(Length::FillPortion(5)),
        column![
            text(d.model.clone()).size(14.5),
            style::label(d.kind.label(), 10.5, FIG, c.ink2)
        ]
        .width(Length::FillPortion(3)),
        container(mono(size_text(d.size), 13.0, c.ink))
            .width(Length::FillPortion(1))
            .align_right(Length::FillPortion(1)),
        container(tag(&holds, holds_color)).width(Length::FillPortion(3)),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    let bg = if blocked.is_some() {
        Some(Colors::tint(c.ink, 0.06))
    } else if at.is_some() {
        Some(Colors::tint(c.hi, 0.09))
    } else {
        None
    };
    let msg = match (&d.by_id, &blocked) {
        (Some(id), None) => Some(Message::ToggleDisk(id.clone())),
        _ => None,
    };
    button(style::cell(body, bg, None, Padding::from([5, 8])))
        .padding(0)
        .on_press_maybe(msg)
        .style(|_, _| button::Style::default())
        .into()
}

fn disks(app: &App) -> El<'_> {
    let c = &app.c;
    let st = &app.choices.storage;
    let list: Vec<Disk> = match &app.disks {
        Loaded::Ready(d) => d.clone(),
        _ => Vec::new(),
    };
    let chk = st.check(&list, &app.tpm);
    let table: El<'_> = match &app.disks {
        Loaded::Loading => loading(app, "the disks"),
        Loaded::Failed(e) => failed(app, e),
        Loaded::Ready(d) if d.is_empty() => {
            style::note(c, "No disk was found. Connect one, then read again.")
        }
        Loaded::Ready(d) => {
            let mut col = Column::new();
            for disk in d {
                col = col.push(disk_row(app, disk));
            }
            style::boxed(c, col, c.ink, 0)
        }
    };
    let n = st.picked.len();
    let layouts = Row::with_children(Layout::ALL.iter().map(|l| {
        let why = l.misfit(n);
        let small = why.clone().unwrap_or_else(|| l.sub().to_string());
        style::choice(
            c,
            l.name(),
            &small,
            st.layout() == *l,
            why.is_none(),
            Message::Layout(*l),
        )
    }))
    .spacing(6)
    .wrap();
    let esp = Row::with_children(
        EspSize::ALL
            .iter()
            .map(|e| style::choice(c, e.label(), e.sub(), st.esp == *e, true, Message::Esp(*e))),
    )
    .spacing(6);
    let tpm_ok = app.tpm.found.is_some();
    let form = column![
        column![
            style::legend(
                c,
                "Table 1 — Disks found",
                "click in the order you want them; the first holds /boot"
            ),
            table,
            row![
                Space::new().width(Length::Fill),
                style::btn(
                    c,
                    "Read the disks again",
                    Kind::Plain,
                    Some(Message::Rescan)
                )
            ],
        ]
        .spacing(5),
        column![
            style::legend(c, "Layout", ""),
            layouts,
            style::msg(c, &chk.layout)
        ]
        .spacing(5),
        column![
            style::legend(c, "Boot partition (ESP) on each disk", ""),
            esp,
            style::note(c, st.esp.note())
        ]
        .spacing(5),
        column![
            style::legend(c, "Encryption · required", ""),
            style::note(
                c,
                "aes-256-gcm on the whole pool · the passphrase is asked at every boot"
            ),
        ]
        .spacing(5),
        pair(
            column![
                style::legend(c, "Disk passphrase", ""),
                style::input(
                    c,
                    st.passphrase.expose(),
                    "",
                    bad(&chk.passphrase),
                    Message::Passphrase
                )
                .secure(true),
                strength(app, chk.bits, 60),
                style::msg(c, &chk.passphrase),
            ]
            .spacing(5)
            .into(),
            style::field(
                c,
                "Repeat passphrase",
                "",
                style::input(
                    c,
                    st.passphrase2.expose(),
                    "",
                    bad(&chk.passphrase2),
                    Message::Passphrase2
                )
                .secure(true),
                Some(&chk.passphrase2)
            ),
        ),
        column![
            style::check(
                c,
                "Also unlock from a USB key stick, sealed to this machine's TPM",
                st.usb_unlock,
                tpm_ok.then_some(Message::UsbUnlock)
            ),
            style::msg(c, &chk.usb),
        ]
        .spacing(5),
    ]
    .spacing(12);
    let fig = st.figures(&list);
    let figures = row![
        fig_cell(
            c,
            "USABLE",
            fig.usable
                .map_or("—".into(), |u| format!("≈ {}", size_text(u)))
        ),
        fig_cell(c, "SURVIVES", fig.survives.clone()),
        fig_cell(
            c,
            "BOOT COPIES",
            if fig.boot_copies == 0 {
                "—".into()
            } else {
                fig.boot_copies.to_string()
            }
        ),
    ];
    let mut lines = vec!["# Sheet 2 · Disks — every disk listed is erased at install".to_string()];
    if let Some((d, m, f)) = app.input() {
        lines.extend(app.hostgen_input(&d, &m, &f).storage_lines());
    }
    lines.push("# encryption is fixed: aes-256-gcm, passphrase at boot".into());
    let mut warn = Column::new().spacing(3);
    for w in &chk.warnings {
        warn = warn.push(style::label(format!("• {w}"), 11.5, FIG, c.hi));
    }
    let chosen: Vec<Disk> = st.chosen(&list).into_iter().cloned().collect();
    let aside = column![
        style::title(c, "SECTION B-B — POOL rpool"),
        figure(
            app,
            Pool {
                c: *c,
                disks: chosen,
                vdevs: st.vdevs(),
                layout: st.layout(),
                esp: st.esp
            },
            560.0,
            290.0
        ),
        style::boxed(c, figures, c.ink, 0),
        style::code(c, &lines, 11.5),
        warn,
    ]
    .spacing(10);
    let acts = actions(
        app,
        status_text(app, Sheet::Disks, chk.ok, ""),
        vec![
            style::btn(
                c,
                "← Operator",
                Kind::Plain,
                Some(Message::Go(Sheet::Operator)),
            ),
            style::btn(
                c,
                "Next sheet · Kernel →",
                Kind::Primary,
                Some(Message::Next),
            ),
        ],
    );
    sheet_view(
        app,
        "DISKS",
        "Where Sketch goes · choose the disks and how they work together · the whole pool is encrypted",
        split(c, form, aside),
        acts,
    )
}

fn fig_cell<'a>(c: &Colors, k: &str, v: String) -> El<'a> {
    container(
        column![
            style::label(k.to_string(), 11.0, LETTER, c.ink2),
            style::label(v, 19.0, FIG, c.ink)
        ]
        .spacing(1),
    )
    .padding(Padding::from([5, 10]))
    .width(Length::Fill)
    .into()
}

struct Pool {
    c: Colors,
    disks: Vec<Disk>,
    vdevs: Vec<sketch_installer::model::disks::Vdev>,
    layout: Layout,
    esp: EspSize,
}

impl canvas::Program<Message> for Pool {
    type State = ();
    fn draw(
        &self,
        _: &(),
        r: &Renderer,
        _: &Theme,
        b: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = pen::frame(r, b);
        {
            let c = &self.c;
            let mut p = Pen::new(&mut frame, c.pen, Fit::new(b.size(), 560.0, 290.0));
            p.rect(0.0, 0.0, 560.0, 290.0, c.ink, 1.5);
            let ds = [
                ("local/root", "/ · wiped at boot", true),
                ("local/nix", "/nix", false),
                ("safe/home", "/home · snapshots", false),
                ("safe/persist", "/persist · snapshots", false),
            ];
            for (i, (name, mnt, dash)) in ds.iter().enumerate() {
                let x = 16.0 + i as f32 * 133.0;
                if *dash {
                    p.dashed_rect(x, 8.0, 127.0, 40.0, c.ink, 1.4);
                } else {
                    p.rect(x, 8.0, 127.0, 40.0, c.ink, 1.4);
                }
                p.text(x + 7.0, 24.0, *name, 13.0, LETTER, c.ink, Align::Left);
                p.text(x + 7.0, 40.0, *mnt, 9.5, FIG, c.ink2, Align::Left);
            }
            p.line(16.0, 76.0, 544.0, 76.0, c.ink2, 1.0);
            p.line(16.0, 71.0, 16.0, 81.0, c.ink2, 1.0);
            p.line(544.0, 71.0, 544.0, 81.0, c.ink2, 1.0);
            // The lock.
            p.fill_rect(24.0, 67.0, 20.0, 15.0, c.paper);
            p.rect(24.0, 67.0, 20.0, 15.0, c.hi, 1.4);
            let shackle: Vec<(f32, f32)> = (0..=12)
                .map(|i| {
                    let a = std::f32::consts::PI * (1.0 + i as f32 / 12.0);
                    (34.0 + 6.0 * a.cos(), 62.0 + 6.0 * a.sin())
                })
                .collect();
            p.polyline(&shackle, c.hi, 1.4);
            p.line(28.0, 62.0, 28.0, 67.0, c.hi, 1.4);
            p.line(40.0, 62.0, 40.0, 67.0, c.hi, 1.4);
            p.text(
                52.0,
                70.0,
                "rpool · aes-256-gcm · zstd · every dataset encrypted",
                9.5,
                FIG,
                c.ink2,
                Align::Left,
            );
            let n = self.disks.len();
            if n == 0 {
                p.text(
                    280.0,
                    190.0,
                    "Pick at least one disk in Table 1.",
                    11.5,
                    LETTER,
                    c.ink2,
                    Align::Center,
                );
            } else {
                let nv = self.vdevs.len() as f32;
                let dw = ((528.0 - (nv - 1.0) * 18.0 - nv * 16.0) / n as f32).min(70.0);
                let mut x = 16.0;
                for (k, v) in self.vdevs.iter().enumerate() {
                    let w = v.members.len() as f32 * dw + 16.0;
                    let label = match (self.layout, v.mode) {
                        (Layout::Single, _) => "disk".to_string(),
                        (_, "") => "stripe".to_string(),
                        (_, m) => format!("{m}-{k}"),
                    };
                    p.rect(x, 102.0, w, 166.0, c.ink2, 1.0);
                    p.text(x + 6.0, 118.0, label, 11.5, LETTER, c.ink2, Align::Left);
                    p.line(x + w / 2.0, 76.0, x + w / 2.0, 102.0, c.ink2, 1.0);
                    for (j, &m) in v.members.iter().enumerate() {
                        let dx = x + 8.0 + j as f32 * dw;
                        let first = m == 0;
                        let edge = if first { c.hi } else { c.ink };
                        p.hatch(dx + 4.0, 126.0, dw - 8.0, 16.0, 6.0, edge, 1.0);
                        p.rect(dx + 4.0, 126.0, dw - 8.0, 16.0, edge, 1.0);
                        p.rect(dx + 4.0, 142.0, dw - 8.0, 92.0, c.ink, 1.4);
                        p.text(
                            dx + dw / 2.0,
                            192.0,
                            "ZFS",
                            11.5,
                            LETTER,
                            c.ink2,
                            Align::Center,
                        );
                        p.text(
                            dx + dw / 2.0,
                            248.0,
                            format!("disk{m}"),
                            13.0,
                            LETTER,
                            if first { c.hi } else { c.ink },
                            Align::Center,
                        );
                        let dev = self.disks.get(m).map(|d| d.dev.clone()).unwrap_or_default();
                        p.text(dx + dw / 2.0, 262.0, dev, 9.5, FIG, c.ink2, Align::Center);
                    }
                    x += w + 18.0;
                }
                p.text(
                    544.0,
                    284.0,
                    format!(
                        "▨ ESP {} on every disk · the first is /boot, the others are copies",
                        self.esp.label()
                    ),
                    11.5,
                    LETTER,
                    c.ink2,
                    Align::Right,
                );
            }
        }
        vec![frame.into_geometry()]
    }
}

// ---------------------------------------------------------------- sheet 3

fn kernel_sheet(app: &App) -> El<'_> {
    let c = &app.c;
    let m = match &app.machine {
        Loaded::Ready(m) => m.clone(),
        Loaded::Loading => {
            return sheet_view(
                app,
                "KERNEL",
                "Read from this machine",
                loading(app, "the processor"),
                Space::new().into(),
            );
        }
        Loaded::Failed(e) => {
            return sheet_view(
                app,
                "KERNEL",
                "Read from this machine",
                failed(app, e),
                Space::new().into(),
            );
        }
    };
    let fixed = kernel::fixed(&m);
    let pick = kernel::effective(&m, app.choices.kernel);
    let rec = kernel::recommended(&m);
    let mrow = |k: &str, v: El<'static>| -> El<'static> {
        row![
            container(style::label(k.to_uppercase(), 12.0, LETTER, c.ink2)).width(120),
            container(v).width(Length::Fill)
        ]
        .spacing(10)
        .padding(Padding::from([5, 10]))
        .into()
    };
    let mut table = Column::new()
        .push(mrow("Architecture", text(m.arch.name()).size(14.5).into()))
        .push(mrow("Processor", mono(m.cpu.clone(), 12.5, c.ink)))
        .push(mrow("Family", text(m.family.clone()).size(14.5).into()))
        .push(mrow(
            "Platform",
            text(m.platform_name.clone()).size(14.5).into(),
        ));
    let plan = app.hw_plan();
    if let Some(dmi) = app.hardware.get().and_then(|r| r.dmi.clone())
        && !(dmi.vendor.is_empty() && dmi.product.is_empty())
    {
        let mut model = format!("{} · {}", dmi.vendor, dmi.product);
        if !dmi.chassis.is_empty() {
            model.push_str(&format!(" · {}", dmi.chassis.join(", ")));
        }
        table = table.push(mrow("Model", text(model).size(14.5).into()));
    }
    if let Some(p) = &plan
        && !p.platforms.is_empty()
    {
        let rules = Column::with_children(p.platforms.iter().map(|r| {
            let mut col = Column::new().push(
                row![tag(&r.id, c.ink), text(r.sets.clone()).size(13.5)]
                    .spacing(6)
                    .align_y(Alignment::Center),
            );
            if let Some(module) = &r.nixos_hardware {
                col = col.push(style::label(
                    format!("nixos-hardware: {module}"),
                    11.0,
                    FIG,
                    c.ink2,
                ));
            }
            if let Some(why) = &r.reason {
                col = col.push(style::label(why.clone(), 11.0, FIG, c.ink2));
            }
            col.into()
        }))
        .spacing(4);
        table = table.push(mrow("Platform rules", rules.into()));
    }
    if m.arch == Arch::X86_64 {
        let lvl = m.level();
        table = table.push(mrow(
            "Feature level",
            mono(
                format!(
                    "x86-64-v{lvl}{}",
                    if m.zen4_class() {
                        " · Zen 4 class"
                    } else {
                        ""
                    }
                ),
                12.5,
                c.ink,
            ),
        ));
        let mut flags = Column::new().spacing(3);
        for n in 2..=4u8 {
            flags = flags.push(style::label(
                format!("X86-64-V{n}"),
                12.0,
                LETTER_BOLD,
                c.ink2,
            ));
            let r = Row::with_children(kernel::level_flags(n).iter().map(|f| {
                let has = m.has(f);
                style::label(
                    format!("{} {f}", if has { "✓" } else { "✗" }),
                    11.5,
                    FIG,
                    if has { c.ink } else { c.hi },
                )
            }))
            .spacing(10)
            .wrap();
            flags = flags.push(r);
        }
        table = table.push(mrow("CPU flags", flags.into()));
    }
    let choices: El<'_> = match fixed {
        Some(k) => style::boxed(
            c,
            column![
                style::label(
                    format!("{} · {}", k.name(), k.nix()),
                    16.0,
                    LETTER_BOLD,
                    c.hi
                ),
                text(k.note()).size(14),
                style::label(
                    "Nothing to choose on this sheet: other kernels do not support this machine.",
                    14.0,
                    LETTER,
                    c.ink2
                ),
            ]
            .spacing(4),
            c.hi,
            12,
        ),
        None => {
            Column::with_children(kernel::offers(&m).into_iter().map(|o| {
                kernel_choice(app, o.kernel, o.blocked, pick == o.kernel, rec == o.kernel)
            }))
            .spacing(6)
            .into()
        }
    };
    let kmsg = match pick {
        Kernel::Upstream | Kernel::CachyV2 | Kernel::NvidiaGb10 | Kernel::SnapdragonX => String::new(),
        Kernel::CachyZen4 => "This disk then boots only on CPUs at x86-64-v4 (AMD Zen 4 or later) or above. Choose Upstream if you will move it to another computer.".into(),
        k => format!("This disk then boots only on CPUs at x86-64-v{} or above. Choose Upstream if you will move it to another computer.", k.needs_level()),
    };
    let form = column![
        column![
            style::legend(
                c,
                "Table 2 — This machine",
                "read from /proc/cpuinfo and the firmware"
            ),
            style::boxed(c, table, c.ink, 0)
        ]
        .spacing(5),
        column![
            style::legend(
                c,
                if fixed.is_some() {
                    "Kernel · set by this hardware"
                } else {
                    "Kernel"
                },
                ""
            ),
            choices,
            style::note(c, kmsg)
        ]
        .spacing(5),
        graphics(app, plan.as_ref()),
    ]
    .spacing(12);
    let mut lines = vec!["# Sheet 3 · Kernel — read from this machine".to_string()];
    match app.input() {
        Some((d, mm, f)) => lines.extend(app.hostgen_input(&d, &mm, &f).kernel_lines()),
        None => lines.push(format!("sketch.kernel = \"{}\";", pick.nix())),
    }
    lines.push("# scheduler: scx_lavd, Gaming (fixed; switch it in the Control Panel)".into());
    let notes: [&str; 2] = if fixed.is_some() {
        [
            "The kernel follows the hardware here; there is no safe alternative.",
            "ZFS is built for this kernel, with the ARM SIMD patches.",
        ]
    } else {
        [
            "Kernels the CPU cannot run are blocked, not hidden, so you can see why.",
            "ZFS is built for the kernel you choose, so the pool always opens.",
        ]
    };
    let aside = column![
        style::title(
            c,
            if fixed.is_some() {
                "DETAIL C — WHAT THIS MACHINE RUNS"
            } else {
                "DETAIL C — CPU FEATURE LEVELS"
            }
        ),
        figure(
            app,
            Levels {
                c: *c,
                m: m.clone(),
                pick
            },
            560.0,
            300.0
        ),
        style::code(c, &lines, 12.5),
        style::callouts(c, &notes),
    ]
    .spacing(10);
    let acts = actions(
        app,
        status_text(app, Sheet::Kernel, true, ""),
        vec![
            style::btn(c, "← Disks", Kind::Plain, Some(Message::Go(Sheet::Disks))),
            style::btn(
                c,
                "Next sheet · Network →",
                Kind::Primary,
                Some(Message::Next),
            ),
        ],
    );
    let sub = if fixed.is_some() {
        "Read from this machine · this hardware needs its own kernel"
    } else {
        "Read from this machine · only kernels its CPU can run are offered"
    };
    sheet_view(app, "KERNEL", sub, split(c, form, aside), acts)
}

/// Graphics and accelerators: the GPUs and NPUs of the hardware report with
/// the rule chosen for each, and the tickbox for proprietary drivers.
fn graphics<'a>(app: &App, plan: Option<&hw::Plan>) -> El<'a> {
    let c = &app.c;
    let mut col = Column::new().spacing(5).push(style::legend(
        c,
        "Graphics and accelerators",
        "detected with nixos-facter · matched against sketch/hardware/*.toml",
    ));
    match &app.hardware {
        Loaded::Loading => return col.push(loading(app, "the hardware report")).into(),
        Loaded::Failed(e) => {
            return col
                .push(style::msg(c, &Msg::bad(format!("nixos-facter did not give a report: {e}"))))
                .push(style::note(
                    c,
                    "The install describes the hardware with a generic hardware.nix instead; graphics and accelerators get the distribution's defaults.",
                ))
                .into();
        }
        Loaded::Ready(_) => {}
    }
    let Some(plan) = plan else {
        let why = app.rules_error.as_ref().map_or_else(
            || "The hardware rules are not loaded.".to_string(),
            |e| e.to_string(),
        );
        return col.push(style::msg(c, &Msg::bad(why))).into();
    };
    let mut rows = Column::new();
    for d in &plan.devices {
        let kind = if d.kind == hw::DevKind::Gpu {
            "GPU"
        } else {
            "NPU"
        };
        let rule: El<'_> = match &d.pick {
            Some(r) => {
                let mut cc = Column::new()
                    .push(tag(&r.id, if r.free { c.ink } else { c.hi }))
                    .push(style::label(r.sets.clone(), 11.0, FIG, c.ink2));
                if r.free
                    && let Some(nf) = &d.nonfree
                {
                    cc = cc.push(style::label(
                        format!("non-free: {}", nf.id),
                        11.0,
                        FIG,
                        c.ink2,
                    ));
                }
                cc.spacing(2).into()
            }
            None => style::label("no rule: generic", 12.0, FIG, c.ink2),
        };
        rows = rows.push(style::cell(
            row![
                column![
                    row![
                        tag(kind, Colors::tint(c.ink, 0.75)),
                        style::label(d.device.name.clone(), 14.5, LETTER_BOLD, c.ink)
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    style::label(
                        format!(
                            "{} · {} · class {}",
                            d.device.id(),
                            d.device.slot,
                            d.device.class
                        ),
                        11.0,
                        FIG,
                        c.ink2
                    ),
                ]
                .spacing(2)
                .width(Length::FillPortion(5)),
                container(mono(d.device.driver.clone(), 12.0, c.ink)).width(Length::FillPortion(2)),
                container(rule).width(Length::FillPortion(4)),
            ]
            .spacing(10),
            None,
            None,
            Padding::from([5, 8]),
        ));
    }
    if plan.devices.is_empty() {
        rows = rows.push(container(style::note(c, "The report lists no GPU or NPU.")).padding(8));
    }
    if plan.hybrid {
        rows = rows.push(container(style::note(c, "Two GPUs: the integrated one drives the screen, the NVIDIA one runs on demand (PRIME offload).")).padding(8));
    }
    col = col.push(style::boxed(c, rows, c.ink, 0));
    if let Some(i) = plan.offered {
        let on = plan.nonfree_on(app.choices.nonfree);
        let what = plan.nonfree_packages().join(", ");
        let dev = plan.devices.get(i).map(|d| d.device.clone());
        let online = app
            .found
            .get()
            .is_some_and(|f| app.choices.network.online(f));
        let m = if plan.required {
            Msg::note(format!(
                "Required on this machine: its hardware works only with the {what}. It is downloaded during the install, or comes with the Sketch image for this hardware."
            ))
        } else if on && online {
            Msg::note(format!(
                "Installs the {what}, under its vendor's licence. Downloaded during the install."
            ))
        } else if on {
            Msg::bad(format!(
                "Installs the {what}, under its vendor's licence. It needs a network (sheet 4) to download, or the Sketch image with these drivers."
            ))
        } else {
            let name = dev.as_ref().map(|d| d.name.clone()).unwrap_or_default();
            let free = plan
                .devices
                .get(i)
                .and_then(|d| d.pick.as_ref())
                .map(|r| r.sets.clone())
                .unwrap_or_else(|| "its free driver".into());
            Msg::note(format!(
                "Off: only free software. The {name} uses {free}; programs that need the proprietary driver or runtime will not run."
            ))
        };
        col = col.push(style::check(
            c,
            "Proprietary drivers for this hardware",
            on,
            (!plan.required).then_some(Message::Nonfree),
        ));
        col = col.push(style::msg(c, &m));
    }
    col.push(style::label(
        format!("Rules: {}", plan_source(app)),
        11.0,
        FIG,
        c.ink2,
    ))
    .into()
}

/// The Graphics row of the parts list.
fn graphics_row(app: &App) -> (&'static str, Option<Sheet>, bool, String, String) {
    let online = app
        .found
        .get()
        .is_some_and(|f| app.choices.network.online(f));
    match (app.hw_plan(), &app.hardware) {
        (Some(p), _) => {
            let on = p.nonfree_on(app.choices.nonfree);
            let ids: Vec<String> = p
                .devices
                .iter()
                .map(|d| {
                    d.pick
                        .as_ref()
                        .map_or("generic".to_string(), |r| r.id.clone())
                })
                .collect();
            let val = if ids.is_empty() {
                "none found".to_string()
            } else {
                ids.join(" + ")
            };
            let sub = format!(
                "{}{} · from facter.json",
                if on {
                    "proprietary drivers on"
                } else {
                    "free software only"
                },
                if p.hybrid { " · PRIME offload" } else { "" }
            );
            (
                "Graphics",
                Some(Sheet::Kernel),
                !(on && !p.required && !online),
                val,
                sub,
            )
        }
        (None, Loaded::Failed(_)) => (
            "Graphics",
            Some(Sheet::Kernel),
            true,
            "distribution defaults".into(),
            "no hardware report: generic hardware.nix".into(),
        ),
        (None, _) => (
            "Graphics",
            Some(Sheet::Kernel),
            true,
            "—".into(),
            "the hardware rules are not loaded".into(),
        ),
    }
}

fn plan_source(app: &App) -> String {
    app.rules
        .as_ref()
        .map_or_else(|| "—".to_string(), |r| r.source.clone())
}

fn kernel_choice<'a>(app: &App, k: Kernel, blocked: Option<String>, on: bool, rec: bool) -> El<'a> {
    let c = &app.c;
    let ok = blocked.is_none();
    let badge: El<'a> = if !ok {
        tag("Not for this CPU", c.hi)
    } else if rec {
        tag("Recommended", c.ok)
    } else {
        Space::new().into()
    };
    let note = match &blocked {
        Some(why) => style::label(
            format!("Blocked: {why}. It would not boot here."),
            13.5,
            LETTER,
            c.hi,
        ),
        None => style::label(k.note(), 13.5, LETTER, c.ink2),
    };
    let title_color = if on {
        c.hi
    } else if ok {
        c.ink
    } else {
        Colors::tint(c.ink, 0.55)
    };
    let body = column![
        row![
            style::label(
                if on { "◉" } else { "○" },
                15.0,
                FIG,
                if on { c.hi } else { c.ink2 }
            ),
            column![
                style::label(k.name(), 17.0, LETTER_BOLD, title_color),
                style::label(k.nix(), 11.5, FIG, c.ink2)
            ]
            .width(Length::Fill),
            badge,
        ]
        .spacing(10),
        note,
    ]
    .spacing(2);
    let bg = if !ok {
        Some(Colors::tint(c.ink, 0.06))
    } else if on {
        Some(Colors::tint(c.hi, 0.07))
    } else {
        None
    };
    let edge = if on { c.hi } else { Colors::tint(c.ink, 0.35) };
    button(style::cell(body, bg, Some(edge), Padding::from([6, 12])))
        .padding(0)
        .on_press_maybe(ok.then_some(Message::Kernel(k)))
        .style(|_, _| button::Style::default())
        .into()
}

struct Levels {
    c: Colors,
    m: Machine,
    pick: Kernel,
}

impl canvas::Program<Message> for Levels {
    type State = ();
    fn draw(
        &self,
        _: &(),
        r: &Renderer,
        _: &Theme,
        b: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = pen::frame(r, b);
        {
            let c = &self.c;
            let mut p = Pen::new(&mut frame, c.pen, Fit::new(b.size(), 560.0, 300.0));
            p.rect(0.0, 0.0, 560.0, 300.0, c.ink, 1.5);
            if let Some(k) = kernel::fixed(&self.m) {
                p.rect(20.0, 40.0, 150.0, 56.0, c.hi, 1.4);
                p.text(95.0, 64.0, k.name(), 13.0, LETTER, c.hi, Align::Center);
                p.text(
                    95.0,
                    82.0,
                    self.m.arch.name(),
                    10.0,
                    FIG,
                    c.ink2,
                    Align::Center,
                );
                for (i, s) in k.chain().iter().enumerate() {
                    let y = 40.0 + i as f32 * 62.0;
                    p.rect(250.0, y, 270.0, 46.0, c.ink, 1.4);
                    p.text(385.0, y + 28.0, *s, 13.0, LETTER, c.ink, Align::Center);
                    if i > 0 {
                        p.line(385.0, y - 16.0, 385.0, y, c.ink2, 1.0);
                        p.arrowhead(385.0, y, 0.0, 1.0, c.ink2);
                    }
                }
                p.line(170.0, 68.0, 250.0, 68.0, c.hi, 1.4);
                p.arrowhead(250.0, 68.0, 1.0, 0.0, c.hi);
                p.text(
                    20.0,
                    290.0,
                    "Fixed for this platform; Sketch keeps it updated with the distribution.",
                    11.5,
                    LETTER,
                    c.ink2,
                    Align::Left,
                );
            } else if self.m.arch == Arch::X86_64 {
                let l = self.m.level();
                let steps = [
                    (1u8, "x86-64", Kernel::Upstream),
                    (2, "v2 · SSE4.2", Kernel::CachyV2),
                    (3, "v3 · AVX2", Kernel::CachyV3),
                    (4, "v4 · AVX-512", Kernel::CachyV4),
                ];
                let (base, h, w, x0) = (250.0, 46.0, 104.0, 30.0);
                let block =
                    |p: &mut Pen<'_>, x: f32, y: f32, bw: f32, bh: f32, picked: bool, can: bool| {
                        if picked {
                            p.fill_rect(x, y, bw, bh, Colors::tint(c.hi, 0.22));
                            p.rect(x, y, bw, bh, c.hi, 2.0);
                        } else if can {
                            p.fill_rect(x, y, bw, bh, Colors::tint(c.ink, 0.14));
                            p.rect(x, y, bw, bh, c.ink, 1.2);
                        } else {
                            p.hatch(x, y, bw, bh, 6.0, c.ink2, 1.0);
                            p.rect(x, y, bw, bh, c.ink2, 1.0);
                        }
                    };
                for (i, (n, label, k)) in steps.iter().enumerate() {
                    let x = x0 + i as f32 * w;
                    let top = base - *n as f32 * h;
                    let can = *n <= l;
                    block(&mut p, x, top, w, *n as f32 * h, self.pick == *k, can);
                    p.text(
                        x + w / 2.0,
                        top + 20.0,
                        *label,
                        13.0,
                        LETTER,
                        if self.pick == *k {
                            c.hi
                        } else if can {
                            c.ink
                        } else {
                            c.ink2
                        },
                        Align::Center,
                    );
                    p.text(
                        x + w / 2.0,
                        base + 16.0,
                        k.nix().trim_start_matches("cachyos-"),
                        10.0,
                        FIG,
                        if self.pick == *k { c.hi } else { c.ink2 },
                        Align::Center,
                    );
                }
                let zx = x0 + 3.0 * w;
                let ztop = base - 5.0 * h + 10.0;
                let zcan = self.m.zen4_class();
                block(
                    &mut p,
                    zx + 14.0,
                    ztop,
                    w - 28.0,
                    h - 10.0,
                    self.pick == Kernel::CachyZen4,
                    zcan,
                );
                p.text(
                    zx + w / 2.0,
                    ztop - 8.0,
                    "Zen 4 · Zen 5",
                    13.0,
                    LETTER,
                    if zcan { c.ink } else { c.ink2 },
                    Align::Center,
                );
                let cy = base - l as f32 * h;
                p.dashed(x0 - 10.0, cy, x0 + 4.0 * w + 40.0, cy, c.hi, 2.0);
                p.text(
                    x0 + 4.0 * w + 44.0,
                    cy + 4.0,
                    "THIS CPU",
                    13.0,
                    LETTER,
                    c.hi,
                    Align::Left,
                );
                p.line(x0, base, x0 + 4.0 * w, base, c.ink2, 1.0);
                p.text(
                    x0,
                    290.0,
                    "Hatched: needs features this CPU lacks, so the installer blocks it.",
                    11.5,
                    LETTER,
                    c.ink2,
                    Align::Left,
                );
            } else {
                p.text(
                    280.0,
                    150.0,
                    "Any CPU of this architecture runs the upstream kernel.",
                    13.0,
                    LETTER,
                    c.ink2,
                    Align::Center,
                );
            }
        }
        vec![frame.into_geometry()]
    }
}

// ---------------------------------------------------------------- sheet 4

fn network(app: &App) -> El<'_> {
    let c = &app.c;
    let found = match &app.found {
        Loaded::Ready(f) => f.clone(),
        Loaded::Loading => {
            return sheet_view(
                app,
                "NETWORK",
                "Optional · recommended: the install downloads what the stick lacks",
                loading(app, "the network devices"),
                Space::new().into(),
            );
        }
        Loaded::Failed(e) => {
            let acts = actions(
                app,
                style::label(
                    "Sheet 4 of 7 · no network: connect later from the top bar",
                    12.0,
                    FIG,
                    c.ink2,
                ),
                vec![
                    style::btn(c, "← Kernel", Kind::Plain, Some(Message::Go(Sheet::Kernel))),
                    style::btn(
                        c,
                        "Next sheet · Backup →",
                        Kind::Primary,
                        Some(Message::Next),
                    ),
                ],
            );
            return sheet_view(
                app,
                "NETWORK",
                "Optional · recommended: the install downloads what the stick lacks",
                failed(app, e),
                acts,
            );
        }
    };
    let n = &app.choices.network;
    let chk = n.check(&found);
    let mut ifaces = Row::new().spacing(8);
    for i in &found.ifaces {
        let st = if i.connected { c.ok } else { c.ink2 };
        let kind = if i.kind == IfaceKind::Ethernet {
            "Ethernet"
        } else {
            "Wi-Fi"
        };
        ifaces = ifaces.push(style::boxed(
            c,
            column![
                row![
                    style::label(format!("{kind} · "), 16.0, LETTER_BOLD, c.ink),
                    style::label(i.dev.clone(), 11.5, FIG, c.ink2)
                ]
                .align_y(Alignment::Center),
                style::label(i.hw.clone(), 13.5, LETTER, c.ink2),
                style::label(i.state.clone(), 13.5, LETTER, st),
            ]
            .spacing(2),
            c.ink,
            8,
        ));
    }
    if found.wifi_dev().is_none() {
        ifaces = ifaces.push(style::boxed(
            c,
            column![
                style::label("No Wi-Fi", 16.0, LETTER_BOLD, c.ink),
                style::label("No Wi-Fi card was found.", 13.5, LETTER, c.ink2),
                style::label("Use the cable, or add Wi-Fi later.", 13.5, LETTER, c.ink2),
            ]
            .spacing(2),
            c.ink,
            8,
        ));
    }
    let mut form = Column::new()
        .spacing(12)
        .push(column![style::legend(c, "Table 3 — Network devices", ""), ifaces].spacing(5));
    if found.wifi_dev().is_some() {
        form = form.push(wifi_field(app, &found, &chk));
    }
    if let Some(eth) = found.wired_dev() {
        let mut wired = column![
            style::legend(c, &format!("Wired · {}", eth.dev), ""),
            row![
                style::choice(
                    c,
                    "Automatic",
                    "DHCP",
                    n.wired.mode == IpMode::Auto,
                    true,
                    Message::IpMode(IpMode::Auto)
                ),
                style::choice(
                    c,
                    "Manual",
                    "fixed address",
                    n.wired.mode == IpMode::Manual,
                    true,
                    Message::IpMode(IpMode::Manual)
                ),
            ]
            .spacing(6),
        ]
        .spacing(5);
        if n.wired.mode == IpMode::Manual {
            wired = wired.push(sub_box(
                c,
                row![
                    style::field(
                        c,
                        "Address / prefix",
                        "",
                        style::input(
                            c,
                            &n.wired.address,
                            "192.168.1.20/24",
                            bad(&chk.address),
                            Message::IpAddress
                        ),
                        Some(&chk.address)
                    ),
                    style::field(
                        c,
                        "Gateway",
                        "",
                        style::input(
                            c,
                            &n.wired.gateway,
                            "192.168.1.1",
                            bad(&chk.gateway),
                            Message::IpGateway
                        ),
                        Some(&chk.gateway)
                    ),
                    style::field(
                        c,
                        "DNS",
                        "",
                        style::input(
                            c,
                            &n.wired.dns,
                            "1.1.1.1, 9.9.9.9",
                            bad(&chk.dns),
                            Message::IpDns
                        ),
                        Some(&chk.dns)
                    ),
                ]
                .spacing(10)
                .into(),
            ));
        }
        form = form.push(wired);
    }
    form = form.push(vpn_field(app, &found, &chk));

    let summary = app
        .input()
        .map(|(d, m, f)| hostgen::network_summary(&app.hostgen_input(&d, &m, &f)))
        .unwrap_or_default();
    let aside = column![
        style::title(c, "DETAIL D — CONNECTIONS"),
        figure(app, Conn { c: *c, app_found: found.clone(), net: n.clone(), host: app.choices.operator.host_name.clone() }, 560.0, 250.0),
        style::caption(c, "What is saved · NetworkManager profiles, root only (mode 600)"),
        style::code(c, &summary, 11.5),
        style::callouts(c, &[
            "Passwords stay on this machine, in /persist; they never go into the Nix files or a repository.",
            "More networks can be added later from the top bar; guests cannot change them.",
        ]),
    ]
    .spacing(10);
    let none = n.chosen(&found).is_none() && found.wired_dev().is_none();
    let extra = if none {
        " · no network: connect later from the top bar"
    } else {
        ""
    };
    let acts = actions(
        app,
        status_text(app, Sheet::Network, chk.ok && !none, extra),
        vec![
            style::btn(c, "← Kernel", Kind::Plain, Some(Message::Go(Sheet::Kernel))),
            style::btn(
                c,
                "Next sheet · Backup →",
                Kind::Primary,
                Some(Message::Next),
            ),
        ],
    );
    sheet_view(
        app,
        "NETWORK",
        "Optional · recommended for the install · connections saved here are used by the installed system",
        split(c, form, aside),
        acts,
    )
}

fn sub_box<'a>(c: &Colors, content: El<'a>) -> El<'a> {
    let edge = c.ink2;
    container(content)
        .padding(Padding::from([10, 12]))
        .width(Length::Fill)
        .style(move |_| container::Style {
            border: iced::Border {
                color: Colors::tint(edge, 0.7),
                width: 1.0,
                radius: 0.0.into(),
            },
            ..Default::default()
        })
        .into()
}

fn test_msg<'a>(c: &Colors, t: &Test) -> El<'a> {
    match t {
        Test::Idle => Space::new().into(),
        Test::Running => style::note(c, "Connecting…"),
        Test::Done(Ok(s)) => style::msg(c, &Msg::good(s.clone())),
        Test::Done(Err(e)) => style::msg(c, &Msg::bad(e.to_string())),
    }
}

fn wifi_field<'a>(
    app: &'a App,
    found: &Found,
    chk: &sketch_installer::model::network::NetworkCheck,
) -> El<'a> {
    let c = &app.c;
    let n = &app.choices.network;
    let mut rows = Column::new();
    for w in &found.nets {
        let on = n.wifi.as_deref() == Some(w.ssid.as_str());
        let bars: String = (1..=4)
            .map(|k| if k <= w.bars() { '▮' } else { '▯' })
            .collect();
        let sec_color = if matches!(w.security, Security::Open | Security::Unsupported) {
            c.hi
        } else {
            c.ink
        };
        let body = row![
            style::label(
                if on { "◉" } else { "○" },
                15.0,
                FIG,
                if on { c.hi } else { c.ink2 }
            ),
            container(style::label(
                w.ssid.clone(),
                15.0,
                LETTER_BOLD,
                if on { c.hi } else { c.ink }
            ))
            .width(Length::FillPortion(4)),
            container(mono(format!("{bars} {}%", w.strength), 12.0, c.ink))
                .width(Length::FillPortion(2)),
            container(mono(w.band(), 12.0, c.ink)).width(Length::FillPortion(2)),
            container(tag(w.security.label(), sec_color)).width(Length::FillPortion(2)),
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        rows = rows.push(
            button(style::cell(
                body,
                on.then(|| Colors::tint(c.hi, 0.09)),
                None,
                Padding::from([5, 8]),
            ))
            .padding(0)
            .on_press(Message::PickWifi(w.ssid.clone()))
            .style(|_, _| button::Style::default()),
        );
    }
    if found.nets.is_empty() {
        rows = rows.push(container(style::note(c, "No Wi-Fi network in range.")).padding(8));
    }
    let mut col = column![
        row![
            style::legend(c, "Wi-Fi networks in range", ""),
            button(style::label("scan again", 11.0, FIG, c.ink2))
                .padding(0)
                .on_press(Message::Rescan)
                .style(|_, _| button::Style::default())
        ]
        .spacing(10),
        style::boxed(c, rows, c.ink, 0),
    ]
    .spacing(5);
    if let Some(w) = n.chosen(found) {
        match w.security {
            Security::Wpa2 | Security::Wpa3 => {
                col = col.push(sub_box(
                    c,
                    row![
                        style::field(
                            c,
                            &format!("Password for {}", w.ssid),
                            "",
                            style::input(c, n.psk.expose(), "", bad(&chk.psk), Message::Psk)
                                .secure(!n.show_psk),
                            Some(&chk.psk)
                        ),
                        column![
                            style::legend(c, "Check", ""),
                            row![
                                style::btn(
                                    c,
                                    "Test connection",
                                    Kind::Plain,
                                    (!matches!(app.wifi_test, Test::Running))
                                        .then_some(Message::TestWifi)
                                ),
                                style::check(c, "Show", n.show_psk, Some(Message::ShowPsk)),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center),
                            test_msg(c, &app.wifi_test),
                        ]
                        .spacing(5)
                        .width(Length::Fill),
                    ]
                    .spacing(14)
                    .into(),
                ));
            }
            Security::Eap => {
                let e = &n.eap;
                let methods = vec![EapMethod::Peap, EapMethod::Ttls];
                let inner: Vec<Inner> = e.method.inner().to_vec();
                col = col.push(sub_box(
                    c,
                    column![
                        pair(
                            style::field(
                                c,
                                "Method",
                                "",
                                style::select(
                                    c,
                                    methods.into_iter().map(Choice).collect(),
                                    Some(Choice(e.method)),
                                    |x: Choice<EapMethod>| Message::EapMethod(x.0)
                                ),
                                None
                            ),
                            style::field(
                                c,
                                "Inner authentication",
                                "",
                                style::select(
                                    c,
                                    inner.into_iter().map(Choice).collect(),
                                    Some(Choice(e.inner)),
                                    |x: Choice<Inner>| Message::EapInner(x.0)
                                ),
                                None
                            ),
                        ),
                        pair(
                            style::field(
                                c,
                                "Identity",
                                "",
                                style::input(
                                    c,
                                    &e.identity,
                                    "name@university.edu",
                                    false,
                                    Message::EapIdentity
                                ),
                                None
                            ),
                            style::field(
                                c,
                                "Password",
                                "",
                                style::input(
                                    c,
                                    e.password.expose(),
                                    "",
                                    false,
                                    Message::EapPassword
                                )
                                .secure(true),
                                None
                            ),
                        ),
                        pair(
                            style::field(
                                c,
                                "Server domain",
                                "checks the certificate",
                                style::input(
                                    c,
                                    &e.domain,
                                    "radius.university.edu",
                                    false,
                                    Message::EapDomain
                                ),
                                None
                            ),
                            style::field(
                                c,
                                "Anonymous identity",
                                "optional",
                                style::input(
                                    c,
                                    &e.anonymous,
                                    "anonymous@university.edu",
                                    false,
                                    Message::EapAnonymous
                                ),
                                None
                            ),
                        ),
                        style::msg(c, &chk.eap),
                    ]
                    .spacing(10)
                    .into(),
                ));
            }
            Security::Unsupported => col = col.push(style::msg(c, &chk.psk)),
            Security::Open => {}
        }
    }
    col = col.push(style::check(
        c,
        "Join a hidden network",
        n.hidden.on,
        Some(Message::Hidden),
    ));
    if n.hidden.on {
        let secs = vec![
            HiddenSecurity::Wpa3,
            HiddenSecurity::Wpa2,
            HiddenSecurity::None,
        ];
        col = col.push(sub_box(
            c,
            column![
                pair(
                    style::field(
                        c,
                        "Network name (SSID)",
                        "",
                        style::input(c, &n.hidden.ssid, "", false, Message::HiddenSsid),
                        None
                    ),
                    style::field(
                        c,
                        "Security",
                        "",
                        style::select(
                            c,
                            secs.into_iter().map(Choice).collect(),
                            Some(Choice(n.hidden.security)),
                            |x: Choice<HiddenSecurity>| Message::HiddenSecurity(x.0)
                        ),
                        None
                    ),
                ),
                style::field(
                    c,
                    "Password",
                    "",
                    style::input(
                        c,
                        n.hidden.psk.expose(),
                        "",
                        bad(&chk.hidden_psk),
                        Message::HiddenPsk
                    )
                    .secure(true),
                    Some(&chk.hidden_psk)
                ),
            ]
            .spacing(10)
            .into(),
        ));
    }
    col.into()
}

/// A choice in a pick list, named for the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Choice<T>(T);

impl fmt::Display for Choice<EapMethod> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.nm().to_uppercase())
    }
}
impl fmt::Display for Choice<Inner> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0.label())
    }
}
impl fmt::Display for Choice<HiddenSecurity> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.0 {
            HiddenSecurity::Wpa3 => "WPA3",
            HiddenSecurity::Wpa2 => "WPA2",
            HiddenSecurity::None => "None",
        })
    }
}

fn vpn_field<'a>(
    app: &'a App,
    found: &Found,
    chk: &sketch_installer::model::network::NetworkCheck,
) -> El<'a> {
    let c = &app.c;
    let v = &app.choices.network.vpn;
    let mut col = column![
        style::legend(
            c,
            "VPN · WireGuard",
            "optional · any provider's config, or your own server's"
        ),
        row![
            style::choice(
                c,
                "No VPN",
                "skip",
                v.source == WgSource::None,
                true,
                Message::WgSource(WgSource::None)
            ),
            style::choice(
                c,
                "Paste",
                "a .conf text",
                v.source == WgSource::Paste,
                true,
                Message::WgSource(WgSource::Paste)
            ),
            style::choice(
                c,
                "USB stick",
                "pick a .conf file",
                v.source == WgSource::Usb,
                true,
                Message::WgSource(WgSource::Usb)
            ),
        ]
        .spacing(6),
    ]
    .spacing(5);
    if !v.on() {
        return col.into();
    }
    let mut inner = Column::new().spacing(10);
    if v.source == WgSource::Usb {
        if app.wg_files.is_empty() {
            inner = inner.push(style::note(
                c,
                "No .conf file was found on a mounted stick.",
            ));
        }
        let files = Row::with_children(app.wg_files.iter().map(|(p, _)| {
            let on = v.file.as_deref() == Some(p.as_str());
            style::choice(
                c,
                p.rsplit('/').next().unwrap_or(p),
                p,
                on,
                true,
                Message::WgFile(p.clone()),
            )
        }))
        .spacing(6)
        .wrap();
        inner = inner.push(files);
    }
    let ink = c.ink;
    let paper = c.paper;
    inner = inner.push(
        text_editor(&app.wg_editor)
            .placeholder("[Interface]\nPrivateKey = …\nAddress = 10.66.0.2/32\n\n[Peer]\nPublicKey = …\nEndpoint = vpn.example.net:51820\nAllowedIPs = 0.0.0.0/0, ::/0")
            .on_action(Message::WgEdit)
            .font(FIG)
            .size(13)
            .height(150)
            .style(move |_, _| text_editor::Style {
                background: paper.into(),
                border: iced::Border { color: ink, width: style::LINE, radius: 0.0.into() },
                placeholder: Colors::tint(ink, 0.4),
                value: ink,
                selection: Colors::tint(ink, 0.2),
            }),
    );
    inner = inner.push(style::msg(c, &chk.wg));
    if let Some(Ok(cfg)) = app.choices.network.wireguard()
        && let Some(peer) = cfg.peers.first()
    {
        let row_kv = |k: &str, val: String| -> El<'static> {
            row![
                container(style::label(k.to_uppercase(), 11.5, LETTER, c.ink2)).width(110),
                mono(val, 12.0, c.ink)
            ]
            .spacing(8)
            .into()
        };
        inner = inner.push(
            column![
                row_kv("Address", cfg.addresses.join(", ")),
                row_kv(
                    "DNS",
                    if cfg.dns.is_empty() {
                        "the network's own".into()
                    } else {
                        cfg.dns.join(", ")
                    }
                ),
                row_kv("Endpoint", peer.endpoint.clone()),
                row_kv(
                    "Carries",
                    if cfg.full_tunnel() {
                        "all traffic".into()
                    } else {
                        format!("only {}", peer.allowed_ips.join(", "))
                    }
                ),
                row_kv(
                    "Peer key",
                    format!("{}…", peer.public_key.chars().take(10).collect::<String>())
                ),
            ]
            .spacing(3),
        );
    }
    let can_test = !matches!(app.wg_test, Test::Running) && app.choices.network.online(found);
    inner = inner.push(
        row![
            style::btn(
                c,
                "Test tunnel",
                Kind::Plain,
                can_test.then_some(Message::TestWg)
            ),
            style::check(
                c,
                "Connect automatically at startup",
                v.autoconnect,
                Some(Message::WgAuto)
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    );
    inner = inner.push(test_msg(c, &app.wg_test));
    inner = inner.push(style::legend(c, "When the tunnel is down", "choose one"));
    inner = inner.push(
        row![
            style::choice(
                c,
                "Block internet traffic",
                "kill switch on",
                v.kill == Some(KillSwitch::Block),
                true,
                Message::Kill(KillSwitch::Block)
            ),
            style::choice(
                c,
                "Keep traffic flowing",
                "kill switch off",
                v.kill == Some(KillSwitch::Allow),
                true,
                Message::Kill(KillSwitch::Allow)
            ),
        ]
        .spacing(8),
    );
    inner = inner.push(style::msg(c, &chk.kill));
    col = col.push(sub_box(c, inner.into()));
    col.into()
}

struct Conn {
    c: Colors,
    app_found: Found,
    net: sketch_installer::model::network::Network,
    host: String,
}

impl canvas::Program<Message> for Conn {
    type State = ();
    fn draw(
        &self,
        _: &(),
        r: &Renderer,
        _: &Theme,
        b: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = pen::frame(r, b);
        {
            let c = &self.c;
            let mut p = Pen::new(&mut frame, c.pen, Fit::new(b.size(), 560.0, 250.0));
            p.rect(0.0, 0.0, 560.0, 250.0, c.ink, 1.5);
            let host = if self.host.is_empty() {
                "machine".to_string()
            } else {
                self.host.clone()
            };
            p.rect(20.0, 70.0, 130.0, 96.0, c.ink, 1.4);
            p.text(85.0, 112.0, host, 13.0, LETTER, c.ink, Align::Center);
            p.text(
                85.0,
                130.0,
                "NetworkManager",
                10.0,
                FIG,
                c.ink2,
                Align::Center,
            );
            // The internet: a cloud.
            let mut cloud = super::plot::cubic(
                (444.0, 142.0),
                (430.0, 138.0),
                (430.0, 112.0),
                (444.0, 108.0),
            );
            cloud.extend(super::plot::cubic(
                (444.0, 108.0),
                (450.0, 88.0),
                (478.0, 86.0),
                (484.0, 94.0),
            ));
            cloud.extend(super::plot::cubic(
                (484.0, 94.0),
                (500.0, 80.0),
                (530.0, 90.0),
                (532.0, 104.0),
            ));
            cloud.extend(super::plot::cubic(
                (532.0, 104.0),
                (548.0, 110.0),
                (546.0, 142.0),
                (532.0, 142.0),
            ));
            cloud.push((444.0, 142.0));
            p.polyline(&cloud, c.ink, 1.4);
            p.text(
                486.0,
                132.0,
                "INTERNET",
                11.5,
                LETTER,
                c.ink2,
                Align::Center,
            );
            if let Some(eth) = self.app_found.wired_dev() {
                let cable = if self.net.wired.mode == IpMode::Manual {
                    format!("{} → {}", self.net.wired.address, self.net.wired.gateway)
                } else {
                    "DHCP".into()
                };
                p.line(150.0, 146.0, 300.0, 146.0, c.ink, 1.4);
                p.rect(300.0, 132.0, 70.0, 30.0, c.ink, 1.4);
                p.text(335.0, 151.0, "ROUTER", 11.5, LETTER, c.ink2, Align::Center);
                p.line(370.0, 146.0, 436.0, 146.0, c.ink, 1.4);
                p.text(156.0, 140.0, eth.dev.clone(), 10.0, FIG, c.ink, Align::Left);
                p.text(156.0, 182.0, cable, 10.0, FIG, c.ink2, Align::Left);
            }
            let w = self.net.chosen(&self.app_found);
            if let Some(w) = w {
                let live = self.net.wifi_tested || w.security == Security::Open;
                let link =
                    super::plot::cubic((150.0, 92.0), (220.0, 60.0), (270.0, 60.0), (318.0, 78.0));
                if live {
                    p.polyline(&link, c.hi, 2.0);
                } else {
                    super::plot::stroke_pts(&mut p, &link, c.ink, 1.4, true);
                }
                p.polyline(
                    &[(318.0, 64.0), (336.0, 88.0), (354.0, 64.0), (318.0, 64.0)],
                    c.ink,
                    1.4,
                );
                p.line(336.0, 88.0, 336.0, 100.0, c.ink2, 1.0);
                for r in [10.0f32, 18.0, 26.0] {
                    let arc: Vec<(f32, f32)> = (0..=10)
                        .map(|i| {
                            let a = std::f32::consts::PI * (1.0 + i as f32 / 10.0);
                            (336.0 + r * a.cos(), 58.0 - r * 0.3 + r * 0.6 * a.sin())
                        })
                        .collect();
                    p.polyline(&arc, c.ink2, 1.0);
                }
                p.text(
                    336.0,
                    16.0,
                    w.ssid.clone(),
                    13.0,
                    LETTER,
                    c.hi,
                    Align::Center,
                );
                p.text(
                    336.0,
                    116.0,
                    format!("{} · {}", w.band(), w.security.label()),
                    10.0,
                    FIG,
                    c.ink2,
                    Align::Center,
                );
                p.polyline(
                    &super::plot::cubic(
                        (354.0, 76.0),
                        (400.0, 76.0),
                        (420.0, 90.0),
                        (444.0, 100.0),
                    ),
                    c.ink,
                    1.4,
                );
                if let Some(dev) = self.app_found.wifi_dev() {
                    p.text(156.0, 70.0, dev.dev.clone(), 10.0, FIG, c.ink, Align::Left);
                }
                let (note, col) = if self.net.wifi_tested {
                    ("Wi-Fi tested from this installer.", c.ink2)
                } else if w.security == Security::Open {
                    ("Open network: anyone nearby can read the traffic.", c.hi)
                } else {
                    ("Dashed: saved, not tested yet.", c.ink2)
                };
                p.text(20.0, 236.0, note, 11.5, LETTER, col, Align::Left);
            } else if self.app_found.wifi_dev().is_some() {
                p.text(
                    20.0,
                    236.0,
                    "No Wi-Fi network chosen.",
                    11.5,
                    LETTER,
                    c.ink2,
                    Align::Left,
                );
            } else {
                p.text(
                    20.0,
                    236.0,
                    "No Wi-Fi card in this machine.",
                    11.5,
                    LETTER,
                    c.ink2,
                    Align::Left,
                );
            }
            if let Some(Ok(cfg)) = self.net.wireguard()
                && let Some(peer) = cfg.peers.first()
            {
                let host = peer
                    .endpoint
                    .rsplit_once(':')
                    .map_or(peer.endpoint.as_str(), |(h, _)| h)
                    .to_string();
                let t = self.net.vpn.tested;
                p.rect(400.0, 186.0, 140.0, 32.0, if t { c.hi } else { c.ink }, 1.4);
                p.text(470.0, 206.0, host, 10.0, FIG, c.ink, Align::Center);
                for dy in [0.0, 6.0] {
                    let pipe = super::plot::cubic(
                        (150.0, 158.0 + dy),
                        (260.0, 200.0 + dy),
                        (330.0, 205.0 + dy),
                        (400.0, 202.0 + dy),
                    );
                    if t {
                        p.polyline(&pipe, c.hi, 2.0);
                    } else {
                        super::plot::stroke_pts(&mut p, &pipe, c.ink, 1.4, true);
                    }
                }
                p.text(
                    250.0,
                    214.0,
                    "WireGuard",
                    13.0,
                    LETTER,
                    if t { c.hi } else { c.ink2 },
                    Align::Left,
                );
                p.line(470.0, 186.0, 470.0, 150.0, c.ink2, 1.0);
            }
        }
        vec![frame.into_geometry()]
    }
}

// ---------------------------------------------------------------- sheet 5

fn counter<'a>(c: &Colors, label: &str, value: u32, unit: &str, which: Counter) -> El<'a> {
    let small = |s: &str, d: i32| -> El<'a> {
        let ink2 = c.ink2;
        button(
            container(style::label(s.to_string(), 14.0, FIG, c.ink))
                .center_x(24)
                .center_y(24),
        )
        .padding(0)
        .on_press(Message::Count(which, d))
        .style(move |_, _| button::Style {
            border: iced::Border {
                color: ink2,
                width: 1.0,
                radius: 0.0.into(),
            },
            ..Default::default()
        })
        .into()
    };
    style::boxed(
        c,
        column![
            style::label(label.to_uppercase(), 11.5, LETTER, c.ink2),
            row![
                small("−", -1),
                container(mono(value.to_string(), 18.0, c.ink))
                    .width(56)
                    .center_x(56),
                small("+", 1)
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            style::label(unit.to_string(), 11.5, FIG, c.ink2),
        ]
        .spacing(4),
        c.ink,
        8,
    )
}

fn backup_sheet(app: &App) -> El<'_> {
    let c = &app.c;
    let b = &app.choices.backup;
    let online = app
        .found
        .get()
        .is_some_and(|f| app.choices.network.online(f));
    let chk = b.check(online);
    let host = if app.choices.operator.host_name.is_empty() {
        "machine".to_string()
    } else {
        app.choices.operator.host_name.clone()
    };
    let local_msg = format!(
        "Kept: the last hour in full, then {} hourly, {} daily and {} weekly copies, back about {}. More copies use more disk as files change; copies you take by hand are never removed.",
        b.local.hourly,
        b.local.daily,
        b.local.weekly,
        backup::human_span(backup::local_span_hours(&b.local))
    );
    let targets = Row::with_children(Target::ALL.iter().map(|t| {
        let off = t.needs_network() && !online;
        style::choice(
            c,
            t.name(),
            if off { "needs network" } else { t.sub() },
            b.target == *t,
            !off,
            Message::Target(*t),
        )
    }))
    .spacing(6)
    .wrap();
    let mut form = column![
        column![
            style::legend(
                c,
                "Local copies · ZFS snapshots of /home and /persist, every 15 minutes",
                ""
            ),
            row![
                counter(
                    c,
                    "hourly",
                    b.local.hourly,
                    "one per hour",
                    Counter::LocalHourly
                ),
                counter(
                    c,
                    "daily",
                    b.local.daily,
                    "one per day",
                    Counter::LocalDaily
                ),
                counter(
                    c,
                    "weekly",
                    b.local.weekly,
                    "one per week",
                    Counter::LocalWeekly
                ),
            ]
            .spacing(10),
            style::note(c, local_msg),
        ]
        .spacing(5),
        column![
            style::legend(c, "Remote backup", ""),
            targets,
            style::msg(c, &chk.target)
        ]
        .spacing(5),
    ]
    .spacing(12);
    if b.target != Target::Skip {
        form = form.push(sub_box(c, target_fields(app, &host)));
        form = form.push(
            column![
                style::legend(c, "The remote keeps", ""),
                row![
                    counter(
                        c,
                        "daily",
                        b.remote.daily,
                        "one per day",
                        Counter::RemoteDaily
                    ),
                    counter(
                        c,
                        "weekly",
                        b.remote.weekly,
                        "one per week",
                        Counter::RemoteWeekly
                    ),
                    counter(
                        c,
                        "monthly",
                        b.remote.monthly,
                        "one per month",
                        Counter::RemoteMonthly
                    ),
                ]
                .spacing(10),
            ]
            .spacing(5),
        );
        let hi = c.hi;
        let key = container(style::label(
            b.recovery_key.expose().to_string(),
            18.0,
            FIG,
            c.hi,
        ))
        .padding(Padding::from([8, 12]))
        .style(move |_| container::Style {
            border: iced::Border {
                color: hi,
                width: 2.0,
                radius: 0.0.into(),
            },
            ..Default::default()
        });
        form = form.push(
            column![
                style::legend(c, "Recovery key · encrypts the remote backup", ""),
                key,
                style::check(
                    c,
                    "I have written this key down or photographed it",
                    b.key_saved,
                    Some(Message::KeySaved)
                ),
                style::msg(c, &chk.key),
            ]
            .spacing(5),
        );
    }
    let mut lines = vec!["# Sheet 5 · Backup".to_string()];
    if let Some((d, m, f)) = app.input() {
        lines.extend(app.hostgen_input(&d, &m, &f).backup_lines());
    }
    let second = if b.target == Target::Skip {
        "Skipped: the Control Panel · Backup sheet adds a remote any time."
    } else {
        "The first remote backup runs a day after the first boot, then daily."
    };
    let aside = column![
        style::title(c, "DETAIL F — HOW FAR BACK"),
        figure(
            app,
            Retention {
                c: *c,
                local: b.local,
                remote: (b.target != Target::Skip).then_some(b.remote)
            },
            560.0,
            200.0
        ),
        style::code(c, &lines, 11.5),
        style::callouts(
            c,
            &[
                "Local copies are on the same disks: they undo mistakes, not a lost machine.",
                second
            ]
        ),
    ]
    .spacing(10);
    let extra = if b.target == Target::Skip && chk.ok {
        " · remote skipped"
    } else {
        ""
    };
    let acts = actions(
        app,
        status_text(
            app,
            Sheet::Backup,
            chk.ok && b.target != Target::Skip,
            extra,
        ),
        vec![
            style::btn(
                c,
                "← Network",
                Kind::Plain,
                Some(Message::Go(Sheet::Network)),
            ),
            style::btn(
                c,
                "Next sheet · Review →",
                Kind::Primary,
                Some(Message::Next),
            ),
        ],
    );
    sheet_view(
        app,
        "BACKUP",
        "Local copies protect against mistakes · a remote backup protects against losing the machine",
        split(c, form, aside),
        acts,
    )
}

fn target_fields<'a>(app: &'a App, host: &str) -> El<'a> {
    let c = &app.c;
    let b = &app.choices.backup;
    let f = &b.fields;
    let fi = |label: &'a str,
              hint: &'a str,
              v: &str,
              ph: &'a str,
              id: FieldId,
              secure: bool|
     -> El<'a> {
        style::field(
            c,
            label,
            hint,
            style::input(c, v, ph, false, move |s| Message::Field(id, s)).secure(secure),
            None,
        )
    };
    match b.target {
        Target::Skip => Space::new().into(),
        Target::Disk => {
            let picked = &app.choices.storage.picked;
            let usb: Vec<Disk> = app
                .disks
                .get()
                .map(|d| {
                    d.iter()
                        .filter(|x| {
                            !x.installer
                                && x.in_use.is_empty()
                                && x.by_id.as_ref().is_some_and(|id| !picked.contains(id))
                        })
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            let mut col =
                Column::new()
                    .spacing(8)
                    .push(style::legend(c, "Disk", "not one of the pool"));
            if usb.is_empty() {
                col = col.push(style::note(
                    c,
                    "Connect the backup disk, then read the disks again on sheet 2.",
                ));
            }
            col = col.push(
                Row::with_children(usb.iter().map(|d| {
                    let id = d.by_id.clone().unwrap_or_default();
                    style::choice(
                        c,
                        &format!("{} · {}", d.model, size_text(d.size)),
                        &d.dev,
                        f.disk.as_deref() == Some(id.as_str()),
                        true,
                        Message::BackupDisk(id),
                    )
                }))
                .spacing(6)
                .wrap(),
            );
            col = col.push(style::note(
                c,
                "Nothing on it is erased now: the Control Panel prepares it after the first boot.",
            ));
            col.into()
        }
        Target::Sftp => column![
            pair(
                fi("Host", "", &f.host, "nas.local", FieldId::Host, false),
                fi("User", "", &f.user, "backup", FieldId::User, false)
            ),
            fi("Folder", "", &f.path, "/srv/backup", FieldId::Path, false),
        ]
        .spacing(10)
        .into(),
        Target::S3 => column![
            pair(
                fi(
                    "Endpoint",
                    "",
                    &f.endpoint,
                    "https://s3.example.com",
                    FieldId::Endpoint,
                    false
                ),
                fi(
                    "Bucket",
                    "",
                    &f.bucket,
                    "sketch-backups",
                    FieldId::Bucket,
                    false
                )
            ),
            pair(
                fi("Access key", "", &f.key_id, "", FieldId::KeyId, false),
                fi(
                    "Secret key",
                    "",
                    f.secret.expose(),
                    "",
                    FieldId::Secret,
                    true
                )
            ),
        ]
        .spacing(10)
        .into(),
        Target::Proton => {
            let mut col = column![
                pair(
                    fi(
                        "Proton user name",
                        "",
                        &f.proton_user,
                        "you@proton.me",
                        FieldId::ProtonUser,
                        false
                    ),
                    fi(
                        "Password",
                        "",
                        f.proton_pass.expose(),
                        "",
                        FieldId::ProtonPass,
                        true
                    )
                ),
                pair(
                    fi(
                        "2FA code",
                        "if you use one",
                        &f.proton_2fa,
                        "123456",
                        FieldId::Proton2fa,
                        false
                    ),
                    column![
                        style::legend(c, "Folder", ""),
                        style::note(c, format!("Backups go into Sketch/{host} on your Drive."))
                    ]
                    .spacing(5)
                    .into()
                ),
            ]
            .spacing(10);
            col = col.push(sign_in_row(
                app,
                "Sign in to Proton Drive",
                !f.proton_user.trim().is_empty() && !f.proton_pass.is_empty(),
            ));
            col.into()
        }
        t => {
            let web = t.web().unwrap_or_default();
            match &b.signed_in {
                Some(s) => column![
                    style::msg(
                        c,
                        &Msg::good(format!(
                            "Signed in as {} · Sketch may use only its own folder, Sketch/{host}.",
                            s.account
                        ))
                    ),
                    style::btn(
                        c,
                        "Sign in as someone else",
                        Kind::Plain,
                        Some(Message::SignOut)
                    ),
                ]
                .spacing(8)
                .into(),
                None => {
                    let page = column![
                        style::label(format!("https://{web}/ · {}'s own sign-in page", t.name()), 11.5, FIG, c.ink2),
                        text(format!("The installer opens {}'s own sign-in page in a window that can reach only {web} and the local callback. No other pages open.", t.name())).size(14).color(c.ink2),
                        sign_in_row(app, &format!("Sign in to {}", t.name()), true),
                    ]
                    .spacing(8)
                    .align_x(Alignment::Center);
                    style::boxed(c, page, c.ink, 14)
                }
            }
        }
    }
}

fn sign_in_row<'a>(app: &App, label: &str, ready: bool) -> El<'a> {
    let c = &app.c;
    let mut col = Column::new().spacing(6);
    if app.choices.backup.signed_in.is_some() {
        col = col.push(style::msg(c, &Msg::good("Signed in.")));
    } else if app.signing_in {
        col = col.push(style::note(c, "Waiting for the sign-in page…"));
    } else {
        col = col.push(style::btn(
            c,
            label,
            Kind::Primary,
            ready.then_some(Message::SignIn),
        ));
    }
    if let Some(e) = &app.sign_in_error {
        col = col.push(style::msg(c, &Msg::bad(e.to_string())));
    }
    col.into()
}

struct Retention {
    c: Colors,
    local: backup::LocalKeep,
    remote: Option<backup::RemoteKeep>,
}

impl canvas::Program<Message> for Retention {
    type State = ();
    fn draw(
        &self,
        _: &(),
        r: &Renderer,
        _: &Theme,
        b: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = pen::frame(r, b);
        {
            let c = &self.c;
            let mut p = Pen::new(&mut frame, c.pen, Fit::new(b.size(), 560.0, 200.0));
            p.rect(0.0, 0.0, 560.0, 200.0, c.ink, 1.5);
            let x = |h: f32| 530.0 - ((1.0 + h).log10() / (1.0 + 24.0 * 400.0f32).log10()) * 500.0;
            p.line(30.0, 70.0, 530.0, 70.0, c.ink, 1.3);
            p.line(30.0, 150.0, 530.0, 150.0, c.ink, 1.3);
            for (h, l) in [
                (0.0, "now"),
                (1.0, "1 h"),
                (24.0, "1 day"),
                (168.0, "1 week"),
                (720.0, "1 month"),
                (8760.0, "1 year"),
            ] {
                p.line(x(h), 40.0, x(h), 170.0, c.ink2, 1.0);
                p.text(x(h), 190.0, l, 11.0, LETTER, c.ink2, Align::Center);
            }
            p.text(30.0, 30.0, "LOCAL", 12.5, LETTER, c.ink, Align::Left);
            p.text(30.0, 112.0, "REMOTE", 12.5, LETTER, c.ink, Align::Left);
            let mut ticks: Vec<f32> = (0..4).map(|m| m as f32 / 4.0).collect();
            ticks.extend((1..=self.local.hourly).map(|i| i as f32));
            ticks.extend((1..=self.local.daily).map(|i| i as f32 * 24.0));
            ticks.extend((1..=self.local.weekly).map(|i| i as f32 * 168.0));
            for h in ticks {
                p.line(x(h), 58.0, x(h), 70.0, c.ink, 1.4);
            }
            p.text(
                530.0,
                30.0,
                format!(
                    "back {}",
                    backup::human_span(backup::local_span_hours(&self.local))
                ),
                10.0,
                FIG,
                c.ink,
                Align::Right,
            );
            match &self.remote {
                Some(rk) => {
                    let mut rt: Vec<f32> = (0..rk.daily).map(|i| i as f32 * 24.0).collect();
                    rt.extend((1..=rk.weekly).map(|i| i as f32 * 168.0));
                    rt.extend((1..=rk.monthly).map(|i| i as f32 * 730.0));
                    for h in rt {
                        p.line(x(h), 138.0, x(h), 150.0, c.hi, 1.6);
                    }
                    p.text(
                        530.0,
                        112.0,
                        format!(
                            "back {} · daily",
                            backup::human_span(backup::remote_span_hours(rk))
                        ),
                        10.0,
                        FIG,
                        c.hi,
                        Align::Right,
                    );
                }
                None => p.text(
                    530.0,
                    112.0,
                    "none: skipped",
                    10.0,
                    FIG,
                    c.ink2,
                    Align::Right,
                ),
            }
        }
        vec![frame.into_geometry()]
    }
}

// ---------------------------------------------------------------- sheet 6

fn review(app: &App) -> El<'_> {
    let c = &app.c;
    let Some((disks, machine, found)) = app.input() else {
        return sheet_view(
            app,
            "REVIEW",
            "Check every choice",
            loading(app, "the machine"),
            Space::new().into(),
        );
    };
    let input = app.hostgen_input(&disks, &machine, &found);
    let ch = &app.choices;
    let op = ch.operator.check();
    let st = ch.storage.check(&disks, &app.tpm);
    let net = ch.network.check(&found);
    let bk = ch.backup.check(ch.network.online(&found));
    let chosen = ch.storage.chosen(&disks);
    let fig = ch.storage.figures(&disks);
    let kb = ch.operator.keyboard();
    let kernel = input.kernel();
    let w = ch.network.chosen(&found);
    let vpn = &ch.network.vpn;
    let rows: Vec<(&str, Option<Sheet>, bool, String, String)> = vec![
        (
            "Operator",
            Some(Sheet::Operator),
            op.ok,
            format!(
                "{} · {}",
                ch.operator.full_name.trim(),
                ch.operator.user_name
            ),
            format!(
                "administrator · root {}",
                if ch.operator.root == Root::Same {
                    "has the same password"
                } else {
                    "locked, use sudo"
                }
            ),
        ),
        (
            "Region",
            Some(Sheet::Operator),
            true,
            format!("{} keyboard", kb.name),
            format!(
                "{} · {}",
                ch.operator
                    .zone()
                    .unwrap_or("time zone follows the location"),
                ch.operator.locale().code
            ),
        ),
        (
            "Machine",
            Some(Sheet::Operator),
            op.ok,
            ch.operator.host_name.clone(),
            format!(
                "host id {} · reachable as {}.local",
                app.host_id, ch.operator.host_name
            ),
        ),
        (
            "Disks",
            Some(Sheet::Disks),
            st.ok,
            if chosen.is_empty() {
                "no disk chosen".into()
            } else {
                format!(
                    "{} of {}",
                    ch.storage.layout().name(),
                    chosen
                        .iter()
                        .map(|d| d.dev.as_str())
                        .collect::<Vec<_>>()
                        .join(" + ")
                )
            },
            fig.usable
                .map(|u| format!("≈ {} usable · survives {}", size_text(u), fig.survives))
                .unwrap_or_default(),
        ),
        (
            "Boot",
            Some(Sheet::Disks),
            st.ok,
            format!("{} ESP on each disk", ch.storage.esp.label()),
            chosen
                .first()
                .map(|d| {
                    format!(
                        "/boot on {}{}",
                        d.dev,
                        match chosen.len() {
                            1 => String::new(),
                            2 => " · copied to the other disk".into(),
                            n => format!(" · copied to the other {} disks", n - 1),
                        }
                    )
                })
                .unwrap_or_default(),
        ),
        (
            "Encryption",
            Some(Sheet::Disks),
            !st.passphrase.is_bad() && st.passphrase2.tone == Tone::Good,
            if st.passphrase2.tone == Tone::Good {
                "aes-256-gcm · passphrase set".into()
            } else {
                "passphrase missing".into()
            },
            if app.tpm.found.is_some() {
                format!(
                    "USB key unlock {}",
                    if ch.storage.usb_unlock {
                        "on · make the key in the Control Panel"
                    } else {
                        "off"
                    }
                )
            } else {
                "USB key unlock unavailable: no TPM".into()
            },
        ),
        (
            "Kernel",
            Some(Sheet::Kernel),
            true,
            kernel.name().to_string(),
            format!("{} · scheduler scx_lavd", kernel.nix()),
        ),
        graphics_row(app),
        (
            "Network",
            Some(Sheet::Network),
            net.ok,
            match w {
                Some(w) => format!("Wi-Fi {} ({})", w.ssid, w.security.label()),
                None if found.wifi_dev().is_some() => "no Wi-Fi".into(),
                None => "no Wi-Fi card".into(),
            },
            found
                .wired_dev()
                .map(|e| {
                    format!(
                        "wired {}: {}",
                        e.dev,
                        if ch.network.wired.mode == IpMode::Manual {
                            ch.network.wired.address.clone()
                        } else {
                            "DHCP".into()
                        }
                    )
                })
                .unwrap_or_default(),
        ),
        (
            "VPN",
            Some(Sheet::Network),
            !vpn.on() || (net.ok),
            match ch.network.wireguard() {
                None => "none".into(),
                Some(Ok(cfg)) => format!(
                    "WireGuard to {}",
                    cfg.peers
                        .first()
                        .map(|p| p.endpoint.clone())
                        .unwrap_or_default()
                ),
                Some(Err(_)) => "config not valid".into(),
            },
            if vpn.on() {
                format!(
                    "kill switch {}{}",
                    match vpn.kill {
                        Some(KillSwitch::Block) => "on",
                        Some(KillSwitch::Allow) => "off",
                        None => "not chosen",
                    },
                    if vpn.tested { " · tested" } else { "" }
                )
            } else {
                String::new()
            },
        ),
        (
            "Backup",
            Some(Sheet::Backup),
            bk.ok,
            if ch.backup.target == Target::Skip {
                "local copies only".into()
            } else {
                format!(
                    "{}{}",
                    ch.backup.target.name(),
                    ch.backup
                        .signed_in
                        .as_ref()
                        .map(|s| format!(" · {}", s.account))
                        .unwrap_or_default()
                )
            },
            format!(
                "local {} h · {} d · {} w",
                ch.backup.local.hourly, ch.backup.local.daily, ch.backup.local.weekly
            ),
        ),
        (
            "Fixed",
            None,
            true,
            "Desktop, storage layout, security".into(),
            "niri + DMS · ZFS with ephemeral root · Control Panel · honeypot on :22 · comin off"
                .into(),
        ),
    ];
    let all_ok = rows.iter().all(|r| r.2);
    let mut bom = Column::new();
    for (i, (item, go, ok, val, sub)) in rows.iter().enumerate() {
        let fixed = go.is_none();
        let val_color = if !ok {
            c.hi
        } else if fixed {
            c.ink2
        } else {
            c.ink
        };
        let link: El<'_> = match go {
            Some(s) => button(style::label(
                format!(
                    "{} · S{}",
                    if *ok { "change" } else { "fix" },
                    s.index() + 1
                ),
                11.5,
                FIG,
                c.ink2,
            ))
            .padding(0)
            .on_press(Message::Go(*s))
            .style(|_, _| button::Style::default())
            .into(),
            None => Space::new().into(),
        };
        let body = row![
            container(mono((i + 1).to_string(), 12.0, c.ink2)).width(26),
            container(style::label(
                item.to_string(),
                14.5,
                LETTER_BOLD,
                if fixed { c.ink2 } else { c.ink }
            ))
            .width(100),
            column![
                text(val.clone()).size(14.5).color(val_color),
                style::label(sub.clone(), 11.0, FIG, c.ink2)
            ]
            .width(Length::Fill),
            link,
        ]
        .spacing(8);
        bom = bom.push(style::cell(
            body,
            (!ok).then(|| Colors::tint(c.hi, 0.08)),
            None,
            Padding::from([6, 8]),
        ));
    }
    let typed = app.confirm.trim().to_lowercase() == "erase";
    let mut erase_list = Column::new().spacing(3);
    if chosen.is_empty() {
        erase_list = erase_list.push(mono("No disk chosen yet.", 12.5, c.ink));
    }
    for d in &chosen {
        let holds = if d.has_data {
            format!("holds {}", d.holds)
        } else {
            "empty".into()
        };
        erase_list = erase_list.push(row![
            mono(
                format!("• {} · {} · {} — ", d.dev, d.model, size_text(d.size)),
                12.5,
                c.ink
            ),
            mono(holds, 12.5, if d.has_data { c.hi } else { c.ink }),
        ]);
    }
    let confirm_msg = if typed {
        Msg::good("Confirmed. Install erases the disks above.")
    } else {
        Msg::note("Everything on these disks is lost. Check that you have backups.")
    };
    let erase = style::boxed(
        c,
        column![
            style::label("THESE DISKS WILL BE ERASED", 17.0, LETTER_BOLD, c.hi),
            erase_list,
            row![
                text("Type ").size(14),
                mono("erase", 14.0, c.ink),
                text(" to confirm").size(14),
                container(
                    style::input(c, &app.confirm, "", false, Message::Confirm)
                        .on_submit(Message::Install)
                )
                .width(220),
            ]
            .align_y(Alignment::Center)
            .spacing(6),
            style::msg(c, &confirm_msg),
        ]
        .spacing(8),
        c.hi,
        12,
    );
    let mut form = column![
        column![
            style::legend(c, "Table 4 — Parts list", ""),
            style::boxed(c, bom, c.ink, 0)
        ]
        .spacing(5),
        erase
    ]
    .spacing(12);
    if let Some(e) = &app.install_error {
        form = form.push(error_box(
            app,
            "THE INSTALL DID NOT START",
            e,
            Some("The disks are untouched: nothing was written to them."),
            vec![],
        ));
    }
    let host_lines: Vec<String> = input.host_nix().lines().map(str::to_string).collect();
    let mut files: Vec<String> = vec![
        if input.facter {
            format!(
                "hosts/{}/facter.json       # hardware report, from nixos-facter",
                ch.operator.host_name
            )
        } else {
            format!(
                "hosts/{}/hardware.nix      # from nixos-generate-config",
                ch.operator.host_name
            )
        },
        "flake.nix                         # from the Sketch template".into(),
    ];
    for f in input.secret_files() {
        let path = match &f.data {
            Data::Secret(_) | Data::PasswordHash(_) | Data::Text(_) => f
                .path
                .replace(hostgen::NM_DIR, "/persist/etc/NetworkManager/…"),
        };
        files.push(format!("{path}  # {}", f.note));
    }
    let mut steps = Column::new();
    for (i, s) in Step::ALL.iter().enumerate() {
        if i == POINT_OF_NO_RETURN {
            steps = steps.push(
                container(style::label(
                    "── point of no return: the steps below write the disks ──",
                    11.0,
                    FIG,
                    c.hi,
                ))
                .padding(Padding::from([4, 10])),
            );
        }
        steps = steps.push(
            row![
                container(mono((i + 1).to_string(), 11.5, c.ink2)).width(30),
                text(s.title()).size(14).width(Length::Fill),
                mono(s.tool(), 11.0, c.ink2),
            ]
            .padding(Padding::from([4, 10])),
        );
    }
    let aside = column![
        style::title(c, "DETAIL E — WHAT IS WRITTEN"),
        style::caption(
            c,
            &format!(
                "hosts/{}/default.nix · the whole host, in Nix",
                ch.operator.host_name
            )
        ),
        container(style::scroll(c, style::code(c, &host_lines, 11.5))).max_height(300),
        style::caption(c, "Also written · not in Nix"),
        style::code(c, &files, 11.5),
        style::caption(c, "What sheet 7 does"),
        style::boxed(c, steps, c.ink, 0),
    ]
    .spacing(10);
    let status = if !all_ok {
        style::label(
            "Some sheets are not complete: see the marked rows.",
            12.0,
            FIG,
            c.hi,
        )
    } else if let Some(b) = &app.status_bad {
        style::label(b.clone(), 12.0, FIG, c.hi)
    } else if typed {
        style::label("Ready to install.", 12.0, FIG, c.ink2)
    } else {
        style::label("Type erase to unlock Install.", 12.0, FIG, c.ink2)
    };
    let n = chosen.len();
    let acts = actions(
        app,
        status,
        vec![
            style::btn(c, "← Backup", Kind::Plain, Some(Message::Go(Sheet::Backup))),
            style::btn(
                c,
                &format!("Install · erase {n} disk{}", if n == 1 { "" } else { "s" }),
                Kind::Danger,
                (all_ok && typed).then_some(Message::Install),
            ),
        ],
    );
    sheet_view(
        app,
        "REVIEW",
        "Check every choice · nothing has been written yet · Install starts on the next sheet",
        split(c, form, aside),
        acts,
    )
}

// ---------------------------------------------------------------- sheet 7

struct Bar {
    c: Colors,
    f: f32,
}

impl canvas::Program<Message> for Bar {
    type State = ();
    fn draw(
        &self,
        _: &(),
        r: &Renderer,
        _: &Theme,
        b: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = pen::frame(r, b);
        {
            let c = &self.c;
            let mut p = Pen::new(
                &mut frame,
                c.pen,
                Fit {
                    scale: 1.0,
                    origin: iced::Vector::ZERO,
                },
            );
            let w = b.width * self.f;
            if w > 0.5 {
                p.hatch(0.0, 4.0, w, 12.0, 6.0, c.hi, 2.0);
                p.rect(0.0, 4.0, w, 12.0, c.hi, 1.5);
            }
            p.line(0.0, 22.0, b.width, 22.0, c.ink2, 1.0);
            for i in 0..5 {
                let x = (b.width - 1.0) * i as f32 / 4.0;
                p.line(x, 18.0, x, 26.0, c.ink2, 1.0);
            }
        }
        vec![frame.into_geometry()]
    }
}

fn install(app: &App) -> El<'_> {
    let c = &app.c;
    let Some(r) = &app.install else {
        return sheet_view(
            app,
            "INSTALL",
            "Starts from the review sheet",
            style::note(c, "Nothing is running. Go to sheet 6 to start the install."),
            Space::new().into(),
        );
    };
    let now = app.now;
    let secs = r.ms(now) as u32 / 1000;
    let clock = format!("{:02}:{:02}", secs / 60, secs % 60);
    let installed = r.outcome.is_some();
    let sc = film::scene(r.scene);
    let era: El<'_> = if installed {
        row![
            style::label("NOW", 13.0, LETTER_BOLD, c.ink),
            style::label(" · your machine".to_uppercase(), 13.0, LETTER, c.ink2)
        ]
        .into()
    } else {
        row![
            style::label(sc.era, 13.0, LETTER_BOLD, c.ink),
            style::label(
                format!(" · {}", sc.title.to_lowercase()).to_uppercase(),
                13.0,
                LETTER,
                c.ink2
            )
        ]
        .into()
    };
    let stage = style::boxed(
        c,
        column![
            row![
                era,
                Space::new().width(Length::Fill),
                mono(clock, 13.0, c.ink2)
            ],
            canvas_w(Stage {
                frame: r.film(now),
                ink: c.pen
            })
            .width(Length::Fill)
            .height(Length::Fill),
        ]
        .spacing(6),
        c.ink,
        10,
    );

    let share = r.done_share();
    let pct = if installed {
        100
    } else {
        (share * 100.0).round() as u32
    };
    let elapsed = r.ms(now) / 1000.0;
    let eta = if installed {
        "done".to_string()
    } else if r.failure.is_some() {
        "stopped".to_string()
    } else if share < 0.04 {
        "estimating the time left".to_string()
    } else {
        let left = elapsed * (1.0 - share) / share;
        if left > 60.0 {
            format!("about {} min left", (left / 60.0).ceil())
        } else {
            "under a minute left".into()
        }
    };
    let (stepno, title, detail) = if installed {
        (
            "Done".to_string(),
            "Sketch is installed".to_string(),
            "Remove the USB stick, then restart. At boot, type the disk passphrase.".to_string(),
        )
    } else if let Some(s) = r.current {
        (
            format!("Step {} of {}", s.index() + 1, Step::ALL.len()),
            s.title().to_string(),
            s.detail(&r.job),
        )
    } else {
        ("Starting".into(), "Preparing".into(), String::new())
    };
    let mut list = Column::new();
    for (i, (s, st)) in Step::ALL.iter().zip(&r.steps).enumerate() {
        if i == POINT_OF_NO_RETURN {
            let color = if r.past_no_return { c.ink2 } else { c.hi };
            list = list.push(
                container(style::label(
                    "── point of no return: the steps below write the disks ──",
                    11.0,
                    FIG,
                    color,
                ))
                .padding(Padding::from([3, 10])),
            );
        }
        let (mark, color, bg) = match st {
            StepState::Waiting => ("○", c.ink2, None),
            StepState::Running => ("◐", c.hi, Some(Colors::tint(c.hi, 0.08))),
            StepState::Done => ("✓", c.ink, None),
            StepState::Failed => ("✗", c.hi, Some(Colors::tint(c.hi, 0.12))),
        };
        let mark_color = if *st == StepState::Done { c.ok } else { color };
        list = list.push(style::cell(
            row![
                container(mono(mark, 12.0, mark_color)).width(22),
                text(s.title()).size(14).color(color).width(Length::Fill),
                mono(s.tool(), 11.0, color),
            ]
            .spacing(8),
            bg,
            None,
            Padding::from([3, 10]),
        ));
    }
    let mut right = Column::new().spacing(12).push(
        column![
            style::label(stepno.to_uppercase(), 12.0, LETTER, c.ink2),
            style::label(title, 30.0, LETTER_BOLD, c.ink),
            mono(detail, 12.0, c.ink2),
        ]
        .spacing(2),
    );
    right = right.push(
        column![
            canvas_w(Bar {
                c: *c,
                f: if installed { 1.0 } else { share }
            })
            .width(Length::Fill)
            .height(28),
            row![
                mono(eta, 11.0, c.ink2),
                Space::new().width(Length::Fill),
                mono(format!("{pct} %"), 12.0, c.hi)
            ],
        ]
        .spacing(2),
    );
    if let Some((step, e, saved)) = &r.failure {
        let mut buttons = vec![style::btn(
            c,
            "Retry this step",
            Kind::Primary,
            Some(Message::Decide(sketch_installer::install::Decision::Retry)),
        )];
        buttons.push(style::btn(
            c,
            "Start over",
            Kind::Plain,
            Some(Message::Decide(
                sketch_installer::install::Decision::StartOver,
            )),
        ));
        let mut state = step.disk_state().to_string();
        match saved {
            Some(p) => state.push_str(&format!(" The log is copied to {}.", p.display())),
            None => state.push_str(&format!(" The log is at {}.", app.cfg.log.path().display())),
        }
        right = right.push(error_box(
            app,
            &format!(
                "STEP {} FAILED · {}",
                step.index() + 1,
                step.title().to_uppercase()
            ),
            e,
            Some(&state),
            buttons,
        ));
    }
    right = right.push(style::boxed(c, list, c.ink, 0));
    if r.show_log {
        let (lines, _) = app.cfg.log.tail(400);
        let mut log = Column::new();
        for l in lines {
            let color = match l.kind {
                sketch_installer::log::Kind::Head | sketch_installer::log::Kind::Fail => c.hi,
                sketch_installer::log::Kind::Command => c.ink,
                sketch_installer::log::Kind::Text => Colors::tint(c.ink, 0.8),
            };
            log = log.push(
                row![
                    mono(format!("[{:6.1}]", l.secs), 11.0, c.ink2),
                    mono(l.text, 11.0, color)
                ]
                .spacing(6),
            );
        }
        right = right.push(style::boxed(
            c,
            style::scroll(c, log)
                .anchor_bottom()
                .height(Length::Fill)
                .width(Length::Fill),
            c.ink,
            8,
        ));
    }
    if let Some(e) = app.cfg.log.file_error() {
        right = right.push(style::msg(
            c,
            &Msg::bad(format!(
                "The log file could not be written ({e}); the lines are kept here."
            )),
        ));
    }
    let status = if installed {
        "Sheet 7 of 7 · complete".to_string()
    } else if r.failure.is_some() {
        "Sheet 7 of 7 · stopped: choose what to do".into()
    } else if r.cancelling {
        "Cancelling before anything is written…".into()
    } else if r.past_no_return {
        "Sheet 7 of 7 · do not turn the machine off".into()
    } else {
        "Sheet 7 of 7 · checking everything before the disks are written · you can still cancel"
            .into()
    };
    let mut buttons = Vec::new();
    if !r.past_no_return && r.outcome.is_none() && r.failure.is_none() {
        buttons.push(style::btn(
            c,
            "Cancel",
            Kind::Plain,
            (!r.cancelling).then_some(Message::Cancel),
        ));
    }
    buttons.push(style::btn(
        c,
        if r.show_log { "Hide log" } else { "Show log" },
        Kind::Plain,
        Some(Message::ToggleLog),
    ));
    buttons.push(style::btn(
        c,
        "Restart into Sketch",
        Kind::Primary,
        installed.then_some(Message::Restart),
    ));
    let acts = actions(
        app,
        style::label(
            status,
            12.0,
            FIG,
            if r.failure.is_some() { c.hi } else { c.ink2 },
        ),
        buttons,
    );
    let host = &r.job.host;
    let (head, sub) = if installed {
        (
            "INSTALLED".to_string(),
            format!(
                "{host} is ready · {} signs in after the restart",
                r.job.user
            ),
        )
    } else {
        (
            "INSTALL".to_string(),
            "Writing Sketch to your disks · keep the machine on".to_string(),
        )
    };
    let body = row![
        container(stage)
            .width(Length::FillPortion(11))
            .height(Length::Fill),
        container(right)
            .width(Length::FillPortion(9))
            .height(Length::Fill),
    ]
    .spacing(30)
    .height(Length::Fill);
    sheet_view(app, &head, &sub, body.into(), acts)
}

// ---------------------------------------------------------------- recovery

pub fn recovery<'a>(app: &'a App, what: &str) -> El<'a> {
    let c = &app.c;
    let running = app.install.as_ref().is_some_and(|r| r.outcome.is_none());
    let body = column![
        style::header(c, "RECOVERY", "The installer met an internal error and stopped what it was doing on this screen"),
        style::boxed(c, column![
            style::caption(c, "What happened"),
            text(what.to_string()).size(15),
            style::caption(c, "The disks now"),
            text(if running {
                "An install is running in the background and goes on; it stops by itself if a step fails. Open the install sheet to follow it."
            } else {
                "Nothing more is written. If an install had passed the point of no return, the disks may be partly written; start over from sheet 1."
            })
            .size(15),
            style::caption(c, "What to do"),
            text(format!("The log is at {}. Open the terminal to look at it or copy it, then continue.", app.cfg.log.path().display())).size(15),
            row![
                style::btn(c, if running { "Back to the install" } else { "Continue" }, Kind::Primary, Some(Message::Recover)),
                style::btn(c, "Open a terminal", Kind::Plain, Some(Message::Terminal)),
                style::btn(c, "Restart the machine", Kind::Plain, Some(Message::Reboot)),
            ]
            .spacing(10),
        ].spacing(8), c.hi, 16),
    ]
    .spacing(16);
    container(body)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
