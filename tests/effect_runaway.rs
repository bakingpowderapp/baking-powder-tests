use bp::fx::params::{Delay, Reverb, Time};
use bp::fx::{Beat, Clock, Effect, Kind, Slot};
use bp::json::Json;
use bp::schema::Fields;
use std::f64::consts::TAU;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{iter, panic, thread};
use support::CHORD;

const RUNAWAY_DBFS: f32 = 26.0;
const GROWTH_DB: f32 = 1.0;
const CLIMB_DB: f32 = 3.0;
const GROWTH_FLOOR_DBFS: f32 = 2.0;
const LEVELS_HELD_AT_UNITY: bool = true;
const RATES: [f64; 2] = [44_100.0, 48_000.0];
const SECONDS: f64 = 4.0;
const PLAY_ON_SECONDS: f64 = 32.0;
const FIRST_QUARTER: usize = (SECONDS / WINDOW_SECONDS) as usize / 4;
const ROWS: usize = 64;
const INPUTS_PER_ROW: usize = 4;
const INPUTS_PER_PART: usize = 1;
const SEED: u64 = 0x5EED_0019_0000_0001;
const BPM: f64 = 120.0;
const BLOCK: usize = 256;
const MAX_FRAMES: usize = 1024;
const WINDOW_SECONDS: f64 = 0.25;
const ONSET_WINDOWS: usize = 1;
const BURST_SECONDS: f64 = 0.25;
const BURSTS_EVERY_SECONDS: f64 = 0.5;
const BURSTS_ON_SECONDS: f64 = 0.1;
const PULSE_ON_SECONDS: f64 = 0.05;
const SWEEP_LOW_HZ: f64 = 20.0;
const SWEEP_HIGH_HZ: f64 = 20_000.0;
const PLAIN_HZ: f64 = 1000.0;
const BASS_KEY: u8 = 36;
const WIDE_RANGE: f64 = 20.0;
const ALWAYS_FULL_WET: f64 = 0.7;
const POSITION_SPAN: f64 = 15.0;
const ABOVE: f64 = 1.0001;
const UNSET_KEYS: [&str; 4] = ["kind", "lanes", "bypass", "times"];
const RAW_UNDER_THE_FUSE: [Kind; 2] = [Kind::ReverbN, Kind::DelayN];
const LOOPS_REACHING_UNITY: [Kind; 2] = [Kind::FlangerN, Kind::PhaserN];
const FEEDBACK_UNDER_UNITY: f64 = 0.965;
const DELAY_SPLICE_REACH: f64 = 2.5;
const DELAY_MARGIN_MS: f64 = 130.0;
const PARALLEL_LONGEST_MS: f64 = 500.0;
const REVERB_TANK_ROUND_MS: f64 = 725.5;
const SPACE_FILTER_FRAMES: usize = 4096;

type Stereo = [Vec<f32>; 2];

struct Dice(u64);

impl Dice {
    fn unit(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn signed(&mut self) -> f64 {
        self.unit() * 2.0 - 1.0
    }

    fn gauss(&mut self) -> f64 {
        let (u, v) = (self.unit().max(f64::MIN_POSITIVE), self.unit());
        (-2.0 * u.ln()).sqrt() * (TAU * v).cos()
    }

    fn chance(&mut self, odds: f64) -> bool {
        self.unit() < odds
    }

    fn below(&mut self, n: usize) -> usize {
        ((self.unit() * n as f64) as usize).min(n.saturating_sub(1))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Draw {
    Low,
    High,
    Any,
    Mixed,
    Loud,
}

const ROW_DRAWS: [Draw; 3] = [Draw::Mixed, Draw::Any, Draw::Loud];
const PART_DRAWS: [Draw; 6] = [Draw::Loud, Draw::Loud, Draw::Loud, Draw::Loud, Draw::Mixed, Draw::Mixed];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Input {
    Click,
    Noise,
    Burst,
    Chord,
    Tone,
    Bursts,
    Sweep,
    Side,
}

const INPUTS: [Input; 8] = [Input::Click, Input::Noise, Input::Burst, Input::Chord, Input::Tone, Input::Bursts, Input::Sweep, Input::Side];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Key {
    Starved,
    Itself,
    Noise,
    Pulses,
    Silent,
}

const KEYS: [Key; 5] = [Key::Starved, Key::Itself, Key::Noise, Key::Pulses, Key::Silent];

struct Case {
    label: String,
    slot: Slot,
    input: Input,
    key: Key,
    rate: f64,
    hz: f64,
}

struct Heard {
    peak: f32,
    unplayable: usize,
    start: f32,
    loudest_early: f32,
    late: f32,
    late_peak: f32,
    seconds: f64,
    reach: f64,
    farthest: usize,
}

fn db(level: f32) -> f32 {
    20.0 * level.max(1e-12).log10()
}

fn gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

fn numbers(text: &str) -> Vec<f64> {
    text.split(|c: char| c.is_whitespace() || matches!(c, ',' | ':' | ';' | '(' | ')')).filter_map(|word| word.parse().ok()).collect()
}

fn unity(key: &str, lo: f64, hi: f64) -> Option<f64> {
    if (key.ends_with("Db") && key != "driveDb" || key.ends_with("Wet")) && lo < 0.0 && hi > 0.0 {
        Some(0.0)
    } else if key == "width" && hi > 1.0 {
        Some(1.0)
    } else {
        None
    }
}

fn number(lo: f64, hi: f64, whole: bool, draw: Draw, dice: &mut Dice) -> f64 {
    let draw = match draw {
        Draw::Mixed => [Draw::Low, Draw::High, Draw::Any][dice.below(3)],
        Draw::Loud => Draw::High,
        other => other,
    };
    let value = match draw {
        Draw::Low => lo,
        Draw::High => hi,
        _ if lo > 0.0 && hi / lo >= WIDE_RANGE => lo * (hi / lo).powf(dice.unit()),
        _ => lo + (hi - lo) * dice.unit(),
    };
    if whole { value.round() } else { value }
}

fn crossovers(text: &str, draw: Draw, dice: &mut Dice) -> Json {
    let found = numbers(text);
    let (count, lo, hi, ratio) = (found[0] as usize, found[1], found[2], found[3]);
    let span = (hi / lo / ratio.powi(count as i32 - 1)).ln();
    let mut spots: Vec<f64> = (0..count)
        .map(|_| match draw {
            Draw::Low => 0.0,
            Draw::High => 1.0,
            _ => dice.unit(),
        })
        .collect();
    spots.sort_by(f64::total_cmp);
    let mut hz: Vec<f64> = spots.iter().enumerate().map(|(at, spot)| lo * ratio.powi(at as i32) * (span * spot).exp()).collect();
    for at in 1..count {
        hz[at] = hz[at].max(hz[at - 1] * ratio * ABOVE).min(hi);
    }
    Json::Array(hz.into_iter().map(Json::Number).collect())
}

fn drawn_text(text: &str, key: &str, draw: Draw, dice: &mut Dice) -> Option<Json> {
    if let Some(rest) = text.strip_prefix("whole number from ") {
        let lo = numbers(rest)[0];
        return Some(Json::Number(number(lo, lo + POSITION_SPAN, true, draw, dice)));
    }
    if let Some(rest) = text.strip_prefix("whole number ") {
        let found = numbers(rest);
        return Some(Json::Number(number(found[0], found[1], true, draw, dice)));
    }
    if let Some(rest) = text.strip_prefix("number ") {
        let found = numbers(rest);
        let hi = unity(key, found[0], found[1]).filter(|_| LEVELS_HELD_AT_UNITY).unwrap_or(found[1]);
        let draw = if draw == Draw::Loud && key.ends_with("Hz") { Draw::Any } else { draw };
        return Some(Json::Number(number(found[0], hi, false, draw, dice)));
    }
    if text.starts_with("true or false") {
        return Some(Json::Bool(match draw {
            Draw::Low => false,
            Draw::High => true,
            _ => dice.chance(0.5),
        }));
    }
    if let Some(at) = text.find("one of ") {
        let list = &text[at + "one of ".len()..];
        let options: Vec<&str> = list[..list.find(';').unwrap_or(list.len())].split(", ").collect();
        let index = match draw {
            Draw::Low => 0,
            Draw::High => options.len() - 1,
            _ => dice.below(options.len()),
        };
        return Some(Json::from(options[index]));
    }
    text.contains("numbers in Hz").then(|| crossovers(text, draw, dice))
}

fn in_order(points: &mut [Json], dice: &mut Dice) {
    let mut xs: Vec<f64> = points.iter().map(|_| dice.unit()).collect();
    xs.sort_by(f64::total_cmp);
    let last = xs.len() - 1;
    (xs[0], xs[last]) = (0.0, 1.0);
    for (point, x) in points.iter_mut().zip(xs) {
        if let Json::Object(entries) = point {
            entries.iter_mut().filter(|(key, _)| key == "x").for_each(|(_, value)| *value = Json::Number(x));
        }
    }
}

fn drawn(schema: &Json, key: &str, draw: Draw, dice: &mut Dice) -> Option<Json> {
    match schema {
        Json::String(text) => drawn_text(text, key, draw, dice),
        Json::Object(entries) => Some(Json::Object(entries.iter().filter(|(key, _)| !UNSET_KEYS.contains(&key.as_str())).filter_map(|(key, value)| Some((key.clone(), drawn(value, key, draw, dice)?))).collect())),
        Json::Array(parts) => {
            let [Json::String(about), item] = parts.as_slice() else { return None };
            let found = numbers(about);
            let points = about.contains("points");
            let count = match (points, draw) {
                (true, Draw::Low) => found[0] as usize,
                (true, Draw::High) => found[1] as usize,
                (true, _) => found[0] as usize + dice.below(found[1] as usize - found[0] as usize + 1),
                (false, _) => found.first().map_or(1, |n| *n as usize),
            };
            let mut items: Vec<Json> = (0..count).filter_map(|_| drawn(item, key, draw, dice)).collect();
            if points {
                in_order(&mut items, dice);
            }
            Some(Json::Array(items))
        }
        _ => None,
    }
}

fn held_under_unity(json: Json) -> Json {
    match json {
        Json::Object(entries) => Json::Object(
            entries
                .into_iter()
                .map(|(key, value)| match value {
                    Json::Number(feedback) if key == "feedback" => (key, Json::Number(feedback.clamp(-FEEDBACK_UNDER_UNITY, FEEDBACK_UNDER_UNITY))),
                    other => (key, held_under_unity(other)),
                })
                .collect(),
        ),
        Json::Array(items) => Json::Array(items.into_iter().map(held_under_unity).collect()),
        other => other,
    }
}

fn slot_of(kind: Kind, body: Json) -> Slot {
    let body = if LOOPS_REACHING_UNITY.contains(&kind) { held_under_unity(body) } else { body };
    let Json::Object(mut entries) = body else { panic!("wanted {} to draw as an object", kind.name()) };
    entries.insert(0, (String::from("kind"), Json::from(kind.name())));
    Slot::from_json(&Json::Object(entries)).unwrap_or_else(|| panic!("wanted a drawn {} to read as a row", kind.name()))
}

fn frequencies(json: &Json, found: &mut Vec<f64>) {
    match json {
        Json::Object(entries) => entries.iter().for_each(|(key, value)| match value {
            Json::Number(hz) if key.ends_with("Hz") && (SWEEP_LOW_HZ..=SWEEP_HIGH_HZ).contains(hz) => found.push(*hz),
            other => frequencies(other, found),
        }),
        Json::Array(items) => items.iter().for_each(|item| frequencies(item, found)),
        _ => {}
    }
}

fn parts(schema: &Json) -> Vec<Vec<String>> {
    let Json::Object(entries) = schema else { return Vec::new() };
    let mut out = vec![Vec::new()];
    for (key, value) in entries {
        match value {
            Json::Object(_) => out.push(vec![key.clone()]),
            Json::Array(items) => match items.as_slice() {
                [Json::String(about), Json::Object(_)] if !about.contains("points") => out.extend((0..numbers(about).first().map_or(1, |n| *n as usize)).map(|at| vec![key.clone(), at.to_string()])),
                _ => out.push(vec![key.clone()]),
            },
            _ => {}
        }
    }
    out
}

fn drawn_part(schema: &Json, part: &[String], draw: Draw, dice: &mut Dice) -> Option<Json> {
    let Json::Object(entries) = schema else { return None };
    match part {
        [] => Some(Json::Object(entries.iter().filter(|(key, value)| matches!(value, Json::String(_)) && !UNSET_KEYS.contains(&key.as_str())).filter_map(|(key, value)| Some((key.clone(), drawn(value, key, draw, dice)?))).collect())),
        [key] => Some(Json::Object(vec![(key.clone(), drawn(schema.get(key)?, key, draw, dice)?)])),
        [key, at] => {
            let at: usize = at.parse().ok()?;
            let Json::Array(items) = schema.get(key)? else { return None };
            let item = drawn(items.get(1)?, key, draw, dice)?;
            let row = (0..=at).map(|index| if index == at { item.clone() } else { Json::Object(Vec::new()) }).collect();
            Some(Json::Object(vec![(key.clone(), Json::Array(row))]))
        }
        _ => None,
    }
}

fn named(part: &[String]) -> String {
    match part {
        [] => String::from("its top-level keys"),
        [key] => key.clone(),
        [key, at] => format!("{key}[{at}]"),
        _ => part.join("."),
    }
}

fn settings(kind: Kind) -> Vec<(String, Slot, usize)> {
    let mut fields = Fields::new();
    Slot::manual(kind, &mut fields);
    let schema = fields.into_json();
    let mut dice = Dice(SEED ^ (kind as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let draw_all = |draw: Draw, dice: &mut Dice| drawn(&schema, "", draw, dice).unwrap_or_else(|| panic!("wanted {} to draw", kind.name()));
    let mut out = vec![(String::from("its defaults"), Slot { wet: 1.0, ..Slot::new(kind) }, INPUTS.len())];
    for draw in [Draw::Low, Draw::High] {
        out.push((format!("every key at its {draw:?}"), slot_of(kind, draw_all(draw, &mut dice)), INPUTS.len()));
    }
    for row in 0..ROWS {
        let draw = ROW_DRAWS[row % ROW_DRAWS.len()];
        let mut slot = slot_of(kind, draw_all(draw, &mut dice));
        if dice.chance(ALWAYS_FULL_WET) {
            slot.wet = 1.0;
        }
        out.push((format!("random row {row}, drawn {draw:?}"), slot, INPUTS_PER_ROW));
    }
    for part in parts(&schema) {
        for draw in PART_DRAWS {
            let body = drawn_part(&schema, &part, draw, &mut dice).unwrap_or_else(|| panic!("wanted {} to draw {}", kind.name(), named(&part)));
            out.push((format!("only {} drawn {draw:?}", named(&part)), slot_of(kind, body), INPUTS_PER_PART));
        }
    }
    out
}

fn midi_hz(key: u8) -> f64 {
    440.0 * 2f64.powf((f64::from(key) - 69.0) / 12.0)
}

fn fed(input: Input, hz: f64, rate: f64, seconds: f64) -> Stereo {
    let mut dice = Dice(SEED);
    let length = (seconds * rate) as usize;
    let chord: Vec<f64> = iter::once(BASS_KEY).chain(CHORD).map(midi_hz).collect();
    let climb = (SWEEP_HIGH_HZ / SWEEP_LOW_HZ).ln() / seconds;
    let mut phase = 0.0;
    let mut sides = [vec![0.0f32; length], vec![0.0f32; length]];
    for frame in 0..length {
        let at = frame as f64 / rate;
        let tone = (TAU * hz * at).sin();
        let pair = match input {
            Input::Click => if frame == 0 { [1.0, 1.0] } else { [0.0, 0.0] },
            Input::Noise => [dice.gauss(), dice.gauss()],
            Input::Burst => if at < BURST_SECONDS { [dice.gauss(), dice.gauss()] } else { [0.0, 0.0] },
            Input::Chord => [chord.iter().map(|f| (TAU * f * at).sin()).sum::<f64>(); 2],
            Input::Tone => [tone; 2],
            Input::Bursts => if at % BURSTS_EVERY_SECONDS < BURSTS_ON_SECONDS { [tone; 2] } else { [0.0, 0.0] },
            Input::Sweep => {
                phase += SWEEP_LOW_HZ * (climb * at).exp() / rate;
                [(TAU * phase).sin(); 2]
            }
            Input::Side => [tone, -tone],
        };
        sides[0][frame] = pair[0] as f32;
        sides[1][frame] = pair[1] as f32;
    }
    let peak = sides.iter().flatten().fold(0.0f32, |top, x| top.max(x.abs()));
    sides.iter_mut().flatten().for_each(|x| *x /= peak);
    sides
}

fn keyed(key: Key, input: &Stereo, rate: f64) -> Option<Stereo> {
    let length = input[0].len();
    let mut dice = Dice(!SEED);
    let mut noise = |on: &dyn Fn(usize) -> bool| -> Stereo { [(0..length).map(|frame| if on(frame) { dice.signed() as f32 } else { 0.0 }).collect(), (0..length).map(|frame| if on(frame) { dice.signed() as f32 } else { 0.0 }).collect()] };
    match key {
        Key::Starved => None,
        Key::Itself => Some(input.clone()),
        Key::Silent => Some([vec![0.0; length], vec![0.0; length]]),
        Key::Noise => Some(noise(&|_| true)),
        Key::Pulses => Some(noise(&|frame| (frame as f64 / rate) % BURSTS_EVERY_SECONDS < PULSE_ON_SECONDS)),
    }
}

fn farthest(kind: Kind, rate: f64) -> usize {
    let ms = match kind {
        Kind::Delay => 2.0 * Delay::MAX_TIME + DELAY_SPLICE_REACH * Delay::MAX_SPLICE + DELAY_MARGIN_MS,
        Kind::Parallel => PARALLEL_LONGEST_MS,
        Kind::Reverb => Reverb::MAX_PRE_DELAY_MS + REVERB_TANK_ROUND_MS * Reverb::MAX_SIZE,
        Kind::Time => Time::MAX_MS / (Time::MIN_CURVE + 1.0),
        Kind::Space => return SPACE_FILTER_FRAMES,
        _ => 0.0,
    };
    (ms * 0.001 * rate).ceil() as usize
}

fn played(case: &Case, settle: usize, seconds: f64) -> Heard {
    let input = fed(case.input, case.hz, case.rate, seconds + settle as f64 * WINDOW_SECONDS);
    let key = keyed(case.key, &input, case.rate);
    let mut heard = input;
    let mut slot = case.slot;
    if key.is_some() {
        let pre = slot.wiring().is_some_and(|(_, pre)| pre);
        slot.wire(Some(0), pre);
    }
    let mut effect = Effect::new(slot.kind(), case.rate, MAX_FRAMES);
    let [left, right] = &mut heard;
    let mut done = 0;
    while done < left.len() {
        let n = BLOCK.min(left.len() - done);
        let clock = Clock { sample_rate: case.rate, bpm: BPM, beat: Some(Beat { anchor: 0.0, since: done as i64, frames_per_beat: case.rate * 60.0 / BPM }) };
        match &key {
            Some([key_l, key_r]) => effect.feed(&key_l[done..done + n], &key_r[done..done + n]),
            None => effect.starve(),
        }
        effect.process(&mut left[done..done + n], &mut right[done..done + n], &slot, &clock);
        done += n;
    }
    measured(&heard, case.rate, settle, seconds, farthest(slot.kind(), case.rate))
}

fn measured(heard: &Stereo, rate: f64, settle: usize, seconds: f64, farthest: usize) -> Heard {
    let window = (WINDOW_SECONDS * rate) as usize;
    let length = heard[0].len();
    let mut unplayable = 0;
    let mut peaks = Vec::new();
    let mut powers = Vec::new();
    for start in (0..length).step_by(window) {
        let end = (start + window).min(length);
        let (mut top, mut sum) = (0.0f32, 0.0f64);
        for x in heard.iter().flat_map(|side| &side[start..end]) {
            if x.is_finite() {
                top = top.max(x.abs());
                sum += f64::from(*x) * f64::from(*x);
            } else {
                unplayable += 1;
            }
        }
        peaks.push(top);
        powers.push(sum / (2 * (end - start)) as f64);
    }
    let peak = peaks.iter().copied().fold(0.0, f32::max);
    let (peaks, powers) = (&peaks[settle..], &powers[settle..]);
    let quarter = (peaks.len() / 4).max(1);
    let rms = |part: &[f64]| (part.iter().sum::<f64>() / part.len() as f64).sqrt() as f32;
    let loudest = |quarter: usize| (ONSET_WINDOWS..=quarter).map(|start| rms(&powers[start..start + quarter])).fold(0.0, f32::max);
    let end = peaks.len();
    Heard {
        peak,
        unplayable,
        start: rms(&powers[..ONSET_WINDOWS]).max(loudest(FIRST_QUARTER)),
        loudest_early: loudest(quarter),
        late: rms(&powers[end - quarter..]),
        late_peak: peaks[end - quarter..].iter().copied().fold(0.0, f32::max),
        seconds,
        reach: settle as f64 * WINDOW_SECONDS,
        farthest,
    }
}

fn climb(heard: &Heard) -> f32 {
    db(heard.late) - db(heard.start)
}

fn growth(heard: &Heard) -> f32 {
    db(heard.late) - db(heard.loudest_early)
}

fn broke(heard: &Heard) -> bool {
    heard.unplayable > 0 || heard.peak > gain(RUNAWAY_DBFS)
}

fn grew(case: &Case, heard: &Heard) -> bool {
    case.input != Input::Sweep && growth(heard) > GROWTH_DB && heard.late_peak > gain(GROWTH_FLOOR_DBFS)
}

fn climbed(case: &Case, heard: &Heard) -> bool {
    case.input != Input::Sweep && climb(heard) > CLIMB_DB && heard.late_peak > gain(GROWTH_FLOOR_DBFS)
}

fn verdict(case: &Case) -> Option<String> {
    let first = played(case, 0, SECONDS);
    let settle = first.farthest.div_ceil((WINDOW_SECONDS * case.rate) as usize);
    let heard = if !broke(&first) && grew(case, &first) { played(case, settle, PLAY_ON_SECONDS) } else { first };
    let why = if heard.unplayable > 0 {
        format!("{} samples that are NaN or infinite", heard.unplayable)
    } else if heard.peak > gain(RUNAWAY_DBFS) {
        format!("a peak of {:+.1} dBFS", db(heard.peak))
    } else if grew(case, &heard) || climbed(case, &heard) {
        format!("{:+.1} dB of growth to the end of the {} s after the {:.2} s its kind can reach from their loudest quarter before the middle, the first {WINDOW_SECONDS} s aside, and {:+.1} dB of climb there from the louder of that first {WINDOW_SECONDS} s and their loudest quarter of the first {SECONDS} s, at {:+.1} dBFS", growth(&heard), heard.seconds, heard.reach, climb(&heard), db(heard.late_peak))
    } else {
        return None;
    };
    let settings = case.slot.to_json().write().split_whitespace().collect::<Vec<_>>().join(" ");
    Some(format!("{why} | {} at {}, on {:?} at {} Hz{}, keyed by {:?} | {settings}", case.slot.kind().label(), case.label, case.input, case.rate, if matches!(case.input, Input::Tone | Input::Bursts | Input::Side) { format!(" ({:.0} Hz)", case.hz) } else { String::new() }, case.key))
}

fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    let others: Vec<Input> = INPUTS.into_iter().filter(|input| *input != Input::Sweep).collect();
    for kind in Kind::ALL.into_iter().filter(|kind| !RAW_UNDER_THE_FUSE.contains(kind)).filter(|kind| std::env::var("RUNAWAY_KINDS").map_or(true, |names| names.split(',').any(|name| name == kind.name()))) {
        let keys: &[Key] = if kind.takes_signal() { &KEYS } else { &[Key::Starved] };
        for (at, (label, slot, count)) in settings(kind).into_iter().enumerate() {
            let mut found = Vec::new();
            frequencies(&slot.to_json(), &mut found);
            let mut dice = Dice(SEED ^ ((at as u64 + 1) << 8) ^ kind as u64);
            let hz = if found.is_empty() { PLAIN_HZ } else { found[dice.below(found.len())] };
            let inputs: Vec<Input> = if count >= INPUTS.len() { INPUTS.to_vec() } else { iter::once(Input::Sweep).chain((1..count).map(|step| others[(at * count + step) % others.len()])).collect() };
            for (step, input) in inputs.into_iter().enumerate() {
                let rate = RATES[(at + step) % RATES.len()];
                let key = keys[(at + step) % keys.len()];
                out.push(Case { label: label.clone(), slot, input, key, rate, hz });
            }
        }
    }
    out
}

fn side_by_side<T: Sync, R: Send>(jobs: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let workers = std::env::var("RUNAWAY_THREADS").ok().and_then(|n| n.parse().ok()).unwrap_or_else(|| thread::available_parallelism().map_or(1, NonZeroUsize::get)).min(jobs.len());
    let mut done: Vec<(usize, R)> = thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    iter::from_fn(|| {
                        let at = next.fetch_add(1, Ordering::Relaxed);
                        jobs.get(at).map(|job| (at, work(job)))
                    })
                    .collect::<Vec<_>>()
                })
            })
            .collect();
        handles.into_iter().flat_map(|handle| handle.join().unwrap_or_else(|panic| panic::resume_unwind(panic))).collect()
    });
    done.sort_unstable_by_key(|&(at, _)| at);
    done.into_iter().map(|(_, result)| result).collect()
}

#[test]
fn no_effect_but_those_run_raw_under_the_fuse_runs_away_at_any_setting_from_an_input_at_full_scale() {
    let cases = cases();
    let runaways: Vec<String> = side_by_side(&cases, verdict).into_iter().flatten().collect();
    assert!(
        runaways.is_empty(),
        "wanted no effect but {RAW_UNDER_THE_FUSE:?}, which run raw under the master fuse, at its defaults, every key at its low or high end, {ROWS} seeded random rows, or each part of it drawn alone, to run past {RUNAWAY_DBFS:+.0} dBFS, grow more than {GROWTH_DB} dB past {GROWTH_FLOOR_DBFS:+.0} dBFS over {SECONDS} s and still over the {PLAY_ON_SECONDS} s after the farthest its kind can reach, end those {PLAY_ON_SECONDS} s more than {CLIMB_DB} dB over the louder of their first {WINDOW_SECONDS} s and their loudest early quarter, or play NaN from a click, noise, a chord, a tone, tone bursts, a sweep or a side tone at full scale at {RATES:?} Hz, with every gain, trim and width held at unity or below and the feedback of {LOOPS_REACHING_UNITY:?}, whose loops reach unity at 100%, held within ±{FEEDBACK_UNDER_UNITY}, where their taper is as it was before they ran raw, got {}:\n{}",
        runaways.len(),
        runaways.join("\n")
    );
}

