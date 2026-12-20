//! Shared contract between the Prozess engine and every DSP module.

pub mod dsp;
pub mod testing;

/// Largest block the engine ever hands to `Effect::process`. Preallocate for this.
pub const MAX_BLOCK: usize = 256;
/// Upper bound on parameters per effect.
pub const MAX_PARAMS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParamKind {
    Continuous,
    Toggle,
    /// Value is the option index stored as f32.
    Choice(&'static [&'static str]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    Linear,
    /// Exponential mapping between min and max (both must be > 0). Use for Hz and ms.
    Log,
}

#[derive(Clone, Copy, Debug)]
pub struct ParamSpec {
    /// snake_case, stable: agents address parameters by this id.
    pub id: &'static str,
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: &'static str,
    pub kind: ParamKind,
    pub curve: Curve,
}

impl ParamSpec {
    pub const fn new(id: &'static str, name: &'static str, min: f32, max: f32, default: f32, unit: &'static str) -> Self {
        Self { id, name, min, max, default, unit, kind: ParamKind::Continuous, curve: Curve::Linear }
    }
    pub const fn log(mut self) -> Self {
        self.curve = Curve::Log;
        self
    }
    pub const fn toggle(id: &'static str, name: &'static str, default: bool) -> Self {
        Self { id, name, min: 0.0, max: 1.0, default: if default { 1.0 } else { 0.0 }, unit: "", kind: ParamKind::Toggle, curve: Curve::Linear }
    }
    pub const fn choice(id: &'static str, name: &'static str, options: &'static [&'static str], default: usize) -> Self {
        Self { id, name, min: 0.0, max: (options.len() - 1) as f32, default: default as f32, unit: "", kind: ParamKind::Choice(options), curve: Curve::Linear }
    }

    pub fn clamp(&self, v: f32) -> f32 {
        let v = if v.is_finite() { v.clamp(self.min, self.max) } else { self.default };
        match self.kind {
            ParamKind::Continuous => v,
            _ => v.round(),
        }
    }

    pub fn to_norm(&self, v: f32) -> f32 {
        let v = self.clamp(v);
        if self.max <= self.min {
            return 0.0;
        }
        match self.curve {
            Curve::Linear => (v - self.min) / (self.max - self.min),
            Curve::Log => (v / self.min).ln() / (self.max / self.min).ln(),
        }
    }

    pub fn from_norm(&self, n: f32) -> f32 {
        let n = n.clamp(0.0, 1.0);
        let v = match self.curve {
            Curve::Linear => self.min + n * (self.max - self.min),
            Curve::Log => self.min * (self.max / self.min).powf(n),
        };
        self.clamp(v)
    }

    pub fn format(&self, v: f32) -> String {
        match self.kind {
            ParamKind::Toggle => if v >= 0.5 { "ON" } else { "OFF" }.into(),
            ParamKind::Choice(opts) => opts.get(v.round().max(0.0) as usize).copied().unwrap_or("?").into(),
            ParamKind::Continuous => {
                let a = v.abs();
                let num = if self.unit == "Hz" && a >= 1000.0 {
                    return format!("{:.1} kHz", v / 1000.0);
                } else if a >= 100.0 {
                    format!("{v:.0}")
                } else if a >= 10.0 {
                    format!("{v:.1}")
                } else {
                    format!("{v:.2}")
                };
                if self.unit.is_empty() { num } else { format!("{num} {}", self.unit) }
            }
        }
    }
}

pub struct Preset {
    pub name: &'static str,
    /// Parameters not listed take their default.
    pub values: &'static [(&'static str, f32)],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Category {
    Pedal,
    Amp,
}

pub struct EffectInfo {
    /// snake_case type id, e.g. "reverb".
    pub id: &'static str,
    /// Display name printed on the pedal, e.g. "CATHEDRAL".
    pub name: &'static str,
    pub category: Category,
    /// 2-5 words shown under the name.
    pub tagline: &'static str,
    /// What it does and how the params interact. Agents read this over MCP.
    pub description: &'static str,
    pub params: &'static [ParamSpec],
    pub presets: &'static [Preset],
    pub create: fn(sample_rate: f32) -> Box<dyn Effect>,
}

impl EffectInfo {
    pub fn param_index(&self, id: &str) -> Option<usize> {
        self.params.iter().position(|p| p.id.eq_ignore_ascii_case(id) || p.name.eq_ignore_ascii_case(id))
    }
    pub fn defaults(&self) -> Vec<f32> {
        self.params.iter().map(|p| p.default).collect()
    }
    pub fn preset_values(&self, name: &str) -> Option<Vec<f32>> {
        let preset = self.presets.iter().find(|p| p.name.eq_ignore_ascii_case(name))?;
        let mut v = self.defaults();
        for (id, val) in preset.values {
            if let Some(i) = self.param_index(id) {
                v[i] = self.params[i].clamp(*val);
            }
        }
        Some(v)
    }
}

pub trait Effect: Send {
    /// `params[i]` is the current value of `info.params[i]` in native units (clamped).
    /// `l.len() == r.len() <= MAX_BLOCK`. Real-time safe: no allocation, locks, IO or panics.
    /// Smooth parameter changes internally so agents can move knobs without zipper noise.
    fn process(&mut self, params: &[f32], l: &mut [f32], r: &mut [f32]);
    /// Clear all internal state (tails, filters).
    fn reset(&mut self) {}
}
