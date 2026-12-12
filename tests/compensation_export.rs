use bp::arp::{Arp, Articulation};
use bp::audio::Tail;
use bp::core::Params as CoreParams;
use bp::factory::PRESETS;
use bp::fx::params::{Freak, FreakSlope};
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};
use bp::json;
use bp::project::{Clip, Note, Preset, Project, Row, TICKS_PER_BEAT, Timing, Track, VELOCITY};
use bp::wav::Wave;
use std::sync::Arc;
use support::{SAMPLE_RATE, SILENT, beat_frame, core_layer, midi};

const NAME: &str = "clicks";
const CLICK: i16 = 8_192;
const LEVEL: f32 = 0.25;
const WITHIN: f32 = 1e-4;
const QUANTIZED: f32 = 1e-6;
const HEADER: usize = 68;
const BYTES_PER_FRAME: usize = 6;
const SCALE: f32 = 8_388_608.0;
const EARLY: usize = 1_000;
const BEFORE_END: usize = 100;
const SPAN_BEATS: i32 = 2;
const CLIP_BEATS: i32 = 4;
const WAVE_BEATS: usize = 4;
const LIN: usize = 431;
const POLISH: usize = 976;
const POLISH_LOOKAHEAD_MS: f64 = 2.4;
const TAIL_AT_LEAST: usize = 48_000;
const CORE_LEVEL: f64 = 0.25;
const NOTE_BEAT: f32 = 1.0;
const EFFECTS: &str = "Effects/";
const EXPORT_BLOCK: usize = 4096;
const PRESET_CLICK: usize = 6_000;
const PRESET_SPAN: i32 = TICKS_PER_BEAT / 2;
const RESPONSE: usize = 4096;
const PRESET_WITHIN: f32 = 1e-4;
const ALIGNED: f32 = 0.1;

fn utility(ms: f64) -> Row {
    let mut slot = Slot::new(Kind::Utility);
    if let Params::Utility(p) = &mut slot.params {
        p.limit = true;
        p.hard = false;
        p.ceiling_db = 0.0;
        p.lookahead_ms = ms;
    }
    Row::Effect(slot)
}

fn linear_crossover() -> Row {
    Row::Effect(Slot { params: Params::Freak(Freak { slope: FreakSlope::Linear, oversample: false, ..Freak::DEFAULT }), ..Slot::new(Kind::Freak) })
}

fn clicks(at: &[usize]) -> Arc<Wave> {
    let mut pcm = vec![0i16; beat_frame(WAVE_BEATS)];
    for &frame in at {
        pcm[frame] = CLICK;
    }
    Arc::new(Wave::sound(String::from(NAME), SAMPLE_RATE, 1, pcm))
}

fn audio_track(rack: Vec<Row>) -> Track {
    let mut track = Track::audio();
    track.clips.push(Clip::audio(0, CLIP_BEATS * TICKS_PER_BEAT, String::from(NAME), String::from(NAME)));
    track.rack = rack;
    track
}

fn project(tracks: Vec<Track>) -> Project {
    let mut project = Project::new();
    project.tracks = tracks;
    project
}

fn left(wav: &[u8]) -> Vec<f32> {
    wav[HEADER..].as_chunks::<BYTES_PER_FRAME>().0.iter().map(|frame| (i32::from_le_bytes([0, frame[0], frame[1], frame[2]]) >> 8) as f32 / SCALE).collect()
}

fn export(project: &Project, waves: &[Arc<Wave>], span: (i32, i32), tail: Tail) -> Vec<f32> {
    left(&support::bounce(project, waves, span, tail).expect("wanted the project to export"))
}

fn song_span() -> (i32, i32) {
    (0, SPAN_BEATS * TICKS_PER_BEAT)
}

fn stray(out: &[f32], clicks: &[usize]) -> Option<(usize, f32)> {
    out.iter().enumerate().find(|(frame, sample)| !clicks.contains(frame) && sample.abs() > SILENT).map(|(frame, &sample)| (frame, sample))
}

fn first_sound(out: &[f32]) -> Option<usize> {
    out.iter().position(|sample| sample.abs() > SILENT)
}

fn worst_delta(a: &[f32], b: &[f32]) -> (usize, f32) {
    a.iter().zip(b).enumerate().map(|(frame, (x, y))| (frame, (x - y).abs())).fold((0, 0.0), |worst, candidate| if candidate.1 > worst.1 { candidate } else { worst })
}

fn song_clicks() -> (usize, Vec<usize>) {
    let song = beat_frame(SPAN_BEATS as usize);
    (song, vec![EARLY, beat_frame(1) + EARLY, song - BEFORE_END, song - 1])
}

#[test]
fn a_latent_track_exports_its_span_as_a_dry_one_does_and_rings_on_past_it() {
    let (song, at) = song_clicks();
    let waves = [clicks(&at)];
    let (dry, latent) = (project(vec![audio_track(Vec::new())]), project(vec![audio_track(vec![linear_crossover()])]));
    let outputs = [&dry, &latent].map(|project| Timing::of(project, SAMPLE_RATE).output);
    assert_eq!(outputs, [0, LIN], "wanted no output latency from a dry track and {LIN} behind the LIN Freak wire, got {outputs:?}");
    let dry = export(&dry, &waves, song_span(), Tail::Cut);
    assert_eq!(dry.len(), song, "wanted the dry export exactly {song} frames long, got {}", dry.len());
    for &frame in &at {
        assert!((dry[frame] - LEVEL).abs() <= WITHIN, "wanted the click at frame {frame} at {LEVEL} in the file, the span's final frame unfaded as live playback strikes it, got {}", dry[frame]);
    }
    let stray = stray(&dry, &at);
    assert_eq!(stray, None, "wanted nothing but the clicks in the dry export, got {stray:?}");
    let cut = export(&latent, &waves, song_span(), Tail::Cut);
    assert_eq!(cut.len(), song, "wanted the latent export exactly {song} frames long, got {}", cut.len());
    let (frame, delta) = worst_delta(&dry, &cut);
    assert!(delta <= QUANTIZED, "wanted the latent export to match the dry one within {QUANTIZED}, got a difference of {delta} at frame {frame}");
    let rings = export(&latent, &waves, song_span(), Tail::Rings);
    assert!(rings.len() >= song + TAIL_AT_LEAST, "wanted the rings export to run at least {TAIL_AT_LEAST} frames past the span's {song}, got {} frames", rings.len());
    let divergence = cut.iter().zip(&rings).position(|(a, b)| a.to_bits() != b.to_bits());
    assert_eq!(divergence, None, "wanted the rings export to hold the cut export's span sample for sample to its last frame, got a difference at frame {divergence:?}");
    let tail = first_sound(&rings[song..]).map(|frame| song + frame);
    assert_eq!(tail, None, "wanted the tail of a project of clicks silent, got sound at frame {tail:?}");
}

#[test]
fn a_span_starting_mid_song_keeps_the_click_at_n_minus_the_span_start() {
    let (song, at) = song_clicks();
    let waves = [clicks(&at)];
    let project = project(vec![audio_track(vec![linear_crossover()])]);
    let out = export(&project, &waves, (TICKS_PER_BEAT, TICKS_PER_BEAT + SPAN_BEATS * TICKS_PER_BEAT), Tail::Cut);
    assert_eq!(out.len(), song, "wanted the mid-song export exactly {song} frames long, got {}", out.len());
    let start = beat_frame(1);
    let expected = [EARLY, song - BEFORE_END - start, song - 1 - start];
    for frame in expected {
        assert!((out[frame] - LEVEL).abs() <= WITHIN, "wanted the click at song frame {} at file frame {frame} at {LEVEL}, got {}", frame + start, out[frame]);
    }
    let stray = stray(&out, &expected);
    assert_eq!(stray, None, "wanted nothing but the span's clicks in the mid-song export, got {stray:?}");
}

#[test]
fn a_core_note_through_a_976_sample_rack_exports_with_its_onset_on_the_beat() {
    let mut patch = CoreParams::DEFAULT;
    patch.amp.attack_ms = 1.0;
    patch.amp.release_ms = 1.0;
    let core = Row::Core(core_layer(CORE_LEVEL, patch));
    let mut dry = Track::blank();
    dry.rack = vec![midi(Arp::DEFAULT), core];
    dry.clips.push(Clip { start: 0, length: SPAN_BEATS * TICKS_PER_BEAT, label: String::new(), notes: vec![Note { pitch: 60, start: NOTE_BEAT, length: 1.0, velocity: VELOCITY, articulation: Articulation::PLAIN }], file: None });
    let mut latent = dry.clone();
    latent.rack = vec![midi(Arp::DEFAULT), core, linear_crossover(), linear_crossover(), utility(POLISH_LOOKAHEAD_MS)];
    let latent = project(vec![latent]);
    let output = Timing::of(&latent, SAMPLE_RATE).output;
    assert_eq!(output, POLISH, "wanted two LIN Freaks and a {POLISH_LOOKAHEAD_MS} ms Utility to report {POLISH}, got {output}");
    let dry_out = export(&project(vec![dry]), &[], song_span(), Tail::Cut);
    let latent_out = export(&latent, &[], song_span(), Tail::Cut);
    let beat = beat_frame(NOTE_BEAT as usize);
    let (dry_onset, latent_onset) = (first_sound(&dry_out), first_sound(&latent_out));
    assert!(dry_onset.is_some_and(|onset| onset.abs_diff(beat) <= 1), "wanted the dry Core's onset at frame {beat} within one frame, got {dry_onset:?}");
    assert!(latent_onset.is_some_and(|onset| onset.abs_diff(beat) <= 1), "wanted the onset through the {POLISH} sample rack at frame {beat} within one frame, got {latent_onset:?}");
    assert_eq!(latent_out.len(), dry_out.len(), "wanted both exports the same length, got {} and {}", latent_out.len(), dry_out.len());
    let (frame, delta) = worst_delta(&dry_out, &latent_out);
    assert!(delta <= QUANTIZED, "wanted the rack's export to equal the dry Core's within {QUANTIZED}, got a difference of {delta} at frame {frame}");
}

fn effect_rows(name: &str, text: &str) -> Vec<Row> {
    let preset = json::parse(text).and_then(|json| Preset::from_json(&json)).unwrap_or_else(|| panic!("wanted {name} to read as a preset"));
    match preset {
        Preset::Rack(sound) => {
            let mut track = Track::audio();
            track.take_sound(sound);
            track.rack
        }
        Preset::Row(row, chain, _) => std::iter::once(row).chain(chain).collect(),
        Preset::Chords(_) => panic!("wanted {name} to be a rack or a row"),
    }
}

fn through_effect(rows: &[Row], bpm: f64, frames: usize) -> Vec<f32> {
    let mut chain: Vec<(Slot, Effect)> = rows
        .iter()
        .filter_map(|row| match row {
            Row::Effect(slot) if !slot.bypass => Some((*slot, Effect::new(slot.kind(), SAMPLE_RATE, EXPORT_BLOCK))),
            _ => None,
        })
        .collect();
    for (_, unit) in &mut chain {
        unit.restart();
    }
    let frames_per_beat = SAMPLE_RATE * 60.0 / bpm;
    let mut out = Vec::with_capacity(frames + EXPORT_BLOCK);
    let (mut l, mut r) = (vec![0.0f32; EXPORT_BLOCK], vec![0.0f32; EXPORT_BLOCK]);
    while out.len() < frames {
        let start = out.len();
        l.fill(0.0);
        r.fill(0.0);
        if (start..start + EXPORT_BLOCK).contains(&PRESET_CLICK) {
            l[PRESET_CLICK - start] = LEVEL;
            r[PRESET_CLICK - start] = LEVEL;
        }
        let clock = Clock { sample_rate: SAMPLE_RATE, bpm, beat: Some(Beat { anchor: 0.0, since: start as i64, frames_per_beat }) };
        for (slot, unit) in &mut chain {
            unit.process(&mut l, &mut r, slot, &clock);
        }
        out.extend_from_slice(&l);
    }
    out
}

#[test]
fn every_effects_preset_exports_as_its_rows_run_through_effect_shifted_by_the_reported_latency() {
    let waves = [clicks(&[PRESET_CLICK])];
    let response = PRESET_CLICK..PRESET_CLICK + RESPONSE;
    let mut unlike = Vec::new();
    let mut latent = 0;
    for (name, text) in PRESETS.iter().filter(|(name, _)| name.starts_with(EFFECTS)) {
        let rows = effect_rows(name, text);
        let summed: usize = rows.iter().map(|row| row.latency(SAMPLE_RATE)).sum();
        let project = project(vec![audio_track(rows.clone())]);
        let latency = Timing::of(&project, SAMPLE_RATE).output;
        assert_eq!(latency, summed, "wanted {name}'s plan to report the sum of its rows' latencies");
        let direct = through_effect(&rows, project.bpm, response.end + latency);
        let export = export(&project, &waves, (0, PRESET_SPAN), Tail::Cut);
        let (at, worst) = worst_delta(&export[response.clone()], &direct[response.start + latency..response.end + latency]);
        let at = PRESET_CLICK + at;
        if worst > PRESET_WITHIN {
            unlike.push(format!("{name} shifted by {latency}: worst delta {worst} at frame {at}, export {} against direct {}", export[at], direct[at + latency]));
        }
        if latency > 0 && export[PRESET_CLICK].abs() < ALIGNED {
            unlike.push(format!("{name}: wanted the click back on frame {PRESET_CLICK} after the export's trim of {latency}, got {} there", export[PRESET_CLICK]));
        }
        latent += usize::from(latency > 0);
    }
    assert!(latent > 0, "wanted latent effects presets in the factory");
    assert!(unlike.is_empty(), "wanted every effects preset's export to equal its rows run through Effect shifted by the reported latency within {PRESET_WITHIN} over the click's first {RESPONSE} frames, got {unlike:?}");
}
