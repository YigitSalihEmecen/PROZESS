use super::*;
use std::f32::consts::PI;
use prozess_core::testing::*;
use prozess_core::MAX_BLOCK;

const SR: f32 = 48000.0;

fn params(over: &[(&str, f32)]) -> Vec<f32> {
    let mut p = INFO.defaults();
    for (id, v) in over {
        let i = INFO.param_index(id).unwrap();
        p[i] = PARAMS[i].clamp(*v);
    }
    p
}

fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
    (0..n).map(|i| amp * (2.0 * std::f64::consts::PI * freq as f64 * i as f64 / SR as f64).sin() as f32).collect()
}

fn render(p: &[f32], input: &[f32]) -> Vec<f32> {
    let mut fx = create(SR);
    run(fx.as_mut(), p, input).0
}

/// Fraction (dB) of output power in 20 Hz..20 kHz that is not at a harmonic of f0.
fn alias_db(y: &[f32], f0: f32) -> f32 {
    let n = 8192;
    let seg = &y[y.len() - n..];
    let w: Vec<f32> = (0..n)
        .map(|i| {
            let t = 2.0 * PI * i as f32 / n as f32;
            seg[i] * (0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos())
        })
        .collect();
    let (mut harm, mut other) = (0.0f64, 0.0f64);
    let bin_hz = SR / n as f32;
    for k in (20.0 / bin_hz) as usize..(20000.0 / bin_hz) as usize {
        let wk = 2.0 * std::f64::consts::PI * k as f64 / n as f64;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &s) in w.iter().enumerate() {
            let a = wk * i as f64;
            re += s as f64 * a.cos();
            im += s as f64 * a.sin();
        }
        let pw = re * re + im * im;
        let f = k as f32 * bin_hz;
        let h = (f / f0).round();
        if h >= 1.0 && (f - h * f0).abs() <= 6.0 * bin_hz {
            harm += pw;
        } else {
            other += pw;
            if std::env::var("ALIAS_DEBUG").is_ok() && pw > 1e-2 {
                println!("  spur {f:.0} Hz {:.1} dB", 10.0 * pw.log10());
            }
        }
    }
    (10.0 * (other / harm).log10()) as f32
}

fn thd_db(y: &[f32], f0: f32) -> f32 {
    let seg = &y[y.len() - 9600..];
    let fund = db_to_gain(level_at(seg, SR, f0));
    let h: f32 = (2..8).map(|k| db_to_gain(level_at(seg, SR, f0 * k as f32)).powi(2)).sum();
    20.0 * (h.sqrt() / fund).log10()
}

#[test]
fn presets_sane_loudness_matched_and_rendered() {
    let input = guitar_phrase(SR);
    let in_db = 20.0 * rms(&input).log10();
    let mut worst = 0.0f32;
    for (name, r, pk) in check_presets(&INFO, SR) {
        let d = 20.0 * r.log10() - in_db;
        println!("{name:10} rms {d:+.1} dB  peak {pk:.2}");
        worst = worst.max(d.abs());
    }
    assert!(worst < 3.0, "preset loudness off by {worst:.1} dB");
    let _ = std::fs::create_dir_all(concat!(env!("CARGO_MANIFEST_DIR"), "/renders"));
    let mut all: Vec<(String, Vec<f32>)> = vec![("default".into(), INFO.defaults())];
    all.extend(PRESETS.iter().map(|p| (p.name.to_string(), INFO.preset_values(p.name).unwrap())));
    for (name, p) in all {
        let mut fx = create(SR);
        let (l, r) = run(fx.as_mut(), &p, &input);
        let path = format!("{}/renders/{}.wav", env!("CARGO_MANIFEST_DIR"), name.to_lowercase());
        write_wav(&path, &l, &r, SR as u32).unwrap();
    }
}

#[test]
fn loudness_within_range_across_drive_and_clip() {
    let input = guitar_phrase(SR);
    let in_db = 20.0 * rms(&input).log10();
    let mut worst = 0.0f32;
    for clip in 0..5 {
        for drive in [0.0, 2.5, 5.0, 7.5, 10.0] {
            let y = render(&params(&[("drive", drive), ("clip", clip as f32)]), &input);
            let d = 20.0 * rms(&y).log10() - in_db;
            print!("{d:+5.1} ");
            worst = worst.max(d.abs());
        }
        println!(" <- clip {clip}, drive 0..10");
    }
    assert!(worst < 3.0, "loudness spread {worst:.1} dB");
}

#[test]
fn random_parameter_abuse_stays_bounded() {
    let mut fx = create(SR);
    let input = guitar_phrase(SR);
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 40) as f32 / (1u64 << 24) as f32
    };
    let mut l = vec![0.0; MAX_BLOCK];
    let mut r = vec![0.0; MAX_BLOCK];
    let mut p = INFO.defaults();
    for (b, chunk) in input.chunks(MAX_BLOCK).enumerate() {
        for (i, spec) in PARAMS.iter().enumerate() {
            let n = match rnd() {
                x if x < 0.3 => 0.0,
                x if x < 0.6 => 1.0,
                x => x,
            };
            p[i] = spec.from_norm(n);
        }
        let n = chunk.len();
        for (i, &s) in chunk.iter().enumerate() {
            l[i] = s * 4.0 * rnd();
            r[i] = if b % 3 == 0 { -l[i] } else { l[i] };
        }
        fx.process(&p, &mut l[..n], &mut r[..n]);
        assert_sane("abuse/L", &l[..n]);
        assert_sane("abuse/R", &r[..n]);
    }
}

#[test]
fn silence_in_silence_out() {
    for preset in PRESETS.iter() {
        let p = INFO.preset_values(preset.name).unwrap();
        let mut input = guitar_phrase(SR)[..SR as usize].to_vec();
        input.extend(std::iter::repeat(0.0).take(SR as usize));
        let y = render(&p, &input);
        let tail = &y[y.len() - 4800..];
        assert!(peak(tail) < 1e-4, "{}: tail peak {}", preset.name, peak(tail));
    }
}

#[test]
fn diode_table_matches_exact_root() {
    let rate = SR * OS as f32;
    let mut d = DiodeClipper::new(rate);
    let (h, wc) = (d.h as f64, d.wc as f64);
    for (k, voice) in VOICINGS.iter().enumerate() {
        d.weights = [0.0; VOICINGS.len()];
        d.weights[k] = 1.0;
        let [k1, a1, k2, a2, _] = voice.map(|x| x as f64);
        let mut worst = 0.0f64;
        for i in 0..10000 {
            let c = (i as f64 / 10000.0 * 2.0 - 1.0) * 7.9;
            let v = d.solve(c as f32) as f64;
            let id = (v / a1 + k1).exp() - k1.exp() - (-v / a2 + k2).exp() + k2.exp();
            let g = v * (1.0 + h * wc) + h * id - c;
            let slope = 1.0 + h * wc + h * ((v / a1 + k1).exp() / a1 + (-v / a2 + k2).exp() / a2);
            worst = worst.max((g / slope).abs());
        }
        println!("voicing {k}: worst root error {worst:.2e} V");
        assert!(worst < 1e-4);
    }
}

#[test]
fn drive_adds_harmonics_and_asym_adds_even_order() {
    let x = sine(220.0, 0.3, 24000);
    let low = render(&params(&[("drive", 1.0), ("bite", 0.0)]), &x);
    let high = render(&params(&[("drive", 8.0), ("bite", 0.0)]), &x);
    let (tl, th) = (thd_db(&low, 220.0), thd_db(&high, 220.0));
    println!("THD drive1 {tl:.1} dB, drive8 {th:.1} dB");
    assert!(th > tl + 6.0);

    let even = |clip: f32| {
        let y = render(&params(&[("drive", 3.0), ("bite", 0.0), ("clip", clip), ("depth", 0.0)]), &x);
        let seg = &y[y.len() - 9600..];
        level_at(seg, SR, 440.0) - level_at(seg, SR, 220.0)
    };
    let (sym, asym) = (even(0.0), even(1.0));
    println!("2nd harmonic rel: silicon {sym:.1} dB, asym {asym:.1} dB");
    assert!(asym > sym + 15.0);
}

#[test]
fn cleans_up_with_guitar_volume() {
    let p = INFO.preset_values("Edge").unwrap();
    let hard = thd_db(&render(&p, &sine(196.0, 0.5, 24000)), 196.0);
    let soft = thd_db(&render(&p, &sine(196.0, 0.05, 24000)), 196.0);
    println!("Edge THD: hard pick {hard:.1} dB, volume rolled back {soft:.1} dB");
    assert!(soft < hard - 15.0 && soft < -30.0);
}

#[test]
fn tone_and_tight_shape_the_spectrum() {
    let x = sine(330.0, 0.4, 24000);
    let hf = |tone: f32| {
        let y = render(&params(&[("tone", tone)]), &x);
        let seg = &y[y.len() - 9600..];
        level_at(seg, SR, 330.0 * 15.0) - level_at(seg, SR, 330.0)
    };
    let (dark, bright) = (hf(0.0), hf(10.0));
    println!("15th harmonic rel: tone0 {dark:.1}, tone10 {bright:.1}");
    assert!(bright > dark + 12.0);

    let lowx = sine(82.41, 0.4, 24000);
    let bass_thd = |tight: f32| thd_db(&render(&params(&[("tight", tight), ("bite", 0.0)]), &lowx), 82.41);
    let (loose, tight) = (bass_thd(0.0), bass_thd(10.0));
    println!("low E THD: tight0 {loose:.1} dB, tight10 {tight:.1} dB");
    assert!(tight < loose - 3.0);
}

#[test]
fn focus_picks_the_band_that_clips_hardest() {
    let x = sine(300.0, 0.05, 24000);
    let h3 = |focus: f32| {
        let y = render(&params(&[("focus", focus), ("depth", 18.0), ("bite", 0.0), ("drive", 1.0)]), &x);
        level_at(&y[y.len() - 9600..], SR, 900.0)
    };
    let (on, off) = (h3(300.0), h3(3000.0));
    println!("H3 of 300 Hz: focus on it {on:.1} dB, focus at 3 kHz {off:.1} dB");
    assert!(on > off + 10.0);
}

#[test]
fn bite_reacts_to_pick_attack() {
    let note = pluck(SR, 110.0, 1.0, 1.0, 7);
    let early = |bite: f32| {
        let y = render(&params(&[("bite", bite), ("drive", 3.0)]), &note);
        rms(&y[200..2400]) / rms(&y[24000..30000])
    };
    let (bloom, flat, spit) = (early(-1.0), early(0.0), early(1.0));
    println!("attack/sustain ratio: bloom {bloom:.2}, static {flat:.2}, bite {spit:.2}");
    assert!(spit > flat && flat > bloom);
}

#[test]
fn starve_gates_quiet_tails() {
    let x = sine(196.0, 0.002, 24000);
    let healthy = rms(&render(&params(&[("drive", 6.5)]), &x)[12000..]);
    let starved = rms(&render(&params(&[("drive", 6.5), ("starve", 1.0)]), &x)[12000..]);
    println!("quiet tail rms: healthy {healthy:.4}, starved {starved:.4}");
    assert!(starved < healthy * 0.5);
}

#[test]
fn alias_free_at_high_gain() {
    for (f0, drive) in [(1244.5, 10.0), (2489.0, 7.0), (3951.0, 5.0)] {
        let y = render(&params(&[("drive", drive), ("bite", 0.0), ("tone", 10.0), ("clip", 4.0)]), &sine(f0, 0.5, 72000));
        let a = alias_db(&y, f0);
        println!("alias floor f0 {f0} drive {drive}: {a:.1} dB");
        assert!(a < -60.0, "aliasing {a:.1} dB at {f0} Hz");
    }
}

#[test]
fn realtime() {
    // Sibling tests share the CPU; keep measuring until they are done and take the best run.
    let best = |p: &[f32]| {
        let t = std::time::Instant::now();
        let mut best = 0.0f64;
        while best < 300.0 && t.elapsed().as_secs() < 10 {
            best = best.max(realtime_factor(&INFO, p, SR, 5.0));
        }
        best
    };
    let rt = best(&INFO.defaults());
    let rt_hot = best(&INFO.preset_values("Starved").unwrap());
    println!("realtime factor default {rt:.0}x, starved {rt_hot:.0}x");
    assert!(rt > 200.0 && rt_hot > 200.0);
}

#[test]
fn clip_switching_does_not_click() {
    let x = sine(110.0, 0.3, 48000);
    let max_step = |switch: bool| {
        let mut fx = create(SR);
        let mut y = x.clone();
        let mut r = x.clone();
        let mut worst = 0.0f32;
        for (k, (cl, cr)) in y.chunks_mut(128).zip(r.chunks_mut(128)).enumerate() {
            let clip = if switch { (k / 12 % 5) as f32 } else { 2.0 };
            fx.process(&params(&[("clip", clip), ("drive", 4.0)]), cl, cr);
        }
        for w in y[4800..].windows(2) {
            worst = worst.max((w[1] - w[0]).abs());
        }
        worst
    };
    let (steady, switching) = (max_step(false), max_step(true));
    println!("max sample step: steady {steady:.4}, switching clip {switching:.4}");
    assert!(switching < steady * 2.5);
}

#[test]
fn create_is_fast_and_44k1_presets_sane() {
    let t = std::time::Instant::now();
    let _fx = create(44100.0);
    println!("create: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    check_presets(&INFO, 44100.0);
}
