use super::*;
use prozess_core::testing::*;
use std::f32::consts::PI;

const SR: f32 = 48000.0;

fn params(over: &[(&str, f32)]) -> Vec<f32> {
    let mut v = INFO.defaults();
    for (id, x) in over {
        let i = INFO.param_index(id).unwrap();
        v[i] = INFO.params[i].clamp(*x);
    }
    v
}

fn sine(freq: f32, amp: f32, secs: f32) -> Vec<f32> {
    (0..(SR * secs) as usize).map(|i| amp * (2.0 * PI * freq * i as f32 / SR).sin()).collect()
}

fn gain_db(p: &[f32], freq: f32, amp: f32) -> f32 {
    let mut fx = create(SR);
    let x = sine(freq, amp, 1.5);
    let (l, _) = run(fx.as_mut(), p, &x);
    let tail = &l[l.len() / 2..];
    level_at(tail, SR, freq) - level_at(&x[x.len() / 2..], SR, freq)
}

#[test]
fn presets_are_sane_and_level_matched() {
    let input = guitar_phrase(SR);
    let in_rms = rms(&input);
    for (name, r, p) in check_presets(&INFO, SR) {
        let db = 20.0 * (r / in_rms).log10();
        println!("{name:>14}: rms {db:+.2} dB, peak {p:.3}");
        assert!(db.abs() < 3.0, "{name} level {db:+.2} dB");
    }
}

#[test]
fn render_presets() {
    let input = guitar_phrase(SR);
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/renders");
    std::fs::create_dir_all(dir).unwrap();
    let mut all: Vec<(String, Vec<f32>)> = vec![("default".into(), INFO.defaults())];
    all.extend(INFO.presets.iter().map(|p| (p.name.to_string(), INFO.preset_values(p.name).unwrap())));
    for (name, p) in all {
        let mut fx = create(SR);
        let (l, r) = run(fx.as_mut(), &p, &input);
        let file = format!("{dir}/{}.wav", name.to_lowercase().replace(' ', "_"));
        write_wav(&file, &l, &r, SR as u32).unwrap();
    }
}

#[test]
fn static_notches_land_where_theory_says() {
    // 4 first-order allpasses at fc: total phase -8 atan(f/fc) = -pi at f = fc tan(pi/8).
    let p = params(&[("depth", 0.0), ("center", 1000.0), ("stages", 0.0), ("feedback", 0.0), ("drive", 0.0), ("stereo", 0.0)]);
    let notch = 1000.0 * (PI / 8.0).tan();
    let at_notch = gain_db(&p, notch, 0.3);
    let below = gain_db(&p, 100.0, 0.3);
    println!("notch {notch:.1} Hz: {at_notch:.1} dB, 100 Hz: {below:.1} dB");
    assert!(at_notch < below - 25.0);
    let upper = 1000.0 * (3.0 * PI / 8.0).tan();
    assert!(gain_db(&p, upper, 0.3) < below - 25.0);
}

#[test]
fn lfo_sweeps_the_notch() {
    let p = params(&[("rate", 0.3), ("depth", 0.8), ("center", 800.0), ("stages", 0.0), ("drive", 0.0)]);
    let mut fx = create(SR);
    let x = sine(400.0, 0.3, 5.0);
    let (l, _) = run(fx.as_mut(), &p, &x);
    let blocks: Vec<f32> = l[SR as usize..].chunks(480).map(rms).collect();
    let (lo, hi) = blocks.iter().fold((f32::MAX, 0.0f32), |(a, b), &x| (a.min(x), b.max(x)));
    let swing = 20.0 * (hi / lo.max(1e-9)).log10();
    println!("400 Hz swing {swing:.1} dB");
    assert!(swing > 15.0);
}

#[test]
fn envelope_pushes_the_sweep() {
    let base = [("depth", 0.0), ("center", 400.0), ("stages", 0.0), ("feedback", 0.0), ("drive", 0.0)];
    let f = 400.0 * (PI / 8.0).tan();
    let mut on = base.to_vec();
    on.push(("env", 1.0));
    let p_on = params(&on);
    let p_off = params(&base);
    let soft_on = gain_db(&p_on, f, 0.02);
    let loud_on = gain_db(&p_on, f, 0.5);
    let soft_off = gain_db(&p_off, f, 0.02);
    let loud_off = gain_db(&p_off, f, 0.5);
    println!("env on: soft {soft_on:.1} loud {loud_on:.1}; off: soft {soft_off:.1} loud {loud_off:.1}");
    assert!(loud_on - soft_on > 12.0);
    assert!((loud_off - soft_off).abs() < 2.0);
}

/// Multi-tone probe on exact Goertzel bins, tracks the log-spectrum shift between windows.
fn spiral_drift(mode: f32) -> i32 {
    let n = 8192usize;
    let bin = SR / n as f32;
    let mut freqs: Vec<f32> = Vec::new();
    for i in 0..60 {
        let f = 200.0 * 2f32.powf(i as f32 / 11.0);
        let f = (f / bin).round() * bin;
        if freqs.last() != Some(&f) {
            freqs.push(f);
        }
    }
    let secs = 14.0;
    let len = (SR * secs) as usize;
    let x: Vec<f32> = (0..len)
        .map(|t| freqs.iter().enumerate().map(|(k, f)| 0.008 * (2.0 * PI * f * t as f32 / SR + k as f32 * 2.4).sin()).sum())
        .collect();
    let p = params(&[("mode", mode), ("rate", 0.1), ("depth", 0.8), ("center", 900.0), ("stages", 2.0), ("feedback", 0.5), ("drive", 0.0), ("stereo", 0.0)]);
    let mut fx = create(SR);
    let (l, _) = run(fx.as_mut(), &p, &x);
    let hop = (SR * 0.5) as usize;
    let mut spectra = Vec::new();
    let mut start = SR as usize;
    while start + n <= len {
        let w = &l[start..start + n];
        let s: Vec<f32> = freqs.iter().map(|&f| level_at(w, SR, f)).collect();
        let mean = s.iter().sum::<f32>() / s.len() as f32;
        spectra.push(s.into_iter().map(|v| v - mean).collect::<Vec<f32>>());
        start += hop;
    }
    let mut total = 0;
    for pair in spectra.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let best = (-6i32..=6)
            .max_by(|&s1, &s2| {
                let c = |s: i32| -> f32 {
                    (0..a.len() as i32)
                        .filter_map(|i| b.get((i + s) as usize).filter(|_| i + s >= 0).map(|bv| a[i as usize] * bv))
                        .sum::<f32>()
                };
                c(s1).partial_cmp(&c(s2)).unwrap()
            })
            .unwrap();
        total += best;
    }
    total
}

#[test]
fn barber_pole_rises_and_falls_forever() {
    let up = spiral_drift(1.0);
    let down = spiral_drift(2.0);
    println!("spiral drift: up {up}, down {down}");
    assert!(up > 15, "up drift {up}");
    assert!(down < -15, "down drift {down}");
}

#[test]
fn silence_decays_to_silence() {
    for preset in INFO.presets {
        let p = INFO.preset_values(preset.name).unwrap();
        let mut x = guitar_phrase(SR);
        x.extend(std::iter::repeat_n(0.0, (SR * 3.0) as usize));
        let mut fx = create(SR);
        let (l, r) = run(fx.as_mut(), &p, &x);
        let tail = (SR * 0.5) as usize;
        let pk = peak(&l[l.len() - tail..]).max(peak(&r[r.len() - tail..]));
        assert!(pk < 1e-4, "{}: tail peak {pk}", preset.name);
    }
}

#[test]
fn random_parameter_abuse_stays_bounded() {
    let mut seed = 0x1234_5678u32;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
    let input = guitar_phrase(SR);
    let mut fx = create(SR);
    let mut l = vec![0.0; MAX_BLOCK];
    let mut r = vec![0.0; MAX_BLOCK];
    let mut p = INFO.defaults();
    for (b, chunk) in input.chunks(MAX_BLOCK).enumerate() {
        for (i, spec) in INFO.params.iter().enumerate() {
            let u = rnd();
            p[i] = if u < 0.15 { spec.min } else if u < 0.3 { spec.max } else { spec.from_norm(rnd()) };
        }
        if b % 97 == 0 {
            p[FEEDBACK] = f32::NAN;
        }
        let n = chunk.len();
        for i in 0..n {
            l[i] = chunk[i] * 4.0;
            r[i] = -chunk[i] * 2.0;
        }
        fx.process(&p, &mut l[..n], &mut r[..n]);
        assert_sane("abuse/L", &l[..n]);
        assert_sane("abuse/R", &r[..n]);
    }
}

#[test]
fn choice_changes_do_not_click() {
    let x = sine(220.0, 0.4, 3.0);
    let mut fx = create(SR);
    let mut p = INFO.defaults();
    let mut l = x.clone();
    let mut r = x.clone();
    for (b, (cl, cr)) in l.chunks_mut(128).zip(r.chunks_mut(128)).enumerate() {
        p[STAGES] = ((b / 40) % 5) as f32;
        p[MODE] = ((b / 110) % 3) as f32;
        p[SHAPE] = ((b / 70) % 4) as f32;
        fx.process(&p, cl, cr);
    }
    let max_step = l.windows(2).skip(4800).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    println!("max step {max_step:.4}");
    assert!(max_step < 0.08, "click: {max_step}");
}

#[test]
fn realtime_factor_is_high() {
    let def = realtime_factor(&INFO, &INFO.defaults(), SR, 20.0);
    let worst = params(&[("mode", 1.0), ("stages", 4.0), ("feedback", 0.9), ("drive", 1.0), ("spread", 1.0)]);
    let w = realtime_factor(&INFO, &worst, SR, 20.0);
    println!("realtime factor: default {def:.0}x, barber 12-stage {w:.0}x");
    assert!(def > 200.0);
    assert!(w > 120.0, "worst case {w}");
}

#[test]
fn input_peak_reference() {
    println!("phrase peak {:.3}", peak(&guitar_phrase(SR)));
}
