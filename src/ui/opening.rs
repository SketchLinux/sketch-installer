//! The opening film, shown before the sheets and without their frame: a pen
//! draws a paper plane on a notebook page, the plane lifts off and flies past
//! five moments of the human timeline, each drawn as a diagram (Plato's
//! solids, F = ma, E = mc², ENIAC, attention), and the view zooms onto it:
//! "SKETCH", "Draw your own operating system!". Then the first sheet.
//!
//! The film is a pure function of time: [`paint`] draws the moment `t`.

use std::f32::consts::{PI, TAU};

use iced::widget::canvas::{self, Geometry};
use iced::{Color, Point, Rectangle, Renderer, Theme, mouse};
use sketch_draw::pen::{self, Align, FIG, Fit, Ink, LETTER, LETTER_BOLD, Pen};

use super::plot::{self, P, fade};

/// The stage is drawn in 1000 × 540 units, fitted to the window.
pub const W: f32 = 1000.0;
pub const H: f32 = 540.0;

// The timeline, in milliseconds.
/// The pen draws the plane on the page.
const DRAW0: f32 = 150.0;
const DRAW1: f32 = 1250.0;
/// The plane lifts off; the view starts to move.
const LIFT: f32 = 1300.0;
const CRUISE: f32 = 1900.0;
/// Stage units per millisecond while cruising.
const V: f32 = 1.0;
/// One diagram every 0.7 s; the first is this far into the world.
const GAP: f32 = 700.0;
const X0: f32 = 1050.0;
/// The view slows down and the plane turns in.
const FIN: f32 = 5000.0;
const DEC: f32 = 500.0;
/// The zoom onto the plane, the name, then the line under it.
const ZOOM0: f32 = 5600.0;
const ZOOM1: f32 = 6250.0;
const NAME0: f32 = 6150.0;
const TAG0: f32 = 6550.0;
/// The film fades out over the first sheet.
pub const HAND: f32 = 7450.0;
pub const TOTAL: f32 = 7950.0;

/// The plane as drawn on the page, while flying, and filling the view.
const BIG: f32 = 3.0;
const SFLY: f32 = 1.5;
const ZOOM: f32 = 8.6;
/// Angular speed of the plane's weave: one swing per diagram.
const OM: f32 = TAU / GAP;

/// A moment of the film to open at (the review links of the design).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Page,
    Lift,
    Moment(usize),
    Sketch,
    /// Halfway through the fade onto the first sheet.
    Handoff,
}

impl Key {
    pub fn from_name(s: &str) -> Option<Key> {
        Some(match s {
            "page" => Key::Page,
            "lift" => Key::Lift,
            "sketch" => Key::Sketch,
            "handoff" => Key::Handoff,
            other => Key::Moment(MOMENTS.iter().position(|m| m.name == other)?),
        })
    }

    /// The moment in the film.
    pub fn ms(self) -> f32 {
        match self {
            Key::Page => 900.0,
            Key::Lift => 1620.0,
            Key::Moment(i) => centred(i),
            Key::Sketch => 7000.0,
            Key::Handoff => (HAND + TOTAL) / 2.0,
        }
    }
}

fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

/// Ease in and out, cubic.
fn ease(x: f32) -> f32 {
    let x = clamp01(x);
    if x < 0.5 {
        4.0 * x * x * x
    } else {
        1.0 - (2.0 - 2.0 * x).powi(3) / 2.0
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let k = clamp01((x - a) / (b - a));
    k * k * (3.0 - 2.0 * k)
}

fn mix(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

/// `a` turned by whole turns to lie within half a turn of `near`.
fn unwrap(mut a: f32, near: f32) -> f32 {
    while a - near > 180.0 {
        a -= 360.0;
    }
    while a - near < -180.0 {
        a += 360.0;
    }
    a
}

/// How far the view has moved along the world.
fn cam(t: f32) -> f32 {
    let ramp = CRUISE - LIFT;
    if t < LIFT {
        return 0.0;
    }
    if t < CRUISE {
        let d = t - LIFT;
        return 0.5 * V * d * d / ramp;
    }
    let c0 = 0.5 * V * ramp;
    if t < FIN {
        return c0 + V * (t - CRUISE);
    }
    let d = (t - FIN).min(DEC);
    c0 + V * (FIN - CRUISE) + V * d * (1.0 - d / (2.0 * DEC))
}

/// When diagram `i` sits in the middle of the view.
fn centred(i: usize) -> f32 {
    CRUISE + (X0 + GAP * i as f32 - 500.0 - 0.5 * V * (CRUISE - LIFT)) / V
}

// ---------------------------------------------------------------- drawings

#[derive(Debug, Clone, Copy, PartialEq)]
enum St {
    Ink,
    Thin,
    Dash,
    Hi,
    HiBold,
    Pencil,
    Rule,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Col {
    Paper,
    Ink,
    Ink2,
    Hi,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tx {
    Big,
    Cap,
    Label,
    Mono,
    MonoHi,
    Year,
    HiLabel,
    Label2,
}

#[derive(Debug, Clone)]
enum Item {
    Stroke(Vec<P>, St),
    Fill(Vec<P>, Col, f32),
    Text(f32, f32, &'static str, Tx, Align),
}

/// A drawing: strokes, fills and lettering in the order the pen makes them.
#[derive(Debug, Clone, Default)]
struct D {
    items: Vec<Item>,
}

fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32, n: usize) -> Vec<P> {
    (0..=n)
        .map(|i| {
            let a = i as f32 / n as f32 * TAU;
            (cx + rx * a.cos(), cy + ry * a.sin())
        })
        .collect()
}

impl D {
    fn s(&mut self, pts: Vec<P>, st: St) {
        self.items.push(Item::Stroke(pts, st));
    }
    fn l(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, st: St) {
        self.s(vec![(x1, y1), (x2, y2)], st);
    }
    fn r(&mut self, x: f32, y: f32, w: f32, h: f32, st: St) {
        self.s(
            vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)],
            st,
        );
    }
    fn e(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, st: St) {
        self.s(ellipse(cx, cy, rx, ry, 40), st);
    }
    fn c(&mut self, cx: f32, cy: f32, r: f32, st: St) {
        let n = ((r * 1.2).round() as usize).max(10);
        self.s(ellipse(cx, cy, r, r, n), st);
    }
    fn f(&mut self, pts: Vec<P>, col: Col, a: f32) {
        self.items.push(Item::Fill(pts, col, a));
    }
    fn dot(&mut self, x: f32, y: f32, r: f32, col: Col) {
        self.f(ellipse(x, y, r, r, 14), col, 1.0);
    }
    fn t(&mut self, x: f32, y: f32, s: &'static str, tx: Tx, align: Align) {
        self.items.push(Item::Text(x, y, s, tx, align));
    }
    fn tc(&mut self, x: f32, y: f32, s: &'static str, tx: Tx) {
        self.t(x, y, s, tx, Align::Center);
    }
    fn arrow(&mut self, (x1, y1): P, (x2, y2): P, st: St, head: f32, col: Col) {
        self.l(x1, y1, x2, y2, st);
        let a = (y2 - y1).atan2(x2 - x1);
        let w = head * 0.42;
        let (bx, by) = (x2 - head * a.cos(), y2 - head * a.sin());
        self.f(
            vec![
                (x2, y2),
                (bx - w * a.sin(), by + w * a.cos()),
                (bx + w * a.sin(), by - w * a.cos()),
            ],
            col,
            1.0,
        );
    }
}

// ---------------------------------------------------------------- the plane

/// Seen from above, nose to the right (the installer's plane).
const WING: [P; 4] = [(34.0, 0.0), (-30.0, -20.0), (-14.0, 0.0), (-30.0, 20.0)];
const KEEL: [P; 2] = [(34.0, 0.0), (-14.0, 0.0)];
const CREASES: [[P; 2]; 2] = [[(34.0, 0.0), (-24.0, -9.0)], [(34.0, 0.0), (-24.0, 9.0)]];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub x: f32,
    pub y: f32,
    /// Heading in degrees.
    pub a: f32,
    pub s: f32,
}

impl Pose {
    fn place(self, v: &[P]) -> Vec<P> {
        let (sin, cos) = self.a.to_radians().sin_cos();
        v.iter()
            .map(|&(x, y)| {
                (
                    self.x + (x * cos - y * sin) * self.s,
                    self.y + (x * sin + y * cos) * self.s,
                )
            })
            .collect()
    }

    fn wing(self) -> Vec<P> {
        let mut w = self.place(&WING);
        if let Some(&f) = w.first() {
            w.push(f);
        }
        w
    }
}

/// The plane on the page, in world units.
const PAGE_PLANE: Pose = Pose {
    x: 520.0,
    y: 268.0,
    a: -14.0,
    s: BIG,
};

/// The plane as the pen draws it on the page.
fn fold() -> D {
    let mut d = D::default();
    d.s(PAGE_PLANE.wing(), St::Pencil);
    d.s(PAGE_PLANE.place(&KEEL), St::Pencil);
    for c in CREASES {
        d.s(PAGE_PLANE.place(&c), St::Thin);
    }
    d
}

/// The notebook page the plane is drawn on.
fn page() -> D {
    let mut d = D::default();
    let (x, y, w, h) = (220.0, 80.0, 560.0, 380.0);
    let rect = |o: f32| {
        vec![
            (x + o, y + o),
            (x + w + o, y + o),
            (x + w + o, y + h + o),
            (x + o, y + h + o),
        ]
    };
    d.f(rect(7.0), Col::Ink, 0.08);
    d.f(rect(0.0), Col::Paper, 1.0);
    let mut ry = y + 58.0;
    while ry < y + h - 10.0 {
        d.l(x + 1.0, ry, x + w - 1.0, ry, St::Rule);
        ry += 28.0;
    }
    d.l(x + 74.0, y + 1.0, x + 74.0, y + h - 1.0, St::Hi);
    let mut hy = y + 40.0;
    while hy < y + h - 20.0 {
        d.c(x + 30.0, hy, 7.0, St::Thin);
        hy += 50.0;
    }
    d.r(x, y, w, h, St::Thin);
    d.t(x + w - 24.0, y + 34.0, "No. 0001", Tx::Mono, Align::Right);
    d
}

// ---------------------------------------------------------------- the five moments

struct Moment {
    name: &'static str,
    year: &'static str,
    cap: &'static str,
    draw: fn(&mut D, f32),
}

const MOMENTS: [Moment; 5] = [
    Moment {
        name: "plato",
        year: "c. 360 BC",
        cap: "PLATO · TIMAEUS",
        draw: plato,
    },
    Moment {
        name: "newton",
        year: "1687",
        cap: "NEWTON · PRINCIPIA",
        draw: newton,
    },
    Moment {
        name: "einstein",
        year: "1905",
        cap: "EINSTEIN · RELATIVITY",
        draw: einstein,
    },
    Moment {
        name: "eniac",
        year: "1946",
        cap: "ENIAC · THE ELECTRONIC COMPUTER",
        draw: eniac,
    },
    Moment {
        name: "transformer",
        year: "2017",
        cap: "THE TRANSFORMER",
        draw: transformer,
    },
];

type V3 = [f32; 3];

/// A Platonic solid: its vertices on the unit sphere and its edges.
struct Solid {
    name: &'static str,
    v: Vec<V3>,
    e: Vec<(usize, usize)>,
}

fn dist(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn solid(name: &'static str, v: Vec<V3>) -> Solid {
    let r = v.iter().map(|&p| dist(p, [0.0; 3])).fold(0.0, f32::max);
    let v: Vec<V3> = if r > 0.0 {
        v.iter().map(|p| p.map(|c| c / r)).collect()
    } else {
        v
    };
    // The edges are the shortest distances between vertices.
    let mut m = f32::MAX;
    for (i, &a) in v.iter().enumerate() {
        for &b in v.iter().skip(i + 1) {
            m = m.min(dist(a, b));
        }
    }
    let mut e = Vec::new();
    for (i, &a) in v.iter().enumerate() {
        for (j, &b) in v.iter().enumerate().skip(i + 1) {
            if dist(a, b) < m * 1.001 {
                e.push((i, j));
            }
        }
    }
    Solid { name, v, e }
}

/// `(±x, ±y, ±z)` and its cyclic turns, without repeating a zero's sign.
fn turns(x: f32, y: f32, z: f32) -> Vec<V3> {
    let signs = |c: f32| if c == 0.0 { vec![0.0] } else { vec![c, -c] };
    let mut out = Vec::new();
    for a in signs(x) {
        for b in signs(y) {
            for c in signs(z) {
                out.extend([[a, b, c], [c, a, b], [b, c, a]]);
            }
        }
    }
    out
}

fn solids() -> [Solid; 5] {
    let phi = (1.0 + 5.0_f32.sqrt()) / 2.0;
    let mut cube = Vec::new();
    for a in [-1.0, 1.0] {
        for b in [-1.0, 1.0] {
            for c in [-1.0, 1.0] {
                cube.push([a, b, c]);
            }
        }
    }
    let mut dodeca = cube.clone();
    dodeca.extend(turns(0.0, 1.0 / phi, phi));
    [
        solid(
            "FIRE",
            vec![
                [1.0, 1.0, 1.0],
                [1.0, -1.0, -1.0],
                [-1.0, 1.0, -1.0],
                [-1.0, -1.0, 1.0],
            ],
        ),
        solid("EARTH", cube),
        solid("AIR", turns(1.0, 0.0, 0.0)),
        solid("WATER", turns(0.0, 1.0, phi)),
        solid("COSMOS", dodeca),
    ]
}

fn plato(d: &mut D, t: f32) {
    let at: [P; 5] = [
        (-150.0, -78.0),
        (0.0, -78.0),
        (150.0, -78.0),
        (-75.0, 52.0),
        (75.0, 52.0),
    ];
    for (i, (s, (cx, cy))) in solids().iter().zip(at).enumerate() {
        let r = 46.0;
        let yaw = 0.5 + i as f32 * 0.7 + t * 0.0009;
        let pitch: f32 = 0.45;
        let pts: Vec<V3> =
            s.v.iter()
                .map(|&[x, y, z]| {
                    let x1 = x * yaw.cos() + z * yaw.sin();
                    let z1 = -x * yaw.sin() + z * yaw.cos();
                    let y2 = y * pitch.cos() - z1 * pitch.sin();
                    let z2 = y * pitch.sin() + z1 * pitch.cos();
                    [cx + r * x1, cy + r * y2, z2]
                })
                .collect();
        let edge = |&(a, b): &(usize, usize)| Some((*pts.get(a)?, *pts.get(b)?));
        let edges: Vec<(V3, V3)> = s.e.iter().filter_map(edge).collect();
        // The far edges dashed first, the near ones over them.
        for (a, b) in edges.iter().filter(|(a, b)| a[2] + b[2] > 0.05) {
            d.l(a[0], a[1], b[0], b[1], St::Dash);
        }
        let near = if i == 4 { St::Hi } else { St::Ink };
        for (a, b) in edges.iter().filter(|(a, b)| a[2] + b[2] <= 0.05) {
            d.l(a[0], a[1], b[0], b[1], near);
        }
        d.tc(cx, cy + r + 18.0, s.name, Tx::Label);
    }
    d.tc(0.0, -152.0, "THE FIVE PERFECT SOLIDS", Tx::Big);
}

fn newton(d: &mut D, _: f32) {
    d.tc(0.0, -150.0, "F = ma", Tx::Big);
    // The ground and its hatching.
    d.l(-195.0, 60.0, 195.0, 60.0, St::Ink);
    let mut x = -188.0;
    while x <= 190.0 {
        d.l(x, 60.0, x - 10.0, 72.0, St::Thin);
        x += 14.0;
    }
    // Strobe: where the block was at t0..t3, spaced wider as it speeds up.
    for (x, n) in [-176.0, -138.0, -88.0, -26.0]
        .into_iter()
        .zip(["t0", "t1", "t2", "t3"])
    {
        d.dot(x, 25.0, 3.2, Col::Ink2);
        d.tc(x, 48.0, n, Tx::Mono);
    }
    d.l(-176.0, 25.0, -26.0, 25.0, St::Dash);
    // The block, the force on it and the acceleration it gets.
    d.r(10.0, -12.0, 84.0, 72.0, St::Ink);
    d.tc(52.0, 34.0, "m", Tx::Label2);
    d.arrow((94.0, 24.0), (188.0, 24.0), St::HiBold, 16.0, Col::Hi);
    d.tc(176.0, 12.0, "F", Tx::HiLabel);
    d.arrow((14.0, -36.0), (92.0, -36.0), St::Ink, 11.0, Col::Ink);
    d.l(14.0, -42.0, 14.0, -30.0, St::Ink);
    d.tc(52.0, -46.0, "a", Tx::Label2);
    d.arrow((52.0, 60.0), (52.0, 118.0), St::Thin, 9.0, Col::Ink2);
    d.t(64.0, 114.0, "mg", Tx::Mono, Align::Left);
    d.arrow((52.0, -12.0), (52.0, -70.0), St::Thin, 9.0, Col::Ink2);
    d.t(64.0, -64.0, "N", Tx::Mono, Align::Left);
}

fn einstein(d: &mut D, _: f32) {
    d.tc(0.0, -160.0, "E = mc²", Tx::Big);
    let (r, ry) = (112.0, 18.0);
    d.arrow((0.0, 135.0), (0.0, -136.0), St::Thin, 9.0, Col::Ink2);
    d.t(12.0, -126.0, "t", Tx::Mono, Align::Left);
    d.arrow((-185.0, 0.0), (188.0, 0.0), St::Thin, 9.0, Col::Ink2);
    d.t(186.0, 18.0, "x", Tx::Mono, Align::Right);
    // The light cone: the future above, the past below.
    d.l(-r, -r, r, r, St::Ink);
    d.l(r, -r, -r, r, St::Ink);
    d.e(0.0, -r, r, ry, St::Ink);
    d.e(0.0, r, r, ry, St::Dash);
    d.tc(0.0, -64.0, "FUTURE", Tx::Label);
    d.tc(0.0, 76.0, "PAST", Tx::Label);
    d.tc(150.0, -26.0, "ELSEWHERE", Tx::Label);
    d.t(r + 6.0, -r + 22.0, "c", Tx::Mono, Align::Left);
    // A worldline through the event, never steeper than light.
    let wl = (0..=30)
        .map(|i| {
            let s = -1.0 + i as f32 / 15.0;
            (22.0 * (s * 2.1).sin() - 8.0 * s, -s * 128.0)
        })
        .collect();
    d.s(wl, St::Hi);
    d.dot(0.0, 0.0, 5.0, Col::Hi);
    d.t(-14.0, -8.0, "E", Tx::MonoHi, Align::Right);
}

fn eniac(d: &mut D, _: f32) {
    d.tc(0.0, -160.0, "ENIAC", Tx::Big);
    let (n, pw) = (8, 44.0);
    let (x0, top, bot) = (-(n as f32) * pw / 2.0, -112.0, 84.0);
    d.l(-200.0, bot + 1.0, 200.0, bot + 1.0, St::Ink);
    for i in 0..n {
        let x = x0 + i as f32 * pw;
        d.r(x + 2.0, top, pw - 4.0, bot - top, St::Ink);
        // Vacuum tubes, two dials, the plugboard's jacks.
        for r in 0..5 {
            for c in 0..3 {
                d.c(
                    x + 10.0 + c as f32 * 12.0,
                    top + 14.0 + r as f32 * 13.0,
                    3.6,
                    St::Thin,
                );
            }
        }
        d.l(x + 4.0, top + 80.0, x + pw - 4.0, top + 80.0, St::Thin);
        d.c(x + 14.0, top + 102.0, 7.0, St::Ink);
        d.l(x + 14.0, top + 102.0, x + 18.0, top + 96.0, St::Ink);
        d.c(x + 30.0, top + 102.0, 7.0, St::Ink);
        d.l(x + 30.0, top + 102.0, x + 25.0, top + 97.0, St::Ink);
        for k in 0..3 {
            d.dot(x + 11.0 + k as f32 * 11.0, top + 130.0, 2.0, Col::Ink);
            d.dot(x + 11.0 + k as f32 * 11.0, top + 146.0, 2.0, Col::Ink);
        }
    }
    // Patch cables between the panels.
    for (a, b, sag) in [
        (x0 + 11.0, x0 + 2.0 * pw + 33.0, 46.0),
        (x0 + 3.0 * pw + 22.0, x0 + 6.0 * pw + 11.0, 54.0),
        (x0 + 5.0 * pw + 33.0, x0 + 7.0 * pw + 22.0, 34.0),
    ] {
        let c = (0..=20)
            .map(|i| {
                let k = i as f32 / 20.0;
                (mix(a, b, k), top + 146.0 + sag * 4.0 * k * (1.0 - k))
            })
            .collect();
        d.s(c, St::Hi);
    }
    // A dimension line under it.
    d.l(x0 + 2.0, 112.0, -x0 - 2.0, 112.0, St::Thin);
    d.f(
        vec![(x0 + 2.0, 112.0), (x0 + 11.0, 108.0), (x0 + 11.0, 116.0)],
        Col::Ink2,
        1.0,
    );
    d.f(
        vec![(-x0 - 2.0, 112.0), (-x0 - 11.0, 108.0), (-x0 - 11.0, 116.0)],
        Col::Ink2,
        1.0,
    );
    d.tc(0.0, 106.0, "8 OF 40 PANELS · 17 468 TUBES", Tx::Mono);
}

const TOKENS: [&str; 5] = ["a", "pen", "draws", "the", "plane"];
const WEIGHTS: [(f32, &str); 5] = [
    (0.06, "0.06"),
    (0.34, "0.34"),
    (0.16, "0.16"),
    (0.08, "0.08"),
    (0.36, "0.36"),
];

fn transformer(d: &mut D, _: f32) {
    d.tc(0.0, -160.0, "ATTENTION", Tx::Big);
    let xs: Vec<f32> = (0..TOKENS.len())
        .map(|i| -160.0 + i as f32 * 80.0)
        .collect();
    let (yq, yk, bw, bh) = (-84.0, 52.0, 64.0, 26.0);
    let q = xs.last().copied().unwrap_or(0.0);
    // The attention of the other words, faint.
    for &qx in xs.iter().take(xs.len().saturating_sub(1)) {
        for &kx in &xs {
            d.l(qx, yq + bh / 2.0, kx, yk - bh / 2.0, St::Dash);
        }
    }
    for (i, (&x, w)) in xs.iter().zip(TOKENS).enumerate() {
        let last = i + 1 == TOKENS.len();
        d.r(
            x - bw / 2.0,
            yq - bh / 2.0,
            bw,
            bh,
            if last { St::Hi } else { St::Ink },
        );
        d.tc(x, yq + 5.0, w, if last { Tx::MonoHi } else { Tx::Mono });
    }
    for (&x, w) in xs.iter().zip(TOKENS) {
        d.r(x - bw / 2.0, yk - bh / 2.0, bw, bh, St::Ink);
        d.tc(x, yk + 5.0, w, Tx::Mono);
    }
    // "plane" looks at every word; the weight of a line is its attention.
    for (&kx, (w, label)) in xs.iter().zip(WEIGHTS) {
        let k = ((w * 10.0).round() as usize).max(1);
        for j in 0..k {
            let o = (j as f32 - (k as f32 - 1.0) / 2.0) * 1.3;
            d.l(q + o, yq + bh / 2.0, kx + o, yk - bh / 2.0, St::Hi);
        }
        d.tc(kx, yk + 34.0, label, Tx::MonoHi);
    }
    d.t(-200.0, yq + 5.0, "QUERY", Tx::Label, Align::Right);
    d.t(-200.0, yk + 5.0, "KEY", Tx::Label, Align::Right);
    d.tc(0.0, 120.0, "softmax(QK^T / √d) · V", Tx::Mono);
}

// ---------------------------------------------------------------- the flight

fn cruise_xy(t: f32) -> P {
    let u = t - CRUISE;
    (
        620.0 + 26.0 * (OM * u * 0.5).sin(),
        262.0 - 140.0 * (OM * u).sin(),
    )
}

/// While cruising the plane weaves in place and the world moves under it;
/// it heads where it goes over the world.
fn cruise(t: f32) -> Pose {
    let (x, y) = cruise_xy(t);
    let (x2, y2) = cruise_xy(t + 4.0);
    Pose {
        x,
        y,
        a: ((y2 - y) / 4.0).atan2((x2 - x) / 4.0 + V).to_degrees(),
        s: SFLY,
    }
}

fn quad(p0: P, c: P, p2: P, k: f32) -> P {
    (
        mix(mix(p0.0, c.0, k), mix(c.0, p2.0, k), k),
        mix(mix(p0.1, c.1, k), mix(c.1, p2.1, k), k),
    )
}

fn quad_dir(p0: P, c: P, p2: P, k: f32) -> f32 {
    let dx = 2.0 * (1.0 - k) * (c.0 - p0.0) + 2.0 * k * (p2.0 - c.0);
    let dy = 2.0 * (1.0 - k) * (c.1 - p0.1) + 2.0 * k * (p2.1 - c.1);
    dy.atan2(dx).to_degrees()
}

/// Where the plane is in the view, and how far it has lifted off the page
/// (`None` while it is still the drawing).
fn plane(t: f32) -> Option<(Pose, Option<f32>)> {
    if t < LIFT {
        return None;
    }
    if t < CRUISE {
        let k = (t - LIFT) / (CRUISE - LIFT);
        let e = ease(k);
        let p0 = (PAGE_PLANE.x - cam(t), PAGE_PLANE.y);
        let end = cruise(CRUISE);
        let p2 = (end.x, end.y);
        let c = (mix(p0.0, p2.0, 0.35), p0.1.min(p2.1) - 140.0);
        let (x, y) = quad(p0, c, p2, e);
        let mut a = mix(
            PAGE_PLANE.a,
            unwrap(quad_dir(p0, c, p2, e), PAGE_PLANE.a),
            smooth(0.0, 0.35, k),
        );
        a = mix(a, unwrap(end.a, a), smooth(0.7, 1.0, k));
        // Lifting toward the viewer: it grows before it shrinks to flying size.
        let s = mix(BIG, SFLY, e) + 0.9 * (PI * (k * 1.5).min(1.0)).sin() * (1.0 - k);
        return Some((Pose { x, y, a, s }, Some(k)));
    }
    if t < FIN {
        return Some((cruise(t), None));
    }
    if t < ZOOM0 {
        // Turn in to the middle of the view, level.
        let st = cruise(FIN);
        let (p0, p2) = ((st.x, st.y), (500.0, 262.0));
        let r = st.a.to_radians();
        let c = (p0.0 + 260.0 * r.cos(), p0.1 + 260.0 * r.sin());
        let k = (t - FIN) / (ZOOM0 - FIN);
        let e = ease(k);
        let (x, y) = quad(p0, c, p2, e);
        let mut a = unwrap(quad_dir(p0, c, p2, e.max(0.001)), st.a);
        a = mix(a, unwrap(0.0, a), smooth(0.55, 1.0, k));
        return Some((Pose { x, y, a, s: SFLY }, None));
    }
    let z = ease((t - ZOOM0) / (ZOOM1 - ZOOM0));
    Some((
        Pose {
            x: 500.0,
            y: 262.0,
            a: 0.0,
            s: mix(SFLY, ZOOM, z),
        },
        None,
    ))
}

// ---------------------------------------------------------------- painting

fn len(pts: &[P]) -> f32 {
    pts.windows(2)
        .map(|w| match w {
            [a, b] => ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt(),
            _ => 0.0,
        })
        .sum()
}

fn shift(pts: &[P], (ox, oy): P) -> Vec<P> {
    pts.iter().map(|&(x, y)| (x + ox, y + oy)).collect()
}

/// What the pen needs besides its frame.
struct Brush<'p, 'f> {
    pen: &'p mut Pen<'f>,
}

impl Brush<'_, '_> {
    fn color(&self, c: Col) -> Color {
        let ink = self.pen.ink;
        match c {
            Col::Paper => ink.paper,
            Col::Ink => ink.ink,
            Col::Ink2 => ink.ink2,
            Col::Hi => ink.hi,
        }
    }

    fn style(&self, st: St) -> (Color, f32, bool) {
        let ink = self.pen.ink;
        match st {
            St::Ink => (ink.ink, 1.6, false),
            St::Thin => (ink.ink2, 1.0, false),
            St::Dash => (ink.ink2, 1.0, true),
            St::Hi => (ink.hi, 1.8, false),
            St::HiBold => (ink.hi, 3.0, false),
            St::Pencil => (ink.ink, 1.4, false),
            St::Rule => (fade(ink.ink2, 0.7), 0.8, false),
        }
    }

    fn text(&mut self, (x, y): P, s: &str, tx: Tx, align: Align, a: f32) {
        let ink = self.pen.ink;
        let (size, font, color) = match tx {
            Tx::Big => (44.0, LETTER_BOLD, ink.ink),
            Tx::Cap => (15.0, LETTER_BOLD, ink.ink2),
            Tx::Label => (13.0, LETTER, ink.ink2),
            Tx::Mono => (12.0, FIG, ink.ink2),
            Tx::MonoHi => (12.0, FIG, ink.hi),
            Tx::Year => (13.0, FIG, ink.hi),
            Tx::HiLabel => (18.0, LETTER_BOLD, ink.hi),
            Tx::Label2 => (18.0, LETTER_BOLD, ink.ink),
        };
        self.pen.text(x, y, s, size, font, fade(color, a), align);
    }

    /// Big lettering with a paper halo, so it reads over the plane.
    fn haloed(&mut self, (x, y): P, s: &str, size: f32, color: Color, a: f32) {
        let halo = fade(self.pen.ink.paper, a);
        let r = size / 22.0;
        for i in 0..12 {
            let k = i as f32 / 12.0 * TAU;
            self.pen.text(
                x + r * k.cos(),
                y + r * k.sin(),
                s,
                size,
                LETTER_BOLD,
                halo,
                Align::Center,
            );
        }
        self.pen
            .text(x, y, s, size, LETTER_BOLD, fade(color, a), Align::Center);
    }

    /// Plots `d` moved by `o`: the strokes in order up to `k` of their whole
    /// length, the fills as the pen reaches them, the lettering at the end.
    /// Returns the pen's tip.
    fn plot(&mut self, d: &D, k: f32, o: P, alpha: f32) -> Option<P> {
        if alpha <= 0.002 {
            return None;
        }
        let total: f32 = d
            .items
            .iter()
            .map(|it| match it {
                Item::Stroke(p, _) => len(p),
                _ => 0.0,
            })
            .sum();
        let mut left = clamp01(k) * total;
        let mut tip = None;
        for it in &d.items {
            match it {
                Item::Fill(pts, col, fa) => {
                    if left > 0.0 || k >= 1.0 {
                        let c = fade(self.color(*col), fa * alpha);
                        self.pen.fill_poly(&shift(pts, o), c);
                    }
                }
                Item::Stroke(pts, st) => {
                    if left <= 0.0 {
                        continue;
                    }
                    let l = len(pts);
                    let f = if l > 0.0 { (left / l).min(1.0) } else { 1.0 };
                    left -= l;
                    let p = shift(&plot::partial(pts, f), o);
                    let (c, w, dashed) = self.style(*st);
                    plot::stroke_pts(self.pen, &p, fade(c, alpha), w, dashed);
                    tip = p.last().copied();
                }
                Item::Text(..) => {}
            }
        }
        let ta = clamp01((k - 0.55) / 0.35) * alpha;
        if ta > 0.0 {
            for it in &d.items {
                if let Item::Text(x, y, s, tx, align) = it {
                    self.text((x + o.0, y + o.1), s, *tx, *align, ta);
                }
            }
        }
        tip
    }

    fn plane(&mut self, p: Pose, color: Color, a: f32, paper: bool) {
        if a <= 0.0 {
            return;
        }
        let wing = p.wing();
        if paper {
            self.pen.fill_poly(&wing, fade(self.pen.ink.paper, a));
        }
        self.pen.polyline(&wing, fade(color, a), 1.8);
        self.pen.polyline(&p.place(&KEEL), fade(color, a), 1.8);
        for c in CREASES {
            self.pen.polyline(&p.place(&c), fade(color, a * 0.75), 1.0);
        }
    }

    /// A drafting pen with its tip at `(x, y)`, held up and to the right.
    fn drafting_pen(&mut self, (x, y): P, a: f32) {
        if a <= 0.0 {
            return;
        }
        let (s, c) = (-58.0_f32).to_radians().sin_cos();
        let at = |u: f32, v: f32| (x + u * c - v * s, y + u * s + v * c);
        let body = vec![
            at(0.0, 0.0),
            at(16.0, -3.5),
            at(24.0, -7.0),
            at(200.0, -7.0),
            at(204.0, -4.0),
            at(204.0, 4.0),
            at(200.0, 7.0),
            at(24.0, 7.0),
            at(16.0, 3.5),
            at(0.0, 0.0),
        ];
        let ink = self.pen.ink;
        self.pen.fill_poly(&body, fade(ink.paper, a));
        self.pen.polyline(&body, fade(ink.ink, a), 1.4);
        self.pen.fill_poly(
            &[at(40.0, -7.0), at(52.0, -7.0), at(52.0, 7.0), at(40.0, 7.0)],
            fade(ink.hi, a),
        );
        self.pen
            .polyline(&[at(24.0, -7.0), at(24.0, 7.0)], fade(ink.ink, a), 1.0);
    }
}

/// Draws the film at `t` milliseconds.
pub fn paint(pen: &mut Pen<'_>, t: f32) {
    let mut b = Brush { pen };
    let c = cam(t);

    // The notebook page, which stays behind as the view moves on.
    let page_x = -c;
    if page_x > -800.0 {
        let a = clamp01(t / 250.0);
        b.plot(&page(), 1.0, (page_x, (1.0 - a) * 10.0), a);
        let fold = fold();
        // The plane as drawn, then a ghost of it once it has lifted off.
        let ghost = 1.0 - 0.75 * clamp01((t - LIFT) / 200.0);
        let tip = b.plot(
            &fold,
            ease((t - DRAW0) / (DRAW1 - DRAW0)),
            (page_x, 0.0),
            ghost,
        );
        // The pen comes in, draws, and leaves.
        let first = PAGE_PLANE.wing().first().copied().unwrap_or((0.0, 0.0));
        let last = match fold.items.last() {
            Some(Item::Stroke(p, _)) => p.last().copied().unwrap_or(first),
            _ => first,
        };
        let (at, a) = if t < DRAW0 {
            let e = ease(t / DRAW0);
            ((mix(860.0, first.0, e), mix(-30.0, first.1, e)), e)
        } else if t <= DRAW1 {
            (tip.unwrap_or(first), 1.0)
        } else {
            let e = ease((t - DRAW1) / 400.0);
            (
                (mix(last.0, 980.0, e) + page_x, mix(last.1, -60.0, e)),
                1.0 - e,
            )
        };
        b.drafting_pen(at, a);
    }

    // The timeline under the moments.
    let fin = 1.0 - clamp01((t - FIN) / 400.0);
    let axis = clamp01((t - CRUISE + 200.0) / 300.0) * fin;
    if axis > 0.0 {
        let col = fade(b.pen.ink.ink2, axis);
        b.pen.line(0.0, 492.0, W, 492.0, col, 1.0);
        b.text(
            (W - 6.0, 484.0),
            "TIME · NOT TO SCALE",
            Tx::Label,
            Align::Right,
            axis,
        );
    }
    for (i, m) in MOMENTS.iter().enumerate() {
        let sx = X0 + GAP * i as f32 - c;
        if !(-260.0..=1260.0).contains(&sx) {
            continue;
        }
        // Drawn as it comes in, and never before the plane has lifted off.
        let k = ease(((1150.0 - sx) / 460.0).min((t - LIFT - 100.0) / 400.0));
        let a = clamp01((sx + 170.0) / 230.0) * fin;
        let mut d = D::default();
        (m.draw)(&mut d, t);
        b.plot(&d, k, (sx, 250.0), a);
        let ta = clamp01((k - 0.4) / 0.4) * a;
        if ta > 0.0 {
            b.text((sx, 452.0), m.cap, Tx::Cap, Align::Center, ta);
            let col = fade(b.pen.ink.ink2, ta);
            b.pen.line(sx, 486.0, sx, 498.0, col, 1.0);
            b.text((sx, 516.0), m.year, Tx::Year, Align::Center, ta);
        }
    }

    // The dotted trail, fixed to the world, so it scrolls away with it.
    let trail = 0.8 * (1.0 - clamp01((t - ZOOM0) / 300.0));
    if t > LIFT + 60.0 && trail > 0.0 {
        let mut pts = Vec::new();
        let mut u = LIFT + 60.0;
        while u <= t {
            if let Some((p, _)) = plane(u) {
                pts.push((p.x + cam(u) - c, p.y));
            }
            u += 14.0;
        }
        if let Some((p, _)) = plane(t) {
            pts.push((p.x, p.y));
        }
        let col = fade(b.pen.ink.hi, trail);
        plot::dotted(b.pen, &pts, 1.0, col, 10.0);
    }

    // The plane: ink while it is still the drawing, the accent once it flies.
    if let Some((p, lift)) = plane(t) {
        if let Some(k) = lift {
            let o = (PI * (k * 1.2).min(1.0)).sin();
            let shadow = Pose {
                x: p.x + 10.0 * o,
                y: p.y + 24.0 * o,
                ..p
            };
            let col = fade(b.pen.ink.ink, 0.16 * (1.0 - k));
            b.pen.fill_poly(&shadow.wing(), col);
        }
        let fly = clamp01((t - LIFT) / 180.0);
        let (ink, hi) = (b.pen.ink.ink, b.pen.ink.hi);
        if fly < 1.0 {
            b.plane(p, ink, 1.0 - fly, false);
        }
        b.plane(p, hi, fly, fly > 0.5);
    }

    // The name on the wings, then the line under them.
    let na = clamp01((t - NAME0) / 300.0);
    if na > 0.0 {
        let ink = b.pen.ink.ink;
        b.haloed((500.0, 300.0 + 10.0 * (1.0 - na)), "SKETCH", 112.0, ink, na);
    }
    let ga = clamp01((t - TAG0) / 300.0);
    if ga > 0.0 {
        let ink = b.pen.ink.ink;
        b.haloed(
            (500.0, 500.0 + 8.0 * (1.0 - ga)),
            "Draw your own operating system!",
            36.0,
            ink,
            ga,
        );
        let u = ease((t - TAG0 - 150.0) / 400.0);
        if u > 0.0 {
            let col = b.pen.ink.hi;
            let line: Vec<P> = (0..=12)
                .map(|i| {
                    let k = i as f32 / 12.0 * u;
                    (mix(300.0, 700.0, k), 514.0 + 3.0 * (k * 3.0).sin())
                })
                .collect();
            b.pen.polyline(&line, col, 2.4);
        }
    }
}

/// The film's canvas, filling the window; its paper fades away with it.
pub struct Film {
    pub t: f32,
    pub ink: Ink,
}

impl<Message> canvas::Program<Message> for Film {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = pen::frame(renderer, bounds);
        let drawn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // At the end a pen line wipes the film away, left to right, and
            // the first sheet is there behind it.
            let k = ease((self.t - HAND) / (TOTAL - HAND));
            let x0 = bounds.width * k;
            let rest = Rectangle {
                x: x0,
                y: 0.0,
                width: bounds.width - x0,
                height: bounds.height,
            };
            frame.with_clip(rest, |f| {
                f.fill_rectangle(Point::ORIGIN, bounds.size(), self.ink.paper);
                let mut pen = Pen::new(f, self.ink, Fit::new(bounds.size(), W, H));
                paint(&mut pen, self.t);
            });
            if k > 0.0 && k < 1.0 {
                let mut pen = Pen::new(
                    &mut frame,
                    self.ink,
                    Fit {
                        scale: 1.0,
                        origin: iced::Vector::ZERO,
                    },
                );
                pen.line(x0, 0.0, x0, bounds.height, self.ink.hi, 2.0);
            }
        }));
        if drawn.is_err() {
            return Vec::new();
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_solids_have_their_edges() {
        let edges: Vec<usize> = solids().iter().map(|s| s.e.len()).collect();
        assert_eq!(edges, [6, 12, 12, 30, 30]);
    }

    #[test]
    fn every_key_frame_is_named_and_in_the_film() {
        let names = [
            "page",
            "lift",
            "plato",
            "newton",
            "einstein",
            "eniac",
            "transformer",
            "sketch",
            "handoff",
        ];
        for n in names {
            let k = Key::from_name(n).unwrap();
            assert!((0.0..TOTAL).contains(&k.ms()), "{n}");
        }
        assert_eq!(Key::from_name("plato"), Some(Key::Moment(0)));
        assert_eq!(Key::from_name("nope"), None);
        // Each moment is in the middle of the view at its key frame.
        for i in 0..MOMENTS.len() {
            let sx = X0 + GAP * i as f32 - cam(centred(i));
            assert!((sx - 500.0).abs() < 0.5, "{i}: {sx}");
        }
    }

    #[test]
    fn the_plane_lifts_off_cruises_and_fills_the_view() {
        assert!(plane(LIFT - 1.0).is_none());
        let (p, lift) = plane(LIFT).unwrap();
        assert!(lift.is_some());
        assert!((p.x - PAGE_PLANE.x).abs() < 0.5 && (p.s - BIG).abs() < 1e-3);
        // The lift ends where cruising starts, at flying size.
        let (end, _) = plane(CRUISE - 0.01).unwrap();
        let start = cruise(CRUISE);
        assert!((end.x - start.x).abs() < 1.0 && (end.y - start.y).abs() < 1.0);
        assert!((end.s - SFLY).abs() < 0.05);
        let (last, _) = plane(TOTAL).unwrap();
        assert_eq!(
            last,
            Pose {
                x: 500.0,
                y: 262.0,
                a: 0.0,
                s: ZOOM
            }
        );
        // No jumps anywhere along the way.
        let mut prev = plane(LIFT).unwrap().0;
        let mut t = LIFT + 5.0;
        while t <= TOTAL {
            let (p, _) = plane(t).unwrap();
            assert!(
                (p.x - prev.x).hypot(p.y - prev.y) < 30.0,
                "jump at {t}: {prev:?} -> {p:?}"
            );
            prev = p;
            t += 5.0;
        }
    }

    #[test]
    fn the_film_is_short() {
        const { assert!(TOTAL <= 8000.0) };
        assert!(cam(TOTAL).is_finite());
    }
}
