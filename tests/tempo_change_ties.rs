use bp::arp::{Arp, Articulation};
use bp::audio::{Audio, Renderer};
use bp::core::Params;
use bp::division::Division;
use bp::project::{Clip, Note, Project, Row, TICKS_PER_BEAT, Track, VELOCITY};
use bp::wav::{Depth, Wave};
use std::sync::Arc;
use support::{BLOCK, Onsets, SILENT, WITHIN, core_layer, midi, pcm16};

const CD_RATE: i128 = 44_100;
const STUDIO_RATE: i128 = 48_000;
const HIGH_RATE: i128 = 96_000;
const SECONDS_PER_MINUTE: i128 = 60;
const HUNDREDTHS: i128 = 100;
const PARTS: i128 = 100;
const MILLISECONDS: f64 = 1_000.0;
const CD_128: Pace = Pace { rate: CD_RATE, hundredths: FIRST };
const STUDIO_174: Pace = Pace { rate: STUDIO_RATE, hundredths: 17_400 };
const HIGH_137: Pace = Pace { rate: HIGH_RATE, hundredths: 13_730 };
const PACES: [Pace; 3] = [CD_128, STUDIO_174, HIGH_137];
const FIRST: i128 = 12_800;
const SLOWER: i128 = 9_000;
const FASTER: i128 = 17_400;
const HALF: i128 = 6_400;
const DOUBLE: i128 = 25_600;
const NEW_TEMPOS: [i128; 4] = [SLOWER, FASTER, HALF, DOUBLE];
const WHOLE_FRAME_BEAT: i128 = 8;
const OLD_TIE_BEAT: i128 = 4;
const NEW_TIE_BEAT: i128 = 2;
const ROUNDED_DOWN: [(i128, i128); 3] = [(5, FASTER), (5, DOUBLE), (7, DOUBLE)];
const SWEPT_BEATS: i128 = 8;
const BEATS: i128 = 16;
const LONG_BEATS: i128 = 32;
const OFF_BEAT: i128 = 5_000;
const FIVE: [(i128, i128); 5] = [(8, SLOWER), (12, FASTER), (16, FIRST), (20, HALF), (24, FIRST)];
const LOOP: (i128, i128) = (4, 12);
const LOOP_WRAPS: usize = 6;
const ON_THE_WRAP: [&[Turn]; 2] = [&[Turn { pass: 1, early: 0, to: FASTER }, Turn { pass: 3, early: 0, to: FIRST }, Turn { pass: 5, early: 0, to: HALF }], &[Turn { pass: 1, early: 0, to: SLOWER }, Turn { pass: 2, early: 0, to: DOUBLE }]];
const BEFORE_THE_WRAP: [&[Turn]; 3] = [&[Turn { pass: 1, early: 1, to: FASTER }], &[Turn { pass: 1, early: 1, to: SLOWER }], &[Turn { pass: 1, early: 2, to: DOUBLE }]];
const BESIDE_THE_WRAP: [&[Turn]; 5] = [&[Turn { pass: 1, early: 0, to: FASTER }], &[Turn { pass: 1, early: 0, to: SLOWER }], &[Turn { pass: 1, early: 1, to: FASTER }], &[Turn { pass: 1, early: 1, to: SLOWER }], &[Turn { pass: 1, early: 2, to: DOUBLE }]];
const GATE_STEP: i128 = 8;
const GATE_CHANGE: i128 = 2_000;
const SOUNDING_GATE: f64 = 0.5;
const MAX_FRAMES: usize = 1_024;
const RAGGED: [usize; 12] = [1, 7, 64, 3, 512, 128, 256, 1, 33, 900, 17, 256];
const KEY: u8 = 60;
const NOTE_BEATS: f32 = 0.25;
const ENVELOPE_MS: f64 = 1.0;
const CORE_LEVEL: f64 = 0.25;
const BURST: &str = "burst";
const BURST_LEVEL: i16 = 8_192;
const BURST_SECONDS: f64 = 0.01;
const SHOWN: usize = 4;
const SOURCES: [Source; 5] = [Source::Metronome, Source::Notes, Source::LockedArp, Source::FreeArp, Source::Clips];
const LOOPING: [Source; 4] = [Source::Metronome, Source::Notes, Source::LockedArp, Source::Clips];

fn bpm(hundredths: i128) -> f64 {
    hundredths as f64 / HUNDREDTHS as f64
}

fn rounded(over: i128, under: i128) -> i128 {
    (2 * over + under).div_euclid(2 * under)
}

#[derive(Clone, Copy)]
struct Pace {
    rate: i128,
    hundredths: i128,
}

impl Pace {
    fn named(self) -> String {
        format!("{} bpm at {} Hz", bpm(self.hundredths), self.rate)
    }
}

#[derive(Clone, Copy)]
enum At {
    Beat(i128),
    After(i128, i128),
}

#[derive(Clone, Copy)]
struct Turn {
    pass: usize,
    early: i128,
    to: i128,
}

#[derive(Clone, Copy)]
enum Cue {
    Tempo(i128),
    Press,
    Lift,
}

#[derive(Clone, Copy)]
struct Line {
    frame: i128,
    scaled: i128,
    hundredths: i128,
}

#[derive(Clone)]
struct Map {
    pace: Pace,
    lines: Vec<Line>,
}

impl Map {
    fn new(pace: Pace) -> Map {
        Map { pace, lines: vec![Line { frame: 0, scaled: 0, hundredths: pace.hundredths }] }
    }

    fn per_beat(&self) -> i128 {
        self.pace.rate * SECONDS_PER_MINUTE * HUNDREDTHS
    }

    fn on(&self, line: Line, parts: i128) -> i128 {
        line.frame + rounded(parts * self.per_beat() / PARTS - line.scaled, line.hundredths)
    }

    fn landed(&self, parts: i128) -> i128 {
        let ends = self.lines.iter().skip(1).map(|line| line.frame).chain(std::iter::once(i128::MAX));
        self.lines.iter().zip(ends).map(|(&line, end)| (self.on(line, parts).max(line.frame), end)).find(|&(at, end)| at < end).map_or(i128::MAX, |(at, _)| at)
    }

    fn struck(&self, beat: i128) -> i128 {
        self.landed(beat * PARTS)
    }

    fn change(&mut self, frame: i128, hundredths: i128) {
        let last = self.lines[self.lines.len() - 1];
        self.lines.push(Line { frame, scaled: last.scaled + (frame - last.frame) * last.hundredths, hundredths });
    }

    fn then(mut self, at: At, hundredths: i128) -> Map {
        let frame = match at {
            At::Beat(beat) => self.struck(beat),
            At::After(beat, frames) => self.struck(beat) + frames,
        };
        self.change(frame, hundredths);
        self
    }

    fn cues(&self) -> Vec<(i128, Cue)> {
        self.lines[1..].iter().map(|line| (line.frame, Cue::Tempo(line.hundredths))).collect()
    }

    fn named(&self) -> String {
        let changes: String = self.lines[1..].iter().map(|line| format!(", {} bpm from frame {}", bpm(line.hundredths), line.frame)).collect();
        format!("{}{changes}", self.pace.named())
    }
}

fn looped(map: &Map, until: i128, limit: usize) -> (Vec<(i128, i128)>, Vec<i128>) {
    let (start, end) = LOOP;
    let mut changes = map.lines[1..].iter().copied().peekable();
    let (mut line, mut beat) = (map.lines[0], 0);
    let (mut strikes, mut wraps) = (Vec::new(), Vec::new());
    while wraps.len() < limit {
        let wrap = map.on(line, end * PARTS).max(line.frame);
        let turn = changes.next_if(|change| change.frame < wrap);
        let close = turn.map_or(wrap, |change| change.frame).min(until);
        while beat < end && map.on(line, beat * PARTS).max(line.frame) < close {
            strikes.push((beat, map.on(line, beat * PARTS).max(line.frame)));
            beat += 1;
        }
        if close == until {
            break;
        }
        line = match turn {
            Some(change) => Line { scaled: line.scaled + (change.frame - line.frame) * line.hundredths, ..change },
            None => {
                wraps.push(wrap);
                beat = start;
                let hundredths = changes.next_if(|change| change.frame == wrap).map_or(line.hundredths, |change| change.hundredths);
                Line { frame: wrap - rounded(start * map.per_beat(), hundredths), scaled: 0, hundredths }
            }
        };
    }
    (strikes, wraps)
}

fn loop_map(turns: &[Turn]) -> Map {
    turns.iter().fold(Map::new(CD_128), |mut map, turn| {
        let wrap = looped(&map, i128::MAX, turn.pass).1.last().copied().unwrap_or(0);
        map.change(wrap - turn.early, turn.to);
        map
    })
}

fn loop_end(map: &Map) -> i128 {
    looped(map, i128::MAX, LOOP_WRAPS).1.last().copied().unwrap_or(0) + OFF_BEAT
}

fn five(at: impl Fn(i128) -> At) -> Map {
    FIVE.iter().fold(Map::new(CD_128), |map, &(beat, to)| map.then(at(beat), to))
}

fn struck_patch() -> Row {
    let mut patch = Params::DEFAULT;
    patch.amp.attack_ms = ENVELOPE_MS;
    patch.amp.release_ms = ENVELOPE_MS;
    Row::Core(core_layer(CORE_LEVEL, patch))
}

fn noted(spans: &[(f32, f32)]) -> Track {
    let notes: Vec<Note> = spans.iter().map(|&(start, length)| Note { pitch: KEY, start, length, velocity: VELOCITY, articulation: Articulation::PLAIN }).collect();
    let beats = spans.iter().map(|&(start, length)| start + length).fold(1.0, f32::max).ceil() as i32;
    Track { rack: vec![midi(Arp::DEFAULT), struck_patch()], clips: vec![Clip { start: 0, length: beats * TICKS_PER_BEAT, label: String::new(), notes, file: None }], ..Track::blank() }
}

fn arped(retrigger: bool, gate: f64) -> Track {
    Track { rack: vec![midi(Arp { on: true, rate: Division::Quarter, gate, retrigger, ..Arp::DEFAULT }), struck_patch()], ..Track::blank() }
}

fn bursts(beats: &[i128]) -> Track {
    Track { clips: beats.iter().map(|&beat| Clip::audio(beat as i32 * TICKS_PER_BEAT, TICKS_PER_BEAT, String::from(BURST), String::from(BURST))).collect(), ..Track::audio() }
}

fn burst() -> Arc<Wave> {
    let rate = CD_RATE as f64;
    Arc::new(Wave::sound(String::from(BURST), rate, 1, Depth::Pcm16, pcm16(vec![BURST_LEVEL; (BURST_SECONDS * rate) as usize])))
}

fn song(pace: Pace, track: Track, metronome: bool) -> Project {
    let mut project = Project::new();
    project.bpm = bpm(pace.hundredths);
    project.metronome = metronome;
    project.tracks = vec![track];
    project
}

#[derive(Clone, Copy, PartialEq)]
enum Source {
    Metronome,
    Notes,
    LockedArp,
    FreeArp,
    Clips,
}

impl Source {
    fn named(self) -> &'static str {
        match self {
            Source::Metronome => "the metronome's clicks",
            Source::Notes => "a Core note on every beat",
            Source::LockedArp => "a held quarter note arp locked to the song grid",
            Source::FreeArp => "a held quarter note arp retriggered by its key",
            Source::Clips => "a 44.1 kHz burst clip on every beat",
        }
    }

    fn project(self, pace: Pace, beats: &[i128]) -> Project {
        let track = match self {
            Source::Metronome => Track::audio(),
            Source::Notes => noted(&beats.iter().map(|&beat| (beat as f32, NOTE_BEATS)).collect::<Vec<_>>()),
            Source::LockedArp => arped(false, Arp::MIN_GATE),
            Source::FreeArp => arped(true, Arp::MIN_GATE),
            Source::Clips => bursts(beats),
        };
        song(pace, track, self == Source::Metronome)
    }

    fn held(self) -> bool {
        matches!(self, Source::LockedArp | Source::FreeArp)
    }
}

struct Take {
    audio: Audio,
    renderer: Renderer,
    project: Project,
    waves: [Arc<Wave>; 1],
    left: Vec<f32>,
    right: Vec<f32>,
    out: Vec<f32>,
}

impl Take {
    fn new(project: Project, rate: i128, held: bool, range: Option<(i128, i128)>) -> Take {
        let (mut audio, mut renderer) = Audio::open(rate as f64, MAX_FRAMES, support::inline());
        renderer.patient();
        let waves = [burst()];
        audio.sync(&project, None, &[], &waves);
        audio.set_loop(range.map(|(start, end)| (start as f64, end as f64)));
        if held {
            audio.note_on(0, KEY, VELOCITY);
        }
        audio.play(0.0);
        Take { audio, renderer, project, waves, left: vec![0.0; MAX_FRAMES], right: vec![0.0; MAX_FRAMES], out: Vec::new() }
    }

    fn render(&mut self, to: i128, sizes: &mut impl Iterator<Item = usize>) {
        while (self.out.len() as i128) < to {
            let n = sizes.next().unwrap_or(BLOCK).min((to - self.out.len() as i128) as usize).min(MAX_FRAMES);
            self.renderer.render(&mut self.left[..n], &mut self.right[..n]);
            self.out.extend_from_slice(&self.left[..n]);
        }
    }

    fn cue(&mut self, cue: Cue) {
        match cue {
            Cue::Tempo(hundredths) => {
                self.project.bpm = bpm(hundredths);
                self.audio.sync(&self.project, None, &[], &self.waves);
            }
            Cue::Press => self.audio.note_on(0, KEY, VELOCITY),
            Cue::Lift => self.audio.note_off(0, KEY),
        }
    }

    fn run(mut self, cues: &[(i128, Cue)], end: i128, mut sizes: impl Iterator<Item = usize>) -> Take {
        let mut cues = cues.to_vec();
        cues.sort_by_key(|&(frame, _)| frame);
        for (frame, cue) in cues {
            self.render(frame, &mut sizes);
            self.cue(cue);
        }
        self.render(end, &mut sizes);
        self
    }

    fn onsets(&self) -> Vec<usize> {
        let mut onsets = Onsets::default();
        onsets.feed(&self.out);
        onsets.at
    }

    fn silent_from(&self, from: i128) -> i128 {
        self.out[from as usize..].iter().rposition(|sample| sample.abs() > SILENT).map_or(from, |at| from + at as i128 + 1)
    }
}

fn even() -> impl Iterator<Item = usize> {
    std::iter::repeat(BLOCK)
}

fn ragged() -> impl Iterator<Item = usize> {
    RAGGED.iter().copied().cycle()
}

fn played(source: Source, map: &Map, beats: i128, sizes: impl Iterator<Item = usize>) -> Vec<usize> {
    let listed: Vec<i128> = (0..beats).collect();
    Take::new(source.project(map.pace, &listed), map.pace.rate, source.held(), None).run(&map.cues(), map.struck(beats), sizes).onsets()
}

fn looping(source: Source, map: &Map, until: i128, sizes: impl Iterator<Item = usize>) -> Take {
    let listed: Vec<i128> = (0..=LOOP.1).collect();
    Take::new(source.project(map.pace, &listed), map.pace.rate, source.held(), Some(LOOP)).run(&map.cues(), until, sizes)
}

fn wanted(map: &Map, beats: i128) -> Vec<(i128, i128)> {
    (0..beats).map(|beat| (beat, map.struck(beat))).collect()
}

fn nearest(frames: &[i128], to: i128) -> Option<i128> {
    let at = frames.partition_point(|&frame| frame < to);
    [at.checked_sub(1), Some(at)].into_iter().flatten().filter_map(|index| frames.get(index).copied()).min_by_key(|frame| frame.abs_diff(to))
}

fn rise(onsets: &[usize], wanted: &[(i128, i128)]) -> Option<i128> {
    onsets.first().zip(wanted.first()).map(|(&at, &(_, frame))| at as i128 - frame).filter(|rise| (0..=WITHIN as i128).contains(rise))
}

fn strikes(onsets: &[usize], wanted: &[(i128, i128)]) -> Vec<i128> {
    let rise = rise(onsets, wanted).unwrap_or(0);
    onsets.iter().map(|&at| at as i128 - rise).collect()
}

fn worst(onsets: &[usize], wanted: &[(i128, i128)]) -> (i128, i128) {
    let heard = strikes(onsets, wanted);
    wanted.iter().filter_map(|&(beat, frame)| nearest(&heard, frame).map(|at| (beat, at - frame))).max_by_key(|&(_, error)| error.abs()).unwrap_or((0, 0))
}

fn slips(onsets: &[usize], wanted: &[(i128, i128)]) -> Option<String> {
    let Some(rise) = rise(onsets, wanted) else {
        return Some(format!("heard first at frame {:?}, not within {WITHIN} frames after beat 0 at frame {:?}", onsets.first(), wanted.first().map(|&(_, frame)| frame)));
    };
    let heard = strikes(onsets, wanted);
    let missed: Vec<(i128, i128, Option<i128>)> = wanted.iter().filter(|&&(_, frame)| heard.binary_search(&frame).is_err()).map(|&(beat, frame)| (beat, frame, nearest(&heard, frame))).collect();
    let stray: Vec<i128> = heard.iter().copied().filter(|&at| !wanted.iter().any(|&(_, frame)| frame == at)).collect();
    (heard.len() != wanted.len() || !missed.is_empty() || !stray.is_empty()).then(|| format!("{} onsets for {} beats, each heard {rise} after its strike; missed as (beat, wanted frame, nearest strike) {:?}; struck where no beat falls due at frames {:?}", heard.len(), wanted.len(), &missed[..missed.len().min(SHOWN)], &stray[..stray.len().min(SHOWN)]))
}

fn every_once(source: Source, maps: &[Map], beats: i128, scene: &str) {
    let (mut slipped, mut count, mut most) = (Vec::new(), 0, (0, 0i128, String::new()));
    for map in maps {
        let wanted = wanted(map, beats);
        let onsets = played(source, map, beats, even());
        count += onsets.len();
        let (beat, error) = worst(&onsets, &wanted);
        if most.2.is_empty() || error.abs() > most.1.abs() {
            most = (beat, error, map.named());
        }
        slipped.extend(slips(&onsets, &wanted).map(|slip| format!("at {}: {slip}", map.named())));
    }
    println!("{} {scene}: {} tempo plans, {count} onsets, the worst {:+} frames from its strike at beat {} at {}", source.named(), maps.len(), most.1, most.0, most.2);
    assert!(slipped.is_empty(), "wanted {} {scene} struck exactly once on each beat's frame, beat b on round(b × rate × 60 / bpm) counted from the last tempo change before it, or on the change frame itself when it falls due there; {} of {} tempo plans went wrong, the first {}", source.named(), slipped.len(), maps.len(), slipped[..slipped.len().min(SHOWN)].join("; "));
}

fn on_a_whole_frame(source: Source) {
    let maps = [SLOWER, FASTER].map(|to| Map::new(CD_128).then(At::Beat(WHOLE_FRAME_BEAT), to));
    every_once(source, &maps, BEATS, "with the tempo changing on beat 8, frame 165375, a whole frame at 128 bpm and 44.1 kHz");
}

fn on_an_old_tie(source: Source) {
    let maps = [SLOWER, FASTER, HALF].map(|to| Map::new(CD_128).then(At::Beat(OLD_TIE_BEAT), to));
    every_once(source, &maps, BEATS, "with the tempo changing on beat 4, 82687.5 frames at 128 bpm and 44.1 kHz and so struck on frame 82688");
}

fn on_a_new_tie(source: Source) {
    let maps = [NEW_TIE_BEAT, OLD_TIE_BEAT].map(|beat| Map::new(CD_128).then(At::Beat(beat), HALF));
    every_once(source, &maps, BEATS, "with the tempo halving to 64 bpm on beat 2, which then lies exactly half a frame before the change, or on beat 4, which puts beats 6, 10 and 14 on half-frame ties of the new tempo");
}

fn on_every_beat(source: Source) {
    let maps: Vec<Map> = PACES.iter().flat_map(|&pace| (1..=SWEPT_BEATS).flat_map(move |beat| NEW_TEMPOS.map(|to| Map::new(pace).then(At::Beat(beat), to)))).collect();
    every_once(source, &maps, BEATS, "with the tempo changing on each of beats 1 to 8 in turn, from 128 bpm at 44.1 kHz, 174 bpm at 48 kHz and 137.3 bpm at 96 kHz, to 90, 174, 64 and 256 bpm");
}

fn one_frame_after(source: Source) {
    let maps = ROUNDED_DOWN.map(|(beat, to)| Map::new(CD_128).then(At::After(beat, 1), to));
    every_once(source, &maps, BEATS, "with the tempo speeding up one frame after beat 5 or 7, which round down at 128 bpm and 44.1 kHz and so lie less than half a frame before the change at the new tempo");
}

fn through_five(source: Source) {
    every_once(source, &[five(At::Beat)], LONG_BEATS, "through tempo changes on beats 8, 12, 16, 20 and 24, from 128 to 90, 174, back to 128, 64 and back to 128 bpm at 44.1 kHz");
}

fn every_pass(source: Source, plans: &[&[Turn]], scene: &str) {
    let (mut slipped, mut count, mut most) = (Vec::new(), 0, (0, 0i128, String::new()));
    for plan in plans {
        let map = loop_map(plan);
        let until = loop_end(&map);
        let (wanted, wraps) = looped(&map, until, usize::MAX);
        let take = looping(source, &map, until, even());
        let onsets = take.onsets();
        count += onsets.len();
        let (beat, error) = worst(&onsets, &wanted);
        if most.2.is_empty() || error.abs() > most.1.abs() {
            most = (beat, error, map.named());
        }
        slipped.extend(slips(&onsets, &wanted).map(|slip| format!("at {}: {slip}", map.named())));
        let wrapped = usize::from(take.audio.position().wraps);
        if wrapped != wraps.len() {
            slipped.push(format!("at {}: wrapped {wrapped} times, wanted {} wraps on frames {wraps:?}", map.named(), wraps.len()));
        }
    }
    println!("{} {scene}: {} tempo plans, {count} onsets, the worst {:+} frames from its strike at beat {} at {}", source.named(), plans.len(), most.1, most.0, most.2);
    assert!(
        slipped.is_empty(),
        "wanted {} in a loop over beats {} to {} {scene} struck exactly once on each beat of every pass, beat b of a pass on round(b × rate × 60 / bpm) less round(start × rate × 60 / bpm) after the frame it wraps on, or on round(beats × rate × 60 / bpm) after the last tempo change within it, never before that change; {} of {} tempo plans went wrong, the first {}",
        source.named(),
        LOOP.0,
        LOOP.1,
        slipped.len(),
        plans.len(),
        slipped[..slipped.len().min(SHOWN)].join("; ")
    );
}

fn on_the_wrap(source: Source) {
    every_pass(source, &ON_THE_WRAP, "with the tempo changing on the frame of a wrap, once to 174, back to 128 and to 64 bpm, once to 90 and to 256 bpm");
}

fn before_the_wrap(source: Source) {
    every_pass(source, &BEFORE_THE_WRAP, "with the tempo changing one or two frames before the first wrap, whose beat 12 lies on a half-frame tie at 128 bpm and 44.1 kHz");
}

fn released(maps: &[Map], spans: &[(i128, i128)], scene: &str) {
    let mut parted = Vec::new();
    for map in maps {
        for &(start, end) in spans {
            let (on, off, tail) = (map.struck(start), map.struck(end), map.struck(end + 1));
            let note = Take::new(song(map.pace, noted(&[(start as f32, (end - start) as f32)]), false), map.pace.rate, false, None).run(&map.cues(), tail, even());
            let cues: Vec<(i128, Cue)> = map.cues().into_iter().chain([(on, Cue::Press), (off, Cue::Lift)]).collect();
            let key = Take::new(song(map.pace, noted(&[]), false), map.pace.rate, false, None).run(&cues, tail, even());
            let apart = note.out.iter().zip(&key.out).position(|(a, b)| a.to_bits() != b.to_bits());
            println!("a note from beat {start} to {end} {scene} at {}: pressed on frame {on}, wanted lifted on frame {off}, silent from frame {}, a key lifted there silent from {}, first apart {apart:?}", map.named(), note.silent_from(on), key.silent_from(on));
            if let Some(frame) = apart {
                parted.push(format!("from beat {start} to {end} at {}: apart from frame {frame}, the note silent from frame {} and the key from {}", map.named(), note.silent_from(on), key.silent_from(on)));
            }
        }
    }
    assert!(parted.is_empty(), "wanted a Core note {scene} to sound sample for sample as a key pressed on its start's frame and lifted on its end's frame, each round(beat × rate × 60 / bpm) counted from the last tempo change before it; {} apart, {}", parted.len(), parted.join("; "));
}

fn gated(source: Source) {
    let release = (ENVELOPE_MS * CD_RATE as f64 / MILLISECONDS).round() as i128;
    let gate_end = GATE_STEP * PARTS + (SOUNDING_GATE * PARTS as f64) as i128;
    let mut late = Vec::new();
    for to in [HALF, DOUBLE, SLOWER] {
        let map = Map::new(CD_128).then(At::After(GATE_STEP, GATE_CHANGE), to);
        let (step, next, off, kept) = (map.struck(GATE_STEP), map.struck(GATE_STEP + 1), map.landed(gate_end), Map::new(CD_128).landed(gate_end));
        let take = Take::new(song(CD_128, arped(source == Source::FreeArp, SOUNDING_GATE), false), CD_RATE, true, None).run(&map.cues(), next, even());
        let silent = take.silent_from(step);
        println!("{} step on beat {GATE_STEP} with a gate of {SOUNDING_GATE} at {}: struck on frame {step}, wanted released on frame {off}, silent from frame {silent}, the old tempo's gate ends on frame {kept}", source.named(), map.named());
        if !(off..=off + release + WITHIN as i128).contains(&silent) {
            late.push(format!("at {} silent from frame {silent}, wanted from {off} to {}, the old tempo's gate ending on frame {kept}", map.named(), off + release + WITHIN as i128));
        }
    }
    assert!(late.is_empty(), "wanted {} step struck on beat {GATE_STEP} with a gate of {SOUNDING_GATE}, still sounding when the tempo changes {GATE_CHANGE} frames later, released on beat {} at the new tempo and silent within its {release} frame release, as a song note held across a change is; {}", source.named(), GATE_STEP as f64 + SOUNDING_GATE, late.join("; "));
}

fn apart(ragged: &[usize], even: &[usize]) -> Option<String> {
    let first = ragged.iter().zip(even).position(|(a, b)| a != b);
    (first.is_some() || ragged.len() != even.len()).then(|| format!("{} ragged and {} even onsets, first apart at onset {first:?}, as (ragged, even) {:?}", ragged.len(), even.len(), first.map(|at| (ragged[at], even[at]))))
}

#[test]
fn the_metronome_clicks_once_on_a_beat_where_the_tempo_changes_on_a_whole_frame() {
    on_a_whole_frame(Source::Metronome);
}

#[test]
fn a_core_note_strikes_once_on_a_beat_where_the_tempo_changes_on_a_whole_frame() {
    on_a_whole_frame(Source::Notes);
}

#[test]
fn an_arp_locked_to_the_grid_steps_once_on_a_beat_where_the_tempo_changes_on_a_whole_frame() {
    on_a_whole_frame(Source::LockedArp);
}

#[test]
fn a_retriggered_arp_steps_once_on_a_beat_where_the_tempo_changes_on_a_whole_frame() {
    on_a_whole_frame(Source::FreeArp);
}

#[test]
fn an_audio_clip_starts_once_on_a_beat_where_the_tempo_changes_on_a_whole_frame() {
    on_a_whole_frame(Source::Clips);
}

#[test]
fn the_metronome_clicks_once_on_a_beat_where_the_tempo_changes_on_a_half_frame_tie_of_the_old_tempo() {
    on_an_old_tie(Source::Metronome);
}

#[test]
fn a_core_note_strikes_once_on_a_beat_where_the_tempo_changes_on_a_half_frame_tie_of_the_old_tempo() {
    on_an_old_tie(Source::Notes);
}

#[test]
fn an_arp_locked_to_the_grid_steps_once_on_a_beat_where_the_tempo_changes_on_a_half_frame_tie_of_the_old_tempo() {
    on_an_old_tie(Source::LockedArp);
}

#[test]
fn a_retriggered_arp_steps_once_on_a_beat_where_the_tempo_changes_on_a_half_frame_tie_of_the_old_tempo() {
    on_an_old_tie(Source::FreeArp);
}

#[test]
fn an_audio_clip_starts_once_on_a_beat_where_the_tempo_changes_on_a_half_frame_tie_of_the_old_tempo() {
    on_an_old_tie(Source::Clips);
}

#[test]
fn the_metronome_clicks_once_on_half_frame_ties_of_the_new_tempo() {
    on_a_new_tie(Source::Metronome);
}

#[test]
fn a_core_note_strikes_once_on_half_frame_ties_of_the_new_tempo() {
    on_a_new_tie(Source::Notes);
}

#[test]
fn an_arp_locked_to_the_grid_steps_once_on_half_frame_ties_of_the_new_tempo() {
    on_a_new_tie(Source::LockedArp);
}

#[test]
fn a_retriggered_arp_steps_once_on_half_frame_ties_of_the_new_tempo() {
    on_a_new_tie(Source::FreeArp);
}

#[test]
fn an_audio_clip_starts_once_on_half_frame_ties_of_the_new_tempo() {
    on_a_new_tie(Source::Clips);
}

#[test]
fn the_metronome_clicks_once_on_whichever_beat_the_tempo_changes_at_three_rates() {
    on_every_beat(Source::Metronome);
}

#[test]
fn a_core_note_strikes_once_on_whichever_beat_the_tempo_changes_at_three_rates() {
    on_every_beat(Source::Notes);
}

#[test]
fn an_arp_locked_to_the_grid_steps_once_on_whichever_beat_the_tempo_changes_at_three_rates() {
    on_every_beat(Source::LockedArp);
}

#[test]
fn a_retriggered_arp_steps_once_on_whichever_beat_the_tempo_changes_at_three_rates() {
    on_every_beat(Source::FreeArp);
}

#[test]
fn an_audio_clip_starts_once_on_whichever_beat_the_tempo_changes_at_three_rates() {
    on_every_beat(Source::Clips);
}

#[test]
fn the_metronome_clicks_once_when_the_tempo_speeds_up_one_frame_after_its_beat() {
    one_frame_after(Source::Metronome);
}

#[test]
fn a_core_note_strikes_once_when_the_tempo_speeds_up_one_frame_after_its_beat() {
    one_frame_after(Source::Notes);
}

#[test]
fn an_arp_locked_to_the_grid_steps_once_when_the_tempo_speeds_up_one_frame_after_its_beat() {
    one_frame_after(Source::LockedArp);
}

#[test]
fn a_retriggered_arp_steps_once_when_the_tempo_speeds_up_one_frame_after_its_beat() {
    one_frame_after(Source::FreeArp);
}

#[test]
fn an_audio_clip_starts_once_when_the_tempo_speeds_up_one_frame_after_its_beat() {
    one_frame_after(Source::Clips);
}

#[test]
fn the_metronome_clicks_once_through_five_tempo_changes_on_beats_and_back_to_the_first() {
    through_five(Source::Metronome);
}

#[test]
fn a_core_note_strikes_once_through_five_tempo_changes_on_beats_and_back_to_the_first() {
    through_five(Source::Notes);
}

#[test]
fn an_arp_locked_to_the_grid_steps_once_through_five_tempo_changes_on_beats_and_back_to_the_first() {
    through_five(Source::LockedArp);
}

#[test]
fn a_retriggered_arp_steps_once_through_five_tempo_changes_on_beats_and_back_to_the_first() {
    through_five(Source::FreeArp);
}

#[test]
fn an_audio_clip_starts_once_through_five_tempo_changes_on_beats_and_back_to_the_first() {
    through_five(Source::Clips);
}

#[test]
fn every_source_strikes_once_through_five_tempo_changes_between_beats_and_back_to_the_first() {
    for source in SOURCES {
        every_once(source, &[five(|beat| At::After(beat, OFF_BEAT))], LONG_BEATS, "through tempo changes 5000 frames after beats 8, 12, 16, 20 and 24, from 128 to 90, 174, back to 128, 64 and back to 128 bpm at 44.1 kHz");
    }
}

#[test]
fn the_metronome_clicks_once_every_pass_when_the_tempo_changes_on_the_loop_wrap() {
    on_the_wrap(Source::Metronome);
}

#[test]
fn a_core_note_on_the_loop_start_strikes_once_every_pass_when_the_tempo_changes_on_the_loop_wrap() {
    on_the_wrap(Source::Notes);
}

#[test]
fn an_arp_locked_to_the_grid_steps_once_every_pass_when_the_tempo_changes_on_the_loop_wrap() {
    on_the_wrap(Source::LockedArp);
}

#[test]
fn an_audio_clip_on_the_loop_start_plays_once_every_pass_when_the_tempo_changes_on_the_loop_wrap() {
    on_the_wrap(Source::Clips);
}

#[test]
fn the_metronome_clicks_once_every_pass_when_the_tempo_changes_just_before_the_loop_wrap() {
    before_the_wrap(Source::Metronome);
}

#[test]
fn a_core_note_on_the_loop_start_strikes_once_every_pass_when_the_tempo_changes_just_before_the_loop_wrap() {
    before_the_wrap(Source::Notes);
}

#[test]
fn an_arp_locked_to_the_grid_steps_once_every_pass_when_the_tempo_changes_just_before_the_loop_wrap() {
    before_the_wrap(Source::LockedArp);
}

#[test]
fn an_audio_clip_on_the_loop_start_plays_once_every_pass_when_the_tempo_changes_just_before_the_loop_wrap() {
    before_the_wrap(Source::Clips);
}

#[test]
fn a_note_on_the_loop_end_never_sounds_when_the_tempo_changes_on_or_just_before_the_wrap() {
    let mut heard = Vec::new();
    for plan in BESIDE_THE_WRAP {
        let map = loop_map(plan);
        let take = Take::new(Source::Notes.project(CD_128, &[LOOP.1]), CD_RATE, false, Some(LOOP)).run(&map.cues(), loop_end(&map), even());
        let onsets = take.onsets();
        println!("a Core note on beat {}, the loop's end, at {}: heard at frames {onsets:?}", LOOP.1, map.named());
        if !onsets.is_empty() {
            heard.push(format!("at {} heard at frames {:?}", map.named(), &onsets[..onsets.len().min(SHOWN)]));
        }
    }
    assert!(heard.is_empty(), "wanted a Core note on beat {}, the end of a loop over beats {} to {}, never heard however the tempo changes on or just before the wrap; {} of {} tempo plans sounded it, {}", LOOP.1, LOOP.0, LOOP.1, heard.len(), BESIDE_THE_WRAP.len(), heard.join("; "));
}

#[test]
fn a_note_held_across_a_tempo_change_on_a_whole_frame_releases_on_its_beat_at_the_new_tempo() {
    let maps = NEW_TEMPOS.map(|to| Map::new(CD_128).then(At::Beat(WHOLE_FRAME_BEAT), to));
    released(&maps, &[(6, 10)], "held across a tempo change on beat 8, a whole frame at 128 bpm and 44.1 kHz");
}

#[test]
fn a_note_held_across_a_tempo_change_on_a_half_frame_tie_releases_on_its_beat_at_the_new_tempo() {
    let maps = NEW_TEMPOS.map(|to| Map::new(CD_128).then(At::Beat(OLD_TIE_BEAT), to));
    released(&maps, &[(2, 6)], "held across a tempo change on beat 4, a half-frame tie at 128 bpm and 44.1 kHz");
}

#[test]
fn a_note_held_through_five_tempo_changes_releases_on_its_beat() {
    released(&[five(At::Beat), five(|beat| At::After(beat, OFF_BEAT))], &[(6, 30)], "held through five tempo changes, on beats and between them, back to 128 bpm twice");
}

#[test]
fn a_note_ending_or_starting_on_the_beat_where_the_tempo_changes_does_so_on_the_change_frame() {
    let whole = [SLOWER, FASTER].map(|to| Map::new(CD_128).then(At::Beat(WHOLE_FRAME_BEAT), to));
    let tied = [SLOWER, FASTER, HALF].map(|to| Map::new(CD_128).then(At::Beat(OLD_TIE_BEAT), to));
    released(&whole, &[(4, WHOLE_FRAME_BEAT), (WHOLE_FRAME_BEAT, 12)], "ending or starting on beat 8, where the tempo changes on a whole frame");
    released(&tied, &[(2, OLD_TIE_BEAT), (OLD_TIE_BEAT, 6)], "ending or starting on beat 4, where the tempo changes on a half-frame tie");
}

#[test]
fn an_arp_step_locked_to_the_grid_sounding_across_a_tempo_change_releases_on_its_gate_at_the_new_tempo() {
    gated(Source::LockedArp);
}

#[test]
fn a_retriggered_arp_step_sounding_across_a_tempo_change_releases_on_its_gate_at_the_new_tempo() {
    gated(Source::FreeArp);
}

#[test]
fn ragged_blocks_strike_every_source_on_the_same_frames_as_even_blocks_around_every_tempo_change() {
    let (beat, to) = ROUNDED_DOWN[0];
    let maps = [five(At::Beat), five(|beat| At::After(beat, OFF_BEAT)), Map::new(CD_128).then(At::Beat(OLD_TIE_BEAT), SLOWER), Map::new(CD_128).then(At::After(beat, 1), to)];
    let (mut parted, mut compared) = (Vec::new(), 0);
    for source in SOURCES {
        for map in &maps {
            let (cut, whole) = (played(source, map, LONG_BEATS, ragged()), played(source, map, LONG_BEATS, even()));
            compared += whole.len();
            parted.extend(apart(&cut, &whole).map(|apart| format!("{} at {}: {apart}", source.named(), map.named())));
        }
    }
    for source in LOOPING {
        for plan in [ON_THE_WRAP[0], BEFORE_THE_WRAP[0]] {
            let map = loop_map(plan);
            let until = loop_end(&map);
            let (cut, whole) = (looping(source, &map, until, ragged()).onsets(), looping(source, &map, until, even()).onsets());
            compared += whole.len();
            parted.extend(apart(&cut, &whole).map(|apart| format!("{} looping at {}: {apart}", source.named(), map.named())));
        }
    }
    println!("ragged against even blocks around tempo changes: {compared} onsets compared, {} sources and plans apart", parted.len());
    assert!(parted.is_empty(), "wanted every source struck on the same frames in ragged blocks of {RAGGED:?} as in blocks of {BLOCK}, through five tempo changes, a change on a half-frame tie, a change one frame after a beat and changes on and before loop wraps; {}", parted.join("; "));
}
