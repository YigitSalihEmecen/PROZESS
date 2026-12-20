use prozess_core::dsp::{Biquad, BiquadType};
use prozess_core::testing::{assert_sane, level_at, peak, rms, write_wav};
use prozess_core::MAX_BLOCK;
use prozess_synth::*;

const SR: f32 = 48000.0;

/// Tests run one at a time so the realtime measurement is not disturbed by the other tests.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Copy, Debug)]
enum Ev {
    On(u8, f32),
    Off(u8),
    Bend(f32),
    Expr(f32),
    AllOff,
    Param(usize, f32),
}

fn defaults() -> Vec<f32> {
    PARAMS.iter().map(|p| p.default).collect()
}

fn idx(id: &str) -> usize {
    PARAMS.iter().position(|p| p.id == id).unwrap_or_else(|| panic!("no param {id}"))
}

fn preset(name: &str) -> Vec<f32> {
    let p = PRESETS.iter().find(|p| p.name == name).unwrap();
    let mut v = defaults();
    for (id, val) in p.values {
        let i = idx(id);
        v[i] = PARAMS[i].clamp(*val);
    }
    v
}

fn with(mut v: Vec<f32>, kv: &[(&str, f32)]) -> Vec<f32> {
    for (id, val) in kv {
        v[idx(id)] = *val;
    }
    v
}

fn render(params: &[f32], events: &[(f32, Ev)], seconds: f32) -> (Vec<f32>, Vec<f32>) {
    let n = (SR * seconds) as usize;
    let mut s = Synth::new(SR);
    let mut p = params.to_vec();
    let mut l = vec![0.0; n];
    let mut r = vec![0.0; n];
    let mut evs: Vec<(usize, Ev)> = events.iter().map(|(t, e)| ((t * SR) as usize, *e)).collect();
    evs.sort_by_key(|e| e.0);
    let sizes = [MAX_BLOCK, 64, 128, 1, 200, 32, 256, 17];
    let (mut pos, mut k, mut ei) = (0, 0, 0);
    while pos < n {
        while ei < evs.len() && evs[ei].0 <= pos {
            match evs[ei].1 {
                Ev::On(note, v) => s.note_on(note, v),
                Ev::Off(note) => s.note_off(note),
                Ev::Bend(b) => s.pitch_bend(b),
                Ev::Expr(e) => s.set_expression(e),
                Ev::AllOff => s.all_notes_off(),
                Ev::Param(i, v) => p[i] = v,
            }
            ei += 1;
        }
        let mut m = sizes[k % sizes.len()].min(n - pos);
        if ei < evs.len() {
            m = m.min(evs[ei].0 - pos).max(1);
        }
        s.process(&p, &mut l[pos..pos + m], &mut r[pos..pos + m]);
        pos += m;
        k += 1;
    }
    (l, r)
}

/// Guitar-like envelope following the held notes, as the detector would report it.
fn add_expression(evs: &mut Vec<(f32, Ev)>, until: f32) {
    let notes: Vec<(f32, f32, f32)> = {
        let mut v = Vec::new();
        for (t, e) in evs.iter() {
            if let Ev::On(n, vel) = e {
                let off = evs
                    .iter()
                    .filter_map(|(t2, e2)| match e2 {
                        Ev::Off(m) if m == n && t2 > t => Some(*t2),
                        _ => None,
                    })
                    .fold(until, f32::min);
                v.push((*t, off, *vel));
            }
        }
        v
    };
    let mut t = 0.0;
    while t < until {
        let e = notes.iter().filter(|(a, b, _)| t >= *a && t < *b).map(|(a, _, v)| v * (-(t - a) / 1.5).exp()).fold(0.0, f32::max);
        evs.push((t, Ev::Expr(e)));
        t += 0.01;
    }
}

fn phrase() -> Vec<(f32, Ev)> {
    let mut e = vec![
        (0.0, Ev::On(52, 0.8)),
        (0.45, Ev::Off(52)),
        (0.5, Ev::On(55, 0.7)),
        (0.95, Ev::Off(55)),
        (1.0, Ev::On(57, 0.9)),
        (1.35, Ev::On(59, 0.8)),
        (1.4, Ev::Off(57)),
        (1.8, Ev::Off(59)),
        (1.85, Ev::On(62, 1.0)),
        (3.3, Ev::Off(62)),
    ];
    for i in 0..=12 {
        e.push((2.2 + i as f32 * 0.025, Ev::Bend(2.0 * i as f32 / 12.0)));
        e.push((3.0 + i as f32 * 0.02, Ev::Bend(2.0 - 2.0 * i as f32 / 12.0)));
    }
    for (i, n) in [52u8, 59, 64, 68].into_iter().enumerate() {
        e.push((3.6 + i as f32 * 0.015, Ev::On(n, 0.85)));
        e.push((5.6, Ev::Off(n)));
    }
    add_expression(&mut e, 8.0);
    e
}

fn stress() -> Vec<(f32, Ev)> {
    let mut e = Vec::new();
    let mut t = 0.0;
    for i in 0..24 {
        let n = 50 + ((i * 7) % 19) as u8;
        e.push((t, Ev::On(n, 0.5 + 0.5 * ((i % 3) as f32 / 2.0))));
        e.push((t + 0.085, Ev::Off(n)));
        t += 0.07;
    }
    for i in 0..200 {
        e.push((t + i as f32 * 0.005, Ev::Bend(0.5 * (i as f32 * 0.005 * 6.0 * std::f32::consts::TAU).sin())));
    }
    e.push((t, Ev::On(64, 0.9)));
    e.push((t + 1.0, Ev::Bend(12.0)));
    e.push((t + 1.2, Ev::Bend(-12.0)));
    e.push((t + 1.4, Ev::Bend(0.0)));
    e.push((t + 1.5, Ev::Off(64)));
    t += 1.6;
    for i in 0..14u8 {
        e.push((t + i as f32 * 0.02, Ev::On(40 + i * 3, 1.0)));
    }
    for i in 0..14u8 {
        e.push((t + 1.0 + i as f32 * 0.003, Ev::Off(40 + i * 3)));
    }
    t += 1.2;
    for i in 0..16 {
        e.push((t + i as f32 * 0.03, Ev::On(60, 0.7)));
        e.push((t + i as f32 * 0.03 + 0.02, Ev::Off(60)));
    }
    t += 0.6;
    for n in [48u8, 52, 55, 59] {
        e.push((t, Ev::On(n, 0.8)));
    }
    e.push((t + 0.5, Ev::AllOff));
    add_expression(&mut e, t + 1.0);
    e
}

fn slug(name: &str) -> String {
    name.to_lowercase().replace([' ', '.'], "_")
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

#[test]
fn params_and_presets_are_valid() {
    let _serial = serial();
    assert!(PARAMS.len() <= 32);
    assert!(PRESETS.len() >= 16);
    for (i, p) in PARAMS.iter().enumerate() {
        assert!(p.name.len() <= 10, "{} name too long", p.id);
        assert!(PARAMS.iter().skip(i + 1).all(|q| q.id != p.id), "dup {}", p.id);
        assert!(p.default >= p.min && p.default <= p.max);
    }
    for pr in PRESETS {
        for (id, _) in pr.values {
            idx(id);
        }
    }
}

#[test]
fn every_preset_renders_phrase() {
    let _serial = serial();
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/renders");
    std::fs::create_dir_all(dir).unwrap();
    let ev = phrase();
    let mut all = vec![("default".to_string(), defaults())];
    all.extend(PRESETS.iter().map(|p| (p.name.to_string(), preset(p.name))));
    let mut levels = Vec::new();
    for (name, p) in &all {
        let (l, r) = render(p, &ev, 8.0);
        assert_sane(&format!("{name}/L"), &l);
        assert_sane(&format!("{name}/R"), &r);
        let lv = db(rms(&l[..(5.6 * SR) as usize]));
        println!("{name:16} rms {lv:6.1} dB  peak {:6.1} dB", db(peak(&l).max(peak(&r))));
        assert!(lv > -30.0, "{name} too quiet: {lv}");
        assert!(lv < -6.0, "{name} too loud: {lv}");
        assert!(peak(&l).max(peak(&r)) < 1.0, "{name} clips into the safety limiter");
        levels.push(lv);
        write_wav(&format!("{dir}/{}.wav", slug(name)), &l, &r, SR as u32).unwrap();
    }
    let (lo, hi) = levels.iter().fold((f32::MAX, f32::MIN), |(a, b), &x| (a.min(x), b.max(x)));
    println!("preset loudness spread {:.1} dB", hi - lo);
    assert!(hi - lo < 12.0, "presets loudness spread {}", hi - lo);
}

#[test]
fn rapid_legato_overlap_bends_in_every_preset_and_mode() {
    let _serial = serial();
    let ev = stress();
    let end = ev.iter().map(|e| e.0).fold(0.0, f32::max);
    for pr in PRESETS {
        for mode in [None, Some(0.0), Some(1.0), Some(2.0)] {
            let mut p = preset(pr.name);
            if let Some(m) = mode {
                p[idx("mode")] = m;
            }
            let (l, r) = render(&p, &ev, end + 9.0);
            let label = format!("{}/{mode:?}", pr.name);
            assert_sane(&label, &l);
            assert_sane(&label, &r);
            assert!(rms(&l) > 1e-3, "{label} silent");
            let tail = &l[l.len() - (0.5 * SR) as usize..];
            assert!(peak(tail) < 1e-3, "{label} does not decay to silence: {}", peak(tail));
        }
    }
}

#[test]
fn random_parameter_abuse_stays_bounded() {
    let _serial = serial();
    let mut s = Synth::new(SR);
    let mut seed = 0x2545_F491u32;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
    let mut l = vec![0.0; MAX_BLOCK];
    let mut r = vec![0.0; MAX_BLOCK];
    let mut p = defaults();
    for b in 0..6000 {
        for (i, spec) in PARAMS.iter().enumerate() {
            if rnd() < 0.3 {
                p[i] = match rnd() {
                    x if x < 0.25 => spec.min,
                    x if x < 0.5 => spec.max,
                    x => spec.from_norm(x),
                };
            }
        }
        if b % 3 == 0 {
            s.note_on((rnd() * 127.0) as u8, rnd());
        }
        if b % 4 == 0 {
            s.note_off((rnd() * 127.0) as u8);
        }
        if b % 7 == 0 {
            s.pitch_bend(rnd() * 48.0 - 24.0);
        }
        s.set_expression(rnd());
        if b % 500 == 0 {
            s.all_notes_off();
        }
        if b % 11 == 0 {
            p[0] = f32::NAN;
        }
        let n = 1 + (rnd() * (MAX_BLOCK - 1) as f32) as usize;
        s.process(&p, &mut l[..n], &mut r[..n]);
        assert_sane(&format!("abuse block {b}"), &l[..n]);
        assert_sane(&format!("abuse block {b}"), &r[..n]);
    }
}

/// Peak of the output above ~9 kHz: clean configurations have essentially nothing there, so any step
/// discontinuity (click) at a note boundary, steal, retrigger, mode or engine switch shows up.
fn hf_peak(x: &[f32]) -> f32 {
    let mut a = Biquad::new(BiquadType::HighPass, SR, 9000.0, 0.54);
    let mut b = Biquad::new(BiquadType::HighPass, SR, 9000.0, 1.31);
    let (mut best, mut at) = (0.0f32, 0);
    for (i, &s) in x.iter().enumerate() {
        let y = b.process(a.process(s)).abs();
        if i > 64 && y > best {
            best = y;
            at = i;
        }
    }
    println!("  max HF at {:.4} s", at as f32 / SR);
    best
}

#[test]
fn no_clicks_at_note_boundaries() {
    let _serial = serial();
    let clean = with(
        defaults(),
        &[
            ("detune", 0.0), ("cutoff", 700.0), ("resonance", 0.1), ("filter_env", 0.0), ("attack", 4.0), ("decay", 100.0),
            ("sustain", 1.0), ("release", 20.0), ("chorus", 0.0), ("expression", 0.0), ("tape_age", 0.0), ("fm_index", 0.0),
            ("click", 0.0), ("registration", 4.0), ("glide", 0.0), ("level", 0.45),
        ],
    );
    let mut ev = Vec::new();
    let mut t = 0.05;
    for i in 0..12u8 {
        ev.push((t, Ev::On(45 + i * 2, 0.8)));
        ev.push((t + 0.13, Ev::Off(45 + i * 2)));
        t += 0.09;
    }
    for i in 0..14u8 {
        ev.push((t + i as f32 * 0.04, Ev::On(45 + i, 0.8)));
    }
    t += 0.8;
    ev.push((t, Ev::Bend(3.0)));
    ev.push((t + 0.1, Ev::Bend(0.0)));
    for i in 0..14u8 {
        ev.push((t + 0.2 + i as f32 * 0.01, Ev::Off(45 + i)));
    }
    t += 0.5;
    for i in 0..10 {
        ev.push((t + i as f32 * 0.05, Ev::On(57, 0.8)));
    }
    ev.push((t + 0.6, Ev::Off(57)));
    t += 0.7;
    ev.push((t, Ev::On(50, 0.8)));
    ev.push((t + 0.1, Ev::On(57, 0.8)));
    ev.push((t + 0.2, Ev::Param(idx("filter"), 1.0)));
    ev.push((t + 0.35, Ev::Param(idx("cutoff"), 3000.0)));
    ev.push((t + 0.5, Ev::AllOff));
    t += 0.7;
    ev.push((t, Ev::Param(idx("mode"), 2.0)));
    for i in 0..10u8 {
        ev.push((t + 0.05 + i as f32 * 0.06, Ev::On(50 + (i % 5) * 2, 0.8)));
        ev.push((t + 0.05 + i as f32 * 0.06 + 0.075, Ev::Off(50 + (i % 5) * 2)));
    }
    t += 0.9;
    ev.push((t, Ev::Param(idx("mode"), 1.0)));
    for i in 0..6u8 {
        ev.push((t + 0.05 + i as f32 * 0.08, Ev::On(52 + i, 0.8)));
    }
    ev.push((t + 0.6, Ev::AllOff));
    t += 0.8;
    ev.push((t, Ev::Param(idx("mode"), 0.0)));
    ev.push((t + 0.01, Ev::On(50, 0.8)));
    ev.push((t + 0.02, Ev::On(57, 0.8)));
    for (i, (id, v)) in [("rotary", 1.0), ("registration", 5.0), ("percussion", 1.0), ("rotary", 0.0), ("percussion", 0.0), ("registration", 4.0)].into_iter().enumerate() {
        ev.push((t + 0.1 + i as f32 * 0.1, Ev::Param(idx(id), v)));
    }
    ev.push((t + 0.8, Ev::AllOff));
    let end = t + 1.0;

    for (label, engine) in [("analog", 0.0), ("organ", 1.0), ("tape", 2.0), ("fm", 3.0)] {
        let p = with(clean.clone(), &[("engine", engine)]);
        let (l, r) = render(&p, &ev, end);
        let hf = hf_peak(&l).max(hf_peak(&r));
        println!("{label}: peak {:.1} dB, HF peak {:.1} dB", db(peak(&l)), db(hf));
        assert!(peak(&l) > 0.1, "{label} too quiet for the test");
        assert!(hf < 0.006, "{label}: click energy {hf}");
    }

    let mut sw = vec![(0.05, Ev::On(50, 0.8)), (0.06, Ev::On(57, 0.8))];
    for (i, e) in [3.0, 1.0, 0.0, 3.0].into_iter().enumerate() {
        sw.push((0.3 + i as f32 * 0.3, Ev::Param(0, e)));
    }
    sw.push((1.6, Ev::AllOff));
    let (l, _) = render(&with(clean.clone(), &[("cutoff", 2000.0)]), &sw, 2.0);
    let hf = hf_peak(&l);
    println!("engine switching: HF peak {:.1} dB", db(hf));
    assert!(hf < 0.006, "engine switch clicks: {hf}");
}

fn tone(p: &[f32], note: u8, secs: f32) -> Vec<f32> {
    render(p, &[(0.0, Ev::On(note, 0.9))], secs).0
}

#[test]
fn pitch_sub_bend_and_filter_do_what_they_claim() {
    let _serial = serial();
    let base = with(defaults(), &[("cutoff", 18000.0), ("filter_env", 0.0), ("chorus", 0.0), ("detune", 0.0)]);
    let x = tone(&base, 57, 1.0);
    let w = &x[24000..];
    assert!(level_at(w, SR, 220.0) > level_at(w, SR, 233.0) + 20.0);
    assert!(level_at(w, SR, 440.0) > level_at(w, SR, 220.0) - 9.0, "saw has strong 2nd harmonic");

    let sub = tone(&with(base.clone(), &[("sub", 1.0)]), 57, 1.0);
    assert!(level_at(&sub[24000..], SR, 110.0) > level_at(w, SR, 110.0) + 15.0);

    let bent = render(&base, &[(0.0, Ev::On(57, 0.9)), (0.0, Ev::Bend(2.0))], 1.0).0;
    let bw = &bent[24000..];
    assert!(level_at(bw, SR, 246.94) > level_at(bw, SR, 220.0) + 15.0);

    let dark = tone(&with(base.clone(), &[("cutoff", 300.0)]), 57, 1.0);
    let bright = tone(&with(base.clone(), &[("cutoff", 6000.0)]), 57, 1.0);
    let d = level_at(&bright[24000..], SR, 2640.0) - level_at(&dark[24000..], SR, 2640.0);
    assert!(d > 20.0, "cutoff range {d}");

    let sq = tone(&with(base.clone(), &[("shape", 0.5)]), 57, 1.0);
    let s = &sq[24000..];
    assert!(level_at(s, SR, 660.0) > level_at(s, SR, 440.0) + 20.0, "square: odd harmonics only");
}

#[test]
fn quick_engine_flip_does_not_mute() {
    let _serial = serial();
    let p = defaults();
    let ev = [(0.0, Ev::On(57, 0.9)), (0.1, Ev::Param(0, 3.0)), (0.102, Ev::Param(0, 0.0))];
    let x = render(&p, &ev, 0.5).0;
    assert!(rms(&x[(0.3 * SR) as usize..]) > 0.02, "switching away and back must not leave the synth muted");
}

#[test]
fn legato_glides_without_retrigger() {
    let _serial = serial();
    let p = with(defaults(), &[("mode", 2.0), ("glide", 150.0), ("cutoff", 18000.0), ("filter_env", 0.0), ("chorus", 0.0), ("detune", 0.0), ("sustain", 0.5), ("decay", 100.0)]);
    let ev = [(0.0, Ev::On(57, 0.9)), (0.5, Ev::On(69, 0.9)), (0.55, Ev::Off(57))];
    let x = render(&p, &ev, 1.5).0;
    let before = rms(&x[(0.45 * SR) as usize..(0.5 * SR) as usize]);
    let after = rms(&x[(0.5 * SR) as usize..(0.56 * SR) as usize]);
    assert!(after < before * 1.3, "legato must not retrigger the envelope: {before} -> {after}");
    let w = &x[(1.0 * SR) as usize..];
    assert!(level_at(w, SR, 440.0) > level_at(w, SR, 220.0) + 20.0);
    let mid = &x[(0.53 * SR) as usize..(0.58 * SR) as usize];
    assert!(level_at(mid, SR, 440.0) < level_at(&x[(1.0 * SR) as usize..(1.05 * SR) as usize], SR, 440.0) - 6.0, "glide in progress");

    let mono = with(p.clone(), &[("mode", 1.0), ("glide", 0.0), ("shape", 0.5)]);
    let y = render(&mono, &[(0.0, Ev::On(57, 0.9)), (0.5, Ev::On(69, 0.9)), (0.8, Ev::Off(69))], 1.5).0;
    let w = &y[(0.6 * SR) as usize..(0.8 * SR) as usize];
    assert!(level_at(w, SR, 440.0) > level_at(w, SR, 220.0) + 20.0);
    let back = &y[(1.0 * SR) as usize..(1.2 * SR) as usize];
    assert!(level_at(back, SR, 220.0) > level_at(back, SR, 440.0) + 20.0, "mono returns to the held note");
}

#[test]
fn organ_drawbars_percussion_and_rotary() {
    let _serial = serial();
    let jazz = with(preset("Jazz Organ"), &[("rotary", 0.0), ("drive", 0.0), ("chorus", 0.0), ("percussion", 0.0), ("click", 0.0)]);
    let x = tone(&jazz, 57, 1.0);
    let w = &x[24000..];
    let f = level_at(w, SR, 220.0);
    assert!(level_at(w, SR, 110.0) > f - 10.0, "16' present");
    assert!(level_at(w, SR, 330.0) > f - 10.0, "5 1/3' present");
    assert!(level_at(w, SR, 440.0) < f - 30.0, "4' drawn out");

    let perc = with(jazz.clone(), &[("percussion", 1.0)]);
    let y = render(&perc, &[(0.0, Ev::On(57, 0.9)), (0.6, Ev::On(64, 0.9))], 1.2).0;
    let first = level_at(&y[0..4800], SR, 440.0);
    let second = level_at(&y[(0.6 * SR) as usize..(0.6 * SR) as usize + 4800], SR, 659.26);
    assert!(first > f - 15.0, "percussion pings on the first note");
    assert!(second < first - 15.0, "single-trigger percussion: no ping on legato notes ({first} vs {second})");

    let rot = with(jazz.clone(), &[("rotary", 2.0)]);
    let (l, r) = render(&rot, &[(0.0, Ev::On(69, 0.9))], 3.0);
    let (a, b) = (&l[96000..], &r[96000..]);
    let corr = a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>() / (rms(a) * rms(b) * a.len() as f32);
    println!("rotary L/R correlation {corr:.3}");
    assert!(corr < 0.9, "rotary should decorrelate L/R: {corr}");
}

#[test]
fn tape_engine_character() {
    let _serial = serial();
    let fl = with(preset("Tape Flutes"), &[("chorus", 0.0)]);
    let x = tone(&fl, 69, 1.5);
    let w = &x[48000..];
    assert!(level_at(w, SR, 440.0) > level_at(w, SR, 880.0) + 12.0, "flutes are near-sine");

    let choir = with(preset("Tape Choir"), &[("chorus", 0.0), ("tape_age", 0.0)]);
    let oo = tone(&with(choir.clone(), &[("shape", 0.0)]), 57, 1.5);
    let eh = tone(&with(choir.clone(), &[("shape", 1.0)]), 57, 1.5);
    let tilt = |v: &[f32]| level_at(&v[48000..], SR, 1760.0) - level_at(&v[48000..], SR, 880.0);
    assert!(tilt(&eh) > tilt(&oo) + 10.0, "vowel moves the formants");

    let st = preset("Tape Strings");
    let y = render(&st, &[(0.0, Ev::On(57, 0.9))], 10.0).0;
    assert!(rms(&y[(4.0 * SR) as usize..(5.0 * SR) as usize]) > 0.01, "sustains while the tape plays");
    assert!(peak(&y[(8.6 * SR) as usize..]) < 1e-3, "tape runs out after ~8 s");
    let onset = rms(&y[..(0.02 * SR) as usize]);
    let full = rms(&y[(0.5 * SR) as usize..(0.6 * SR) as usize]);
    assert!(onset < full * 0.5, "soft tape attack");
}

#[test]
fn fm_and_expression() {
    let _serial = serial();
    let bells = preset("Bell Tower");
    let x = tone(&bells, 57, 1.0);
    let w = &x[..12000];
    assert!(level_at(w, SR, 550.0) > level_at(w, SR, 220.0) - 25.0, "inharmonic sideband at 2.5x");

    let ep = preset("Electric Piano");
    let soft = render(&ep, &[(0.0, Ev::On(57, 0.2))], 0.5).0;
    let hard = render(&ep, &[(0.0, Ev::On(57, 1.0))], 0.5).0;
    let bark = |v: &[f32]| level_at(&v[..4800], SR, 3080.0) - level_at(&v[..4800], SR, 220.0);
    assert!(bark(&hard) > bark(&soft) + 6.0, "velocity brightens FM");

    let p = with(defaults(), &[("expression", 1.0)]);
    let loud = render(&p, &[(0.0, Ev::Expr(1.0)), (0.0, Ev::On(57, 0.9))], 0.5).0;
    let quiet = render(&p, &[(0.0, Ev::Expr(0.1)), (0.0, Ev::On(57, 0.9))], 0.5).0;
    let d = db(rms(&loud[12000..])) - db(rms(&quiet[12000..]));
    assert!(d > 8.0, "expression follows picking dynamics: {d}");
}

#[cfg(target_os = "macos")]
fn prefer_performance_cores() {
    extern "C" {
        fn pthread_set_qos_class_self_np(qos: u32, relative: i32) -> i32;
    }
    // QOS_CLASS_USER_INTERACTIVE, as an audio thread would run.
    unsafe {
        pthread_set_qos_class_self_np(0x21, 0);
    }
}
#[cfg(not(target_os = "macos"))]
fn prefer_performance_cores() {}

/// CPU time consumed by this thread, so other processes on a busy machine don't count against the synth.
#[cfg(target_os = "macos")]
fn thread_cpu_secs() -> f64 {
    extern "C" {
        fn clock_gettime_nsec_np(clock: u32) -> u64;
    }
    // CLOCK_THREAD_CPUTIME_ID
    unsafe { clock_gettime_nsec_np(16) as f64 * 1e-9 }
}
#[cfg(not(target_os = "macos"))]
fn thread_cpu_secs() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64()
}

/// Best-of-8 realtime factor in thread CPU time with 8 voices sounding (notes retriggered so decaying presets stay busy).
fn realtime(p: &[f32]) -> f64 {
    prefer_performance_cores();
    let notes = [40u8, 45, 50, 55, 59, 64, 69, 76];
    let secs = 0.5;
    let blocks = (secs * SR) as usize / MAX_BLOCK;
    let mut best = 0.0f64;
    for _ in 0..8 {
        let mut s = Synth::new(SR);
        let mut l = vec![0.0; MAX_BLOCK];
        let mut r = vec![0.0; MAX_BLOCK];
        let t = thread_cpu_secs();
        for b in 0..blocks {
            if b % 100 == 0 {
                notes.iter().for_each(|&n| s.note_on(n, 0.8));
            }
            s.process(p, &mut l, &mut r);
            if b % 100 == 0 {
                assert!(s.active_voices() >= 8, "voices {}", s.active_voices());
            }
        }
        best = best.max(secs as f64 / (thread_cpu_secs() - t));
    }
    best
}

#[test]
fn realtime_factor_with_eight_voices() {
    let _serial = serial();
    let mut worst = f64::MAX;
    for pr in PRESETS {
        let rt = realtime(&with(preset(pr.name), &[("mode", 0.0)]));
        println!("{:16} realtime x{rt:.0}", pr.name);
        worst = worst.min(rt);
    }
    println!("worst realtime factor x{worst:.0}");
    assert!(worst > 80.0, "realtime factor {worst}");
}
