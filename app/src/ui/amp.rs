#![allow(deprecated)]
use super::*;
use egui::epaint::CubicBezierShape;
use egui::Painter;
use std::f32::consts::{PI, TAU};

const W: f32 = 500.0;
const H: f32 = 548.0;
const HEAD_H: f32 = 256.0;
const CAB_Y: f32 = 266.0;
const GRILLE_TOP: f32 = 280.0;
const GRILLE_BOT: f32 = 500.0;
const MAIN: [(&str, &str); 6] = [("gain", "GAIN"), ("bass", "BASS"), ("mid", "MID"), ("treble", "TREBLE"), ("presence", "PRES"), ("master", "MASTER")];
const MINOR: [(&str, &str); 3] = [("level", "LEVEL"), ("sag", "SAG"), ("resonance", "RES")];
const PRISM: [Color32; 4] = [BLUE, RED, YELLOW, SKY];
const CLOTH: Color32 = Color32::from_rgb(0x2A, 0x28, 0x25);
const TWEED: Color32 = Color32::from_rgb(0xC9, 0xA8, 0x6A);
const CONE: Color32 = Color32::from_rgb(0x3A, 0x37, 0x33);
const SILVER: Color32 = Color32::from_rgb(0xCF, 0xCA, 0xC0);

pub(super) fn amp_size(_s: &Slot) -> Vec2 {
    vec2(W, H)
}

impl App {
    pub(super) fn amp_card(&mut self, ui: &mut Ui, s: &Arc<Slot>, r: Rect, now: f64, alpha: f32, lifted: bool) -> Option<CardEvent> {
        let ctx = ui.ctx().clone();
        let info = s.info;
        let mut ev = None;
        let w = r.width();
        let at = |x: f32, y: f32| r.min + vec2(x, y);
        let on = !s.bypass.load(Relaxed);
        let on_t = ctx.animate_bool_with_time(Id::new(("on", s.id)), on, 0.2);
        let dim = 1.0 - 0.25 * (1.0 - on_t);
        let dc = |c: Color32| lerp_color(PAPER, c, dim);
        let touching = ctx.input(|i| i.pointer.any_down());
        let lvl = self.meters[1].clamp(0.0, 1.0) * on_t;
        let mut p = ui.painter().clone();
        p.multiply_opacity(alpha);
        let shadow = if lifted { 12.0 } else { SHADOW + 1.0 };

        let choice = |id: &str| {
            let i = info.param_index(id)?;
            match info.params[i].kind {
                ParamKind::Choice(o) => {
                    let k = s.params.get(i).round().max(0.0) as usize;
                    Some((i, o, k.min(o.len().saturating_sub(1))))
                }
                _ => None,
            }
        };
        let model = choice("model");
        let model_name = model.map(|(_, o, k)| o[k]).unwrap_or("");
        let target = model_color(model_name);
        let ch = |k: usize, v: u8| ctx.animate_value_with_time(Id::new(("amp_col", s.id, k)), v as f32, 0.35) as u8;
        let tol = Color32::from_rgb(ch(0, target.r()), ch(1, target.g()), ch(2, target.b()));
        let prism = ctx.animate_bool_with_time(Id::new(("amp_prism", s.id)), model_name.eq_ignore_ascii_case("prism"), 0.35);

        let head = Rect::from_min_max(r.min, at(w, HEAD_H));
        let cab = Rect::from_min_max(at(0.0, CAB_Y), r.max);

        // drag handle
        let hr = ui.interact(Rect::from_min_max(r.min, at(w, 64.0)), Id::new(("head", s.id)), Sense::click_and_drag());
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
        let hovered_card = local_ptr(ui).map(|q| r.contains(q)).unwrap_or(false);

        // ── cabinet ──
        slab(&p, cab, dc(INK), shadow, 6);
        p.rect_stroke(cab.shrink(6.0), 3, Stroke::new(2.0, dc(tol)), StrokeKind::Inside);
        let cabsel = choice("cab");
        let cab_name = cabsel.map(|(_, o, k)| o[k]).unwrap_or("Off");
        let tweed = cab_name.to_ascii_lowercase().contains("tweed");
        let grille = Rect::from_min_max(at(14.0, GRILLE_TOP), at(w - 14.0, GRILLE_BOT));
        p.rect_filled(grille, 3, dc(if tweed { TWEED } else { CLOTH }));
        let pop = {
            let key = Id::new(("amp_cab", s.id));
            let k = cabsel.map(|c| c.2).unwrap_or(0);
            let (last, t0) = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(key, || (k, -10.0f64)));
            let t0 = if last != k {
                ctx.data_mut(|d| d.insert_temp(key, (k, now)));
                now
            } else {
                t0
            };
            ease_out_back(((now - t0) / 0.4) as f32)
        };
        let (spots, n, rad) = speakers(cab_name, grille);
        let pg = p.with_clip_rect(grille);
        for &c in &spots[..n] {
            cone(&pg, c, rad * pop, lvl, dim, tweed);
        }
        weave(&pg, grille, if tweed { INK.gamma_multiply(0.16) } else { CARD.gamma_multiply(0.07) });
        p.rect_stroke(grille, 3, Stroke::new(2.0, INK), StrokeKind::Inside);
        if n == 0 {
            let plate = Rect::from_center_size(grille.center(), vec2(230.0, 76.0) * pop.max(0.01));
            if pop > 0.3 {
                p.rect_filled(plate.translate(vec2(4.0, 4.0)), 4, INK);
                p.rect(plate, 4, dc(CARD), Stroke::new(LINE, INK), StrokeKind::Inside);
                p.text(plate.center() - vec2(0.0, 10.0), Align2::CENTER_CENTER, "DI · NO CAB", display(22.0), INK);
                p.text(plate.center() + vec2(0.0, 18.0), Align2::CENTER_CENTER, "DIRECT OUT, NO SPEAKER", cond(12.0), MUTED);
            }
        }
        for c in [cab.left_top(), cab.right_top() - vec2(16.0, 0.0), cab.left_bottom() - vec2(0.0, 16.0), cab.right_bottom() - vec2(16.0, 16.0)] {
            let cr = Rect::from_min_size(c, vec2(16.0, 16.0));
            p.rect(cr, 3, dc(SILVER), Stroke::new(2.0, INK), StrokeKind::Inside);
            p.circle_filled(cr.center(), 1.8, INK);
        }

        // mic
        let mut zone = "DIRECT OUT";
        if let (Some(mi), true) = (info.param_index("mic"), n > 0) {
            let spec = &info.params[mi];
            let v = s.params.get(mi);
            let c0 = spots[0];
            let resp = ui.interact(Rect::from_center_size(c0, Vec2::splat(rad * 2.0 + 16.0)), Id::new(("amp_mic", s.id)), Sense::click_and_drag());
            let ang_id = Id::new(("amp_mic_ang", s.id));
            let mut ang = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(ang_id, || -0.8f32));
            let mut out = None;
            if resp.dragged() || resp.clicked() {
                if let Some(q) = local_ptr(ui) {
                    let d = q - c0;
                    if d.length() > 3.0 {
                        ang = d.y.atan2(d.x);
                        ctx.data_mut(|m| m.insert_temp(ang_id, ang));
                    }
                    out = Some(spec.from_norm(d.length() / rad));
                }
            }
            if resp.double_clicked() {
                out = Some(spec.default);
            }
            if resp.hovered() || resp.dragged() {
                ctx.set_cursor_icon(if resp.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
            }
            let fl = self.flash((s.id, mi), v, now, touching);
            if let Some(nv) = out {
                self.amp_set(s, mi, nv);
            }
            let tn = spec.to_norm(out.unwrap_or(v));
            let shown = ctx.animate_value_with_time(Id::new(("amp_mic_n", s.id)), tn, if resp.dragged() { 0.0 } else { 0.25 });
            let cx = ctx.animate_value_with_time(Id::new(("amp_mic_cx", s.id)), c0.x - r.left(), 0.3);
            let cy = ctx.animate_value_with_time(Id::new(("amp_mic_cy", s.id)), c0.y - r.top(), 0.3);
            let cc = r.min + vec2(cx, cy);
            let rr = rad * pop;
            let g = ctx.animate_bool_with_time(Id::new(("amp_mic_g", s.id)), resp.hovered() || resp.dragged(), 0.15);
            if g > 0.01 {
                for (k, f) in [0.33f32, 0.66, 1.0].into_iter().enumerate() {
                    pg.circle_stroke(cc, rr * f, Stroke::new(1.5, YELLOW.gamma_multiply(g * (0.9 - k as f32 * 0.2))));
                }
                pg.text(cc + vec2(0.0, -rr * 0.33 - 9.0), Align2::CENTER_CENTER, "BRIGHT", cond(11.0), CARD.gamma_multiply(g));
                pg.text(cc + vec2(0.0, -rr + 9.0), Align2::CENTER_CENTER, "DARK", cond(11.0), CARD.gamma_multiply(g));
            }
            zone = match shown {
                x if x < 0.2 => "CENTER · BRIGHT",
                x if x < 0.45 => "CAP EDGE · CRISP",
                x if x < 0.75 => "CONE · WARM",
                _ => "EDGE · DARK",
            };
            let head_pos = cc + vec2(ang.cos(), ang.sin()) * shown * rr;
            let pm = p.with_clip_rect(cab.shrink(3.0));
            mic(&pm, head_pos, vec2(0.62, 0.78), grille, fl, g);
        }

        // footer: mic readout + cab selector
        let fy = GRILLE_BOT + 8.0;
        let tag = Rect::from_min_size(at(14.0, fy), vec2(152.0, 24.0));
        p.rect(tag, 99, dc(CARD), Stroke::new(2.0, INK), StrokeKind::Inside);
        p.text(tag.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, "MIC", cond(12.0), MUTED);
        p.text(tag.left_center() + vec2(36.0, 0.0), Align2::LEFT_CENTER, zone, cond(12.0), INK);
        if let Some((ci, opts, sel)) = cabsel {
            let x0 = tag.right() + 12.0;
            let cw = (r.left() + w - 14.0 - x0 - 4.0 * (opts.len() as f32 - 1.0)) / opts.len() as f32;
            for (k, o) in opts.iter().enumerate() {
                let cr = Rect::from_min_size(pos2(x0 + k as f32 * (cw + 4.0), r.top() + fy), vec2(cw, 24.0));
                let label = match o.split_whitespace().next().unwrap_or(o) {
                    "Off" => "DI".to_string(),
                    x => x.replace('x', "×"),
                };
                if pick(ui, &p, cr, Id::new(("amp_cabk", s.id, k)), &label, k == sel, tol, dim).on_hover_text(*o).clicked() {
                    self.amp_set(s, ci, k as f32);
                }
            }
        }

        // ── head ──
        for x in [34.0, w - 74.0] {
            p.rect_filled(Rect::from_min_size(at(x, HEAD_H), vec2(40.0, CAB_Y - HEAD_H)), 2, INK);
        }
        slab(&p, head, dc(tol), shadow, 6);
        if prism > 0.01 {
            let ps = p.with_clip_rect(head.shrink(LINE));
            let band = 22.0;
            let hh = head.height();
            let x0 = head.left() - hh - band * 4.0 + (now as f32 * 6.0) % (band * 4.0);
            let mut k = 0;
            while x0 + k as f32 * band < head.right() + band {
                let x = x0 + k as f32 * band;
                let pts = vec![pos2(x, head.top()), pos2(x + band, head.top()), pos2(x + band - hh, head.bottom()), pos2(x - hh, head.bottom())];
                ps.add(Shape::convex_polygon(pts, dc(PRISM[k % 4]).gamma_multiply(prism), Stroke::NONE));
                k += 1;
            }
            p.rect_stroke(head, 6, Stroke::new(LINE, INK), StrokeKind::Inside);
        }
        p.rect_stroke(head.shrink(6.0), 3, Stroke::new(1.5, CARD.gamma_multiply(0.6)), StrokeKind::Inside);

        // grille + logo plate
        let hg = Rect::from_min_max(at(12.0, 12.0), at(w - 12.0, 62.0));
        p.rect_filled(hg, 3, dc(CLOTH));
        weave(&p.with_clip_rect(hg), hg, CARD.gamma_multiply(0.07));
        p.rect_stroke(hg, 3, Stroke::new(2.0, INK), StrokeKind::Inside);
        {
            let g1 = p.layout_no_wrap(info.name.to_string(), display(19.0), INK);
            let label = if model_name.is_empty() { String::new() } else { model_name.to_uppercase() };
            let g2 = p.layout_no_wrap(label, cond(14.0), on_color(tol));
            let tag_w = if g2.size().x > 0.0 { g2.size().x + 16.0 } else { 0.0 };
            let pw = g1.size().x + 24.0 + if tag_w > 0.0 { tag_w + 8.0 } else { 0.0 };
            let plate = Rect::from_center_size(hg.center(), vec2(pw, 32.0));
            p.rect_filled(plate.translate(vec2(3.0, 3.0)), 3, INK);
            p.rect(plate, 3, dc(CARD), Stroke::new(2.0, INK), StrokeKind::Inside);
            p.galley(pos2(plate.left() + 12.0, plate.center().y - g1.size().y * 0.5), g1.clone(), INK);
            if tag_w > 0.0 {
                let tr = Rect::from_min_size(pos2(plate.left() + 12.0 + g1.size().x + 8.0, plate.top() + 6.0), vec2(tag_w, 20.0));
                p.rect(tr, 2, dc(tol), Stroke::new(1.5, INK), StrokeKind::Inside);
                if prism > 0.01 {
                    let q = tr.width() / 4.0;
                    for (k, c) in PRISM.iter().enumerate() {
                        p.rect_filled(Rect::from_min_size(pos2(tr.left() + q * k as f32, tr.bottom() - 4.0), vec2(q, 3.0)), 0, c.gamma_multiply(prism));
                    }
                }
                p.galley(tr.center() - g2.size() * 0.5 - vec2(0.0, 1.0), g2, INK);
            }
        }

        // preset pill
        let pill = Rect::from_min_max(at(12.0, 70.0), at(w * 0.5 - 10.0, 96.0));
        let pr = ui.interact(pill, Id::new(("preset", s.id)), Sense::click());
        let preset = s.preset.lock().unwrap().clone().unwrap_or_else(|| "CUSTOM".into());
        let ph = ctx.animate_bool_with_time(Id::new(("amp_pill", s.id)), pr.hovered(), 0.1);
        p.rect_filled(pill.translate(vec2(2.0, 2.0)), 99, INK);
        p.rect(pill.translate(vec2(-1.0, -1.0) * ph), 99, lerp_color(dc(CARD), Color32::WHITE, ph), Stroke::new(2.0, INK), StrokeKind::Inside);
        p.text(pill.center() - vec2(1.0, 1.0) * ph, Align2::CENTER_CENTER, format!("◆ {} ▾", preset.to_uppercase()), cond(13.0), INK);
        if pr.clicked() {
            ev = Some(CardEvent::Preset(s.id, pill.left_bottom() + vec2(0.0, 4.0)));
        }
        if pr.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        // model jewels
        if let Some((mi, opts, sel)) = model {
            let nj = opts.len();
            for (k, o) in opts.iter().enumerate() {
                let c = pos2(r.right() - 26.0 - (nj - 1 - k) as f32 * 32.0, r.top() + 83.0);
                let resp = ui.interact(Rect::from_center_size(c, vec2(28.0, 28.0)), Id::new(("amp_jw", s.id, k)), Sense::click());
                let a = ctx.animate_bool_with_time(Id::new(("amp_jwa", s.id, k)), k == sel, 0.18);
                let h = ctx.animate_bool_with_time(Id::new(("amp_jwh", s.id, k)), resp.hovered(), 0.1);
                let rad = 8.5 + 2.5 * ease_out_back(a);
                let c2 = c - vec2(1.0, 1.0) * (h + a);
                p.circle_filled(c + vec2(2.0, 2.0), rad, INK);
                if o.eq_ignore_ascii_case("prism") {
                    for (q, col) in PRISM.iter().enumerate() {
                        let a0 = q as f32 * TAU / 4.0 - PI * 0.75;
                        let mut pts = arc_points(c2, rad, a0, a0 + TAU / 4.0);
                        pts.insert(0, c2);
                        p.add(Shape::convex_polygon(pts, dc(*col), Stroke::NONE));
                    }
                    p.circle_stroke(c2, rad, Stroke::new(2.0, INK));
                } else {
                    p.circle(c2, rad, dc(model_color(o)), Stroke::new(2.0, INK));
                }
                p.circle_filled(c2 - vec2(rad, rad) * 0.35, rad * 0.22, Color32::WHITE.gamma_multiply(0.6));
                if a > 0.01 {
                    p.circle_stroke(c2, rad + 4.0, Stroke::new(2.0, CARD.gamma_multiply(a)));
                }
                if resp.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.on_hover_text(format!("{} model", o)).clicked() && k != sel {
                    self.amp_set(s, mi, k as f32);
                }
            }
        }

        // control panel
        let panel = Rect::from_min_max(at(12.0, 104.0), at(w - 12.0, 244.0));
        p.rect_filled(panel.translate(vec2(3.0, 3.0)), 4, INK);
        p.rect(panel, 4, dc(CARD), Stroke::new(2.0, INK), StrokeKind::Inside);
        for c in [panel.left_top() + vec2(8.0, 8.0), panel.right_top() + vec2(-8.0, 8.0), panel.left_bottom() + vec2(8.0, -8.0), panel.right_bottom() + vec2(-8.0, -8.0)] {
            p.circle(c, 3.0, dc(SILVER), Stroke::new(1.0, INK));
            p.line_segment([c - vec2(2.0, 2.0), c + vec2(2.0, 2.0)], Stroke::new(1.0, INK));
        }
        let pt = panel.top();
        let pl = panel.left();
        for (k, (id, label)) in MAIN.iter().enumerate() {
            let Some(pi) = info.param_index(id) else { continue };
            let spec = &info.params[pi];
            let v = s.params.get(pi);
            let c = pos2(pl + 39.0 + k as f32 * 62.0, pt + 56.0);
            let fl = self.flash((s.id, pi), v, now, touching);
            let (out, active, shown) = dial(ui, Rect::from_center_size(c + vec2(0.0, -4.0), vec2(58.0, 84.0)), Id::new(("amp_k", s.id, pi)), spec, v);
            if let Some(nv) = out {
                self.amp_set(s, pi, nv);
            }
            p.text(pos2(c.x, pt + 18.0), Align2::CENTER_CENTER, *label, cond(13.0), INK);
            chicken(&p, c, 17.0, shown, active, fl, tol, prism, dim);
            let val = if active { format!("{:.1}", shown * 10.0) } else { format!("{:.0}", shown * 10.0) };
            p.text(pos2(c.x, pt + 90.0), Align2::CENTER_CENTER, val, cond(12.0), if active { INK } else { MUTED });
        }
        // power
        let px = (pl + 388.0 + panel.right()) * 0.5;
        p.line_segment([pos2(pl + 388.0, pt + 12.0), pos2(pl + 388.0, pt + 96.0)], Stroke::new(1.5, INK.gamma_multiply(0.3)));
        let fr = ui.interact(Rect::from_min_max(pos2(pl + 392.0, pt + 8.0), pos2(panel.right() - 4.0, pt + 100.0)), Id::new(("foot", s.id)), Sense::click());
        let lamp = pos2(px, pt + 28.0);
        if on_t > 0.0 {
            for k in 1..4 {
                p.circle_filled(lamp, 9.0 + k as f32 * 4.0 * on_t, RED.gamma_multiply(0.12 * on_t));
            }
        }
        p.circle(lamp, 10.0, lerp_color(Color32::from_rgb(0x55, 0x1a, 0x10), RED, on_t), Stroke::new(2.0, INK));
        p.circle_filled(lamp - vec2(3.0, 3.0), 2.5, Color32::WHITE.gamma_multiply(0.4 + 0.5 * on_t));
        let sw = pos2(px, pt + 64.0);
        let press = ctx.animate_bool_with_time(Id::new(("press", s.id)), fr.is_pointer_button_down_on(), 0.06);
        let lever = ctx.animate_bool_with_time(Id::new(("amp_lever", s.id)), on, 0.12);
        p.circle(sw, 10.0, dc(SILVER), Stroke::new(2.0, INK));
        p.circle_filled(sw, 4.0, INK);
        let tip = sw + vec2(0.0, 13.0 - 26.0 * ease_out_back(lever)) + vec2(0.0, press * 2.0);
        p.line_segment([sw, tip], Stroke::new(4.0, INK));
        p.circle(tip, 4.5, Color32::WHITE, Stroke::new(2.0, INK));
        p.text(pos2(px, pt + 90.0), Align2::CENTER_CENTER, if on { "ON" } else { "STANDBY" }, cond(12.0), if on { INK } else { RED });
        if fr.clicked() {
            let _ = self.e.set_bypass(s.id, on);
        }
        if fr.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }

        // back-panel row
        p.line_segment([pos2(pl + 8.0, pt + 104.0), pos2(panel.right() - 8.0, pt + 104.0)], Stroke::new(1.5, INK.gamma_multiply(0.25)));
        let item_w = (panel.width() - 16.0) / 4.0;
        for (k, (id, label)) in MINOR.iter().enumerate() {
            let Some(pi) = info.param_index(id) else { continue };
            let spec = &info.params[pi];
            let v = s.params.get(pi);
            let x0 = pl + 8.0 + k as f32 * item_w;
            let c = pos2(x0 + 16.0, pt + 122.0);
            let fl = self.flash((s.id, pi), v, now, touching);
            let (out, active, shown) = dial(ui, Rect::from_min_size(pos2(x0, pt + 107.0), vec2(item_w - 6.0, 30.0)), Id::new(("amp_k", s.id, pi)), spec, v);
            if let Some(nv) = out {
                self.amp_set(s, pi, nv);
            }
            mini(&p, c, 9.0, shown, active, fl, tol, dim);
            let val = if spec.unit.is_empty() { format!("{:.1}", shown * 10.0) } else { spec.format(spec.from_norm(shown)) };
            p.text(pos2(x0 + 34.0, pt + 116.0), Align2::LEFT_CENTER, *label, cond(12.0), INK);
            p.text(pos2(x0 + 34.0, pt + 130.0), Align2::LEFT_CENTER, val.to_uppercase(), cond(11.0), if active { INK } else { MUTED });
        }
        if let Some(bi) = info.param_index("bright") {
            let x0 = pl + 8.0 + 3.0 * item_w;
            let v = s.params.get(bi) >= 0.5;
            let resp = ui.interact(Rect::from_min_size(pos2(x0, pt + 107.0), vec2(item_w - 6.0, 30.0)), Id::new(("amp_bright", s.id)), Sense::click());
            let t = ctx.animate_bool_with_time(Id::new(("amp_bright_t", s.id)), v, 0.15);
            let fl = self.flash((s.id, bi), s.params.get(bi), now, touching);
            let sr = Rect::from_min_size(pos2(x0 + 2.0, pt + 114.0), vec2(30.0, 16.0));
            p.rect_filled(sr.translate(vec2(1.5, 1.5)), 99, INK);
            p.rect(sr, 99, lerp_color(dc(CARD), dc(tol), t), Stroke::new(2.0, INK), StrokeKind::Inside);
            p.circle(pos2(sr.left() + 8.0 + 14.0 * ease_out_back(t), sr.center().y), 5.0, Color32::WHITE, Stroke::new(1.5, INK));
            if fl > 0.01 {
                p.rect_stroke(sr.expand(3.0 + 4.0 * (1.0 - fl)), 99, Stroke::new(2.5 * fl, BLUE.gamma_multiply(fl)), StrokeKind::Outside);
            }
            p.text(pos2(x0 + 40.0, pt + 116.0), Align2::LEFT_CENTER, "BRIGHT", cond(12.0), INK);
            p.text(pos2(x0 + 40.0, pt + 130.0), Align2::LEFT_CENTER, if v { "ON" } else { "OFF" }, cond(11.0), MUTED);
            if resp.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() {
                self.amp_set(s, bi, if v { 0.0 } else { 1.0 });
            }
        }

        // remove
        let xa = ctx.animate_bool_with_time(Id::new(("xa", s.id)), hovered_card && self.drag.is_none(), 0.15);
        if xa > 0.01 {
            let xr = Rect::from_center_size(pos2(r.right() - 4.0, r.top() + 10.0), vec2(24.0, 24.0));
            let mut px = p.clone();
            px.multiply_opacity(xa);
            px.rect(xr, 3, YELLOW, Stroke::new(2.0, INK), StrokeKind::Inside);
            px.text(xr.center(), Align2::CENTER_CENTER, "×", body(17.0), INK);
            if xa > 0.5 && ui.interact(xr, Id::new(("rm", s.id)), Sense::click()).clicked() {
                ev = Some(CardEvent::Remove(s.id));
            }
        }
        ev
    }

    fn amp_set(&mut self, s: &Slot, pi: usize, v: f32) {
        let spec = &s.info.params[pi];
        let _ = self.e.set_param(Some(s.id), spec.id, v, 0.0);
        self.prev.insert((s.id, pi), (spec.clamp(v), -10.0));
    }
}

fn on_color(c: Color32) -> Color32 {
    if 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32 > 150.0 { INK } else { CARD }
}

/// Speaker centres, count and radius for a cab option name.
fn speakers(name: &str, g: Rect) -> ([Pos2; 4], usize, f32) {
    let c = g.center();
    let (w, h) = (g.width(), g.height());
    let quad = |rad: f32| {
        let (dx, dy) = (w * 0.17, h * 0.25);
        ([c + vec2(-dx, -dy), c + vec2(dx, -dy), c + vec2(-dx, dy), c + vec2(dx, dy)], 4, rad)
    };
    match name.split_whitespace().next().unwrap_or("") {
        "1x12" => ([c; 4], 1, h * 0.42),
        "2x12" => ([c - vec2(w * 0.24, 0.0), c + vec2(w * 0.24, 0.0), c, c], 2, (h * 0.42).min(w * 0.2)),
        "4x12" => quad(h * 0.225),
        "4x10" => quad(h * 0.195),
        _ => ([c; 4], 0, 0.0),
    }
}

fn cone(p: &Painter, c: Pos2, r: f32, lvl: f32, dim: f32, tweed: bool) {
    if r < 2.0 {
        return;
    }
    let d = |col: Color32| lerp_color(PAPER, col, dim);
    let paper = if tweed { Color32::from_rgb(0x5A, 0x4A, 0x36) } else { CONE };
    p.circle_filled(c + vec2(3.0, 3.0), r, INK.gamma_multiply(0.5));
    p.circle(c, r, d(Color32::from_rgb(0x1C, 0x1B, 0x1A)), Stroke::new(2.0, INK));
    for k in 0..8 {
        let a = k as f32 * TAU / 8.0 + PI / 8.0;
        p.circle_filled(c + vec2(a.cos(), a.sin()) * (r - 4.5), (r * 0.035).max(1.3), d(SILVER));
    }
    let k = 1.0 + 0.05 * lvl;
    let sr = r * 0.84;
    p.circle(c, sr, d(lerp_color(paper, INK, 0.3)), Stroke::new(1.5, INK));
    for i in 0..4 {
        let t = i as f32 / 4.0;
        p.circle_filled(c, sr * (0.9 - t * 0.5) * k, d(lerp_color(paper, Color32::from_rgb(0x7A, 0x74, 0x6A), t * 0.45)));
    }
    let ring = Stroke::new(1.0, INK.gamma_multiply(0.55));
    p.circle_stroke(c, sr * 0.9 * k, ring);
    p.circle_stroke(c, sr * 0.62 * k, ring);
    let cap = r * 0.24 * (1.0 + 0.12 * lvl);
    p.circle(c, cap, d(lerp_color(paper, SILVER, 0.35)), Stroke::new(2.0, INK));
    p.circle_filled(c - vec2(cap, cap) * 0.3, cap * 0.3, Color32::WHITE.gamma_multiply(0.3));
}

fn weave(p: &Painter, g: Rect, col: Color32) {
    let st = Stroke::new(1.0, col);
    let h = g.height();
    let mut x = g.left();
    while x < g.right() + h {
        p.line_segment([pos2(x, g.top()), pos2(x - h, g.bottom())], st);
        p.line_segment([pos2(x - h, g.top()), pos2(x, g.bottom())], st);
        x += 5.0;
    }
}

/// SM57-style mic on a boom: head at `at`, body trailing along `dir`, cable to the grille floor.
fn mic(p: &Painter, at: Pos2, dir: Vec2, g: Rect, flash: f32, hover: f32) {
    let perp = vec2(-dir.y, dir.x);
    let neck = at + dir * 10.0;
    let tail = at + dir * 66.0;
    let exit = pos2((tail.x + 40.0).min(g.right() - 6.0), g.bottom());
    let body_col = Color32::from_rgb(0x4A, 0x47, 0x42);
    p.add(CubicBezierShape::from_points_stroke([tail, tail + dir * 34.0, exit - vec2(0.0, 36.0), exit], false, Color32::TRANSPARENT, Stroke::new(4.0, INK)));
    p.line_segment([neck + vec2(3.0, 3.0), tail + vec2(3.0, 3.0)], Stroke::new(15.0, INK));
    p.line_segment([neck, tail], Stroke::new(15.0, INK));
    p.line_segment([neck + dir * 2.0, tail - dir * 2.0], Stroke::new(10.0, body_col));
    p.line_segment([neck + dir * 4.0 - perp * 2.5, tail - dir * 8.0 - perp * 2.5], Stroke::new(1.5, Color32::WHITE.gamma_multiply(0.3)));
    p.line_segment([neck + dir * 2.0, neck + dir * 7.0], Stroke::new(12.0, SILVER));
    p.circle(tail, 7.0, SILVER, Stroke::new(2.0, INK));
    if flash > 0.01 {
        p.circle_stroke(at, 16.0 + 8.0 * (1.0 - flash), Stroke::new(3.0 * flash, BLUE.gamma_multiply(flash)));
    }
    if hover > 0.01 {
        p.circle_stroke(at, 15.0, Stroke::new(2.0, YELLOW.gamma_multiply(hover)));
    }
    p.circle_filled(at + vec2(2.5, 2.5), 11.0, INK);
    p.circle(at, 11.0, SILVER, Stroke::new(2.5, INK));
    let mesh = Stroke::new(1.0, INK.gamma_multiply(0.45));
    p.circle_stroke(at, 6.0, mesh);
    p.line_segment([at - perp * 9.0, at + perp * 9.0], mesh);
    p.line_segment([at - dir * 9.0, at + dir * 9.0], mesh);
}

/// Knob interaction (drag, shift = fine, scroll, double-click = default). Returns (new value, active, eased norm).
fn dial(ui: &mut Ui, hit: Rect, id: Id, spec: &ParamSpec, value: f32) -> (Option<f32>, bool, f32) {
    let resp = ui.interact(hit, id, Sense::click_and_drag());
    let norm = spec.to_norm(value);
    let mut out = None;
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
    let target = out.map(|v| spec.to_norm(v)).unwrap_or(norm);
    let shown = ui.ctx().animate_value_with_time(id.with("anim"), target, if resp.dragged() { 0.0 } else { 0.14 });
    (out, resp.hovered() || resp.dragged(), shown)
}

/// Amp-panel chicken-head knob with a lit tick ring.
#[allow(clippy::too_many_arguments)]
fn chicken(p: &Painter, c: Pos2, r: f32, n: f32, active: bool, flash: f32, accent: Color32, prism: f32, dim: f32) {
    let d = |col: Color32| lerp_color(PAPER, col, dim);
    for i in 0..=10 {
        let t = i as f32 / 10.0;
        let a = KNOB_A0 + KNOB_SWEEP * t;
        let q = c + vec2(a.cos(), a.sin()) * (r + 8.0);
        if n + 0.001 >= t {
            p.circle(q, 2.6, d(lerp_color(accent, PRISM[i % 4], prism)), Stroke::new(1.0, INK));
        } else {
            p.circle_filled(q, 1.6, INK.gamma_multiply(0.3));
        }
    }
    if flash > 0.01 {
        p.circle_stroke(c, r + 12.0 + 6.0 * (1.0 - flash), Stroke::new(3.0 * flash, BLUE.gamma_multiply(flash)));
    }
    p.circle_filled(c + vec2(2.5, 2.5), r, INK);
    p.circle(c, r, if active { Color32::WHITE } else { d(CARD) }, Stroke::new(LINE, INK));
    let a = KNOB_A0 + KNOB_SWEEP * n;
    let dir = vec2(a.cos(), a.sin());
    let perp = vec2(-dir.y, dir.x);
    let pts = vec![
        c + dir * (r + 3.0),
        c + dir * (r * 0.15) + perp * (r * 0.48),
        c - dir * (r * 0.62) + perp * (r * 0.3),
        c - dir * (r * 0.62) - perp * (r * 0.3),
        c + dir * (r * 0.15) - perp * (r * 0.48),
    ];
    p.add(Shape::convex_polygon(pts, INK, Stroke::NONE));
    p.line_segment([c, c + dir * (r + 1.0)], Stroke::new(2.0, CARD));
    p.circle_filled(c, 2.0, CARD);
}

#[allow(clippy::too_many_arguments)]
fn mini(p: &Painter, c: Pos2, r: f32, n: f32, active: bool, flash: f32, accent: Color32, dim: f32) {
    p.add(Shape::line(arc_points(c, r + 4.0, KNOB_A0, KNOB_A0 + KNOB_SWEEP), Stroke::new(1.5, INK.gamma_multiply(0.25))));
    if n > 0.002 {
        p.add(Shape::line(arc_points(c, r + 4.0, KNOB_A0, KNOB_A0 + KNOB_SWEEP * n), Stroke::new(3.0, lerp_color(PAPER, accent, dim))));
    }
    if flash > 0.01 {
        p.circle_stroke(c, r + 8.0 + 4.0 * (1.0 - flash), Stroke::new(2.5 * flash, BLUE.gamma_multiply(flash)));
    }
    p.circle_filled(c + vec2(1.5, 1.5), r, INK);
    p.circle(c, r, if active { Color32::WHITE } else { CARD }, Stroke::new(2.0, INK));
    let a = KNOB_A0 + KNOB_SWEEP * n;
    p.line_segment([c, c + vec2(a.cos(), a.sin()) * (r - 2.0)], Stroke::new(2.5, INK));
}

/// Flat selector chip for the dark cab tolex.
#[allow(clippy::too_many_arguments)]
fn pick(ui: &mut Ui, p: &Painter, r: Rect, id: Id, label: &str, sel: bool, accent: Color32, dim: f32) -> egui::Response {
    let resp = ui.interact(r, id, Sense::click());
    let a = ui.ctx().animate_bool_with_time(id.with("a"), sel, 0.15);
    let h = ui.ctx().animate_bool_with_time(id.with("h"), resp.hovered(), 0.1);
    let base = lerp_color(INK, CARD, 0.12 + 0.1 * h);
    let fill = lerp_color(PAPER, lerp_color(base, accent, a), dim);
    let rr = r.translate(vec2(-1.5, -1.5) * a);
    if a > 0.01 {
        p.rect_filled(r.translate(vec2(1.5, 1.5)), 3, CARD.gamma_multiply(0.35 * a));
    }
    p.rect(rr, 3, fill, Stroke::new(1.5, lerp_color(CARD.gamma_multiply(0.5), INK, a)), StrokeKind::Inside);
    let tc = lerp_color(CARD, on_color(accent), a);
    p.text(rr.center(), Align2::CENTER_CENTER, label, cond(13.0), tc);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}
