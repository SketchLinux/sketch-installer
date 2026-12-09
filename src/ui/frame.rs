//! The drawing sheet around every screen: the zone border (1–6, A–D), the
//! sheet rail on the left, and at the bottom the projection symbol, the
//! notes and the title block. The lines and the lettering of the bottom are
//! drawn on a canvas behind the widgets; the widgets sit in the gaps.

use iced::mouse;
use iced::widget::canvas::{self, Geometry};
use iced::{Rectangle, Renderer, Theme, Vector};
use sketch_draw::pen::{self, Align, FIG, Fit, LETTER, LETTER_BOLD, Pen};

use super::plot::{self, P, cubic, ellipse_pts, rect_pts};
use super::style::Colors;

pub const PAD_X: f32 = 16.0;
pub const PAD_Y: f32 = 14.0;
pub const ZONE: f32 = 22.0;
pub const RAIL: f32 = 92.0;
pub const BOTTOM: f32 = 112.0;
const PROJ: f32 = 250.0;

/// What the bottom of the sheet says.
#[derive(Debug, Clone, Default)]
pub struct Block {
    pub title: String,
    pub sheet: String,
    pub k1: String,
    pub v1: String,
    pub scale: String,
    pub units: String,
    pub notes: Vec<String>,
}

pub struct Sheet {
    pub c: Colors,
    pub block: Block,
}

fn fit1() -> Fit {
    Fit {
        scale: 1.0,
        origin: Vector::ZERO,
    }
}

impl<Message> canvas::Program<Message> for Sheet {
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
        let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut p = Pen::new(&mut frame, self.c.pen, fit1());
            p.paper(bounds.size());
            self.sheet(&mut p, bounds.width, bounds.height);
        }));
        if ok.is_err() {
            return Vec::new();
        }
        vec![frame.into_geometry()]
    }
}

impl Sheet {
    fn sheet(&self, p: &mut Pen<'_>, w: f32, h: f32) {
        let c = self.c;
        let ink = c.ink;
        let lw = super::style::LINE;
        let (x0, y0, x1, y1) = (PAD_X, PAD_Y, w - PAD_X, h - PAD_Y);
        // The outer border and the frame inside the zone strips.
        p.rect(x0, y0, x1 - x0, y1 - y0, ink, lw);
        let (fx0, fy0, fx1, fy1) = (x0 + ZONE, y0 + ZONE, x1 - ZONE, y1 - ZONE);
        p.rect(fx0, fy0, fx1 - fx0, fy1 - fy0, ink, lw);
        // Zones 1–6 along the top and bottom, A–D down the sides.
        for i in 0..6 {
            let zw = (fx1 - fx0) / 6.0;
            let x = fx0 + zw * i as f32;
            if i > 0 {
                p.line(x, y0, x, fy0, ink, lw);
                p.line(x, fy1, x, y1, ink, lw);
            }
            let n = (i + 1).to_string();
            p.text(
                x + zw / 2.0,
                y0 + 16.0,
                n.clone(),
                13.0,
                LETTER,
                ink,
                Align::Center,
            );
            p.text(x + zw / 2.0, y1 - 6.0, n, 13.0, LETTER, ink, Align::Center);
        }
        for (i, l) in ["A", "B", "C", "D"].iter().enumerate() {
            let zh = (fy1 - fy0) / 4.0;
            let y = fy0 + zh * i as f32;
            if i > 0 {
                p.line(x0, y, fx0, y, ink, lw);
                p.line(fx1, y, x1, y, ink, lw);
            }
            p.text(
                x0 + ZONE / 2.0,
                y + zh / 2.0 + 5.0,
                *l,
                13.0,
                LETTER,
                ink,
                Align::Center,
            );
            p.text(
                x1 - ZONE / 2.0,
                y + zh / 2.0 + 5.0,
                *l,
                13.0,
                LETTER,
                ink,
                Align::Center,
            );
        }
        // The rail and the bottom.
        let by = fy1 - BOTTOM;
        p.line(fx0 + RAIL, fy0, fx0 + RAIL, by, ink, lw);
        p.line(fx0, by, fx1, by, ink, lw);
        self.bottom(p, fx0, by, fx1, fy1);
    }

    fn bottom(&self, p: &mut Pen<'_>, x0: f32, y0: f32, x1: f32, y1: f32) {
        let c = self.c;
        let b = &self.block;
        let lw = super::style::LINE;
        let narrow = x1 - x0 < 900.0;
        // Third angle projection.
        let mut nx = x0;
        if !narrow {
            let (sx, sy) = (x0 + 18.0, y0 + (y1 - y0) / 2.0 - 20.0);
            let sym = |v: &[P]| -> Vec<P> { v.iter().map(|(x, y)| (sx + x, sy + y)).collect() };
            p.polyline(
                &sym(&[
                    (4.0, 8.0),
                    (34.0, 2.0),
                    (34.0, 38.0),
                    (4.0, 32.0),
                    (4.0, 8.0),
                ]),
                c.ink,
                1.3,
            );
            p.dashed(sx, sy + 20.0, sx + 40.0, sy + 20.0, c.ink, 1.0);
            p.polyline(&sym(&ellipse_pts(68.0, 20.0, 14.0, 14.0)), c.ink, 1.3);
            p.polyline(&sym(&ellipse_pts(68.0, 20.0, 6.0, 6.0)), c.ink, 1.3);
            p.dashed(sx + 48.0, sy + 20.0, sx + 88.0, sy + 20.0, c.ink, 1.0);
            p.dashed(sx + 68.0, sy, sx + 68.0, sy + 40.0, c.ink, 1.0);
            p.text(
                sx + 106.0,
                sy + 16.0,
                "THIRD ANGLE PROJECTION",
                12.0,
                LETTER,
                c.ink2,
                Align::Left,
            );
            p.text(
                sx + 106.0,
                sy + 32.0,
                b.units.clone(),
                12.0,
                LETTER,
                c.ink2,
                Align::Left,
            );
            nx = x0 + PROJ;
        }
        // Notes.
        let tw = (x1 - x0 - PROJ).clamp(300.0, 460.0);
        let tx = x1 - tw;
        p.text(
            nx + 18.0,
            y0 + 26.0,
            "NOTES",
            15.0,
            LETTER_BOLD,
            c.ink,
            Align::Left,
        );
        for (i, n) in b.notes.iter().enumerate() {
            let y = y0 + 48.0 + i as f32 * 20.0;
            p.text(
                nx + 20.0,
                y,
                format!("{}.", i + 1),
                13.5,
                LETTER,
                c.ink,
                Align::Left,
            );
            p.text(
                nx + 38.0,
                y,
                n.to_uppercase(),
                13.5,
                LETTER,
                c.ink,
                Align::Left,
            );
        }
        // The title block: TITLE | SHEET over K1 | SCALE | DRAWN BY.
        p.line(tx, y0, tx, y1, c.ink, lw);
        let my = (y0 + y1) / 2.0;
        p.line(tx, my, x1, my, c.ink, lw);
        let unit = tw / 2.9;
        let (c1, c2) = (tx + unit * 1.5, tx + unit * 2.1);
        p.line(c2, y0, c2, y1, c.ink, lw);
        p.line(c1, my, c1, y1, c.ink, lw);
        let small = |p: &mut Pen<'_>, x: f32, y: f32, s: &str| {
            p.text(
                x + 10.0,
                y + 16.0,
                s.to_string(),
                11.0,
                LETTER,
                c.ink2,
                Align::Left,
            )
        };
        let fig = |p: &mut Pen<'_>, x: f32, y: f32, s: &str| {
            p.text(
                x + 10.0,
                y - 8.0,
                s.to_string(),
                16.0,
                FIG,
                c.ink,
                Align::Left,
            )
        };
        small(p, tx, y0, "TITLE");
        p.text(
            tx + 10.0,
            my - 8.0,
            b.title.clone(),
            24.0,
            LETTER_BOLD,
            c.ink,
            Align::Left,
        );
        small(p, c2, y0, "SHEET");
        fig(p, c2, my, &b.sheet);
        small(p, tx, my, &b.k1);
        fig(p, tx, y1, &clip(&b.v1, 14));
        small(p, c1, my, "SCALE");
        fig(p, c1, y1, &b.scale);
        small(p, c2, my, "DRAWN BY");
        p.text(
            c2 + 10.0,
            y1 - 8.0,
            "sketch-installer".to_string(),
            11.0,
            FIG,
            c.ink,
            Align::Left,
        );
    }
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n - 1).collect();
        t.push('…');
        t
    }
}

/// The small drawings of the rail and the buttons.
pub struct Icon {
    pub name: &'static str,
    pub color: iced::Color,
    pub c: Colors,
}

impl<Message> canvas::Program<Message> for Icon {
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
        {
            let mut p = Pen::new(&mut frame, self.c.pen, Fit::new(bounds.size(), 30.0, 30.0));
            for s in icon(self.name) {
                p.polyline(&s, self.color, 1.6);
            }
        }
        vec![frame.into_geometry()]
    }
}

fn seg(a: P, b: P) -> Vec<P> {
    vec![a, b]
}

pub fn icon(name: &str) -> Vec<Vec<P>> {
    let circle = |x, y, r| plot::circle_pts(x, y, r);
    match name {
        "tube" => vec![
            rect_pts(9.0, 3.0, 12.0, 18.0, 6.0),
            seg((12.0, 21.0), (12.0, 27.0)),
            seg((18.0, 21.0), (18.0, 27.0)),
            seg((12.0, 10.0), (18.0, 10.0)),
            seg((15.0, 10.0), (15.0, 16.0)),
        ],
        "chip" => {
            let mut v = vec![
                rect_pts(8.0, 8.0, 14.0, 14.0, 0.0),
                rect_pts(12.0, 12.0, 6.0, 6.0, 0.0),
            ];
            for k in [11.0, 15.0, 19.0] {
                v.push(seg((k, 4.0), (k, 8.0)));
                v.push(seg((k, 22.0), (k, 26.0)));
                v.push(seg((4.0, k), (8.0, k)));
                v.push(seg((22.0, k), (26.0, k)));
            }
            v
        }
        "desk" => vec![
            rect_pts(5.0, 4.0, 20.0, 15.0, 0.0),
            rect_pts(8.0, 7.0, 14.0, 9.0, 0.0),
            seg((12.0, 19.0), (12.0, 22.0)),
            seg((18.0, 19.0), (18.0, 22.0)),
            seg((6.0, 26.0), (24.0, 26.0)),
        ],
        "net" => vec![
            circle(15.0, 15.0, 11.0),
            ellipse_pts(15.0, 15.0, 5.0, 11.0),
            seg((4.0, 15.0), (26.0, 15.0)),
            seg((6.0, 9.0), (24.0, 9.0)),
            seg((6.0, 21.0), (24.0, 21.0)),
        ],
        "pocket" => vec![
            rect_pts(9.0, 3.0, 12.0, 24.0, 3.0),
            seg((13.0, 6.0), (17.0, 6.0)),
            seg((14.0, 23.0), (16.0, 23.0)),
        ],
        "model" => {
            let n = [
                (6.0, 9.0),
                (6.0, 21.0),
                (15.0, 6.0),
                (15.0, 15.0),
                (15.0, 24.0),
                (24.0, 15.0),
            ];
            let mut v: Vec<Vec<P>> = n.iter().map(|&(x, y)| circle(x, y, 2.4)).collect();
            for (a, b) in [
                ((8.0, 9.0), (13.0, 6.0)),
                ((8.0, 9.0), (13.0, 15.0)),
                ((8.0, 21.0), (13.0, 15.0)),
                ((8.0, 21.0), (13.0, 24.0)),
                ((17.0, 6.0), (22.0, 15.0)),
                ((17.0, 15.0), (22.0, 15.0)),
                ((17.0, 24.0), (22.0, 15.0)),
            ] {
                v.push(seg(a, b));
            }
            v
        }
        "agent" => vec![vec![
            (7.0, 4.0),
            (21.0, 13.0),
            (15.0, 14.6),
            (19.0, 23.0),
            (16.0, 24.4),
            (12.0, 16.0),
            (7.0, 21.0),
            (7.0, 4.0),
        ]],
        "user" => {
            let mut body = cubic((5.0, 26.0), (6.0, 20.0), (10.0, 17.0), (15.0, 17.0));
            body.extend(cubic(
                (15.0, 17.0),
                (20.0, 17.0),
                (24.0, 20.0),
                (25.0, 26.0),
            ));
            vec![circle(15.0, 10.0, 5.0), body]
        }
        "disk" => vec![
            rect_pts(4.0, 7.0, 22.0, 16.0, 2.0),
            circle(20.0, 15.0, 3.0),
            seg((8.0, 11.0), (14.0, 11.0)),
            seg((8.0, 15.0), (14.0, 15.0)),
            seg((8.0, 19.0), (14.0, 19.0)),
        ],
        "kernel" => vec![
            circle(15.0, 15.0, 4.0),
            seg((15.0, 3.0), (15.0, 8.0)),
            seg((15.0, 22.0), (15.0, 27.0)),
            seg((3.0, 15.0), (8.0, 15.0)),
            seg((22.0, 15.0), (27.0, 15.0)),
            seg((6.5, 6.5), (10.0, 10.0)),
            seg((20.0, 20.0), (23.5, 23.5)),
            seg((6.5, 23.5), (10.0, 20.0)),
            seg((20.0, 10.0), (23.5, 6.5)),
        ],
        "wifi" => vec![
            cubic((4.0, 11.0), (10.0, 5.0), (20.0, 5.0), (26.0, 11.0)),
            cubic((8.0, 15.0), (12.0, 11.0), (18.0, 11.0), (22.0, 15.0)),
            cubic((12.0, 19.0), (14.0, 17.0), (16.0, 17.0), (18.0, 19.0)),
            circle(15.0, 23.0, 1.5),
        ],
        "backup" => {
            let mut cloud = cubic((8.0, 21.0), (4.0, 21.0), (3.0, 10.0), (8.6, 9.0));
            cloud.extend(cubic((8.6, 9.0), (11.0, 3.0), (21.0, 3.0), (24.0, 11.0)));
            cloud.extend(cubic(
                (24.0, 11.0),
                (29.0, 12.0),
                (28.0, 21.0),
                (23.0, 21.0),
            ));
            cloud.push((8.0, 21.0));
            vec![
                cloud,
                seg((15.0, 13.0), (15.0, 21.0)),
                vec![(12.0, 18.0), (15.0, 21.0), (18.0, 18.0)],
            ]
        }
        "review" => vec![
            rect_pts(6.0, 4.0, 18.0, 22.0, 0.0),
            seg((10.0, 10.0), (20.0, 10.0)),
            seg((10.0, 14.0), (20.0, 14.0)),
            seg((10.0, 18.0), (16.0, 18.0)),
            vec![(17.0, 21.0), (19.0, 23.0), (23.0, 18.0)],
        ],
        "install" => vec![
            seg((15.0, 4.0), (15.0, 18.0)),
            vec![(9.0, 12.0), (15.0, 18.0), (21.0, 12.0)],
            seg((5.0, 24.0), (25.0, 24.0)),
        ],
        "terminal" => vec![
            rect_pts(4.0, 6.0, 22.0, 18.0, 0.0),
            vec![(8.0, 11.0), (12.0, 15.0), (8.0, 19.0)],
            seg((14.0, 19.0), (20.0, 19.0)),
        ],
        "power" => {
            let arc: Vec<P> = (0..=28)
                .map(|i| {
                    let a = (40.0 + i as f32 * 10.0f32).to_radians();
                    (15.0 + 10.0 * a.sin(), 16.0 - 10.0 * a.cos())
                })
                .collect();
            vec![arc, seg((15.0, 3.0), (15.0, 14.0))]
        }
        _ => Vec::new(),
    }
}
