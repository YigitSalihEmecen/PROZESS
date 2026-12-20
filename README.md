<p align="center">
  <a href="https://yigitsalihemecen.github.io/PROZESS/"><img src="docs/assets/banner.svg" width="100%" alt="Prozeß: stylised, clutter-free guitar processor for macOS"></a>
</p>

<p align="center">
  <b>A stylised, clutter-free guitar processor for macOS.</b><br>
  Pedals you can watch breathe, an amp you mic by hand, a multitrack timeline for layering takes,<br>
  string-sensing MIDI with a built-in synth, and an engine your AI agent can play over MCP. Native, in Rust.
</p>

<p align="center">
  <a href="https://github.com/YigitSalihEmecen/PROZESS/releases/latest/download/Prozess-macOS-arm64.dmg"><img src="docs/assets/buttons/download-macos.svg" height="74" alt="Download for macOS (Apple Silicon, .dmg, v0.1.0)"></a>
  &nbsp;
  <a href="https://github.com/YigitSalihEmecen/PROZESS/releases/latest/download/Prozess-macOS-arm64.zip"><img src="docs/assets/buttons/download-zip.svg" height="74" alt="Download .zip (Apple Silicon, v0.1.0)"></a>
  &nbsp;
  <a href="https://github.com/YigitSalihEmecen/PROZESS/releases"><img src="docs/assets/buttons/all-releases.svg" height="74" alt="All releases"></a>
</p>

<p align="center">
  <a href="https://yigitsalihemecen.github.io/PROZESS/"><b>Website</b></a> ·
  <a href="#install">Install</a> ·
  <a href="#agents-mcp">Agents (MCP)</a> ·
  <a href="#build-from-source">Build from source</a>
  <br><sub>v0.1.0 · macOS 13+ · Apple Silicon · not notarized yet, see <a href="#install">Install</a></sub>
</p>

<p align="center">
  <img src="docs/assets/screens/pedalboard.png" width="100%" alt="The Prozess main window: metronome and CPU readout in the top bar, input and output routing, and a pedalboard of Fuzz, Phaser, Octave and Distortion pedals with the amp peeking in from the right.">
</p>

## Plug in and play

Prozess picks up your external audio interface on its own and follows the loudest input channel (**AUTO**), so the guitar works on either input. Every pedal is drawn as an object with its own shape, graphic and controls; every parameter is smoothed and animated. Presets for everything, drag pedals to reorder, and the board scrolls sideways.

## The pedalboard

<table>
  <tr>
    <td align="center" width="33%"><img src="docs/assets/screens/pedals/fuzz.png" height="250" alt="Fuzz pedal"><br><b>Fuzz</b><br><sub>Funky transistor fuzz-wah. A blob wobbles behind the FUZZ knob. Fuzz · Octave · Synth · Ring voices, Germanium / Silicon.</sub></td>
    <td align="center" width="33%"><img src="docs/assets/screens/pedals/phaser.png" height="250" alt="Phaser pedal"><br><b>Phaser</b><br><sub>Endless spiral phase, including barber-pole modes. The spiral spins at the rate.</sub></td>
    <td align="center" width="33%"><img src="docs/assets/screens/pedals/octave.png" height="250" alt="Octave pedal"><br><b>Octave</b><br><sub>Polyphonic octave choir: Sub 2 · Sub 1 · Dry · Up organ faders over live sine waves.</sub></td>
  </tr>
  <tr>
    <td align="center"><img src="docs/assets/screens/pedals/distortion.png" height="250" alt="Distortion pedal"><br><b>Distortion</b><br><sub>Diode distortion: Silicon · Asym · LED · Germanium · Rail clipping. The teeth close with drive.</sub></td>
    <td align="center"><img src="docs/assets/screens/pedals/amp.png" height="250" alt="Amp head on a 4×12 cabinet"><br><b>Amp</b><br><sub>A head on a cab: 4 models (incl. Prism), sag, resonance, bright, five cabinets and a mic you drag across the cone.</sub></td>
    <td align="center"><img src="docs/assets/screens/pedals/reverb.png" height="250" alt="Reverb rack unit"><br><b>Reverb</b><br><sub>Shimmer reverb rack unit: Hall · Cathedral · Shimmer · Glacier and more, with freeze and intervals.</sub></td>
  </tr>
</table>

Plus **Ghost Bass**, guitar to bass, with Split · Twin · Fretless · Upright · Synth · Fuzz voices. Each pedal ships with presets, such as Fuzz *Octave Funk*, Octave *Choir Loft*, Amp *Plexi Crunch* and Reverb *Shimmer*.

<p align="center">
  <img src="docs/assets/screens/amp-reverb.png" width="100%" alt="The board scrolled to the amp and reverb: the amp head on a 4×12 cabinet with the microphone at the edge of a cone.">
</p>

**The amp** has Gain, Bass, Mid, Treble, Presence and Master, plus sag, resonance and bright. Pick a cabinet (DI, 1×12, 2×12, 4×12, 4×10), then drag the microphone across the speaker cone: centre is bright, edge is dark.

## Multitrack timeline

<p align="center">
  <img src="docs/assets/screens/timeline.png" width="100%" alt="The timeline open below the scaled pedalboard, with three layered takes on Rhythm L, Lead and Rhythm R tracks, panned left, centre and right.">
</p>

The timeline slides up from the bottom and the pedalboard springs and scales to fit. Record takes while the other tracks play, and layer them as you go.

- Slide clips, trim their edges, cut with <kbd>Alt</kbd>-click or <kbd>S</kbd> at the playhead, delete with <kbd>Del</kbd>
- Per-track pan, gain, mute, solo and arm
- Zoomable ruler
- Takes are saved as WAV in `~/Music/Prozess`

The **metronome** lives in the top bar with LED beats, tap tempo and volume, next to a CPU readout.

## String Sense + Synth <sub><sup>EXPERIMENTAL</sup></sub>

<p align="center">
  <img src="docs/assets/screens/strings-synth.png" width="100%" alt="The experimental drawer: String Sense showing a detected F4 on a fretboard view, and the synth panel with Tape Flutes selected.">
</p>

A drawer with polyphonic pitch and per-string detection, MIDI out on the virtual port **Prozess Guitar** (optional per-string channels) and calibration. A built-in synth with 20 presets and Analog, Organ, Tape and FM engines plays along with your guitar.

## Install

1. **Download** [`Prozess-macOS-arm64.dmg`](https://github.com/YigitSalihEmecen/PROZESS/releases/latest/download/Prozess-macOS-arm64.dmg) (or the [`.zip`](https://github.com/YigitSalihEmecen/PROZESS/releases/latest/download/Prozess-macOS-arm64.zip)).
2. **Drag** Prozess into Applications.
3. **Allow the first launch.** Prozess is ad-hoc signed but **not notarized by Apple**, so Gatekeeper blocks the first launch:
   - right-click the app → **Open**, or
   - on macOS 15 and later: System Settings → Privacy & Security → **Open Anyway**, or
   - in a terminal: `xattr -dr com.apple.quarantine /Applications/Prozess.app`
4. **Allow microphone access** when asked. That's how macOS lets apps read your audio interface.

> [!NOTE]
> Apple Silicon only for now, macOS 13 or later. Each release includes `SHA256SUMS.txt` for checking the download.

## Agents (MCP)

While it runs, Prozess serves [MCP](https://modelcontextprotocol.io) (JSON-RPC over HTTP) at `http://127.0.0.1:7777/mcp`, **localhost only**. AI agents can build chains, load presets and move knobs live, gliding with smooth ramps while you play.

```sh
claude mcp add --transport http prozess http://127.0.0.1:7777/mcp
```

This repo's `.mcp.json` connects Claude Code automatically when you work inside it. Then just ask:

> *Give me a glassy shimmer clean tone, then slowly bring in the octave choir.*

| Area | Tools |
| --- | --- |
| Chain | `get_state` `list_effect_types` `add_effect` `remove_effect` `move_effect` `set_chain` |
| Sound | `set_params` (relative values, `ramp_ms` glides) `set_enabled` `load_preset` `set_levels` |
| Instruments | `metronome` `synth` `strings` `audio_devices` |
| Recording | `recording`: list, start, stop, play, locate, add/delete track, set track pan/gain/mute/solo/arm, move/trim/split/delete clip |
| Window | `view`: open the timeline or drawer, resize, save a screenshot |

Slots are addressed by id, by type (`"reverb"`) or by `"#index"`; use `"synth"` for synth parameters.

## Build from source

Requires stable Rust on an Apple Silicon Mac.

```sh
./scripts/bundle.sh && open ~/Applications/Prozess.app   # build, bundle and sign
./scripts/package.sh                                     # dist/Prozess-macOS-arm64.dmg + .zip + SHA256SUMS.txt
cargo test --workspace                                   # DSP test suites
```

<details>
<summary>Local code signing</summary>

`bundle.sh` signs with a fixed designated requirement (`identifier "gg.prozess.app"`) so the microphone grant survives rebuilds. It also creates a local certificate in `~/Library/Keychains/prozess-signing.keychain-db`; once you mark it trusted for code signing, the script switches to it automatically:

```sh
security add-trusted-cert -r trustRoot -p codeSign -k ~/Library/Keychains/prozess-signing.keychain-db <(security find-certificate -c "Prozess Local Signing" -p ~/Library/Keychains/prozess-signing.keychain-db)
```

</details>

### Project layout

| Path | What's inside |
| --- | --- |
| `crates/core` | The `Effect` contract, DSP helpers, test utilities. See [`docs/DSP_GUIDE.md`](docs/DSP_GUIDE.md). |
| `crates/{fuzz,phaser,octave,distortion,bass,reverb,amp}` | One crate per pedal, plus the amp |
| `crates/strings` | Polyphonic pitch and per-string detector |
| `crates/synth` | The built-in synth |
| `app` | Audio engine (cpal / CoreAudio), MCP server, egui UI |

State lives in `~/Library/Application Support/Prozess/state.json`; takes are saved to `~/Music/Prozess`.

## Requirements

- Mac with Apple Silicon, macOS 13 Ventura or later
- An audio interface for your guitar
- To build: stable Rust toolchain

## License

[MIT](LICENSE) © 2026 Yigit Salih Emecen
