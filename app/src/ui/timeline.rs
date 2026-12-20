#![allow(deprecated)]
use super::*;
use crate::engine::{Clip, Track};

const HEAD_W: f32 = 168.0;
const LANE_H: f32 = 56.0;
const RULER_H: f32 = 22.0;
const PAD: f32 = 8.0;
const EDGE: f32 = 7.0;
const CLIP_COLORS: [Color32; 4] = [SKY, YELLOW, RED, BLUE];

#[derive(Clone, Copy, PartialEq)]
enum Grab {
    Move,
    Start,
    End,
}

/// Per-panel view state, kept in egui memory.
#[derive(Clone)]
struct View {
    x0: f32,
    pps: f32,
    sy: f32,
    sel: Option<u32>,
    grab: Option<(u32, Grab, f32)>,
    ph: f32,
}

impl Default for View {
    fn default() -> Self {
        Self { x0: 0.0, pps: 40.0, sy: 0.0, sel: None, grab: None, ph: 0.0 }
    }
}

enum Edit {
    Track(u32, fn(&mut Track)),
    Pan(u32, f32),
    Gain(u32, f32),
    Arm(u32),
    DelTrack(u32),
}

impl App {
    pub(super) fn timeline_panel(&mut self, ui: &mut Ui, r: Rect, now: f64) {
        let vid = Id::new("tl_view");
        let mut v: View = ui.data(|d| d.get_temp(vid)).unwrap_or_default();
        let p = ui.painter().clone();
        let sh = self.e.shared.clone();
        let rec_on = sh.recording.load(Relaxed);
        let playing = sh.playing.load(Relaxed);
        let sr = sh.sample_rate.load(Relaxed).max(1) as f32;
        let dt = ui.input(|i| i.stable_dt).min(0.1);
        let (tracks, armed, rec_track, live_peaks, live_len) = {
            let rc = self.e.recorder.lock().unwrap();
            let live = if rec_on { rc.live_peaks.clone() } else { Vec::new() };
            (rc.tracks.clone(), rc.armed, rc.rec_track, live, rc.live_len)
        };
        let ph = sh.play_pos.load(Relaxed) as f32 / sr;
        v.ph = if playing || rec_on { ph } else { v.ph + (ph - v.ph) * (1.0 - (-dt * 22.0).exp()) };
        let cy = r.top() + 32.0;

        // transport: rewind · record · play, centred
        let cx = r.center().x;
        if round_button(ui, pos2(cx - 56.0, cy), 18.0, Id::new("tl_rew"), CARD, false, now) {
            self.e.locate(0);
            v.x0 = 0.0;
        }
        paint_rewind(&p, pos2(cx - 56.0, cy), INK);
        if round_button(ui, pos2(cx, cy), 22.0, Id::new("tl_rec"), if rec_on { RED } else { CARD }, rec_on, now) {
            self.e.record(!rec_on);
        }
        if rec_on {
            p.rect_filled(Rect::from_center_size(pos2(cx, cy), vec2(14.0, 14.0)), 2, CARD);
        } else {
            p.circle_filled(pos2(cx, cy), 9.0, RED);
        }
        let busy = playing || rec_on;
        if round_button(ui, pos2(cx + 56.0, cy), 18.0, Id::new("tl_play"), if playing && !rec_on { BLUE } else { CARD }, false, now) {
            self.e.play(!busy);
        }
        let pc = pos2(cx + 56.0, cy);
        if busy {
            p.rect_filled(Rect::from_center_size(pc, vec2(12.0, 12.0)), 1, if rec_on { INK } else { CARD });
        } else {
            p.add(Shape::convex_polygon(vec![pc + vec2(-4.0, -7.0), pc + vec2(8.0, 0.0), pc + vec2(-4.0, 7.0)], INK, Stroke::NONE));
        }

        // + track and clock (left)
        let add = Rect::from_min_size(pos2(r.left() + 18.0, cy - 14.0), vec2(96.0, 28.0));
        if button(ui, add, Id::new("tl_add"), "+ TRACK", YELLOW, INK, cond(15.0)).clicked() {
            self.e.edit(|r| r.add_track());
        }
        p.text(pos2(add.right() + 22.0, cy), Align2::LEFT_CENTER, clock(v.ph), mono(16.0), if rec_on { RED } else { INK });

        // finder + close (right)
        let close = Rect::from_center_size(pos2(r.right() - 30.0, cy), vec2(24.0, 24.0));
        if ui.interact(close, Id::new("tl_close"), Sense::click()).clicked() {
            self.timeline = false;
        }
        p.text(close.center() + vec2(0.0, -1.5), Align2::CENTER_CENTER, "×", body(22.0), INK);
        let sel_clip = v.sel.and_then(|id| tracks.iter().flat_map(|t| t.clips.iter()).find(|c| c.id == id)).cloned();
        if v.sel.is_some() && sel_clip.is_none() {
            v.sel = None;
        }
        if let Some(c) = &sel_clip {
            let fr = Rect::from_min_max(pos2(close.left() - 158.0, cy - 13.0), pos2(close.left() - 14.0, cy + 13.0));
            if button(ui, fr, Id::new("tl_reveal"), "SHOW IN FINDER", YELLOW, INK, cond(14.0)).clicked() {
                let _ = std::process::Command::new("open").arg("-R").arg(&c.src.path).spawn();
            }
        }

        // ---------------------------------------------------------------- body
        let body_r = Rect::from_min_max(pos2(r.left(), r.top() + 62.0), r.max);
        let ruler = Rect::from_min_max(pos2(body_r.left() + HEAD_W, body_r.top()), pos2(body_r.right(), body_r.top() + RULER_H));
        let corner = Rect::from_min_max(body_r.min, pos2(ruler.left(), ruler.bottom()));
        let lanes = Rect::from_min_max(pos2(ruler.left(), ruler.bottom()), body_r.max);
        let heads = Rect::from_min_max(pos2(body_r.left(), ruler.bottom()), pos2(ruler.left(), body_r.bottom()));
        let clip_all = ui.clip_rect();
        let ptr = local_ptr(ui);

        // scroll / zoom
        let max_sy = (tracks.len() as f32 * LANE_H - lanes.height()).max(0.0);
        if let Some(q) = ptr.filter(|q| body_r.contains(*q)) {
            let zd = ui.input(|i| i.zoom_delta());
            if (zd - 1.0).abs() > 1e-4 {
                let rel = (q.x - lanes.left() - PAD).max(0.0);
                let t = v.x0 + rel / v.pps;
                v.pps = (v.pps * zd).clamp(3.0, 1500.0);
                v.x0 = (t - rel / v.pps).max(0.0);
            }
            let (d, shift) = ui.input(|i| (i.smooth_scroll_delta, i.modifiers.shift));
            let (mut dx, mut dy) = (d.x, d.y);
            if shift || (max_sy <= 0.0 && q.x >= lanes.left()) {
                dx += dy;
                dy = 0.0;
            }
            v.x0 = (v.x0 - dx / v.pps).max(0.0);
            v.sy -= dy;
            ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
        }
        v.sy = v.sy.clamp(0.0, max_sy);

        // follow the playhead while rolling
        let view_w = (lanes.width() - PAD * 2.0) / v.pps;
        if busy && v.grab.is_none() {
            if v.ph > v.x0 + view_w * 0.9 {
                v.x0 += (v.ph - view_w * 0.5 - v.x0) * (1.0 - (-dt * 8.0).exp());
            } else if v.ph < v.x0 {
                v.x0 = (v.ph - view_w * 0.1).max(0.0);
            }
        }

        let (x0, pps, sy) = (v.x0, v.pps, v.sy);
        let x_of = |t: f32| lanes.left() + PAD + (t - x0) * pps;
        let t_of = |x: f32| x0 + (x - lanes.left() - PAD) / pps;
        let fr_of = |x: f32| (t_of(x).max(0.0) * sr) as i64;

        p.rect_filled(body_r, 0, PAPER);
        p.rect_filled(heads, 0, CARD);
        p.rect_filled(ruler, 0, CARD);
        p.rect_filled(corner, 0, CARD);
        p.text(corner.center(), Align2::CENTER_CENTER, "ALT-CLICK CUT · DEL REMOVES", mono(9.0), MUTED);

        // ruler: click / drag to move the playhead
        let rr = ui.interact(ruler, vid.with("ruler"), Sense::click_and_drag());
        if rr.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        if let Some(q) = ptr {
            if rr.is_pointer_button_down_on() && (rr.drag_delta().x != 0.0 || ui.input(|i| i.pointer.any_pressed())) {
                self.e.locate(fr_of(q.x) as u64);
            }
        }
        let steps = [0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0];
        let step = steps.iter().copied().find(|s| s * pps >= 64.0).unwrap_or(600.0);
        let rp = p.with_clip_rect(Rect::from_min_max(ruler.min, lanes.max).intersect(clip_all));
        let mut t = (x0 / step).floor() * step;
        while x_of(t) < ruler.right() {
            let x = x_of(t);
            rp.line_segment([pos2(x, ruler.bottom() - 8.0), pos2(x, ruler.bottom())], Stroke::new(1.5, INK));
            rp.line_segment([pos2(x, lanes.top()), pos2(x, lanes.bottom())], Stroke::new(1.0, INK.gamma_multiply(0.07)));
            let xm = x_of(t + step * 0.5);
            rp.line_segment([pos2(xm, ruler.bottom() - 4.0), pos2(xm, ruler.bottom())], Stroke::new(1.0, INK.gamma_multiply(0.5)));
            rp.text(pos2(x + 3.0, ruler.top() + 8.0), Align2::LEFT_CENTER, tick_label(t, step), mono(9.5), MUTED);
            t += step;
        }

        // lanes
        let mut lu = ui.new_child(egui::UiBuilder::new().max_rect(lanes));
        lu.set_clip_rect(lanes.intersect(clip_all));
        let mut hu = ui.new_child(egui::UiBuilder::new().max_rect(heads));
        hu.set_clip_rect(heads.intersect(clip_all));
        let lp = lu.painter().clone();
        let bg = lu.interact(lanes, vid.with("bg"), Sense::click());
        if bg.clicked() {
            v.sel = None;
            if let Some(q) = ptr {
                self.e.locate(fr_of(q.x) as u64);
            }
        }

        let alt = ui.input(|i| i.modifiers.alt);
        let mut edits: Vec<Edit> = Vec::new();
        let mut split: Option<(u32, u64)> = None;
        for (ti, tr) in tracks.iter().enumerate() {
            let top = lanes.top() - sy + ti as f32 * LANE_H;
            if top > lanes.bottom() || top + LANE_H < lanes.top() {
                continue;
            }
            let lane = Rect::from_min_max(pos2(lanes.left(), top), pos2(lanes.right(), top + LANE_H));
            let color = CLIP_COLORS[ti % CLIP_COLORS.len()];
            if ti % 2 == 1 {
                lp.rect_filled(lane, 0, INK.gamma_multiply(0.025));
            }
            lp.line_segment([lane.left_bottom(), lane.right_bottom()], Stroke::new(1.0, INK.gamma_multiply(0.15)));

            for c in &tr.clips {
                let x1 = x_of(c.start as f32 / sr);
                let x2 = x_of(c.end() as f32 / sr).max(x1 + 4.0);
                if x2 < lanes.left() || x1 > lanes.right() {
                    continue;
                }
                let cr = Rect::from_min_max(pos2(x1, lane.top() + 6.0), pos2(x2, lane.bottom() - 6.0));
                let cid = vid.with(("clip", c.id));
                let ew = EDGE.min(cr.width() / 3.0);
                let body = lu.interact(cr, cid, Sense::click_and_drag());
                let le = lu.interact(Rect::from_min_max(cr.min, pos2(cr.left() + ew, cr.bottom())), cid.with("l"), Sense::drag());
                let re = lu.interact(Rect::from_min_max(pos2(cr.right() - ew, cr.top()), cr.max), cid.with("r"), Sense::drag());
                for (resp, kind) in [(&body, Grab::Move), (&le, Grab::Start), (&re, Grab::End)] {
                    if resp.drag_started() {
                        if let Some(q) = ptr {
                            let anchor = if kind == Grab::End { c.end() } else { c.start } as f32 / sr;
                            v.grab = Some((c.id, kind, t_of(q.x) - anchor));
                            v.sel = Some(c.id);
                        }
                    }
                    if resp.hovered() || resp.dragged() {
                        ui.ctx().set_cursor_icon(match kind {
                            Grab::Move if resp.dragged() => egui::CursorIcon::Grabbing,
                            Grab::Move if alt => egui::CursorIcon::Crosshair,
                            Grab::Move => egui::CursorIcon::Grab,
                            _ => egui::CursorIcon::ResizeHorizontal,
                        });
                    }
                }
                if let Some(q) = ptr {
                    if body.double_clicked() || (body.clicked() && alt) {
                        split = Some((c.id, fr_of(q.x) as u64));
                    }
                }
                if body.clicked() {
                    v.sel = Some(c.id);
                }
                let held = v.grab.is_some_and(|g| g.0 == c.id);
                let lift = ui.ctx().animate_bool_with_time(cid.with("lift"), held, 0.12);
                paint_clip(&lp, cr, c, color, v.sel == Some(c.id), lift, sr / pps, lanes);
            }

            if rec_on && rec_track == Some(tr.id) {
                let lat = self.e.latency_frames() as f32;
                let s = sh.rec_start.load(Relaxed) as f32 - lat;
                let x1 = x_of(s.max(0.0) / sr);
                let x2 = x_of((s + live_len as f32) / sr).max(x1 + 2.0);
                let cr = Rect::from_min_max(pos2(x1, lane.top() + 6.0), pos2(x2, lane.bottom() - 6.0));
                let pulse = 0.5 + 0.5 * (now * 5.0).sin() as f32;
                lp.rect_filled(cr.translate(vec2(3.0, 3.0)), 6, INK);
                lp.rect(cr, 6, lerp_color(RED, YELLOW, pulse * 0.25), Stroke::new(2.0, INK), StrokeKind::Inside);
                paint_wave(&lp, cr.shrink2(vec2(2.0, 4.0)), &live_peaks, (-s).max(0.0), sr / pps, lanes, CARD);
            }

            // header
            let hr = Rect::from_min_max(pos2(heads.left(), top), pos2(heads.right(), top + LANE_H));
            let hp = hu.painter().clone();
            let is_armed = armed == Some(tr.id) || (rec_on && rec_track == Some(tr.id));
            if is_armed {
                hp.rect_filled(hr, 0, lerp_color(CARD, RED, 0.12));
            }
            hp.rect_filled(Rect::from_min_size(hr.min, vec2(5.0, hr.height())), 0, color);
            hp.line_segment([hr.left_bottom(), hr.right_bottom()], Stroke::new(1.0, INK.gamma_multiply(0.15)));
            let hid = vid.with(("track", tr.id));

            let arm_c = pos2(hr.left() + 20.0, hr.top() + 16.0);
            let ar = hu.interact(Rect::from_center_size(arm_c, vec2(20.0, 20.0)), hid.with("arm"), Sense::click());
            let at = ui.ctx().animate_bool_with_time(hid.with("arm_t"), is_armed, 0.15);
            hp.circle(arm_c, 7.5, lerp_color(CARD, RED, at), Stroke::new(2.0, INK));
            hp.circle_filled(arm_c, 2.5, lerp_color(RED, CARD, at));
            if ar.clicked() {
                edits.push(Edit::Arm(tr.id));
            }
            if ar.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            ar.on_hover_text("Arm: record the next takes onto this track");

            // M / S
            let mr = Rect::from_min_size(pos2(hr.left() + 12.0, hr.top() + 31.0), vec2(22.0, 18.0));
            if chip(&mut hu, mr, hid.with("m"), "M", tr.mute, YELLOW).clicked() {
                edits.push(Edit::Track(tr.id, |t| t.mute = !t.mute));
            }
            let srr = mr.translate(vec2(26.0, 0.0));
            if chip(&mut hu, srr, hid.with("s"), "S", tr.solo, BLUE).clicked() {
                edits.push(Edit::Track(tr.id, |t| t.solo = !t.solo));
            }

            // pan, gain
            let pan_r = Rect::from_min_max(pos2(hr.left() + 80.0, hr.top() + 37.0), pos2(hr.left() + 116.0, hr.top() + 43.0));
            hp.text(pos2(pan_r.left() - 7.0, pan_r.center().y), Align2::CENTER_CENTER, "L", cond(11.0), MUTED);
            hp.text(pos2(pan_r.right() + 7.0, pan_r.center().y), Align2::CENTER_CENTER, "R", cond(11.0), MUTED);
            let (pan_new, pan_act) = fader(&mut hu, pan_r, hid.with("pan"), (tr.pan + 1.0) * 0.5, true, BLUE);
            if let Some(n) = pan_new {
                let pv = n * 2.0 - 1.0;
                edits.push(Edit::Pan(tr.id, if pv.abs() < 0.06 { 0.0 } else { pv }));
            }
            let gain_r = Rect::from_min_max(pos2(hr.left() + 130.0, hr.top() + 37.0), pos2(hr.right() - 10.0, hr.top() + 43.0));
            let gn = (tr.gain_db + 36.0) / 42.0;
            let (gain_new, gain_act) = fader(&mut hu, gain_r, hid.with("gain"), gn, false, INK);
            if let Some(n) = gain_new {
                let db = n * 42.0 - 36.0;
                edits.push(Edit::Gain(tr.id, if db.abs() < 0.8 { 0.0 } else { db }));
            }

            // name, or the value being dragged
            let label = if pan_act {
                match tr.pan {
                    x if x.abs() < 0.01 => "PAN C".to_string(),
                    x if x < 0.0 => format!("PAN {:.0} L", -x * 100.0),
                    x => format!("PAN {:.0} R", x * 100.0),
                }
            } else if gain_act {
                format!("GAIN {:+.1} dB", tr.gain_db)
            } else {
                tr.name.to_uppercase()
            };
            hp.text(pos2(hr.left() + 34.0, hr.top() + 16.0), Align2::LEFT_CENTER, label, cond(15.0), if tr.mute { MUTED } else { INK });

            // delete: only reachable while hovering the header
            let hov = ptr.is_some_and(|q| hr.contains(q) && heads.contains(q));
            let xt = ui.ctx().animate_bool_with_time(hid.with("x_t"), hov, 0.12);
            if xt > 0.01 {
                let xc = pos2(hr.right() - 14.0, hr.top() + 15.0);
                let xr = hu.interact(Rect::from_center_size(xc, vec2(18.0, 18.0)), hid.with("x"), Sense::click());
                let fill = if xr.hovered() { RED } else { CARD };
                hp.circle(xc, 8.0 * xt, fill.gamma_multiply(xt), Stroke::new(1.5, INK.gamma_multiply(xt)));
                hp.text(xc + vec2(0.0, -1.0), Align2::CENTER_CENTER, "×", body(13.0), INK.gamma_multiply(xt));
                if xr.clicked() && xt > 0.9 {
                    edits.push(Edit::DelTrack(tr.id));
                }
                if xr.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
            }
        }

        // column divider, ruler underline
        p.line_segment([pos2(heads.right(), body_r.top()), pos2(heads.right(), body_r.bottom())], Stroke::new(2.0, INK));
        p.line_segment([pos2(body_r.left(), ruler.bottom()), pos2(body_r.right(), ruler.bottom())], Stroke::new(1.5, INK));
        p.line_segment([body_r.left_top(), body_r.right_top()], Stroke::new(2.0, INK));

        // playhead
        let px = x_of(v.ph);
        if px >= lanes.left() - 1.0 && px <= lanes.right() {
            let col = if rec_on { RED } else { INK };
            rp.line_segment([pos2(px, ruler.top()), pos2(px, lanes.bottom())], Stroke::new(2.0, col));
            let tri = vec![pos2(px - 6.0, ruler.top() + 1.0), pos2(px + 6.0, ruler.top() + 1.0), pos2(px, ruler.top() + 10.0)];
            rp.add(Shape::convex_polygon(tri, RED, Stroke::new(1.5, INK)));
        }

        // clip drag: absolute targets from the pointer, so nothing accumulates
        if let Some((cid, kind, off)) = v.grab {
            if !ui.input(|i| i.pointer.any_down()) {
                v.grab = None;
            } else if let (Some(q), Some(c)) = (ptr, tracks.iter().flat_map(|t| t.clips.iter()).find(|c| c.id == cid)) {
                let target = ((t_of(q.x) - off).max(0.0) * sr) as i64;
                let cur = if kind == Grab::End { c.end() } else { c.start } as i64;
                if target != cur {
                    self.e.edit(|r| {
                        if let Some(c) = r.clip_mut(cid) {
                            match kind {
                                Grab::Move => c.slide(target),
                                Grab::Start => c.trim_start(target),
                                Grab::End => c.trim_end(target),
                            }
                        }
                    });
                }
            }
        }

        if let Some((id, at)) = split {
            self.e.edit(|r| r.split_clip(id, at));
        }
        if self.timeline && !ui.ctx().egui_wants_keyboard_input() {
            let (del, cut) = ui.input(|i| (i.key_pressed(egui::Key::Backspace) || i.key_pressed(egui::Key::Delete), i.key_pressed(egui::Key::S)));
            if let Some(id) = v.sel {
                if del {
                    self.e.edit(|r| r.delete_clip(id));
                    v.sel = None;
                } else if cut {
                    let at = sh.play_pos.load(Relaxed);
                    self.e.edit(|r| r.split_clip(id, at));
                }
            }
        }
        if !edits.is_empty() {
            self.e.edit(|r| {
                for ed in edits {
                    match ed {
                        Edit::Track(id, f) => {
                            if let Some(t) = r.track_mut(id) {
                                f(t)
                            }
                        }
                        Edit::Pan(id, x) => {
                            if let Some(t) = r.track_mut(id) {
                                t.pan = x
                            }
                        }
                        Edit::Gain(id, x) => {
                            if let Some(t) = r.track_mut(id) {
                                t.gain_db = x
                            }
                        }
                        Edit::Arm(id) => r.armed = if r.armed == Some(id) { None } else { Some(id) },
                        Edit::DelTrack(id) => {
                            r.delete_track(id);
                        }
                    }
                }
            });
        }
        ui.data_mut(|d| d.insert_temp(vid, v));
    }
}

fn paint_clip(p: &egui::Painter, cr: Rect, c: &Clip, color: Color32, selected: bool, lift: f32, fpp: f32, vis: Rect) {
    let rr = cr.translate(vec2(-2.0, -2.0) * lift);
    p.rect_filled(cr.translate(vec2(3.0, 3.0) + vec2(2.0, 2.0) * lift), 6, INK);
    p.rect(rr, 6, color, Stroke::new(if selected { 3.5 } else { 2.0 }, INK), StrokeKind::Inside);
    let ink = if color == BLUE || color == RED { CARD } else { INK };
    let inner = rr.shrink2(vec2(2.0, 4.0));
    paint_wave(p, inner, &c.src.peaks, c.offset as f32, fpp, vis, ink.gamma_multiply(0.8));
    if rr.width() > 54.0 {
        let name = c.src.name.split(" · ").next().unwrap_or("").to_uppercase();
        let tx = rr.left().max(vis.left()) + 7.0;
        if tx + 40.0 < rr.right() {
            p.text(pos2(tx, rr.top() + 9.0), Align2::LEFT_CENTER, name, cond(11.0), ink);
        }
    }
    if selected {
        p.rect_filled(Rect::from_min_size(rr.left_bottom() + vec2(6.0, -6.0), vec2((rr.width() - 12.0).max(0.0), 2.5)), 1, ink);
    }
}

/// Mirrored peak envelope; `f0` is the source frame at `r.left()`, `fpp` frames per pixel.
fn paint_wave(p: &egui::Painter, r: Rect, peaks: &[f32], f0: f32, fpp: f32, vis: Rect, col: Color32) {
    let hop = PEAK_HOP as f32;
    let (mid, hh) = (r.center().y, r.height() * 0.42);
    let mut x = r.left().max(vis.left() - 2.0);
    let stop = r.right().min(vis.right() + 2.0);
    while x < stop {
        let fa = f0 + (x - r.left()) * fpp;
        let k0 = (fa / hop).max(0.0) as usize;
        if k0 >= peaks.len() {
            break;
        }
        let k1 = (((fa + 2.0 * fpp) / hop).ceil() as usize).clamp(k0 + 1, peaks.len());
        let pk = peaks[k0..k1].iter().fold(0.0f32, |a, &b| a.max(b)).min(1.0);
        let h = (pk.sqrt() * hh).max(0.6);
        p.line_segment([pos2(x + 1.0, mid - h), pos2(x + 1.0, mid + h)], Stroke::new(1.6, col));
        x += 2.0;
    }
}

/// Slim horizontal fader: drag or click to set, double-click resets. Returns (new value, active).
fn fader(ui: &mut Ui, r: Rect, id: Id, norm: f32, bipolar: bool, accent: Color32) -> (Option<f32>, bool) {
    let resp = ui.interact(r.expand2(vec2(5.0, 8.0)), id, Sense::click_and_drag());
    let mut out = None;
    if resp.is_pointer_button_down_on() {
        if let Some(q) = local_ptr(ui) {
            out = Some(((q.x - r.left()) / r.width()).clamp(0.0, 1.0));
        }
    }
    if resp.double_clicked() {
        out = Some(if bipolar { 0.5 } else { 36.0 / 42.0 });
    }
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    let n = ui.ctx().animate_value_with_time(id.with("v"), out.unwrap_or(norm).clamp(0.0, 1.0), 0.06);
    let p = ui.painter();
    p.rect(r, 3, CARD, Stroke::new(1.5, INK), StrokeKind::Inside);
    let zero = r.left() + r.width() * if bipolar { 0.5 } else { 0.0 };
    let x = r.left() + r.width() * n;
    let fill = Rect::from_min_max(pos2(zero.min(x), r.top() + 1.5), pos2(zero.max(x), r.bottom() - 1.5));
    p.rect_filled(fill, 1, accent);
    if bipolar {
        p.line_segment([pos2(zero, r.top() - 3.0), pos2(zero, r.bottom() + 3.0)], Stroke::new(1.0, INK.gamma_multiply(0.5)));
    }
    let active = resp.hovered() || resp.dragged() || resp.is_pointer_button_down_on();
    let thumb = Rect::from_center_size(pos2(x, r.center().y), vec2(7.0, if active { 16.0 } else { 14.0 }));
    p.rect_filled(thumb.translate(vec2(1.5, 1.5)), 2, INK);
    p.rect(thumb, 2, CARD, Stroke::new(2.0, INK), StrokeKind::Inside);
    (out, active)
}

fn clock(t: f32) -> String {
    let t = t.max(0.0);
    format!("{}:{:04.1}", (t / 60.0) as u32, t % 60.0)
}

fn tick_label(t: f32, step: f32) -> String {
    let m = (t / 60.0) as u32;
    let s = t - m as f32 * 60.0;
    if step < 1.0 {
        format!("{m}:{s:04.1}")
    } else {
        format!("{m}:{:02}", s.round() as u32)
    }
}

fn round_button(ui: &mut Ui, c: Pos2, rad: f32, id: Id, fill: Color32, pulse: bool, now: f64) -> bool {
    let resp = ui.interact(Rect::from_center_size(c, vec2(rad * 2.0, rad * 2.0)), id, Sense::click());
    let target = if resp.is_pointer_button_down_on() { 3.0 } else if resp.hovered() { -1.0 } else { 0.0 };
    let d = ui.ctx().animate_value_with_time(id.with("press"), target, 0.08);
    let p = ui.painter();
    p.circle_filled(c + vec2(3.0, 3.0), rad, INK);
    let fill = if pulse { lerp_color(fill, YELLOW, (0.5 + 0.5 * (now * 5.0).sin() as f32) * 0.35) } else { fill };
    p.circle(c + vec2(d, d) * 0.6, rad, fill, Stroke::new(LINE, INK));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

fn paint_rewind(p: &egui::Painter, c: Pos2, col: Color32) {
    p.rect_filled(Rect::from_center_size(c + vec2(-7.0, 0.0), vec2(2.5, 12.0)), 0, col);
    p.add(Shape::convex_polygon(vec![c + vec2(-5.0, 0.0), c + vec2(6.0, -6.5), c + vec2(6.0, 6.5)], col, Stroke::NONE));
}
