use bp::arp::{Arp, Articulation};
use bp::audio::{Audio, Renderer};
use bp::core::Params;
use bp::core::params::Envelope;
use bp::fx::params::{Lookahead, Sidechain, Utility};
use bp::fx::{Kind, Params as FxParams, Slot};
use bp::project::{Clip, Note, Project, Row, TICKS_PER_BEAT, Timing, Track, VELOCITY, order};
use std::f64::consts::PI;
use support::{BLOCK, SAMPLE_RATE, channels_apart, core_layer, midi, peak_of};

const PITCH: u8 = 45;
const LEVEL: f64 = 0.25;
const BEATS: i32 = 16;
const FADE: usize = 960;
const CHANGE: usize = 96 * BLOCK;
const TURN: usize = 2 * BLOCK;
const WINDOW: usize = 2400;
const HEARD: usize = CHANGE + SETTLED + 3 * WINDOW;
const BOOST_DB: f64 = 6.0;
const LOOKAHEAD_MS: f64 = 5.0;
const SETTLED: usize = 12_000;
const CREST: f32 = 0.5;
const CLOSE: f32 = 1e-6;
const WARMING: usize = 64;
const MUTE: usize = 64;
const EFFECT_ROW: usize = 2;

struct Session {
    audio: Audio,
    renderer: Renderer,
    out: [Vec<f32>; 2],
}

impl Session {
    fn playing(project: &Project) -> Session {
        let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
        renderer.patient();
        renderer.start_workers(0, || None);
        audio.sync(project, None, &[], &[]);
        audio.play(0.0);
        Session { audio, renderer, out: [Vec::new(), Vec::new()] }
    }

    fn to(&mut self, frame: usize) {
        let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
        while self.out[0].len() < frame {
            let n = BLOCK.min(frame - self.out[0].len());
            self.renderer.render(&mut l[..n], &mut r[..n]);
            self.out[0].extend_from_slice(&l[..n]);
            self.out[1].extend_from_slice(&r[..n]);
        }
    }
}

fn heard(first: &Project, edits: &[(usize, &Project)]) -> [Vec<f32>; 2] {
    let mut session = Session::playing(first);
    for (at, project) in edits {
        session.to(*at);
        session.audio.sync(project, None, &[], &[]);
    }
    session.to(HEARD);
    session.out
}

fn sine() -> Params {
    let mut patch = Params::DEFAULT;
    patch.osc1.levels = [0.0, 0.0, 0.0, 1.0];
    patch.phase_random = 0.0;
    patch.amp = Envelope { attack_ms: 1.0, decay_ms: 1.0, sustain: 1.0, release_ms: 1.0, ..Envelope::DEFAULT };
    patch
}

fn utility(latency: bool, bypass: bool) -> Row {
    let params = Utility { gain_db: BOOST_DB, limit: latency, lookahead_ms: LOOKAHEAD_MS, ceiling_db: 0.0, ..Utility::DEFAULT };
    Row::Effect(Slot { bypass, params: FxParams::Utility(params), ..Slot::new(Kind::Utility) })
}

fn song(rows: Vec<Row>) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    let track = &mut project.tracks[0];
    track.rack = vec![midi(Arp::DEFAULT), Row::Core(core_layer(LEVEL, sine()))];
    track.rack.extend(rows);
    let note = Note { pitch: PITCH, start: 0.0, length: BEATS as f32, velocity: VELOCITY, articulation: Articulation::PLAIN };
    track.clips = vec![Clip { start: 0, length: BEATS * TICKS_PER_BEAT, label: String::new(), notes: vec![note], file: None }];
    project.seed();
    project.identify();
    project
}

fn bypassed(project: &Project, bypass: bool) -> Project {
    let mut edited = project.clone();
    edited.tracks[0].rack[EFFECT_ROW].set_bypass(bypass);
    edited
}

fn limited(project: &Project) -> Project {
    let mut edited = project.clone();
    if let Row::Effect(Slot { params: FxParams::Utility(params), .. }) = &mut edited.tracks[0].rack[EFFECT_ROW] {
        params.limit = true;
    }
    edited
}

fn latency_of(project: &Project) -> usize {
    project.tracks[0].rack[EFFECT_ROW].latency(SAMPLE_RATE)
}

fn raised(at: usize) -> f32 {
    if at == 0 {
        0.0
    } else if at >= FADE {
        1.0
    } else {
        (0.5 - 0.5 * (PI * at as f64 / FADE as f64).cos()) as f32
    }
}

fn spliced(k: usize) -> f32 {
    if k >= MUTE { 0.0 } else { (0.5 + 0.5 * (PI * k as f64 / MUTE as f64).cos()) as f32 }
}

fn steepest(samples: &[f32]) -> f32 {
    samples.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0, f32::max)
}

fn assert_no_click(out: &[f32], change: usize, settled: usize, what: &str) {
    let crest = out[change].abs() / peak_of(&out[change - WINDOW..change]);
    assert!(crest > CREST, "{what}: wanted the change at frame {change} to land near a crest of the sine, where a step would show, got {crest:.3} of its peak");
    let steady = steepest(&out[change - WINDOW..change]).max(steepest(&out[settled..settled + WINDOW]));
    let (across, at) = (change - 1..settled).map(|frame| ((out[frame + 1] - out[frame]).abs(), frame + 1)).fold((0.0f32, change), |most, next| if next.0 > most.0 { next } else { most });
    assert!(across <= steady, "{what}: wanted no sample-to-sample jump from frame {change} to {settled} larger than the steady sine's largest, {steady}, got {across} at frame {at}");
}

fn assert_same_from(got: &[f32], wanted: &[f32], from: usize, what: &str) {
    let apart = (from..got.len().min(wanted.len())).find(|&frame| got[frame] != wanted[frame]);
    assert!(apart.is_none() && got.len() == wanted.len(), "{what}: wanted the output sample for sample as wanted from frame {from}, first apart at frame {apart:?}: got {:?} wanted {:?}", apart.map(|at| got[at]), apart.map(|at| wanted[at]));
}

fn assert_until(got: &[f32], wanted: &[f32], until: usize, what: &str) {
    let apart = (0..until).find(|&frame| got[frame] != wanted[frame]);
    assert!(apart.is_none(), "{what}: wanted the output sample for sample as wanted up to frame {until}, first apart at frame {apart:?}");
}

fn assert_crossfade(got: &[f32], from: &[f32], to: &[f32], start: usize, share: impl Fn(usize) -> f32, frames: usize, what: &str) {
    let mut worst = (0.0f32, start);
    for frame in start..start + frames {
        let kept = share(frame - start);
        let wanted = from[frame] * kept + to[frame] * (1.0 - kept);
        let off = (got[frame] - wanted).abs();
        if off > worst.0 {
            worst = (off, frame);
        }
    }
    assert!(worst.0 <= CLOSE, "{what}: wanted frames {start} to {} to crossfade by the raised cosine, got {} off at frame {}", start + frames, worst.0, worst.1);
}

#[test]
fn a_row_bypassed_while_playing_crossfades_to_its_input_over_960_frames_of_raised_cosine() {
    let on = song(vec![utility(false, false)]);
    let off = bypassed(&on, true);
    let (wet, dry, toggled) = (heard(&on, &[]), heard(&off, &[]), heard(&on, &[(CHANGE, &off)]));
    for channel in 0..2 {
        assert_until(&toggled[channel], &wet[channel], CHANGE, "before the bypass");
        assert_crossfade(&toggled[channel], &wet[channel], &dry[channel], CHANGE, |frame| raised(FADE - 1 - frame), FADE, "the bypass fade");
        assert_same_from(&toggled[channel], &dry[channel], CHANGE + FADE, "after the bypass fade, the row's input");
    }
    assert_no_click(&toggled[0], CHANGE, CHANGE + FADE, "a +6 dB Utility bypassed");
}

#[test]
fn a_row_bypassed_and_turned_back_on_mid_fade_turns_around_and_plays_on_as_if_never_bypassed() {
    let on = song(vec![utility(false, false)]);
    let off = bypassed(&on, true);
    let (wet, dry, toggled) = (heard(&on, &[]), heard(&off, &[]), heard(&on, &[(CHANGE, &off), (CHANGE + TURN, &on)]));
    let share = |frame: usize| if frame < TURN { raised(FADE - 1 - frame) } else { raised(FADE - TURN + frame - TURN + 1) };
    let back = 2 * TURN;
    for channel in 0..2 {
        assert_crossfade(&toggled[channel], &wet[channel], &dry[channel], CHANGE, share, back, "the bypass fade turned around");
        assert_same_from(&toggled[channel], &wet[channel], CHANGE + back, "after the fade came back up, the running effect");
    }
    assert_no_click(&toggled[0], CHANGE, CHANGE + back, "a +6 dB Utility bypassed and turned back on mid-fade");
}

#[test]
fn a_row_bypassed_from_the_first_block_plays_as_if_it_were_not_in_the_rack() {
    let plain = song(Vec::new());
    let mut held = plain.clone();
    held.tracks[0].rack.push(utility(false, true));
    let [left, right] = channels_apart(&heard(&held, &[]), &heard(&plain, &[]));
    assert!(left.is_none() && right.is_none(), "wanted a bypassed Utility with no latency to play the rack's sound sample for sample as a rack without it, first apart at frame {left:?} left and {right:?} right");
}

#[test]
fn a_bypassed_row_with_latency_keeps_it_and_plays_its_input_that_much_late() {
    let plain = song(Vec::new());
    let on = song(vec![utility(true, false)]);
    let off = bypassed(&on, true);
    let latency = latency_of(&on);
    assert!(latency > 0, "wanted the limiting Utility to carry a latency");
    let (wanted, got) = (Timing::of(&on, SAMPLE_RATE), Timing::of(&off, SAMPLE_RATE));
    assert_eq!((got.tracks[0].latency, got.output), (wanted.tracks[0].latency, wanted.output), "wanted the bypassed row to keep the {latency} frames its track reports on");
    assert_eq!(got.tracks[0].latency, latency, "wanted the track as late as its one row");
    let (dry, late) = (heard(&plain, &[]), heard(&off, &[]));
    for channel in 0..2 {
        let early = peak_of(&late[channel][..latency]);
        assert!(early == 0.0, "wanted the first {latency} frames silent, the bypass line still filling, got a peak of {early}");
        let apart = (latency..HEARD).find(|&frame| late[channel][frame].to_bits() != dry[channel][frame - latency].to_bits());
        assert!(apart.is_none(), "wanted the bypassed row to play its input exactly {latency} frames late, first apart at frame {apart:?}");
    }
}

#[test]
fn bypassing_a_row_with_latency_waits_out_its_latency_then_crossfades_with_the_timing_unmoved() {
    let on = song(vec![utility(true, false)]);
    let off = bypassed(&on, true);
    let latency = latency_of(&on);
    let (wet, dry, toggled) = (heard(&on, &[]), heard(&off, &[]), heard(&on, &[(CHANGE, &off)]));
    for channel in 0..2 {
        assert_until(&toggled[channel], &wet[channel], CHANGE + latency, "before the bypass and through the row's latency");
        assert_crossfade(&toggled[channel], &wet[channel], &dry[channel], CHANGE + latency, |frame| raised(FADE - 1 - frame), FADE, "the bypass fade after the latency");
        assert_same_from(&toggled[channel], &dry[channel], CHANGE + latency + FADE, "after the bypass fade, the input that much late");
    }
    assert_no_click(&toggled[0], CHANGE, CHANGE + latency + FADE, "a limiting +6 dB Utility bypassed");
}

#[test]
fn a_row_with_latency_brought_back_from_bypass_waits_out_its_latency_then_plays_as_one_never_bypassed() {
    let on = song(vec![utility(true, false)]);
    let off = bypassed(&on, true);
    let latency = latency_of(&on);
    let (wet, dry, toggled) = (heard(&on, &[]), heard(&off, &[]), heard(&off, &[(CHANGE, &on)]));
    for channel in 0..2 {
        assert_until(&toggled[channel], &dry[channel], CHANGE + latency, "before the row comes back and through its latency");
        assert_crossfade(&toggled[channel], &wet[channel], &dry[channel], CHANGE + latency + WARMING, |frame| raised(WARMING + frame + 1), FADE - WARMING, "the fade back in after the latency and the fresh unit's splice");
        assert_same_from(&toggled[channel], &wet[channel], CHANGE + latency + FADE, "after the fade in, the row as if never bypassed");
    }
    assert_no_click(&toggled[0], CHANGE, CHANGE + latency + FADE, "a limiting +6 dB Utility brought back");
}

#[test]
fn a_bypassed_row_whose_latency_changes_settles_to_its_input_late_by_the_new_latency() {
    let plain = bypassed(&song(vec![utility(false, false)]), true);
    let late = limited(&plain);
    let (before, steady, changed) = (heard(&plain, &[]), heard(&late, &[]), heard(&plain, &[(CHANGE, &late)]));
    for channel in 0..2 {
        assert_until(&changed[channel], &before[channel], CHANGE, "before the bypassed row takes a latency");
        assert_same_from(&changed[channel], &steady[channel], CHANGE + SETTLED, "a quarter second after the bypassed row took LIMIT, the input as late as a row bypassed with LIMIT from the start plays it");
    }
}

#[test]
fn a_bypassed_row_whose_latency_changes_falls_silent_over_the_hosts_64_frame_mute_rises_on_its_input_then_crossfades_it_late_by_the_new_latency() {
    let plain = bypassed(&song(vec![utility(false, false)]), true);
    let late = limited(&plain);
    let latency = latency_of(&late);
    assert!(latency > MUTE, "wanted the new latency longer than the mute's rise, got {latency}");
    let (before, steady, changed) = (heard(&plain, &[]), heard(&late, &[]), heard(&plain, &[(CHANGE, &late)]));
    let (filled, settled) = (CHANGE + MUTE + latency, CHANGE + MUTE + latency + FADE - 1);
    for channel in 0..2 {
        let (dry, got) = (&before[channel], &changed[channel]);
        assert_until(got, dry, CHANGE, "before the bypassed row takes a latency");
        let off = (0..MUTE).map(|k| (got[CHANGE + k] - dry[CHANGE + k] * spliced(k)).abs()).fold(0.0f32, f32::max);
        assert!(off <= CLOSE, "wanted the input to fall over the mute's 64 frames of raised cosine, got {off} off");
        assert!(got[CHANGE + MUTE] == 0.0, "wanted the mute's bottom, the new timing's first frame, silent, got {}", got[CHANGE + MUTE]);
        let off = (0..MUTE).map(|k| (got[CHANGE + MUTE + k] - dry[CHANGE + MUTE + k] * (1.0 - spliced(k))).abs()).fold(0.0f32, f32::max);
        assert!(off <= CLOSE, "wanted the input at its own time, never early, late or twice, to rise over the mute's 64 frames, got {off} off");
        let early = (CHANGE + 2 * MUTE..filled).find(|&frame| got[frame] != dry[frame]);
        assert!(early.is_none(), "wanted the input undelayed while the bypass line fills its {latency} frames, first apart at frame {early:?}");
        let off = (filled..settled).map(|frame| (got[frame] - (dry[frame] + raised(frame - filled + 1) * (dry[frame - latency] - dry[frame]))).abs()).fold(0.0f32, f32::max);
        assert!(off <= CLOSE, "wanted the undelayed input to crossfade to the input {latency} frames late over 960 frames of raised cosine, got {off} off");
        assert_same_from(got, &steady[channel], settled, "after the crossfade, a row bypassed with the new latency from the start");
    }
    let out = &changed[0];
    let crest = out[CHANGE].abs() / peak_of(&out[CHANGE - WINDOW..CHANGE]);
    assert!(crest > CREST, "wanted the mute to begin near a crest of the sine, where a step would show, got {crest:.3} of its peak");
    let peak = peak_of(&out[CHANGE - WINDOW..CHANGE]).max(peak_of(&out[settled..settled + WINDOW]));
    let sine = steepest(&out[CHANGE - WINDOW..CHANGE]).max(steepest(&out[settled..settled + WINDOW]));
    let turn = (0..MUTE).map(|k| spliced(k) - spliced(k + 1)).fold(0.0f32, f32::max);
    let bound = sine + peak * turn;
    let (across, at) = (CHANGE - 1..settled).map(|frame| ((out[frame + 1] - out[frame]).abs(), frame + 1)).fold((0.0f32, CHANGE), |most, next| if next.0 > most.0 { next } else { most });
    assert!(across <= bound, "wanted no jump beyond what the mute's fade makes on the sine, its steepest {sine} plus its peak {peak} times the fade's steepest step {turn}, {bound}, got {across} at frame {at}");
}

#[test]
fn a_bypassed_keyed_row_keeps_its_key_track_first_and_the_songs_timing() {
    let mut project = song(Vec::new());
    let mut key = Track::blank();
    key.rack = project.tracks[0].rack.clone();
    project.tracks.push(key);
    let mut slot = Slot { params: FxParams::Sidechain(Sidechain { lookahead: Lookahead::Ms5, ..Sidechain::DEFAULT }), ..Slot::new(Kind::Sidechain) };
    slot.wire(Some(1), false);
    project.tracks[0].rack.push(Row::Effect(slot));
    project.seed();
    project.identify();
    let mut off = project.clone();
    off.tracks[0].rack[EFFECT_ROW].set_bypass(true);
    assert_eq!(order(&project), [1, 0], "wanted the key's track rendered before the track keyed from it");
    assert_eq!(order(&off), order(&project), "wanted the bypassed keyed row to keep its key's track first");
    assert_eq!(Timing::of(&off, SAMPLE_RATE), Timing::of(&project, SAMPLE_RATE), "wanted bypassing the keyed row to move no line of the song's timing");
}

