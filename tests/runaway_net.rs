use bp::arp::Arp;
use bp::audio::{Analyses, Audio, Cause, Export, Renderer, TRIP_DB, Tail, Trip};
use bp::fx::params::{FlangerN, RATE_MIN_HZ};
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};
use bp::json;
use bp::project::{Clip, DEFAULT_BPM, Host, Project, Row, TICKS_PER_BEAT, Track, VELOCITY};
use bp::wav::{Depth, Wave};
use std::f64::consts::TAU;
use std::sync::Arc;
use support::{BLOCK, FRAMES_PER_BEAT, SAMPLE_RATE, core, pcm16, struck};

const WAVE_NAME: &str = "sweep.wav";
const SWEEP_LOW_HZ: f64 = 20.0;
const SWEEP_HIGH_HZ: f64 = 20_000.0;
const SWEEP_BEATS: i32 = 4;
const LEAD_BEATS: i32 = 1;
const TAIL_BEATS: i32 = 1;
const BELL_HZ: f64 = 440.0;
const BELL_DB: f64 = 18.0;
const HOT: (f64, f64) = (2.0, 18.0);
const WARM: (f64, f64) = (1.0, 0.0);
const LOWER_DB: f32 = 24.0;
const ROUNDING_DB: f32 = 0.01;
const PAST_THE_FUSE_DB: f32 = 12.0;
const FUSE_FADE_SECONDS: f64 = 1.0;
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
const TAP_MS: f64 = 2_000.0;
const TAP_GAIN_DB: f64 = 24.0;
const TAPPED_SECONDS: f64 = 3.5;
const TONE_NAME: &str = "tone.wav";
const TONE_SECONDS: f64 = 0.5;
const OVERFLOWING_ROWS: usize = 33;
const LOUDEST_UTILITY_DB: f32 = 24.0;
const SWELL_SECONDS: f64 = 6.0;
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

fn opened(project: &Project, waves: &[Arc<Wave>]) -> (Audio, Renderer) {
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
    renderer.patient();
    renderer.start_workers(0, || None);
    audio.sync(project, None, &[], waves);
    audio.play(0.0);
    (audio, renderer)
}

fn rendered(renderer: &mut Renderer, frames: usize) -> Stereo {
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

fn live(project: &Project, waves: &[Arc<Wave>], frames: usize) -> (Stereo, Option<Trip>) {
    let (mut audio, mut renderer) = opened(project, waves);
    let heard = rendered(&mut renderer, frames);
    (heard, audio.tripped())
}

fn exported(project: &Project, waves: &[Arc<Wave>], beats: i32) -> (bool, Option<Trip>) {
    let mut export = Export::start(project, waves, Analyses::default(), (0, beats * TICKS_PER_BEAT), Tail::Cut).expect("wanted the export to start");
    let delivered = export.take().is_some();
    (delivered, export.tripped())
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
    live(&swept(TRACK, &[], &[]), &[sweep()], frames()).0
}

fn named(host: Host) -> &'static str {
    match host {
        Host::Track(_) => "a track",
        Host::Send(_) => "a return",
        Host::Master => "the master",
    }
}

fn during_the_sweep(beat: f64) -> bool {
    (f64::from(LEAD_BEATS)..=f64::from(LEAD_BEATS + SWEEP_BEATS)).contains(&beat)
}

fn faded_after(heard: &Stereo, beat: f64) -> Option<String> {
    let from = (beat * FRAMES_PER_BEAT) as usize + (FUSE_FADE_SECONDS * SAMPLE_RATE) as usize + BLOCK;
    if from >= heard[0].len() {
        return Some(format!("no room after the {FUSE_FADE_SECONDS} s fade from beat {beat:.3} to hear silence"));
    }
    let late = heard.iter().map(|side| side[from..].iter().fold(0.0f32, |top, x| top.max(x.abs()))).fold(0.0f32, f32::max);
    (late != 0.0).then(|| format!("a peak of {late} still heard {FUSE_FADE_SECONDS} s after the trip at beat {beat:.3}"))
}

#[test]
fn the_hot_row_alone_runs_past_the_fuse() {
    let input = dry();
    let input_db = db(loudest(&input));
    let raw_db = db(loudest(&through(row(&bell(HOT)), &input)));
    assert!(raw_db > TRIP_DB + PAST_THE_FUSE_DB, "wanted an EQ bell at {BELL_DB:+} dB with gainScale {} and trim {:+} dB to run a {input_db:+.1} dBFS sweep more than {PAST_THE_FUSE_DB} dB past the fuse's +{TRIP_DB} dB run through Effect on its own, got {raw_db:+.1} dBFS", HOT.0, HOT.1);
}

#[test]
fn a_row_past_the_fuse_trips_it_on_every_path_and_host_naming_that_host() {
    let waves = [sweep()];
    let mut wrong = Vec::new();
    for host in HOSTS {
        let project = swept(host, &[row(&bell(HOT))], &[]);
        for path in PATHS {
            let (heard, trip) = match path {
                Path::Live => {
                    let (heard, trip) = live(&project, &waves, frames());
                    (Some(heard), trip)
                }
                Path::Export => {
                    let (delivered, trip) = exported(&project, &waves, LEAD_BEATS + SWEEP_BEATS + TAIL_BEATS);
                    if delivered {
                        wrong.push(format!("{} played {path:?}: the export was delivered rather than refused", named(host)));
                    }
                    (None, trip)
                }
            };
            let beat = match trip {
                Some(Trip { host: by, cause: Cause::Level(level), beat: Some(beat) }) if by == host && level > gain(TRIP_DB) && during_the_sweep(beat) => beat,
                other => {
                    wrong.push(format!("{} played {path:?}: tripped {other:?}", named(host)));
                    continue;
                }
            };
            if let Some(heard) = heard {
                let top = loudest(&heard);
                if top > 1.0 {
                    wrong.push(format!("{} played {path:?}: a peak of {top} past the hard clip", named(host)));
                }
                wrong.extend(faded_after(&heard, beat).map(|late| format!("{} played {path:?}: {late}", named(host))));
            }
        }
    }
    assert!(wrong.is_empty(), "wanted a row running a full-scale sweep past the fuse's +{TRIP_DB} dB on a track, a return and the master to trip it with its level past +{TRIP_DB} dB during the sweep, naming that host, live with the output held under the hard clip and silent {FUSE_FADE_SECONDS} s on, and exported refused, got:\n{}", wrong.join("\n"));
}

fn held_source(rack: Vec<Row>) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(2);
    project.tracks[SOURCE].rack = rack;
    project.tracks[KEYED] = Track { rack: vec![row(&format!(r#"{{"kind":"sidechain","sourceTrack":{SOURCE}}}"#))], ..Track::audio() };
    project
}

fn keyed(project: &Project) -> (Stereo, f32, Option<Trip>) {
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
    let trip = audio.tripped();
    (heard, key_db, trip)
}

#[test]
fn a_source_row_past_the_fuse_trips_it_naming_the_source_while_its_key_runs_unheld() {
    let plain = vec![struck(Arp::DEFAULT), core(SOURCE_LEVEL)];
    let (input, plain_key_db, plain_trip) = keyed(&held_source(plain.clone()));
    let input_db = db(loudest(&input));
    assert!((plain_key_db - input_db).abs() < ROUNDING_DB, "wanted the sidechain to hear the plain source's {input_db:+.2} dBFS as its key, got {plain_key_db:+.2} dBFS");
    assert!(plain_trip.is_none(), "wanted the plain source to leave the fuse alone, got {plain_trip:?}");
    let raw_db = db(loudest(&through(row(&bell(HOT)), &input)));
    assert!(raw_db > TRIP_DB + PAST_THE_FUSE_DB, "wanted the bell at {BELL_HZ} Hz to run the held note more than {PAST_THE_FUSE_DB} dB past the fuse's +{TRIP_DB} dB through Effect on its own, got {raw_db:+.1} dBFS");
    let (_, key_db, trip) = keyed(&held_source([plain, vec![row(&bell(HOT))]].concat()));
    assert!(key_db > TRIP_DB + PAST_THE_FUSE_DB, "wanted the key a sidechain takes from a source whose row runs to {raw_db:+.1} dBFS heard unheld, as only the master's fuse judges a level, got {key_db:+.2} dBFS");
    assert!(matches!(trip, Some(Trip { host: Host::Track(SOURCE), cause: Cause::Level(_), .. })), "wanted the fuse tripped by the level and named for the source track {SOURCE}, not the keyed track {KEYED}, got {trip:?}");
}

#[test]
fn a_row_past_the_fuse_level_lowered_before_the_hard_clip_plays_sample_for_sample_and_trips_nothing() {
    let waves = [sweep()];
    let input = dry();
    let warm = through(row(&bell(WARM)), &input);
    let warm_db = db(loudest(&warm));
    assert!(warm_db > TRIP_DB && warm_db - LOWER_DB < TRIP_DB, "wanted the warm bell past the fuse's +{TRIP_DB} dB on its own and under it once lowered {LOWER_DB} dB, got {warm_db:+.2} dBFS");
    let mut apart = Vec::new();
    for host in HOSTS {
        let wanted = through(lower(), &if host == RETURN { summed(&input, &warm) } else { warm.clone() });
        let (heard, trip) = live(&swept(host, &[row(&bell(WARM))], &[lower()]), &waves, frames());
        if trip.is_some() {
            apart.push(format!("{} tripped the fuse: {trip:?}", named(host)));
        }
        for side in 0..2 {
            if let Some(at) = heard[side].iter().zip(&wanted[side]).position(|(got, want)| got != want) {
                apart.push(format!("{} side {side} from frame {at}: {} against {}", named(host), heard[side][at], wanted[side][at]));
            }
        }
    }
    assert!(apart.is_empty(), "wanted a bell lifting a full-scale sweep to {warm_db:+.1} dBFS, past the fuse's +{TRIP_DB} dB, then lowered {LOWER_DB} dB on the master, to trip nothing and play on a track, a return and the master exactly as Effect runs it alone, as the fuse judges only the level into the hard clip, got:\n{}", apart.join("\n"));
}

fn tone(name: &str, hz: f64, seconds: f64) -> Arc<Wave> {
    let pcm = (0..(seconds * SAMPLE_RATE) as usize).map(|frame| ((TAU * hz * frame as f64 / SAMPLE_RATE).sin() * f64::from(i16::MAX)).round() as i16).collect();
    Arc::new(Wave::sound(String::from(name), SAMPLE_RATE, 1, Depth::Pcm16, pcm16(pcm)))
}

fn burst() -> Arc<Wave> {
    tone(BURST_NAME, BURST_HZ, BURST_SECONDS)
}

fn clipped(name: &str, rows: &[Row], after: &[Row]) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    let mut track = Track::audio();
    track.clips.push(Clip::audio(LEAD_BEATS * TICKS_PER_BEAT, TICKS_PER_BEAT, String::from(name), String::from(name)));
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
    let (input, _) = live(&clipped(BURST_NAME, &[], &[]), &waves, frames);
    let raised = through(utility(RAISED_DB), &input);
    let played = through(effect.clone(), &raised);
    let wanted = through(lower(), &through(lower(), &played));
    let late = ((f64::from(LEAD_BEATS) * FRAMES_PER_BEAT / SAMPLE_RATE + late_seconds) * SAMPLE_RATE) as usize;
    let late_db = db(loudest(&[played[0][late..].to_vec(), played[1][late..].to_vec()]));
    let (heard, trip) = live(&clipped(BURST_NAME, &[utility(RAISED_DB), effect], &[lower(), lower()]), &waves, frames);
    let tripped = trip.map(|trip| format!("tripped the fuse: {trip:?}"));
    let apart = tripped.into_iter().chain((0..2).filter_map(|side| heard[side].iter().zip(&wanted[side]).position(|(got, want)| got != want).map(|at| format!("side {side} from {:.3} s: {} against {}", at as f64 / SAMPLE_RATE, heard[side][at], wanted[side][at])))).collect();
    (db(loudest(&raised)), late_db, apart)
}

#[test]
fn a_hot_echo_seconds_after_its_input_lowered_before_the_hard_clip_plays_sample_for_sample_and_trips_nothing() {
    let (input_db, echo_db, apart) = late_and_heard(echoing(), SECOND_ECHO_SECONDS, ECHOES_SECONDS);
    assert!(echo_db > TRIP_DB, "wanted the Delay's second echo, {SECOND_ECHO_SECONDS} s after a {input_db:+.1} dBFS burst, past the fuse's +{TRIP_DB} dB on its own, got {echo_db:+.1} dBFS");
    assert!(apart.is_empty(), "wanted a Delay whose echoes of a {input_db:+.1} dBFS burst ring at {echo_db:+.1} dBFS seconds later, lowered {} dB on the master, to trip nothing and play through the engine exactly as it runs alone, got:\n{}", 2.0 * LOWER_DB, apart.join("\n"));
}

fn tapping() -> Row {
    row(&format!(r#"{{"kind":"reverb","wet":1,"forwardLevel":0,"tap1Ms":{TAP_MS},"tap1Level":1,"tapGainDb":{TAP_GAIN_DB}}}"#))
}

#[test]
fn a_hot_reverb_tap_seconds_after_its_input_lowered_before_the_hard_clip_plays_sample_for_sample_and_trips_nothing() {
    let tap_seconds = TAP_MS * 0.001;
    let (input_db, tap_db, apart) = late_and_heard(tapping(), tap_seconds, TAPPED_SECONDS);
    assert!(tap_db > TRIP_DB, "wanted the Reverb's tap, {tap_seconds} s after a {input_db:+.1} dBFS burst, past the fuse's +{TRIP_DB} dB on its own, got {tap_db:+.1} dBFS");
    assert!(apart.is_empty(), "wanted a Reverb whose free tap sounds a {input_db:+.1} dBFS burst at {tap_db:+.1} dBFS {tap_seconds} s later, lowered {} dB on the master, to trip nothing and play through the engine exactly as it runs alone, got:\n{}", 2.0 * LOWER_DB, apart.join("\n"));
}

fn overflowing() -> Project {
    let mut project = clipped(TONE_NAME, &vec![utility(LOUDEST_UTILITY_DB); OVERFLOWING_ROWS], &[]);
    project.tracks[0].gain = 0.0;
    project
}

#[test]
fn a_row_putting_out_a_non_finite_sample_trips_the_fuse_as_broken_and_the_next_play_arms_it_again() {
    let waves = [tone(TONE_NAME, BELL_HZ, TONE_SECONDS)];
    let beats = LEAD_BEATS + 1 + TAIL_BEATS;
    let frames = (f64::from(beats) * FRAMES_PER_BEAT) as usize;
    let mut stage = live(&clipped(TONE_NAME, &[], &[]), &waves, frames).0;
    let mut broke = false;
    for _ in 0..OVERFLOWING_ROWS {
        stage = through(utility(LOUDEST_UTILITY_DB), &stage);
        broke |= stage.iter().flatten().any(|x| !x.is_finite());
    }
    assert!(broke, "wanted {OVERFLOWING_ROWS} Utilities at {LOUDEST_UTILITY_DB:+} dB in a row, run through Effect one after another, to put out a non-finite sample from a full-scale {BELL_HZ} Hz tone");
    let project = overflowing();
    let (mut audio, mut renderer) = opened(&project, &waves);
    let first = rendered(&mut renderer, frames);
    let tripped = audio.tripped();
    audio.stop();
    audio.play(0.0);
    let again = rendered(&mut renderer, frames);
    let retripped = audio.tripped();
    let (delivered, exported) = exported(&project, &waves, beats);
    let broken = |trip: Option<Trip>| matches!(trip, Some(Trip { host, cause: Cause::Broken, beat: Some(_) }) if host == TRACK);
    assert!(loudest(&first).is_finite() && loudest(&again).is_finite(), "wanted no non-finite sample to reach the output, got peaks of {} and {}", loudest(&first), loudest(&again));
    assert!(broken(tripped), "wanted a track row putting out a non-finite sample, its track's gain at zero so no level reaches the hard clip, to trip the fuse as broken and name the track, got {tripped:?}");
    assert!(broken(retripped), "wanted the next play to give every row a fresh unit and arm the fuse again, so the same rows trip it as broken once more, got {retripped:?}");
    assert!(!delivered && broken(exported), "wanted the export refused and tripped as broken by the track, got delivered {delivered} and {exported:?}");
}

fn swelling() -> Row {
    let flanger = FlangerN { feedback: 1.0, depth: 1.0, rate_hz: RATE_MIN_HZ, center_ms: FlangerN::MAX_CENTER_MS, spread: 1.0, ..FlangerN::DEFAULT };
    Row::Effect(Slot { params: Params::FlangerN(flanger), ..Slot::new(Kind::FlangerN) })
}

#[test]
fn a_flanger_n_swelling_at_full_feedback_once_its_input_has_gone_trips_the_fuse_and_falls_silent() {
    let waves = [burst()];
    let frames = (SWELL_SECONDS * SAMPLE_RATE) as usize;
    let gone = (f64::from(LEAD_BEATS) * FRAMES_PER_BEAT + BURST_SECONDS * SAMPLE_RATE).ceil() as usize;
    let (input, _) = live(&clipped(BURST_NAME, &[], &[]), &waves, frames);
    let alone = through(swelling(), &input);
    let during_db = db(loudest(&[alone[0][..gone].to_vec(), alone[1][..gone].to_vec()]));
    let after_db = db(loudest(&[alone[0][gone..].to_vec(), alone[1][gone..].to_vec()]));
    assert!(during_db < TRIP_DB && after_db > TRIP_DB, "wanted Flanger N at feedback 1, depth 1, its slowest rate, its longest centre and full spread, run through Effect on its own, under the fuse's +{TRIP_DB} dB while a full-scale {BURST_SECONDS} s burst plays and past it once the burst is gone, got {during_db:+.1} and {after_db:+.1} dBFS");
    let (heard, trip) = live(&clipped(BURST_NAME, &[swelling()], &[]), &waves, frames);
    let gone_beat = gone as f64 / FRAMES_PER_BEAT;
    let beat = match trip {
        Some(Trip { host: TRACK, cause: Cause::Level(level), beat: Some(beat) }) if level > gain(TRIP_DB) && beat > gone_beat => beat,
        other => panic!("wanted the swelling Flanger N on a track to trip the fuse with its level past +{TRIP_DB} dB after beat {gone_beat:.3}, when its input has gone, naming the track, got {other:?}"),
    };
    let top = loudest(&heard);
    assert!(top <= 1.0, "wanted the output held under the hard clip while the Flanger N swells, got a peak of {top}");
    assert_eq!(faded_after(&heard, beat), None, "wanted the output silent {FUSE_FADE_SECONDS} s after the fuse tripped at beat {beat:.3}");
}
