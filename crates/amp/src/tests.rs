use super::*;
use prozess_core::testing::*;

const SR: f32 = 48000.0;

fn params(model: usize, gain: f32, cab: usize) -> Vec<f32> {
    let mut v = INFO.defaults();
    v[MODEL] = model as f32;
    v[GAIN] = gain;
    v[CAB] = cab as f32;
    v
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

fn sine(f: f32, a: f32, secs: f32) -> Vec<f32> {
    (0..(SR * secs) as usize).map(|i| a * (2.0 * std::f32::consts::PI * f * i as f32 / SR).sin()).collect()
}

fn thd(buf: &[f32], f: f32) -> f32 {
    let tail = &buf[buf.len() / 2..];
    let f0 = db_to_gain(level_at(tail, SR, f));
    let h: f32 = (2..10).map(|k| db_to_gain(level_at(tail, SR, f * k as f32)).powi(2)).sum();
    h.sqrt() / f0.max(1e-9)
}

fn render(p: &[f32], input: &[f32]) -> Vec<f32> {
    let mut fx = (INFO.create)(SR);
    run(fx.as_mut(), p, input).0
}

fn all_settings() -> Vec<(String, Vec<f32>)> {
    let mut all: Vec<(String, Vec<f32>)> = vec![("default".into(), INFO.defaults())];
    all.extend(INFO.presets.iter().map(|p| (p.name.to_string(), INFO.preset_values(p.name).unwrap())));
    all
}

#[test]
fn presets_sane_and_near_unity() {
    let rin = rms(&guitar_phrase(SR));
    for (name, r, pk) in check_presets(&INFO, SR) {
        let rel = db(r / rin);
        println!("{name:>16}: rms {rel:+5.1} dB  peak {pk:.2}");
        assert!(rel.abs() <= 3.0, "{name}: loudness {rel:.1} dB off unity");
        assert!(pk < 4.0);
    }
}

#[test]
fn other_sample_rates() {
    for sr in [44100.0, 96000.0] {
        let rin = rms(&guitar_phrase(sr));
        for (name, r, _) in check_presets(&INFO, sr) {
            let rel = db(r / rin);
            assert!(rel.abs() <= 3.5, "{sr} {name}: {rel:.1} dB");
        }
    }
}

#[test]
fn random_parameter_stress() {
    let mut fx = (INFO.create)(SR);
    let mut seed = 0x2545F4914F6CDD1Du64;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 40) as f32 / (1u64 << 24) as f32
    };
    let input = guitar_phrase(SR);
    let mut p = INFO.defaults();
    let (mut l, mut r) = (vec![0.0; MAX_BLOCK], vec![0.0; MAX_BLOCK]);
    for b in 0..(20.0 * SR) as usize / MAX_BLOCK {
        for (i, spec) in INFO.params.iter().enumerate() {
            let u = rnd();
            let n = if u < 0.3 { 0.0 } else if u > 0.7 { 1.0 } else { rnd() };
            p[i] = spec.from_norm(n);
        }
        let off = (b * MAX_BLOCK) % (input.len() - MAX_BLOCK);
        for j in 0..MAX_BLOCK {
            l[j] = input[off + j] * 4.0;
            r[j] = l[j];
        }
        fx.process(&p, &mut l, &mut r);
        assert_sane("stress/L", &l);
        assert_sane("stress/R", &r);
    }
}

#[test]
fn silence_in_silence_out() {
    for (name, p) in all_settings() {
        let mut input = guitar_phrase(SR);
        input.extend(std::iter::repeat(0.0).take((SR * 2.0) as usize));
        let out = render(&p, &input);
        let tail = &out[out.len() - (SR * 0.5) as usize..];
        assert!(peak(tail) < 1e-4, "{name}: tail peak {}", peak(tail));
    }
}

#[test]
fn gain_adds_harmonics() {
    let x = sine(196.0, 0.1, 0.5);
    for m in 0..MODELS.len() {
        let lo = thd(&render(&params(m, 0.1, 0), &x), 196.0);
        let hi = thd(&render(&params(m, 0.95, 0), &x), 196.0);
        println!("{}: thd {:.1}% -> {:.1}%", MODELS[m], 100.0 * lo, 100.0 * hi);
        let floor = if m == 0 { 0.02 } else { 0.1 };
        assert!(hi > 2.0 * lo && hi > floor, "{}: {lo} -> {hi}", MODELS[m]);
    }
    let blue_clean = thd(&render(&params(0, 0.3, 0), &sine(196.0, 0.25, 0.5)), 196.0);
    assert!(blue_clean < 0.02, "Blue should stay clean at low gain: {blue_clean}");
}

#[test]
fn tone_stack_controls() {
    let probe = |m: usize, knob: usize, v: f32, f: f32| {
        let mut p = params(m, 0.2, 0);
        p[knob] = v;
        let y = render(&p, &sine(f, 0.01, 0.4));
        level_at(&y[y.len() / 2..], SR, f)
    };
    for m in 0..MODELS.len() {
        let bass = probe(m, BASS, 1.0, 80.0) - probe(m, BASS, 0.0, 80.0);
        let treble = probe(m, TREBLE, 1.0, 4000.0) - probe(m, TREBLE, 0.0, 4000.0);
        let mid = probe(m, MID, 1.0, 600.0) - probe(m, MID, 0.0, 600.0);
        println!("{}: bass {bass:+.1} dB, mid {mid:+.1} dB, treble {treble:+.1} dB", MODELS[m]);
        assert!(bass > 4.0 && treble > 4.0 && mid > 3.0, "{}", MODELS[m]);
    }
}

#[test]
fn cab_rolls_off_fizz() {
    let tilt = |cab: usize, mic: f32| {
        let mut p = params(1, 0.2, cab);
        p[MIC] = mic;
        let hi = render(&p, &sine(8000.0, 0.01, 0.3));
        let mid = render(&p, &sine(1000.0, 0.01, 0.3));
        level_at(&hi[hi.len() / 2..], SR, 8000.0) - level_at(&mid[mid.len() / 2..], SR, 1000.0)
    };
    let off = tilt(0, 0.0);
    for cab in 1..CABS.len() {
        let (center, edge) = (tilt(cab, 0.0), tilt(cab, 1.0));
        println!("{}: 8k vs 1k {center:+.1} dB (center) {edge:+.1} dB (edge), off {off:+.1}", CABS[cab]);
        assert!(off - center > 9.0 && center - edge > 3.0, "{}", CABS[cab]);
    }
}

#[test]
fn bias_shift_compresses_dynamics() {
    let swing = |p: &[f32]| {
        let soft = render(p, &pluck(SR, 110.0, 1.0, 0.25, 7));
        let hard = render(p, &pluck(SR, 110.0, 1.0, 1.0, 7));
        db(rms(&hard) / rms(&soft))
    };
    let clean = swing(&INFO.preset_values("Glass Clean").unwrap());
    let crunch = swing(&INFO.preset_values("Plexi Crunch").unwrap());
    let lead = swing(&INFO.preset_values("Modern Lead").unwrap());
    println!("12 dB picking range -> clean {clean:.1} dB, crunch {crunch:.1} dB, lead {lead:.1} dB");
    assert!(clean > 9.0 && crunch < clean - 3.0 && lead < crunch);
}

#[test]
fn switching_is_click_free() {
    let input = sine(220.0, 0.2, 1.5);
    let mut fx = (INFO.create)(SR);
    let mut p = params(0, 0.4, 3);
    let (mut l, mut r) = (input.clone(), input.clone());
    let mut worst_switch: f32 = 0.0;
    let mut worst_steady: f32 = 0.0;
    let mut prev = 0.0f32;
    for (b, (cl, cr)) in l.chunks_mut(128).zip(r.chunks_mut(128)).enumerate() {
        if b == 200 {
            p[MODEL] = 1.0;
        }
        if b == 400 {
            p[CAB] = 1.0;
        }
        fx.process(&p, cl, cr);
        for &y in cl.iter() {
            let d = (y - prev).abs();
            prev = y;
            if (200..215).contains(&b) || (400..415).contains(&b) {
                worst_switch = worst_switch.max(d);
            } else if b > 20 {
                worst_steady = worst_steady.max(d);
            }
        }
    }
    println!("max step: steady {worst_steady:.4}, during switch {worst_switch:.4}");
    assert!(worst_switch < 2.5 * worst_steady);
}

#[test]
fn realtime_factor_per_model() {
    for preset in ["Glass Clean", "Plexi Crunch", "Modern Lead", "Prism Shatter"] {
        let p = INFO.preset_values(preset).unwrap();
        let rtf = (0..5).map(|_| realtime_factor(&INFO, &p, SR, 2.0)).fold(0.0, f64::max);
        println!("{preset}: realtime factor {rtf:.0}");
        assert!(rtf > 25.0, "{preset}: {rtf}");
    }
}

#[test]
fn render_presets() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/renders");
    std::fs::create_dir_all(dir).unwrap();
    let input = guitar_phrase(SR);
    for (name, p) in all_settings() {
        let mut fx = (INFO.create)(SR);
        let (l, r) = run(fx.as_mut(), &p, &input);
        write_wav(&format!("{dir}/{}.wav", name.replace(' ', "_")), &l, &r, SR as u32).unwrap();
    }
}

/// Prints loudness vs gain per model; used to fill the makeup tables in engine.rs.
#[test]
#[ignore]
fn calibrate() {
    let input = guitar_phrase(SR);
    let rin = rms(&input);
    for m in 0..MODELS.len() {
        let line: String = (0..=10).map(|g| format!(" {:6.1}", db(rms(&render(&params(m, g as f32 / 10.0, 3), &input)) / rin))).collect();
        println!("{:>7}{line}", MODELS[m]);
    }
}


