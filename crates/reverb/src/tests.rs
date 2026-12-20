use super::*;
use prozess_core::dsp::{db_to_gain, gain_to_db};
use prozess_core::testing::*;

const SR: f32 = 48000.0;

fn params(pairs: &[(&str, f32)]) -> Vec<f32> {
    let mut p = INFO.defaults();
    for (id, v) in pairs {
        let i = INFO.param_index(id).unwrap();
        p[i] = INFO.params[i].clamp(*v);
    }
    p
}

/// Energy in a ±6% band around `f` (granular shifting smears pure tones into nearby sidebands).
fn band_db(buf: &[f32], f: f32) -> f32 {
    let mut p = 0.0f32;
    let mut x = f * 0.94;
    while x < f * 1.06 {
        p += db_to_gain(level_at(buf, SR, x)).powi(2);
        x += 1.0;
    }
    10.0 * p.max(1e-30).log10()
}

fn tail_rms(l: &[f32], from_s: f32, to_s: f32) -> f32 {
    rms(&l[(from_s * SR) as usize..(to_s * SR) as usize])
}

#[test]
fn presets_sane_loudness_and_renders() {
    let input = guitar_phrase(SR);
    let in_rms = rms(&input);
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/renders");
    std::fs::create_dir_all(dir).unwrap();
    let mut all: Vec<(String, Vec<f32>)> = vec![("default".into(), INFO.defaults())];
    all.extend(INFO.presets.iter().map(|p| (p.name.to_string(), INFO.preset_values(p.name).unwrap())));
    for (name, p) in &all {
        let mut fx = create(SR);
        let mut sig = input.clone();
        sig.extend(std::iter::repeat(0.0).take((SR * 4.0) as usize));
        let (l, r) = run(fx.as_mut(), p, &sig);
        assert_sane(name, &l);
        assert_sane(name, &r);
        let db = gain_to_db(rms(&l[..input.len()]) / in_rms);
        println!("{name:>16}: {db:+.2} dB  peak {:.3}", peak(&l));
        assert!(db.abs() < 3.0, "{name} loudness {db:+.2} dB");
        let file = format!("{dir}/{}.wav", name.to_lowercase().replace(' ', "_"));
        write_wav(&file, &l, &r, SR as u32).unwrap();
    }
    check_presets(&INFO, SR);
}

#[test]
fn random_parameter_abuse_stays_bounded() {
    let mut rng = Rng(0xABCDEF);
    let mut fx = create(SR);
    let input = guitar_phrase(SR);
    let mut l = vec![0.0; MAX_BLOCK];
    let mut r = vec![0.0; MAX_BLOCK];
    let mut pk = 0.0f32;
    for b in 0..3000 {
        let p: Vec<f32> = INFO
            .params
            .iter()
            .map(|s| {
                let u = rng.uni();
                let v = if u < 0.3 { s.min } else if u < 0.6 { s.max } else { s.from_norm(rng.uni()) };
                s.clamp(v)
            })
            .collect();
        let n = 1 + (rng.uni() * (MAX_BLOCK - 1) as f32) as usize;
        let off = (b * 97) % (input.len() - MAX_BLOCK);
        for i in 0..n {
            l[i] = input[off + i] * 2.0;
            r[i] = input[off + i] * 2.0;
        }
        fx.process(&p, &mut l[..n], &mut r[..n]);
        assert_sane("abuse/L", &l[..n]);
        assert_sane("abuse/R", &r[..n]);
        pk = pk.max(peak(&l[..n]));
    }
    println!("abuse peak {pk:.3}");
    let mut fx = create(SR);
    let p = vec![f32::NAN; INFO.params.len()];
    let (l, _) = run(fx.as_mut(), &p, &input[..4800]);
    assert_sane("nan params", &l);
}

#[test]
fn silence_decays_to_silence() {
    let mut sig = guitar_phrase(SR);
    sig.extend(std::iter::repeat(0.0).take((SR * 40.0) as usize));
    for name in ["default", "Hall", "Shimmer Fifths", "Ambient Wash"] {
        let p = if name == "default" { INFO.defaults() } else { INFO.preset_values(name).unwrap() };
        let mut fx = create(SR);
        let (l, r) = run(fx.as_mut(), &p, &sig);
        let end = rms(&l[l.len() - SR as usize..]).max(rms(&r[r.len() - SR as usize..]));
        println!("{name}: final rms {:.1} dB", gain_to_db(end));
        assert!(end < 1e-5, "{name} tail not decaying: {end}");
    }
    let mut fx = create(SR);
    let p = INFO.preset_values("Glacier").unwrap();
    let mut long = guitar_phrase(SR);
    long.extend(std::iter::repeat(0.0).take((SR * 150.0) as usize));
    let (l, _) = run(fx.as_mut(), &p, &long);
    let end = rms(&l[l.len() - SR as usize..]);
    println!("Glacier after 150 s: {:.1} dB", gain_to_db(end));
    assert!(end < 1e-4);
}

#[test]
fn decay_time_is_accurate() {
    for rt in [1.0f32, 3.0, 8.0] {
        let p = params(&[("decay", rt), ("mix", 1.0), ("mod", 0.0), ("tone", 1.0)]);
        let mut fx = create(SR);
        let mut sig = vec![0.0; (SR * (rt * 1.2 + 1.0)) as usize];
        let mut rng = Rng(7);
        for s in sig.iter_mut().take((SR * 0.05) as usize) {
            *s = (rng.uni() - 0.5) * 0.5;
        }
        let (l, _) = run(fx.as_mut(), &p, &sig);
        let t0 = 0.3 + rt * 0.1;
        let t1 = t0 + rt * 0.5;
        let drop = gain_to_db(tail_rms(&l, t0, t0 + 0.1)) - gain_to_db(tail_rms(&l, t1, t1 + 0.1));
        let measured = 60.0 * (t1 - t0) / drop;
        println!("rt {rt}: measured {measured:.2} s");
        assert!((measured / rt - 1.0).abs() < 0.3, "rt {rt} measured {measured}");
    }
}

fn sine_burst(freq: f32, secs: f32, total: f32) -> Vec<f32> {
    (0..(SR * total) as usize)
        .map(|i| {
            let t = i as f32 / SR;
            if t < secs {
                0.4 * (2.0 * PI * freq * t).sin() * (t * 50.0).min(1.0)
            } else {
                0.0
            }
        })
        .collect()
}

#[test]
fn shimmer_adds_octave_in_tail() {
    let sig = sine_burst(220.0, 1.0, 4.0);
    let rel = |shimmer: f32, interval: f32, f: f32| {
        let p = params(&[("mix", 1.0), ("decay", 6.0), ("shimmer", shimmer), ("interval", interval), ("mod", 0.1)]);
        let mut fx = create(SR);
        let (l, _) = run(fx.as_mut(), &p, &sig);
        let t = &l[(SR * 2.0) as usize..(SR * 4.0) as usize];
        band_db(t, f) - band_db(t, 220.0)
    };
    for (name, interval, f, need) in [("octave", 0.0, 440.0, 20.0), ("2 octaves", 0.0, 880.0, 20.0), ("fifth", 1.0, 330.0, 20.0), ("sub", 3.0, 110.0, 20.0), ("oct+5th", 2.0, 660.0, 20.0)] {
        let off = rel(0.0, interval, f);
        let on = rel(0.7, interval, f);
        println!("shimmer {name}: {off:.1} -> {on:.1} dB re 220 Hz");
        assert!(on > off + need && on > -12.0, "{name}");
    }
}

/// Metallic ringing shows up as isolated spectral peaks in the late tail; a smooth dense tail has
/// Rayleigh-like bin statistics (max a little over 10 dB above the median across hundreds of bins).
#[test]
fn tail_is_smooth_not_metallic() {
    for name in ["default", "Room", "Hall", "Spring Plate", "tiny"] {
        let mut p = match name {
            "default" => INFO.defaults(),
            "tiny" => params(&[("size", 0.0), ("decay", 1.5)]),
            _ => INFO.preset_values(name).unwrap(),
        };
        p[MIX] = 1.0;
        let mut fx = create(SR);
        let mut sig = vec![0.0; (SR * 2.0) as usize];
        sig[100] = 1.0;
        let (l, _) = run(fx.as_mut(), &p, &sig);
        let t = &l[(SR * 0.25) as usize..(SR * 0.75) as usize];
        let mut db: Vec<f32> = (0..600).map(|k| level_at(t, SR, 300.0 * (4000.0f32 / 300.0).powf(k as f32 / 600.0))).collect();
        db.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let (med, max) = (db[300], db[599]);
        println!("{name}: tail peak-to-median {:.1} dB", max - med);
        assert!(max - med < 18.0, "{name} has resonant peaks");
    }
}

#[test]
fn tone_darkens_tail() {
    let mut rng = Rng(3);
    let sig: Vec<f32> = (0..(SR * 3.0) as usize).map(|i| if i < 2400 { (rng.uni() - 0.5) * 0.5 } else { 0.0 }).collect();
    let hf = |tone: f32| {
        let p = params(&[("mix", 1.0), ("decay", 3.0), ("tone", tone)]);
        let mut fx = create(SR);
        let (l, _) = run(fx.as_mut(), &p, &sig);
        let t = &l[(SR * 1.0) as usize..(SR * 2.0) as usize];
        level_at(t, SR, 6000.0) - level_at(t, SR, 400.0)
    };
    let dark = hf(0.0);
    let bright = hf(1.0);
    println!("6k-400 relative: dark {dark:.1} dB, bright {bright:.1} dB");
    assert!(bright > dark + 15.0);
}

#[test]
fn freeze_holds_and_releases() {
    let p_on = params(&[("mix", 1.0), ("freeze", 1.0)]);
    let p_off = params(&[("mix", 1.0)]);
    let mut fx = create(SR);
    let input = guitar_phrase(SR);
    let (l0, _) = run(fx.as_mut(), &p_off, &input[..(SR * 3.0) as usize]);
    let before = rms(&l0[(SR * 2.5) as usize..]);
    let quiet = vec![0.0; (SR * 20.0) as usize];
    let (l1, _) = run(fx.as_mut(), &p_on, &quiet);
    let held = rms(&l1[l1.len() - SR as usize..]);
    println!("freeze: before {:.1} dB, after 20 s {:.1} dB", gain_to_db(before), gain_to_db(held));
    assert!(held > before * 0.25, "freeze lost energy");
    let (l2, _) = run(fx.as_mut(), &p_on, &input);
    assert!(rms(&l2) < held * 3.0, "frozen tank must ignore new input");
    let (l3, _) = run(fx.as_mut(), &p_off, &vec![0.0; (SR * 15.0) as usize]);
    assert!(rms(&l3[l3.len() - SR as usize..]) < held * 0.01);
}

#[test]
fn bloom_ducks_while_playing_and_swells_after() {
    let sig = sine_burst(196.0, 2.0, 5.0);
    let run_b = |bloom: f32| {
        let p = params(&[("mix", 1.0), ("decay", 10.0), ("bloom", bloom)]);
        let mut fx = create(SR);
        let (l, _) = run(fx.as_mut(), &p, &sig);
        (tail_rms(&l, 1.0, 1.9), tail_rms(&l, 2.1, 2.3), tail_rms(&l, 3.0, 3.4))
    };
    let (play0, _, _) = run_b(0.0);
    let (play1, early1, late1) = run_b(1.0);
    println!("bloom: playing {:.1} vs {:.1} dB; after stop {:.1} -> {:.1} dB", gain_to_db(play0), gain_to_db(play1), gain_to_db(early1), gain_to_db(late1));
    assert!(play1 < play0 * 0.5);
    assert!(late1 > early1, "tail should swell after playing stops");
}

#[test]
fn dry_passes_at_zero_mix() {
    let input = guitar_phrase(SR);
    let p = params(&[("mix", 0.0)]);
    let mut fx = create(SR);
    let (l, _) = run(fx.as_mut(), &p, &input);
    let err = l.iter().zip(&input).skip(4800).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(err < 1e-3, "dry error {err}");
}

#[test]
fn realtime() {
    for (name, p) in [("default", INFO.defaults()), ("Shimmer Fifths", INFO.preset_values("Shimmer Fifths").unwrap()), ("Ambient Wash", INFO.preset_values("Ambient Wash").unwrap())] {
        let f = (0..6).map(|_| realtime_factor(&INFO, &p, SR, 5.0)).fold(0.0, f64::max);
        println!("realtime factor {name}: {f:.0}x");
        assert!(f > 200.0, "{name}: {f}");
    }
}

#[test]
fn shifter_moves_pitch_cleanly() {
    let w = SHIFT_WIN_S * SR;
    for (ratio, f) in [(2.0f32, 220.0f32), (1.4983071, 220.0), (0.5, 440.0)] {
        let mut buf = ShiftBuf::new();
        let mut phase = 0.0;
        let mut out = Vec::new();
        for i in 0..(SR as usize * 2) {
            buf.push((2.0 * PI * f * i as f32 / SR).sin());
            out.push(shift(&buf, &mut phase, (1.0 - ratio) / w, w, 0.0));
        }
        let t = &out[SR as usize..];
        let target = band_db(t, f * ratio);
        let orig = band_db(t, f);
        println!("shift x{ratio}: target band {target:.1} dB, original {orig:.1} dB, rms {:.2}", rms(t));
        assert!(target > -6.0 && orig < target - 30.0);
    }
}

#[test]
fn width_controls_stereo_decorrelation() {
    let input = guitar_phrase(SR);
    let corr = |w: f32| {
        let p = params(&[("mix", 1.0), ("width", w)]);
        let mut fx = create(SR);
        let (l, r) = run(fx.as_mut(), &p, &input);
        let (l, r) = (&l[(SR * 2.0) as usize..], &r[(SR * 2.0) as usize..]);
        let lr: f32 = l.iter().zip(r).map(|(a, b)| a * b).sum();
        lr / (l.iter().map(|a| a * a).sum::<f32>() * r.iter().map(|b| b * b).sum::<f32>()).sqrt()
    };
    let (mono, wide) = (corr(0.0), corr(1.0));
    println!("L/R correlation: width 0 -> {mono:.2}, width 1 -> {wide:.2}");
    assert!(mono > 0.99 && wide.abs() < 0.3);
}

#[test]
fn parameter_jumps_do_not_click() {
    let input = guitar_phrase(SR);
    let cases: [(&str, f32, f32, &[(&str, f32)]); 6] = [
        ("size", 0.1, 1.0, &[]),
        ("predelay", 0.0, 250.0, &[]),
        ("interval", 0.0, 3.0, &[("shimmer", 0.8)]),
        ("freeze", 0.0, 1.0, &[]),
        ("decay", 0.3, 30.0, &[]),
        ("tone", 0.0, 1.0, &[]),
    ];
    for (id, from, to, extra) in cases {
        let mut base: Vec<(&str, f32)> = vec![("mix", 1.0)];
        base.extend_from_slice(extra);
        let mut a = base.clone();
        a.push((id, from));
        let mut b = base.clone();
        b.push((id, to));
        let (pa, pb) = (params(&a), params(&b));
        let mut fx = create(SR);
        let split = (SR * 3.0) as usize;
        let (l0, _) = run(fx.as_mut(), &pa, &input[..split]);
        let (l1, _) = run(fx.as_mut(), &pb, &input[split..split + (SR * 0.2) as usize]);
        let jump = |x: &[f32]| x.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0f32, f32::max);
        let before = jump(&l0[split - (SR * 1.0) as usize..]);
        let mut joined = l0[split - 2..].to_vec();
        joined.extend_from_slice(&l1);
        let after = jump(&joined);
        let mut fx_ref = create(SR);
        let (lr, _) = run(fx_ref.as_mut(), &pb, &input[..split + (SR * 0.2) as usize]);
        let reference = before.max(jump(&lr[split - (SR * 1.0) as usize..]));
        println!("{id} {from}->{to}: curvature steady {reference:.4}, across jump {after:.4}");
        assert!(after < reference * 2.0 + 1e-3, "{id} jump clicks");
    }
}
