use bp::face::{Face, Faced, PITCH, READOUT_ROWS};
use bp::fx::params::reverb::PARAMS;
use bp::fx::params::{Filter, Reverb, Tank};
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};
use bp::json::{self, Json};
use bp::project::Row;
use std::f64::consts::TAU;
use support::{SAMPLE_RATE, frames, peak_of, worst_delta};

const BPM: f64 = 120.0;
const BLOCK: usize = 256;
const MAX_FRAMES: usize = 1024;
const SEED: u64 = 0x5EED_0000_0000_0001;
const LEVEL: f64 = 0.5;
const BURST_SECONDS: f64 = 0.05;
const TAIL_SECONDS: f64 = 1.0;
const DRY_KEPT: f32 = 0.8;
const SAME: f32 = 1e-6;
const SWITCH_BLOCKS: usize = 96;
const FADE_SECONDS: f64 = 0.1;
const FADE_TOLERANCE: f32 = 1e-4;
const GONE: f32 = 1e-6;
const STILL_RINGING: f32 = 1e-3;
const CLICK_WINDOW_SECONDS: f64 = 0.2;
const NO_SHARPER_THAN: f32 = 1.5;
const LOW_HZ: f64 = 80.0;
const HIGH_HZ: f64 = 8000.0;
const CUT_HZ: f64 = 1000.0;
const CUT_AT_LEAST_DB: f64 = 20.0;
const TAP_MS: f64 = 100.0;
const LONG_PRE_DELAY_MS: f64 = 300.0;
const LANDS_WITHIN: usize = 2;
const TAP_GAIN_DB: f64 = -12.0;
const GAIN_WITHIN_DB: f64 = 0.1;
const QUARTER_AT_120_MS: f64 = 500.0;
const FREEZE_AT_SECONDS: f64 = 0.5;
const FROZEN_SECONDS: f64 = 2.0;
const HELD: (f64, f64) = (0.2, 1.4);
const HOLDS_WITHIN_DB: f64 = 6.0;
const BURSTS_PAST: f32 = 2.0;
const THAWED_DECAY_S: f64 = 0.5;
const THAWED_FALL_DB: f64 = 30.0;
const RMS_SECONDS: f64 = 0.1;
const HEARD_DB: f64 = -60.0;

type Stereo = [Vec<f32>; 2];

struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
    }
}

fn burst(seconds: f64) -> Stereo {
    let mut dice = Dice(SEED);
    let loud = frames(BURST_SECONDS);
    [0, 1].map(|_| (0..frames(seconds)).map(|frame| if frame < loud { (LEVEL * dice.roll()) as f32 } else { 0.0 }).collect())
}

fn tone(hz: f64, seconds: f64) -> Stereo {
    [0.0, 0.25].map(|turn| (0..frames(seconds)).map(|frame| (LEVEL * (TAU * (hz * frame as f64 / SAMPLE_RATE + turn)).sin()) as f32).collect())
}

fn impulse(left: f32, right: f32, seconds: f64) -> Stereo {
    [left, right].map(|first| {
        let mut side = vec![0.0; frames(seconds)];
        side[0] = first;
        side
    })
}

fn slot(params: Reverb) -> Slot {
    Slot { wet: 1.0, params: Params::Reverb(params), ..Slot::new(Kind::Reverb) }
}

fn still(params: Reverb) -> Reverb {
    Reverb { mod_depth: 0.0, ..params }
}

fn run(effect: &mut Effect, slot: &Slot, heard: &mut Stereo, from: usize, to: usize) {
    let [left, right] = heard;
    let mut done = from;
    while done < to {
        let n = BLOCK.min(to - done);
        let clock = Clock { sample_rate: SAMPLE_RATE, bpm: BPM, beat: Some(Beat { anchor: 0.0, since: done as i64, frames_per_beat: SAMPLE_RATE * 60.0 / BPM }) };
        effect.process(&mut left[done..done + n], &mut right[done..done + n], slot, &clock);
        done += n;
    }
}

fn played(slot: &Slot, input: &Stereo) -> Stereo {
    let mut heard = input.clone();
    run(&mut Effect::new(Kind::Reverb, SAMPLE_RATE, MAX_FRAMES), slot, &mut heard, 0, input[0].len());
    heard
}

fn switched(first: &Slot, then: &Slot, at: usize, input: &Stereo) -> Stereo {
    let mut heard = input.clone();
    let mut effect = Effect::new(Kind::Reverb, SAMPLE_RATE, MAX_FRAMES);
    run(&mut effect, first, &mut heard, 0, at);
    run(&mut effect, then, &mut heard, at, input[0].len());
    heard
}

fn energy(samples: &[f32]) -> f64 {
    samples.iter().map(|&x| f64::from(x) * f64::from(x)).sum()
}

fn db(ratio: f64) -> f64 {
    10.0 * ratio.max(1e-30).log10()
}

fn rms_db(samples: &[f32], from: f64) -> f64 {
    let span = &samples[frames(from)..frames(from + RMS_SECONDS)];
    db(energy(span) / span.len() as f64)
}

fn sharpest(samples: &[f32]) -> f32 {
    samples.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0, f32::max)
}

fn loudest_at(samples: &[f32]) -> usize {
    samples.iter().enumerate().fold((0, 0.0f32), |best, (at, x)| if x.abs() > best.1 { (at, x.abs()) } else { best }).0
}

fn reopened(row: &Row) -> Slot {
    let written = row.to_json().write();
    let parsed = json::parse(&written).unwrap_or_else(|| panic!("wanted the reverb row to write valid JSON, got {written}"));
    let Some(Row::Effect(slot)) = Row::from_json(&parsed) else { panic!("wanted the reverb row to read back as an effect from {written}") };
    slot
}

fn reverb_of(slot: &Slot) -> Reverb {
    match &slot.params {
        Params::Reverb(p) => *p,
        _ => panic!("wanted a reverb, got {:?}", slot.kind()),
    }
}

fn cutoff(json: &Json, filter: &str) -> Option<f64> {
    json.get(filter).and_then(|inner| inner.get("cutoffHz")).and_then(Json::as_f64)
}

#[test]
fn a_new_reverb_row_starts_a_fifth_wet_and_a_bare_one_opens_the_same() {
    assert_eq!(Reverb::STARTING_WET, 0.2, "wanted a new reverb to start at 20% wet");
    assert_eq!(Slot::new(Kind::Reverb).wet, Reverb::STARTING_WET, "wanted a new Reverb row at its starting wet");
    for kind in [Kind::Delay, Kind::Eq, Kind::Compressor, Kind::Utility] {
        assert_eq!(Slot::new(kind).wet, 1.0, "wanted a new {} row at full wet, as before", kind.label());
    }
    let bare = json::parse(r#"{"kind": "reverb"}"#).expect("wanted the bare row to parse");
    let Some(Row::Effect(opened)) = Row::from_json(&bare) else { panic!("wanted a bare reverb to open as an effect row") };
    assert_eq!(opened.wet, Reverb::STARTING_WET, "wanted a reverb row with no wet written to open at the starting wet, as one added in the rack does");
    let fresh = Row::Effect(Slot::new(Kind::Reverb)).to_json();
    assert_eq!(fresh.get("wet"), None, "wanted a reverb at its starting wet saved without a wet key");
    let full = Row::Effect(Slot { wet: 1.0, ..Slot::new(Kind::Reverb) });
    assert_eq!(full.to_json().get("wet").and_then(Json::as_f64), Some(1.0), "wanted a reverb at full wet to save its wet");
    assert_eq!(reopened(&full).wet, 1.0, "wanted a reverb at full wet to reopen at full wet");
}

#[test]
fn until_the_tail_arrives_a_new_row_passes_four_fifths_of_the_dry() {
    let input = tone(LOW_HZ, TAIL_SECONDS);
    let heard = played(&Slot::new(Kind::Reverb), &input);
    let pre = frames(Reverb::DEFAULT.pre_delay_ms / 1000.0);
    for side in 0..2 {
        let kept: Vec<f32> = input[side].iter().map(|x| DRY_KEPT * x).collect();
        let gap = worst_delta(&heard[side][..pre], &kept[..pre]);
        assert!(gap < SAME, "wanted the first {pre} frames, before the pre-delay ends, to be {DRY_KEPT} of the dry, got a worst gap of {gap}");
        let joined = worst_delta(&heard[side][pre..], &kept[pre..]);
        assert!(joined > STILL_RINGING, "wanted the tail to join the dry after the pre-delay, got a worst gap of {joined}");
    }
}

#[test]
fn the_in_cuts_save_as_the_filters_cutoffs_and_old_filters_load_only_their_cutoffs() {
    let mut params = Reverb::DEFAULT;
    params.low_cut.hz = 250.0;
    params.high_cut.hz = 6000.0;
    let row = Row::Effect(slot(params));
    let written = row.to_json();
    assert_eq!((cutoff(&written, "filter1"), cutoff(&written, "filter2")), (Some(250.0), Some(6000.0)), "wanted LOW CUT saved as filter1.cutoffHz and HIGH CUT as filter2.cutoffHz");
    assert_eq!(reverb_of(&reopened(&row)), params, "wanted the cuts to reopen as saved");
    let untouched = Row::Effect(slot(Reverb::DEFAULT)).to_json();
    assert_eq!((untouched.get("filter1"), untouched.get("filter2")), (None, None), "wanted cuts at their ends of travel left out of the save");
    let old = json::parse(r#"{"kind": "reverb", "wet": 1, "filter1": {"slopeDb": "24", "cutoffHz": 300, "resonant": true, "q": 2}, "filter2": {"slopeDb": "12", "cutoffHz": 5000}}"#).expect("wanted the old row to parse");
    let Some(Row::Effect(opened)) = Row::from_json(&old) else { panic!("wanted the old row to open") };
    let opened = reverb_of(&opened);
    assert_eq!((opened.low_cut.hz, opened.high_cut.hz), (300.0, 5000.0), "wanted an old song's filter cut-offs to land on LOW CUT and HIGH CUT");
    assert_eq!(Reverb { low_cut: opened.low_cut, high_cut: opened.high_cut, ..Reverb::DEFAULT }, opened, "wanted an old filter's slope, resonance and Q ignored");
}

#[test]
fn the_in_cuts_take_the_lows_and_highs_out_of_the_tank() {
    for (hz, low, what) in [(LOW_HZ, true, "LOW CUT"), (HIGH_HZ, false, "HIGH CUT")] {
        let mut cut = still(Reverb::DEFAULT);
        if low {
            cut.low_cut.hz = CUT_HZ;
        } else {
            cut.high_cut.hz = CUT_HZ;
        }
        let input = tone(hz, TAIL_SECONDS);
        let open = played(&slot(still(Reverb::DEFAULT)), &input);
        let shut = played(&slot(cut), &input);
        let span = frames(0.3)..;
        let drop = db(energy(&open[0][span.clone()]) / energy(&shut[0][span]));
        assert!(drop > CUT_AT_LEAST_DB, "wanted {what} at {CUT_HZ} Hz to take a {hz} Hz tone's tail down at least {CUT_AT_LEAST_DB} dB, got {drop:.1} dB");
    }
}

#[test]
fn the_damps_start_off_and_spell_off_at_their_ends() {
    assert_eq!((Reverb::DEFAULT.low_damp_hz, Reverb::DEFAULT.damping_hz), (Filter::MIN_HZ, Filter::MAX_HZ), "wanted LOW DAMP at the bottom and HIGH DAMP at the top, both off");
    let rest = Slot::new(Kind::Reverb);
    for (name, travel) in [("LOW DAMP", 0.0), ("HIGH DAMP", 1.0)] {
        assert_eq!(rest.params.travel_of("DAMPING", name), Some(travel), "wanted {name} to start at travel {travel}");
        assert_eq!(rest.spelling("DAMPING", name, travel).map(|(word, _)| word), Some(String::from("off")), "wanted {name} to read off at travel {travel}");
    }
    for (band, name, travel) in [("IN", "LOW CUT", 0.0), ("IN", "HIGH CUT", 1.0), ("TAPS", "LOW CUT", 0.0), ("TAPS", "HIGH CUT", 1.0)] {
        assert_eq!(rest.params.travel_of(band, name), Some(travel), "wanted {band} {name} to start off, at travel {travel}");
        assert_eq!(rest.spelling(band, name, travel).map(|(word, _)| word), Some(String::from("off")), "wanted {band} {name} to read off at travel {travel}");
    }
}

#[test]
fn switching_the_tank_fades_the_old_tail_out_over_a_tenth_of_a_second() {
    let plate = Reverb { decay_s: 3.0, ..still(Reverb::DEFAULT) };
    let input = burst(TAIL_SECONDS);
    let at = SWITCH_BLOCKS * BLOCK;
    let kept = played(&slot(plate), &input);
    let moved = switched(&slot(plate), &slot(Reverb { tank: Tank::Hall, ..plate }), at, &input);
    let fade = frames(FADE_SECONDS);
    let loudest = peak_of(&kept[0][at..at + fade]);
    for side in 0..2 {
        let gap = (0..fade).map(|n| (moved[side][at + n] - (1.0 - (n + 1) as f32 / fade as f32) * kept[side][at + n]).abs()).fold(0.0f32, f32::max);
        assert!(gap < FADE_TOLERANCE * loudest, "wanted the plate's tail to fall in a straight line to nothing over {FADE_SECONDS} s after the switch, got a worst gap of {gap} against a peak of {loudest}");
        let after = peak_of(&moved[side][at + fade..]);
        assert!(after < GONE, "wanted nothing of the plate left once the fade ends, the burst long over, got a peak of {after}");
        let still_there = peak_of(&kept[side][at + fade..]);
        assert!(still_there > STILL_RINGING, "wanted the plate left alone to still ring after the fade, so the test can tell, got a peak of {still_there}");
    }
}

#[test]
fn switching_the_tank_under_a_held_tone_never_clicks() {
    let input = tone(LOW_HZ * 2.0, TAIL_SECONDS);
    let at = SWITCH_BLOCKS * BLOCK;
    let window = at..at + frames(CLICK_WINDOW_SECONDS);
    for (from, to) in [(Tank::Plate, Tank::Hall), (Tank::Hall, Tank::Plate)] {
        let (first, then) = (Reverb { tank: from, ..Reverb::DEFAULT }, Reverb { tank: to, ..Reverb::DEFAULT });
        let moved = switched(&slot(first), &slot(then), at, &input);
        let (alone, other) = (played(&slot(first), &input), played(&slot(then), &input));
        for side in 0..2 {
            let steady = sharpest(&alone[side][window.clone()]).max(sharpest(&other[side][window.clone()]));
            let step = sharpest(&moved[side][window.clone()]);
            assert!(step < NO_SHARPER_THAN * steady, "wanted switching {from:?} to {to:?} under a held tone no sharper than either tank alone, got a sample step of {step} against {steady}");
        }
    }
}

#[test]
fn a_tap_lands_at_its_time_from_the_input_whatever_the_pre_delay() {
    for pre_delay_ms in [0.0, LONG_PRE_DELAY_MS] {
        let params = Reverb { pre_delay_ms, forward: 0.0, tap1_ms: TAP_MS, tap1_level: 1.0, ..Reverb::DEFAULT };
        let heard = played(&slot(params), &impulse(1.0, 1.0, TAIL_SECONDS));
        let at = loudest_at(&heard[0]);
        let wanted = frames(TAP_MS / 1000.0);
        assert!(at.abs_diff(wanted) <= LANDS_WITHIN, "wanted the tap at {TAP_MS} ms, frame {wanted}, with a pre-delay of {pre_delay_ms} ms, got its peak at frame {at}");
    }
    let synced = Reverb { forward: 0.0, tap1_ms: TAP_MS, tap1_level: 1.0, tap1_sync: true, ..Reverb::DEFAULT };
    let at = loudest_at(&played(&slot(synced), &impulse(1.0, 1.0, TAIL_SECONDS))[0]);
    let wanted = frames(QUARTER_AT_120_MS / 1000.0);
    assert!(at.abs_diff(wanted) <= LANDS_WITHIN, "wanted a tap synced to a quarter at {BPM} bpm at frame {wanted}, got its peak at frame {at}");
}

#[test]
fn the_tap_strip_sets_the_taps_gain_stereo_and_tone_and_the_in_strip_leaves_them_alone() {
    let tap = Reverb { forward: 0.0, tap1_ms: TAP_MS, tap1_level: 1.0, ..Reverb::DEFAULT };
    let both = impulse(1.0, 1.0, TAIL_SECONDS);
    let plain = played(&slot(tap), &both);
    let quieter = played(&slot(Reverb { tap_gain_db: TAP_GAIN_DB, ..tap }), &both);
    let gain = 20.0 * f64::log10(f64::from(peak_of(&quieter[0])) / f64::from(peak_of(&plain[0])));
    assert!((gain - TAP_GAIN_DB).abs() < GAIN_WITHIN_DB, "wanted the taps' GAIN at {TAP_GAIN_DB} dB to lower the tap by as much, got {gain:+.2} dB");
    let left = impulse(1.0, 0.0, TAIL_SECONDS);
    let wide = played(&slot(tap), &left);
    assert!(peak_of(&wide[1]) < GONE && peak_of(&wide[0]) > STILL_RINGING, "wanted a hard-left input's tap on the left alone at full taps STEREO, got {} left and {} right", peak_of(&wide[0]), peak_of(&wide[1]));
    let narrow = played(&slot(Reverb { tap_stereo: 0.0, ..tap }), &left);
    assert!(worst_delta(&narrow[0], &narrow[1]) < SAME && peak_of(&narrow[0]) > STILL_RINGING, "wanted a hard-left input's tap centred at taps STEREO 0, got {} left and {} right", peak_of(&narrow[0]), peak_of(&narrow[1]));
    let high = tone(HIGH_HZ, TAIL_SECONDS);
    let bright = played(&slot(tap), &high);
    let dull = played(&slot(Reverb { tap_high_cut_hz: CUT_HZ, ..tap }), &high);
    let span = frames(0.3)..;
    let drop = db(energy(&bright[0][span.clone()]) / energy(&dull[0][span]));
    assert!(drop > CUT_AT_LEAST_DB, "wanted the taps' HIGH CUT at {CUT_HZ} Hz to take an {HIGH_HZ} Hz tap down at least {CUT_AT_LEAST_DB} dB, got {drop:.1} dB");
    let mut walled = tap;
    walled.low_cut.hz = Filter::MAX_HZ;
    walled.high_cut.hz = Filter::MIN_HZ;
    walled.gain_db = -Reverb::MAX_GAIN_DB;
    walled.stereo = 0.0;
    assert_eq!(played(&slot(walled), &both), plain, "wanted the IN strip, which feeds the tank, to leave the taps exactly as they were");
}

#[test]
fn freeze_silences_the_taps_and_holds_either_tank_until_it_lets_go() {
    let tapped = Reverb { freeze: true, tap1_ms: TAP_MS, tap1_level: 1.0, ..Reverb::DEFAULT };
    let heard = played(&slot(tapped), &burst(TAIL_SECONDS));
    assert!(peak_of(&heard[0]).max(peak_of(&heard[1])) < GONE, "wanted a reverb frozen from the start, taps and all, to let nothing in, got a peak of {}", peak_of(&heard[0]).max(peak_of(&heard[1])));
    let total = FREEZE_AT_SECONDS + 2.0 * FROZEN_SECONDS;
    let input = burst(total);
    let (at, thaw) = (frames(FREEZE_AT_SECONDS) / BLOCK * BLOCK, frames(FREEZE_AT_SECONDS + FROZEN_SECONDS) / BLOCK * BLOCK);
    for tank in [Tank::Plate, Tank::Hall] {
        let params = Reverb { tank, decay_s: THAWED_DECAY_S, ..Reverb::DEFAULT };
        let mut heard = input.clone();
        let mut effect = Effect::new(Kind::Reverb, SAMPLE_RATE, MAX_FRAMES);
        run(&mut effect, &slot(params), &mut heard, 0, at);
        run(&mut effect, &slot(Reverb { freeze: true, ..params }), &mut heard, at, thaw);
        run(&mut effect, &slot(params), &mut heard, thaw, input[0].len());
        let before = peak_of(&heard[0][..at]);
        let held = peak_of(&heard[0][at..thaw]);
        assert!(held < BURSTS_PAST * before, "wanted the frozen {tank:?} to hold near its level, got a peak of {held} against {before} before the freeze");
        let (early, late) = (rms_db(&heard[0], FREEZE_AT_SECONDS + HELD.0), rms_db(&heard[0], FREEZE_AT_SECONDS + HELD.1));
        assert!((early - late).abs() < HOLDS_WITHIN_DB, "wanted the frozen {tank:?} to hold within {HOLDS_WITHIN_DB} dB, got {early:.1} dB then {late:.1}");
        let thawed = FREEZE_AT_SECONDS + FROZEN_SECONDS;
        let (letting_go, later) = (rms_db(&heard[0], thawed), rms_db(&heard[0], thawed + 2.0 * THAWED_DECAY_S));
        assert!(later < letting_go - THAWED_FALL_DB, "wanted the {tank:?} let go of to fall at least {THAWED_FALL_DB} dB over twice its {THAWED_DECAY_S} s decay, got {letting_go:.1} dB then {later:.1}");
    }
}

#[test]
fn every_knob_on_the_reverb_is_heard() {
    let base = Reverb { shimmer: 0.3, tap1_level: 0.3, tap2_level: 0.3, tap3_level: 0.3, tap4_level: 0.3, tap5_level: 0.3, ..Reverb::DEFAULT };
    let input = burst(TAIL_SECONDS);
    let rest = played(&slot(base), &input);
    let loud = energy(&rest[0]) + energy(&rest[1]);
    let mut silent = Vec::new();
    for param in PARAMS.iter().filter(|param| param.name != "REVERSE") {
        let mut turned = Params::Reverb(base);
        let at = turned.travel_of(param.band, param.name).unwrap_or_else(|| panic!("wanted {} {} to have a travel", param.band, param.name));
        assert!(turned.set_travel(param.band, param.name, if at < 0.5 { 1.0 } else { 0.0 }), "wanted {} {} to turn", param.band, param.name);
        let heard = played(&Slot { params: turned, ..slot(base) }, &input);
        let moved = db((0..2).map(|side| energy(&heard[side].iter().zip(&rest[side]).map(|(a, b)| a - b).collect::<Vec<f32>>())).sum::<f64>() / loud);
        if moved < HEARD_DB {
            silent.push(format!("{} {}: {moved:.1} dB", param.band, param.name));
        }
    }
    for (what, flip) in [("FREEZE", Reverb { freeze: true, ..base }), ("TANK", Reverb { tank: Tank::Hall, ..base }), ("TAP 1 SYNC", Reverb { tap1_sync: true, ..base })] {
        let heard = played(&slot(flip), &input);
        let moved = db((0..2).map(|side| energy(&heard[side].iter().zip(&rest[side]).map(|(a, b)| a - b).collect::<Vec<f32>>())).sum::<f64>() / loud);
        if moved < HEARD_DB {
            silent.push(format!("{what}: {moved:.1} dB"));
        }
    }
    assert!(silent.is_empty(), "wanted every reverb knob turned to an end to change what is heard by more than {HEARD_DB} dB of the output, got these unheard:\n{}", silent.join("\n"));
}

#[test]
fn the_new_controls_take_lanes_under_their_own_names_and_keys() {
    let wanted = [
        ("IN", "GAIN", "inputGainDb"),
        ("IN", "STEREO", "stereoInput"),
        ("IN", "LOW CUT", "filter1.cutoffHz"),
        ("IN", "HIGH CUT", "filter2.cutoffHz"),
        ("DAMPING", "LOW DAMP", "lowDampHz"),
        ("DAMPING", "HIGH DAMP", "dampingHz"),
        ("SHIMMER", "SHIMMER LOW", "shimmerLowHz"),
        ("SHIMMER", "SHIMMER HIGH", "shimmerHighHz"),
        ("SPACE", "WIDTH", "width"),
        ("SPACE", "FREEZE", "freeze"),
        ("SPACE", "TANK", "tank"),
        ("TAPS", "GAIN", "tapGainDb"),
        ("TAPS", "STEREO", "tapStereo"),
        ("TAPS", "LOW CUT", "tapLowCutHz"),
        ("TAPS", "HIGH CUT", "tapHighCutHz"),
    ];
    let knobs = Kind::Reverb.knobs();
    for (band, name, path) in wanted {
        assert!(knobs.iter().any(|knob| (knob.band, knob.name, knob.path.as_str()) == (band, name, path)), "wanted a {band} {name} lane saved under {path}");
    }
    for (band, name) in [("FILTER", "DAMPING"), ("FILTER", "LOW CUT"), ("SPACE", "PLATEAU COPIES"), ("DUCK", "THRESHOLD")] {
        assert!(!knobs.iter().any(|knob| (knob.band, knob.name) == (band, name)), "wanted no {band} {name} lane left from the old reverb");
    }
}

#[test]
fn the_face_holds_the_head_row_view_a_and_view_b_where_they_belong() {
    let head = [(0, 2, 2, "SPACE", "FREEZE"), (0, 4, 2, "SPACE", "REVERSE")];
    let a = [
        (1, 0, 4, "SPACE", "PRE-DELAY"),
        (1, 4, 3, "IN", "GAIN"),
        (1, 7, 3, "IN", "STEREO"),
        (1, 10, 3, "IN", "LOW CUT"),
        (1, 13, 3, "IN", "HIGH CUT"),
        (2, 0, 4, "SPACE", "TANK"),
        (2, 4, 4, "SPACE", "SIZE"),
        (2, 8, 4, "SPACE", "DECAY"),
        (2, 12, 4, "SPACE", "DIFFUSE"),
        (3, 0, 4, "MODULATION", "DEPTH"),
        (3, 4, 4, "MODULATION", "RATE"),
        (3, 8, 4, "DAMPING", "LOW DAMP"),
        (3, 12, 4, "DAMPING", "HIGH DAMP"),
        (4, 0, 4, "SHIMMER", "SHIMMER"),
        (4, 4, 4, "SHIMMER", "PITCH"),
        (4, 8, 4, "SHIMMER", "SHIMMER LOW"),
        (4, 12, 4, "SHIMMER", "SHIMMER HIGH"),
        (5, 0, 4, "SPACE", "WIDTH"),
        (5, 4, 4, "SPACE", "FORWARD"),
    ];
    let taps: Vec<(i32, i32, i32, &str, String)> = (1..=5)
        .flat_map(|n: i32| {
            [(0, 3, "LEVEL"), (3, 2, "SYNC"), (5, 3, "TIME"), (8, 2, "DIVISION"), (10, 3, "PAN"), (13, 3, "CROSS FEED")].map(|(column, width, name)| (n, column, width, "TAPS", format!("TAP {n} {name}")))
        })
        .chain([(0, "GAIN"), (4, "STEREO"), (8, "LOW CUT"), (12, "HIGH CUT")].map(|(column, name)| (6, column, 4, "TAPS", String::from(name))))
        .collect();
    let b: Vec<(i32, i32, i32, &str, &str)> = taps.iter().map(|(row, column, width, band, name)| (*row, *column, *width, *band, name.as_str())).collect();
    let full = Slot { params: Params::Reverb(Reverb { shimmer: 0.5, tap1_level: 0.5, ..Reverb::DEFAULT }), ..Slot::new(Kind::Reverb) };
    for (page, cells) in [(0, [&head[..], &a[..]].concat()), (1, [&head[..], &b[..]].concat())] {
        let mut face = Face::new();
        face.turn(page);
        let view = face.view();
        for (row, column, width, band, name) in cells {
            let y = (READOUT_ROWS + row) * PITCH + PITCH / 2;
            let at = |column: i32| full.index_at(column * PITCH + PITCH / 2, y, view);
            let cell = at(column).unwrap_or_else(|| panic!("view {page}: wanted {band} {name} at row {row}, column {column}"));
            assert_eq!(full.armable(cell), Some((band, name)), "view {page}: wanted {band} {name} at row {row}, column {column}");
            for inside in column..column + width {
                assert_eq!(at(inside), Some(cell), "view {page}: wanted {band} {name} to fill columns {column} to {}, column {inside} is not it", column + width - 1);
            }
            for outside in [column - 1, column + width] {
                assert_ne!(at(outside), Some(cell), "view {page}: wanted {band} {name} to end at columns {column} to {}, it reaches column {outside}", column + width - 1);
            }
        }
    }
}
