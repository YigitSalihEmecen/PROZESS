use prozess_core::testing::*;
use prozess_core::MAX_BLOCK;
use prozess_fuzz::INFO;
use std::f32::consts::PI;

const SR: f32 = 48000.0;

fn params(pairs: &[(&str, f32)]) -> Vec<f32> {
    let mut v = INFO.defaults();
    for (id, val) in pairs {
        let i = INFO.param_index(id).unwrap();
        v[i] = INFO.params[i].clamp(*val);
    }
    v
}

fn sine(freq: f32, amp: f32, secs: f32) -> Vec<f32> {
    (0..(SR * secs) as usize).map(|i| amp * (2.0 * PI * freq * i as f32 / SR).sin()).collect()
}

fn render(p: &[f32], input: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let mut fx = (INFO.create)(SR);
    run(fx.as_mut(), p, input)
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

#[test]
fn presets_sane_loudness_and_renders() {
    let input = guitar_phrase(SR);
    let in_rms = rms(&input);
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/renders");
    std::fs::create_dir_all(dir).unwrap();
    let mut bad = Vec::new();
    for (name, r, pk) in check_presets(&INFO, SR) {
        let rel = db(r / in_rms);
        println!("{name:>14}: rms {rel:+.1} dB vs input, peak {pk:.2}");
        if rel.abs() > 3.5 {
            bad.push(format!("{name} {rel:+.1} dB"));
        }
    }
    assert!(bad.is_empty(), "loudness off: {bad:?}");
    let mut all = vec![("default".to_string(), INFO.defaults())];
    all.extend(INFO.presets.iter().map(|p| (p.name.to_string(), INFO.preset_values(p.name).unwrap())));
    for (name, p) in all {
        let (l, r) = render(&p, &input);
        let file = format!("{dir}/{}.wav", name.to_lowercase().replace(' ', "_"));
        write_wav(&file, &l, &r, SR as u32).unwrap();
    }
}

#[test]
fn random_parameter_abuse_stays_bounded() {
    let mut fx = (INFO.create)(SR);
    let mut seed = 0x2545F491u32;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
    let phrase = guitar_phrase(SR);
    let mut l = vec![0.0; MAX_BLOCK];
    let mut r = vec![0.0; MAX_BLOCK];
    for b in 0..3000 {
        let p: Vec<f32> = INFO
            .params
            .iter()
            .map(|s| {
                let x = rnd();
                let n = if x < 0.25 { 0.0 } else if x > 0.75 { 1.0 } else { rnd() };
                s.from_norm(n)
            })
            .collect();
        let gain = if b % 7 == 0 { 8.0 } else { 1.0 };
        for i in 0..MAX_BLOCK {
            let s = phrase[(b * MAX_BLOCK + i) % phrase.len()] * gain;
            l[i] = if b % 11 == 0 { (rnd() * 2.0 - 1.0) * 3.0 } else { s };
            r[i] = l[i];
        }
        let n = 1 + (rnd() * (MAX_BLOCK - 1) as f32) as usize;
        fx.process(&p, &mut l[..n], &mut r[..n]);
        assert_sane("abuse L", &l[..n]);
        assert_sane("abuse R", &r[..n]);
    }
    let mut l = vec![f32::NAN; 64];
    let mut r = vec![f32::INFINITY; 64];
    fx.process(&INFO.defaults(), &mut l, &mut r);
    assert_sane("nan in L", &l);
    assert_sane("nan in R", &r);
}

#[test]
fn silence_after_tail() {
    let mut all = vec![INFO.defaults()];
    all.extend(INFO.presets.iter().map(|p| INFO.preset_values(p.name).unwrap()));
    for p in all {
        let mut input = guitar_phrase(SR)[..(SR * 2.0) as usize].to_vec();
        input.extend(vec![0.0; (SR * 3.0) as usize]);
        let (l, r) = render(&p, &input);
        let tail = (SR * 4.5) as usize;
        assert!(peak(&l[tail..]) < 1e-4 && peak(&r[tail..]) < 1e-4, "tail L {} R {}", peak(&l[tail..]), peak(&r[tail..]));
    }
}

#[test]
fn fuzz_adds_harmonics() {
    let p = params(&[("funk", 0.0), ("tone", 1.0)]);
    let (l, _) = render(&p, &sine(220.0, 0.4, 1.0));
    let w = &l[(SR * 0.5) as usize..];
    let h1 = level_at(w, SR, 220.0);
    let h3 = level_at(w, SR, 660.0);
    println!("fuzz h1 {h1:.1} h3 {h3:.1}");
    assert!(h3 - h1 > -15.0);
}

#[test]
fn octave_voice_emphasizes_second_harmonic() {
    let input = sine(330.0, 0.4, 1.0);
    let rel2 = |voice: f32| {
        let p = params(&[("funk", 0.0), ("tone", 1.0), ("voice", voice), ("transistor", 1.0)]);
        let (l, _) = render(&p, &input);
        let w = &l[(SR * 0.5) as usize..];
        level_at(w, SR, 660.0) - level_at(w, SR, 330.0)
    };
    let (fuzz, oct) = (rel2(0.0), rel2(1.0));
    println!("2nd harmonic rel: fuzz {fuzz:.1} octave {oct:.1}");
    assert!(oct - fuzz > 6.0);
}

#[test]
fn synth_voices_track_sub_octave() {
    let input: Vec<f32> = pluck(SR, 196.0, 1.5, 1.0, 7);
    let sub = |voice: f32| {
        let p = params(&[("funk", 0.0), ("voice", voice)]);
        let (l, _) = render(&p, &input);
        let w = &l[(SR * 0.3) as usize..(SR * 1.0) as usize];
        level_at(w, SR, 98.0) - level_at(w, SR, 196.0)
    };
    let (fuzz, synth, ring) = (sub(0.0), sub(2.0), sub(3.0));
    println!("sub rel: fuzz {fuzz:.1} synth {synth:.1} ring {ring:.1}");
    assert!(synth - fuzz > 15.0);
    assert!(ring - fuzz > 10.0);
}

#[test]
fn starved_bias_gates_quiet_notes() {
    let ratio = |bias: f32| {
        let p = params(&[("funk", 0.0), ("bias", bias), ("fuzz", 0.8)]);
        let quiet = rms(&render(&p, &sine(196.0, 0.015, 0.6)).0[(SR * 0.3) as usize..]);
        let loud = rms(&render(&p, &sine(196.0, 0.4, 0.6)).0[(SR * 0.3) as usize..]);
        quiet / loud
    };
    let (healthy, starved) = (ratio(0.0), ratio(1.0));
    println!("quiet/loud: healthy {:.1} dB starved {:.1} dB", db(healthy), db(starved));
    assert!(db(starved) < db(healthy) - 12.0);
}

fn brightness(buf: &[f32], from: f32, to: f32) -> f32 {
    let w = &buf[(SR * from) as usize..(SR * to) as usize];
    level_at(w, SR, 2200.0) - level_at(w, SR, 110.0)
}

#[test]
fn funk_filter_sweeps_with_direction() {
    let input = pluck(SR, 110.0, 1.2, 1.0, 3);
    let diff = |b: &[f32]| brightness(b, 0.01, 0.06) - brightness(b, 0.7, 0.75);
    let dry = diff(&render(&params(&[("funk", 0.0)]), &input).0);
    let early_late = |sweep: f32| {
        let p = params(&[("funk", 0.9), ("quack", 0.5), ("decay", 150.0), ("sweep", sweep)]);
        let (l, r) = render(&p, &input);
        (diff(&l) - dry, diff(&r) - dry)
    };
    let (up, _) = early_late(0.0);
    let (down, _) = early_late(1.0);
    let (split_l, split_r) = early_late(2.0);
    println!("early-late brightness: up {up:.1} down {down:.1} split L {split_l:.1} R {split_r:.1}");
    assert!(up > 10.0, "up sweep should start bright");
    assert!(down < -10.0, "down sweep should start dark");
    assert!(split_l - split_r > 20.0, "split channels sweep opposite");
}

#[test]
fn realtime_factor_ok() {
    for name in ["default", "Synth Fuzz", "Ring Split"] {
        let p = if name == "default" { INFO.defaults() } else { INFO.preset_values(name).unwrap() };
        let f = realtime_factor(&INFO, &p, SR, 20.0);
        println!("realtime factor {name}: {f:.0}x");
        assert!(f > 200.0, "{name}: {f}");
    }
}

#[test]
fn oversampled_core_keeps_aliases_low() {
    let f = 1234.0;
    let p = params(&[("funk", 0.0), ("tone", 1.0), ("fuzz", 1.0), ("transistor", 1.0)]);
    let (l, _) = render(&p, &sine(f, 0.5, 1.0));
    let w = &l[(SR * 0.5) as usize..];
    let h1 = level_at(w, SR, f);
    let worst = [10980.0f32, 17150.0, 5550.0, 3700.0]
        .iter()
        .map(|&a| level_at(w, SR, a) - h1)
        .fold(f32::MIN, f32::max);
    println!("worst alias {worst:.1} dB below fundamental");
    assert!(worst < -60.0);
}
