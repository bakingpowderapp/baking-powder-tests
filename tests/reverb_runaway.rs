use bp::factory::PRESETS;
use bp::fx::params::{Reverb, Tank};
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};
use bp::json::{self, Json};
use std::f64::consts::TAU;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{iter, panic, thread};
use support::{CHORD, SAMPLE_RATE, frames, peak_of};

const BPM: f64 = 120.0;
const BLOCK: usize = 256;
const MAX_FRAMES: usize = 1024;
const RUN_SECONDS: f64 = 12.0;
const HELD_SECONDS: f64 = 8.0;
const RENDER_SECONDS: f64 = 4.0;
const BURST_SECONDS: f64 = 0.25;
const LAST_SECOND: f64 = 1.0;
const LOW_HZ: f64 = 20.0;
const HIGH_HZ: f64 = 20_000.0;
const SMALL: f64 = 0.1;
const LONGEST: f64 = 60.0;
const FULL_SHIMMER: f64 = Reverb::MAX_SHIMMER;
const SOME_SHIMMER: f64 = 0.6;
const SHORTER: f64 = 20.0;
const SHORTER_STILL: f64 = 10.0;
const HALF_SHIMMER: f64 = 0.5;
const RINGS_AT_MOST_DBFS: f32 = 8.0;
const RINGS_AT_LEAST_DBFS: f32 = 3.0;
const FLOOR_DBFS: f32 = 7.05;
const OVER_THE_INPUT_DB: f32 = 19.05;
const QUIET_DBFS: f32 = -12.0;
const HOT_DBFS: f32 = 12.0;
const HOT_HEADROOM_DB: f32 = 8.0;
const SEED: u64 = 0x5EED_0000_0000_0019;
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

const RENDERED_BEFORE_THE_BOUND: [(&str, u64); 73] = [
    ("Effects/Reverb/Alcove.json", 0x6378ac2c01aed64a),
    ("Effects/Reverb/Atrium.json", 0x620e33121a6a5c65),
    ("Effects/Reverb/Booth.json", 0x158dcc8b7d1fd081),
    ("Effects/Reverb/Foil.json", 0x44054b14092d6840),
    ("Effects/Reverb/Gallery.json", 0x1e895def77d52e35),
    ("Effects/Reverb/Sheet.json", 0x6bec9b35d51e162f),
    ("Effects/Reverb/Slab.json", 0x541a2e2dcca883a9),
    ("Effects/Reverb/Tin.json", 0xfdc0acb7d4403f3f),
    ("Effects/Reverb/Vault.json", 0xbd294b4adad9c351),
    ("Instruments/Basses/Churn.json", 0xf0f2c9fb113e017f),
    ("Instruments/Basses/Moss.json", 0x0a35c476991b480a),
    ("Instruments/Chords/Airy.json", 0x862ba7c329584441),
    ("Instruments/Chords/Beacon.json", 0xb69f585b7ce76807),
    ("Instruments/Chords/Rush.json", 0x4add4b4626c23e62),
    ("Instruments/Drums/Clap/Arena.json", 0xb1ae1403b1eaa805),
    ("Instruments/Drums/Clap/Snap.json", 0xfb72a1396648e999),
    ("Instruments/Drums/Hats/Open/Glint.json", 0x8fa2f170f8579a0a),
    ("Instruments/Drums/Hats/Open/Sizzle.json", 0xdd7e5123040e2ad5),
    ("Instruments/Drums/Snare/Neon.json", 0x8fe6c562b7b2c545),
    ("Instruments/Keys/Chapel.json", 0xc5105cbc972c5508),
    ("Instruments/Keys/Lumen.json", 0xf8cac064900de75b),
    ("Instruments/Keys/Organ.json", 0xe147116440eb010e),
    ("Instruments/Leads/Banshee.json", 0x38ddea5f9bcdf462),
    ("Instruments/Leads/Relay.json", 0xe3e3cf5262a6a645),
    ("Instruments/Leads/Siren.json", 0xf17d6403f1553ff5),
    ("Instruments/Leads/Spire.json", 0x07e812c72534dd7b),
    ("Instruments/Leads/Square.json", 0x13c1071d276bf111),
    ("Instruments/Leads/Yellow.json", 0x69604d5a82855c63),
    ("Instruments/Plucks/Amber.json", 0xfa21f31b24113da3),
    ("Instruments/Plucks/Classic.json", 0xdcb3d94cf297b829),
    ("Instruments/Plucks/Skate.json", 0x8a13a88b316623f8),
    ("Instruments/Plucks/Souris.json", 0xb51d55be621cc895),
    ("Instruments/Plucks/Souris II.json", 0x2cc06399d2ba59de),
    ("Instruments/Plucks/Static.json", 0x2dbd3d562163f881),
    ("Instruments/Plucks/Umber.json", 0xa9f22dea8e658e77),
    ("Instruments/Plucks/Vista.json", 0xf63d84e6eab16f35),
    ("Instruments/Sequences/Acid Spring.json", 0x0656b04a52b47ed2),
    ("Instruments/Sequences/Aeon.json", 0x887b6b22af411197),
    ("Instruments/Sequences/Blood.json", 0x6f6019f479c1eff9),
    ("Instruments/Sequences/Crushed.json", 0xc0fd499998b928d8),
    ("Instruments/Sequences/Dance Floor.json", 0x8f327d325cefa32d),
    ("Instruments/Sequences/Folder.json", 0x0c89d64ddadf47ad),
    ("Instruments/Sequences/Glisten.json", 0x0270c16faa56010f),
    ("Instruments/Sequences/Ibiza.json", 0x3c39442ac239841d),
    ("Instruments/Sequences/Iris.json", 0x3be4ff37e16771a8),
    ("Instruments/Sequences/Locked.json", 0x31c698aba38c468e),
    ("Instruments/Sequences/Never Sleep.json", 0xa169fdd81b5e4588),
    ("Instruments/Sequences/Orbit.json", 0xac79ef4bfea815c3),
    ("Instruments/Sequences/Overcast.json", 0x61027619f36d1607),
    ("Instruments/Sequences/Radar Click.json", 0xf739ab45224142de),
    ("Instruments/Sequences/Release.json", 0xfabf8a16b69f6395),
    ("Instruments/Sequences/Servo.json", 0xf23149b68fff15b2),
    ("Instruments/Sequences/Stargazer I.json", 0x989828624a1f5dcc),
    ("Instruments/Sequences/They Know.json", 0x54766c62dc7308b7),
    ("Instruments/Sequences/Trait.json", 0xa663652db9879af7),
    ("Instruments/Sequences/Wonky Town.json", 0x1b67ca24009582ba),
    ("Instruments/Effects/Afterburner.json", 0xe96ad399e4a85079),
    ("Instruments/Effects/Approach.json", 0x9a5238ab1530ad7b),
    ("Instruments/Effects/Aurora.json", 0x61eb2af198755843),
    ("Instruments/Effects/Bellows.json", 0xa285340f834b68fd),
    ("Instruments/Effects/Escalator.json", 0xc636477c360b6944),
    ("Instruments/Effects/Gust.json", 0x30721020ee1b0b73),
    ("Instruments/Effects/Hiss.json", 0x18a939cb5cb8e310),
    ("Instruments/Effects/Landing.json", 0xce87ad4553f20ad2),
    ("Instruments/Effects/Plume.json", 0xe66a9346f363a6ce),
    ("Instruments/Effects/Rocket.json", 0xa84794e8eec717d6),
    ("Instruments/Effects/Surf.json", 0x46478e22a5ad5b0a),
    ("Instruments/Effects/Turbine.json", 0x50362766e3b5fd28),
    ("Instruments/Effects/Vortex.json", 0x1d1a2dd8ec577667),
    ("the default Plate", 0x006b45de68c47057),
    ("the default Hall", 0xbd40187b3210f010),
    ("a Plate at SHIMMER 50% and DECAY 10 s", 0xa6ba3a7f176cc201),
    ("a Plate at DECAY 60 s", 0xc371787472b2eef3),
];

type Stereo = [Vec<f32>; 2];

struct Dice(u64);

impl Dice {
    fn signed(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }
}

#[derive(Clone, Copy, Debug)]
enum Input {
    Click,
    Burst,
    Noise,
    Chord,
    Sweep,
}

fn midi_hz(key: u8) -> f64 {
    440.0 * 2f64.powf((f64::from(key) - 69.0) / 12.0)
}

fn fed(input: Input, dbfs: f32, seconds: f64) -> Stereo {
    let mut dice = Dice(SEED);
    let length = frames(seconds);
    let loud = frames(BURST_SECONDS);
    let chord: Vec<f64> = CHORD.iter().map(|key| midi_hz(*key)).collect();
    let climb = (HIGH_HZ / LOW_HZ).ln() / seconds;
    let mut phase = 0.0;
    let mut sides = [vec![0.0f32; length], vec![0.0f32; length]];
    for frame in 0..length {
        let at = frame as f64 / SAMPLE_RATE;
        let pair = match input {
            Input::Click => if frame == 0 { [1.0, 1.0] } else { [0.0, 0.0] },
            Input::Burst => if frame < loud { [dice.signed(), dice.signed()] } else { [0.0, 0.0] },
            Input::Noise => [dice.signed(), dice.signed()],
            Input::Chord => [chord.iter().map(|hz| (TAU * hz * at).sin()).sum::<f64>(); 2],
            Input::Sweep => {
                phase += LOW_HZ * (climb * at).exp() / SAMPLE_RATE;
                [(TAU * phase).sin(); 2]
            }
        };
        sides[0][frame] = pair[0] as f32;
        sides[1][frame] = pair[1] as f32;
    }
    let level = gain(dbfs) / sides.iter().flatten().fold(0.0f32, |top, x| top.max(x.abs()));
    sides.iter_mut().flatten().for_each(|x| *x *= level);
    sides
}

fn db(level: f32) -> f32 {
    20.0 * level.max(1e-12).log10()
}

fn gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

fn slot(reverb: Reverb) -> Slot {
    Slot { wet: 1.0, params: Params::Reverb(reverb), ..Slot::new(Kind::Reverb) }
}

fn shimmering(tank: Tank, shimmer: f64, decay_s: f64) -> Reverb {
    Reverb { tank, shimmer, decay_s, ..Reverb::DEFAULT }
}

fn small(tank: Tank) -> Reverb {
    Reverb { tank, size: SMALL, decay_s: LONGEST, ..Reverb::DEFAULT }
}

fn long(tank: Tank) -> Reverb {
    Reverb { tank, decay_s: LONGEST, ..Reverb::DEFAULT }
}

fn played(slot: &Slot, input: &Stereo) -> Stereo {
    let mut heard = input.clone();
    let mut effect = Effect::new(Kind::Reverb, SAMPLE_RATE, MAX_FRAMES);
    let [left, right] = &mut heard;
    let mut done = 0;
    while done < left.len() {
        let n = BLOCK.min(left.len() - done);
        let clock = Clock { sample_rate: SAMPLE_RATE, bpm: BPM, beat: Some(Beat { anchor: 0.0, since: done as i64, frames_per_beat: SAMPLE_RATE * 60.0 / BPM }) };
        effect.process(&mut left[done..done + n], &mut right[done..done + n], slot, &clock);
        done += n;
    }
    heard
}

fn loudest(heard: &Stereo) -> f32 {
    peak_of(&heard[0]).max(peak_of(&heard[1]))
}

fn loudest_last_second(heard: &Stereo) -> f32 {
    let from = heard[0].len() - frames(LAST_SECOND);
    peak_of(&heard[0][from..]).max(peak_of(&heard[1][from..]))
}

fn side_by_side<T: Sync, R: Send>(jobs: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let workers = thread::available_parallelism().map_or(1, NonZeroUsize::get).min(jobs.len());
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

fn named(reverb: &Reverb) -> String {
    format!("{} at SHIMMER {:.0}%, DECAY {} s, SIZE {}", reverb.tank.name(), reverb.shimmer * 100.0, reverb.decay_s, reverb.size)
}

#[test]
fn one_click_into_a_full_shimmer_hall_at_decay_60_rings_on_near_plus_7_dbfs_where_it_grew_past_plus_24() {
    let reverb = shimmering(Tank::Hall, FULL_SHIMMER, LONGEST);
    let heard = played(&slot(reverb), &fed(Input::Click, 0.0, RUN_SECONDS));
    let peak = loudest(&heard);
    assert!(peak <= gain(RINGS_AT_MOST_DBFS), "wanted the {} to hold one full-scale click under {RINGS_AT_MOST_DBFS:+.0} dBFS over {RUN_SECONDS} s, got {:+.1} dBFS", named(&reverb), db(peak));
    let held = loudest_last_second(&heard);
    assert!(held >= gain(RINGS_AT_LEAST_DBFS), "wanted that shimmer to keep ringing near its cap rather than be cut off, got {:+.1} dBFS in its last second", db(held));
}

#[test]
fn a_noise_burst_into_a_long_shimmer_rises_no_more_than_19_db_and_settles_near_plus_7_dbfs() {
    let rows = [shimmering(Tank::Hall, FULL_SHIMMER, LONGEST), shimmering(Tank::Hall, SOME_SHIMMER, LONGEST), shimmering(Tank::Hall, FULL_SHIMMER, SHORTER), shimmering(Tank::Plate, FULL_SHIMMER, LONGEST)];
    let loud: Vec<String> = side_by_side(&rows, |reverb| {
        let heard = played(&slot(*reverb), &fed(Input::Burst, 0.0, RUN_SECONDS));
        let (peak, held) = (loudest(&heard), loudest_last_second(&heard));
        (peak > gain(OVER_THE_INPUT_DB) || held > gain(RINGS_AT_MOST_DBFS)).then(|| format!("{}: {:+.1} dBFS at its loudest, {:+.1} dBFS in its last second", named(reverb), db(peak), db(held)))
    })
    .into_iter()
    .flatten()
    .collect();
    assert!(loud.is_empty(), "wanted a full-scale noise burst into a self-sustaining shimmer to rise no more than {OVER_THE_INPUT_DB:.0} dB over it and ring on under {RINGS_AT_MOST_DBFS:+.0} dBFS once it has gone, where they rang on at +9 to +30 dBFS, got {loud:#?}");
}

#[test]
fn a_held_input_into_a_building_tank_rises_no_more_than_19_db_over_it() {
    let building = [small(Tank::Hall), small(Tank::Plate), long(Tank::Hall), shimmering(Tank::Hall, HALF_SHIMMER, SHORTER_STILL)];
    let cases: Vec<(Reverb, Input, f32)> = building.into_iter().flat_map(|reverb| [(Input::Sweep, 0.0), (Input::Noise, 0.0), (Input::Chord, 0.0), (Input::Noise, QUIET_DBFS)].map(|(input, dbfs)| (reverb, input, dbfs))).collect();
    let loud: Vec<String> = side_by_side(&cases, |(reverb, input, dbfs)| {
        let peak = loudest(&played(&slot(*reverb), &fed(*input, *dbfs, HELD_SECONDS)));
        let most = (dbfs + OVER_THE_INPUT_DB).max(FLOOR_DBFS);
        (db(peak) > most).then(|| format!("{} on {input:?} at {dbfs:+.0} dBFS: {:+.1} dBFS, over {most:+.1}", named(reverb), db(peak)))
    })
    .into_iter()
    .flatten()
    .collect();
    assert!(loud.is_empty(), "wanted a held sweep, noise or chord into a small tank at DECAY 60 s, a Hall at DECAY 60 s or one at SHIMMER 50% and DECAY 10 s to build no more than {OVER_THE_INPUT_DB:.0} dB over the input, or past {FLOOR_DBFS:+.0} dBFS from a quiet one, where a full-scale sweep into the small tanks reached +36 dBFS, got {loud:#?}");
}

#[test]
fn input_gain_at_plus_24_db_cannot_lift_the_tank_past_19_db_over_the_input() {
    let reverb = Reverb { gain_db: Reverb::MAX_GAIN_DB, ..Reverb::DEFAULT };
    for tank in [Tank::Plate, Tank::Hall] {
        for input in [Input::Sweep, Input::Noise] {
            let peak = loudest(&played(&slot(Reverb { tank, ..reverb }), &fed(input, 0.0, RENDER_SECONDS)));
            assert!(db(peak) <= OVER_THE_INPUT_DB, "wanted the {} at INPUT GAIN +24 dB to hold a full-scale {input:?} under {OVER_THE_INPUT_DB:+.0} dBFS, where it reached +35 dBFS, got {:+.1} dBFS", tank.name(), db(peak));
        }
    }
}

#[test]
fn a_tank_fed_hot_keeps_its_own_headroom() {
    let reverb = shimmering(Tank::Hall, FULL_SHIMMER, LONGEST);
    let heard = played(&slot(reverb), &fed(Input::Burst, HOT_DBFS, RUN_SECONDS));
    let peak = db(loudest(&heard));
    assert!(peak <= HOT_DBFS + OVER_THE_INPUT_DB, "wanted the {} fed a burst at {HOT_DBFS:+.0} dBFS to stay within {OVER_THE_INPUT_DB:.0} dB of it, got {peak:+.1} dBFS", named(&reverb));
    assert!(peak >= HOT_DBFS + HOT_HEADROOM_DB, "wanted that tank's cap to follow its hot input rather than full scale, got {peak:+.1} dBFS at its loudest");
}

fn fingerprint(heard: &Stereo, hash: u64) -> u64 {
    heard[0].iter().chain(&heard[1]).flat_map(|sample| sample.to_bits().to_le_bytes()).fold(hash, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME))
}

fn reverbs_in(json: &Json, found: &mut Vec<Slot>) {
    match json {
        Json::Object(entries) => {
            if json.get("kind").and_then(Json::as_str) == Some(Kind::Reverb.name()) {
                found.extend(Slot::from_json(json));
            }
            entries.iter().for_each(|(_, value)| reverbs_in(value, found));
        }
        Json::Array(items) => items.iter().for_each(|item| reverbs_in(item, found)),
        _ => {}
    }
}

fn under_the_bound() -> Vec<(String, Vec<Reverb>)> {
    let factory = PRESETS.iter().filter_map(|(name, text)| {
        let mut found = Vec::new();
        reverbs_in(&json::parse(text).unwrap_or_else(|| panic!("wanted {name} to parse")), &mut found);
        let rows: Vec<Reverb> = found
            .into_iter()
            .map(|slot| match slot.params {
                Params::Reverb(reverb) => reverb,
                _ => panic!("wanted {name}'s reverb rows to read as Reverb rows"),
            })
            .collect();
        (!rows.is_empty()).then(|| (String::from(*name), rows))
    });
    let plain = [
        (String::from("the default Plate"), vec![Reverb::DEFAULT]),
        (String::from("the default Hall"), vec![Reverb { tank: Tank::Hall, ..Reverb::DEFAULT }]),
        (String::from("a Plate at SHIMMER 50% and DECAY 10 s"), vec![shimmering(Tank::Plate, HALF_SHIMMER, SHORTER_STILL)]),
        (String::from("a Plate at DECAY 60 s"), vec![long(Tank::Plate)]),
    ];
    factory.chain(plain).collect()
}

fn rendered(rows: &[Reverb], inputs: &[Stereo]) -> u64 {
    rows.iter().flat_map(|reverb| inputs.iter().map(|input| played(&slot(*reverb), input))).fold(FNV_OFFSET, |hash, heard| fingerprint(&heard, hash))
}

#[test]
fn every_factory_reverb_and_plain_tanks_render_as_they_did_before_the_bound() {
    let cases = under_the_bound();
    let inputs = [(Input::Click, 0.0), (Input::Burst, 0.0), (Input::Chord, 0.0), (Input::Burst, HOT_DBFS)].map(|(input, dbfs)| fed(input, dbfs, RENDER_SECONDS));
    let hashes = side_by_side(&cases, |(_, rows)| rendered(rows, &inputs));
    let changed: Vec<String> = cases
        .iter()
        .zip(hashes)
        .filter(|((label, _), got)| RENDERED_BEFORE_THE_BOUND.iter().find(|(listed, _)| listed == label).is_none_or(|(_, wanted)| wanted != got))
        .map(|((label, _), got)| format!("    (\"{label}\", {got:#018x}),"))
        .collect();
    assert!(changed.is_empty(), "wanted every Reverb row in the factory bank, at full wet on a full-scale click, noise burst and held chord and a burst at {HOT_DBFS:+.0} dBFS, the default Plate and Hall, and a Plate at DECAY 60 s or at SHIMMER 50% and DECAY 10 s, to render bit for bit as before the bound, got these, as fixture lines:\n{}", changed.join("\n"));
}
