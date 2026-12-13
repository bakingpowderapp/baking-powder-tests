use bp::arp::Arp;
use bp::audio::{Audio, Tail};
use bp::fx::{Beat, Clock, Effect, Kind, Net, Slot};
use bp::json;
use bp::project::{Clip, DEFAULT_BPM, Host, Project, Row, TICKS_PER_BEAT, Track, VELOCITY};
use bp::wav::{Depth, Wave};
use std::f64::consts::TAU;
use std::sync::Arc;
use support::{BLOCK, FRAMES_PER_BEAT, SAMPLE_RATE, bounce, core, pcm16, struck};

const WAVE_NAME: &str = "sweep.wav";
const SWEEP_LOW_HZ: f64 = 20.0;
const SWEEP_HIGH_HZ: f64 = 20_000.0;
const SWEEP_BEATS: i32 = 4;
const LEAD_BEATS: i32 = 1;
const TAIL_BEATS: i32 = 1;
const EXPORT_HEADER: usize = 68;
const EXPORT_SCALE: f32 = 8_388_608.0;
const BELL_HZ: f64 = 440.0;
const BELL_DB: f64 = 18.0;
const HOT: (f64, f64) = (2.0, 18.0);
const WARM: (f64, f64) = (1.0, 0.0);
const LOWER_DB: f32 = 24.0;
const LOWERED_ROWS: usize = 3;
const HEADROOM_DB: f32 = 24.0;
const FLOOR_DBFS: f32 = 12.0;
const SHOULDER_DB: f32 = 1.0;
const ROUNDING_DB: f32 = 0.01;
const PAST_THE_TOP_DB: f32 = 12.0;
const HELD_NOTE: u8 = 69;
const SOURCE_LEVEL: f64 = 1.0;
const KEY_BLOCKS: usize = 400;
const SOURCE: usize = 0;
const KEYED: usize = 1;
const PATHS: [Path; 2] = [Path::Live, Path::Export];
const BURST_NAME: &str = "burst.wav";
const BURST_HZ: f64 = 1_000.0;
const BURST_SECONDS: f64 = 0.05;
const ECHO_MS: f64 = 3_000.0;
const ECHO_TRIM_DB: f64 = 12.0;
const RAISED_DB: f32 = 12.0;
const ECHOES_SECONDS: f64 = 8.5;
const SECOND_ECHO_SECONDS: f64 = 6.0;
const FALL_DB_PER_SECOND: f32 = 3.0;
const TAP_MS: f64 = 2_000.0;
const TAP_GAIN_DB: f64 = 24.0;
const TAPPED_SECONDS: f64 = 3.5;
const TANK_HOLD_SECONDS: f32 = 0.5;
const POISONED: [usize; 3] = [17, 18, 100];
const POISON_BLOCKS: usize = 4;
const RUNAWAY_BLOCKS: usize = 40;
const RUNAWAY: f32 = 100.0;
const TRACK: Host = Host::Track(0);
const RETURN: Host = Host::Send(0);
const HOSTS: [Host; 3] = [TRACK, RETURN, Host::Master];

type Stereo = [Vec<f32>; 2];

#[derive(Clone, Copy, Debug)]
enum Path {
    Live,
    Export,
}

fn db(level: f32) -> f32 {
    20.0 * level.max(1e-12).log10()
}

fn gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

fn top_dbfs(input_db: f32) -> f32 {
    FLOOR_DBFS.max(input_db + HEADROOM_DB) + SHOULDER_DB
}

fn bell((scale, trim_db): (f64, f64)) -> String {
    format!(r#"{{"kind":"eq","bands":[{{"on":true,"shape":"bell","frequencyHz":{BELL_HZ},"gainDb":{BELL_DB}}}],"gainScale":{scale},"trimDb":{trim_db}}}"#)
}

fn row(text: &str) -> Row {
    let json = json::parse(text).unwrap_or_else(|| panic!("wanted {text} to parse"));
    Row::Effect(Slot::from_json(&json).unwrap_or_else(|| panic!("wanted {text} to read as a row")))
}

fn sweep() -> Arc<Wave> {
    let frames = (f64::from(SWEEP_BEATS) * FRAMES_PER_BEAT) as usize;
    let seconds = frames as f64 / SAMPLE_RATE;
    let climb = (SWEEP_HIGH_HZ / SWEEP_LOW_HZ).ln() / seconds;
    let mut phase = 0.0;
    let pcm = (0..frames)
        .map(|frame| {
            phase += SWEEP_LOW_HZ * (climb * frame as f64 / SAMPLE_RATE).exp() / SAMPLE_RATE;
            ((TAU * phase).sin() * f64::from(i16::MAX)).round() as i16
        })
        .collect();
    Arc::new(Wave::sound(String::from(WAVE_NAME), SAMPLE_RATE, 1, Depth::Pcm16, pcm16(pcm)))
}

fn frames() -> usize {
    (f64::from(LEAD_BEATS + SWEEP_BEATS + TAIL_BEATS) * FRAMES_PER_BEAT) as usize
}

fn swept(host: Host, rows: &[Row], after: &[Row]) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    let mut track = Track::audio();
    track.clips.push(Clip::audio(LEAD_BEATS * TICKS_PER_BEAT, SWEEP_BEATS * TICKS_PER_BEAT, String::from("sweep"), String::from(WAVE_NAME)));
    if host == RETURN {
        track.sends[0] = 1.0;
    }
    project.tracks[0] = track;
    project.rack_mut(host).extend_from_slice(rows);
    project.rack_mut(Host::Master).extend_from_slice(after);
    project
}

fn utility(gain_db: f32) -> Row {
    row(&format!(r#"{{"kind":"utility","gainDb":{gain_db}}}"#))
}

fn lower() -> Row {
    utility(-LOWER_DB)
}

fn lowered() -> Vec<Row> {
    vec![lower(); LOWERED_ROWS]
}

fn live(project: &Project, waves: &[Arc<Wave>], frames: usize) -> Stereo {
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
    renderer.patient();
    renderer.start_workers(0, || None);
    audio.sync(project, None, &[], waves);
    audio.play(0.0);
    let mut heard = [Vec::with_capacity(frames), Vec::with_capacity(frames)];
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    while heard[0].len() < frames {
        let n = BLOCK.min(frames - heard[0].len());
        renderer.render(&mut l[..n], &mut r[..n]);
        heard[0].extend_from_slice(&l[..n]);
        heard[1].extend_from_slice(&r[..n]);
    }
    heard
}

fn exported(project: &Project, waves: &[Arc<Wave>]) -> Stereo {
    let span = (0, (LEAD_BEATS + SWEEP_BEATS + TAIL_BEATS) * TICKS_PER_BEAT);
    let wav = bounce(project, waves, span, Tail::Cut).expect("wanted the song to export");
    let samples: Vec<f32> = wav[EXPORT_HEADER..].as_chunks::<3>().0.iter().map(|b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / EXPORT_SCALE).collect();
    [samples.iter().step_by(2).copied().collect(), samples.iter().skip(1).step_by(2).copied().collect()]
}

fn played(path: Path, project: &Project, waves: &[Arc<Wave>]) -> Stereo {
    match path {
        Path::Live => live(project, waves, frames()),
        Path::Export => exported(project, waves),
    }
}

fn loudest(heard: &Stereo) -> f32 {
    heard.iter().flatten().fold(0.0f32, |top, x| if x.is_finite() { top.max(x.abs()) } else { f32::INFINITY })
}

fn through(alone: Row, input: &Stereo) -> Stereo {
    let Row::Effect(slot) = alone else { panic!("wanted an effect row") };
    let mut heard = input.clone();
    let mut effect = Effect::new(slot.kind(), SAMPLE_RATE, BLOCK);
    let [left, right] = &mut heard;
    let mut done = 0;
    while done < left.len() {
        let n = BLOCK.min(left.len() - done);
        let clock = Clock { sample_rate: SAMPLE_RATE, bpm: DEFAULT_BPM, beat: Some(Beat { anchor: 0.0, since: done as i64, frames_per_beat: FRAMES_PER_BEAT }) };
        effect.process(&mut left[done..done + n], &mut right[done..done + n], &slot, &clock);
        done += n;
    }
    heard
}

fn summed(a: &Stereo, b: &Stereo) -> Stereo {
    [0, 1].map(|side| a[side].iter().zip(&b[side]).map(|(x, y)| x + y).collect())
}

fn dry() -> Stereo {
    live(&swept(TRACK, &[], &[]), &[sweep()], frames())
}

fn named(host: Host) -> &'static str {
    match host {
        Host::Track(_) => "a track",
        Host::Send(_) => "a return",
        Host::Master => "the master",
    }
}

#[test]
fn the_hot_row_alone_runs_past_the_line() {
    let input = dry();
    let input_db = db(loudest(&input));
    let raw_db = db(loudest(&through(row(&bell(HOT)), &input)));
    assert!(raw_db > top_dbfs(input_db) + PAST_THE_TOP_DB, "wanted an EQ bell at {BELL_DB:+} dB with gainScale {} and trim {:+} dB to run a {input_db:+.1} dBFS sweep more than {PAST_THE_TOP_DB} dB past the line's top at {:+.1} dBFS run through Effect on its own, got {raw_db:+.1} dBFS", HOT.0, HOT.1, top_dbfs(input_db));
}

#[test]
fn every_path_and_host_holds_a_row_past_the_line_at_its_top() {
    let waves = [sweep()];
    let input_db = db(loudest(&dry()));
    let top = gain(top_dbfs(input_db));
    let mut over = Vec::new();
    for host in HOSTS {
        let project = swept(host, &[row(&bell(HOT))], &lowered());
        let dry_beside = if host == RETURN { gain(input_db) } else { 0.0 };
        for path in PATHS {
            let heard_db = db(loudest(&played(path, &project, &waves))) + LOWER_DB * LOWERED_ROWS as f32;
            if heard_db > db(top + dry_beside) + ROUNDING_DB {
                over.push(format!("{} played {path:?}: {heard_db:+.2} dBFS against a top of {:+.2} dBFS", named(host), db(top + dry_beside)));
            }
        }
    }
    assert!(over.is_empty(), "wanted a row run past the line on a {input_db:+.1} dBFS sweep held at the line's top, {:+.1} dBFS, plus any dry beside it, on a track, a return and the master, played live and exported, got:\n{}", db(top), over.join("\n"));
}

fn held_source(rack: Vec<Row>) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(2);
    project.tracks[SOURCE].rack = rack;
    project.tracks[KEYED] = Track { rack: vec![row(&format!(r#"{{"kind":"sidechain","sourceTrack":{SOURCE}}}"#))], ..Track::audio() };
    project
}

fn keyed(project: &Project) -> (Stereo, f32) {
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
    audio.sync(project, None, &[], &[]);
    audio.note_on(SOURCE, HELD_NOTE, VELOCITY);
    audio.play(0.0);
    let mut heard = [Vec::new(), Vec::new()];
    let mut key_db = f32::NEG_INFINITY;
    let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
    for _ in 0..KEY_BLOCKS {
        renderer.render(&mut l, &mut r);
        heard[0].extend_from_slice(&l);
        heard[1].extend_from_slice(&r);
        audio.tick(0.0);
        key_db = key_db.max(audio.signal(Host::Track(KEYED), 0));
    }
    (heard, key_db)
}

#[test]
fn a_key_taken_from_a_row_past_the_line_is_held_at_its_top() {
    let plain = vec![struck(Arp::DEFAULT), core(SOURCE_LEVEL)];
    let (input, plain_key_db) = keyed(&held_source(plain.clone()));
    let input_db = db(loudest(&input));
    let raw_db = db(loudest(&through(row(&bell(HOT)), &input)));
    let top_db = top_dbfs(input_db);
    assert!((plain_key_db - input_db).abs() < ROUNDING_DB, "wanted the sidechain to hear the plain source's {input_db:+.2} dBFS as its key, got {plain_key_db:+.2} dBFS");
    assert!(raw_db > top_db + PAST_THE_TOP_DB, "wanted the bell at {BELL_HZ} Hz to run the held note more than {PAST_THE_TOP_DB} dB past the line's top at {top_db:+.1} dBFS through Effect on its own, got {raw_db:+.1} dBFS");
    let (_, key_db) = keyed(&held_source([plain, vec![row(&bell(HOT))]].concat()));
    assert!(key_db <= top_db + ROUNDING_DB, "wanted the key a sidechain takes from a source whose row runs to {raw_db:+.1} dBFS held at the line's top, {top_db:+.2} dBFS, got {key_db:+.2} dBFS");
}

#[test]
fn a_row_under_the_line_plays_sample_for_sample_as_it_runs_alone() {
    let waves = [sweep()];
    let input = dry();
    let warm = through(row(&bell(WARM)), &input);
    let (input_peak, warm_peak) = (loudest(&input), loudest(&warm));
    assert!(warm_peak > 1.0 && db(warm_peak) < top_dbfs(db(input_peak)) - SHOULDER_DB, "wanted the warm bell between full scale and the line, got {:+.2} dBFS against a line at {:+.2} dBFS", db(warm_peak), top_dbfs(db(input_peak)) - SHOULDER_DB);
    let mut apart = Vec::new();
    for host in HOSTS {
        let wanted = through(lower(), &if host == RETURN { summed(&input, &warm) } else { warm.clone() });
        let heard = live(&swept(host, &[row(&bell(WARM))], &[lower()]), &waves, frames());
        assert!(db(loudest(&heard)) + LOWER_DB > 0.0, "wanted {} to play the warm bell past full scale before it was lowered, got {:+.2} dBFS", named(host), db(loudest(&heard)) + LOWER_DB);
        for side in 0..2 {
            if let Some(at) = heard[side].iter().zip(&wanted[side]).position(|(got, want)| got != want) {
                apart.push(format!("{} side {side} from frame {at}: {} against {}", named(host), heard[side][at], wanted[side][at]));
            }
        }
    }
    assert!(apart.is_empty(), "wanted a bell lifting a full-scale sweep past full scale but under the line to play on a track, a return and the master exactly as Effect runs it alone, got:\n{}", apart.join("\n"));
}

fn burst() -> Arc<Wave> {
    let pcm = (0..(BURST_SECONDS * SAMPLE_RATE) as usize).map(|frame| ((TAU * BURST_HZ * frame as f64 / SAMPLE_RATE).sin() * f64::from(i16::MAX)).round() as i16).collect();
    Arc::new(Wave::sound(String::from(BURST_NAME), SAMPLE_RATE, 1, Depth::Pcm16, pcm16(pcm)))
}

fn burst_into(rows: &[Row], after: &[Row]) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    let mut track = Track::audio();
    track.clips.push(Clip::audio(LEAD_BEATS * TICKS_PER_BEAT, TICKS_PER_BEAT, String::from("burst"), String::from(BURST_NAME)));
    track.rack = rows.to_vec();
    project.tracks[0] = track;
    project.rack_mut(Host::Master).extend_from_slice(after);
    project
}

fn echoing() -> Row {
    row(&format!(r#"{{"kind":"delay","mode":"clean","leftTimeMs":{ECHO_MS},"rightTimeMs":{ECHO_MS},"feedback":1,"drive":0,"width":1,"wetTrimDb":{ECHO_TRIM_DB}}}"#))
}

fn late_and_heard(effect: Row, late_seconds: f64, seconds: f64) -> (f32, f32, Vec<String>) {
    let waves = [burst()];
    let frames = (seconds * SAMPLE_RATE) as usize;
    let input = live(&burst_into(&[], &[]), &waves, frames);
    let raised = through(utility(RAISED_DB), &input);
    let played = through(effect.clone(), &raised);
    let wanted = through(lower(), &through(lower(), &played));
    let late = ((f64::from(LEAD_BEATS) * FRAMES_PER_BEAT / SAMPLE_RATE + late_seconds) * SAMPLE_RATE) as usize;
    let late_db = db(loudest(&[played[0][late..].to_vec(), played[1][late..].to_vec()]));
    let heard = live(&burst_into(&[utility(RAISED_DB), effect], &[lower(), lower()]), &waves, frames);
    let apart = (0..2).filter_map(|side| heard[side].iter().zip(&wanted[side]).position(|(got, want)| got != want).map(|at| format!("side {side} from {:.3} s: {} against {}", at as f64 / SAMPLE_RATE, heard[side][at], wanted[side][at]))).collect();
    (db(loudest(&raised)), late_db, apart)
}

fn short_hold_db(input_db: f32, held_seconds: f32, late_seconds: f64) -> f32 {
    FLOOR_DBFS.max(input_db + HEADROOM_DB - FALL_DB_PER_SECOND * (late_seconds as f32 - held_seconds))
}

#[test]
fn a_hot_echo_seconds_after_its_input_plays_sample_for_sample_as_the_delay_alone() {
    let (input_db, echo_db, apart) = late_and_heard(echoing(), SECOND_ECHO_SECONDS, ECHOES_SECONDS);
    let line_db = short_hold_db(input_db, 0.0, SECOND_ECHO_SECONDS);
    assert!(echo_db > line_db + SHOULDER_DB, "wanted the Delay's second echo, {SECOND_ECHO_SECONDS} s after a {input_db:+.1} dBFS burst, at {echo_db:+.1} dBFS, over the {line_db:+.1} dBFS a net holding its input for only 20 ms would allow");
    assert!(apart.is_empty(), "wanted a Delay whose echoes of a {input_db:+.1} dBFS burst ring at {echo_db:+.1} dBFS seconds later to play through the engine exactly as it runs alone, got:\n{}", apart.join("\n"));
}

fn tapping() -> Row {
    row(&format!(r#"{{"kind":"reverb","wet":1,"forwardLevel":0,"tap1Ms":{TAP_MS},"tap1Level":1,"tapGainDb":{TAP_GAIN_DB}}}"#))
}

#[test]
fn a_hot_reverb_tap_seconds_after_its_input_plays_sample_for_sample_as_the_reverb_alone() {
    let tap_seconds = TAP_MS * 0.001;
    let (input_db, tap_db, apart) = late_and_heard(tapping(), tap_seconds, TAPPED_SECONDS);
    let line_db = short_hold_db(input_db, TANK_HOLD_SECONDS, tap_seconds);
    assert!(tap_db > line_db + SHOULDER_DB, "wanted the Reverb's tap, {tap_seconds} s after a {input_db:+.1} dBFS burst, at {tap_db:+.1} dBFS, over the {line_db:+.1} dBFS a net holding its input for {TANK_HOLD_SECONDS} s would allow");
    assert!(apart.is_empty(), "wanted a Reverb whose free tap sounds a {input_db:+.1} dBFS burst at {tap_db:+.1} dBFS {tap_seconds} s later to play through the engine exactly as it runs alone, got:\n{}", apart.join("\n"));
}

fn tone_block(at: usize) -> Stereo {
    let side: Vec<f32> = (at * BLOCK..(at + 1) * BLOCK).map(|frame| (TAU * BURST_HZ * frame as f64 / SAMPLE_RATE).sin() as f32).collect();
    [side.clone(), side]
}

#[test]
fn a_non_finite_sample_out_of_a_row_becomes_silence_and_the_net_keeps_riding() {
    let slot = Slot::new(Kind::Utility);
    let mut unit = Effect::new(Kind::Utility, SAMPLE_RATE, BLOCK);
    let mut alone = Effect::new(Kind::Utility, SAMPLE_RATE, BLOCK);
    let mut net = Net::new(SAMPLE_RATE, BLOCK, &unit);
    let clock = |at: usize| Clock { sample_rate: SAMPLE_RATE, bpm: DEFAULT_BPM, beat: Some(Beat { anchor: 0.0, since: (at * BLOCK) as i64, frames_per_beat: FRAMES_PER_BEAT }) };
    let mut apart = Vec::new();
    for at in 0..POISON_BLOCKS {
        let [mut l, mut r] = tone_block(at);
        let [mut wanted_l, mut wanted_r] = tone_block(at);
        alone.process(&mut wanted_l, &mut wanted_r, &slot, &clock(at));
        net.guard(&slot, &mut unit, &mut l, &mut r, |unit, l, r| {
            unit.process(l, r, &slot, &clock(at));
            l[POISONED[0]] = f32::NAN;
            r[POISONED[1]] = f32::INFINITY;
            l[POISONED[2]] = f32::NEG_INFINITY;
            r[POISONED[2]] = f32::NAN;
        });
        for (side, got, wanted) in [(0, &l, &wanted_l), (1, &r, &wanted_r)] {
            for (frame, (got, want)) in got.iter().zip(wanted).enumerate() {
                let poisoned = (side, frame) == (0, POISONED[0]) || (side, frame) == (1, POISONED[1]) || frame == POISONED[2];
                let expected = if poisoned { 0.0 } else { *want };
                if got.to_bits() != expected.to_bits() {
                    apart.push(format!("block {at} side {side} frame {frame}: {got} against {expected}"));
                }
            }
        }
    }
    assert!(apart.is_empty(), "wanted NaN and infinite samples out of a row turned to silence and every other sample left as the row played it, got:\n{}", apart.join("\n"));
    let top = gain(top_dbfs(0.0));
    let mut loudest_late = 0.0f32;
    for at in POISON_BLOCKS..POISON_BLOCKS + RUNAWAY_BLOCKS {
        let [mut l, mut r] = tone_block(at);
        net.guard(&slot, &mut unit, &mut l, &mut r, |unit, l, r| {
            unit.process(l, r, &slot, &clock(at));
            l.iter_mut().chain(r.iter_mut()).for_each(|x| *x *= RUNAWAY);
        });
        loudest_late = loudest_late.max(loudest(&[l, r]));
    }
    assert!(loudest_late <= top, "wanted the net, after NaN and infinite samples, still to hold a full-scale tone pushed {:+.0} dB at the line's top, {:+.2} dBFS, got {:+.2} dBFS", db(RUNAWAY), db(top), db(loudest_late));
}
