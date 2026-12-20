//! MCP server (Streamable HTTP, JSON responses) on 127.0.0.1 so agents can drive the rig live.

use crate::engine::{effect_info, Engine, Slot, EFFECTS};
use prozess_core::{ParamKind, ParamSpec};
use serde_json::{json, Map, Value};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;

pub const PORT: u16 = 7777;

const INSTRUCTIONS: &str = "Prozess is a live guitar processor running on this Mac. Signal flow: guitar input -> input gain/gate -> \
effect chain (pedals and amps, in order) -> master -> output, plus a synth played by the guitar through a real-time string/note \
detector. Call get_state first: it shows the chain with slot ids, every parameter's current value, range and unit. Address a slot by \
its numeric id, its effect type (e.g. \"reverb\"), or \"#index\". Use \"synth\" as the slot to change synth parameters. Values are \
in native units (dB, Hz, ms, 0..1); choice params accept the option name; toggles accept true/false. Use relative=true for \
'a bit more/less' requests and ramp_ms (e.g. 300-3000) for smooth, musical moves while the player is playing. Changes are audible \
immediately. Prefer presets as starting points, then tweak. The timeline is a multitrack recorder for layering: recording \
overdubs the processed signal into a new clip on the armed track (default: a fresh track) while the other tracks play from the \
playhead. Use the recording tool to list tracks/clips and arrange them (move/trim/split/delete clips; pan/gain/mute/solo/arm \
tracks). Timeline positions are in seconds; tracks and clips are addressed by their numeric ids.";

pub fn serve(engine: Arc<Engine>) -> Option<u16> {
    let (server, port) = (PORT..PORT + 10).find_map(|p| tiny_http::Server::http(("127.0.0.1", p)).ok().map(|s| (s, p)))?;
    std::thread::Builder::new()
        .name("mcp".into())
        .spawn(move || {
            for mut req in server.incoming_requests() {
                let origin_ok = req
                    .headers()
                    .iter()
                    .find(|h| h.field.equiv("Origin"))
                    .map(|h| {
                        let o = h.value.as_str();
                        o.starts_with("http://localhost") || o.starts_with("http://127.0.0.1") || o == "null"
                    })
                    .unwrap_or(true);
                if !origin_ok {
                    let _ = req.respond(tiny_http::Response::empty(403));
                    continue;
                }
                if *req.method() != tiny_http::Method::Post {
                    let _ = req.respond(tiny_http::Response::empty(405).with_header(header("Allow", "POST")));
                    continue;
                }
                let mut body = String::new();
                if req.as_reader().read_to_string(&mut body).is_err() {
                    let _ = req.respond(tiny_http::Response::empty(400));
                    continue;
                }
                let reply = match serde_json::from_str::<Value>(&body) {
                    Ok(Value::Array(items)) => {
                        let out: Vec<Value> = items.into_iter().filter_map(|m| handle(&engine, m)).collect();
                        if out.is_empty() { None } else { Some(Value::Array(out)) }
                    }
                    Ok(m) => handle(&engine, m),
                    Err(e) => Some(json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":e.to_string()}})),
                };
                let _ = match reply {
                    Some(v) => req.respond(
                        tiny_http::Response::from_string(v.to_string()).with_header(header("Content-Type", "application/json")),
                    ),
                    None => req.respond(tiny_http::Response::empty(202)),
                };
            }
        })
        .ok()?;
    Some(port)
}

fn header(k: &str, v: &str) -> tiny_http::Header {
    tiny_http::Header::from_bytes(k.as_bytes(), v.as_bytes()).unwrap()
}

fn handle(engine: &Engine, msg: Value) -> Option<Value> {
    let id = msg.get("id").cloned()?;
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": params.get("protocolVersion").and_then(Value::as_str).unwrap_or("2025-06-18"),
            "capabilities": {"tools": {"listChanged": false}},
            "serverInfo": {"name": "prozess", "version": env!("CARGO_PKG_VERSION")},
            "instructions": INSTRUCTIONS,
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools()})),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let (text, is_error) = match call(engine, name, &args) {
                Ok(v) => (v.to_string(), false),
                Err(e) => (e, true),
            };
            Ok(json!({"content": [{"type": "text", "text": text}], "isError": is_error}))
        }
        _ => Err(json!({"code": -32601, "message": format!("method not found: {method}")})),
    };
    Some(match result {
        Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
        Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": e}),
    })
}

fn tool(name: &str, description: &str, props: Value, required: &[&str]) -> Value {
    json!({"name": name, "description": description, "inputSchema": {"type": "object", "properties": props, "required": required}})
}

fn tools() -> Vec<Value> {
    let slot = json!({"type": "string", "description": "Slot id, effect type (e.g. \"reverb\"), \"#index\", or \"synth\""});
    let types: Vec<&str> = EFFECTS.iter().map(|i| i.id).collect();
    vec![
        tool("view", "Change what the window shows and/or save a screenshot of it (PNG, full retina resolution) to an absolute path ending in .png.", json!({
            "timeline": {"type": "boolean"},
            "drawer": {"type": "boolean", "description": "Strings + synth drawer"},
            "screenshot": {"type": "string"},
            "size": {"type": "array", "items": {"type": "number"}, "description": "Window inner size [width, height] in points"}
        }), &[]),
        tool("get_state", "Full live snapshot: audio devices, levels, effect chain with every parameter (value, range, unit, options), synth, metronome, string detector and recorder.", json!({}), &[]),
        tool("list_effect_types", "Catalog of available pedals and amps with descriptions, parameters and presets, plus synth presets. Read descriptions to map musical language to knobs.", json!({}), &[]),
        tool("add_effect", "Insert a pedal or amp into the chain. Pedals default to before the amp, reverb to the end. Returns the new slot id.", json!({
            "type": {"type": "string", "enum": types},
            "position": {"type": "integer", "description": "0-based index in the chain (optional)"},
            "preset": {"type": "string", "description": "Preset name to start from (optional)"}
        }), &["type"]),
        tool("remove_effect", "Remove a slot from the chain.", json!({"slot": slot}), &["slot"]),
        tool("move_effect", "Move a slot to a new 0-based position in the chain.", json!({"slot": slot, "position": {"type": "integer"}}), &["slot", "position"]),
        tool("set_params", "Set one or more parameters on a slot (or the synth). Values in native units; choice params take option names; toggles take true/false. relative=true adds to the current values. ramp_ms glides smoothly.", json!({
            "slot": slot,
            "params": {"type": "object", "description": "Map of param id -> value, e.g. {\"mix\": 0.4, \"decay\": 6}", "additionalProperties": true},
            "relative": {"type": "boolean"},
            "ramp_ms": {"type": "number"}
        }), &["slot", "params"]),
        tool("set_enabled", "Turn a pedal/amp on (engaged) or off (bypassed). Crossfades smoothly.", json!({"slot": slot, "on": {"type": "boolean"}}), &["slot", "on"]),
        tool("load_preset", "Load a named preset on a slot or on the synth (slot \"synth\").", json!({"slot": slot, "preset": {"type": "string"}, "ramp_ms": {"type": "number"}}), &["slot", "preset"]),
        tool("set_chain", "Replace the entire chain in one go, e.g. to build a complete tone. Each item: {type, preset?, params?, on?}.", json!({
            "chain": {"type": "array", "items": {"type": "object", "properties": {
                "type": {"type": "string", "enum": types}, "preset": {"type": "string"},
                "params": {"type": "object", "additionalProperties": true}, "on": {"type": "boolean"}
            }, "required": ["type"]}}
        }), &["chain"]),
        tool("set_levels", "Global levels: input gain (dB, -24..24), master volume (dB, -60..12), noise gate threshold (dB, -100 = off .. -30), guitar level in the mix (0..1), monitoring on/off. relative=true adds. ramp not needed: these are smoothed.", json!({
            "input_gain_db": {"type": "number"}, "master_db": {"type": "number"}, "gate_db": {"type": "number"},
            "guitar_level": {"type": "number"}, "monitor": {"type": "boolean"}, "relative": {"type": "boolean"}
        }), &[]),
        tool("metronome", "Control the metronome.", json!({
            "on": {"type": "boolean"}, "bpm": {"type": "number"}, "beats": {"type": "integer", "description": "Beats per bar (accent on 1)"},
            "volume": {"type": "number", "description": "0..1"}
        }), &[]),
        tool("synth", "Synth played by the guitar via the string/note detector. on, level (0..1), preset, through_fx (true = synth runs through the pedal chain, false = parallel). Use set_params with slot \"synth\" for its parameters.", json!({
            "on": {"type": "boolean"}, "level": {"type": "number"}, "preset": {"type": "string"}, "through_fx": {"type": "boolean"}
        }), &[]),
        tool("audio_devices", "List audio devices, or select input/output by name and the input channel (\"auto\" follows the loudest channel, or 1-based number).", json!({
            "input": {"type": "string"}, "output": {"type": "string"}, "input_channel": {"type": ["string", "integer"]}
        }), &[]),
        tool("recording", "Multitrack timeline. list: tracks, clips, playhead. start: record onto the armed track (or a new one) from the playhead while the others play. stop: stop recording and playback. play: play all tracks from the playhead (optional seconds to locate first). stop_playback. locate: move the playhead to seconds. add_track. delete_track (track). set_track (track + any of name, pan -1..1, gain_db, mute, solo, arm; arm=false arms 'new track'). move_clip (clip, start). trim_clip (clip, start and/or end = new edge positions on the timeline). split_clip (clip, at; default the playhead). delete_clip (clip). Times in seconds. Every take is also saved as WAV in ~/Music/Prozess.", json!({
            "action": {"type": "string", "enum": ["list", "start", "stop", "play", "stop_playback", "locate", "add_track", "delete_track", "set_track", "move_clip", "trim_clip", "split_clip", "delete_clip"]},
            "track": {"type": "integer"}, "clip": {"type": "integer"}, "seconds": {"type": "number"},
            "start": {"type": "number"}, "end": {"type": "number"}, "at": {"type": "number"},
            "name": {"type": "string"}, "pan": {"type": "number"}, "gain_db": {"type": "number"},
            "mute": {"type": "boolean"}, "solo": {"type": "boolean"}, "arm": {"type": "boolean"}
        }), &["action"]),
        tool("strings", "String/note detector and guitar-to-MIDI. action: state (current note, string, confidence) | calibrate (learn a string from the next clean notes; string 1 = high e .. 6 = low E). Also toggles detector, midi output (virtual port 'Prozess Guitar') and per-string MIDI channels.", json!({
            "action": {"type": "string", "enum": ["state", "calibrate"]}, "string": {"type": "integer"},
            "detector": {"type": "boolean"}, "midi": {"type": "boolean"}, "per_string_channels": {"type": "boolean"}
        }), &[]),
    ]
}

fn arg_str<'a>(a: &'a Value, k: &str) -> Option<&'a str> {
    a.get(k).and_then(Value::as_str)
}
fn arg_f32(a: &Value, k: &str) -> Option<f32> {
    a.get(k).and_then(Value::as_f64).map(|v| v as f32)
}
fn arg_bool(a: &Value, k: &str) -> Option<bool> {
    a.get(k).and_then(Value::as_bool)
}

fn param_json(spec: &ParamSpec, v: f32) -> Value {
    let r = |x: f32| ((x as f64) * 10000.0).round() / 10000.0;
    let mut m = json!({"id": spec.id, "name": spec.name, "value": r(v), "display": spec.format(v), "min": r(spec.min), "max": r(spec.max), "default": r(spec.default)});
    if !spec.unit.is_empty() {
        m["unit"] = json!(spec.unit);
    }
    match spec.kind {
        ParamKind::Choice(opts) => m["options"] = json!(opts),
        ParamKind::Toggle => m["toggle"] = json!(true),
        ParamKind::Continuous => {}
    }
    m
}

fn slot_json(i: usize, s: &Slot) -> Value {
    json!({
        "slot": s.id, "index": i, "type": s.info.id, "name": s.info.name,
        "category": format!("{:?}", s.info.category).to_lowercase(),
        "on": !s.bypass.load(Relaxed),
        "preset": *s.preset.lock().unwrap(),
        "params": s.info.params.iter().enumerate().map(|(k, p)| param_json(p, s.params.get(k))).collect::<Vec<_>>(),
    })
}

fn state(e: &Engine) -> Value {
    let sh = &e.shared;
    let io = e.io.lock().unwrap().clone();
    let st = e.strings.lock().unwrap().clone();
    json!({
        "audio": {
            "input": io.input.as_ref().map(|d| &d.name), "output": io.output.as_ref().map(|d| &d.name),
            "input_channel": match sh.input_channel.load(Relaxed) { c if c < 0 => json!(format!("auto (using {})", sh.active_channel.load(Relaxed) + 1)), c => json!(c + 1) },
            "sample_rate": io.sample_rate, "buffer": io.buffer, "error": io.error,
            "cpu_load": sh.cpu.get(), "xruns": sh.xruns.load(Relaxed),
        },
        "levels": {
            "input_gain_db": sh.input_gain_db.get(), "master_db": sh.master_db.get(), "gate_db": sh.gate_db.get(),
            "guitar_level": sh.guitar_level.get(), "monitor": sh.monitor.load(Relaxed),
        },
        "chain": e.chain().iter().enumerate().map(|(i, s)| slot_json(i, s)).collect::<Vec<_>>(),
        "synth": {
            "on": sh.synth_on.load(Relaxed), "level": sh.synth_level.get(), "through_fx": sh.synth_through_fx.load(Relaxed),
            "preset": e.synth_preset(),
            "params": sh.synth_params.specs.iter().enumerate().map(|(k, p)| param_json(p, sh.synth_params.get(k))).collect::<Vec<_>>(),
        },
        "metronome": {"on": sh.metro_on.load(Relaxed), "bpm": sh.metro_bpm.get(), "beats": sh.metro_beats.load(Relaxed), "volume": sh.metro_volume.get()},
        "strings": strings_json(e, &st),
        "recorder": recorder_json(e),
    })
}

fn recorder_json(e: &Engine) -> Value {
    let sh = &e.shared;
    let sr = sh.sample_rate.load(Relaxed).max(1) as f64;
    let s = |f: u64| (f as f64 / sr * 1000.0).round() / 1000.0;
    let rec = e.recorder.lock().unwrap();
    json!({
        "recording": sh.recording.load(Relaxed), "playing": sh.playing.load(Relaxed),
        "playhead": s(sh.play_pos.load(Relaxed)), "end": s(rec.end()),
        "armed_track": rec.armed,
        "tracks": rec.tracks.iter().map(|t| json!({
            "id": t.id, "name": t.name, "pan": t.pan, "gain_db": t.gain_db, "mute": t.mute, "solo": t.solo,
            "armed": rec.armed == Some(t.id),
            "clips": t.clips.iter().map(|c| json!({
                "id": c.id, "take": c.src.name, "file": c.src.path,
                "start": s(c.start), "end": s(c.end()), "length": s(c.len), "offset": s(c.offset),
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

fn recording(e: &Engine, a: &Value) -> Result<Value, String> {
    let sh = &e.shared;
    let sr = sh.sample_rate.load(Relaxed).max(1) as f64;
    let frames = |k: &str| a.get(k).and_then(Value::as_f64).map(|v| (v.max(0.0) * sr) as i64);
    let id = |k: &str| a.get(k).and_then(Value::as_u64).map(|v| v as u32).ok_or(format!("missing '{k}' id"));
    let action = arg_str(a, "action").ok_or("missing 'action'")?;
    match action {
        "list" => {}
        "start" => e.record(true),
        "stop" => e.record(false),
        "play" => {
            if sh.recording.load(Relaxed) {
                e.record(false);
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
            if let Some(f) = frames("seconds") {
                e.locate(f as u64);
            }
            e.play(true);
        }
        "stop_playback" => e.play(false),
        "locate" => e.locate(frames("seconds").ok_or("locate needs 'seconds'")? as u64),
        "add_track" => {
            let t = e.edit(|r| r.add_track());
            return Ok(json!({"track": t, "recorder": recorder_json(e)}));
        }
        "delete_track" => {
            let t = id("track")?;
            if !e.edit(|r| r.delete_track(t)) {
                return Err(format!("no track {t}"));
            }
        }
        "set_track" => {
            let t = id("track")?;
            e.edit(|r| {
                if let Some(v) = arg_bool(a, "arm") {
                    r.armed = if v { Some(t) } else { None };
                }
                let tr = r.track_mut(t).ok_or(format!("no track {t}"))?;
                if let Some(v) = arg_str(a, "name") {
                    tr.name = v.into();
                }
                if let Some(v) = arg_f32(a, "pan") {
                    tr.pan = v.clamp(-1.0, 1.0);
                }
                if let Some(v) = arg_f32(a, "gain_db") {
                    tr.gain_db = v.clamp(-60.0, 12.0);
                }
                if let Some(v) = arg_bool(a, "mute") {
                    tr.mute = v;
                }
                if let Some(v) = arg_bool(a, "solo") {
                    tr.solo = v;
                }
                Ok::<_, String>(())
            })?;
        }
        "move_clip" | "trim_clip" => {
            let c = id("clip")?;
            let (start, end) = (frames("start"), frames("end"));
            if start.is_none() && end.is_none() {
                return Err("give 'start' and/or 'end' in seconds".into());
            }
            e.edit(|r| {
                let clip = r.clip_mut(c).ok_or(format!("no clip {c}"))?;
                if action == "move_clip" {
                    clip.slide(start.ok_or("move_clip needs 'start'")?);
                } else {
                    if let Some(v) = start {
                        clip.trim_start(v);
                    }
                    if let Some(v) = end {
                        clip.trim_end(v);
                    }
                }
                Ok::<_, String>(())
            })?;
        }
        "split_clip" => {
            let c = id("clip")?;
            let at = frames("at").map(|f| f as u64).unwrap_or_else(|| sh.play_pos.load(Relaxed));
            let new = e.edit(|r| r.split_clip(c, at)).ok_or("can't split there (outside the clip or too close to an edge)")?;
            return Ok(json!({"new_clip": new, "recorder": recorder_json(e)}));
        }
        "delete_clip" => {
            let c = id("clip")?;
            if !e.edit(|r| r.delete_clip(c)) {
                return Err(format!("no clip {c}"));
            }
        }
        _ => return Err(format!("unknown action '{action}'")),
    }
    Ok(recorder_json(e))
}

fn strings_json(e: &Engine, st: &crate::engine::StringsUi) -> Value {
    let s = &st.state;
    json!({
        "detector": e.shared.detector_on.load(Relaxed),
        "active": s.active, "freq": s.freq, "note": s.note, "note_name": crate::ui::note_name(s.note.round() as i32),
        "string": s.string.map(|x| 6 - x as i32), "string_note": s.string.map(|x| ["E", "A", "D", "G", "B", "e"][x as usize % 6]),
        "confidence": s.confidence, "midi_port": if st.midi_ok { "Prozess Guitar" } else { "unavailable" },
        "midi": e.shared.midi_on.load(Relaxed), "per_string_channels": e.shared.midi_per_string.load(Relaxed),
    })
}

fn resolve_slot(e: &Engine, a: &Value) -> Result<Option<u32>, String> {
    let s = match a.get("slot") {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(s)) => s.clone(),
        _ => return Err("missing 'slot'".into()),
    };
    if s.eq_ignore_ascii_case("synth") {
        Ok(None)
    } else {
        e.resolve(&s).map(Some)
    }
}

fn value_for(spec: &ParamSpec, v: &Value) -> Result<f32, String> {
    match v {
        Value::Number(n) => Ok(n.as_f64().unwrap_or(0.0) as f32),
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::String(s) => {
            if let ParamKind::Choice(opts) = spec.kind {
                if let Some(i) = opts.iter().position(|o| o.eq_ignore_ascii_case(s)) {
                    return Ok(i as f32);
                }
                return Err(format!("{}: '{s}' is not one of {}", spec.id, opts.join(", ")));
            }
            match s.to_ascii_lowercase().as_str() {
                "on" | "true" => Ok(1.0),
                "off" | "false" => Ok(0.0),
                _ => s.trim_end_matches(|c: char| c.is_alphabetic() || c == '%' || c == ' ').parse().map_err(|_| format!("{}: cannot parse '{s}'", spec.id)),
            }
        }
        _ => Err(format!("{}: unsupported value", spec.id)),
    }
}

fn apply_params(e: &Engine, slot: Option<u32>, params: &Map<String, Value>, relative: bool, ramp: f32) -> Result<Value, String> {
    let specs = match slot {
        Some(id) => e.slot(id).ok_or("no such slot")?.info.params,
        None => prozess_synth::PARAMS,
    };
    let mut out = Map::new();
    for (k, v) in params {
        let i = specs
            .iter()
            .position(|p| p.id.eq_ignore_ascii_case(k) || p.name.eq_ignore_ascii_case(k))
            .ok_or_else(|| format!("no param '{k}'; available: {}", specs.iter().map(|p| p.id).collect::<Vec<_>>().join(", ")))?;
        let spec = &specs[i];
        let mut val = value_for(spec, v)?;
        if relative {
            let cur = match slot {
                Some(id) => e.slot(id).unwrap().params.get(i),
                None => e.shared.synth_params.get(i),
            };
            val += cur;
        }
        let set = e.set_param(slot, spec.id, val, ramp)?;
        out.insert(spec.id.into(), json!(spec.format(set)));
    }
    Ok(Value::Object(out))
}

fn call(e: &Engine, name: &str, a: &Value) -> Result<Value, String> {
    let sh = &e.shared;
    match name {
        "get_state" => Ok(state(e)),
        "list_effect_types" => Ok(json!({
            "effects": EFFECTS.iter().map(|i| json!({
                "type": i.id, "name": i.name, "category": format!("{:?}", i.category).to_lowercase(),
                "tagline": i.tagline, "description": i.description,
                "params": i.params.iter().map(|p| param_json(p, p.default)).collect::<Vec<_>>(),
                "presets": i.presets.iter().map(|p| p.name).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "synth_presets": prozess_synth::PRESETS.iter().map(|p| p.name).collect::<Vec<_>>(),
            "synth_description": prozess_synth::DESCRIPTION,
        })),
        "add_effect" => {
            let kind = arg_str(a, "type").ok_or("missing 'type'")?;
            let pos = a.get("position").and_then(Value::as_u64).map(|p| p as usize);
            let id = e.add_effect(kind, pos, arg_str(a, "preset"))?;
            if let Some(on) = a.get("on").and_then(Value::as_bool) {
                e.set_bypass(id, !on)?;
            }
            let chain = e.chain();
            let i = chain.iter().position(|s| s.id == id).unwrap_or(0);
            Ok(slot_json(i, &chain[i]))
        }
        "remove_effect" => {
            let id = resolve_slot(e, a)?.ok_or("cannot remove the synth; use synth {on:false}")?;
            e.remove_effect(id)?;
            Ok(json!({"removed": id}))
        }
        "move_effect" => {
            let id = resolve_slot(e, a)?.ok_or("the synth is not in the chain")?;
            let to = a.get("position").and_then(Value::as_u64).ok_or("missing 'position'")? as usize;
            e.move_effect(id, to)?;
            Ok(json!({"chain": e.chain().iter().map(|s| format!("{}:{}", s.id, s.info.id)).collect::<Vec<_>>()}))
        }
        "set_params" => {
            let slot = resolve_slot(e, a)?;
            let params = a.get("params").and_then(Value::as_object).ok_or("missing 'params' object")?;
            apply_params(e, slot, params, arg_bool(a, "relative").unwrap_or(false), arg_f32(a, "ramp_ms").unwrap_or(0.0))
        }
        "set_enabled" => {
            let id = resolve_slot(e, a)?.ok_or("use the synth tool to turn the synth on/off")?;
            let on = arg_bool(a, "on").ok_or("missing 'on'")?;
            e.set_bypass(id, !on)?;
            Ok(json!({"slot": id, "on": on}))
        }
        "load_preset" => {
            let slot = resolve_slot(e, a)?;
            let p = arg_str(a, "preset").ok_or("missing 'preset'")?;
            e.load_preset(slot, p, arg_f32(a, "ramp_ms").unwrap_or(0.0))?;
            Ok(json!({"ok": true, "preset": p}))
        }
        "set_chain" => {
            let items = a.get("chain").and_then(Value::as_array).ok_or("missing 'chain' array")?;
            for it in items {
                let t = arg_str(it, "type").ok_or("chain item missing 'type'")?;
                effect_info(t).ok_or_else(|| format!("unknown effect type '{t}'"))?;
            }
            for s in e.chain() {
                e.remove_effect(s.id)?;
            }
            for (i, it) in items.iter().enumerate() {
                let id = e.add_effect(arg_str(it, "type").unwrap(), Some(i), arg_str(it, "preset"))?;
                if let Some(p) = it.get("params").and_then(Value::as_object) {
                    apply_params(e, Some(id), p, false, 0.0)?;
                }
                if let Some(on) = arg_bool(it, "on") {
                    e.set_bypass(id, !on)?;
                }
            }
            Ok(json!({"chain": e.chain().iter().enumerate().map(|(i, s)| slot_json(i, s)).collect::<Vec<_>>()}))
        }
        "set_levels" => {
            let rel = arg_bool(a, "relative").unwrap_or(false);
            let upd = |k: &str, cell: &crate::engine::AtomicF32, lo: f32, hi: f32| {
                if let Some(v) = arg_f32(a, k) {
                    cell.set((if rel { cell.get() + v } else { v }).clamp(lo, hi));
                }
            };
            upd("input_gain_db", &sh.input_gain_db, -24.0, 24.0);
            upd("master_db", &sh.master_db, -60.0, 12.0);
            upd("gate_db", &sh.gate_db, -100.0, -30.0);
            upd("guitar_level", &sh.guitar_level, 0.0, 1.0);
            if let Some(m) = arg_bool(a, "monitor") {
                sh.monitor.store(m, Relaxed);
            }
            e.touch();
            Ok(state(e)["levels"].clone())
        }
        "metronome" => {
            if let Some(v) = arg_bool(a, "on") {
                sh.metro_on.store(v, Relaxed);
            }
            if let Some(v) = arg_f32(a, "bpm") {
                sh.metro_bpm.set(v.clamp(20.0, 400.0));
            }
            if let Some(v) = a.get("beats").and_then(Value::as_u64) {
                sh.metro_beats.store((v as u32).clamp(1, 16), Relaxed);
            }
            if let Some(v) = arg_f32(a, "volume") {
                sh.metro_volume.set(v.clamp(0.0, 1.0));
            }
            e.touch();
            Ok(state(e)["metronome"].clone())
        }
        "synth" => {
            if let Some(p) = arg_str(a, "preset") {
                e.load_preset(None, p, 0.0)?;
            }
            if let Some(v) = arg_bool(a, "on") {
                sh.synth_on.store(v, Relaxed);
            }
            if let Some(v) = arg_f32(a, "level") {
                sh.synth_level.set(v.clamp(0.0, 1.0));
            }
            if let Some(v) = arg_bool(a, "through_fx") {
                sh.synth_through_fx.store(v, Relaxed);
            }
            e.touch();
            let s = state(e);
            Ok(json!({"on": s["synth"]["on"], "level": s["synth"]["level"], "preset": s["synth"]["preset"], "through_fx": s["synth"]["through_fx"]}))
        }
        "audio_devices" => {
            match a.get("input_channel") {
                Some(Value::String(s)) if s.eq_ignore_ascii_case("auto") => sh.input_channel.store(-1, Relaxed),
                Some(v) => {
                    let n = v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).ok_or("input_channel must be 'auto' or a number")?;
                    sh.input_channel.store((n as i32 - 1).max(0), Relaxed);
                }
                None => {}
            }
            let (i, o) = (arg_str(a, "input").map(String::from), arg_str(a, "output").map(String::from));
            if i.is_some() || o.is_some() {
                let io = e.io.lock().unwrap().clone();
                let find = |want: &str, list: &[crate::engine::DeviceInfo]| {
                    list.iter().find(|d| d.name.eq_ignore_ascii_case(want)).or_else(|| list.iter().find(|d| d.name.to_lowercase().contains(&want.to_lowercase()))).map(|d| d.name.clone())
                };
                let i = i.map(|w| find(&w, &io.inputs).ok_or(format!("no input device matching '{w}'"))).transpose()?;
                let o = o.map(|w| find(&w, &io.outputs).ok_or(format!("no output device matching '{w}'"))).transpose()?;
                e.set_devices(i, o);
                std::thread::sleep(std::time::Duration::from_millis(400));
            }
            e.touch();
            let io = e.io.lock().unwrap().clone();
            Ok(json!({
                "inputs": io.inputs.iter().map(|d| json!({"name": d.name, "channels": d.channels})).collect::<Vec<_>>(),
                "outputs": io.outputs.iter().map(|d| json!({"name": d.name, "channels": d.channels})).collect::<Vec<_>>(),
                "current": state(e)["audio"],
            }))
        }
        "view" => {
            let screenshot = a.get("screenshot").and_then(|v| v.as_str()).map(String::from);
            if screenshot.as_deref().is_some_and(|p| !p.starts_with('/') || !p.ends_with(".png")) {
                return Err("screenshot must be an absolute path ending in .png".into());
            }
            let shot = screenshot.is_some();
            let size = a.get("size").and_then(|v| v.as_array()).and_then(|v| Some([v.first()?.as_f64()? as f32, v.get(1)?.as_f64()? as f32]));
            e.view(crate::engine::ViewReq { screenshot, timeline: arg_bool(a, "timeline"), drawer: arg_bool(a, "drawer"), size });
            std::thread::sleep(std::time::Duration::from_millis(if shot { 900 } else { 600 }));
            Ok(json!({"ok": true}))
        }
        "recording" => recording(e, a),
        "strings" => {
            if let Some(v) = arg_bool(a, "detector") {
                sh.detector_on.store(v, Relaxed);
            }
            if let Some(v) = arg_bool(a, "midi") {
                sh.midi_on.store(v, Relaxed);
            }
            if let Some(v) = arg_bool(a, "per_string_channels") {
                sh.midi_per_string.store(v, Relaxed);
            }
            if arg_str(a, "action") == Some("calibrate") {
                let s = a.get("string").and_then(Value::as_u64).ok_or("calibrate needs 'string' (1 = high e .. 6 = low E)")?;
                if !(1..=6).contains(&s) {
                    return Err("string must be 1..6".into());
                }
                e.calibrate(6 - s as u8);
            }
            e.touch();
            let st = e.strings.lock().unwrap().clone();
            Ok(strings_json(e, &st))
        }
        _ => Err(format!("unknown tool '{name}'")),
    }
}
