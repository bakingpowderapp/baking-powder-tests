use bp::app::App;
use bp::face::Faced;
use bp::fx::params::{FlangerN, Slope, ThruZero};
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};
use bp::json::{self, Json};
use bp::mcp::Reply;
use bp::project::{Project, Track};
use std::f64::consts::TAU;
use support::{BLOCK, SAMPLE_RATE, SILENT, call, effect, fixed_ids, peak_of};

const BPM: f64 = 120.0;
const ROW: &str = "tracks/0/rack/1";
const HELD_BACK: usize = 720;
const LATENCY_RATES: [(f64, usize); 3] = [(44_100.0, 662), (48_000.0, HELD_BACK), (96_000.0, 1440)];
const CENTERS: [f64; 4] = [FlangerN::MIN_CENTER_MS, 1.0, 3.0, FlangerN::MAX_CENTER_MS];
const DEPTHS: [f64; 3] = [0.0, 0.5, 1.0];
const FEEDBACKS: [f64; 7] = [-1.0, -0.45, 0.0, 0.45, 0.8, 0.95, 1.0];
const HIGH_CUTS: [(f64, Slope); 3] = [(FlangerN::MAX_HIGH_CUT_HZ, Slope::Twelve), (FlangerN::MIN_HIGH_CUT_HZ, Slope::TwentyFour), (4000.0, Slope::Six)];
const SEED: u64 = 0x7E20_0000_0000_0027;
const FADE_SECONDS: f64 = 0.030;
const SWITCH_SECONDS: f64 = 0.5;
const SETTLE_PAD: usize = 4;
const NOTCH_DEPTHS: [(f64, f64); 2] = [(1000.0, -49.0), (10_000.0, -31.0)];
const NOTCH_WITHIN_DB: f64 = 3.0;
const NOTCH_WINDOW_SECONDS: f64 = 0.001;
const CANCELLING_FEEDBACKS: [f64; 4] = [-0.9, -0.45, 0.45, 0.9];
const NOTCH_SECONDS: f64 = 6.0;
const SINE_LEVEL: f64 = 0.25;
const AVERAGE_FEEDBACKS: [f64; 4] = [-0.45, 0.0, 0.45, 0.8];
const AVERAGE_SECONDS: f64 = 21.0;
const AVERAGE_FROM_SECONDS: f64 = 1.0;
const AVERAGE_WITHIN_DB: f64 = 0.5;
const LINED_UP_DB: f64 = 3.0;
const LINED_UP_WITHIN_DB: f64 = 0.3;
const LINED_UP_SECONDS: f64 = 10.0;

type Stereo = [Vec<f32>; 2];

fn frames(seconds: f64) -> usize {
    (seconds * SAMPLE_RATE).round() as usize
}

fn slot(flanger: FlangerN) -> Slot {
    Slot { params: Params::FlangerN(flanger), ..Slot::new(Kind::FlangerN) }
}

fn still(thru_zero: ThruZero) -> FlangerN {
    FlangerN { thru_zero, depth: 0.0, feedback: 0.0, ..FlangerN::DEFAULT }
}

fn played_in_turn(parts: &[(Slot, usize)], input: &Stereo) -> Stereo {
    let mut effect = Effect::new(Kind::FlangerN, SAMPLE_RATE, BLOCK);
    let [mut left, mut right] = input.clone();
    let frames_per_beat = SAMPLE_RATE * 60.0 / BPM;
    let mut done = 0;
    for (slot, until) in parts {
        let until = (*until).min(left.len());
        while done < until {
            let n = BLOCK.min(until - done);
            let clock = Clock { sample_rate: SAMPLE_RATE, bpm: BPM, beat: Some(Beat { anchor: 0.0, since: done as i64, frames_per_beat }) };
            effect.process(&mut left[done..done + n], &mut right[done..done + n], slot, &clock);
            done += n;
        }
    }
    [left, right]
}

fn played(slot: Slot, input: &Stereo) -> Stereo {
    played_in_turn(&[(slot, usize::MAX)], input)
}

fn noise(seconds: f64) -> Vec<f32> {
    let mut state = SEED;
    (0..frames(seconds))
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (0.5 * ((state >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0)) as f32
        })
        .collect()
}

fn stereo_noise(seconds: f64) -> Stereo {
    let left = noise(seconds);
    let right = left.iter().rev().map(|x| -x).collect();
    [left, right]
}

fn click(seconds: f64) -> Stereo {
    let mut side = vec![0.0; frames(seconds)];
    side[0] = 1.0;
    [side.clone(), side]
}

fn sine(hz: f64) -> Stereo {
    let side: Vec<f32> = (0..frames(NOTCH_SECONDS)).map(|frame| (SINE_LEVEL * (TAU * hz * frame as f64 / SAMPLE_RATE).sin()) as f32).collect();
    [side.clone(), side]
}

fn crossings() -> Vec<usize> {
    let half_cycle = 0.5 / FlangerN::DEFAULT.rate_hz;
    (1..).map(|turn| frames(f64::from(turn) * half_cycle) + HELD_BACK).take_while(|&frame| frame + frames(NOTCH_WINDOW_SECONDS) < frames(NOTCH_SECONDS)).collect()
}

fn across(samples: &[f32], crossing: usize) -> &[f32] {
    let half = frames(NOTCH_WINDOW_SECONDS) / 2;
    &samples[crossing - half..crossing + half]
}

fn power(samples: &[f32]) -> f64 {
    samples.iter().map(|&x| f64::from(x) * f64::from(x)).sum::<f64>() / samples.len() as f64
}

fn db(ratio_of_powers: f64) -> f64 {
    10.0 * ratio_of_powers.log10()
}

fn opened() -> App {
    let mut project = Project::new();
    project.tracks = vec![Track { name: String::from("one"), rack: vec![effect(Kind::Utility)], ..Track::audio() }];
    let text = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false}}", fixed_ids(project).to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
    app.take_requests();
    taken(&mut app, "tracks/0/rack/end", r#"{"kind":"flanger-n"}"#);
    app
}

fn write(app: &mut App, path: &str, value: &str) -> Reply {
    call(app, "write", &format!(r#"{{"path":"{path}","value":{value}}}"#))
}

fn taken(app: &mut App, path: &str, value: &str) -> String {
    let reply = write(app, path, value);
    assert!(!reply.failed, "wanted {value} written at {path}, got {}", reply.text);
    reply.text
}

fn value(app: &mut App, path: &str) -> Json {
    let reply = call(app, "read", &format!(r#"{{"path":"{path}"}}"#));
    assert!(!reply.failed, "wanted {path} read, got {}", reply.text);
    let read = json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {path} read as JSON, got {}", reply.text));
    match read.get("stored").and_then(Json::as_bool) {
        Some(false) => read.get("default").cloned().unwrap_or_else(|| panic!("wanted {path}'s default named, got {}", reply.text)),
        _ => read,
    }
}

#[test]
fn thru_zero_reads_off_notch_or_peak_under_one_key_and_starts_off() {
    assert_eq!(FlangerN::DEFAULT.thru_zero, ThruZero::Off, "wanted a fresh Flanger N's THRU ZERO off");
    assert_eq!(ThruZero::LABELS, ["OFF", "NOTCH", "PEAK"], "wanted THRU ZERO to read OFF, NOTCH or PEAK");
    let mut app = opened();
    assert_eq!(value(&mut app, &format!("{ROW}/thruZero")).as_str(), Some("off"), "wanted a flanger-n added by kind to read thruZero off");
    for word in ["notch", "peak", "off"] {
        taken(&mut app, &format!("{ROW}/thruZero"), &format!("\"{word}\""));
        assert_eq!(value(&mut app, &format!("{ROW}/thruZero")).as_str(), Some(word), "wanted thruZero written as {word} kept");
    }
    let reply = call(&mut app, "manual", r#"{"row":"flanger-n"}"#);
    let manual = json::parse(&reply.text).unwrap_or_else(|| panic!("wanted flanger-n's manual as JSON, got {}", reply.text));
    assert!(manual.get("thruZero").is_some(), "wanted flanger-n's manual to describe thruZero, got {}", reply.text);
}

#[test]
fn off_reports_no_latency_and_notch_or_peak_15_ms_whatever_center_or_depth() {
    for (rate, held_back) in LATENCY_RATES {
        assert_eq!(Kind::FlangerN.most_latency(rate), held_back, "wanted Flanger N's most latency at {rate} Hz the 15 ms THRU ZERO holds back, {held_back} samples");
        for center_ms in CENTERS {
            for depth in DEPTHS {
                let off = slot(FlangerN { center_ms, depth, ..FlangerN::DEFAULT });
                assert_eq!(off.latency(rate), 0, "wanted Flanger N with THRU ZERO off to report no latency at {rate} Hz, CENTER {center_ms} ms and DEPTH {depth}");
                for thru_zero in [ThruZero::Notch, ThruZero::Peak] {
                    let on = slot(FlangerN { center_ms, depth, thru_zero, ..FlangerN::DEFAULT });
                    assert_eq!(on.latency(rate), held_back, "wanted Flanger N at {thru_zero:?} to report {held_back} samples at {rate} Hz whatever CENTER {center_ms} ms and DEPTH {depth}");
                }
            }
        }
    }
}

#[test]
fn off_plays_the_dry_at_once_beside_the_copy_at_center() {
    let center = frames(FlangerN::DEFAULT.center_ms / 1000.0);
    let out = played(slot(FlangerN { low_cut_hz: FlangerN::MIN_LOW_CUT_HZ, ..still(ThruZero::Off) }), &click(0.1));
    for side in 0..2 {
        assert!((out[side][0] - 0.5).abs() < 1e-6, "wanted THRU ZERO off to play half the click at once, no latency, got {} on side {side}", out[side][0]);
        assert!((out[side][center] - 0.5).abs() < 1e-6, "wanted the copy's half of the click at CENTER, {center} frames on, got {} on side {side}", out[side][center]);
        let rest = out[side].iter().enumerate().filter(|&(at, _)| at != 0 && at != center).map(|(_, x)| x.abs()).fold(0.0f32, f32::max);
        assert!(rest < 1e-6, "wanted nothing but the two halves on side {side}, got {rest}");
    }
}

#[test]
fn peak_at_depth_zero_plays_the_whole_sound_15_ms_late() {
    let input = stereo_noise(0.5);
    let out = played(slot(still(ThruZero::Peak)), &input);
    for side in 0..2 {
        let early = peak_of(&out[side][..HELD_BACK]);
        assert!(early < SILENT, "wanted nothing out of PEAK before the 15 ms it holds back, got {early} on side {side}");
        let strayed = out[side][HELD_BACK..].iter().zip(&input[side]).map(|(got, sent)| (got - sent).abs()).fold(0.0f32, f32::max);
        assert!(strayed < 1e-6, "wanted PEAK at DEPTH 0 to play the input whole, {HELD_BACK} frames late, strayed {strayed} on side {side}");
    }
}

#[test]
fn notch_at_depth_zero_with_the_low_cut_off_is_silence_at_any_feedback_center_or_high_cut() {
    let input = stereo_noise(1.0);
    for feedback in FEEDBACKS {
        for (high_cut_hz, high_cut_slope) in HIGH_CUTS {
            for center_ms in CENTERS {
                let flanger = FlangerN { feedback, high_cut_hz, high_cut_slope, center_ms, ..still(ThruZero::Notch) };
                let out = played(slot(flanger), &input);
                let loudest = peak_of(&out[0]).max(peak_of(&out[1]));
                assert!(loudest < SILENT, "wanted NOTCH at DEPTH 0, LOW CUT off and WET 1 silent at FEEDBACK {feedback}, HIGH CUT {high_cut_hz} Hz {high_cut_slope:?} and CENTER {center_ms} ms, got a peak of {loudest}");
            }
        }
    }
}

#[test]
fn notch_cancels_where_the_sweep_crosses_the_dry_about_49_db_at_1_khz_and_31_db_at_10_khz() {
    for (hz, wanted) in NOTCH_DEPTHS {
        let input = sine(hz);
        let notch = played(slot(FlangerN { thru_zero: ThruZero::Notch, feedback: 0.0, ..FlangerN::DEFAULT }), &input);
        let sent = SINE_LEVEL * SINE_LEVEL / 2.0;
        for crossing in crossings() {
            let got = db(power(across(&notch[0], crossing)) / sent);
            assert!((got - wanted).abs() < NOTCH_WITHIN_DB, "wanted NOTCH at the default 0.4 Hz sweep to cancel a {hz} Hz tone to about {wanted} dB over the 1 ms where the copy crosses the dry at frame {crossing}, got {got:.1} dB");
        }
    }
}

#[test]
fn notch_cancels_its_dry_half_as_deep_at_every_feedback() {
    let depth = |hz: f64, feedback: f64| {
        let input = sine(hz);
        let notch = played(slot(FlangerN { thru_zero: ThruZero::Notch, feedback, ..FlangerN::DEFAULT }), &input);
        let peak = played(slot(FlangerN { thru_zero: ThruZero::Peak, feedback, ..FlangerN::DEFAULT }), &input);
        let dry_half: Vec<f32> = notch[0].iter().zip(&peak[0]).map(|(notch, peak)| 0.5 * (notch + peak)).collect();
        crossings().into_iter().map(|crossing| db(power(across(&notch[0], crossing)) / power(across(&dry_half, crossing)))).fold(f64::NEG_INFINITY, f64::max)
    };
    for (hz, _) in NOTCH_DEPTHS {
        let plain = depth(hz, 0.0);
        for feedback in CANCELLING_FEEDBACKS {
            let got = depth(hz, feedback);
            assert!(got < plain + NOTCH_WITHIN_DB, "wanted NOTCH at FEEDBACK {feedback} to cancel the dry half of a {hz} Hz tone at the crossing as deep as at FEEDBACK 0, {plain:.1} dB, got {got:.1} dB");
        }
    }
}

#[test]
fn notch_and_peak_play_noise_at_offs_average_level_at_every_feedback() {
    let input = stereo_noise(AVERAGE_SECONDS);
    let from = frames(AVERAGE_FROM_SECONDS);
    for feedback in AVERAGE_FEEDBACKS {
        let level = |thru_zero: ThruZero| {
            let out = played(slot(FlangerN { thru_zero, feedback, ..FlangerN::DEFAULT }), &input);
            power(&out[0][from..]) + power(&out[1][from..])
        };
        let off = level(ThruZero::Off);
        for thru_zero in [ThruZero::Notch, ThruZero::Peak] {
            let apart = db(level(thru_zero) / off);
            assert!(apart.abs() < AVERAGE_WITHIN_DB, "wanted {thru_zero:?} to play noise at OFF's average level at FEEDBACK {feedback}, got {apart:.2} dB apart");
        }
    }
}

#[test]
fn peak_rises_3_db_over_off_where_the_copy_lines_up_with_the_dry() {
    let input = stereo_noise(LINED_UP_SECONDS);
    let from = frames(AVERAGE_FROM_SECONDS);
    for feedback in AVERAGE_FEEDBACKS {
        let level = |thru_zero: ThruZero| {
            let out = played(slot(FlangerN { feedback, ..still(thru_zero) }), &input);
            power(&out[0][from..]) + power(&out[1][from..])
        };
        let risen = db(level(ThruZero::Peak) / level(ThruZero::Off));
        assert!((risen - LINED_UP_DB).abs() < LINED_UP_WITHIN_DB, "wanted PEAK lined up at DEPTH 0 to rise {LINED_UP_DB} dB over OFF at FEEDBACK {feedback}, got {risen:.2} dB");
    }
}

#[test]
fn turning_notch_on_mid_play_fades_over_30_ms() {
    let input = stereo_noise(1.0);
    let switch = frames(SWITCH_SECONDS).next_multiple_of(BLOCK);
    let fade = frames(FADE_SECONDS);
    let out = played_in_turn(&[(slot(still(ThruZero::Off)), switch), (slot(still(ThruZero::Notch)), usize::MAX)], &input);
    for side in 0..2 {
        let before = peak_of(&out[side][switch - fade..switch]);
        let fading = peak_of(&out[side][switch + fade * 5 / 6..switch + fade - SETTLE_PAD]);
        let after = peak_of(&out[side][switch + fade + SETTLE_PAD..]);
        assert!(before > 0.1, "wanted OFF heard before the switch, got a peak of {before} on side {side}");
        assert!(fading > SILENT, "wanted NOTCH still fading in through the last of 30 ms, the sound not yet gone, got a peak of {fading} on side {side}");
        assert!(after < SILENT, "wanted NOTCH at DEPTH 0 silent once its 30 ms fade is done, got a peak of {after} on side {side}");
        let first_step = (out[side][switch] - out[side][switch - 1]).abs();
        assert!(first_step < 2.0 * before, "wanted no jump at the switch, got a step of {first_step}");
    }
}

#[test]
fn the_thru_zero_cell_takes_no_lane() {
    assert!(!Params::FlangerN(FlangerN::DEFAULT).automatable("FLANGER N", "THRU ZERO"), "wanted THRU ZERO out of Flanger N's automatable params");
    assert!(Kind::FlangerN.knobs().iter().all(|knob| knob.name != "THRU ZERO"), "wanted THRU ZERO among none of Flanger N's lane knobs");
    let slot = Slot::new(Kind::FlangerN);
    let cell = (0..64).find(|&cell| slot.setting_of(cell).is_some_and(|(band, name, _)| (band, name) == ("FLANGER N", "THRU ZERO"))).expect("wanted a THRU ZERO cell on Flanger N's face");
    assert_eq!(slot.armable(cell), None, "wanted the THRU ZERO cell never armed for a lane");
    let mut app = opened();
    let reply = taken(&mut app, "tracks/0/curves/end", r#"{"row":1,"param":"thruZero","nodes":[{"beat":0,"value":1},{"beat":4,"value":2}]}"#);
    assert!(reply.contains("dropped, thruZero takes no lane"), "wanted a lane written on thruZero dropped as taking no lane, got {reply}");
    let track = value(&mut app, "tracks/0");
    assert!(track.get("curves").and_then(Json::as_array).is_none_or(<[Json]>::is_empty), "wanted no lane kept on thruZero, got {}", track.write());
}

