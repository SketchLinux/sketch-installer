//! The opening film: a pen draws a paper plane, which then flies ahead
//! through seven eras of computing, each drawn as the plane arrives. At the
//! end the view zooms onto the plane and the name is written on its wings.
//! The install sheet plays the same eras, one per step.

use iced::mouse;
use iced::widget::canvas::{self, Geometry};
use iced::{Rectangle, Renderer, Theme};
use sketch_draw::pen::{self, Align, Fit, Ink, Pen};

use super::plot::{self, Drawing, Fill, Letter, Line, P, Plot, Shape, ease, fade, quad};

/// The stage is drawn in 1000 × 540 units.
pub const W: f32 = 1000.0;
pub const H: f32 = 540.0;

pub const PROLOGUE: f32 = 5200.0;
pub const SCENE: f32 = 5600.0;
pub const END: f32 = 6200.0;
pub const TOTAL: f32 = PROLOGUE + 7.0 * SCENE + END;
const ERASE: f32 = 450.0;
/// The plane of the opening drawing, larger than its flying size.
pub const BIG: f32 = 4.4;
pub const ZOOM: f32 = 8.6;

pub struct Scene {
    pub title: &'static str,
    pub sub: &'static str,
    pub notes: [&'static str; 2],
    pub era: &'static str,
    pub scale: &'static str,
    pub guide: P,
    pub icon: &'static str,
    draw: fn(&mut Drawing),
}

pub const SCENES: [Scene; 7] = [
    Scene {
        title: "CALCULATION",
        sub: "1946 · Rooms of vacuum tubes compute ballistics tables",
        notes: [
            "Programs are wired by hand on plugboards.",
            "One machine fills a room and draws 150 kW.",
        ],
        era: "1946",
        scale: "1 : 40",
        guide: (905.0, 150.0),
        icon: "tube",
        draw: calculation,
    },
    Scene {
        title: "INTEGRATION",
        sub: "1971 · A whole processor on one chip of silicon",
        notes: [
            "The computer shrinks from a room to a die.",
            "Thousands of transistors, made at once.",
        ],
        era: "1971",
        scale: "20 : 1",
        guide: (870.0, 310.0),
        icon: "chip",
        draw: integration,
    },
    Scene {
        title: "PERSONAL",
        sub: "1981 · A computer on every desk",
        notes: [
            "One person, one machine, one prompt.",
            "Software becomes something you buy and own.",
        ],
        era: "1981",
        scale: "1 : 5",
        guide: (870.0, 190.0),
        icon: "desk",
        draw: personal,
    },
    Scene {
        title: "CONNECTED",
        sub: "1991 · The web links the machines together",
        notes: [
            "Every computer becomes a door to the others.",
            "Packets cross the world in milliseconds.",
        ],
        era: "1991",
        scale: "1 : 10⁸",
        guide: (860.0, 420.0),
        icon: "net",
        draw: connected,
    },
    Scene {
        title: "MOBILE",
        sub: "2007 · The computer moves into every pocket",
        notes: [
            "Touch replaces the keyboard and the mouse.",
            "Always on, always connected, always with you.",
        ],
        era: "2007",
        scale: "2 : 1",
        guide: (880.0, 330.0),
        icon: "pocket",
        draw: mobile,
    },
    Scene {
        title: "LEARNED",
        sub: "2017 · Models learn their behaviour from data",
        notes: [
            "Attention lets a model weigh every word against every other.",
            "Programs are trained, not only written.",
        ],
        era: "2017",
        scale: "1 : 1",
        guide: (930.0, 190.0),
        icon: "model",
        draw: learned,
    },
    Scene {
        title: "AGENTS",
        sub: "2025 · Software that acts on the computer, and asks first",
        notes: [
            "The agent plans, acts, checks, and plans again.",
            "Nothing happens on your machine until you approve it.",
        ],
        era: "2025",
        scale: "1 : 1",
        guide: (930.0, 470.0),
        icon: "agent",
        draw: agents,
    },
];

pub fn scene(i: usize) -> &'static Scene {
    let [.., last] = &SCENES;
    SCENES.get(i).unwrap_or(last)
}

fn calculation(d: &mut Drawing) {
    for c in 0..3 {
        let x = 170.0 + c as f32 * 230.0;
        d.r(x, 70.0, 190.0, 330.0, Line::Ink, 0.0);
        d.l(x, 110.0, x + 190.0, 110.0, Line::Ink);
        d.t(
            x + 10.0,
            98.0,
            format!("PANEL {}", c + 1),
            Letter::Dim,
            Align::Left,
        );
        for r in 0..5 {
            for k in 0..6 {
                let cx = x + 22.0 + k as f32 * 29.0;
                let cy = 140.0 + r as f32 * 46.0;
                let hot = c == 1 && r == 2 && k == 3;
                d.r(
                    cx - 8.0,
                    cy - 14.0,
                    16.0,
                    26.0,
                    if hot { Line::Hi } else { Line::Ink },
                    8.0,
                );
                if hot {
                    d.fill_rect(cx - 4.0, cy - 8.0, 8.0, 14.0, Fill::Hi, 4.0);
                }
            }
        }
    }
    d.stroke(
        plot::cubic(
            (360.0, 330.0),
            (390.0, 440.0),
            (450.0, 440.0),
            (400.0, 360.0),
        ),
        Line::Thin,
    );
    d.stroke(
        plot::cubic(
            (590.0, 300.0),
            (620.0, 450.0),
            (700.0, 420.0),
            (630.0, 330.0),
        ),
        Line::Thin,
    );
    d.stroke(
        plot::cubic(
            (300.0, 250.0),
            (330.0, 470.0),
            (560.0, 470.0),
            (520.0, 250.0),
        ),
        Line::Thin,
    );
    d.r(720.0, 430.0, 210.0, 80.0, Line::Ink, 0.0);
    for r in 0..4 {
        for k in 0..18 {
            if (r * 7 + k * 3) % 5 < 2 {
                d.fill_rect(
                    732.0 + k as f32 * 10.5,
                    442.0 + r as f32 * 16.0,
                    5.0,
                    9.0,
                    Fill::Ink,
                    0.0,
                );
            }
        }
    }
    d.t(
        720.0,
        528.0,
        "PUNCHED CARD · 80 COLUMNS",
        Letter::Dim,
        Align::Left,
    );
    d.dim_v(130.0, 70.0, 400.0, "2.4 m");
    d.callout("1", 527.0, 233.0, 560.0, 30.0);
    d.t(
        580.0,
        35.0,
        "ONE OF 17 468 VACUUM TUBES",
        Letter::Dim,
        Align::Left,
    );
}

fn integration(d: &mut Drawing) {
    d.r(350.0, 120.0, 300.0, 300.0, Line::Ink, 0.0);
    for i in 0..12 {
        let x = 370.0 + i as f32 * 23.6;
        let y = 140.0 + i as f32 * 23.6;
        d.l(x, 120.0, x, 92.0, Line::Ink);
        d.l(x, 420.0, x, 448.0, Line::Ink);
        d.l(350.0, y, 322.0, y, Line::Ink);
        d.l(650.0, y, 678.0, y, Line::Ink);
    }
    d.r(410.0, 180.0, 180.0, 180.0, Line::Ink, 0.0);
    for r in 0..6 {
        for k in 0..6 {
            let (x, y) = (416.0 + k as f32 * 29.0, 186.0 + r as f32 * 29.0);
            if r == 2 && k == 4 {
                d.r(x, y, 25.0, 25.0, Line::Hi, 0.0);
            } else if (r * 5 + k * 3) % 4 == 0 {
                d.hatch(x, y, 25.0, 25.0);
            } else {
                d.r(x, y, 25.0, 25.0, Line::Thin, 0.0);
            }
        }
    }
    d.dim_h(350.0, 650.0, 480.0, "12 mm");
    d.callout("2", 547.0, 259.0, 760.0, 170.0);
    d.t(
        780.0,
        175.0,
        "≈ 2 300 TRANSISTORS",
        Letter::Dim,
        Align::Left,
    );
    d.t(780.0, 195.0, "4-BIT · 740 kHz", Letter::Dim, Align::Left);
}

fn personal(d: &mut Drawing) {
    d.r(270.0, 60.0, 340.0, 250.0, Line::Ink, 10.0);
    d.r(300.0, 88.0, 280.0, 190.0, Line::Ink, 18.0);
    d.r(410.0, 310.0, 60.0, 26.0, Line::Ink, 0.0);
    d.l(360.0, 336.0, 520.0, 336.0, Line::Ink);
    d.r(220.0, 380.0, 440.0, 90.0, Line::Ink, 6.0);
    for r in 0..3 {
        for k in 0..14 {
            let x = 236.0 + k as f32 * 29.5 + (r % 2) as f32 * 8.0;
            d.r(x, 394.0 + r as f32 * 23.0, 22.0, 17.0, Line::Thin, 2.0);
        }
    }
    d.r(720.0, 330.0, 130.0, 130.0, Line::Ink, 0.0);
    d.r(750.0, 330.0, 70.0, 42.0, Line::Ink, 0.0);
    d.fill_rect(790.0, 338.0, 16.0, 26.0, Fill::Ink, 0.0);
    d.c(785.0, 420.0, 16.0, Line::Ink);
    d.t(320.0, 130.0, "READY.", Letter::Mono, Align::Left);
    d.t(320.0, 155.0, "> RUN", Letter::Mono, Align::Left);
    d.anims.push(plot::Anim::Blink {
        x: 375.0,
        y: 166.0,
        w: 12.0,
        h: 18.0,
        delay: 1200.0,
    });
    d.dim_h(270.0, 610.0, 40.0, "40 COLUMNS");
    d.t(
        720.0,
        485.0,
        "5¼-INCH DISK · 160 KB",
        Letter::Dim,
        Align::Left,
    );
}

fn connected(d: &mut Drawing) {
    let (cx, cy, r) = (500.0, 280.0, 190.0);
    d.c(cx, cy, r, Line::Ink);
    for rx in [70.0, 140.0] {
        d.stroke(plot::ellipse_pts(cx, cy, rx, r), Line::Thin);
    }
    for dy in [-120.0f32, -60.0, 0.0, 60.0, 120.0] {
        let w = (r * r - dy * dy).sqrt();
        d.l(cx - w, cy + dy, cx + w, cy + dy, Line::Thin);
    }
    let nodes: [P; 7] = [
        (380.0, 170.0),
        (610.0, 150.0),
        (660.0, 300.0),
        (560.0, 410.0),
        (400.0, 380.0),
        (320.0, 280.0),
        (500.0, 250.0),
    ];
    let links = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 4),
        (4, 5),
        (5, 0),
        (0, 6),
        (6, 2),
        (6, 4),
        (1, 6),
    ];
    for (i, (a, b)) in links.iter().enumerate() {
        let (Some(&(x1, y1)), Some(&(x2, y2))) = (nodes.get(*a), nodes.get(*b)) else {
            continue;
        };
        let m = (
            (x1 + x2) / 2.0 + (y2 - y1) * 0.18,
            (y1 + y2) / 2.0 - (x2 - x1) * 0.18,
        );
        let path = quad((x1, y1), m, (x2, y2));
        d.stroke(path.clone(), Line::Ink);
        d.anims.push(plot::Anim::Along {
            pts: path,
            dur: 1500.0 + (i % 3) as f32 * 300.0,
            delay: 1500.0 + i as f32 * 180.0,
            repeat: true,
            shape: Shape::Dot(4.5),
        });
    }
    for (i, &(x, y)) in nodes.iter().enumerate() {
        d.c(x, y, 9.0, if i == 6 { Line::Hi } else { Line::Ink });
        d.fill_circle(x, y, 3.5, Fill::Ink);
    }
    d.t(760.0, 140.0, "HTTP/0.9 · 1991", Letter::Dim, Align::Left);
    d.t(
        760.0,
        160.0,
        "1 SERVER → 10⁹ HOSTS",
        Letter::Dim,
        Align::Left,
    );
    d.callout("3", 500.0, 250.0, 740.0, 230.0);
    d.t(
        760.0,
        235.0,
        "A NODE IS ANY COMPUTER",
        Letter::Dim,
        Align::Left,
    );
}

fn mobile(d: &mut Drawing) {
    d.r(400.0, 50.0, 200.0, 420.0, Line::Ink, 28.0);
    d.r(414.0, 100.0, 172.0, 312.0, Line::Ink, 4.0);
    d.l(470.0, 75.0, 530.0, 75.0, Line::Ink);
    d.c(500.0, 440.0, 15.0, Line::Ink);
    for r in 0..5 {
        for k in 0..4 {
            let hot = r == 2 && k == 1;
            d.r(
                425.0 + k as f32 * 41.0,
                115.0 + r as f32 * 55.0,
                30.0,
                30.0,
                if hot { Line::Hi } else { Line::Ink },
                8.0,
            );
        }
    }
    d.dim_v(360.0, 50.0, 470.0, "115 mm");
    d.dim_h(400.0, 600.0, 505.0, "61 mm");
    d.anims.push(plot::Anim::Ripple {
        cx: 481.0,
        cy: 240.0,
        delay: 1500.0,
    });
    d.callout("4", 481.0, 240.0, 720.0, 200.0);
    d.t(
        740.0,
        205.0,
        "ONE FINGER, ONE TAP",
        Letter::Dim,
        Align::Left,
    );
    d.t(
        740.0,
        225.0,
        "MULTI-TOUCH · 163 PPI",
        Letter::Dim,
        Align::Left,
    );
}

fn learned(d: &mut Drawing) {
    let layers: [(f32, usize); 4] = [(200.0, 5), (380.0, 7), (560.0, 7), (740.0, 4)];
    let pts: Vec<Vec<P>> = layers
        .iter()
        .map(|&(x, n)| {
            (0..n)
                .map(|i| (x, 280.0 + (i as f32 - (n as f32 - 1.0) / 2.0) * 56.0))
                .collect()
        })
        .collect();
    for pair in pts.windows(2) {
        if let [a, b] = pair {
            for p in a {
                for q in b {
                    d.l(p.0, p.1, q.0, q.1, Line::Thin);
                }
            }
        }
    }
    let pick = |l: usize, i: usize| {
        pts.get(l)
            .and_then(|v| v.get(i))
            .copied()
            .unwrap_or((0.0, 0.0))
    };
    let route = vec![pick(0, 1), pick(1, 4), pick(2, 2), pick(3, 2)];
    d.stroke(route.clone(), Line::HiBold);
    for p in pts.iter().flatten() {
        d.papered(plot::circle_pts(p.0, p.1, 13.0), Line::Ink);
    }
    for p in &route {
        d.fill_circle(p.0, p.1, 6.0, Fill::Hi);
    }
    for (i, s) in ["INPUT", "ATTENTION", "ATTENTION", "OUTPUT"]
        .iter()
        .enumerate()
    {
        let x = layers.get(i).map_or(0.0, |l| l.0);
        d.t(x, 500.0, *s, Letter::Dim, Align::Center);
    }
    d.t(860.0, 290.0, "→ next word", Letter::Mono, Align::Left);
    for (y, w) in [
        (175.0, "\"the"),
        (232.0, "machine"),
        (289.0, "now"),
        (346.0, "works"),
        (403.0, "...\""),
    ] {
        d.t(70.0, y, w, Letter::Mono, Align::Left);
    }
}

fn agents(d: &mut Drawing) {
    d.r(110.0, 80.0, 470.0, 330.0, Line::Ink, 6.0);
    d.l(110.0, 112.0, 580.0, 112.0, Line::Ink);
    for x in [130.0, 148.0, 166.0] {
        d.c(x, 96.0, 5.0, Line::Ink);
    }
    d.t(
        345.0,
        101.0,
        "backup · settings",
        Letter::Dim,
        Align::Center,
    );
    for r in 0..4 {
        let y = 140.0 + r as f32 * 52.0;
        d.r(
            140.0,
            y,
            300.0,
            36.0,
            if r == 2 { Line::Hi } else { Line::Thin },
            3.0,
        );
        d.l(
            156.0,
            y + 18.0,
            156.0 + 90.0 + r as f32 * 30.0,
            y + 18.0,
            Line::Thin,
        );
    }
    d.r(460.0, 348.0, 96.0, 36.0, Line::Ink, 3.0);
    d.t(508.0, 371.0, "APPLY", Letter::Plain, Align::Center);
    // The approval pill.
    d.r(170.0, 440.0, 320.0, 46.0, Line::Hi, 23.0);
    d.fill_circle(198.0, 463.0, 8.0, Fill::Hi);
    d.t(
        218.0,
        468.0,
        "AGENT · WAITING FOR YOU",
        Letter::Hi,
        Align::Left,
    );
    d.t(470.0, 468.0, "14:59", Letter::MonoHi, Align::Right);
    // The loop: a clockwise ring through three stations.
    let (cx, cy, rr) = (770.0f32, 255.0f32, 112.0f32);
    let ring = plot::circle_pts(cx, cy, rr);
    d.stroke(ring.clone(), Line::Ink);
    let at = |deg: f32| {
        (
            cx + rr * deg.to_radians().sin(),
            cy - rr * deg.to_radians().cos(),
        )
    };
    for deg in [60.0f32, 180.0, 300.0] {
        let (x, y) = at(deg);
        let (tx, ty) = (deg.to_radians().cos(), deg.to_radians().sin());
        let b = (x - tx * 11.0 - ty * 6.0, y - ty * 11.0 + tx * 6.0);
        let c = (b.0 + ty * 12.0, b.1 - tx * 12.0);
        d.fill(vec![(x, y), b, c], Fill::Ink);
    }
    for (s, deg) in [("PLAN", 0.0), ("ACT", 120.0), ("CHECK", 240.0)] {
        let (x, y) = at(deg);
        d.papered(plot::circle_pts(x, y, 30.0), Line::Ink);
        d.t(x, y + 5.0, s, Letter::Plain, Align::Center);
    }
    d.t(cx, cy + 5.0, "LOOP", Letter::Dim, Align::Center);
    // The cursor drives itself; a token goes round the loop.
    let mut track = plot::cubic(
        (640.0, 480.0),
        (560.0, 400.0),
        (470.0, 260.0),
        (420.0, 262.0),
    );
    track.extend(plot::cubic(
        (420.0, 262.0),
        (370.0, 264.0),
        (520.0, 330.0),
        (508.0, 366.0),
    ));
    d.dashed(track.clone(), Line::Thin);
    d.anims.push(plot::Anim::Along {
        pts: track,
        dur: 2600.0,
        delay: 1600.0,
        repeat: false,
        shape: Shape::Cursor,
    });
    d.anims.push(plot::Anim::Along {
        pts: ring,
        dur: 2400.0,
        delay: 1200.0,
        repeat: true,
        shape: Shape::Dot(6.0),
    });
}

/// The opening drawing: the plane, before it flies.
fn fold(d: &mut Drawing) {
    let (cx, cy) = (500.0, 262.0);
    let k = BIG;
    let tr = |v: &[P]| -> Vec<P> { v.iter().map(|&(x, y)| (cx + x * k, cy + y * k)).collect() };
    let mut wing = tr(&WING);
    if let Some(&f) = wing.first() {
        wing.push(f);
    }
    d.papered(wing, Line::Ink);
    d.stroke(tr(&KEEL), Line::Ink);
    for c in CREASES {
        d.stroke(tr(&c), Line::Thin);
    }
    d.dim_h(
        cx - 30.0 * k,
        cx + 34.0 * k,
        cy + 20.0 * k + 42.0,
        "A4 · 210 × 297 mm",
    );
    d.callout("1", cx + 4.0 * k, cy - 3.3 * k, 760.0, 120.0);
    d.t(780.0, 125.0, "FOLD, THEN CREASE", Letter::Dim, Align::Left);
    d.callout("2", cx - 22.0 * k, cy - 15.0 * k, 250.0, 110.0);
    d.t(230.0, 80.0, "THE WINGS", Letter::Dim, Align::Right);
}

fn finale(d: &mut Drawing, installed: bool) {
    if installed {
        d.t(
            452.0,
            262.0,
            "INSTALLED",
            Letter::Big {
                size: 92.0,
                hi: false,
            },
            Align::Center,
        );
        d.t(
            452.0,
            318.0,
            "S K E T C H   L I N U X",
            Letter::Big {
                size: 30.0,
                hi: true,
            },
            Align::Center,
        );
    } else {
        d.t(
            452.0,
            262.0,
            "SKETCH",
            Letter::Big {
                size: 104.0,
                hi: false,
            },
            Align::Center,
        );
        d.t(
            452.0,
            318.0,
            "L  I  N  U  X",
            Letter::Big {
                size: 38.0,
                hi: true,
            },
            Align::Center,
        );
    }
}

/// Seen from above, nose to the right: two wings meeting on the keel, with
/// the creases of the folds.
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
    pub const START: Pose = Pose {
        x: 500.0,
        y: 262.0,
        a: 0.0,
        s: BIG,
    };
}

/// A flight along a gentle arc, banking with the curve.
#[derive(Debug, Clone, Copy)]
pub struct Flight {
    pub start: f32,
    pub dur: f32,
    pub from: Pose,
    pub to: Pose,
    ctrl: P,
    end_angle: Option<f32>,
}

impl Flight {
    pub fn new(
        start: f32,
        dur: f32,
        from: Pose,
        to: (f32, f32, f32),
        arc: f32,
        end_angle: Option<f32>,
    ) -> Self {
        let (dx, dy) = (to.0 - from.x, to.1 - from.y);
        let ctrl = (
            (from.x + to.0) / 2.0 - dy * arc,
            (from.y + to.1) / 2.0 + dx * arc,
        );
        let mut f = Self {
            start,
            dur,
            from,
            to: Pose {
                x: to.0,
                y: to.1,
                a: 0.0,
                s: to.2,
            },
            ctrl,
            end_angle,
        };
        f.to.a = end_angle.unwrap_or_else(|| f.heading(1.0));
        f
    }

    fn heading(&self, t: f32) -> f32 {
        let tx =
            2.0 * (1.0 - t) * (self.ctrl.0 - self.from.x) + 2.0 * t * (self.to.x - self.ctrl.0);
        let ty =
            2.0 * (1.0 - t) * (self.ctrl.1 - self.from.y) + 2.0 * t * (self.to.y - self.ctrl.1);
        let mut a = ty.atan2(tx).to_degrees();
        while a - self.from.a > 180.0 {
            a -= 360.0;
        }
        while a - self.from.a < -180.0 {
            a += 360.0;
        }
        a
    }

    pub fn path(&self) -> Vec<P> {
        quad(
            (self.from.x, self.from.y),
            self.ctrl,
            (self.to.x, self.to.y),
        )
    }

    /// How far along the flight is at `t`, eased.
    pub fn progress(&self, t: f32) -> f32 {
        ease((t - self.start) / self.dur)
    }

    pub fn pose(&self, t: f32) -> Pose {
        let e = self.progress(t);
        if e <= 0.0 {
            return self.from;
        }
        if e >= 1.0 {
            return self.to;
        }
        let (x, y) = plot::point_along(&self.path(), e);
        let mut a = self.heading(e);
        if let Some(end) = self.end_angle {
            let k = ((e - 0.85) / 0.15).clamp(0.0, 1.0);
            a += (end - a) * k;
        }
        Pose {
            x,
            y,
            a,
            s: self.from.s + (self.to.s - self.from.s) * e,
        }
    }
}

/// What the stage shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Content {
    Fold,
    Scene(usize),
    Finale { installed: bool },
}

impl Content {
    fn drawing(self) -> Drawing {
        let mut d = Drawing::default();
        match self {
            Content::Fold => fold(&mut d),
            Content::Scene(i) => (scene(i).draw)(&mut d),
            Content::Finale { installed } => finale(&mut d, installed),
        }
        d
    }
}

#[derive(Debug, Clone)]
pub struct Layer {
    pub content: Content,
    pub plot: Plot,
    /// The dotted trail of a flight, revealed to the given fraction.
    pub trail: Option<(Flight, f32)>,
}

#[derive(Debug, Clone, Default)]
pub struct Frame {
    pub layers: Vec<Layer>,
    pub plane: Option<Pose>,
}

/// Which part of the opening film plays at a moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    Prologue,
    Scene(usize),
    Finale,
    Done,
}

pub fn phase(t: f32) -> Phase {
    if t < PROLOGUE {
        Phase::Prologue
    } else if t < PROLOGUE + 7.0 * SCENE {
        Phase::Scene(((t - PROLOGUE) / SCENE) as usize)
    } else if t < TOTAL {
        Phase::Finale
    } else {
        Phase::Done
    }
}

fn scene_flight(i: usize) -> Flight {
    let mut from = Pose::START;
    let mut f = Flight::new(
        PROLOGUE,
        1900.0,
        from,
        (scene(0).guide.0, scene(0).guide.1, 1.0),
        0.22,
        None,
    );
    for k in 1..=i {
        from = f.to;
        let g = scene(k).guide;
        let arc = if k % 2 == 1 { -0.22 } else { 0.22 };
        f = Flight::new(
            PROLOGUE + k as f32 * SCENE,
            1500.0,
            from,
            (g.0, g.1, 1.0),
            arc,
            None,
        );
    }
    f
}

fn erase(local: f32, length: f32) -> (f32, f32) {
    let k = ((local - (length - ERASE)) / ERASE).clamp(0.0, 1.0);
    (1.0 - k, -6.0 * k)
}

/// The film at `t` milliseconds.
pub fn film_frame(t: f32) -> Frame {
    match phase(t) {
        Phase::Prologue => {
            let (alpha, dy) = erase(t + 50.0, PROLOGUE);
            Frame {
                layers: vec![Layer {
                    content: Content::Fold,
                    plot: Plot {
                        t,
                        total: 2400.0,
                        alpha,
                        dy,
                    },
                    trail: None,
                }],
                plane: (t > PROLOGUE - 500.0).then_some(Pose::START),
            }
        }
        Phase::Scene(i) => {
            let start = PROLOGUE + i as f32 * SCENE;
            let local = t - start;
            let (alpha, dy) = erase(local, SCENE);
            let f = scene_flight(i);
            Frame {
                layers: vec![Layer {
                    content: Content::Scene(i),
                    plot: Plot {
                        t: local,
                        total: 2300.0,
                        alpha,
                        dy,
                    },
                    trail: Some((f, f.progress(t))),
                }],
                plane: Some(f.pose(t)),
            }
        }
        Phase::Finale | Phase::Done => {
            finale_frame(t - (PROLOGUE + 7.0 * SCENE), scene_flight(6).to, false)
        }
    }
}

/// The finale, `local` milliseconds after it starts, from the plane's pose.
pub fn finale_frame(local: f32, from: Pose, installed: bool) -> Frame {
    let f = Flight::new(0.0, 1700.0, from, (470.0, 262.0, 1.0), 0.3, Some(0.0));
    let mut plane = f.pose(local);
    let z = ease((local - 1700.0) / 1500.0);
    if z > 0.0 {
        plane.s = 1.0 + (ZOOM - 1.0) * z;
    }
    let mut layers = vec![Layer {
        content: Content::Finale { installed },
        plot: Plot {
            t: local - 3200.0,
            total: 900.0,
            alpha: 1.0,
            dy: 0.0,
        },
        trail: None,
    }];
    if local < 1700.0 {
        layers.push(Layer {
            content: Content::Finale { installed },
            plot: Plot {
                t: -1.0,
                total: 1.0,
                alpha: 0.0,
                dy: 0.0,
            },
            trail: Some((f, f.progress(local))),
        });
    }
    Frame {
        layers,
        plane: Some(plane),
    }
}

/// A finished scene with the plane at its guide (for stills and review).
pub fn still(content: Content) -> Frame {
    let plane = match content {
        Content::Fold => None,
        Content::Scene(i) => Some(Pose {
            x: scene(i).guide.0,
            y: scene(i).guide.1,
            a: -18.0,
            s: 1.0,
        }),
        Content::Finale { .. } => Some(Pose {
            x: 470.0,
            y: 262.0,
            a: 0.0,
            s: ZOOM,
        }),
    };
    Frame {
        layers: vec![Layer {
            content,
            plot: Plot::done(),
            trail: None,
        }],
        plane,
    }
}

/// The plane: paper wings with an accent outline.
pub fn draw_plane(pen: &mut Pen<'_>, p: Pose, alpha: f32) {
    let (sin, cos) = p.a.to_radians().sin_cos();
    let tr = |v: &[P]| -> Vec<P> {
        v.iter()
            .map(|&(x, y)| {
                (
                    p.x + (x * cos - y * sin) * p.s,
                    p.y + (x * sin + y * cos) * p.s,
                )
            })
            .collect()
    };
    let hi = fade(pen.ink.hi, alpha);
    let mut wing = tr(&WING);
    pen.fill_poly(&wing, fade(pen.ink.paper, alpha));
    if let Some(&f) = wing.first() {
        wing.push(f);
    }
    pen.polyline(&wing, hi, 1.6);
    let keel = tr(&KEEL);
    pen.polyline(&keel, hi, 1.6);
    for c in CREASES {
        pen.polyline(&tr(&c), fade(hi, 0.75), 1.0);
    }
}

pub fn draw_frame(pen: &mut Pen<'_>, f: &Frame) {
    for l in &f.layers {
        let d = l.content.drawing();
        plot::render(pen, &d, l.plot);
        if let Some((flight, k)) = &l.trail
            && *k > 0.0
        {
            let c = fade(
                pen.ink.hi,
                0.8 * if l.plot.alpha > 0.0 {
                    l.plot.alpha
                } else {
                    1.0
                },
            );
            plot::dotted(pen, &flight.path(), *k, c, 9.0);
        }
    }
    if let Some(p) = f.plane {
        draw_plane(pen, p, 1.0);
    }
}

/// The stage canvas.
pub struct Stage {
    pub frame: Frame,
    pub ink: Ink,
}

impl<Message> canvas::Program<Message> for Stage {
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
            let mut pen = Pen::new(&mut frame, self.ink, Fit::new(bounds.size(), W, H));
            draw_frame(&mut pen, &self.frame);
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
    fn the_film_runs_through_every_scene_and_ends() {
        assert_eq!(phase(0.0), Phase::Prologue);
        assert_eq!(phase(PROLOGUE + 0.5 * SCENE), Phase::Scene(0));
        assert_eq!(phase(PROLOGUE + 6.5 * SCENE), Phase::Scene(6));
        assert_eq!(phase(TOTAL - 1.0), Phase::Finale);
        assert_eq!(phase(TOTAL), Phase::Done);
        // The plane arrives at each scene's guide.
        for i in 0..7 {
            let p = film_frame(PROLOGUE + i as f32 * SCENE + 3000.0)
                .plane
                .unwrap();
            assert!((p.x - scene(i).guide.0).abs() < 0.5 && (p.y - scene(i).guide.1).abs() < 0.5);
            assert!((p.s - 1.0).abs() < 1e-3);
        }
        let end = film_frame(TOTAL - 10.0).plane.unwrap();
        assert!((end.s - ZOOM).abs() < 1e-3 && end.a.abs() < 1e-3);
    }
}
