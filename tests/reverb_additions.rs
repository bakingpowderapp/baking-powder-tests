use bp::arp::Arp;
use bp::audio::Audio;
use bp::core::Params as CoreParams;
use bp::core::params::Envelope;
use bp::fx::params::{Reverb, Tank, Utility};
use bp::fx::{Kind, Params, Slot};
use bp::project::{Project, Row, VELOCITY};
use support::{AUDIBLE, BLOCK, SAMPLE_RATE, SILENT, core_layer, frames, midi, peak_of};

const MID_KEY: u8 = 60;
const HIGH_KEY: u8 = 108;
const SIZE: f64 = 0.25;
const DECAY_S: f64 = 1.0;
const HIGH_DAMP_HZ: f64 = 1500.0;
const SOFT_MS: f64 = 50.0;
const NOTE_SECONDS: f64 = 0.2;
const RENDER_SECONDS: f64 = 1.6;
const STEP_SECONDS: f64 = 0.1;
const LATE: (f64, f64) = (0.4, 1.4);
const FULL_RATE: f64 = 60.0;
const RATE_TOLERANCE: f64 = 0.4;
const ALIKE: f64 = 0.3;
const HALVED_AT_LEAST: f64 = 1.5;
const CLICK_SECONDS: f64 = 0.01;
const BURST_MS: f64 = 3.0;
const FRONT_SECONDS: f64 = 0.04;
const TAIL_SECONDS: f64 = 0.5;
const CENTRED_DB: f64 = 3.0;
const LEFT_AT_LEAST_DB: f64 = 6.0;
const HALL_DECAY_S: f64 = 2.0;
const HALL_RENDER_SECONDS: f64 = 1.6;
const ENVELOPE_SECONDS: f64 = 0.005;
const HALL_PEAK_BY_SECONDS: f64 = 0.06;
const FROZEN_DECAY_S: f64 = 0.3;
const FREEZE_AT: f64 = 0.5;
const FREEZE_RENDER_SECONDS: f64 = 1.5;
const HELD: (f64, f64) = (0.1, 1.2);
const HOLDS_WITHIN_DB: f64 = 6.0;
const BURST: f32 = 2.0;
const BOOSTED_DECAY_S: f64 = 0.1;
const BOOSTED_SIZE: f64 = 4.0;
const QUIETER_THAN_DRY_TIMES: f32 = 2.0;

fn sine() -> CoreParams {
    let mut patch = CoreParams::DEFAULT;
    patch.osc1.levels = [0.0, 0.0, 0.0, 1.0];
    patch.amp = Envelope { attack_ms: SOFT_MS, decay_ms: 1.0, sustain: 1.0, release_ms: SOFT_MS, ..Envelope::DEFAULT };
    patch
}

fn click() -> CoreParams {
    let mut patch = CoreParams::DEFAULT;
    patch.osc1.level = 0.0;
    patch.noise.on = true;
    patch.noise.level = 1.0;
    patch.amp = Envelope { attack_ms: 1.0, decay_ms: 1.0, sustain: 0.0, release_ms: 1.0, ..Envelope::DEFAULT };
    patch
}

fn burst() -> CoreParams {
    let mut patch = CoreParams::DEFAULT;
    patch.osc1.level = 0.0;
    patch.noise.on = true;
    patch.noise.level = 1.0;
    let short = Envelope { attack_ms: 1.0, decay_ms: BURST_MS, sustain: 0.0, release_ms: 1.0, ..Envelope::DEFAULT };
    patch.amp = short;
    patch
}

fn bare(decay_s: f64, size: f64) -> Reverb {
    Reverb { decay_s, size, pre_delay_ms: 0.0, mod_depth: 0.0, ..Reverb::DEFAULT }
}

fn row(params: Reverb) -> Row {
    Row::Effect(Slot { wet: 1.0, params: Params::Reverb(params), ..Slot::new(Kind::Reverb) })
}

fn hard_left() -> Row {
    Row::Effect(Slot { wet: 1.0, params: Params::Utility(Utility { balance: -1.0, ..Utility::DEFAULT }), ..Slot::new(Kind::Utility) })
}

fn project(patch: CoreParams, rows: Vec<Row>) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = [midi(Arp::DEFAULT), Row::Core(core_layer(1.0, patch))].into_iter().chain(rows).collect();
    project
}

fn open(project: &Project) -> (Audio, bp::audio::Renderer) {
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
    renderer.patient();
    renderer.start_workers(0, || None);
    audio.sync(project, None, &[], &[]);
    (audio, renderer)
}

fn render_to(renderer: &mut bp::audio::Renderer, left: &mut Vec<f32>, right: &mut Vec<f32>, seconds: f64) {
    let end = frames(seconds);
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    while left.len() < end {
        let n = BLOCK.min(end - left.len());
        renderer.render(&mut l[..n], &mut r[..n]);
        left.extend_from_slice(&l[..n]);
        right.extend_from_slice(&r[..n]);
    }
}

fn played(project: &Project, key: u8, note_seconds: f64, seconds: f64) -> (Vec<f32>, Vec<f32>) {
    let (audio, mut renderer) = open(project);
    audio.note_on(0, key, VELOCITY);
    let (mut left, mut right) = (Vec::new(), Vec::new());
    render_to(&mut renderer, &mut left, &mut right, note_seconds);
    audio.note_off(0, key);
    render_to(&mut renderer, &mut left, &mut right, seconds);
    (left, right)
}

fn energy(samples: &[f32]) -> f64 {
    samples.iter().map(|&x| f64::from(x) * f64::from(x)).sum()
}

fn db(ratio: f64) -> f64 {
    10.0 * ratio.max(1e-30).log10()
}

fn rms_db(samples: &[f32], from: f64) -> f64 {
    let span = &samples[frames(from)..frames(from + STEP_SECONDS)];
    db(energy(span) / span.len() as f64)
}

fn rate(samples: &[f32], (from, to): (f64, f64)) -> f64 {
    let points: Vec<(f64, f64)> = (0..).map(|k| from + k as f64 * STEP_SECONDS).take_while(|at| *at < to).map(|at| (at, rms_db(samples, at))).collect();
    let n = points.len() as f64;
    let (mean_t, mean_db) = (points.iter().map(|(t, _)| t).sum::<f64>() / n, points.iter().map(|(_, db)| db).sum::<f64>() / n);
    let slope = points.iter().map(|(t, db)| (t - mean_t) * (db - mean_db)).sum::<f64>() / points.iter().map(|(t, _)| (t - mean_t).powi(2)).sum::<f64>();
    -slope
}

fn expect_rate(got: f64, wanted: f64, what: &str) {
    assert!((got - wanted).abs() < RATE_TOLERANCE * wanted, "wanted {what} to fall about {wanted:.0} dB a second, got {got:.1}");
}

fn treble_tail(key: u8, damping_hz: f64) -> Vec<f32> {
    let params = Reverb { damping_hz, ..bare(DECAY_S, SIZE) };
    played(&project(sine(), vec![row(params)]), key, NOTE_SECONDS, RENDER_SECONDS).0
}

fn onset(left: &[f32], right: &[f32]) -> usize {
    left.iter().zip(right).position(|(l, r)| l.abs() > SILENT || r.abs() > SILENT).expect("wanted the tail to sound")
}

fn front_balance_db(tank: Tank, stereo: f64) -> f64 {
    let params = Reverb { tank, stereo, ..bare(DECAY_S, 0.5) };
    let (left, right) = played(&project(click(), vec![hard_left(), row(params)]), MID_KEY, CLICK_SECONDS, TAIL_SECONDS);
    let start = onset(&left, &right);
    let end = (start + frames(FRONT_SECONDS)).min(left.len());
    db(energy(&left[start..end]) / energy(&right[start..end]))
}

fn middle(left: &[f32], right: &[f32]) -> Vec<f32> {
    left.iter().zip(right).map(|(l, r)| 0.5 * (l + r)).collect()
}

fn envelope_peak_seconds(left: &[f32], right: &[f32]) -> f64 {
    let window = frames(ENVELOPE_SECONDS);
    let start = onset(left, right);
    let mid = middle(left, right);
    let mut loudest = (0.0, start);
    let mut at = start;
    while at + window <= mid.len() {
        let power = energy(&mid[at..at + window]);
        if power > loudest.0 {
            loudest = (power, at);
        }
        at += window;
    }
    (loudest.1 - start) as f64 / SAMPLE_RATE
}

fn hall(tank: Tank) -> Project {
    project(burst(), vec![row(Reverb { tank, decay_s: HALL_DECAY_S, pre_delay_ms: 0.0, mod_depth: 0.0, ..Reverb::DEFAULT })])
}

#[test]
fn with_high_damp_off_the_treble_and_the_mid_decay_alike() {
    let high = rate(&treble_tail(HIGH_KEY, Reverb::DEFAULT.damping_hz), LATE);
    let mid = rate(&treble_tail(MID_KEY, Reverb::DEFAULT.damping_hz), LATE);
    expect_rate(mid, FULL_RATE, "a 262 Hz tail at a decay of 1 s");
    assert!((high - mid).abs() < ALIKE * mid, "wanted a 4 kHz tail to fall as fast as the 262 Hz one with HIGH DAMP off, got {high:.1} against {mid:.1} dB a second");
}

#[test]
fn a_high_damp_makes_the_treble_die_faster_while_the_mid_keeps_its_time() {
    let whole = rate(&treble_tail(HIGH_KEY, Reverb::DEFAULT.damping_hz), LATE);
    let damped = rate(&treble_tail(HIGH_KEY, HIGH_DAMP_HZ), LATE);
    assert!(damped > HALVED_AT_LEAST * whole, "wanted a 4 kHz tail with HIGH DAMP at {HIGH_DAMP_HZ} Hz to fall at least {HALVED_AT_LEAST} times as fast as with it off, got {damped:.1} against {whole:.1} dB a second");
    expect_rate(rate(&treble_tail(MID_KEY, HIGH_DAMP_HZ), LATE), FULL_RATE, &format!("a 262 Hz tail with HIGH DAMP at {HIGH_DAMP_HZ} Hz"));
}

#[test]
fn a_hard_left_sound_starts_its_tail_in_the_centre_without_the_stereo_input_and_on_the_left_with_it() {
    for tank in [Tank::Plate, Tank::Hall] {
        let summed = front_balance_db(tank, 0.0);
        assert!(summed.abs() < CENTRED_DB, "wanted the {tank:?} tank's first {FRONT_SECONDS} s balanced with the stereo input off, got {summed:+.1} dB left over right");
        let kept = front_balance_db(tank, 1.0);
        assert!(kept > LEFT_AT_LEAST_DB, "wanted the {tank:?} tank's first {FRONT_SECONDS} s at least {LEFT_AT_LEAST_DB} dB left with the stereo input on, got {kept:+.1} dB");
    }
}

#[test]
fn the_hall_tank_peaks_within_sixty_milliseconds_and_decays_at_its_knob() {
    let (plate_l, plate_r) = played(&hall(Tank::Plate), MID_KEY, CLICK_SECONDS, HALL_RENDER_SECONDS);
    let (hall_l, hall_r) = played(&hall(Tank::Hall), MID_KEY, CLICK_SECONDS, HALL_RENDER_SECONDS);
    let plate_peak = envelope_peak_seconds(&plate_l, &plate_r);
    let hall_peak = envelope_peak_seconds(&hall_l, &hall_r);
    assert!(hall_peak < HALL_PEAK_BY_SECONDS && hall_peak < plate_peak, "wanted the hall's middle to peak within {HALL_PEAK_BY_SECONDS} s and before the plate's, got {hall_peak:.3} s against the plate's {plate_peak:.3}");
    expect_rate(rate(&middle(&hall_l, &hall_r), LATE), FULL_RATE / HALL_DECAY_S, "the hall's tail at a decay of 2 s");
}

#[test]
fn a_frozen_hall_neither_bursts_nor_fades() {
    let before_freeze = project(click(), vec![row(Reverb { tank: Tank::Hall, ..bare(FROZEN_DECAY_S, 1.0) })]);
    let frozen = project(click(), vec![row(Reverb { tank: Tank::Hall, freeze: true, ..bare(FROZEN_DECAY_S, 1.0) })]);
    let (mut audio, mut renderer) = open(&before_freeze);
    audio.note_on(0, MID_KEY, VELOCITY);
    let (mut left, mut right) = (Vec::new(), Vec::new());
    render_to(&mut renderer, &mut left, &mut right, FREEZE_AT);
    let before = peak_of(&left);
    assert!(before > AUDIBLE, "wanted the hall to sound before the freeze, got a peak of {before}");
    audio.sync(&frozen, None, &[], &[]);
    render_to(&mut renderer, &mut left, &mut right, FREEZE_AT + FREEZE_RENDER_SECONDS);
    let loudest = peak_of(&left[frames(FREEZE_AT)..]);
    assert!(loudest < BURST * before, "wanted the frozen hall to hold near its level, got a peak of {loudest} against {before} before the freeze");
    let early = rms_db(&left, FREEZE_AT + HELD.0);
    let late = rms_db(&left, FREEZE_AT + HELD.1);
    assert!((early - late).abs() < HOLDS_WITHIN_DB, "wanted the frozen hall to hold within {HOLDS_WITHIN_DB} dB over a second, got {early:.1} dB then {late:.1}");
}






#[test]
fn a_short_hall_at_a_large_size_stays_under_its_source() {
    let params = Reverb { tank: Tank::Hall, size: BOOSTED_SIZE, decay_s: BOOSTED_DECAY_S, pre_delay_ms: 0.0, mod_depth: 0.0, ..Reverb::DEFAULT };
    let (wet_l, wet_r) = played(&project(burst(), vec![row(params)]), MID_KEY, CLICK_SECONDS, TAIL_SECONDS);
    let (dry_l, dry_r) = played(&project(burst(), vec![]), MID_KEY, CLICK_SECONDS, TAIL_SECONDS);
    let (wet, dry) = (peak_of(&wet_l).max(peak_of(&wet_r)), peak_of(&dry_l).max(peak_of(&dry_r)));
    assert!(wet < QUIETER_THAN_DRY_TIMES * dry, "wanted a hall at {BOOSTED_DECAY_S} s and size {BOOSTED_SIZE} to peak under {QUIETER_THAN_DRY_TIMES} times its source, got {wet} against {dry}");
}













