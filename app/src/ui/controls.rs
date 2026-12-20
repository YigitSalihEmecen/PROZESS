//! Pedal controls: chicken-head and skirted knobs, faders, segmented selectors, toggle levers.
use super::*;
use egui::{Painter, Response};
use std::f32::consts::TAU;

pub(super) fn ink_on(c: Color32) -> Color32 {
    let l = 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32;
    if l > 150.0 { INK } else { CARD }
}

pub(super) fn flash_color(lk: &Look) -> Color32 {
    if lk.body == BLUE { YELLOW } else { BLUE }
}

/// Exponential ease toward `target`, state kept in egui memory.
pub(super) fn ease_to(ui: &Ui, id: Id, target: f32, rate: f32) -> f32 {
    let dt = ui.input(|i| i.stable_dt).min(0.1);
    ui.ctx().memory_mut(|m| {
        let v = m.data.get_temp_mut_or_insert_with(id, || target);
        *v += (target - *v) * (1.0 - (-dt * rate).exp());
        if (target - *v).abs() < 1e-4 {
            *v = target;
        }
        *v
    })
}

/// Vertical wheel over the control; consumed so the board doesn't also scroll.
fn wheel(ui: &Ui, resp: &Response) -> f32 {
    if !resp.contains_pointer() || resp.dragged() || ui.ctx().dragged_id().is_some() {
        return 0.0;
    }
    let s = ui.input(|i| i.smooth_scroll_delta.y);
    if s.abs() > 0.1 {
        ui.ctx().input_mut(|i| i.smooth_scroll_delta.y = 0.0);
        s
    } else {
        0.0
    }
}

/// Relative drag (shift = fine), wheel and double-click-to-default. `px` = pixels for the full range.
fn turn(ui: &Ui, resp: &Response, id: Id, spec: &ParamSpec, norm: f32, delta: f32, px: f32) -> Option<f32> {
    let mut out = None;
    if resp.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        let d = delta / if fine { px * 4.5 } else { px };
        let acc = ui.ctx().memory_mut(|m| {
            let a = m.data.get_temp_mut_or_insert_with(id.with("acc"), || norm);
            *a = (*a + d).clamp(0.0, 1.0);
            *a
        });
        out = Some(spec.from_norm(acc));
    } else {
        ui.ctx().memory_mut(|m| m.data.insert_temp(id.with("acc"), norm));
    }
    let s = wheel(ui, resp);
    if s != 0.0 {
        out = Some(spec.from_norm(norm + s / 600.0));
    }
    if resp.double_clicked() {
        out = Some(spec.default);
    }
    out
}

fn fmt(spec: &ParamSpec, v: f32) -> String {
    if spec.unit.is_empty() && spec.kind == ParamKind::Continuous && spec.min == 0.0 && spec.max == 1.0 {
        format!("{:.0}%", v * 100.0)
    } else {
        spec.format(v).to_uppercase()
    }
}

/// Name normally (on a paper tag if `tag`); the value on an ink tag while hovered or dragged.
fn caption(p: &Painter, at: Pos2, spec: &ParamSpec, v: f32, active: bool, color: Color32, size: f32, tag: bool) {
    let (text, fill, fg) = if active { (fmt(spec, v), INK, CARD) } else { (spec.name.to_uppercase(), PAPER, INK) };
    if active || tag {
        let g = p.layout_no_wrap(text, cond(size), fg);
        let r = Rect::from_center_size(at, g.size() + vec2(10.0, 2.0));
        p.rect(r, 3, fill, Stroke::new(1.5, INK), StrokeKind::Inside);
        p.galley(r.center() - g.size() * 0.5, g, fg);
    } else {
        p.text(at, Align2::CENTER_CENTER, text, cond(size), color);
    }
}

pub(super) fn fit(p: &Painter, text: &str, font: FontId, max_w: f32) -> String {
    let mut s = text.to_uppercase();
    while s.chars().count() > 1 && p.layout_no_wrap(s.clone(), font.clone(), INK).size().x > max_w {
        s.pop();
    }
    s
}

fn hover_cursor(ui: &Ui, resp: &Response, icon: egui::CursorIcon) {
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(icon);
    }
}

/// Big chicken-head knob over a printed scale whose ticks light up with the value.
pub(super) fn hero_knob(ui: &mut Ui, c: Pos2, r: f32, id: Id, spec: &ParamSpec, v: f32, lk: &Look, flash: f32, tag: bool) -> Option<f32> {
    let resp = ui.interact(Rect::from_center_size(c + vec2(0.0, 9.0), vec2(r * 2.0 + 22.0, r * 2.0 + 40.0)), id, Sense::click_and_drag());
    let norm = spec.to_norm(v);
    let dd = resp.drag_delta();
    let out = turn(ui, &resp, id, spec, norm, dd.x - dd.y, 220.0);
    let n = ease_to(ui, id.with("n"), out.map_or(norm, |x| spec.to_norm(x)), if resp.dragged() { 45.0 } else { 14.0 });
    let active = resp.hovered() || resp.dragged();
    let h = ui.ctx().animate_bool_with_time(id.with("h"), active, 0.12);
    hover_cursor(ui, &resp, egui::CursorIcon::ResizeVertical);

    let p = ui.painter();
    for k in 0..11 {
        let f = k as f32 / 10.0;
        let a = KNOB_A0 + KNOB_SWEEP * f;
        let d = vec2(a.cos(), a.sin());
        let (len, w, col) = if f <= n + 1e-3 { (r + 12.0, 3.0, lk.accent) } else { (r + 9.0, 2.0, lk.text.gamma_multiply(0.35)) };
        p.line_segment([c + d * (r + 5.0), c + d * len], Stroke::new(w, col));
    }
    if flash > 0.01 {
        p.circle_stroke(c, r + 15.0 + 6.0 * (1.0 - flash), Stroke::new(3.0 * flash, flash_color(lk).gamma_multiply(flash)));
    }
    let lift = 1.5 * h - if resp.dragged() { 2.0 } else { 0.0 };
    let kc = c - vec2(lift, lift);
    p.circle_filled(c + vec2(3.0, 3.0), r, INK);
    p.circle(kc, r, if active { Color32::WHITE } else { CARD }, Stroke::new(LINE, INK));
    let rot = KNOB_SWEEP * n;
    for k in 0..20 {
        let a = rot + k as f32 * TAU / 20.0;
        let d = vec2(a.cos(), a.sin());
        p.line_segment([kc + d * (r - 5.5), kc + d * (r - 2.0)], Stroke::new(1.5, INK.gamma_multiply(0.4)));
    }
    let a = KNOB_A0 + KNOB_SWEEP * n;
    let d = vec2(a.cos(), a.sin());
    let q = d.rot90();
    let pt = |x: f32, y: f32| kc + d * (x * r) + q * (y * r);
    p.add(Shape::convex_polygon(vec![pt(0.97, 0.0), pt(0.12, 0.36), pt(-0.48, 0.27), pt(-0.66, 0.0), pt(-0.48, -0.27), pt(0.12, -0.36)], INK, Stroke::NONE));
    p.line_segment([pt(0.18, 0.0), pt(0.86, 0.0)], Stroke::new(2.5, CARD));
    caption(p, pos2(c.x, c.y + r + 20.0), spec, out.unwrap_or(v), active, lk.text, 13.5, tag);
    out
}

/// Small skirted knob: ink skirt with turning notches, cream cap.
pub(super) fn skirt_knob(ui: &mut Ui, c: Pos2, r: f32, id: Id, spec: &ParamSpec, v: f32, lk: &Look, flash: f32) -> Option<f32> {
    let resp = ui.interact(Rect::from_center_size(c + vec2(0.0, 7.0), vec2(r * 2.0 + 14.0, r * 2.0 + 30.0)), id, Sense::click_and_drag());
    let norm = spec.to_norm(v);
    let dd = resp.drag_delta();
    let out = turn(ui, &resp, id, spec, norm, dd.x - dd.y, 200.0);
    let n = ease_to(ui, id.with("n"), out.map_or(norm, |x| spec.to_norm(x)), if resp.dragged() { 45.0 } else { 14.0 });
    let active = resp.hovered() || resp.dragged();
    let h = ui.ctx().animate_bool_with_time(id.with("h"), active, 0.12);
    hover_cursor(ui, &resp, egui::CursorIcon::ResizeVertical);

    let p = ui.painter();
    p.add(Shape::line(arc_points(c, r + 4.5, KNOB_A0, KNOB_A0 + KNOB_SWEEP), Stroke::new(2.0, lk.text.gamma_multiply(0.22))));
    if n > 0.002 {
        p.add(Shape::line(arc_points(c, r + 4.5, KNOB_A0, KNOB_A0 + KNOB_SWEEP * n), Stroke::new(3.5, lk.accent)));
    }
    if flash > 0.01 {
        p.circle_stroke(c, r + 9.0 + 5.0 * (1.0 - flash), Stroke::new(3.0 * flash, flash_color(lk).gamma_multiply(flash)));
    }
    let lift = 1.2 * h - if resp.dragged() { 1.5 } else { 0.0 };
    let kc = c - vec2(lift, lift);
    p.circle_filled(c + vec2(2.5, 2.5), r, INK);
    let dark = ink_on(lk.body) == CARD;
    p.circle(kc, r, INK, if dark { Stroke::new(1.5, CARD.gamma_multiply(0.7)) } else { Stroke::NONE });
    let a = KNOB_A0 + KNOB_SWEEP * n;
    for k in 0..8 {
        let b = a + (k as f32 + 0.5) * TAU / 8.0;
        p.circle_filled(kc + vec2(b.cos(), b.sin()) * (r - 3.0), 1.2, CARD.gamma_multiply(0.55));
    }
    let cap = r * 0.62;
    p.circle(kc, cap, if active { Color32::WHITE } else { CARD }, Stroke::new(1.5, INK));
    let d = vec2(a.cos(), a.sin());
    p.line_segment([kc + d * (cap * 0.2), kc + d * (cap - 1.5)], Stroke::new(3.0, INK));
    p.line_segment([kc + d * (cap + 1.5), kc + d * (r - 1.0)], Stroke::new(3.0, CARD));
    caption(p, pos2(c.x, c.y + r + 15.0), spec, out.unwrap_or(v), active, lk.text, 12.5, false);
    out
}

/// Fader. Vertical: caption below. Horizontal: name and value above the track.
/// Drag the cap, click the track to jump, wheel, double-click resets.
pub(super) fn fader(ui: &mut Ui, r: Rect, id: Id, spec: &ParamSpec, v: f32, lk: &Look, flash: f32, cap: Color32, vertical: bool) -> Option<f32> {
    let (track, cap_size) = if vertical {
        (Rect::from_min_max(pos2(r.center().x - 3.0, r.top() + 9.0), pos2(r.center().x + 3.0, r.bottom() - 27.0)), vec2((r.width() - 6.0).min(30.0), 14.0))
    } else {
        (Rect::from_min_max(pos2(r.left() + 9.0, r.bottom() - 12.0), pos2(r.right() - 9.0, r.bottom() - 6.0)), vec2(14.0, 18.0))
    };
    let len = if vertical { track.height() } else { track.width() };
    let pos_of = |n: f32| if vertical { pos2(track.center().x, track.bottom() - n * len) } else { pos2(track.left() + n * len, track.center().y) };
    let resp = ui.interact(r, id, Sense::click_and_drag());
    let norm = spec.to_norm(v);

    let mut jump = None;
    if resp.drag_started() || resp.clicked() {
        if let Some(q) = local_ptr(ui) {
            if !Rect::from_center_size(pos_of(norm), cap_size + vec2(6.0, 6.0)).contains(q) {
                let j = if vertical { (track.bottom() - q.y) / len } else { (q.x - track.left()) / len }.clamp(0.0, 1.0);
                ui.ctx().memory_mut(|m| m.data.insert_temp(id.with("acc"), j));
                jump = Some(spec.from_norm(j));
            }
        }
    }
    let dd = resp.drag_delta();
    let base = jump.map_or(norm, |j| spec.to_norm(j));
    let out = turn(ui, &resp, id, spec, base, if vertical { -dd.y } else { dd.x }, len).or(jump);
    let n = ease_to(ui, id.with("n"), out.map_or(norm, |x| spec.to_norm(x)), if resp.dragged() { 45.0 } else { 16.0 });
    let active = resp.hovered() || resp.dragged();
    let h = ui.ctx().animate_bool_with_time(id.with("h"), active, 0.12);
    hover_cursor(ui, &resp, if vertical { egui::CursorIcon::ResizeVertical } else { egui::CursorIcon::ResizeHorizontal });

    let p = ui.painter();
    let tick = lk.text.gamma_multiply(0.35);
    for k in 0..=5 {
        let q = pos_of(k as f32 / 5.0);
        let w = if k % 5 == 0 { 7.0 } else { 4.5 };
        if vertical {
            p.line_segment([pos2(track.left() - 6.0 - w, q.y), pos2(track.left() - 6.0, q.y)], Stroke::new(1.5, tick));
        } else {
            p.line_segment([pos2(q.x, track.bottom() + 4.0), pos2(q.x, track.bottom() + 4.0 + w * 0.6)], Stroke::new(1.5, tick));
        }
    }
    if flash > 0.01 {
        p.rect_stroke(track.expand(6.0 + 4.0 * (1.0 - flash)), 6, Stroke::new(3.0 * flash, flash_color(lk).gamma_multiply(flash)), StrokeKind::Outside);
    }
    p.rect_filled(track.expand(1.0), 4, INK);
    let fill = if lk.accent == INK { cap } else { lk.accent };
    let at = pos_of(n);
    let lit = if vertical { Rect::from_min_max(pos2(track.left() + 1.0, at.y), pos2(track.right() - 1.0, track.bottom() - 1.0)) } else { Rect::from_min_max(pos2(track.left() + 1.0, track.top() + 1.0), pos2(at.x, track.bottom() - 1.0)) };
    if n > 0.005 {
        p.rect_filled(lit, 2, fill);
    }
    let lift = 1.5 * h - if resp.dragged() { 1.5 } else { 0.0 };
    let thumb = Rect::from_center_size(at, cap_size);
    p.rect_filled(thumb.translate(vec2(2.5, 2.5)), 3, INK);
    let tr = thumb.translate(-vec2(lift, lift));
    p.rect(tr, 3, if active { lerp_color(cap, Color32::WHITE, 0.35) } else { cap }, Stroke::new(2.0, INK), StrokeKind::Inside);
    let groove = if vertical { [tr.left_center() + vec2(5.0, 0.0), tr.right_center() - vec2(5.0, 0.0)] } else { [tr.center_top() + vec2(0.0, 5.0), tr.center_bottom() - vec2(0.0, 5.0)] };
    p.line_segment(groove, Stroke::new(2.0, ink_on(cap)));

    let val = out.unwrap_or(v);
    if vertical {
        caption(p, pos2(r.center().x, r.bottom() - 8.0), spec, val, active, lk.text, 12.0, false);
    } else {
        p.text(pos2(r.left() + 2.0, r.top() + 7.0), Align2::LEFT_CENTER, spec.name.to_uppercase(), cond(12.5), lk.text.gamma_multiply(0.8));
        p.text(pos2(r.right() - 2.0, r.top() + 7.0), Align2::RIGHT_CENTER, fmt(spec, val), cond(12.5), lk.text);
    }
    out
}

/// Plate of cells with a highlight that slides to the selected option. Click, or wheel to step.
pub(super) fn segmented(ui: &mut Ui, r: Rect, id: Id, spec: &ParamSpec, v: f32, lk: &Look, cols: usize, flash: f32) -> Option<f32> {
    let ParamKind::Choice(opts) = spec.kind else { return None };
    let n = opts.len();
    let cols = cols.clamp(1, n);
    let rows = n.div_ceil(cols);
    let sel = (v.round().max(0.0) as usize).min(n - 1);
    let p = ui.painter().clone();
    p.text(pos2(r.left() + 1.0, r.top() + 6.0), Align2::LEFT_CENTER, spec.name.to_uppercase(), cond(12.5), lk.text.gamma_multiply(0.8));
    p.text(pos2(r.right() - 1.0, r.top() + 6.0), Align2::RIGHT_CENTER, opts[sel].to_uppercase(), cond(12.5), lk.text);
    let grid = Rect::from_min_max(pos2(r.left(), r.top() + 15.0), r.max);
    let cw = grid.width() / cols as f32;
    let ch = grid.height() / rows as f32;
    let cell = |k: usize| Rect::from_min_size(grid.min + vec2((k % cols) as f32 * cw, (k / cols) as f32 * ch), vec2(cw, ch));

    let mut out = None;
    let whole = ui.interact(grid, id, Sense::hover());
    let s = wheel(ui, &whole);
    if s != 0.0 {
        let acc = ui.ctx().memory_mut(|m| {
            let a = m.data.get_temp_mut_or_insert_with(id.with("wh"), || 0.0f32);
            *a += s;
            let step = (*a / 40.0).trunc();
            *a -= step * 40.0;
            step
        });
        if acc != 0.0 {
            out = Some((sel as f32 - acc).clamp(0.0, (n - 1) as f32));
        }
    }

    if flash > 0.01 {
        p.rect_stroke(grid.expand(4.0 + 4.0 * (1.0 - flash)), 4, Stroke::new(3.0 * flash, flash_color(lk).gamma_multiply(flash)), StrokeKind::Outside);
    }
    p.rect_filled(grid.translate(vec2(2.5, 2.5)), 3, INK);
    p.rect_filled(grid, 3, CARD);
    let mut hovered = None;
    for k in 0..n {
        let resp = ui.interact(cell(k), id.with(k), Sense::click());
        if resp.hovered() {
            hovered = Some(k);
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            out = Some(k as f32);
        }
    }
    if let Some(k) = hovered.filter(|&k| k != sel) {
        p.rect_filled(cell(k).shrink(3.0), 2, PAPER);
    }
    let target = out.map_or(sel, |x| x as usize);
    let tx = ease_to(ui, id.with("sx"), (target % cols) as f32, 18.0);
    let ty = ease_to(ui, id.with("sy"), (target / cols) as f32, 18.0);
    let hl_col = lk.accent;
    p.rect_filled(Rect::from_min_size(grid.min + vec2(tx * cw, ty * ch), vec2(cw, ch)).shrink(3.0), 2, hl_col);
    for c in 1..cols {
        let x = grid.left() + c as f32 * cw;
        p.line_segment([pos2(x, grid.top()), pos2(x, grid.bottom())], Stroke::new(1.5, INK.gamma_multiply(0.5)));
    }
    for rr in 1..rows {
        let y = grid.top() + rr as f32 * ch;
        p.line_segment([pos2(grid.left(), y), pos2(grid.right(), y)], Stroke::new(1.5, INK.gamma_multiply(0.5)));
    }
    p.rect_stroke(grid, 3, Stroke::new(2.0, INK), StrokeKind::Inside);
    let font = cond(if ch < 22.0 { 11.5 } else { 12.5 });
    for (k, o) in opts.iter().enumerate() {
        let over = 1.0 - ((tx - (k % cols) as f32).abs() + (ty - (k / cols) as f32).abs()).min(1.0);
        let label = fit(&p, o, font.clone(), cw - 8.0);
        p.text(cell(k).center(), Align2::CENTER_CENTER, label, font.clone(), lerp_color(INK, ink_on(hl_col), over));
    }
    out
}

/// Bat-lever toggle for on/off params and two-way choices: the stick points at the active side.
pub(super) fn lever(ui: &mut Ui, r: Rect, id: Id, spec: &ParamSpec, v: f32, lk: &Look, flash: f32) -> Option<f32> {
    let (a, b) = match spec.kind {
        ParamKind::Choice(o) if o.len() >= 2 => (o[0], o[1]),
        _ => ("OFF", "ON"),
    };
    let on = v >= 0.5;
    let p = ui.painter().clone();
    let plate = Rect::from_min_max(pos2(r.left(), r.top() + 15.0), r.max);
    let resp = ui.interact(plate, id, Sense::click());
    let out = resp.clicked().then_some(if on { 0.0 } else { 1.0 });
    hover_cursor(ui, &resp, egui::CursorIcon::PointingHand);
    let state = out.map_or(on, |x| x >= 0.5);
    let t = ui.ctx().animate_bool_with_time(id.with("t"), state, 0.22);
    let x = if state { ease_out_back(t) } else { 1.0 - ease_out_back(1.0 - t) };
    let h = ui.ctx().animate_bool_with_time(id.with("h"), resp.hovered(), 0.1);

    p.text(pos2(r.left() + 1.0, r.top() + 6.0), Align2::LEFT_CENTER, spec.name.to_uppercase(), cond(12.5), lk.text.gamma_multiply(0.8));
    if flash > 0.01 {
        p.rect_stroke(plate.expand(4.0 + 4.0 * (1.0 - flash)), 4, Stroke::new(3.0 * flash, flash_color(lk).gamma_multiply(flash)), StrokeKind::Outside);
    }
    p.rect_filled(plate.translate(vec2(2.5, 2.5)), 3, INK);
    p.rect(plate, 3, lerp_color(CARD, Color32::WHITE, h * 0.6), Stroke::new(2.0, INK), StrokeKind::Inside);
    let c = plate.center();
    let side = (plate.width() * 0.5 - 27.0).max(10.0);
    let font = cond(12.5);
    p.text(pos2(plate.left() + 8.0, c.y), Align2::LEFT_CENTER, fit(&p, a, font.clone(), side), font.clone(), INK.gamma_multiply(1.0 - 0.6 * x));
    p.text(pos2(plate.right() - 8.0, c.y), Align2::RIGHT_CENTER, fit(&p, b, font.clone(), side), font.clone(), INK.gamma_multiply(0.4 + 0.6 * x));
    let ang = (x * 2.0 - 1.0) * 1.15;
    let tip = c + vec2(ang.sin() * 13.0, -ang.cos().abs() * 2.0 - 2.0);
    p.circle(c, 8.0, PAPER, Stroke::new(2.0, INK));
    p.line_segment([c + vec2(1.5, 1.5), tip + vec2(1.5, 1.5)], Stroke::new(6.0, INK));
    p.line_segment([c, tip], Stroke::new(6.0, INK));
    p.line_segment([c, tip], Stroke::new(2.0, CARD.gamma_multiply(0.7)));
    let tip_fill = if spec.kind == ParamKind::Toggle { lerp_color(CARD, lk.accent, x.clamp(0.0, 1.0)) } else { lk.accent };
    p.circle(tip, 5.0, tip_fill, Stroke::new(2.0, INK));
    out
}
