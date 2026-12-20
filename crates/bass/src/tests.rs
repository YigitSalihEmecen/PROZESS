use super::*;
use crate::tracker::Tracker;
use prozess_core::testing::*;

const SR: f32 = 48000.0;

fn params(vals: &[(&str, f32)]) -> Vec<f32> {
    let mut p = INFO.defaults();
    for (id, v) in vals {
        let i = INFO.param_index(id).unwrap();
        p[i] = INFO.params[i].clamp(*v);
    }
    p
}

fn render(p: &[f32], input: &[f32]) -> Vec<f32> {
    let mut fx = create(SR);
    run(fx.as_mut(), p, input).0
}

fn delayed(sig: Vec<f32>, pre: f32) -> Vec<f32> {
    let mut v = vec![0.0; (pre * SR) as usize];
    v.extend(sig);
    v
}

#[test]
fn presets_sane_and_level_matched() {
    let in_rms = rms(&guitar_phrase(SR));
    for (name, r, pk) in check_presets(&INFO, SR) {
        let db = gain_to_db(r / in_rms);
        println!("{name:16} rms {db:+.1} dB  peak {pk:.2}");
        assert!(db.abs() < 3.0, "{name}: level {db:+.1} dB");
    }
}

/// The Karplus-Strong test pluck is detuned from its nominal frequency; measure its real period.
fn true_period(sig: &[f32], nominal: f32) -> f32 {
    let seg = &sig[9600..9600 + 8192];
    let mut best = (nominal, f32::MAX);
    let mut k = nominal * 0.97;
    while k < nominal * 1.03 {
        let mut e = 0.0;
        for i in 2000..6096 {
            let j = i as f32 - k;
            let ji = j as usize;
            let b = seg[ji] + (seg[ji + 1] - seg[ji]) * (j - ji as f32);
            e += (seg[i] - b).powi(2);
        }
        if e < best.1 {
            best = (k, e);
        }
        k += 0.01;
    }
    best.0
}

#[test]
fn tracker_is_accurate() {
    for f in [82.41f32, 110.0, 146.83, 196.0, 246.94, 329.63, 440.0, 659.25, 987.77] {
        let sig = pluck(SR, f, 0.8, 1.0, 11);
        let truth = true_period(&sig, SR / f);
        let mut t = Tracker::new(SR);
        let mut worst: f32 = 0.0;
        let mut min_conf: f32 = 1.0;
        let mut first_lock = None;
        for (i, &x) in sig.iter().enumerate() {
            if t.push(x) {
                let cents = 1200.0 * (truth / t.period).log2();
                if first_lock.is_none() && t.conf > 0.6 && cents.abs() < 30.0 {
                    first_lock = Some(i as f32 / SR * 1000.0);
                }
                if i as f32 > 0.1 * SR {
                    worst = worst.max(cents.abs());
                    min_conf = min_conf.min(t.conf);
                }
            }
        }
        println!("{f:7.2} Hz: worst {worst:.2} cents, min conf {min_conf:.2}, lock after {:.1} ms", first_lock.unwrap_or(-1.0));
        assert!(min_conf > 0.85, "{f} Hz conf {min_conf}");
        assert!(worst < 5.0, "{f} Hz off by {worst} cents");
    }
}

#[test]
fn shifts_down_one_and_two_octaves() {
    let f = 220.0;
    let input = pluck(SR, f, 1.5, 1.0, 5);
    for rebuild in [0.0, 1.0] {
        for (oct, target) in [(0.0, f / 2.0), (1.0, f / 4.0)] {
            let p = params(&[("rebuild", rebuild), ("octave", oct), ("drive", 0.0), ("comp", 0.0)]);
            let out = render(&p, &input);
            let seg = &out[(0.2 * SR) as usize..(1.0 * SR) as usize];
            let lt = level_at(seg, SR, target);
            let lf = level_at(seg, SR, f);
            let lin = level_at(&input[(0.2 * SR) as usize..(1.0 * SR) as usize], SR, target);
            println!("rebuild {rebuild} oct {oct}: {target} Hz {lt:.1} dB, {f} Hz {lf:.1} dB, input at {target} Hz {lin:.1} dB");
            assert!(lt > lf + if rebuild > 0.5 { 3.0 } else { 0.0 }, "new fundamental not dominant");
            assert!(lt > lin + 25.0, "no new low fundamental");
        }
    }
}

#[test]
fn shifter_is_clean_on_a_sine() {
    let mut sh = shifter::Shifter::new(SR, 0.5);
    let f = 300.0;
    let p = SR / f;
    let out: Vec<f32> = (0..(SR as usize))
        .map(|i| {
            sh.push((2.0 * std::f32::consts::PI * f * i as f32 / SR).sin() * 0.5);
            sh.read(p, p.max(0.005 * SR))
        })
        .collect();
    let seg = &out[4800..];
    let main = level_at(seg, SR, 150.0);
    let worst = [300.0, 75.0, 225.0, 450.0].iter().map(|&h| level_at(seg, SR, h)).fold(-200.0f32, f32::max);
    println!("sine: 150 Hz {main:.1} dB, worst spur {worst:.1} dB");
    assert!(main - worst > 40.0);
}

#[test]
fn removes_guitar_upper_mids() {
    let input = guitar_phrase(SR);
    let out = render(&INFO.defaults(), &input);
    let bright = |s: &[f32]| {
        let mut hp = [Biquad::new(BiquadType::HighPass, SR, 2000.0, 0.7), Biquad::new(BiquadType::HighPass, SR, 2000.0, 0.7)];
        let h: Vec<f32> = s.iter().map(|&x| { let y = hp[0].process(x); hp[1].process(y) }).collect();
        gain_to_db(rms(&h) / rms(s))
    };
    let (bi, bo) = (bright(&input), bright(&out));
    println!("energy above 2 kHz: in {bi:.1} dB, out {bo:.1} dB");
    assert!(bo < bi - 8.0);
}

#[test]
fn low_latency_on_single_notes() {
    for f in [82.41f32, 146.83, 246.94] {
        let input = delayed(pluck(SR, f, 1.0, 1.0, 3), 0.2);
        let p = params(&[("attack", 0.0), ("rebuild", 0.0), ("comp", 0.0), ("drive", 0.0)]);
        let out = render(&p, &input);
        let on = |s: &[f32]| {
            let pk = peak(s);
            s.iter().position(|x| x.abs() > 0.3 * pk).unwrap_or(s.len()) as f32 / SR * 1000.0
        };
        let lat = on(&out) - on(&input);
        println!("{f} Hz: body latency {lat:.1} ms");
        assert!(lat < 15.0, "{f} Hz latency {lat} ms");
    }
}

#[test]
fn chords_degrade_gracefully() {
    let mut input = vec![0.0; (SR * 2.0) as usize];
    for (k, f) in [98.0f32, 146.83, 196.0, 246.94, 293.66].iter().enumerate() {
        let s = pluck(SR, *f, 2.0, 0.8, 100 + k as u64);
        let off = k * 300;
        for (j, x) in s.into_iter().enumerate() {
            if off + j < input.len() {
                input[off + j] += x;
            }
        }
    }
    let out = render(&INFO.defaults(), &input);
    assert_sane("chord", &out);
    let db = gain_to_db(rms(&out) / rms(&input));
    let sub = level_at(&out[(0.2 * SR) as usize..], SR, 49.0);
    println!("chord level {db:+.1} dB, 49 Hz {sub:.1} dB");
    assert!(db > -8.0 && db < 6.0);
}

#[test]
fn silence_in_silence_out() {
    let mut input = guitar_phrase(SR);
    input.extend(vec![0.0; (SR * 4.0) as usize]);
    for preset in INFO.presets {
        let out = render(&INFO.preset_values(preset.name).unwrap(), &input);
        let tail = &out[out.len() - (SR * 0.5) as usize..];
        assert!(peak(tail) < 1e-4, "{}: tail {}", preset.name, peak(tail));
    }
}

#[test]
fn survives_random_parameter_abuse() {
    let mut seed = 0x1234_5678u64;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f32 / (1u64 << 53) as f32
    };
    let mut fx = create(SR);
    let phrase = guitar_phrase(SR);
    let mut p = INFO.defaults();
    let mut l = vec![0.0; MAX_BLOCK];
    let mut r = vec![0.0; MAX_BLOCK];
    for b in 0..2000 {
        for (i, spec) in INFO.params.iter().enumerate() {
            p[i] = spec.clamp(spec.min + rnd() * (spec.max - spec.min));
            if rnd() < 0.3 {
                p[i] = if rnd() < 0.5 { spec.min } else { spec.max };
            }
        }
        let n = 1 + (rnd() * (MAX_BLOCK - 1) as f32) as usize;
        let off = (b * 97) % (phrase.len() - MAX_BLOCK);
        for j in 0..n {
            let x = phrase[off + j] * (1.0 + 3.0 * rnd()) + if rnd() < 0.01 { rnd() - 0.5 } else { 0.0 };
            l[j] = x.clamp(-1.0, 1.0);
            r[j] = l[j];
        }
        fx.process(&p, &mut l[..n], &mut r[..n]);
        assert_sane("abuse/L", &l[..n]);
        assert_sane("abuse/R", &r[..n]);
    }
}

#[test]
fn realtime_factor_is_high() {
    let mut all = vec![("default".to_string(), INFO.defaults())];
    all.extend(INFO.presets.iter().map(|p| (p.name.to_string(), INFO.preset_values(p.name).unwrap())));
    for (name, p) in all {
        let rt = (0..3).map(|_| realtime_factor(&INFO, &p, SR, 4.0)).fold(0.0, f64::max);
        println!("{name:16} realtime x{rt:.0}");
        assert!(rt > 200.0, "{name}: {rt}");
    }
}

#[test]
fn render_presets() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/renders");
    std::fs::create_dir_all(dir).unwrap();
    let input = guitar_phrase(SR);
    let mut all = vec![("default".to_string(), INFO.defaults())];
    all.extend(INFO.presets.iter().map(|p| (p.name.to_string(), INFO.preset_values(p.name).unwrap())));
    for (name, p) in all {
        let mut fx = create(SR);
        let (l, r) = run(fx.as_mut(), &p, &input);
        let file = name.to_lowercase().replace(' ', "_");
        write_wav(&format!("{dir}/{file}.wav"), &l, &r, SR as u32).unwrap();
    }
    write_wav(&format!("{dir}/_input.wav"), &input, &input, SR as u32).unwrap();
}


#[test]
fn choice_changes_do_not_click() {
    let input = pluck(SR, 110.0, 4.0, 1.0, 9);
    let max_step = |switch: bool| {
        let mut fx = create(SR);
        let mut p = INFO.defaults();
        let mut out = Vec::new();
        for (b, chunk) in input.chunks(128).enumerate() {
            if switch && b % 100 == 99 {
                p[VOICE] = ((b / 100) % 6) as f32;
                p[OCT] = ((b / 300) % 3) as f32;
            }
            let mut l = chunk.to_vec();
            let mut r = chunk.to_vec();
            fx.process(&p, &mut l, &mut r);
            out.extend(l);
        }
        let skip = (0.1 * SR) as usize;
        out.windows(2).skip(skip).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max) / peak(&out[skip..])
    };
    let (steady, switched) = (max_step(false), max_step(true));
    println!("max step / peak: steady {steady:.3}, switching {switched:.3}");
    assert!(switched < steady * 3.0 + 0.05);
}

#[test]
fn reset_clears_state() {
    let mut fx = create(SR);
    let input = guitar_phrase(SR);
    run(fx.as_mut(), &INFO.defaults(), &input[..(2.0 * SR) as usize]);
    fx.reset();
    let (l, _) = run(fx.as_mut(), &INFO.defaults(), &vec![0.0; 4800]);
    assert!(peak(&l) < 1e-6, "{}", peak(&l));
}
