use bp::app::App;
use bp::fx::params::{ChorusN, ChorusNShape, RATE_MAX_HZ, RATE_MIN_HZ, Slope};
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};
use bp::json::{self, Json};
use bp::project::{Project, Row, Track};
use std::f64::consts::TAU;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{iter, thread};
use support::{BLOCK, SAMPLE_RATE, amplitude, call, fixed_ids, peak_of};

const BPM: f64 = 120.0;
const SECONDS: f64 = 0.5;
const SETTLED_SECONDS: f64 = 0.25;
const MOST_DBFS: f32 = 18.0;
const EIGHT: usize = ChorusN::MOST_VOICES;
const VOICES: [usize; 3] = [1, 2, EIGHT];
const DEPTHS: [f64; 2] = [0.0, ChorusN::MAX_DEPTH];
const CENTERS: [f64; 2] = [ChorusN::MIN_CENTER_MS, ChorusN::MAX_CENTER_MS];
const UNITS: [f64; 2] = [0.0, 1.0];
const SHAPES: [ChorusNShape; 2] = [ChorusNShape::Triangle, ChorusNShape::Sine];
const RATES: [f64; 2] = [RATE_MIN_HZ, RATE_MAX_HZ];
const CUTS: [(f64, Slope, f64, Slope); 3] = [
    (ChorusN::MIN_LOW_CUT_HZ, Slope::Six, ChorusN::MAX_HIGH_CUT_HZ, Slope::Six),
    (ChorusN::MAX_LOW_CUT_HZ, Slope::TwentyFour, ChorusN::MIN_HIGH_CUT_HZ, Slope::TwentyFour),
    (ChorusN::MAX_LOW_CUT_HZ, Slope::TwentyFour, ChorusN::MAX_HIGH_CUT_HZ, Slope::TwentyFour),
];
const LOW_HZ: f64 = 40.0;
const MID_HZ: f64 = 1000.0;
const HIGH_HZ: f64 = 9000.0;
const SQUARE_HZ: f64 = 100.0;
const SEED: u64 = 0xC0C0_0000_0000_0009;
const SUM_HZ: f64 = 200.0;
const SUM_LEVEL: f64 = 0.25;
const SUM_WITHIN_DB: f64 = 0.02;
const NOISE_LEVEL: f64 = 0.5;
const SPACED: f64 = 1.0;
const ROW: &str = "tracks/0/rack/2";
const UNHEARD: &str = "Kept, but not heard:";
const NEW_DEFAULTS: [(&str, &str); 7] = [("sync", "false"), ("division", "\"1/4\""), ("shape", "\"triangle\""), ("voices", "1"), ("spacing", "0"), ("lowCutSlopeDb", "\"12\""), ("highCutSlopeDb", "\"12\"")];
const WRITTEN_VOICES: [(f64, f64); 7] = [(1.0, 1.0), (3.6, 4.0), (2.4, 2.0), (8.0, 8.0), (0.0, 1.0), (12.0, 8.0), (-2.0, 1.0)];

type Stereo = [Vec<f32>; 2];

#[derive(Clone, Copy, Debug)]
enum Input {
    Low,
    Mid,
    High,
    Square,
    Noise,
}

const INPUTS: [Input; 5] = [Input::Low, Input::Mid, Input::High, Input::Square, Input::Noise];

fn frames(seconds: f64) -> usize {
    (seconds * SAMPLE_RATE) as usize
}

fn tone(hz: f64, level: f64, seconds: f64) -> Vec<f32> {
    (0..frames(seconds)).map(|frame| (level * (TAU * hz * frame as f64 / SAMPLE_RATE).sin()) as f32).collect()
}

fn noise(level: f64, seconds: f64) -> Vec<f32> {
    let mut state = SEED;
    (0..frames(seconds))
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (level * ((state >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0)) as f32
        })
        .collect()
}

fn full_scale(input: Input) -> Stereo {
    let side = match input {
        Input::Low => tone(LOW_HZ, 1.0, SECONDS),
        Input::Mid => tone(MID_HZ, 1.0, SECONDS),
        Input::High => tone(HIGH_HZ, 1.0, SECONDS),
        Input::Square => tone(SQUARE_HZ, 1.0, SECONDS).into_iter().map(|x| if x < 0.0 { -1.0 } else { 1.0 }).collect(),
        Input::Noise => noise(1.0, SECONDS),
    };
    [side.clone(), side]
}

fn slot(chorus: ChorusN) -> Slot {
    Slot { params: Params::ChorusN(chorus), ..Slot::new(Kind::ChorusN) }
}

fn played(slot: &Slot, input: &Stereo) -> Stereo {
    let mut effect = Effect::new(slot.kind(), SAMPLE_RATE, BLOCK);
    let [mut left, mut right] = input.clone();
    let mut done = 0;
    while done < left.len() {
        let n = BLOCK.min(left.len() - done);
        let clock = Clock { sample_rate: SAMPLE_RATE, bpm: BPM, beat: Some(Beat { anchor: 0.0, since: done as i64, frames_per_beat: SAMPLE_RATE * 60.0 / BPM }) };
        effect.process(&mut left[done..done + n], &mut right[done..done + n], slot, &clock);
        done += n;
    }
    [left, right]
}

fn gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

fn dbfs(level: f32) -> f32 {
    20.0 * level.log10()
}

fn corners() -> Vec<ChorusN> {
    let mut all = Vec::new();
    for voices in VOICES {
        for depth in DEPTHS {
            for center_ms in CENTERS {
                for spacing in UNITS {
                    for spread in UNITS {
                        for shape in SHAPES {
                            for rate_hz in RATES {
                                for (low_cut_hz, low_cut_slope, high_cut_hz, high_cut_slope) in CUTS {
                                    all.push(ChorusN { voices, depth, center_ms, spacing, spread, shape, rate_hz, low_cut_hz, low_cut_slope, high_cut_hz, high_cut_slope, ..ChorusN::DEFAULT });
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    all
}

fn side_by_side<T: Sync, R: Send>(jobs: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let workers = thread::available_parallelism().map_or(1, NonZeroUsize::get).min(jobs.len());
    thread::scope(|scope| {
        let handles: Vec<_> = (0..workers).map(|_| scope.spawn(|| iter::from_fn(|| jobs.get(next.fetch_add(1, Ordering::Relaxed)).map(&work)).collect::<Vec<R>>())).collect();
        handles.into_iter().flat_map(|handle| handle.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))).collect()
    })
}

fn wet_part(slot: &Slot, input: &Stereo) -> Vec<f32> {
    let out = played(slot, input);
    out[0].iter().zip(&input[0]).map(|(y, x)| y - x).collect()
}

fn opened(rack_row: &str) -> App {
    let mut project = Project::new();
    project.tracks.clear();
    project.add_track_outside(0, Track { name: String::from("one"), ..Track::blank() });
    project.tracks[0].rack.push(Row::from_json(&json::parse(rack_row).expect("wanted the row's JSON")).expect("wanted the row"));
    let text = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false}}", fixed_ids(project).to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
    app.take_requests();
    app
}

fn written(app: &mut App, path: &str, value: f64) -> String {
    let args = format!(r#"{{"path":"{path}","value":{value}}}"#);
    let reply = call(app, "write", &args);
    assert!(!reply.failed, "wanted {args} taken, got {}", reply.text);
    reply.text
}

fn read(app: &mut App, path: &str) -> Json {
    let reply = call(app, "read", &format!(r#"{{"path":"{path}"}}"#));
    assert!(!reply.failed, "wanted {path} read, got {}", reply.text);
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {path} read as JSON, got {}", reply.text))
}

fn unheard(reply: &str) -> Vec<&str> {
    reply.lines().skip_while(|line| *line != UNHEARD).skip(1).take_while(|line| line.starts_with(' ')).map(str::trim).collect()
}

#[test]
fn no_setting_lifts_a_full_scale_input_past_plus_18_dbfs() {
    let jobs: Vec<(ChorusN, Input)> = corners().into_iter().flat_map(|chorus| INPUTS.map(|input| (chorus, input))).collect();
    let inputs: Vec<Stereo> = INPUTS.iter().map(|&input| full_scale(input)).collect();
    let heard = side_by_side(&jobs, |&(chorus, input)| {
        let out = played(&slot(chorus), &inputs[input as usize]);
        (peak_of(&out[0]).max(peak_of(&out[1])), chorus, input)
    });
    let unplayable: Vec<String> = heard.iter().filter(|(peak, _, _)| peak.is_nan()).map(|(_, chorus, input)| format!("{input:?} through {chorus:?}")).collect();
    assert!(unplayable.is_empty(), "wanted every setting to play a finite sound, got NaN from {unplayable:?}");
    let (worst, chorus, input) = heard.iter().copied().max_by(|a, b| a.0.total_cmp(&b.0)).expect("wanted settings to try");
    assert!(worst <= gain(MOST_DBFS), "wanted no setting to lift a full-scale input past {MOST_DBFS:+} dBFS, got {:+.2} dBFS from {input:?} through {chorus:?}", dbfs(worst));
    assert!(worst >= (EIGHT as f32).sqrt(), "wanted the corners to reach the eight voices' summed level, {:+.2} dBFS, so the bound is tried where Chorus N is loudest, got only {:+.2} dBFS", dbfs((EIGHT as f32).sqrt()), dbfs(worst));
}

#[test]
fn still_voices_sum_at_one_over_the_root_of_their_count() {
    let side = tone(SUM_HZ, SUM_LEVEL, SECONDS);
    let input: Stereo = [side.clone(), side];
    let settled = frames(SETTLED_SECONDS);
    let level = |voices: usize| amplitude(&wet_part(&slot(ChorusN { voices, depth: 0.0, ..ChorusN::DEFAULT }), &input)[settled..], SUM_HZ);
    let one = level(1);
    assert!(one > 0.5 * SUM_LEVEL, "wanted one still voice to carry the tone, got {one}");
    for voices in 2..=EIGHT {
        let gained = 20.0 * (level(voices) / one).log10();
        let wanted = 10.0 * (voices as f64).log10();
        assert!((gained - wanted).abs() <= SUM_WITHIN_DB, "wanted {voices} still voices, in step, {wanted:+.3} dB over one, the root of their count, got {gained:+.3} dB");
    }
}

#[test]
fn spacing_changes_nothing_heard_at_one_voice_and_fans_two() {
    let side = noise(NOISE_LEVEL, SECONDS);
    let input: Stereo = [side.clone(), side];
    let at = |voices: usize, spacing: f64| played(&slot(ChorusN { voices, spacing, ..ChorusN::DEFAULT }), &input);
    let (alone, alone_spaced) = (at(1, 0.0), at(1, SPACED));
    let same = alone.iter().zip(&alone_spaced).all(|(a, b)| a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits()));
    assert!(same, "wanted one voice to play the same with any spacing");
    assert!(at(2, 0.0) != at(2, SPACED), "wanted spacing to move two voices apart");
}

#[test]
fn a_written_spacing_is_kept_but_not_heard_at_one_voice_and_heard_at_two() {
    let mut app = opened(r#"{"kind":"chorus-n"}"#);
    let reply = written(&mut app, &format!("{ROW}/spacing"), 0.5);
    let lines = unheard(&reply);
    assert!(lines.iter().any(|line| line.starts_with(&format!("{ROW}/spacing:")) && line.contains(&format!("{ROW}/voices"))), "wanted spacing at one voice listed under {UNHEARD}, naming voices as what shows it, got {reply}");
    assert_eq!(read(&mut app, &format!("{ROW}/spacing")).as_f64(), Some(0.5), "wanted the spacing kept at one voice");
    written(&mut app, &format!("{ROW}/voices"), 2.0);
    let reply = written(&mut app, &format!("{ROW}/spacing"), 0.7);
    assert!(unheard(&reply).is_empty(), "wanted spacing at two voices listed nowhere under {UNHEARD}, got {reply}");
}

#[test]
fn the_voice_count_is_a_whole_number_from_one_to_eight() {
    let mut app = opened(r#"{"kind":"chorus-n"}"#);
    for (sent, kept) in WRITTEN_VOICES {
        written(&mut app, &format!("{ROW}/voices"), sent);
        assert_eq!(read(&mut app, &format!("{ROW}/voices")).as_f64(), Some(kept), "wanted voices written as {sent} kept as {kept}");
    }
    for (sent, kept) in WRITTEN_VOICES {
        let row = Row::from_json(&json::parse(&format!(r#"{{"kind":"chorus-n","voices":{sent}}}"#)).expect("wanted the row's JSON")).expect("wanted the row");
        let Row::Effect(Slot { params: Params::ChorusN(chorus), .. }) = row else { panic!("wanted a chorus-n row, got {row:?}") };
        assert_eq!(chorus.voices as f64, kept, "wanted voices {sent} read from a document as {kept}");
    }
    for step in 0..=100 {
        let mut params = Params::ChorusN(ChorusN::DEFAULT);
        assert!(params.set_travel("CHORUS", "VOICES", step as f64 / 100.0), "wanted VOICES among Chorus N's knobs");
        let Params::ChorusN(chorus) = params else { panic!("wanted Chorus N's params") };
        assert!((1..=EIGHT).contains(&chorus.voices), "wanted the VOICES knob at travel {} to hold 1 to {EIGHT} voices, got {}", step as f64 / 100.0, chorus.voices);
    }
}

#[test]
fn a_chorus_n_added_by_kind_holds_every_new_setting_at_its_default() {
    let fresh = ChorusN::DEFAULT;
    assert_eq!((fresh.voices, fresh.spacing, fresh.shape, fresh.sync), (1, 0.0, ChorusNShape::Triangle, false), "wanted one voice, no spacing, a triangle sweep and sync off by default");
    assert_eq!((fresh.low_cut_slope, fresh.high_cut_slope), (Slope::Twelve, Slope::Twelve), "wanted both cuts at 12 dB by default");
    let mut app = opened(r#"{"kind":"utility"}"#);
    let reply = call(&mut app, "write", &format!(r#"{{"path":"{ROW}","value":{{"kind":"chorus-n"}}}}"#));
    assert!(!reply.failed, "wanted a chorus-n written by kind alone, got {}", reply.text);
    let row = read(&mut app, ROW);
    for (key, wanted) in NEW_DEFAULTS {
        let got = row.get(key).map(|value| value.write_at(0));
        assert_eq!(got.as_deref(), Some(wanted), "wanted a chorus-n written by kind alone to read {key} as {wanted}, got {}", row.write());
    }
}
