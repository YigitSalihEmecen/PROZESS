#![allow(deprecated)]
use super::controls;
use super::*;
use egui::{Mesh, Painter};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy)]
enum Ctl {
    Hero,
    /// Hero sitting on an emblem: name on a paper tag, scale lit in the given color.
    HeroOn(Color32),
    Knob,
    VFader(Color32),
    HFader,
    Seg(usize),
    Lever,
}

struct Place {
    id: &'static str,
    ctl: Ctl,
    at: Rect,
}

#[derive(Clone, Copy)]
enum Sil {
    Round(CornerRadius),
    /// Corners cut at top-left and bottom-right.
    Chamfer(f32),
    /// Top edge rises from left to right.
    Slant(f32),
    /// Rack unit with screwed ears.
    Rack,
}

#[derive(Clone, Copy)]
enum Emblem {
    Jaws,
    Blob,
    Waves,
    Ghost,
    Spiral,
    Arch,
}

struct Design {
    size: Vec2,
    sil: Sil,
    /// Header text inset and drop.
    hx: f32,
    hy: f32,
    /// Corner radius at top-right, to keep the remove button inside the silhouette.
    ne: f32,
    emblem: Option<(Emblem, Rect)>,
    places: Vec<Place>,
}

const FOOT: f32 = 92.0;

fn at(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
    Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))
}
fn place(id: &'static str, ctl: Ctl, at: Rect) -> Place {
    Place { id, ctl, at }
}
fn knob_at(id: &'static str, ctl: Ctl, cx: f32, cy: f32, r: f32) -> Place {
    place(id, ctl, Rect::from_center_size(pos2(cx, cy), Vec2::splat(r * 2.0)))
}
/// Knobs spread evenly between x0 and x1.
fn row(out: &mut Vec<Place>, ids: &[&'static str], ctl: Ctl, x0: f32, x1: f32, cy: f32, r: f32) {
    let step = (x1 - x0) / ids.len() as f32;
    for (k, id) in ids.iter().enumerate() {
        out.push(knob_at(id, ctl, x0 + step * (k as f32 + 0.5), cy, r));
    }
}

fn design(info: &prozess_core::EffectInfo) -> Design {
    let round = |nw: u8, ne: u8, sw: u8, se: u8| Sil::Round(CornerRadius { nw, ne, sw, se });
    let mut v = Vec::new();
    match info.id {
        "distortion" => {
            let w = 280.0;
            row(&mut v, &["drive", "tone", "level"], Ctl::Hero, 14.0, w - 14.0, 190.0, 27.0);
            row(&mut v, &["tight", "focus", "depth", "bite", "starve"], Ctl::Knob, 14.0, w - 14.0, 284.0, 15.0);
            v.push(place("clip", Ctl::Seg(3), at(14.0, 326.0, w - 14.0, 378.0)));
            Design { size: vec2(w, 378.0 + 12.0 + FOOT), sil: Sil::Chamfer(20.0), hx: 18.0, hy: 0.0, ne: 6.0, emblem: Some((Emblem::Jaws, at(14.0, 102.0, w - 14.0, 138.0))), places: v }
        }
        "fuzz" => {
            let w = 260.0;
            v.push(knob_at("fuzz", Ctl::HeroOn(CARD), w * 0.5, 176.0, 29.0));
            v.push(knob_at("bias", Ctl::Knob, 38.0, 138.0, 15.0));
            v.push(knob_at("decay", Ctl::Knob, 38.0, 212.0, 15.0));
            v.push(knob_at("tone", Ctl::Knob, w - 38.0, 138.0, 15.0));
            v.push(knob_at("level", Ctl::Knob, w - 38.0, 212.0, 15.0));
            row(&mut v, &["funk", "quack"], Ctl::Knob, 30.0, w - 30.0, 286.0, 21.0);
            v.push(place("voice", Ctl::Seg(4), at(14.0, 336.0, w - 14.0, 374.0)));
            v.push(place("transistor", Ctl::Lever, at(14.0, 382.0, w - 14.0, 418.0)));
            v.push(place("sweep", Ctl::Seg(3), at(14.0, 426.0, w - 14.0, 464.0)));
            Design { size: vec2(w, 464.0 + 12.0 + FOOT), sil: round(30, 30, 56, 56), hx: 18.0, hy: 0.0, ne: 30.0, emblem: Some((Emblem::Blob, Rect::from_center_size(pos2(w * 0.5, 176.0), Vec2::splat(116.0)))), places: v }
        }
        "octave" => {
            let w = 260.0;
            let hy = 12.0;
            let bars: [(&str, Color32); 4] = [("sub2", BLUE), ("sub1", SKY), ("dry", CARD), ("up", YELLOW)];
            let step = (w - 28.0) / 4.0;
            for (k, (id, c)) in bars.iter().enumerate() {
                let x = 14.0 + step * (k as f32 + 0.5);
                v.push(place(id, Ctl::VFader(*c), at(x - 20.0, 180.0, x + 20.0, 322.0)));
            }
            row(&mut v, &["tone", "spread", "analog", "grit", "level"], Ctl::Knob, 14.0, w - 14.0, 358.0, 14.0);
            Design { size: vec2(w, 358.0 + 32.0 + 12.0 + FOOT), sil: Sil::Slant(16.0), hx: 16.0, hy, ne: 6.0, emblem: Some((Emblem::Waves, at(14.0, 114.0, w - 14.0, 166.0))), places: v }
        }
        "bass" => {
            let w = 290.0;
            v.push(place("voice", Ctl::Seg(3), at(14.0, 166.0, w - 14.0, 226.0)));
            row(&mut v, &["rebuild", "body", "tone"], Ctl::Hero, 14.0, w - 14.0, 282.0, 25.0);
            row(&mut v, &["attack", "comp", "drive"], Ctl::Knob, 14.0, 190.0, 366.0, 15.0);
            v.push(place("blend", Ctl::VFader(YELLOW), at(196.0, 342.0, 236.0, 452.0)));
            v.push(place("level", Ctl::VFader(CARD), at(238.0, 342.0, 278.0, 452.0)));
            v.push(place("octave", Ctl::Seg(3), at(14.0, 410.0, 186.0, 452.0)));
            Design { size: vec2(w, 452.0 + 12.0 + FOOT), sil: round(44, 44, 6, 6), hx: 20.0, hy: 0.0, ne: 44.0, emblem: Some((Emblem::Ghost, at(14.0, 102.0, w - 14.0, 156.0))), places: v }
        }
        "phaser" => {
            let w = 320.0;
            let c = pos2(w * 0.5, 174.0);
            v.push(knob_at("rate", Ctl::HeroOn(RED), c.x, c.y, 26.0));
            v.push(knob_at("depth", Ctl::Knob, 52.0, c.y - 6.0, 21.0));
            v.push(knob_at("feedback", Ctl::Knob, w - 52.0, c.y - 6.0, 21.0));
            row(&mut v, &["center", "env", "spread", "stereo", "drive"], Ctl::Knob, 14.0, w - 14.0, 278.0, 15.0);
            v.push(place("mix", Ctl::HFader, at(14.0, 318.0, w * 0.5 - 6.0, 352.0)));
            v.push(place("level", Ctl::HFader, at(w * 0.5 + 6.0, 318.0, w - 14.0, 352.0)));
            v.push(place("stages", Ctl::Seg(5), at(14.0, 362.0, 124.0, 400.0)));
            v.push(place("shape", Ctl::Seg(4), at(134.0, 362.0, w - 14.0, 400.0)));
            v.push(place("mode", Ctl::Seg(3), at(14.0, 408.0, w - 14.0, 446.0)));
            Design { size: vec2(w, 446.0 + 12.0 + FOOT), sil: round(26, 26, 26, 26), hx: 20.0, hy: 0.0, ne: 26.0, emblem: Some((Emblem::Spiral, Rect::from_center_size(c, Vec2::splat(150.0)))), places: v }
        }
        "reverb" => {
            let w = 420.0;
            v.push(knob_at("decay", Ctl::Hero, 166.0, 160.0, 27.0));
            v.push(knob_at("size", Ctl::Hero, 250.0, 160.0, 27.0));
            v.push(place("freeze", Ctl::Lever, at(298.0, 106.0, 394.0, 150.0)));
            row(&mut v, &["predelay", "tone", "mod", "width"], Ctl::Knob, 26.0, 238.0, 264.0, 15.0);
            v.push(place("interval", Ctl::Seg(3), at(26.0, 306.0, 238.0, 358.0)));
            let faders: [(&str, Color32); 4] = [("mix", CARD), ("shimmer", YELLOW), ("bloom", SKY), ("level", CARD)];
            for (k, (id, c)) in faders.iter().enumerate() {
                let x = 246.0 + 37.0 * k as f32;
                v.push(place(id, Ctl::VFader(*c), at(x, 210.0, x + 36.0, 358.0)));
            }
            Design { size: vec2(w, 358.0 + 12.0 + FOOT), sil: Sil::Rack, hx: 30.0, hy: 0.0, ne: 8.0, emblem: Some((Emblem::Arch, at(30.0, 102.0, 116.0, 232.0))), places: v }
        }
        _ => generic(info),
    }
}

fn generic(info: &prozess_core::EffectInfo) -> Design {
    let cols = columns(info);
    let w = (cols as f32 * 66.0 + 30.0).max(200.0);
    let cont: Vec<&ParamSpec> = info.params.iter().filter(|p| p.kind == ParamKind::Continuous).collect();
    let mut v = Vec::new();
    let gx0 = w * 0.5 - cols as f32 * 33.0;
    for (k, p) in cont.iter().enumerate() {
        let (cx, cy) = (k % cols, k / cols);
        let row_n = (cont.len() - cy * cols).min(cols);
        let x = gx0 + 66.0 * (cx as f32 + 0.5) + (cols - row_n) as f32 * 33.0;
        v.push(knob_at(p.id, Ctl::Knob, x, 106.0 + 80.0 * cy as f32 + 28.0, 18.0));
    }
    let mut y = 106.0 + 80.0 * cont.len().div_ceil(cols) as f32 + 4.0;
    for p in info.params.iter().filter(|p| p.kind != ParamKind::Continuous) {
        let (ctl, h) = match p.kind {
            ParamKind::Choice(o) if o.len() > 2 => {
                let c = o.len().min(4);
                (Ctl::Seg(c), 15.0 + 24.0 * o.len().div_ceil(c) as f32)
            }
            _ => (Ctl::Lever, 38.0),
        };
        v.push(place(p.id, ctl, at(12.0, y, w - 12.0, y + h)));
        y += h + 8.0;
    }
    Design { size: vec2(w, y + 4.0 + FOOT), sil: Sil::Round(CornerRadius::same(6)), hx: 16.0, hy: 0.0, ne: 6.0, emblem: None, places: v }
}

fn silhouette(p: &Painter, r: Rect, sil: Sil, fill: Color32, shadow: f32) {
    let poly = |pts: Vec<Pos2>| {
        p.add(Shape::convex_polygon(pts.iter().map(|q| *q + vec2(shadow, shadow)).collect(), INK, Stroke::NONE));
        p.add(Shape::convex_polygon(pts, fill, Stroke::new(LINE, INK)));
    };
    match sil {
        Sil::Round(cr) => {
            p.rect_filled(r.translate(vec2(shadow, shadow)), cr, INK);
            p.rect(r, cr, fill, Stroke::new(LINE, INK), StrokeKind::Inside);
        }
        Sil::Chamfer(c) => {
            let r = r.shrink(LINE * 0.5);
            poly(vec![pos2(r.left() + c, r.top()), r.right_top(), pos2(r.right(), r.bottom() - c), pos2(r.right() - c, r.bottom()), r.left_bottom(), pos2(r.left(), r.top() + c)]);
        }
        Sil::Slant(d) => {
            let r = r.shrink(LINE * 0.5);
            poly(vec![pos2(r.left(), r.top() + d), r.right_top(), r.right_bottom(), r.left_bottom()]);
        }
        Sil::Rack => {
            p.rect_filled(r.translate(vec2(shadow, shadow)), 8, INK);
            p.rect(r, 8, fill, Stroke::new(LINE, INK), StrokeKind::Inside);
            let ear = lerp_color(fill, INK, 0.14);
            for left in [true, false] {
                let e = if left { Rect::from_min_size(r.min, vec2(18.0, r.height())) } else { Rect::from_min_size(pos2(r.right() - 18.0, r.top()), vec2(18.0, r.height())) };
                let cr = if left { CornerRadius { nw: 8, sw: 8, ne: 0, se: 0 } } else { CornerRadius { ne: 8, se: 8, nw: 0, sw: 0 } };
                p.rect(e, cr, ear, Stroke::new(LINE, INK), StrokeKind::Inside);
                for y in [r.top() + 96.0, r.bottom() - 96.0] {
                    let c = pos2(e.center().x, y);
                    p.circle(c, 4.5, PAPER, Stroke::new(1.5, INK));
                    p.line_segment([c - vec2(2.5, 2.5), c + vec2(2.5, 2.5)], Stroke::new(1.5, INK));
                }
            }
        }
    }
}

/// Star-shaped fill as a triangle fan from `c`.
fn fan(p: &Painter, c: Pos2, pts: &[Pos2], fill: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(c, fill);
    for &q in pts {
        m.colored_vertex(q, fill);
    }
    let n = pts.len() as u32;
    for i in 0..n {
        m.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(Shape::mesh(m));
}

fn norm_of(s: &Slot, id: &str) -> f32 {
    s.info.params.iter().position(|p| p.id == id).map_or(0.0, |i| s.info.params[i].to_norm(s.params.get(i)))
}
fn value_of(s: &Slot, id: &str) -> f32 {
    s.info.params.iter().position(|p| p.id == id).map_or(0.0, |i| s.params.get(i))
}

fn emblem(ui: &Ui, p: &Painter, s: &Slot, em: Emblem, r: Rect, lk: &Look, now: f64, on_t: f32) {
    let t = now as f32;
    let live = 0.25 + 0.75 * on_t;
    match em {
        Emblem::Jaws => {
            p.rect_filled(r.translate(vec2(3.0, 3.0)), 4, INK.gamma_multiply(0.35));
            p.rect(r, 4, INK, Stroke::NONE, StrokeKind::Inside);
            let drive = norm_of(s, "drive");
            let teeth = 11;
            let tw = r.width() / teeth as f32;
            let gap = 10.0 + (1.0 - drive) * (r.height() * 0.3);
            let th = (r.height() - gap) * 0.5;
            for k in 0..teeth {
                let x = r.left() + tw * k as f32;
                let j = (t * 11.0 + k as f32 * 1.7).sin() * 2.0 * drive * live;
                p.add(Shape::convex_polygon(vec![pos2(x + 1.0, r.top() + 3.0), pos2(x + tw - 1.0, r.top() + 3.0), pos2(x + tw * 0.5, r.top() + 3.0 + th + j)], CARD, Stroke::NONE));
                let x2 = x + tw * 0.5;
                if x2 + tw <= r.right() + 0.5 {
                    p.add(Shape::convex_polygon(vec![pos2(x2 + 1.0, r.bottom() - 3.0), pos2(x2 + tw * 0.5, r.bottom() - 3.0 - th - j), pos2(x2 + tw - 1.0, r.bottom() - 3.0)], CARD, Stroke::NONE));
                }
            }
            let amp = (gap * 0.5 - 1.5).max(0.0);
            if amp > 0.5 {
                let k = 1.0 + drive * 9.0;
                let pts: Vec<Pos2> = (0..=60)
                    .map(|i| {
                        let f = i as f32 / 60.0;
                        let y = (k * (f * TAU * 3.0 + t * 4.0 * live).sin()).tanh() / k.tanh();
                        pos2(r.left() + 6.0 + f * (r.width() - 12.0), r.center().y + y * amp)
                    })
                    .collect();
                p.add(Shape::line(pts, Stroke::new(2.0, YELLOW)));
            }
        }
        Emblem::Blob => {
            let fz = norm_of(s, "fuzz");
            let c = r.center();
            let base = r.width() * 0.5 - 6.0;
            let pts: Vec<Pos2> = (0..64)
                .map(|i| {
                    let a = i as f32 / 64.0 * TAU;
                    let w = 0.045 * (3.0 * a + t * 1.3 * live).sin() + 0.035 * (5.0 * a - t * 1.9 * live).sin() * (0.4 + fz);
                    c + vec2(a.cos(), a.sin()) * base * (1.0 + w)
                })
                .collect();
            for (i, q) in pts.iter().enumerate().step_by(2) {
                let d = (*q - c).normalized();
                let len = 3.0 + 7.0 * fz * (0.6 + 0.4 * (t * 7.0 * live + i as f32).sin());
                p.line_segment([*q + d * 3.0, *q + d * (3.0 + len)], Stroke::new(2.0, INK));
            }
            let sh: Vec<Pos2> = pts.iter().map(|q| *q + vec2(4.0, 4.0)).collect();
            fan(p, c + vec2(4.0, 4.0), &sh, INK);
            fan(p, c, &pts, lk.accent);
            p.add(Shape::closed_line(pts, Stroke::new(LINE, INK)));
        }
        Emblem::Waves => {
            p.rect(r, 4, lerp_color(INK, CARD, 0.07), Stroke::new(1.5, CARD.gamma_multiply(0.3)), StrokeKind::Inside);
            let bars: [(&str, f32, Color32); 4] = [("sub2", 0.75, BLUE), ("sub1", 1.5, SKY), ("dry", 3.0, CARD), ("up", 6.0, YELLOW)];
            for (id, cyc, col) in bars {
                let a = norm_of(s, id) * (r.height() * 0.5 - 6.0);
                let pts: Vec<Pos2> = (0..=72)
                    .map(|i| {
                        let f = i as f32 / 72.0;
                        pos2(r.left() + 6.0 + f * (r.width() - 12.0), r.center().y - a * (f * TAU * cyc - t * 1.6 * live).sin())
                    })
                    .collect();
                p.add(Shape::line(pts, Stroke::new(if a > 0.5 { 2.5 } else { 1.0 }, if a > 0.5 { col } else { col.gamma_multiply(0.3) })));
            }
        }
        Emblem::Ghost => {
            p.rect(r, 6, INK, Stroke::NONE, StrokeKind::Inside);
            for k in 0..4 {
                let y0 = r.top() + 10.0 + k as f32 * (r.height() - 20.0) / 3.0;
                let amp = 1.6 * live * (1.0 - k as f32 * 0.2);
                let pts: Vec<Pos2> = (0..=40)
                    .map(|i| {
                        let f = i as f32 / 40.0;
                        pos2(r.left() + 8.0 + f * (r.width() - 16.0), y0 + amp * (f * PI).sin() * (t * (18.0 + k as f32 * 5.0)).sin())
                    })
                    .collect();
                p.add(Shape::line(pts, Stroke::new(1.0 + (3 - k) as f32 * 0.5, CARD.gamma_multiply(0.3))));
            }
            let gx = r.center().x + (t * 0.6 * live).sin() * r.width() * 0.26;
            let gy = r.center().y + (t * 2.2).sin() * 3.0 * live;
            let (hw, hh) = (15.0, 20.0);
            let mut pts: Vec<Pos2> = (0..=16).map(|i| {
                let a = PI + PI * i as f32 / 16.0;
                pos2(gx + hw * a.cos(), gy - 4.0 + hw * a.sin())
            }).collect();
            for i in 0..=12 {
                let f = i as f32 / 12.0;
                let wob = (f * TAU * 1.5 + t * 6.0).sin() * 3.0;
                pts.push(pos2(gx + hw - f * hw * 2.0, gy + hh - 4.0 + wob.abs() * -1.0 + 1.5));
            }
            let ga = 0.55 + 0.4 * norm_of(s, "rebuild");
            fan(p, pos2(gx, gy), &pts, CARD.gamma_multiply(ga));
            p.circle_filled(pos2(gx - 5.5, gy - 5.0), 2.8, INK);
            p.circle_filled(pos2(gx + 5.5, gy - 5.0), 2.8, INK);
            p.circle_stroke(pos2(gx, gy + 4.0), 2.2, Stroke::new(1.5, INK));
            let clef = pos2(r.right() - 26.0, r.center().y);
            p.add(Shape::line(arc_points(clef + vec2(-2.0, -2.0), 9.0, -PI * 0.95, PI * 0.55), Stroke::new(3.0, YELLOW)));
            p.circle_filled(clef + vec2(-8.0, -4.0), 3.2, YELLOW);
            p.circle_filled(clef + vec2(13.0, -7.0), 2.0, YELLOW);
            p.circle_filled(clef + vec2(13.0, 2.0), 2.0, YELLOW);
        }
        Emblem::Spiral => {
            let c = r.center();
            let ro = r.width() * 0.5 - 4.0;
            let rate = value_of(s, "rate").max(0.01);
            let dir = if value_of(s, "mode").round() as i32 == 2 { -1.0 } else { 1.0 };
            let dt = ui.input(|i| i.stable_dt).min(0.1);
            let ph = ui.ctx().memory_mut(|m| {
                let ph = m.data.get_temp_mut_or_default::<f32>(Id::new(("spiral", s.id)));
                *ph = (*ph + dt * rate.powf(0.6) * 0.6 * TAU * dir * on_t) % TAU;
                *ph
            });
            p.circle_filled(c + vec2(4.0, 4.0), ro, INK);
            p.circle(c, ro, PAPER, Stroke::new(LINE, INK));
            let turns = 0.8 + norm_of(s, "depth") * 1.0;
            let ri = 44.0;
            for (k, col) in [(0.0, INK), (PI, lk.accent)] {
                let pts: Vec<Pos2> = (0..=90)
                    .map(|i| {
                        let f = i as f32 / 90.0;
                        let a = ph + k + f * turns * TAU;
                        c + vec2(a.cos(), a.sin()) * (ri + f * (ro - ri - 5.0))
                    })
                    .collect();
                p.add(Shape::line(pts, Stroke::new(3.0, col)));
            }
        }
        Emblem::Arch => {
            let size = norm_of(s, "size");
            let frozen = value_of(s, "freeze") >= 0.5;
            let h = r.height() * (0.72 + 0.28 * size);
            let rad = r.width() * 0.5;
            let base = r.bottom();
            let arch = |inset: f32, hh: f32| -> Vec<Pos2> {
                let rr = rad - inset;
                let cy = base - hh + rad;
                let mut v = vec![pos2(r.left() + inset, base - inset * 0.6), pos2(r.right() - inset, base - inset * 0.6)];
                v.extend((0..=24).map(|i| {
                    let a = PI * i as f32 / 24.0;
                    pos2(r.center().x + rr * a.cos(), cy - rr * a.sin())
                }));
                v
            };
            let outer = arch(0.0, h);
            p.add(Shape::convex_polygon(outer.iter().map(|q| *q + vec2(4.0, 4.0)).collect(), INK, Stroke::NONE));
            p.add(Shape::convex_polygon(outer, if frozen { lerp_color(BLUE, CARD, 0.45) } else { BLUE }, Stroke::new(LINE, INK)));
            p.add(Shape::closed_line(arch(10.0, h - 4.0), Stroke::new(1.5, CARD.gamma_multiply(0.55))));
            let glow = 0.35 + 0.65 * (norm_of(s, "shimmer") * 0.6 + norm_of(s, "decay") * 0.4);
            const STARS: [(f32, f32); 8] = [(0.3, 0.25), (0.62, 0.18), (0.45, 0.42), (0.74, 0.5), (0.25, 0.6), (0.55, 0.7), (0.38, 0.85), (0.7, 0.82)];
            for (i, (fx, fy)) in STARS.iter().enumerate() {
                let q = pos2(r.left() + fx * r.width(), base - h + 10.0 + fy * (h - 24.0));
                let tw = if frozen { 1.0 } else { 0.5 + 0.5 * (t * (1.3 + i as f32 * 0.41) + i as f32 * 2.1).sin() * live };
                let sz = 1.5 + 3.5 * tw * glow;
                let col = if frozen { CARD } else { lerp_color(SKY, YELLOW, tw * glow) };
                p.line_segment([q - vec2(sz, 0.0), q + vec2(sz, 0.0)], Stroke::new(1.5, col));
                p.line_segment([q - vec2(0.0, sz), q + vec2(0.0, sz)], Stroke::new(1.5, col));
            }
        }
    }
}

impl App {
    pub(super) fn pedal_body(&mut self, ui: &mut Ui, s: &Arc<Slot>, r: Rect, now: f64, alpha: f32, lifted: bool) -> Option<CardEvent> {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r));
        child.multiply_opacity(alpha);
        let ui = &mut child;
        let ctx = ui.ctx().clone();
        let info = s.info;
        let d = design(info);
        let o = r.min.to_vec2();
        let mut ev = None;
        let on = !s.bypass.load(Relaxed);
        let on_t = ctx.animate_bool_with_time(Id::new(("on", s.id)), on, 0.2);
        let lk = look(info.id);
        let p = ui.painter().clone();
        let shadow = if lifted { 12.0 } else { SHADOW + 1.0 };
        let fill = lerp_color(PAPER, lk.body, 1.0 - 0.25 * (1.0 - on_t));
        silhouette(&p, r, d.sil, fill, shadow);

        // header: drag handle
        let head = Rect::from_min_size(r.min, vec2(r.width(), d.hy + 64.0));
        let hr = ui.interact(head, Id::new(("head", s.id)), Sense::click_and_drag());
        if hr.drag_started() {
            if let Some(ptr) = local_ptr(ui) {
                ev = Some(CardEvent::DragStart(s.id, ptr.x - r.left()));
            }
        }
        if hr.drag_stopped() {
            ev = Some(CardEvent::DragEnd);
        }
        if hr.hovered() {
            ctx.set_cursor_icon(if hr.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
        }
        let hovered_card = local_ptr(ui).is_some_and(|q| r.contains(q));
        p.text(pos2(r.left() + d.hx, r.top() + d.hy + 24.0), Align2::LEFT_CENTER, info.name, display(19.0), lk.text);
        p.text(pos2(r.left() + d.hx, r.top() + d.hy + 44.0), Align2::LEFT_CENTER, info.tagline.to_uppercase(), cond(12.5), lk.text.gamma_multiply(0.7));

        // preset pill
        let pill = Rect::from_min_size(pos2(r.left() + d.hx - 4.0, r.top() + d.hy + 70.0), vec2(r.width() - 2.0 * (d.hx - 4.0), 22.0));
        let pr = ui.interact(pill, Id::new(("preset", s.id)), Sense::click());
        let ph = ctx.animate_bool_with_time(Id::new(("pill_h", s.id)), pr.hovered(), 0.1);
        let preset = s.preset.lock().unwrap().clone().unwrap_or_else(|| "CUSTOM".into());
        p.rect(pill, 99, lerp_color(lerp_color(lk.text, lk.body, 0.85), lk.text, ph * 0.12), Stroke::new(1.5, lk.text.gamma_multiply(0.6)), StrokeKind::Inside);
        p.text(pill.center(), Align2::CENTER_CENTER, format!("◆ {} ▾", preset.to_uppercase()), cond(13.0), lk.text);
        if pr.clicked() {
            ev = Some(CardEvent::Preset(s.id, pill.left_bottom() + vec2(0.0, 4.0)));
        }
        if pr.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        if let Some((em, er)) = d.emblem {
            emblem(ui, &p, s, em, er.translate(o), &lk, now, on_t);
        }

        // controls
        let touching = ctx.input(|i| i.pointer.any_down());
        for pl in &d.places {
            let Some(pi) = info.params.iter().position(|q| q.id == pl.id) else { continue };
            let spec = &info.params[pi];
            let v = s.params.get(pi);
            let fl = self.flash((s.id, pi), v, now, touching);
            let a = pl.at.translate(o);
            let id = Id::new(("pc", s.id, pi));
            let nv = match pl.ctl {
                Ctl::Hero => controls::hero_knob(ui, a.center(), a.width() * 0.5, id, spec, v, &lk, fl, false),
                Ctl::HeroOn(accent) => controls::hero_knob(ui, a.center(), a.width() * 0.5, id, spec, v, &Look { accent, ..lk }, fl, true),
                Ctl::Knob => controls::skirt_knob(ui, a.center(), a.width() * 0.5, id, spec, v, &lk, fl),
                Ctl::VFader(cap) => controls::fader(ui, a, id, spec, v, &lk, fl, cap, true),
                Ctl::HFader => controls::fader(ui, a, id, spec, v, &lk, fl, CARD, false),
                Ctl::Seg(cols) => controls::segmented(ui, a, id, spec, v, &lk, cols, fl),
                Ctl::Lever => controls::lever(ui, a, id, spec, v, &lk, fl),
            };
            if let Some(nv) = nv {
                let _ = self.e.set_param(Some(s.id), spec.id, nv, 0.0);
                self.prev.insert((s.id, pi), (spec.clamp(nv), -10.0));
            }
        }

        // footswitch + LED
        let fc = pos2(r.center().x, r.bottom() - 46.0);
        let fr = ui.interact(Rect::from_center_size(fc, vec2(56.0, 56.0)), Id::new(("foot", s.id)), Sense::click());
        let press = ctx.animate_bool_with_time(Id::new(("press", s.id)), fr.is_pointer_button_down_on(), 0.06);
        p.circle_filled(fc + vec2(3.0, 3.0), 22.0, INK);
        let fc2 = fc + vec2(3.0, 3.0) * press;
        p.circle(fc2, 22.0, Color32::from_rgb(0xD9, 0xD4, 0xCA), Stroke::new(LINE, INK));
        p.circle(fc2, 14.0, Color32::from_rgb(0xEE, 0xEA, 0xE2), Stroke::new(2.0, INK));
        p.circle_filled(fc2 - vec2(4.0, 4.0), 3.0, Color32::WHITE);
        if fr.clicked() {
            let _ = self.e.set_bypass(s.id, on);
        }
        if fr.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let led = pos2(fc.x - 54.0, fc.y);
        if on_t > 0.0 {
            for k in 1..4 {
                p.circle_filled(led, 6.0 + k as f32 * 4.0 * on_t, RED.gamma_multiply(0.12 * on_t));
            }
        }
        p.circle(led, 6.5, lerp_color(Color32::from_rgb(0x55, 0x1a, 0x10), RED, on_t), Stroke::new(2.0, INK));
        if !on {
            p.text(pos2(fc.x, r.bottom() - 5.0), Align2::CENTER_BOTTOM, "BYPASSED", cond(11.0), lk.text);
        }

        // remove, kept inside the silhouette's top-right corner
        let xa = ctx.animate_bool_with_time(Id::new(("xa", s.id)), hovered_card && self.drag.is_none(), 0.15);
        if xa > 0.01 {
            let inset = 18.0 + d.ne * 0.3;
            let xr = Rect::from_center_size(pos2(r.right() - inset, r.top() + inset), vec2(22.0, 22.0));
            let xh = ctx.animate_bool_with_time(Id::new(("xh", s.id)), local_ptr(ui).is_some_and(|q| xr.contains(q)), 0.1);
            let mut px = p.clone();
            px.multiply_opacity(xa);
            px.rect_filled(xr.translate(vec2(2.0, 2.0)), 3, INK);
            let xr2 = xr.translate(-vec2(1.0, 1.0) * xh);
            px.rect(xr2, 3, YELLOW, Stroke::new(2.0, INK), StrokeKind::Inside);
            let k = 4.5;
            px.line_segment([xr2.center() - vec2(k, k), xr2.center() + vec2(k, k)], Stroke::new(2.5, INK));
            px.line_segment([xr2.center() + vec2(-k, k), xr2.center() + vec2(k, -k)], Stroke::new(2.5, INK));
            let xresp = ui.interact(xr, Id::new(("rm", s.id)), Sense::click());
            if xresp.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if xa > 0.5 && xresp.clicked() {
                ev = Some(CardEvent::Remove(s.id));
            }
        }
        ev
    }
}

pub(super) fn columns(info: &prozess_core::EffectInfo) -> usize {
    let n = info.params.iter().filter(|p| p.kind == ParamKind::Continuous).count();
    if info.category == Category::Amp {
        n.clamp(4, 5)
    } else if n <= 4 {
        2
    } else if n <= 9 {
        3
    } else {
        4
    }
}

pub(super) fn card_size_body(s: &Slot) -> Vec2 {
    design(s.info).size
}
