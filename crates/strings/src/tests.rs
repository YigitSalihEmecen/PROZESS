use super::*;
use crate::synth::{noise_hum, Guitar, Rng};

const SR: f32 = 48000.0;

struct Run {
    events: Vec<(usize, Event)>,
    states: Vec<(usize, State)>,
}

fn run(det: &mut Detector, x: &[f32], block: usize) -> Run {
    let mut events = Vec::new();
    let mut states = Vec::new();
    let mut pos = 0;
    while pos < x.len() {
        let n = block.min(x.len() - pos);
        let end = pos + n;
        det.process(&x[pos..end], &mut |e| events.push((end, e)));
        states.push((end, det.state()));
        pos = end;
    }
    Run { events, states }
}

#[derive(Clone, Copy)]
struct Spec {
    string: usize,
    fret: i32,
    start: usize,
    len: usize,
}

fn sequence(g: &Guitar, notes: &[(usize, i32)], secs: f32, gap: f32, seed: u64) -> (Vec<f32>, Vec<Spec>) {
    sequence_noisy(g, notes, secs, gap, seed, -200.0)
}

/// Notes separated by gaps, with pickup noise and 50 Hz hum at `noise_db` (hum 6 dB louder) throughout.
fn sequence_noisy(
    g: &Guitar,
    notes: &[(usize, i32)],
    secs: f32,
    gap: f32,
    seed: u64,
    noise_db: f32,
) -> (Vec<f32>, Vec<Spec>) {
    let mut r = Rng(seed | 1);
    let mut out = noise_hum(SR, 0.3, -85.0, -90.0, 50.0, seed);
    let mut specs = Vec::new();
    for (i, &(s, f)) in notes.iter().enumerate() {
        let vel = r.range(0.35, 1.0);
        let mut x = g.note(SR, s, f, secs, vel, seed * 1000 + i as u64);
        let fade = (0.006 * SR) as usize;
        let n = x.len();
        for k in 0..fade {
            x[n - 1 - k] *= k as f32 / fade as f32;
        }
        specs.push(Spec { string: s, fret: f, start: out.len(), len: n });
        out.extend_from_slice(&x);
        out.extend(noise_hum(SR, gap, -85.0, -90.0, 50.0, seed + i as u64));
    }
    if noise_db > -150.0 {
        let n = noise_hum(SR, out.len() as f32 / SR + 0.01, noise_db, noise_db + 6.0, 50.0, seed ^ 0x55);
        out.iter_mut().zip(n).for_each(|(o, v)| *o += v);
    }
    (out, specs)
}

struct NoteResult {
    note_ok: bool,
    latency_ms: f32,
    string_on: Option<u8>,
    string_final: Option<u8>,
    cents: f32,
    extra_ons: usize,
}

fn evaluate(g: &Guitar, r: &Run, specs: &[Spec]) -> Vec<NoteResult> {
    specs
        .iter()
        .map(|sp| {
            let end = sp.start + sp.len;
            let ons: Vec<_> = r
                .events
                .iter()
                .filter(|(t, e)| *t >= sp.start && *t < end && matches!(e, Event::NoteOn { .. }))
                .collect();
            let truth = g.strings[sp.string].open as i32 + sp.fret;
            let first = ons.first();
            let (note_ok, latency_ms, string_on) = match first {
                Some((t, Event::NoteOn { note, string, .. })) => {
                    (*note as i32 == truth, (*t - sp.start) as f32 / SR * 1000.0, Some(*string))
                }
                _ => (false, f32::NAN, None),
            };
            let at = |t: usize| r.states.iter().rev().find(|(ts, _)| *ts <= t).map(|s| s.1);
            let fin = at(end - (0.02 * SR) as usize).filter(|s| s.active);
            let mid = at(sp.start + (0.15 * SR) as usize).filter(|s| s.active);
            let cents = mid.map_or(f32::NAN, |s| 1200.0 * (s.freq / g.freq(sp.string, sp.fret)).log2());
            NoteResult {
                note_ok,
                latency_ms,
                string_on,
                string_final: fin.and_then(|s| s.string),
                cents,
                extra_ons: ons.len().saturating_sub(1),
            }
        })
        .collect()
}

fn all_positions() -> Vec<(usize, i32)> {
    (0..6).flat_map(|s| (0..=22).map(move |f| (s, f))).collect()
}

fn shuffle<T>(v: &mut [T], seed: u64) {
    let mut r = Rng(seed | 1);
    for i in (1..v.len()).rev() {
        let j = (r.next() * (i + 1) as f32) as usize % (i + 1);
        v.swap(i, j);
    }
}

#[test]
fn pitch_latency_all_positions() {
    let g = Guitar::nominal();
    let notes = all_positions();
    let (x, specs) = sequence(&g, &notes, 0.4, 0.08, 7);
    let mut det = Detector::new(SR);
    let r = run(&mut det, &x, 64);
    let res = evaluate(&g, &r, &specs);
    println!("string | notes ok | latency mean/max ms | |cents| mean/max | extra NoteOns");
    let mut total_ok = 0;
    for s in 0..6 {
        let rs: Vec<_> = res.iter().zip(&specs).filter(|(_, sp)| sp.string == s).map(|x| x.0).collect();
        let ok = rs.iter().filter(|r| r.note_ok).count();
        total_ok += ok;
        let lat: Vec<f32> = rs.iter().map(|r| r.latency_ms).filter(|v| v.is_finite()).collect();
        let c: Vec<f32> = rs.iter().map(|r| r.cents.abs()).filter(|v| v.is_finite()).collect();
        let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
        let max = |v: &[f32]| v.iter().cloned().fold(0.0, f32::max);
        println!(
            "  {s}    | {ok:2}/{:2}    | {:5.1} / {:5.1}       | {:4.1} / {:4.1}        | {}",
            rs.len(),
            mean(&lat),
            max(&lat),
            mean(&c),
            max(&c),
            rs.iter().map(|r| r.extra_ons).sum::<usize>()
        );
    }
    for (r, sp) in res.iter().zip(&specs) {
        if !r.note_ok {
            println!("  miss: string {} fret {} latency {:.1}", sp.string, sp.fret, r.latency_ms);
        }
    }
    assert!(total_ok as f32 >= 0.97 * specs.len() as f32, "{total_ok}/{}", specs.len());
}

fn classify(guitars: &[Guitar], position_weight: f32, wait_ms: f32, label: &str) -> (f32, f32) {
    classify_noisy(guitars, position_weight, wait_ms, -200.0, label)
}

fn classify_noisy(guitars: &[Guitar], position_weight: f32, wait_ms: f32, noise_db: f32, label: &str) -> (f32, f32) {
    let (mut on_ok, mut fin_ok, mut n) = (0, 0, 0);
    let mut lat = [Vec::new(), Vec::new()];
    let mut per_string = [[0usize; 3]; 6];
    let mut per_range = [[0usize; 2]; 3];
    for (gi, g) in guitars.iter().enumerate() {
        let mut notes = all_positions();
        shuffle(&mut notes, 99 + gi as u64);
        let (x, specs) = sequence_noisy(g, &notes, 0.45, 0.06, 31 + gi as u64, noise_db);
        let mut det = Detector::new(SR);
        det.set_position_prior(position_weight);
        det.set_string_wait_ms(wait_ms);
        let r = run(&mut det, &x, 128);
        for (res, sp) in evaluate(g, &r, &specs).iter().zip(&specs) {
            n += 1;
            lat[(sp.string >= 3) as usize].push(res.latency_ms);
            let a = res.string_on == Some(sp.string as u8);
            let b = res.string_final == Some(sp.string as u8);
            on_ok += a as usize;
            fin_ok += b as usize;
            per_string[sp.string][0] += a as usize;
            per_string[sp.string][1] += b as usize;
            per_string[sp.string][2] += 1;
            let k = if sp.fret < 5 { 0 } else if sp.fret < 12 { 1 } else { 2 };
            per_range[k][0] += b as usize;
            per_range[k][1] += 1;
        }
    }
    let pct = |a: usize, b: usize| 100.0 * a as f32 / b.max(1) as f32;
    println!(
        "[{label}] string accuracy over {n} notes: at NoteOn {:.1}%, settled {:.1}%",
        pct(on_ok, n),
        pct(fin_ok, n)
    );
    let mean = |v: &Vec<f32>| v.iter().filter(|x| x.is_finite()).sum::<f32>() / v.len().max(1) as f32;
    let max = |v: &Vec<f32>| v.iter().cloned().filter(|x| x.is_finite()).fold(0.0, f32::max);
    println!(
        "    NoteOn latency: strings E-A-D mean {:.1} max {:.1} ms, G-B-e mean {:.1} max {:.1} ms",
        mean(&lat[0]),
        max(&lat[0]),
        mean(&lat[1]),
        max(&lat[1])
    );
    for (s, v) in per_string.iter().enumerate() {
        println!("    string {s}: NoteOn {:5.1}%  settled {:5.1}%", pct(v[0], v[2]), pct(v[1], v[2]));
    }
    for (k, name) in ["frets 0-4", "frets 5-11", "frets 12-22"].iter().enumerate() {
        println!("    {name}: settled {:5.1}%", pct(per_range[k][0], per_range[k][1]));
    }
    (pct(on_ok, n), pct(fin_ok, n))
}

#[test]
fn string_classification_random_positions() {
    let guitars: Vec<Guitar> = std::iter::once(Guitar::nominal()).chain((1..=4).map(Guitar::random)).collect();
    println!("chance level for these positions is ~{:.1}%", chance_level());
    classify(&guitars, 0.0, 0.0, "5 guitars, random frets, no position prior, no NoteOn wait");
    let (on, settled) = classify(&guitars, 0.0, 30.0, "5 guitars, random frets, default 30 ms wait");
    assert!(settled > 90.0 && on > 75.0, "{on} {settled}");
    let harsh: Vec<Guitar> = (10..15)
        .map(|k| {
            let mut g = Guitar::random(k);
            let mut r = Rng(k * 77 + 1);
            for s in g.strings.iter_mut() {
                s.b_open *= r.range(0.7, 1.4);
            }
            g.jitter_cents = 3.0;
            g
        })
        .collect();
    let (_, settled) = classify_noisy(
        &harsh,
        0.0,
        30.0,
        -60.0,
        "harsh: B off by up to 0.5x-1.8x, 3 cent partial scatter, -60 dB noise + -54 dB hum",
    );
    assert!(settled > 60.0);
}

fn chance_level() -> f32 {
    let notes = all_positions();
    let tuning = STANDARD_TUNING;
    let mut acc = 0.0;
    for &(s, f) in &notes {
        let m = tuning[s] as i32 + f;
        let k = tuning.iter().filter(|&&o| (0..=24).contains(&(m - o as i32))).count();
        acc += 1.0 / k as f32;
    }
    100.0 * acc / notes.len() as f32
}

#[test]
fn string_classification_in_position_melody() {
    let g = Guitar::random(11);
    let mut r = Rng(5);
    let mut notes = Vec::new();
    for box_start in [0, 5, 7, 12, 3, 9] {
        for _ in 0..12 {
            let s = (r.next() * 6.0) as usize % 6;
            let f = box_start + (r.next() * 4.0) as i32;
            notes.push((s, f.min(22)));
        }
    }
    let (x, specs) = sequence(&g, &notes, 0.3, 0.03, 77);
    for w in [0.0, 0.5] {
        let mut det = Detector::new(SR);
        det.set_position_prior(w);
        let run = run(&mut det, &x, 128);
        let res = evaluate(&g, &run, &specs);
        let on = res.iter().zip(&specs).filter(|(r, s)| r.string_on == Some(s.string as u8)).count();
        let fin = res.iter().zip(&specs).filter(|(r, s)| r.string_final == Some(s.string as u8)).count();
        println!(
            "in-position melody ({} notes, 0.3 s each), position prior {w}: NoteOn {:.1}%, settled {:.1}%",
            specs.len(),
            100.0 * on as f32 / specs.len() as f32,
            100.0 * fin as f32 / specs.len() as f32
        );
    }
}

#[test]
fn calibration_adapts_to_unusual_strings() {
    let mut g = Guitar::nominal();
    for (s, f) in g.strings.iter_mut().zip([1.7, 0.55, 1.8, 0.6, 1.7, 1.6]) {
        s.b_open *= f;
    }
    let mut notes = all_positions();
    shuffle(&mut notes, 3);
    let (test_x, specs) = sequence(&g, &notes, 0.45, 0.06, 5);
    let score = |det: &mut Detector| {
        let r = run(det, &test_x, 128);
        let res = evaluate(&g, &r, &specs);
        100.0 * res.iter().zip(&specs).filter(|(r, s)| r.string_final == Some(s.string as u8)).count() as f32
            / specs.len() as f32
    };
    let mut before = Detector::new(SR);
    before.set_position_prior(0.0);
    let acc_before = score(&mut before);

    let mut det = Detector::new(SR);
    det.set_position_prior(0.0);
    let mut r = Rng(8);
    for s in 0..6 {
        det.calibrate(s as u8);
        let frets: Vec<(usize, i32)> = (0..6).map(|_| (s, (r.next() * 12.0) as i32)).collect();
        let (x, _) = sequence(&g, &frets, 0.6, 0.1, 100 + s as u64);
        run(&mut det, &x, 128);
        assert_eq!(det.state().calibrating, None, "string {s} calibration incomplete");
    }
    let saved = det.calibration();
    let mut restored = Detector::new(SR);
    restored.set_position_prior(0.0);
    restored.load_calibration(&saved);
    assert_eq!(restored.calibration(), saved);
    for (m, (s, truth)) in restored.string_models().iter().zip(g.strings.iter().enumerate()) {
        println!("  string {s}: learned B_open {:.2e} (true {:.2e}), b3 {:.2e}", m.b_open, truth.b_open, m.b3);
    }
    let acc_after = score(&mut restored);
    println!("calibration on mismatched set: settled accuracy {acc_before:.1}% -> {acc_after:.1}%");
    assert!(acc_after > acc_before);
    restored.load_calibration(&[1.0, 2.0]);
    assert_eq!(restored.calibration(), saved);
}

#[test]
fn no_false_triggers_on_noise_and_hum() {
    for (noise, hum, mains) in [(-70.0, -45.0, 50.0), (-60.0, -40.0, 60.0), (-55.0, -90.0, 50.0), (-90.0, -30.0, 60.0)] {
        let x = noise_hum(SR, 10.0, noise, hum, mains, 42);
        let mut det = Detector::new(SR);
        let r = run(&mut det, &x, 256);
        let ons = r.events.iter().filter(|e| matches!(e.1, Event::NoteOn { .. })).count();
        println!("noise {noise} dB RMS + hum {hum} dB @ {mains} Hz, 10 s: {ons} NoteOns");
        assert_eq!(ons, 0);
    }
    let g = Guitar::nominal();
    let mut x = noise_hum(SR, 4.0, -62.0, -42.0, 50.0, 3);
    let n = g.note(SR, 1, 3, 2.0, 0.6, 1);
    for (i, v) in n.iter().enumerate() {
        x[SR as usize + i] += v;
    }
    let mut det = Detector::new(SR);
    let r = run(&mut det, &x, 256);
    let ons: Vec<_> = r.events.iter().filter(|e| matches!(e.1, Event::NoteOn { .. })).collect();
    println!("note over hum/noise: {:?}", ons);
    assert_eq!(ons.len(), 1);
}

#[test]
fn retrigger_sustain_vibrato_bend_legato() {
    let g = Guitar::nominal();
    // Repeated picks of the same ringing note.
    let mut x = vec![0.0f32; (SR * 2.0) as usize];
    for k in 0..8 {
        let n = g.note(SR, 2, 5, 2.0, 0.8, k);
        let off = (k as f32 * 0.2 * SR) as usize;
        for (i, v) in n.iter().enumerate() {
            if off + i < x.len() {
                x[off + i] = x[off + i] * 0.3 + v;
            }
        }
    }
    let mut det = Detector::new(SR);
    let r = run(&mut det, &x, 128);
    let ons = r.events.iter().filter(|e| matches!(e.1, Event::NoteOn { note: 55, .. })).count();
    let offs = r.events.iter().filter(|e| matches!(e.1, Event::NoteOff { .. })).count();
    println!("8 repeated picks every 200 ms: {ons} NoteOns, {offs} NoteOffs");
    assert_eq!(ons, 8);

    // Long note with vibrato: one note, bends follow ±0.3 semitone.
    let vib = g.note_with(SR, 3, 7, 3.0, 0.8, 9, |t| if t > 0.5 { 0.3 * (std::f32::consts::TAU * 5.5 * t).sin() } else { 0.0 });
    let mut det = Detector::new(SR);
    let r = run(&mut det, &vib, 128);
    let ons = r.events.iter().filter(|e| matches!(e.1, Event::NoteOn { .. })).count();
    let bends: Vec<f32> =
        r.events.iter().filter_map(|e| if let Event::PitchBend { semitones } = e.1 { Some(semitones) } else { None }).collect();
    let (lo, hi) = bends.iter().fold((0.0f32, 0.0f32), |a, &b| (a.0.min(b), a.1.max(b)));
    println!("vibrato ±0.30: {ons} NoteOn, {} bends, range {lo:.2}..{hi:.2}", bends.len());
    assert_eq!(ons, 1);
    assert!(hi > 0.22 && hi < 0.4 && lo < -0.22 && lo > -0.4);

    // Whole-step bend over 150 ms, held.
    let bend = g.note_with(SR, 4, 8, 1.5, 0.9, 4, |t| ((t - 0.3) / 0.15).clamp(0.0, 1.0) * 2.0);
    let mut det = Detector::new(SR);
    let r = run(&mut det, &bend, 128);
    let ons = r.events.iter().filter(|e| matches!(e.1, Event::NoteOn { .. })).count();
    let last = r.events.iter().rev().find_map(|e| if let Event::PitchBend { semitones } = e.1 { Some(semitones) } else { None });
    let held = r.states.iter().find(|(t, _)| *t >= (SR * 1.0) as usize).map(|s| s.1.note);
    println!("whole-step bend: {ons} NoteOn, last bend {last:?}, tracked note at 1 s {held:?}");
    assert_eq!(ons, 1);
    assert!((held.unwrap_or(0.0) - 69.0).abs() < 0.1);

    // Hammer-on: pitch jumps two frets without a new pick attack.
    let a = g.note(SR, 3, 2, 1.0, 0.8, 5);
    let b = g.note(SR, 3, 4, 1.0, 0.8, 6);
    let cut = (0.5 * SR) as usize;
    let pa = a[cut - 600..cut].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let pb = b[..1200].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let mut x: Vec<f32> = a[..cut].to_vec();
    let xf = 96;
    for i in 0..(SR * 0.5) as usize {
        let w = (i as f32 / xf as f32).min(1.0);
        let bb = b.get(i + 2400).copied().unwrap_or(0.0) * pa / pb * 1.6;
        let aa = a.get(cut + i).copied().unwrap_or(0.0);
        x.push(aa * (1.0 - w) + bb * w);
    }
    let mut det = Detector::new(SR);
    let r = run(&mut det, &x, 128);
    let notes: Vec<u8> = r.events.iter().filter_map(|e| if let Event::NoteOn { note, .. } = e.1 { Some(note) } else { None }).collect();
    println!("hammer-on G string fret 2 -> 4: NoteOns {notes:?}");
    assert_eq!(notes, vec![57, 59]);
}

#[test]
fn core_karplus_phrase_pitches() {
    let x = prozess_core::testing::guitar_phrase(SR);
    let mut det = Detector::new(SR);
    let r = run(&mut det, &x[..(4.8 * SR) as usize], 256);
    let notes: Vec<u8> = r.events.iter().filter_map(|e| if let Event::NoteOn { note, .. } = e.1 { Some(note) } else { None }).collect();
    println!("core guitar_phrase single notes -> {notes:?}");
    assert!(notes.starts_with(&[40, 45, 50, 55]), "{notes:?}");
}

#[test]
fn abuse_is_safe() {
    let mut det = Detector::new(44100.0);
    let mut r = Rng(1);
    let mut events = 0;
    for k in 0..4000 {
        let n = 1 + (r.next() * 700.0) as usize;
        let buf: Vec<f32> = (0..n)
            .map(|i| match k % 7 {
                0 => f32::NAN,
                1 => 1e9,
                2 => 0.0,
                3 => ((i as f32) * 0.3).sin() * 3.0,
                _ => (r.next() * 2.0 - 1.0) * 10f32.powf(-r.next() * 5.0),
            })
            .collect();
        det.process(&buf, &mut |e| {
            events += 1;
            match e {
                Event::NoteOn { velocity, freq, string, .. } => {
                    assert!(velocity.is_finite() && freq.is_finite() && string < 6)
                }
                Event::PitchBend { semitones } => assert!(semitones.is_finite()),
                Event::Expression(v) => assert!((0.0..=1.0).contains(&v)),
                Event::NoteOff { .. } => {}
            }
        });
        let s = det.state();
        assert!(s.freq.is_finite() && s.level.is_finite() && s.string_probs.iter().all(|p| p.is_finite()));
    }
    println!("abuse: {events} events, all finite");
    for sr in [44100.0, 96000.0] {
        let g = Guitar::nominal();
        let x: Vec<f32> = (0..3).flat_map(|i| {
            let mut v = g.note(sr, i * 2, 3, 0.5, 0.8, i as u64);
            v.extend(vec![0.0; (sr * 0.05) as usize]);
            v
        }).collect();
        let mut det = Detector::new(sr);
        let mut notes = Vec::new();
        det.process(&x, &mut |e| if let Event::NoteOn { note, .. } = e { notes.push(note) });
        println!("{sr} Hz: {notes:?}");
        assert_eq!(notes, vec![43, 53, 62]);
    }
}

#[test]
fn cpu_budget() {
    let g = Guitar::random(2);
    let mut notes = all_positions();
    shuffle(&mut notes, 1);
    let (x, _) = sequence(&g, &notes[..60], 0.3, 0.02, 9);
    let mut det = Detector::new(SR);
    let t = std::time::Instant::now();
    let mut k = 0;
    for _ in 0..3 {
        for c in x.chunks(256) {
            det.process(c, &mut |_| k += 1);
        }
    }
    let secs = 3.0 * x.len() as f64 / SR as f64;
    let rt = secs / t.elapsed().as_secs_f64();
    println!("CPU: {:.0}x realtime on dense notes = {:.2}% of one core", rt, 100.0 / rt);
    assert!(rt > 33.0);
}
