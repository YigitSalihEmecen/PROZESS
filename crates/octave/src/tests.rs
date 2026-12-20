use super::*;
use std::f32::consts::TAU;
use prozess_core::testing::*;
use prozess_core::MAX_BLOCK;

const SR: f32 = 48000.0;

fn params(over: &[(&str, f32)]) -> Vec<f32> {
    let mut p = INFO.defaults();
    for (id, v) in over {
        p[INFO.param_index(id).unwrap()] = *v;
    }
    p
}

fn sines(freqs: &[f32], secs: f32) -> Vec<f32> {
    (0..(SR * secs) as usize)
        .map(|i| freqs.iter().map(|f| (TAU * f * i as f32 / SR).sin()).sum::<f32>() * 0.5 / freqs.len() as f32)
        .collect()
}

fn render(p: &[f32], input: &[f32]) -> Vec<f32> {
    let mut fx = (INFO.create)(SR);
    run(fx.as_mut(), p, input).0
}

fn tail(v: &[f32]) -> &[f32] {
    &v[v.len() / 2..]
}

#[test]
fn presets_sane_and_level_matched() {
    let input = guitar_phrase(SR);
    let in_db = gain_db(rms(&input));
    for (name, out_rms, pk) in check_presets(&INFO, SR) {
        let diff = gain_db(out_rms) - in_db;
        println!("{name:14} rms {diff:+.2} dB  peak {pk:.3}");
        assert!(diff.abs() < 3.0, "{name}: loudness {diff:+.2} dB");
    }
}

fn gain_db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

#[test]
fn renders_presets() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/renders");
    std::fs::create_dir_all(dir).unwrap();
    let input = guitar_phrase(SR);
    let mut all = vec![("default".to_string(), INFO.defaults())];
    all.extend(INFO.presets.iter().map(|p| (p.name.to_string(), INFO.preset_values(p.name).unwrap())));
    for (name, p) in all {
        let mut fx = (INFO.create)(SR);
        let (l, r) = run(fx.as_mut(), &p, &input);
        let file = format!("{dir}/{}.wav", name.to_lowercase().replace(' ', "_"));
        write_wav(&file, &l, &r, SR as u32).unwrap();
    }
}

#[test]
fn random_parameter_abuse_stays_bounded() {
    let mut fx = (INFO.create)(SR);
    let input = guitar_phrase(SR);
    let mut seed = 0x1234_5678u32;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
    let mut p = INFO.defaults();
    let mut l = vec![0.0; MAX_BLOCK];
    let mut r = vec![0.0; MAX_BLOCK];
    for b in 0..(input.len() / MAX_BLOCK) * 2 {
        for (i, spec) in INFO.params.iter().enumerate() {
            let n = rnd();
            p[i] = spec.from_norm(if n < 0.3 { 0.0 } else if n > 0.7 { 1.0 } else { rnd() });
        }
        let off = (b * MAX_BLOCK) % (input.len() - MAX_BLOCK);
        for j in 0..MAX_BLOCK {
            l[j] = input[off + j] * 4.0;
            r[j] = -input[off + j] * 4.0;
        }
        fx.process(&p, &mut l, &mut r);
        assert_sane("abuse/L", &l);
        assert_sane("abuse/R", &r);
    }
}

#[test]
fn silence_in_silence_out() {
    let p = INFO.preset_values("Choir Loft").unwrap();
    let mut input = guitar_phrase(SR);
    input.extend(std::iter::repeat_n(0.0, SR as usize * 2));
    let mut fx = (INFO.create)(SR);
    let (l, r) = run(fx.as_mut(), &p, &input);
    let end = l.len() - SR as usize / 2;
    assert!(peak(&l[end..]) < 1e-5 && peak(&r[end..]) < 1e-5, "tail {}", peak(&l[end..]));
}

#[test]
fn voices_shift_by_octaves() {
    let input = sines(&[220.0], 2.0);
    let solo = |id: &str, extra: &[(&str, f32)]| {
        let mut over = vec![("dry", 0.0), ("sub1", 0.0), (id, 1.0)];
        over.extend_from_slice(extra);
        render(&params(&over), &input)
    };
    let up = solo("up", &[]);
    let (a, b) = (level_at(tail(&up), SR, 440.0), level_at(tail(&up), SR, 220.0));
    println!("up: 440 {a:.1} dB, 220 {b:.1} dB");
    assert!(a > -12.0 && a - b > 40.0);

    let s1 = solo("sub1", &[]);
    let (a, b) = (level_at(tail(&s1), SR, 110.0), level_at(tail(&s1), SR, 220.0));
    println!("sub1: 110 {a:.1} dB, 220 {b:.1} dB");
    assert!(a > -12.0 && a - b > 40.0);

    let s2 = solo("sub2", &[]);
    let (a, b, c) = (level_at(tail(&s2), SR, 55.0), level_at(tail(&s2), SR, 110.0), level_at(tail(&s2), SR, 220.0));
    println!("sub2: 55 {a:.1} dB, 110 {b:.1}, 220 {c:.1} dB");
    assert!(a > -12.0 && a - b > 30.0 && a - c > 30.0);

    let ff = solo("sub1", &[("analog", 1.0)]);
    let (a, b) = (level_at(tail(&ff), SR, 110.0), level_at(tail(&ff), SR, 220.0));
    println!("analog sub1: 110 {a:.1} dB, 220 {b:.1} dB");
    assert!(a > -15.0 && a - b > 20.0);

    let ff2 = solo("sub2", &[("analog", 1.0)]);
    let (a, b) = (level_at(tail(&ff2), SR, 55.0), level_at(tail(&ff2), SR, 220.0));
    println!("analog sub2: 55 {a:.1} dB, 220 {b:.1} dB");
    assert!(a > -15.0 && a - b > 20.0);

    let fz = solo("up", &[("grit", 1.0)]);
    let (a, b) = (level_at(tail(&fz), SR, 440.0), level_at(tail(&fz), SR, 220.0));
    println!("grit up: 440 {a:.1} dB, 220 {b:.1} dB");
    assert!(a > -15.0 && a - b > 20.0);
}

#[test]
fn tracks_plucked_notes() {
    for f in [82.41f32, 110.0, 196.0, 329.6] {
        let input = pluck(SR, f, 2.0, 1.0, 7);
        let fund = level_at(&input[(SR * 0.1) as usize..SR as usize], SR, f);
        for (label, over) in [
            ("sub1", vec![("dry", 0.0), ("sub1", 1.0)]),
            ("analog", vec![("dry", 0.0), ("sub1", 1.0), ("analog", 1.0)]),
            ("sub2", vec![("dry", 0.0), ("sub1", 0.0), ("sub2", 1.0)]),
        ] {
            let out = render(&params(&over), &input);
            let seg = &out[(SR * 0.1) as usize..(SR * 1.0) as usize];
            let target = if label == "sub2" { f * 0.25 } else { f * 0.5 };
            let (t, o) = (level_at(seg, SR, target), level_at(seg, SR, f));
            println!("{label} pluck {f}: target {t:.1} dB, original pitch {o:.1} dB, input fundamental {fund:.1} dB");
            // The polyphonic subs shift every partial, so their sub fundamental is as strong as the
            // played fundamental; the flip-flop sub is a square locked to the fundamental.
            if label == "analog" {
                assert!(t - o > 6.0, "{label} at {f}");
            } else {
                assert!(t > fund - if label == "sub2" { 9.0 } else { 5.0 }, "{label} at {f}");
            }
        }
    }
}

#[test]
fn flat_octave_response_across_the_neck() {
    let mut lv = Vec::new();
    for f in [82.4f32, 98.0, 123.5, 147.0, 185.0, 247.0, 330.0, 415.0, 523.0, 660.0, 880.0, 1175.0] {
        let input = sines(&[f], 1.0);
        let up = render(&params(&[("dry", 0.0), ("sub1", 0.0), ("up", 1.0)]), &input);
        let s1 = render(&params(&[("dry", 0.0), ("sub1", 1.0)]), &input);
        lv.push((f, level_at(tail(&up), SR, 2.0 * f), level_at(tail(&s1), SR, 0.5 * f)));
    }
    for (f, u, s) in &lv {
        println!("{f:7.1} Hz  up {u:+.2} dB  sub {s:+.2} dB");
    }
    let range = |sel: fn(&(f32, f32, f32)) -> f32| {
        let v: Vec<f32> = lv.iter().map(sel).collect();
        v.iter().cloned().fold(f32::MIN, f32::max) - v.iter().cloned().fold(f32::MAX, f32::min)
    };
    assert!(range(|x| x.1) < 4.0, "up ripple {}", range(|x| x.1));
    assert!(range(|x| x.2) < 6.0, "sub ripple {}", range(|x| x.2));
}

#[test]
fn chords_stay_clean() {
    let input = sines(&[196.0, 293.66], 2.0);
    let up = render(&params(&[("dry", 0.0), ("sub1", 0.0), ("up", 1.0)]), &input);
    let t = tail(&up);
    let (a, b) = (level_at(t, SR, 392.0), level_at(t, SR, 587.3));
    let imd = level_at(t, SR, 489.8).max(level_at(t, SR, 97.7));
    println!("chord up: {a:.1} {b:.1} imd {imd:.1}");
    assert!(a.min(b) - imd > 8.0);
    let s1 = render(&params(&[("dry", 0.0), ("sub1", 1.0)]), &input);
    let t = tail(&s1);
    let (a, b) = (level_at(t, SR, 98.0), level_at(t, SR, 146.8));
    let imd = level_at(t, SR, 122.4).max(level_at(t, SR, 48.9));
    println!("chord sub: {a:.1} {b:.1} imd {imd:.1}");
    assert!(a.min(b) - imd > 12.0);
}

fn window_rms(v: &[f32], w: usize) -> Vec<f32> {
    v.chunks(w).map(rms).collect()
}

#[test]
fn no_warble_on_sustained_notes() {
    for f in [82.4f32, 196.0, 440.0] {
        let input = sines(&[f], 2.0);
        for id in ["up", "sub1", "sub2"] {
            let out = render(&params(&[("dry", 0.0), ("sub1", 0.0), (id, 1.0)]), &input);
            let w = window_rms(tail(&out), (SR * 0.05) as usize);
            let (lo, hi) = w.iter().fold((f32::MAX, 0.0f32), |(a, b), &x| (a.min(x), b.max(x)));
            let ripple = gain_db(hi) - gain_db(lo);
            assert!(ripple < 0.5, "{id} at {f} Hz: {ripple:.2} dB envelope ripple");
        }
    }
}

#[test]
fn latency_under_15ms() {
    for f in [82.4f32, 110.0, 196.0, 440.0] {
        let input: Vec<f32> = (0..SR as usize).map(|i| if i < 4800 { 0.0 } else { 0.5 * (TAU * f * i as f32 / SR).sin() }).collect();
        for id in ["up", "sub1"] {
            let out = render(&params(&[("dry", 0.0), ("sub1", 0.0), (id, 1.0)]), &input);
            let win = (SR / f * 2.0) as usize;
            let steady = rms(&out[out.len() - 8000..]);
            let onset = (4800..out.len() - win).find(|&i| rms(&out[i - win / 2..i + win / 2]) > 0.5 * steady).unwrap();
            let ms = (onset - 4800) as f32 / SR * 1000.0;
            println!("{id} {f} Hz: 50% at {ms:.1} ms");
            assert!(ms < 15.0, "{id} at {f}: {ms} ms");
        }
    }
}

#[test]
fn realtime() {
    let heavy = params(&[("sub2", 0.6), ("sub1", 0.6), ("up", 0.6), ("spread", 0.7), ("grit", 0.4), ("analog", 0.3)]);
    // Best of several runs: other processes on the machine only ever make a run slower.
    let best = |p: &[f32]| (0..5).map(|_| realtime_factor(&INFO, p, SR, 4.0)).fold(0.0, f64::max);
    let d = best(&INFO.defaults());
    let h = best(&heavy);
    println!("realtime factor default {d:.0}x, heavy {h:.0}x");
    assert!(d > 200.0, "realtime factor {d}");
    assert!(h > 150.0, "realtime factor with every voice, spread, grit and analog on: {h}");
}

/// The sub voices only carry content below ~2 kHz, so energy above 6 kHz in any 10 ms window would
/// mean a branch flip or other discontinuity.
#[test]
fn sub_voices_are_click_free() {
    let input = guitar_phrase(SR);
    for over in [vec![("dry", 0.0), ("sub1", 1.0)], vec![("dry", 0.0), ("sub1", 0.0), ("sub2", 1.0)], vec![("dry", 0.0), ("sub1", 1.0), ("spread", 1.0)]] {
        let out = render(&params(&over), &input);
        let mut hp = [Biquad::new(BiquadType::HighPass, SR, 6000.0, 0.7); 2];
        let h: Vec<f32> = out
            .iter()
            .map(|&x| {
                let y = hp[0].process(x);
                hp[1].process(y)
            })
            .collect();
        let worst = h.chunks(480).zip(out.chunks(480)).map(|(a, b)| gain_db(rms(a)) - gain_db(rms(b))).fold(-200.0f32, f32::max);
        println!("{over:?}: worst 10 ms window HF/total {worst:.1} dB");
        assert!(worst < -35.0);
    }
}
