#![allow(deprecated)]
//! Neo-brutalist UI: hand-painted pedals, knobs, fretboard and timeline on egui.

use crate::engine::{Engine, Slot, EFFECTS, PEAK_HOP};
use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontFamily, FontId, Id, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2};
use prozess_core::{Category, ParamKind, ParamSpec};
use std::collections::HashMap;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;

mod amp;
mod pedals;
mod timeline;
mod controls;

const PAPER: Color32 = Color32::from_rgb(0xF3, 0xEE, 0xE4);
const CARD: Color32 = Color32::from_rgb(0xFF, 0xFC, 0xF5);
const INK: Color32 = Color32::from_rgb(0x12, 0x12, 0x12);
const BLUE: Color32 = Color32::from_rgb(0x2D, 0x5B, 0xFF);
const SKY: Color32 = Color32::from_rgb(0x9E, 0xC1, 0xFF);
const RED: Color32 = Color32::from_rgb(0xFF, 0x44, 0x2B);
const YELLOW: Color32 = Color32::from_rgb(0xFF, 0xD0, 0x24);
const MUTED: Color32 = Color32::from_rgb(0x7D, 0x77, 0x6C);
const LINE: f32 = 2.5;
const SHADOW: f32 = 5.0;

const OPEN_MIDI: [i32; 6] = [40, 45, 50, 55, 59, 64];
const STRING_NAMES: [&str; 6] = ["E", "A", "D", "G", "B", "e"];

fn display(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("display".into()))
}
fn cond(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("cond".into()))
}
fn body(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn note_name(midi: i32) -> String {
    const N: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    if midi <= 0 {
        return "–".into();
    }
    format!("{}{}", N[(midi % 12) as usize], midi / 12 - 1)
}

#[derive(Clone, Copy)]
struct Look {
    body: Color32,
    text: Color32,
    accent: Color32,
}

fn look(id: &str) -> Look {
    match id {
        "distortion" => Look { body: RED, text: INK, accent: INK },
        "fuzz" => Look { body: YELLOW, text: INK, accent: RED },
        "octave" => Look { body: INK, text: CARD, accent: YELLOW },
        "bass" => Look { body: BLUE, text: CARD, accent: YELLOW },
        "reverb" => Look { body: SKY, text: INK, accent: BLUE },
        "phaser" => Look { body: CARD, text: INK, accent: RED },
        _ => Look { body: INK, text: CARD, accent: YELLOW },
    }
}

fn model_color(name: &str) -> Color32 {
    match name.to_ascii_lowercase().as_str() {
        "blue" => BLUE,
        "red" => RED,
        "yellow" => YELLOW,
        _ => SKY,
    }
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

fn ease_out_back(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let c1 = 1.70158;
    let c3 = c1 + 1.0;
    1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
}

/// Hard-shadow brutalist box.
fn slab(p: &egui::Painter, r: Rect, fill: Color32, shadow: f32, radius: u8) {
    if shadow > 0.0 {
        p.rect_filled(r.translate(vec2(shadow, shadow)), radius, INK);
    }
    p.rect(r, radius, fill, Stroke::new(LINE, INK), StrokeKind::Inside);
}

/// Pressable brutalist button: lifts on hover, sinks into its shadow when pressed.
fn button(ui: &mut Ui, r: Rect, id: Id, label: &str, fill: Color32, text: Color32, font: FontId) -> egui::Response {
    let (resp, rr) = button_face(ui, r, id, fill);
    ui.painter().text(rr.center(), Align2::CENTER_CENTER, label, font, text);
    resp
}

fn button_face(ui: &mut Ui, r: Rect, id: Id, fill: Color32) -> (egui::Response, Rect) {
    let resp = ui.interact(r, id, Sense::click());
    let target = if resp.is_pointer_button_down_on() { 0.0 } else if resp.hovered() { SHADOW } else { SHADOW * 0.6 };
    let s = ui.ctx().animate_value_with_time(id.with("press"), target, 0.08);
    let off = vec2(1.0, 1.0) * ((SHADOW - s) * 0.8 - 1.6);
    let p = ui.painter();
    p.rect_filled(r.translate(vec2(SHADOW, SHADOW) * 0.8), 4, INK);
    let rr = r.translate(off);
    p.rect(rr, 4, fill, Stroke::new(LINE, INK), StrokeKind::Inside);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    (resp, rr)
}

fn chip(ui: &mut Ui, r: Rect, id: Id, label: &str, active: bool, accent: Color32) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click());
    let a = ui.ctx().animate_bool_with_time(id.with("chip"), active, 0.15);
    let h = ui.ctx().animate_bool_with_time(id.with("hov"), resp.hovered(), 0.1);
    let p = ui.painter();
    let fill = lerp_color(lerp_color(CARD, PAPER, h * 0.6), accent, a);
    let lift = 2.0 * a;
    p.rect_filled(r.translate(vec2(2.0, 2.0)), 3, INK);
    let rr = r.translate(vec2(-lift, -lift) * 0.5);
    p.rect(rr, 3, fill, Stroke::new(2.0, INK), StrokeKind::Inside);
    let tc = if a > 0.5 && (accent == BLUE || accent == INK || accent == RED) { CARD } else { INK };
    p.text(rr.center(), Align2::CENTER_CENTER, label, cond(14.0), tc);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn switch(ui: &mut Ui, r: Rect, id: Id, on: bool, accent: Color32) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click());
    let t = ui.ctx().animate_bool_with_time(id.with("sw"), on, 0.16);
    let p = ui.painter();
    p.rect_filled(r.translate(vec2(2.0, 2.0)), 99, INK);
    p.rect(r, 99, lerp_color(CARD, accent, t), Stroke::new(2.0, INK), StrokeKind::Inside);
    let rad = r.height() * 0.5 - 4.0;
    let x = r.left() + 4.0 + rad + (r.width() - 8.0 - rad * 2.0) * ease_out_back(t);
    p.circle(pos2(x, r.center().y), rad, CARD, Stroke::new(2.0, INK));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn arc_points(c: Pos2, r: f32, a0: f32, a1: f32) -> Vec<Pos2> {
    let n = ((a1 - a0).abs() * r / 3.0).ceil().max(2.0) as usize;
    (0..=n).map(|i| {
        let a = a0 + (a1 - a0) * i as f32 / n as f32;
        pos2(c.x + r * a.cos(), c.y + r * a.sin())
    }).collect()
}

const KNOB_A0: f32 = std::f32::consts::PI * 0.75;
const KNOB_SWEEP: f32 = std::f32::consts::PI * 1.5;

/// Rotary knob. Drag vertically (shift = fine), scroll, double-click resets. Flashes when an agent moves it.
fn knob(ui: &mut Ui, c: Pos2, r: f32, id: Id, spec: &ParamSpec, value: f32, lk: &Look, flash: f32) -> Option<f32> {
    let hit = Rect::from_center_size(c, vec2(r * 2.0 + 14.0, r * 2.0 + 30.0)).translate(vec2(0.0, 8.0));
    let resp = ui.interact(hit, id, Sense::click_and_drag());
    let mut out = None;
    let norm = spec.to_norm(value);
    if resp.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        let d = (resp.drag_delta().x - resp.drag_delta().y) / if fine { 900.0 } else { 200.0 };
        let acc = ui.ctx().memory_mut(|m| {
            let a = m.data.get_temp_mut_or_insert_with(id.with("acc"), || norm);
            *a = (*a + d).clamp(0.0, 1.0);
            *a
        });
        out = Some(spec.from_norm(acc));
    } else {
        ui.ctx().memory_mut(|m| m.data.insert_temp(id.with("acc"), norm));
    }
    if resp.hovered() && !resp.dragged() {
        let s = ui.input(|i| i.smooth_scroll_delta.y);
        if s.abs() > 0.1 {
            out = Some(spec.from_norm(norm + s / 600.0));
            ui.input_mut(|i| i.smooth_scroll_delta.y = 0.0);
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    if resp.double_clicked() {
        out = Some(spec.default);
    }
    let shown = ui.ctx().animate_value_with_time(id.with("anim"), out.map(|v| spec.to_norm(v)).unwrap_or(norm), if resp.dragged() { 0.0 } else { 0.14 });

    let p = ui.painter();
    let active = resp.dragged() || resp.hovered();
    p.add(Shape::line(arc_points(c, r + 6.0, KNOB_A0, KNOB_A0 + KNOB_SWEEP), Stroke::new(2.0, lk.text.gamma_multiply(0.25))));
    if shown > 0.002 {
        p.add(Shape::line(arc_points(c, r + 6.0, KNOB_A0, KNOB_A0 + KNOB_SWEEP * shown), Stroke::new(4.0, lk.accent)));
    }
    if flash > 0.01 {
        p.circle_stroke(c, r + 10.0 + 6.0 * (1.0 - flash), Stroke::new(3.0 * flash, BLUE.gamma_multiply(flash)));
    }
    p.circle_filled(c + vec2(2.5, 2.5), r, INK);
    p.circle(c, r, if active { Color32::WHITE } else { CARD }, Stroke::new(LINE, INK));
    let a = KNOB_A0 + KNOB_SWEEP * shown;
    let dir = vec2(a.cos(), a.sin());
    p.line_segment([c + dir * r * 0.25, c + dir * (r - 4.0)], Stroke::new(3.5, INK));
    let text = if active { spec.format(out.unwrap_or(value)) } else { spec.name.to_uppercase() };
    p.text(pos2(c.x, c.y + r + 16.0), Align2::CENTER_CENTER, text, cond(13.5), lk.text);
    out
}

fn meter(p: &egui::Painter, r: Rect, level: f32, vertical: bool) {
    p.rect(r, 3, CARD, Stroke::new(2.0, INK), StrokeKind::Inside);
    let db = prozess_core::dsp::gain_to_db(level).clamp(-60.0, 0.0);
    let t = (db + 60.0) / 60.0;
    let inner = r.shrink(3.0);
    let fill = if db > -1.0 { RED } else if db > -9.0 { YELLOW } else { BLUE };
    let bar = if vertical {
        Rect::from_min_max(pos2(inner.left(), inner.bottom() - inner.height() * t), inner.max)
    } else {
        Rect::from_min_max(inner.min, pos2(inner.left() + inner.width() * t, inner.bottom()))
    };
    if t > 0.0 {
        p.rect_filled(bar, 1, fill);
    }
}

#[derive(Clone, PartialEq)]
enum Menu {
    Input,
    Output,
    Preset(u32),
    SynthPreset,
}

pub struct App {
    e: Arc<Engine>,
    timeline: bool,
    extras: bool,
    palette: bool,
    menu: Option<(Menu, Pos2)>,
    appear: HashMap<u32, f64>,
    drag: Option<(u32, f32)>,
    meters: [f32; 2],
    beat_seen: (u64, f64),
    taps: Vec<f64>,
    prev: HashMap<(u32, usize), (f32, f64)>,
    calibrating: Option<(u8, f64)>,
    started: f64,
    springs: HashMap<u64, (f32, f32)>,
}

impl App {
    pub fn new(e: Arc<Engine>) -> Self {
        Self {
            e,
            timeline: false,
            extras: false,
            palette: false,
            menu: None,
            appear: HashMap::new(),
            drag: None,
            meters: [0.0; 2],
            beat_seen: (u64::MAX, 0.0),
            taps: Vec::new(),
            prev: HashMap::new(),
            calibrating: None,
            started: -1.0,
            springs: HashMap::new(),
        }
    }

    /// Flash intensity for a param that changed without the user touching it (an agent did it).
    /// Damped spring toward `target`; `zeta` < 1 overshoots a little.
    fn spring(&mut self, key: u64, target: f32, dt: f32, freq: f32, zeta: f32) -> f32 {
        let (x, v) = self.springs.entry(key).or_insert((target, 0.0));
        let w = std::f32::consts::TAU * freq;
        let steps = (dt / (1.0 / 240.0)).ceil().max(1.0) as usize;
        let h = dt / steps as f32;
        for _ in 0..steps {
            let a = w * w * (target - *x) - 2.0 * zeta * w * *v;
            *v += a * h;
            *x += *v * h;
        }
        if (target - *x).abs() < 0.01 && v.abs() < 0.01 {
            *x = target;
            *v = 0.0;
        }
        *x
    }

    fn flash(&mut self, key: (u32, usize), v: f32, now: f64, touching: bool) -> f32 {
        let entry = self.prev.entry(key).or_insert((v, -10.0));
        if (entry.0 - v).abs() > 1e-6 {
            if !touching && now - self.started > 1.0 {
                entry.1 = now;
            }
            entry.0 = v;
        }
        (1.0 - ((now - entry.1) / 0.9) as f32).clamp(0.0, 1.0)
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time);
        if self.started < 0.0 {
            self.started = now;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
        {
            let mut v = self.e.view_req.lock().unwrap();
            if let Some(t) = v.timeline.take() {
                self.timeline = t;
                self.extras &= !t;
            }
            if let Some(x) = v.drawer.take() {
                self.extras = x;
                self.timeline &= !x;
            }
            if let Some([w, h]) = v.size.take() {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(w, h)));
            }
            if let Some(p) = v.screenshot.take() {
                ctx.request_screenshot(move |img| {
                    let raw: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                    let _ = image::save_buffer(&p, &raw, img.width() as u32, img.height() as u32, image::ColorType::Rgba8);
                });
            }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.palette = false;
            self.menu = None;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Space)) && !ctx.egui_wants_keyboard_input() {
            let m = &self.e.shared.metro_on;
            m.store(!m.load(Relaxed), Relaxed);
        }

        let sh = self.e.shared.clone();
        let decay = (-ctx.input(|i| i.stable_dt).min(0.1) * 6.0).exp();
        for (m, a) in self.meters.iter_mut().zip([&sh.in_peak, &sh.out_peak]) {
            let v = a.get();
            a.set(0.0);
            *m = if v > *m { v } else { *m * decay };
        }

        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0, PAPER);
        paint_grain(ui.painter(), full);

        let top = Rect::from_min_size(full.min, vec2(full.width(), 86.0));
        let io = Rect::from_min_size(pos2(full.left() + 18.0, top.bottom() + 6.0), vec2(full.width() - 36.0, 90.0));
        let t_tl = ctx.animate_bool_with_time(Id::new("timeline_open"), self.timeline, 0.42);
        let t_ex = ctx.animate_bool_with_time(Id::new("extras_open"), self.extras, 0.42);
        let dock_t = ease_in_out(t_tl.max(t_ex));
        let dock_h = 310.0 * dock_t;
        let dock = Rect::from_min_max(pos2(full.left(), full.bottom() - dock_h), full.max);
        let main = Rect::from_min_max(pos2(full.left() + 18.0, io.bottom() + 14.0), pos2(full.right() - 18.0, dock.top() - 18.0));

        self.top_bar(ui, top, now);
        self.io_panel(ui, io);
        self.board(ui, main, now);
        if dock_h > 0.5 {
            let p = ui.painter();
            p.rect_filled(dock, 0, CARD);
            p.line_segment([dock.left_top(), dock.right_top()], Stroke::new(3.0, INK));
            let dock_full = Rect::from_min_size(dock.min, vec2(dock.width(), 310.0));
            let inner = Rect::from_min_size(pos2(dock.left() + 18.0, dock.top() + 16.0), vec2(dock.width() - 36.0, 310.0 - 34.0));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(dock));
            child.set_clip_rect(dock);
            if t_tl >= t_ex {
                self.timeline_panel(&mut child, dock_full, now);
            } else {
                let split = inner.left() + inner.width() * 0.5;
                self.strings_panel(&mut child, Rect::from_min_max(inner.min, pos2(split - 11.0, inner.bottom() - 4.0)), now);
                self.synth_panel(&mut child, Rect::from_min_max(pos2(split + 11.0, inner.top()), inner.max - vec2(4.0, 4.0)), now);
            }
        }
        self.palette_overlay(&ctx, full);
        self.menus(&ctx);
    }
}

fn paint_grain(p: &egui::Painter, r: Rect) {
    // ponytail: static dot grid stands in for film grain; a noise texture would look richer
    let step = 22.0;
    let mut y = r.top() + 11.0;
    while y < r.bottom() {
        let mut x = r.left() + 11.0;
        while x < r.right() {
            p.circle_filled(pos2(x, y), 0.9, INK.gamma_multiply(0.09));
            x += step;
        }
        y += step;
    }
}

impl App {
    fn top_bar(&mut self, ui: &mut Ui, r: Rect, now: f64) {
        let ctx = ui.ctx().clone();
        let drag = ui.interact(r, Id::new("titlebar"), Sense::click_and_drag());
        if drag.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        let p = ui.painter().clone();
        p.line_segment([pos2(r.left(), r.bottom()), pos2(r.right(), r.bottom())], Stroke::new(LINE, INK));

        let cy = r.top() + 46.0;
        // logo (center)
        let tex = ctx.data_mut(|d| d.get_temp::<egui::TextureHandle>(Id::new("logo_tex"))).unwrap_or_else(|| {
            let img = image::load_from_memory(include_bytes!("../assets/logo.png")).unwrap().to_rgba8();
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img);
            let t = ctx.load_texture("logo", ci, egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR });
            ctx.data_mut(|d| d.insert_temp(Id::new("logo_tex"), t.clone()));
            t
        });
        let logo = Rect::from_center_size(pos2(r.center().x + 1.5, cy + 1.75), vec2(147.5, 65.5));
        p.image(tex.id(), logo, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);

        // metronome (left, aligned with the I/O strip)
        let beats_n = self.e.shared.metro_beats.load(Relaxed).clamp(1, 7) as f32;
        let m = Rect::from_min_size(pos2(r.left() + 18.0, cy - 22.0), vec2(232.0 + beats_n * 20.0, 44.0));
        self.metronome(ui, m, now);

        // right cluster
        let sh = self.e.shared.clone();
        let mut x = r.right() - 20.0;
        let rec_on = sh.recording.load(Relaxed);
        let tl = Rect::from_min_max(pos2(x - 128.0, cy - 22.0), pos2(x, cy + 22.0));
        let (tr, face) = button_face(ui, tl, Id::new("tlbtn"), if self.timeline { INK } else { CARD });
        let tc = if self.timeline { CARD } else { INK };
        let flip = ui.ctx().animate_bool_with_time(Id::new("tl_arrow"), self.timeline, 0.2) * 2.0 - 1.0;
        let ac = pos2(face.left() + 22.0, face.center().y);
        let f = -flip;
        let tri = [ac + vec2(-6.0, 4.0 * f), ac + vec2(6.0, 4.0 * f), ac + vec2(0.0, -5.0 * f)];
        p.add(Shape::convex_polygon(if f >= 0.0 { tri.to_vec() } else { vec![tri[1], tri[0], tri[2]] }, tc, Stroke::NONE));
        p.text(pos2(face.center().x + 10.0, face.center().y), Align2::CENTER_CENTER, "TIMELINE", cond(17.0), tc);
        if tr.clicked() {
            self.timeline = !self.timeline;
            self.extras = false;
        }
        let ex = Rect::from_center_size(pos2(tl.left() - 26.0, tl.center().y), vec2(32.0, 32.0));
        let er = ui.interact(ex, Id::new("extras_btn"), Sense::click());
        let et = ui.ctx().animate_bool_with_time(Id::new("extras_btn_t"), self.extras, 0.15);
        p.circle_filled(ex.center() + vec2(2.0, 2.0), 16.0, INK);
        p.circle(ex.center(), 16.0, lerp_color(CARD, INK, et), Stroke::new(2.0, INK));
        let ic = lerp_color(INK, CARD, et);
        for k in 0..3 {
            let xk = ex.center().x - 6.0 + k as f32 * 6.0;
            p.line_segment([pos2(xk, ex.center().y - 7.0), pos2(xk, ex.center().y + 7.0)], Stroke::new(1.5, ic));
        }
        if er.clicked() {
            self.extras = !self.extras;
            self.timeline = false;
        }
        if er.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        er.on_hover_text("Strings · Synth (experimental)");
        x = ex.left() - 14.0;
        let rec = Rect::from_center_size(pos2(x - 22.0, cy), vec2(44.0, 44.0));
        let resp = ui.interact(rec, Id::new("rec"), Sense::click());
        let pulse = if rec_on { 0.5 + 0.5 * (now * 5.0).sin() as f32 } else { 0.0 };
        p.circle_filled(rec.center() + vec2(4.0, 4.0), 20.0, INK);
        p.circle(rec.center(), 20.0, if rec_on { lerp_color(RED, YELLOW, pulse * 0.4) } else { CARD }, Stroke::new(LINE, INK));
        p.circle_filled(rec.center(), if rec_on { 7.0 } else { 9.0 }, if rec_on { CARD } else { RED });
        if resp.clicked() {
            self.e.record(!rec_on);
            if !rec_on {
                self.timeline = true;
                self.extras = false;
            }
        }
        if resp.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp.on_hover_text("Record the processed output");
        x = rec.left() - 16.0;

        let cpu = sh.cpu.get();
        let bx = Rect::from_min_size(pos2(x - 92.0, cy - 22.0), vec2(92.0, 44.0));
        slab(&p, bx, if cpu > 0.7 { RED } else { CARD }, SHADOW, 4);
        p.text(pos2(bx.left() + 12.0, cy), Align2::LEFT_CENTER, "CPU", cond(13.0), MUTED);
        p.text(pos2(bx.right() - 12.0, cy), Align2::RIGHT_CENTER, format!("{:.0}%", cpu * 100.0), display(20.0), INK);
    }

    fn metronome(&mut self, ui: &mut Ui, r: Rect, now: f64) {
        let sh = self.e.shared.clone();
        let p = ui.painter().clone();
        slab(&p, r, CARD, SHADOW, 4);
        let on = sh.metro_on.load(Relaxed);
        let beats = sh.metro_beats.load(Relaxed).max(1);
        let beat = sh.beat.load(Relaxed);
        if beat != self.beat_seen.0 {
            self.beat_seen = (beat, now);
        }
        let flash = if on { (-(now - self.beat_seen.1) * 7.0).exp() as f32 } else { 0.0 };

        let play = Rect::from_center_size(pos2(r.left() + 25.0, r.center().y), vec2(28.0, 28.0));
        let pr = ui.interact(play, Id::new("metro_play"), Sense::click());
        let t = ui.ctx().animate_bool_with_time(Id::new("metro_on"), on, 0.15);
        p.circle(play.center(), 14.0, lerp_color(CARD, BLUE, t), Stroke::new(2.0, INK));
        if on {
            p.rect_filled(Rect::from_center_size(play.center(), vec2(9.0, 9.0)), 1, CARD);
        } else {
            let c = play.center();
            p.add(Shape::convex_polygon(vec![c + vec2(-3.5, -6.0), c + vec2(6.5, 0.0), c + vec2(-3.5, 6.0)], INK, Stroke::NONE));
        }
        if pr.clicked() {
            sh.metro_on.store(!on, Relaxed);
            self.e.touch();
        }
        if pr.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        // BPM: drag or scroll
        let bpm_r = Rect::from_min_size(pos2(r.left() + 48.0, r.top() + 4.0), vec2(76.0, r.height() - 8.0));
        let br = ui.interact(bpm_r, Id::new("bpm"), Sense::click_and_drag());
        let mut bpm = sh.metro_bpm.get();
        if br.dragged() {
            bpm += (br.drag_delta().x - br.drag_delta().y) * 0.25;
        }
        if br.hovered() {
            bpm += ui.input(|i| i.smooth_scroll_delta.y) * 0.05;
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if br.double_clicked() {
            bpm = 120.0;
        }
        let bpm = bpm.clamp(30.0, 300.0);
        if (bpm - sh.metro_bpm.get()).abs() > 1e-4 {
            sh.metro_bpm.set(bpm);
            self.e.touch();
        }
        let shown_bpm = sh.metro_bpm.get().round();
        let num = p.text(pos2(bpm_r.left() + 2.0, r.center().y), Align2::LEFT_CENTER, format!("{shown_bpm:.0}"), display(20.0), INK);
        p.text(pos2(num.right() + 4.0, num.bottom() - 2.0), Align2::LEFT_BOTTOM, "BPM", cond(11.0), MUTED);

        // beat cells
        let cells = Rect::from_min_max(pos2(bpm_r.right() + 4.0, r.top() + 12.0), pos2(r.right() - 104.0, r.bottom() - 12.0));
        let n = beats as usize;
        let w = (cells.width() - (n as f32 - 1.0) * 5.0) / n as f32;
        let cur = (beat % beats as u64) as usize;
        for i in 0..n {
            let c = pos2(cells.left() + i as f32 * (w + 5.0) + w * 0.5, cells.center().y);
            let lit = on && i == cur;
            let k = if lit { 0.35 + 0.65 * flash } else { 0.0 };
            let base = if i == 0 { RED } else { YELLOW };
            p.circle(c, 7.0, lerp_color(CARD, base, k), Stroke::new(2.0, INK));
        }
        let cr = ui.interact(cells, Id::new("beats_cells"), Sense::click());
        if cr.clicked() {
            let next = if beats >= 7 { 2 } else { beats + 1 };
            sh.metro_beats.store(next, Relaxed);
            self.e.touch();
        }
        cr.on_hover_text("Click to change beats per bar");

        // tap
        let tap = Rect::from_center_size(pos2(r.right() - 72.0, r.center().y), vec2(46.0, 26.0));
        if button(ui, tap, Id::new("tap"), "TAP", YELLOW, INK, cond(14.0)).clicked() {
            self.taps.retain(|t| now - t < 2.5);
            self.taps.push(now);
            if self.taps.len() >= 2 {
                let span = self.taps.last().unwrap() - self.taps[0];
                let b = 60.0 * (self.taps.len() - 1) as f64 / span;
                sh.metro_bpm.set((b as f32).clamp(30.0, 300.0));
                self.e.touch();
            }
        }
        // volume mini knob
        let vk = pos2(r.right() - 25.0, r.center().y - 5.0);
        let spec = ParamSpec::new("vol", "VOL", 0.0, 1.0, 0.5, "");
        let lk = Look { body: CARD, text: INK, accent: BLUE };
        if let Some(v) = knob_small(ui, vk, 10.0, Id::new("metro_vol"), &spec, sh.metro_volume.get(), &lk) {
            sh.metro_volume.set(v);
            self.e.touch();
        }
    }

    fn io_panel(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        let sh = self.e.shared.clone();
        let io = self.e.io.lock().unwrap().clone();
        let lk = Look { body: CARD, text: INK, accent: BLUE };
        let ch_n = io.input.as_ref().map(|d| d.channels).unwrap_or(1).clamp(1, 6);
        let chips_w = (58.0 + 31.0 * ch_n as f32).max(118.0);
        let width = 12.0 + 50.0 + 8.0 + 230.0 + 12.0 + chips_w + 14.0 + 3.0 * 60.0 + 8.0 + 130.0 + 14.0;
        let r = Rect::from_min_size(r.min, vec2(width, r.height()));
        slab(&p, r, CARD, SHADOW, 4);
        let row = |i: usize| r.top() + 10.0 + i as f32 * 36.0;
        let mut x = r.left() + 12.0;
        for (i, (t, c)) in [("IN", BLUE), ("OUT", RED)].iter().enumerate() {
            let tag = Rect::from_min_size(pos2(x, row(i) + 3.0), vec2(50.0, 24.0));
            p.rect(tag, 3, *c, Stroke::new(2.0, INK), StrokeKind::Inside);
            p.text(tag.center(), Align2::CENTER_CENTER, *t, display(13.0), CARD);
        }
        x += 58.0;
        let dev_in = Rect::from_min_size(pos2(x, row(0)), vec2(230.0, 30.0));
        let dev_out = Rect::from_min_size(pos2(x, row(1)), vec2(230.0, 30.0));
        let name = io.input.as_ref().map(|d| d.name.clone()).unwrap_or_else(|| "No input".into());
        if device_box(ui, dev_in, Id::new("in_dev"), &name, io.input.as_ref().map(|d| !d.builtin).unwrap_or(false)).clicked() {
            self.menu = Some((Menu::Input, dev_in.left_bottom() + vec2(0.0, 6.0)));
        }
        let name = io.output.as_ref().map(|d| d.name.clone()).unwrap_or_else(|| "No output".into());
        if device_box(ui, dev_out, Id::new("out_dev"), &name, io.output.as_ref().map(|d| !d.builtin).unwrap_or(false)).clicked() {
            self.menu = Some((Menu::Output, dev_out.left_bottom() + vec2(0.0, 6.0)));
        }
        x += 242.0;

        let want = sh.input_channel.load(Relaxed);
        let active = sh.active_channel.load(Relaxed) as i32;
        let cy = row(0) + 2.0;
        let auto = Rect::from_min_size(pos2(x, cy), vec2(52.0, 26.0));
        if chip(ui, auto, Id::new("ch_auto"), "AUTO", want < 0, YELLOW).clicked() {
            sh.input_channel.store(-1, Relaxed);
            self.e.touch();
        }
        for c in 0..ch_n as i32 {
            let cr = Rect::from_min_size(pos2(x + 57.0 + c as f32 * 31.0, cy), vec2(26.0, 26.0));
            if chip(ui, cr, Id::new(("ch", c)), &(c + 1).to_string(), want == c, BLUE).clicked() {
                sh.input_channel.store(c, Relaxed);
                self.e.touch();
            }
            if want < 0 && active == c {
                p.circle_filled(cr.center_top() + vec2(0.0, -4.0), 3.0, RED);
            }
        }
        let mon = Rect::from_min_size(pos2(x, row(1) + 3.0), vec2(46.0, 24.0));
        let monitor = sh.monitor.load(Relaxed);
        if switch(ui, mon, Id::new("monitor"), monitor, YELLOW).clicked() {
            sh.monitor.store(!monitor, Relaxed);
        }
        p.text(pos2(mon.right() + 8.0, mon.center().y), Align2::LEFT_CENTER, "MONITOR", cond(13.0), INK);
        x += chips_w + 14.0;

        let ky = r.top() + 39.0;
        let specs = [
            (ParamSpec::new("input_gain_db", "Gain", -24.0, 24.0, 0.0, "dB"), &sh.input_gain_db, BLUE),
            (ParamSpec::new("gate_db", "Gate", -100.0, -30.0, -100.0, "dB"), &sh.gate_db, BLUE),
            (ParamSpec::new("master_db", "Master", -60.0, 12.0, -3.0, "dB"), &sh.master_db, RED),
        ];
        for (k, (spec, a, accent)) in specs.iter().enumerate() {
            let l = Look { accent: *accent, ..lk };
            if let Some(v) = knob(ui, pos2(x + 26.0 + k as f32 * 60.0, ky), 18.0, Id::new(("io_knob", k)), spec, a.get(), &l, 0.0) {
                a.set(v);
                self.e.touch();
            }
        }
        x += 188.0;

        meter(&p, Rect::from_min_size(pos2(x, row(0) + 7.0), vec2(130.0, 16.0)), self.meters[0], false);
        meter(&p, Rect::from_min_size(pos2(x, row(1) + 7.0), vec2(130.0, 16.0)), self.meters[1], false);

        let status = match &io.error {
            Some(e) => e.clone(),
            None if self.meters[0] > 0.9 => "INPUT CLIPPING — LOWER GAIN".into(),
            None if io.sample_rate > 0 => String::new(),
            None => "Starting audio…".into(),
        };
        let bad = io.error.is_some() || self.meters[0] > 0.9;
        p.text(pos2(r.right() + 18.0, row(1) + 15.0), Align2::LEFT_CENTER, status, mono(11.5), if bad { RED } else { MUTED });
    }

    fn board(&mut self, ui: &mut Ui, r: Rect, now: f64) {
        let ctx = ui.ctx().clone();
        let p = ui.painter().clone();
        p.text(r.left_top() + vec2(2.0, 12.0), Align2::LEFT_CENTER, "PEDALBOARD", display(20.0), INK);
        let chain = self.e.chain();
        p.text(r.left_top() + vec2(168.0, 13.0), Align2::LEFT_CENTER, format!("{} IN CHAIN · DRAG TO REORDER", chain.len()), cond(14.0), MUTED);
        let add = Rect::from_min_size(pos2(r.right() - 150.0, r.top() - 2.0), vec2(146.0, 32.0));
        if button(ui, add, Id::new("add_pedal"), "+ ADD PEDAL", BLUE, CARD, cond(17.0)).clicked() {
            self.palette = true;
        }

        let area = Rect::from_min_max(pos2(r.left(), r.top() + 42.0), r.max);
        let sizes: Vec<Vec2> = chain.iter().map(|s| card_size(s)).collect();
        let gap = 38.0;
        let start = 46.0;
        let total = start + sizes.iter().map(|s| s.x + gap).sum::<f32>() + 60.0;
        let tallest = sizes.iter().map(|s| s.y).fold(0.0, f32::max) + 30.0;
        let fit_h = area.height() / tallest;
        let dt = ctx.input(|i| i.stable_dt).min(1.0 / 30.0);
        let scale = self.spring(u64::MAX, fit_h.min(1.0).max(0.3), dt, 2.2, 1.0).clamp(0.3, 1.0);
        let local = Rect::from_min_size(area.min, area.size() / scale);

        let layer = egui::Area::new(Id::new("board_layer")).order(egui::Order::Middle).fixed_pos(area.min).constrain(false).show(&ctx, |ui| {
        ui.set_clip_rect(local);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(local));
        egui::ScrollArea::horizontal().id_salt("board").auto_shrink([false, false]).show(&mut child, |ui| {
            let (canvas, _) = ui.allocate_exact_size(vec2(total.max(local.width()), local.height() - 14.0), Sense::hover());
            let p = ui.painter().clone();
            let base_y = canvas.top() + 6.0;
            let pointer = local_ptr(ui);

            // layout order with the dragged card's placeholder moved to the pointer
            let mut order: Vec<usize> = (0..chain.len()).collect();
            let mut drop_index = None;
            if let (Some((did, grab)), Some(ptr)) = (self.drag, pointer) {
                if let Some(di) = chain.iter().position(|s| s.id == did) {
                    order.retain(|&i| i != di);
                    let px = ptr.x - grab + sizes[di].x * 0.5;
                    let mut x = canvas.left() + start;
                    let mut k = order.len();
                    for (j, &i) in order.iter().enumerate() {
                        if px < x + sizes[i].x * 0.5 {
                            k = j;
                            break;
                        }
                        x += sizes[i].x + gap;
                    }
                    order.insert(k, di);
                    drop_index = Some(k);
                }
            }
            let mut targets = vec![0.0; chain.len()];
            let mut x = canvas.left() + start;
            for &i in &order {
                targets[i] = x;
                x += sizes[i].x + gap;
            }
            let xs: Vec<f32> = chain.iter().enumerate().map(|(i, s)| canvas.left() + self.spring(s.id as u64, targets[i] - canvas.left(), dt, 2.6, 0.78)).collect();

            // cables
            let level = self.meters[0].max(self.meters[1]).min(1.0);
            let cable_y = base_y + 56.0;
            let mut prev_x = canvas.left() + 4.0;
            let ordered: Vec<usize> = order.clone();
            jack(&p, pos2(prev_x + 8.0, cable_y), "IN");
            prev_x += 16.0;
            for &i in &ordered {
                cable(&p, pos2(prev_x, cable_y), pos2(xs[i], cable_y), now, level);
                prev_x = xs[i] + sizes[i].x;
            }
            cable(&p, pos2(prev_x, cable_y), pos2(prev_x + 30.0, cable_y), now, level);
            jack(&p, pos2(prev_x + 38.0, cable_y), "OUT");

            if chain.is_empty() {
                p.text(pos2(canvas.left() + 120.0, cable_y + 70.0), Align2::LEFT_CENTER, "Empty chain. Add a pedal, or ask your agent for a tone.", body(16.0), MUTED);
            }

            let mut released = None;
            let mut draw_last = None;
            for (i, s) in chain.iter().enumerate() {
                let born = *self.appear.entry(s.id).or_insert(now);
                let t = ((now - born) / 0.45) as f32;
                let dy = (1.0 - ease_out_back(t)) * 40.0;
                let mut pos = pos2(xs[i], base_y + dy);
                let dragging = self.drag.map(|d| d.0) == Some(s.id);
                if dragging {
                    if let Some(ptr) = pointer {
                        pos = pos2(ptr.x - self.drag.unwrap().1, base_y - 8.0);
                    }
                    draw_last = Some((i, pos));
                    continue;
                }
                let alpha = t.clamp(0.0, 1.0);
                if let Some(ev) = self.pedal(ui, s, Rect::from_min_size(pos, sizes[i]), now, alpha, false) {
                    released = released.or(Some(ev));
                }
            }
            if let Some((i, pos)) = draw_last {
                if let Some(ev) = self.pedal(ui, &chain[i], Rect::from_min_size(pos, sizes[i]), now, 1.0, true) {
                    released = released.or(Some(ev));
                }
            }
            match released {
                Some(CardEvent::DragStart(id, grab)) => self.drag = Some((id, grab)),
                Some(CardEvent::DragEnd) => {
                    if let (Some((id, _)), Some(k)) = (self.drag.take(), drop_index) {
                        let _ = self.e.move_effect(id, k);
                    }
                }
                Some(CardEvent::Remove(id)) => {
                    let _ = self.e.remove_effect(id);
                    self.appear.remove(&id);
                }
                Some(CardEvent::Preset(id, pos)) => {
                    let g = ctx.layer_transform_to_global(ui.layer_id()).map_or(pos, |t| t * pos);
                    self.menu = Some((Menu::Preset(id), g));
                }
                None => {}
            }
            if self.drag.is_some() && !ctx.input(|i| i.pointer.any_down()) {
                self.drag = None;
            }
            wheel_to_x(ui, local);
        });
        });
        ctx.set_transform_layer(layer.response.layer_id, egui::emath::TSTransform::new(area.min.to_vec2() * (1.0 - scale), scale));
    }

    fn strings_panel(&mut self, ui: &mut Ui, r: Rect, now: f64) {
        let p = ui.painter().clone();
        let sh = self.e.shared.clone();
        let st = self.e.strings.lock().unwrap().clone();
        slab(&p, r, CARD, SHADOW, 4);
        header(&p, r, "STRING SENSE", YELLOW);
        let s = st.state;

        // toggles
        let mut x = r.right() - 14.0;
        for (label, cell, id) in [("PER-STRING CH", &sh.midi_per_string, "pstr"), ("MIDI OUT", &sh.midi_on, "midi"), ("DETECT", &sh.detector_on, "det")] {
            let w = 14.0 + label.len() as f32 * 7.2;
            let cr = Rect::from_min_max(pos2(x - w, r.top() + 12.0), pos2(x, r.top() + 36.0));
            let on = cell.load(Relaxed);
            if chip(ui, cr, Id::new(("stog", id)), label, on, if id == "midi" { BLUE } else { YELLOW }).clicked() {
                cell.store(!on, Relaxed);
                self.e.touch();
            }
            x = cr.left() - 8.0;
        }

        // big note + tuner
        let tuner = Rect::from_min_size(pos2(r.left() + 14.0, r.top() + 50.0), vec2(150.0, r.height() - 64.0));
        let note = s.note.round() as i32;
        let cents = ((s.note - s.note.round()) * 100.0).clamp(-50.0, 50.0);
        let alive = ui.ctx().animate_bool_with_time(Id::new("note_alive"), s.active, 0.2);
        p.rect(tuner, 3, lerp_color(PAPER, YELLOW, alive * 0.9), Stroke::new(2.0, INK), StrokeKind::Inside);
        let nn = if s.freq > 0.0 { note_name(note) } else { "—".into() };
        p.text(tuner.center_top() + vec2(0.0, 46.0), Align2::CENTER_CENTER, nn, display(40.0), INK);
        let freq = if s.freq > 0.0 { format!("{:.1} Hz", s.freq) } else { "listening".into() };
        p.text(tuner.center_top() + vec2(0.0, 82.0), Align2::CENTER_CENTER, freq, mono(12.0), INK.gamma_multiply(0.7));
        let bar = Rect::from_min_size(pos2(tuner.left() + 12.0, tuner.top() + 104.0), vec2(tuner.width() - 24.0, 14.0));
        p.rect(bar, 2, CARD, Stroke::new(1.5, INK), StrokeKind::Inside);
        p.line_segment([bar.center_top(), bar.center_bottom()], Stroke::new(1.5, INK));
        let shown = ui.ctx().animate_value_with_time(Id::new("cents"), cents, 0.08);
        let nx = bar.center().x + shown / 50.0 * bar.width() * 0.5;
        let in_tune = cents.abs() < 5.0 && s.active;
        p.rect_filled(Rect::from_center_size(pos2(nx, bar.center().y), vec2(6.0, 20.0)), 1, if in_tune { BLUE } else { RED });
        p.text(pos2(tuner.center().x, bar.bottom() + 14.0), Align2::CENTER_CENTER, if s.active { format!("{:+.0} ¢", cents) } else { String::new() }, cond(13.0), INK);
        let string_label = s.string.map(|i| format!("STRING {} · {}", 6 - i as usize, STRING_NAMES[i as usize % 6])).unwrap_or_else(|| "STRING —".into());
        p.text(pos2(tuner.center().x, tuner.bottom() - 16.0), Align2::CENTER_CENTER, string_label, cond(14.0), INK);
        let conf = Rect::from_min_size(pos2(tuner.left() + 12.0, tuner.bottom() - 34.0), vec2((tuner.width() - 24.0) * s.confidence.clamp(0.0, 1.0), 4.0));
        p.rect_filled(conf, 0, INK);

        // fretboard
        let fb = Rect::from_min_max(pos2(tuner.right() + 48.0, r.top() + 50.0), pos2(r.right() - 14.0, r.bottom() - 70.0));
        let frets = 22;
        let fx = |f: f32| -> f32 {
            let scale = 1.0 - 2f32.powf(-f / 12.0);
            let max = 1.0 - 2f32.powf(-(frets as f32) / 12.0);
            fb.left() + fb.width() * scale / max
        };
        p.rect_filled(fb.translate(vec2(3.0, 3.0)), 2, INK);
        p.rect(fb, 2, Color32::from_rgb(0x2A, 0x24, 0x1E), Stroke::new(LINE, INK), StrokeKind::Inside);
        for f in [3, 5, 7, 9, 15, 17, 19, 21] {
            let cx = (fx(f as f32 - 1.0) + fx(f as f32)) * 0.5;
            p.circle_filled(pos2(cx, fb.center().y), 4.0, CARD.gamma_multiply(0.7));
        }
        let c12 = (fx(11.0) + fx(12.0)) * 0.5;
        p.circle_filled(pos2(c12, fb.top() + fb.height() * 0.3), 4.0, CARD.gamma_multiply(0.7));
        p.circle_filled(pos2(c12, fb.top() + fb.height() * 0.7), 4.0, CARD.gamma_multiply(0.7));
        for f in 1..=frets {
            let x = fx(f as f32);
            p.line_segment([pos2(x, fb.top()), pos2(x, fb.bottom())], Stroke::new(if f == 12 { 2.5 } else { 1.5 }, Color32::from_rgb(0xBD, 0xB6, 0xA8)));
        }
        p.rect_filled(Rect::from_min_size(fb.min, vec2(7.0, fb.height())), 0, CARD);
        let sy = |i: usize| fb.bottom() - fb.height() * (i as f32 + 0.5) / 6.0;
        for i in 0..6 {
            let prob = s.string_probs[i].clamp(0.0, 1.0);
            let hot = s.active && s.string == Some(i as u8);
            let ht = ui.ctx().animate_bool_with_time(Id::new(("str_hot", i)), hot, 0.12);
            let vib = if hot { ((now * 60.0).sin() as f32) * 1.2 * alive } else { 0.0 };
            let y = sy(i);
            let col = lerp_color(Color32::from_rgb(0xC9, 0xC2, 0xB4), YELLOW, ht);
            p.add(Shape::line((0..=40).map(|k| {
                let t = k as f32 / 40.0;
                pos2(fb.left() + fb.width() * t, y + vib * (t * std::f32::consts::PI).sin())
            }).collect(), Stroke::new(1.0 + (5 - i) as f32 * 0.45 + ht, col)));
            let lab = Rect::from_center_size(pos2(fb.left() - 24.0, y), vec2(26.0, fb.height() / 6.0 - 3.0));
            p.rect(lab, 2, lerp_color(CARD, YELLOW, ht.max(prob * 0.6)), Stroke::new(1.5, INK), StrokeKind::Inside);
            p.text(lab.center(), Align2::CENTER_CENTER, STRING_NAMES[i], cond(13.0), INK);
        }
        // history trail + live note
        let n_hist = st.history.len();
        for (k, (nt, string, _)) in st.history.iter().enumerate().rev().take(8) {
            let fret = *nt as i32 - OPEN_MIDI[*string as usize % 6];
            if (0..=frets).contains(&fret) {
                let a = (k + 9).saturating_sub(n_hist) as f32 / 9.0;
                let x = if fret == 0 { fb.left() + 3.0 } else { (fx(fret as f32 - 1.0) + fx(fret as f32)) * 0.5 };
                p.circle_filled(pos2(x, sy(*string as usize % 6)), 5.0, SKY.gamma_multiply(a * 0.7));
            }
        }
        if let (true, Some(si)) = (s.active, s.string) {
            let fret = note - OPEN_MIDI[si as usize % 6];
            if (0..=frets).contains(&fret) {
                let x = if fret == 0 { fb.left() + 3.0 } else { (fx(fret as f32 - 1.0) + fx(fret as f32)) * 0.5 };
                let c = pos2(x, sy(si as usize % 6));
                let pulse = 0.5 + 0.5 * (now * 8.0).sin() as f32;
                p.circle_stroke(c, 11.0 + 4.0 * pulse, Stroke::new(2.0, RED.gamma_multiply(0.6)));
                p.circle(c, 9.0, RED, Stroke::new(2.0, INK));
                p.text(c, Align2::CENTER_CENTER, fret.to_string(), cond(11.0), CARD);
            }
        }
        // fret numbers
        for f in [3, 5, 7, 9, 12, 15, 17, 19, 21] {
            let cx = (fx(f as f32 - 1.0) + fx(f as f32)) * 0.5;
            p.text(pos2(cx, fb.bottom() + 14.0), Align2::CENTER_CENTER, f.to_string(), mono(10.0), MUTED);
        }

        // calibrate
        let cy = r.bottom() - 28.0;
        p.text(pos2(fb.left() - 37.0, cy), Align2::LEFT_CENTER, "CALIBRATE", cond(13.0), MUTED);
        let mut cx = fb.left() + 24.0;
        for i in 0..6 {
            let cr = Rect::from_min_size(pos2(cx, cy - 12.0), vec2(28.0, 24.0));
            let active = s.calibrating == Some(i as u8);
            if chip(ui, cr, Id::new(("cal", i)), STRING_NAMES[i], active, RED).on_hover_text("Click, then play a few clean notes on this string").clicked() {
                self.e.calibrate(i as u8);
                self.calibrating = Some((i as u8, now));
            }
            cx += 34.0;
        }
        let midi_txt = if st.midi_ok { "MIDI PORT: PROZESS GUITAR" } else { "MIDI PORT UNAVAILABLE" };
        p.text(pos2(r.left() + 200.0, r.top() + 24.0), Align2::LEFT_CENTER, midi_txt, mono(10.5), MUTED);
        if let Some(cs) = s.calibrating {
            p.text(pos2(cx + 10.0, cy), Align2::LEFT_CENTER, format!("PLAY 5 CLEAN NOTES ON {} · {:.0}%", STRING_NAMES[cs as usize % 6], s.calibration_progress * 100.0), cond(13.0), RED);
        }
    }

    fn synth_panel(&mut self, ui: &mut Ui, r: Rect, now: f64) {
        let ctx = ui.ctx().clone();
        let p = ui.painter().clone();
        let sh = self.e.shared.clone();
        let on = sh.synth_on.load(Relaxed);
        slab(&p, r, CARD, SHADOW, 4);
        header(&p, r, "SYNTH", BLUE);
        let sw = Rect::from_min_size(pos2(r.left() + 110.0, r.top() + 11.0), vec2(52.0, 26.0));
        if switch(ui, sw, Id::new("synth_on"), on, BLUE).clicked() {
            sh.synth_on.store(!on, Relaxed);
            self.e.touch();
        }
        let thru = sh.synth_through_fx.load(Relaxed);
        let route = Rect::from_min_size(pos2(sw.right() + 16.0, r.top() + 12.0), vec2(116.0, 24.0));
        if chip(ui, route, Id::new("route"), if thru { "THROUGH PEDALS" } else { "PARALLEL" }, thru, YELLOW).on_hover_text("Send the synth through the pedal chain, or mix it in parallel").clicked() {
            sh.synth_through_fx.store(!thru, Relaxed);
            self.e.touch();
        }
        let lk = Look { body: CARD, text: INK, accent: BLUE };
        let lvl = ParamSpec::new("level", "Synth", 0.0, 1.0, 0.7, "");
        let gtr = ParamSpec::new("guitar", "Guitar", 0.0, 1.0, 1.0, "");
        if let Some(v) = knob_small(ui, pos2(r.right() - 84.0, r.top() + 22.0), 12.0, Id::new("synth_lvl"), &lvl, sh.synth_level.get(), &lk) {
            sh.synth_level.set(v);
            self.e.touch();
        }
        if let Some(v) = knob_small(ui, pos2(r.right() - 30.0, r.top() + 22.0), 12.0, Id::new("gtr_lvl"), &gtr, sh.guitar_level.get(), &lk) {
            sh.guitar_level.set(v);
            self.e.touch();
        }

        // preset dropdown + engine selector
        let specs = prozess_synth::PARAMS;
        let pidx = |id: &str| specs.iter().position(|p| p.id == id);
        let current = self.e.synth_preset().unwrap_or_else(|| "Custom".into());
        let pill = Rect::from_min_size(pos2(r.left() + 14.0, r.top() + 54.0), vec2(190.0, 30.0));
        if device_box(ui, pill, Id::new("synth_preset"), &current.to_uppercase(), true).clicked() {
            self.menu = Some((Menu::SynthPreset, pill.left_bottom() + vec2(0.0, 6.0)));
        }
        let engine_i = pidx("engine").unwrap_or(0);
        let engine = sh.synth_params.get(engine_i) as usize;
        if let ParamKind::Choice(opts) = specs[engine_i].kind {
            let x0 = pill.right() + 14.0;
            let w = ((r.right() - 14.0 - x0) - (opts.len() as f32 - 1.0) * 6.0) / opts.len() as f32;
            let cols = [BLUE, RED, YELLOW, SKY];
            for (k, o) in opts.iter().enumerate() {
                let cr = Rect::from_min_size(pos2(x0 + k as f32 * (w + 6.0), pill.top()), vec2(w, 30.0));
                if chip(ui, cr, Id::new(("eng", k)), &o.to_uppercase(), engine == k, cols[k % 4]).clicked() {
                    let _ = self.e.set_param(None, "engine", k as f32, 0.0);
                    if !on {
                        sh.synth_on.store(true, Relaxed);
                    }
                }
            }
        }

        // engine-specific first, then shared controls
        let engine_ids: &[&str] = match engine {
            0 => &["shape", "sub", "noise", "sync", "detune"],
            1 => &["registration", "percussion", "click"],
            2 => &["tape_voice", "tape_age", "shape"],
            _ => &["fm_algo", "fm_index"],
        };
        let shared: &[&str] = &["mode", "rotary", "filter", "glide", "cutoff", "resonance", "filter_env", "filter_decay", "attack", "decay", "sustain", "release", "lfo_rate", "vibrato", "expression", "chorus", "width", "drive", "level"];
        let shown: Vec<usize> = engine_ids.iter().chain(shared.iter()).filter_map(|id| pidx(id)).collect();
        let choices: Vec<usize> = shown.iter().copied().filter(|&i| specs[i].kind != ParamKind::Continuous).collect();
        let knobs: Vec<usize> = shown.iter().copied().filter(|&i| specs[i].kind == ParamKind::Continuous).collect();

        let knob_area = Rect::from_min_max(pos2(r.left() + 6.0, pill.bottom() + 10.0), pos2(r.right() - 6.0, r.bottom() - 6.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(knob_area));
        let touching = ctx.input(|i| i.pointer.any_down());
        egui::ScrollArea::horizontal().id_salt("synth_knobs").auto_shrink([false, false]).show(&mut child, |ui| {
            let rows_fit = (((knob_area.height() - 8.0) / 32.0).floor() as usize).max(1);
            let choice_cols = choices.len().div_ceil(rows_fit);
            let choice_w = choice_cols as f32 * 150.0;
            let krows = 2usize;
            let kcols = knobs.len().div_ceil(krows);
            let pitch = ((knob_area.width() - choice_w - 16.0) / kcols.max(1) as f32).clamp(50.0, 66.0);
            let width = choice_w + kcols as f32 * pitch + 16.0;
            let (canvas, _) = ui.allocate_exact_size(vec2(width.max(knob_area.width()), knob_area.height() - 12.0), Sense::hover());
            let p = ui.painter().clone();
            for (n, &i) in choices.iter().enumerate() {
                let spec = &specs[i];
                let (col, row) = (n / rows_fit, n % rows_fit);
                let rr_ = Rect::from_min_size(pos2(canvas.left() + 8.0 + col as f32 * 150.0, canvas.top() + 2.0 + row as f32 * 32.0), vec2(140.0, 26.0));
                let v = sh.synth_params.get(i);
                let rr = ui.interact(rr_, Id::new(("sc", i)), Sense::click());
                p.rect(rr_, 3, if rr.hovered() { PAPER } else { CARD }, Stroke::new(1.5, INK), StrokeKind::Inside);
                p.text(rr_.left_center() + vec2(6.0, 0.0), Align2::LEFT_CENTER, spec.name.to_uppercase(), cond(12.0), MUTED);
                p.text(rr_.right_center() - vec2(6.0, 0.0), Align2::RIGHT_CENTER, format!("‹ {} ›", spec.format(v).to_uppercase()), cond(12.5), INK);
                if rr.clicked() || rr.secondary_clicked() {
                    let nv = match spec.kind {
                        ParamKind::Toggle => 1.0 - v.round(),
                        _ => ((v as i32 + if rr.secondary_clicked() { -1 } else { 1 }).rem_euclid(spec.max as i32 + 1)) as f32,
                    };
                    let _ = self.e.set_param(None, spec.id, nv, 0.0);
                }
                if rr.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
            }
            let row_h = 88.0;
            for (n, &i) in knobs.iter().enumerate() {
                let spec = &specs[i];
                let (col, row) = (n / krows, n % krows);
                let c = pos2(canvas.left() + choice_w + 10.0 + pitch * 0.5 + col as f32 * pitch, canvas.top() + 26.0 + row as f32 * row_h);
                let v = sh.synth_params.get(i);
                let fl = self.flash((u32::MAX, i), v, now, touching);
                let accent = if engine_ids.contains(&spec.id) { RED } else { BLUE };
                let lk_k = Look { accent, ..lk };
                if let Some(nv) = knob(ui, c, 18.0, Id::new(("sk", i)), spec, v, &lk_k, fl) {
                    let _ = self.e.set_param(None, spec.id, nv, 0.0);
                    self.prev.insert((u32::MAX, i), (spec.clamp(nv), -10.0));
                }
            }
            wheel_to_x(ui, knob_area);
        });
    }

    fn palette_overlay(&mut self, ctx: &egui::Context, full: Rect) {
        let t = ctx.animate_bool_with_time(Id::new("palette_open"), self.palette, 0.22);
        if t <= 0.001 {
            return;
        }
        egui::Area::new(Id::new("palette")).order(egui::Order::Foreground).fixed_pos(full.min).show(ctx, |ui| {
            let bg = ui.interact(full, Id::new("palette_bg"), Sense::click());
            let p = ui.painter().clone();
            p.rect_filled(full, 0, INK.gamma_multiply(0.45 * t));
            let size = vec2(820.0, 480.0);
            let r = Rect::from_center_size(full.center() + vec2(0.0, (1.0 - ease_out_back(t)) * 60.0), size);
            let mut pp = p.clone();
            pp.multiply_opacity(t);
            slab(&pp, r, PAPER, 10.0, 6);
            pp.text(r.left_top() + vec2(24.0, 32.0), Align2::LEFT_CENTER, "ADD TO CHAIN", display(24.0), INK);
            pp.text(r.right_top() + vec2(-24.0, 32.0), Align2::RIGHT_CENTER, "ESC TO CLOSE", cond(14.0), MUTED);
            let cols = 4;
            let cw = (size.x - 48.0 - (cols as f32 - 1.0) * 16.0) / cols as f32;
            let ch = 176.0;
            let mut any = false;
            for (k, info) in EFFECTS.iter().enumerate() {
                let (cx, cy) = (k % cols, k / cols);
                let cr = Rect::from_min_size(r.min + vec2(24.0 + cx as f32 * (cw + 16.0), 64.0 + cy as f32 * (ch + 16.0)), vec2(cw, ch));
                let lk = if info.category == Category::Amp { Look { body: INK, text: CARD, accent: YELLOW } } else { look(info.id) };
                let resp = ui.interact(cr, Id::new(("pal", k)), Sense::click());
                let h = ui.ctx().animate_bool_with_time(Id::new(("palh", k)), resp.hovered(), 0.12);
                let rr = cr.translate(vec2(-3.0, -3.0) * h);
                pp.rect_filled(cr.translate(vec2(5.0, 5.0)), 5, INK);
                pp.rect(rr, 5, lk.body, Stroke::new(LINE, INK), StrokeKind::Inside);
                pp.text(rr.left_top() + vec2(14.0, 24.0), Align2::LEFT_CENTER, info.name, display(17.0), lk.text);
                pp.text(rr.left_top() + vec2(14.0, 46.0), Align2::LEFT_CENTER, info.tagline.to_uppercase(), cond(12.5), lk.text.gamma_multiply(0.75));
                let galley = ui.painter().layout(first_sentence(info.description), body(12.5), lk.text, rr.width() - 28.0);
                pp.galley(rr.left_top() + vec2(14.0, 64.0), galley, lk.text);
                let kind = if info.category == Category::Amp { "AMP" } else { "PEDAL" };
                pp.text(rr.left_bottom() + vec2(14.0, -16.0), Align2::LEFT_CENTER, format!("{kind} · {} PRESETS", info.presets.len()), cond(12.0), lk.text);
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() && t > 0.5 {
                    let _ = self.e.add_effect(info.id, None, None);
                    self.palette = false;
                    any = true;
                }
            }
            if bg.clicked() && !any {
                if let Some(ptr) = ui.ctx().pointer_interact_pos() {
                    if !r.contains(ptr) {
                        self.palette = false;
                    }
                }
            }
        });
    }

    fn menus(&mut self, ctx: &egui::Context) {
        let Some((menu, pos)) = self.menu.clone() else { return };
        let items: Vec<(String, bool)> = match &menu {
            Menu::Input | Menu::Output => {
                let io = self.e.io.lock().unwrap();
                let (list, cur) = if menu == Menu::Input { (&io.inputs, &io.input) } else { (&io.outputs, &io.output) };
                list.iter().map(|d| (d.name.clone(), cur.as_ref().map(|c| c.name == d.name).unwrap_or(false))).collect()
            }
            Menu::SynthPreset => {
                let cur = self.e.synth_preset();
                prozess_synth::PRESETS.iter().map(|p| (p.name.to_string(), cur.as_deref() == Some(p.name))).collect()
            }
            Menu::Preset(id) => match self.e.slot(*id) {
                Some(s) => {
                    let cur = s.preset.lock().unwrap().clone();
                    s.info.presets.iter().map(|p| (p.name.to_string(), cur.as_deref() == Some(p.name))).collect()
                }
                None => Vec::new(),
            },
        };
        let mut close = false;
        let mh = items.len() as f32 * 30.0 + 12.0;
        let pos = pos2(pos.x, pos.y.min(ctx.content_rect().bottom() - mh - 12.0).max(12.0));
        let resp = egui::Area::new(Id::new("menu")).order(egui::Order::Tooltip).fixed_pos(pos).show(ctx, |ui| {
            let w = 240.0;
            let h = items.len() as f32 * 30.0 + 12.0;
            let r = Rect::from_min_size(pos, vec2(w, h.max(40.0)));
            ui.allocate_rect(r, Sense::hover());
            let p = ui.painter().clone();
            slab(&p, r, CARD, SHADOW, 4);
            if items.is_empty() {
                p.text(r.center(), Align2::CENTER_CENTER, "Nothing here", body(13.0), MUTED);
            }
            for (k, (name, sel)) in items.iter().enumerate() {
                let ir = Rect::from_min_size(pos2(r.left() + 6.0, r.top() + 6.0 + k as f32 * 30.0), vec2(w - 12.0, 28.0));
                let resp = ui.interact(ir, Id::new(("mi", k)), Sense::click());
                let fill = if *sel { YELLOW } else if resp.hovered() { PAPER } else { CARD };
                p.rect_filled(ir, 2, fill);
                p.text(ir.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, name, body(14.0), INK);
                if resp.clicked() {
                    match &menu {
                        Menu::Input => self.e.set_devices(Some(name.clone()), None),
                        Menu::Output => self.e.set_devices(None, Some(name.clone())),
                        Menu::Preset(id) => {
                            let _ = self.e.load_preset(Some(*id), name, 120.0);
                        }
                        Menu::SynthPreset => {
                            let _ = self.e.load_preset(None, name, 0.0);
                            self.e.shared.synth_on.store(true, Relaxed);
                        }
                    }
                    close = true;
                }
            }
        });
        if close {
            self.menu = None;
        } else if ctx.input(|i| i.pointer.any_pressed()) {
            if let Some(ptr) = ctx.pointer_interact_pos() {
                if !resp.response.rect.contains(ptr) && ptr.distance(pos) > 40.0 {
                    self.menu = None;
                }
            }
        }
    }
}

enum CardEvent {
    DragStart(u32, f32),
    DragEnd,
    Remove(u32),
    Preset(u32, Pos2),
}

fn first_sentence(s: &str) -> String {
    let end = s.find(". ").map(|i| i + 1).unwrap_or(s.len()).min(150);
    let mut out: String = s.chars().take(end).collect();
    if end < s.len() && !out.ends_with('.') {
        out.push('…');
    }
    out
}

fn header(p: &egui::Painter, r: Rect, title: &str, color: Color32) {
    let tag = Rect::from_min_size(r.min + vec2(12.0, 12.0), vec2(title.len() as f32 * 11.5 + 22.0, 24.0));
    p.rect(tag, 2, color, Stroke::new(2.0, INK), StrokeKind::Inside);
    let tc = if color == YELLOW || color == SKY { INK } else { CARD };
    p.text(tag.center(), Align2::CENTER_CENTER, title, display(14.0), tc);
}

fn device_box(ui: &mut Ui, r: Rect, id: Id, name: &str, external: bool) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click());
    let h = ui.ctx().animate_bool_with_time(id.with("h"), resp.hovered(), 0.1);
    let p = ui.painter();
    p.rect_filled(r.translate(vec2(3.0, 3.0)), 3, INK);
    let rr = r.translate(vec2(-1.5, -1.5) * h);
    p.rect(rr, 3, lerp_color(CARD, PAPER, h), Stroke::new(2.0, INK), StrokeKind::Inside);
    p.circle_filled(rr.left_center() + vec2(14.0, 0.0), 5.0, if external { BLUE } else { MUTED });
    let mut label: String = name.chars().take(24).collect();
    if name.chars().count() > 24 {
        label.push('…');
    }
    p.text(rr.left_center() + vec2(28.0, 0.0), Align2::LEFT_CENTER, label, body(14.0), INK);
    p.text(rr.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, "▾", body(14.0), INK);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(if external { "Audio interface" } else { "Built-in device" })
}

fn knob_small(ui: &mut Ui, c: Pos2, r: f32, id: Id, spec: &ParamSpec, value: f32, lk: &Look) -> Option<f32> {
    let hit = Rect::from_center_size(c, vec2(r * 2.0 + 10.0, r * 2.0 + 10.0));
    let resp = ui.interact(hit, id, Sense::click_and_drag());
    let norm = spec.to_norm(value);
    let mut out = None;
    if resp.dragged() {
        out = Some(spec.from_norm(norm + (resp.drag_delta().x - resp.drag_delta().y) / 160.0));
    }
    if resp.hovered() {
        let s = ui.input(|i| i.smooth_scroll_delta.y);
        if s.abs() > 0.1 {
            out = Some(spec.from_norm(norm + s / 600.0));
            ui.input_mut(|i| i.smooth_scroll_delta.y = 0.0);
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    if resp.double_clicked() {
        out = Some(spec.default);
    }
    let n = out.map(|v| spec.to_norm(v)).unwrap_or(norm);
    let p = ui.painter();
    p.add(Shape::line(arc_points(c, r + 4.0, KNOB_A0, KNOB_A0 + KNOB_SWEEP), Stroke::new(1.5, INK.gamma_multiply(0.25))));
    if n > 0.002 {
        p.add(Shape::line(arc_points(c, r + 4.0, KNOB_A0, KNOB_A0 + KNOB_SWEEP * n), Stroke::new(3.0, lk.accent)));
    }
    p.circle(c, r, CARD, Stroke::new(2.0, INK));
    let a = KNOB_A0 + KNOB_SWEEP * n;
    p.line_segment([c, c + vec2(a.cos(), a.sin()) * (r - 2.0)], Stroke::new(2.5, INK));
    let label = if resp.hovered() || resp.dragged() { format!("{:.0}%", n * 100.0) } else { spec.name.to_uppercase() };
    p.text(c + vec2(0.0, r + 10.0), Align2::CENTER_CENTER, label, cond(10.5), INK);
    out
}

fn jack(p: &egui::Painter, c: Pos2, label: &str) {
    p.circle(c, 9.0, YELLOW, Stroke::new(LINE, INK));
    p.circle_filled(c, 3.0, INK);
    p.text(c + vec2(0.0, 20.0), Align2::CENTER_CENTER, label, cond(12.0), INK);
}

fn cable(p: &egui::Painter, a: Pos2, b: Pos2, now: f64, level: f32) {
    if b.x <= a.x {
        return;
    }
    p.line_segment([a, b], Stroke::new(5.0, INK));
    p.rect_filled(Rect::from_center_size(a + vec2(4.0, 0.0), vec2(8.0, 12.0)), 1, INK);
    p.rect_filled(Rect::from_center_size(b - vec2(4.0, 0.0), vec2(8.0, 12.0)), 1, INK);
    if level > 0.003 {
        let len = b.x - a.x;
        let phase = (now * 90.0) as f32 % 14.0;
        let mut x = a.x + phase;
        let alpha = (level * 6.0).clamp(0.2, 1.0);
        while x < b.x - 2.0 {
            p.circle_filled(pos2(x, a.y), 1.6, YELLOW.gamma_multiply(alpha));
            x += 14.0;
        }
        let _ = len;
    }
}

#[allow(dead_code)]
fn _corner(r: u8) -> CornerRadius {
    CornerRadius::same(r)
}

fn wheel_to_x(ui: &mut Ui, area: Rect) {
    let over = local_ptr(ui).is_some_and(|p| area.contains(p));
    let dy = ui.input(|i| i.smooth_scroll_delta.y);
    if over && dy.abs() > 0.1 {
        ui.scroll_with_delta(vec2(dy, 0.0));
        ui.input_mut(|i| i.smooth_scroll_delta.y = 0.0);
    }
}

fn local_ptr(ui: &Ui) -> Option<Pos2> {
    let p = ui.ctx().pointer_latest_pos()?;
    Some(ui.ctx().layer_transform_from_global(ui.layer_id()).map_or(p, |t| t * p))
}

fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) * 0.5 }
}

impl App {
    fn pedal(&mut self, ui: &mut Ui, s: &Arc<Slot>, r: Rect, now: f64, alpha: f32, lifted: bool) -> Option<CardEvent> {
        if s.info.category == Category::Amp {
            self.amp_card(ui, s, r, now, alpha, lifted)
        } else {
            self.pedal_body(ui, s, r, now, alpha, lifted)
        }
    }
}

fn card_size(s: &Slot) -> Vec2 {
    if s.info.category == Category::Amp {
        amp::amp_size(s)
    } else {
        pedals::card_size_body(s)
    }
}
