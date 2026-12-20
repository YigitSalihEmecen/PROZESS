//! Offline helpers for module tests: synthetic guitar signals, block runner, sanity checks, WAV out.

use crate::{Effect, EffectInfo, MAX_BLOCK};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
    }
}

/// Karplus-Strong plucked string with pick-position comb and body resonance; peak ~0.5 (DI level).
pub fn pluck(sample_rate: f32, freq: f32, seconds: f32, velocity: f32, seed: u64) -> Vec<f32> {
    let n = (sample_rate * seconds) as usize;
    let period = sample_rate / freq;
    let len = period as usize + 2;
    let mut rng = Rng(seed.max(1));
    let mut line: Vec<f32> = (0..len).map(|_| rng.next()).collect();
    let pick = (len as f32 * 0.13) as usize;
    let orig = line.clone();
    for i in 0..len {
        line[i] -= 0.8 * orig[(i + len - pick.max(1)) % len];
    }
    let frac = period - period.floor();
    let mut out = Vec::with_capacity(n);
    let mut idx = 0usize;
    let mut prev = 0.0;
    let decay = 0.996f32.powf(110.0 / freq).min(0.9995);
    let mut body = crate::dsp::Biquad::new(crate::dsp::BiquadType::Peak(6.0), sample_rate, 110.0, 1.5);
    let p = period.floor() as usize;
    for _ in 0..n {
        let a = line[idx % p];
        let b = line[(idx + 1) % p];
        let s = a + (b - a) * frac;
        let y = decay * 0.5 * (s + prev);
        prev = s;
        line[idx % p] = y;
        idx += 1;
        out.push(body.process(s) * 0.5 * velocity);
    }
    out
}

/// ~8 s phrase across all six strings: single notes, a bend-free legato run and a strummed chord.
pub fn guitar_phrase(sample_rate: f32) -> Vec<f32> {
    let notes: [(f32, f32, f32); 10] = [
        (82.41, 0.0, 1.0),
        (110.0, 0.6, 0.8),
        (146.83, 1.2, 0.9),
        (196.0, 1.8, 0.7),
        (246.94, 2.4, 0.8),
        (329.63, 3.0, 1.0),
        (440.0, 3.6, 0.6),
        (659.25, 4.2, 0.9),
        (98.0, 5.2, 1.0),
        (123.47, 5.21, 1.0),
    ];
    let total = (sample_rate * 8.0) as usize;
    let mut out = vec![0.0; total];
    let mut chord = vec![(146.83, 5.22, 1.0), (196.0, 5.23, 0.9), (246.94, 5.24, 0.9), (392.0, 5.25, 0.8)];
    let mut all: Vec<(f32, f32, f32)> = notes.to_vec();
    all.append(&mut chord);
    for (i, (f, t, v)) in all.into_iter().enumerate() {
        let start = (t * sample_rate) as usize;
        let sig = pluck(sample_rate, f, 8.0 - t, v, 0x9E37 + i as u64 * 7919);
        for (j, s) in sig.into_iter().enumerate() {
            if start + j < total {
                out[start + j] += s;
            }
        }
    }
    out
}

/// Run an effect over a mono input with irregular block sizes (like a real audio callback).
pub fn run(effect: &mut dyn Effect, params: &[f32], input: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let mut l = input.to_vec();
    let mut r = input.to_vec();
    let sizes = [MAX_BLOCK, 64, 128, 1, 200, 32, 256, 17];
    let mut pos = 0;
    let mut k = 0;
    while pos < input.len() {
        let n = sizes[k % sizes.len()].min(input.len() - pos);
        effect.process(params, &mut l[pos..pos + n], &mut r[pos..pos + n]);
        pos += n;
        k += 1;
    }
    (l, r)
}

/// Panics on NaN/Inf or absurd levels.
pub fn assert_sane(label: &str, buf: &[f32]) {
    let mut peak: f32 = 0.0;
    for (i, &x) in buf.iter().enumerate() {
        assert!(x.is_finite(), "{label}: non-finite sample at {i}");
        peak = peak.max(x.abs());
    }
    assert!(peak < 4.0, "{label}: peak {peak} too hot");
}

pub fn peak(buf: &[f32]) -> f32 {
    buf.iter().fold(0.0f32, |a, &x| a.max(x.abs()))
}

pub fn rms(buf: &[f32]) -> f32 {
    (buf.iter().map(|x| x * x).sum::<f32>() / buf.len().max(1) as f32).sqrt()
}

/// Seconds of audio processed per second of CPU (higher is better; must be > 100 for a pedal).
pub fn realtime_factor(info: &EffectInfo, params: &[f32], sample_rate: f32, seconds: f32) -> f64 {
    let mut fx = (info.create)(sample_rate);
    let input = guitar_phrase(sample_rate);
    let mut l = vec![0.0; MAX_BLOCK];
    let mut r = vec![0.0; MAX_BLOCK];
    let blocks = (seconds * sample_rate) as usize / MAX_BLOCK;
    let t = std::time::Instant::now();
    for b in 0..blocks {
        let off = (b * MAX_BLOCK) % (input.len() - MAX_BLOCK);
        l.copy_from_slice(&input[off..off + MAX_BLOCK]);
        r.copy_from_slice(&l);
        fx.process(params, &mut l, &mut r);
    }
    seconds as f64 / t.elapsed().as_secs_f64()
}

/// Run every preset over the phrase and assert sanity; returns (preset, rms, peak).
pub fn check_presets(info: &EffectInfo, sample_rate: f32) -> Vec<(String, f32, f32)> {
    let input = guitar_phrase(sample_rate);
    let mut out = Vec::new();
    let mut all: Vec<(String, Vec<f32>)> = vec![("default".into(), info.defaults())];
    all.extend(info.presets.iter().map(|p| (p.name.to_string(), info.preset_values(p.name).unwrap())));
    for (name, params) in all {
        let mut fx = (info.create)(sample_rate);
        let (l, r) = run(fx.as_mut(), &params, &input);
        assert_sane(&format!("{}/{name}/L", info.id), &l);
        assert_sane(&format!("{}/{name}/R", info.id), &r);
        out.push((name, rms(&l), peak(&l)));
    }
    out
}

/// 32-bit float stereo WAV.
pub fn write_wav(path: &str, l: &[f32], r: &[f32], sample_rate: u32) -> std::io::Result<()> {
    use std::io::Write;
    let n = l.len().min(r.len());
    let data_len = (n * 8) as u32;
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data_len).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&3u16.to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?;
    f.write_all(&sample_rate.to_le_bytes())?;
    f.write_all(&(sample_rate * 8).to_le_bytes())?;
    f.write_all(&8u16.to_le_bytes())?;
    f.write_all(&32u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&data_len.to_le_bytes())?;
    for i in 0..n {
        f.write_all(&l[i].to_le_bytes())?;
        f.write_all(&r[i].to_le_bytes())?;
    }
    Ok(())
}

/// Magnitude (dB) of a single frequency via Goertzel, for spectral assertions.
pub fn level_at(buf: &[f32], sample_rate: f32, freq: f32) -> f32 {
    let w = 2.0 * std::f32::consts::PI * freq / sample_rate;
    let c = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    for &x in buf {
        let s = x + c * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    let p = s1 * s1 + s2 * s2 - c * s1 * s2;
    crate::dsp::gain_to_db(p.max(0.0).sqrt() * 2.0 / buf.len() as f32)
}
