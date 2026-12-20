# Prozess DSP module guide

Prozess is a native macOS (Apple Silicon) real-time guitar processor written in Rust. The engine runs
a chain of `Effect`s on the guitar DI signal, at 44.1 or 48 kHz, in blocks of at most 256 samples, stereo.
An MCP server lets AI agents add pedals and move knobs live, so every parameter must be smoothed and every
setting must sound good, including extremes.

## The contract

Read these three files first; they are short:

- `crates/core/src/lib.rs`: `Effect`, `EffectInfo`, `ParamSpec`, `Preset`, `MAX_BLOCK`.
- `crates/core/src/dsp.rs`: Smoother, OnePole, Biquad (RBJ), DcBlocker, DelayLine (linear/Hermite),
  polyphase `Oversampler` (2/4/8x), `fast_tanh`, dB/MIDI helpers.
- `crates/core/src/testing.rs`: `guitar_phrase`, `pluck`, `run`, `check_presets`, `realtime_factor`,
  `assert_sane`, `write_wav`, `level_at` (Goertzel).

A pedal or amp crate exports `pub static INFO: EffectInfo` with `create: create` pointing at a named
`fn create(sample_rate: f32) -> Box<dyn Effect>`. The engine passes `params` as native-unit values, indexed
like `INFO.params`. Choice and toggle values are integers stored as f32.

## Rules

- Edit only your own crate directory (`crates/<yours>/`); you may add files and modules there. Do not touch
  `crates/core` or other crates. If you need a helper the core lacks, write it in your crate.
- No new dependencies unless there is no reasonable way without (pure-Rust, small, no build scripts).
- Real-time safe `process`: no allocation, locks, IO, syscalls, or panics (avoid unchecked indexing that
  could go out of bounds, avoid `unwrap`). Preallocate in `create`. Denormal-safe.
- Smooth every continuous parameter (5-50 ms); no clicks when a choice/toggle changes (crossfade).
- Input is a guitar DI peaking around 0.5 (-6 dBFS), usually with `l == r`. At default settings and in every
  preset the output loudness should sit within roughly ±3 dB of the input unless the effect is a boost; give
  the user an output level. Never exceed peak 4.0. Remove DC.
- 4 to 8 continuous knobs is ideal (the UI draws them on a stompbox); add toggles/choices as needed, max 32
  params total. `id` is snake_case and stable; `name` is short (≤ 10 chars) and uppercase-friendly.
- `description` is read by AI agents over MCP: explain in plain words what each control does to the sound, so
  an agent can map "make it darker / more space / less fizzy" to the right knob.
- 5 to 8 presets with evocative names.
- Stable under abuse: random parameter jumps every block at all extremes must stay finite and bounded.

## Quality bar

The owner wants pedals that are very high quality and also intricate, sophisticated and at times
experimental: processing the guitar in ways not heard before, while still sounding distinct, musical and
polished. Go beyond the textbook. Use oversampling or antiderivative anti-aliasing for nonlinearities, real
modeling where it matters, and at least one signature idea that makes the module special. CPU matters too.

## Testing and building

Use a private target dir so parallel builds do not block each other, and always `--release`:

```
CARGO_TARGET_DIR=$HOME/Library/Caches/prozess-target/<yours> cargo test --release -p prozess-<yours>
```

Never build the whole workspace or the `app` crate. Write tests in your crate covering at least:
`check_presets` sanity, a random-parameter stress test, silence in gives silence out once tails decay
(unless the design self-oscillates on purpose), spectral checks that the effect does what it claims (use
`level_at`), and `realtime_factor` (pedals > 200, amp and synth > 80, measured at 48 kHz). Render every
preset over `guitar_phrase` to `crates/<yours>/renders/<preset>.wav` so the owner can audition them
(WAVs are git-ignored).

## Report back

Finish with: parameter list (id, range, what it does), presets, a 3-6 line design summary naming the
signature idea, and the test results including the realtime factor.
