//! A drawing recorded as a list of strokes, then plotted the way a pen
//! plotter draws: every stroke draws itself in, in order; fills fade in
//! behind them; the lettering comes last.

use std::f32::consts::{PI, TAU};

use iced::Color;
use sketch_draw::pen::{Align, FIG, LETTER, LETTER_BOLD, Pen};

pub type P = (f32, f32);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Line {
    /// Ink, 1.6.
    Ink,
    /// Thin second ink, 1.0.
    Thin,
    /// The accent, 1.6.
    Hi,
    /// The accent, thick.
    HiBold,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fill {
    Ink,
    Hi,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Letter {
    Plain,
    Dim,
    Mono,
    MonoHi,
    Hi,
    /// A large title with a paper halo, in the given size and accent.
    Big {
        size: f32,
        hi: bool,
    },
}

#[derive(Debug, Clone)]
pub enum Prim {
    Stroke {
        pts: Vec<P>,
        line: Line,
        dashed: bool,
    },
    Fill {
        pts: Vec<P>,
        fill: Fill,
    },
    /// A paper-filled shape with an outline, drawn as one.
    Papered {
        pts: Vec<P>,
        line: Line,
    },
    Hatch {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
    Text {
        x: f32,
        y: f32,
        s: String,
        letter: Letter,
        align: Align,
    },
}

#[derive(Debug, Clone)]
pub enum Shape {
    Dot(f32),
    /// The arrow cursor of a pointer.
    Cursor,
}

#[derive(Debug, Clone)]
pub enum Anim {
    /// A shape that travels along a path, once or for ever.
    Along {
        pts: Vec<P>,
        dur: f32,
        delay: f32,
        repeat: bool,
        shape: Shape,
    },
    /// A blinking accent block.
    Blink {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        delay: f32,
    },
    /// A ring that grows and fades, again and again.
    Ripple { cx: f32, cy: f32, delay: f32 },
}

#[derive(Debug, Clone, Default)]
pub struct Drawing {
    pub prims: Vec<Prim>,
    pub anims: Vec<Anim>,
}

pub fn circle_pts(cx: f32, cy: f32, r: f32) -> Vec<P> {
    ellipse_pts(cx, cy, r, r)
}

/// An ellipse, starting at its top and going clockwise.
pub fn ellipse_pts(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<P> {
    let n = 56;
    (0..=n)
        .map(|i| {
            let a = i as f32 / n as f32 * TAU;
            (cx + rx * a.sin(), cy - ry * a.cos())
        })
        .collect()
}

/// A rectangle, with rounded corners when `rx` > 0.
pub fn rect_pts(x: f32, y: f32, w: f32, h: f32, rx: f32) -> Vec<P> {
    let r = rx.min(w / 2.0).min(h / 2.0);
    if r <= 0.0 {
        return vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)];
    }
    let mut v = Vec::new();
    let corner = |v: &mut Vec<P>, cx: f32, cy: f32, from: f32| {
        for i in 0..=6 {
            let a = from + i as f32 / 6.0 * PI / 2.0;
            v.push((cx + r * a.cos(), cy + r * a.sin()));
        }
    };
    corner(&mut v, x + w - r, y + r, -PI / 2.0);
    corner(&mut v, x + w - r, y + h - r, 0.0);
    corner(&mut v, x + r, y + h - r, PI / 2.0);
    corner(&mut v, x + r, y + r, PI);
    if let Some(&first) = v.first() {
        v.push(first);
    }
    v
}

pub fn cubic(p0: P, p1: P, p2: P, p3: P) -> Vec<P> {
    (0..=32)
        .map(|i| {
            let t = i as f32 / 32.0;
            let u = 1.0 - t;
            let b = |a: f32, b: f32, c: f32, d: f32| {
                u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
            };
            (b(p0.0, p1.0, p2.0, p3.0), b(p0.1, p1.1, p2.1, p3.1))
        })
        .collect()
}

pub fn quad(p0: P, p1: P, p2: P) -> Vec<P> {
    (0..=24)
        .map(|i| {
            let t = i as f32 / 24.0;
            let u = 1.0 - t;
            (
                u * u * p0.0 + 2.0 * u * t * p1.0 + t * t * p2.0,
                u * u * p0.1 + 2.0 * u * t * p1.1 + t * t * p2.1,
            )
        })
        .collect()
}

fn length(pts: &[P]) -> f32 {
    pts.windows(2)
        .map(|w| match w {
            [a, b] => ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt(),
            _ => 0.0,
        })
        .sum()
}

/// The point at `f` (0 to 1) of the way along a polyline.
pub fn point_along(pts: &[P], f: f32) -> P {
    let total = length(pts);
    let mut left = total * f.clamp(0.0, 1.0);
    for w in pts.windows(2) {
        if let [a, b] = w {
            let l = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
            if left <= l && l > 0.0 {
                let k = left / l;
                return (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k);
            }
            left -= l;
        }
    }
    pts.last().copied().unwrap_or((0.0, 0.0))
}

/// The first `f` (0 to 1) of a polyline.
pub fn partial(pts: &[P], f: f32) -> Vec<P> {
    if f >= 1.0 {
        return pts.to_vec();
    }
    let total = length(pts);
    let mut left = total * f.max(0.0);
    let mut out = Vec::new();
    for w in pts.windows(2) {
        if let [a, b] = w {
            if out.is_empty() {
                out.push(*a);
            }
            let l = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
            if left >= l {
                out.push(*b);
                left -= l;
            } else {
                let k = if l > 0.0 { left / l } else { 0.0 };
                out.push((a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k));
                break;
            }
        }
    }
    out
}

/// Ease in and out, as the plotter's arm moves.
pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn fade(c: Color, a: f32) -> Color {
    Color {
        a: c.a * a.clamp(0.0, 1.0),
        ..c
    }
}

impl Drawing {
    pub fn stroke(&mut self, pts: Vec<P>, line: Line) {
        self.prims.push(Prim::Stroke {
            pts,
            line,
            dashed: false,
        });
    }

    pub fn dashed(&mut self, pts: Vec<P>, line: Line) {
        self.prims.push(Prim::Stroke {
            pts,
            line,
            dashed: true,
        });
    }

    pub fn l(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, line: Line) {
        self.stroke(vec![(x1, y1), (x2, y2)], line);
    }

    pub fn r(&mut self, x: f32, y: f32, w: f32, h: f32, line: Line, rx: f32) {
        self.stroke(rect_pts(x, y, w, h, rx), line);
    }

    pub fn c(&mut self, cx: f32, cy: f32, r: f32, line: Line) {
        self.stroke(circle_pts(cx, cy, r), line);
    }

    pub fn fill(&mut self, pts: Vec<P>, fill: Fill) {
        self.prims.push(Prim::Fill { pts, fill });
    }

    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, fill: Fill, rx: f32) {
        self.fill(rect_pts(x, y, w, h, rx), fill);
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, fill: Fill) {
        self.fill(circle_pts(cx, cy, r), fill);
    }

    pub fn papered(&mut self, pts: Vec<P>, line: Line) {
        self.prims.push(Prim::Papered { pts, line });
    }

    pub fn hatch(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.prims.push(Prim::Hatch { x, y, w, h });
    }

    pub fn t(&mut self, x: f32, y: f32, s: impl Into<String>, letter: Letter, align: Align) {
        self.prims.push(Prim::Text {
            x,
            y,
            s: s.into(),
            letter,
            align,
        });
    }

    /// Horizontal dimension with arrowheads and a label above.
    pub fn dim_h(&mut self, x1: f32, x2: f32, y: f32, label: &str) {
        self.l(x1, y, x2, y, Line::Thin);
        self.fill(
            vec![(x1, y), (x1 + 9.0, y - 4.0), (x1 + 9.0, y + 4.0)],
            Fill::Ink,
        );
        self.fill(
            vec![(x2, y), (x2 - 9.0, y - 4.0), (x2 - 9.0, y + 4.0)],
            Fill::Ink,
        );
        self.l(x1, y - 10.0, x1, y + 10.0, Line::Thin);
        self.l(x2, y - 10.0, x2, y + 10.0, Line::Thin);
        self.t((x1 + x2) / 2.0, y - 7.0, label, Letter::Mono, Align::Center);
    }

    /// Vertical dimension; the label stands left of it.
    pub fn dim_v(&mut self, x: f32, y1: f32, y2: f32, label: &str) {
        self.l(x, y1, x, y2, Line::Thin);
        self.fill(
            vec![(x, y1), (x - 4.0, y1 + 9.0), (x + 4.0, y1 + 9.0)],
            Fill::Ink,
        );
        self.fill(
            vec![(x, y2), (x - 4.0, y2 - 9.0), (x + 4.0, y2 - 9.0)],
            Fill::Ink,
        );
        self.l(x - 10.0, y1, x + 10.0, y1, Line::Thin);
        self.l(x - 10.0, y2, x + 10.0, y2, Line::Thin);
        self.t(
            x - 10.0,
            (y1 + y2) / 2.0 + 5.0,
            label,
            Letter::Mono,
            Align::Right,
        );
    }

    /// A numbered balloon at `(tx, ty)` with a leader to `(x, y)`.
    pub fn callout(&mut self, n: &str, x: f32, y: f32, tx: f32, ty: f32) {
        self.l(x, y, tx, ty, Line::Thin);
        self.fill_circle(x, y, 3.0, Fill::Ink);
        self.papered(circle_pts(tx, ty, 13.0), Line::Ink);
        self.t(tx, ty + 5.0, n, Letter::Mono, Align::Center);
    }
}

/// Where and how a drawing is plotted.
#[derive(Debug, Clone, Copy)]
pub struct Plot {
    /// Milliseconds since the plot started.
    pub t: f32,
    /// The time budget of the strokes, as the prototype's `plot(total)`.
    pub total: f32,
    /// Overall opacity (an erase fades it out).
    pub alpha: f32,
    /// Vertical shift (an erase lifts the drawing slightly).
    pub dy: f32,
}

impl Plot {
    /// A drawing shown complete.
    pub fn done() -> Self {
        Self {
            t: 1.0e9,
            total: 1.0,
            alpha: 1.0,
            dy: 0.0,
        }
    }
}

pub fn line_style(pen: &Pen<'_>, line: Line) -> (Color, f32) {
    match line {
        Line::Ink => (pen.ink.ink, 1.6),
        Line::Thin => (pen.ink.ink2, 1.0),
        Line::Hi => (pen.ink.hi, 1.6),
        Line::HiBold => (pen.ink.hi, 2.6),
    }
}

fn fill_color(pen: &Pen<'_>, f: Fill) -> Color {
    match f {
        Fill::Ink => pen.ink.ink,
        Fill::Hi => pen.ink.hi,
    }
}

/// The part of a polyline between `a` and `b` (fractions of its length).
fn sub(pts: &[P], a: f32, b: f32) -> Vec<P> {
    let total = length(pts);
    let (sa, sb) = (a * total, b * total);
    let mut out = vec![point_along(pts, a)];
    let mut walked = 0.0;
    for w in pts.windows(2) {
        if let [p0, p1] = w {
            walked += ((p1.0 - p0.0).powi(2) + (p1.1 - p0.1).powi(2)).sqrt();
            if walked > sa && walked < sb {
                out.push(*p1);
            }
        }
    }
    out.push(point_along(pts, b));
    out
}

fn dashed_line(pen: &mut Pen<'_>, pts: &[P], color: Color, w: f32, on: f32, off: f32) {
    let total = length(pts);
    if total <= 0.0 {
        return;
    }
    let mut s = 0.0;
    while s < total {
        let piece = sub(pts, s / total, ((s + on) / total).min(1.0));
        pen.polyline(&piece, color, w);
        s += on + off;
    }
}

/// Dots along a polyline, every `gap` units, up to `f` of its length.
pub fn dotted(pen: &mut Pen<'_>, pts: &[P], f: f32, color: Color, gap: f32) {
    let total = length(pts);
    let mut s = 0.0;
    while s < total * f.clamp(0.0, 1.0) {
        let (x, y) = point_along(pts, s / total);
        pen.fill_circle(x, y, 0.9, color);
        s += gap;
    }
}

/// Draws a dashed or plain polyline, shifted by `dy`.
pub fn stroke_pts(pen: &mut Pen<'_>, pts: &[P], color: Color, w: f32, dashed: bool) {
    if dashed {
        dashed_line(pen, pts, color, w, 4.0, 6.0);
    } else {
        pen.polyline(pts, color, w);
    }
}

pub fn letter_style(pen: &Pen<'_>, l: Letter) -> (f32, iced::Font, Color) {
    match l {
        Letter::Plain => (15.0, LETTER, pen.ink.ink),
        Letter::Dim => (13.0, LETTER, pen.ink.ink2),
        Letter::Mono => (14.0, FIG, pen.ink.ink),
        Letter::MonoHi => (14.0, FIG, pen.ink.hi),
        Letter::Hi => (15.0, LETTER, pen.ink.hi),
        Letter::Big { size, hi } => (size, LETTER_BOLD, if hi { pen.ink.hi } else { pen.ink.ink }),
    }
}

/// Plots `d` at the moment `p.t`.
pub fn render(pen: &mut Pen<'_>, d: &Drawing, p: Plot) {
    let nodes = d
        .prims
        .iter()
        .filter(|x| !matches!(x, Prim::Text { .. }))
        .count()
        .max(1);
    let step = (p.total / nodes as f32).min(40.0);
    let mut node = 0usize;
    let mut text = 0usize;
    let saved = pen.shift;
    pen.shift = (saved.0, saved.1 + p.dy);
    for prim in &d.prims {
        match prim {
            Prim::Stroke { pts, line, dashed } => {
                let start = node as f32 * step;
                node += 1;
                let len = length(pts);
                let dur = (250.0 + len * 1.1).min(900.0);
                let f = ease((p.t - start) / dur);
                if f <= 0.0 {
                    continue;
                }
                let (c, w) = line_style(pen, *line);
                stroke_pts(pen, &partial(pts, f), fade(c, p.alpha), w, *dashed);
            }
            Prim::Papered { pts, line } => {
                let start = node as f32 * step;
                node += 1;
                let f = ease((p.t - start) / (250.0 + length(pts) * 1.1).min(900.0));
                if f <= 0.0 {
                    continue;
                }
                let paper = fade(pen.ink.paper, p.alpha * f);
                pen.fill_poly(pts, paper);
                let (c, w) = line_style(pen, *line);
                pen.polyline(&partial(pts, f), fade(c, p.alpha), w);
            }
            Prim::Fill { pts, fill } => {
                let start = node as f32 * step + 300.0;
                node += 1;
                let a = ((p.t - start) / 400.0).clamp(0.0, 1.0);
                if a > 0.0 {
                    let c = fill_color(pen, *fill);
                    pen.fill_poly(pts, fade(c, a * p.alpha));
                }
            }
            Prim::Hatch { x, y, w, h } => {
                let start = node as f32 * step + 300.0;
                node += 1;
                let a = ((p.t - start) / 400.0).clamp(0.0, 1.0);
                if a > 0.0 {
                    let c = fade(pen.ink.ink, a * p.alpha);
                    pen.hatch(*x, *y, *w, *h, 7.0, c, 1.1);
                    pen.rect(*x, *y, *w, *h, c, 1.0);
                }
            }
            Prim::Text {
                x,
                y,
                s,
                letter,
                align,
            } => {
                let start = nodes as f32 * step * 0.6 + text as f32 * 60.0;
                text += 1;
                let a = ((p.t - start) / 350.0).clamp(0.0, 1.0);
                if a <= 0.0 {
                    continue;
                }
                let (size, font, color) = letter_style(pen, *letter);
                if let Letter::Big { .. } = letter {
                    // A paper halo keeps the lettering readable over the plane.
                    let halo = fade(pen.ink.paper, a * p.alpha);
                    for (dx, dy) in [
                        (-3.0, 0.0),
                        (3.0, 0.0),
                        (0.0, -3.0),
                        (0.0, 3.0),
                        (-2.0, -2.0),
                        (2.0, 2.0),
                        (-2.0, 2.0),
                        (2.0, -2.0),
                    ] {
                        pen.text(x + dx, y + dy, s.clone(), size, font, halo, *align);
                    }
                }
                pen.text(
                    *x,
                    *y,
                    s.clone(),
                    size,
                    font,
                    fade(color, a * p.alpha),
                    *align,
                );
            }
        }
    }
    animate(pen, d, p);
    pen.shift = saved;
}

/// The moving parts: dots along paths, a blinking cursor, a ripple.
fn animate(pen: &mut Pen<'_>, d: &Drawing, p: Plot) {
    for a in &d.anims {
        match a {
            Anim::Along {
                pts,
                dur,
                delay,
                repeat,
                shape,
            } => {
                let local = p.t - delay;
                if local < 0.0 {
                    continue;
                }
                let f = if *repeat {
                    (local % dur) / dur
                } else {
                    (local / dur).min(1.0)
                };
                let (x, y) = point_along(pts, f);
                let hi = fade(pen.ink.hi, p.alpha);
                match shape {
                    Shape::Dot(r) => pen.fill_circle(x, y, *r, hi),
                    Shape::Cursor => {
                        let c: Vec<P> = [
                            (0.0, 0.0),
                            (0.0, 26.0),
                            (7.0, 20.0),
                            (12.0, 31.0),
                            (17.0, 29.0),
                            (12.0, 18.0),
                            (21.0, 18.0),
                        ]
                        .iter()
                        .map(|(cx, cy)| (x + cx, y + cy))
                        .collect();
                        pen.fill_poly(&c, hi);
                    }
                }
            }
            Anim::Blink { x, y, w, h, delay } => {
                let local = p.t - delay;
                let on = local < 0.0 || ((local / 520.0) as u32).is_multiple_of(2);
                if on {
                    pen.fill_rect(*x, *y, *w, *h, fade(pen.ink.hi, p.alpha));
                }
            }
            Anim::Ripple { cx, cy, delay } => {
                let local = p.t - delay;
                if local < 0.0 {
                    continue;
                }
                let f = (local % 1200.0) / 1200.0;
                let r = 10.0 + 34.0 * (1.0 - (1.0 - f).powi(2));
                let c = fade(pen.ink.hi, p.alpha * (1.0 - f));
                pen.circle(*cx, *cy, r, c, 1.6);
            }
        }
    }
}
