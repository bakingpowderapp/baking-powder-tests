use bp::fx::{Beat, Clock, Effect, Kind, Slot};
use bp::json::{self, Json};
use bp::schema::Fields;
use std::f64::consts::TAU;
use std::num::NonZeroUsize;
use std::sync::OnceLock;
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
const PLAY_ON_SECONDS: f64 = 16.0;
const FIRST_QUARTER: usize = (SECONDS / WINDOW_SECONDS) as usize / 4;
const ROWS: usize = 64;
const ROWS_TURNED_AGAIN: usize = 18;
const INPUTS_PER_ROW: usize = 4;
const INPUTS_PER_PART: usize = 2;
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
const BAND_COUNT: &str = "bandCount";
const THAWED: [(&str, bool); 1] = [("freeze", false)];
const SOUNDING: [(&str, bool); 5] = [("freeze", false), ("on", true), ("mute", false), ("solo", false), ("play", true)];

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
const ALL_BUT_SWEEP: [Input; INPUTS.len() - 1] = [Input::Click, Input::Noise, Input::Burst, Input::Chord, Input::Tone, Input::Bursts, Input::Side];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Key {
    Starved,
    Itself,
    Noise,
    Pulses,
    Silent,
}

const KEYS: [Key; 5] = [Key::Starved, Key::Itself, Key::Noise, Key::Pulses, Key::Silent];

const LOUDEST_ROWS: [(Kind, &[(usize, Input)]); 11] = [
    (Kind::Chorus, &[(35, Input::Sweep), (41, Input::Bursts), (50, Input::Sweep), (62, Input::Sweep)]),
    (Kind::Eq, &[(20, Input::Sweep), (23, Input::Sweep), (56, Input::Sweep)]),
    (Kind::Flanger, &[(26, Input::Chord), (29, Input::Sweep), (47, Input::Chord), (53, Input::Sweep), (62, Input::Sweep)]),
    (Kind::Freak, &[(21, Input::Click), (23, Input::Sweep), (35, Input::Click), (44, Input::Tone)]),
    (Kind::Phaser, &[(26, Input::Sweep), (50, Input::Sweep), (59, Input::Side), (62, Input::Bursts)]),
    (Kind::Reverb, &[(23, Input::Tone), (35, Input::Sweep), (41, Input::Bursts), (53, Input::Noise)]),
    (Kind::Delay, &[(20, Input::Sweep), (44, Input::Tone), (53, Input::Sweep)]),
    (Kind::Compressor, &[(26, Input::Sweep), (41, Input::Bursts)]),
    (Kind::Space, &[(23, Input::Sweep), (53, Input::Sweep)]),
    (Kind::Suppressor, &[(62, Input::Bursts)]),
    (Kind::Parallel, &[(23, Input::Tone)]),
];

struct NamedRow {
    what: &'static str,
    row: &'static str,
    hz: f64,
    plays: &'static [(Input, f64)],
}

const NAMED_ROWS: [NamedRow; 7] = [
    NamedRow {
        what: "the steep low-pass at 20 kHz and Q 18 that climbed 9.4 dB",
        row: r#"{"kind":"eq","bands":[{"on":false,"shape":"low-pass","channel":"mid","frequencyHz":20,"gainDb":-18,"q":0.1,"dynamic":true,"thresholdDb":24,"ratio":1,"kneeDb":11.8414964905,"attackMs":0.181071533574,"releaseMs":912.415161943,"link":0,"balance":0.0110319446297},{"on":false,"shape":"low-pass","channel":"side","frequencyHz":20,"gainDb":-18,"q":18,"thresholdDb":24,"ratio":1,"kneeDb":4.40079529963,"attackMs":100,"releaseMs":340.036014044,"link":0,"balance":-1},{"on":false,"shape":"high-pass","channel":"mid","frequencyHz":20,"gainDb":-18,"q":0.1,"dynamic":true,"thresholdDb":0,"ratio":20,"kneeDb":24,"attackMs":46.968487778,"releaseMs":2.00351290154,"link":0,"balance":-0.273888690035},{"on":true,"shape":"low-shelf","channel":"stereo","frequencyHz":114.350301637,"gainDb":0,"q":0.1,"dynamic":true,"thresholdDb":24,"ratio":6.67689444023,"kneeDb":4.46669899335,"attackMs":100,"releaseMs":1.24344150636,"link":0,"balance":-1},{"on":true,"shape":"low-pass-steep","channel":"mid","frequencyHz":20000,"gainDb":0,"q":18,"thresholdDb":0,"ratio":20,"kneeDb":24,"attackMs":100,"releaseMs":1,"link":0.141776814577,"balance":0.336337781856},{"on":true,"shape":"high-shelf","channel":"mid","frequencyHz":20,"gainDb":-18,"q":0.206851818197,"thresholdDb":24,"ratio":3.44846459708,"kneeDb":0,"attackMs":100,"releaseMs":1,"link":0,"balance":1},{"on":true,"shape":"high-pass-steep","channel":"side","frequencyHz":20000,"gainDb":-18,"q":3.45567828009,"dynamic":true,"thresholdDb":16.388588457,"ratio":1.38808620886,"kneeDb":20.5435756246,"attackMs":0.1,"releaseMs":1,"link":0.0438733812157,"balance":0.886332595854},{"on":false,"shape":"low-shelf","channel":"side","frequencyHz":20000,"gainDb":-14.5602826431,"q":18,"thresholdDb":8.25934897035,"ratio":20,"kneeDb":0,"attackMs":1.49600363965,"releaseMs":65.2263169537,"link":0.483409819865,"balance":0.123667135969}],"gainScale":2,"trimDb":-3.97315081128,"bandPass":{"on":true,"bands":[{"frequencyHz":20,"q":50,"level":0},{"frequencyHz":534.688162065,"q":0.685929533477},{"frequencyHz":23.8361428105,"q":0.517412381981,"level":1}]}}"#,
        hz: 20.0,
        plays: &[(Input::Sweep, 48_000.0), (Input::Tone, 44_100.0), (Input::Chord, 48_000.0)],
    },
    NamedRow {
        what: "the steep high-pass at Q 5.7 that climbed 6.4 dB",
        row: r#"{"kind":"eq","bands":[{"on":true,"shape":"low-pass","channel":"side","frequencyHz":20,"gainDb":-18,"q":0.191322923825,"dynamic":true,"thresholdDb":11.6812050633,"ratio":1,"kneeDb":0,"attackMs":100,"releaseMs":1000,"link":0,"balance":0.0238516704671},{"on":true,"shape":"high-pass-steep","channel":"stereo","frequencyHz":374.536829228,"gainDb":0,"q":5.74382087108,"dynamic":true,"thresholdDb":24,"ratio":20,"kneeDb":3.33009274335,"attackMs":37.7967334218,"releaseMs":1000,"link":1,"balance":1},{"on":true,"shape":"low-pass-steep","channel":"stereo","frequencyHz":5828.53366868,"gainDb":-6.55390363298,"q":0.1,"thresholdDb":0,"ratio":20,"kneeDb":5.12214914103,"attackMs":100,"releaseMs":2.75725382339,"balance":-1},{"on":false,"shape":"high-shelf","channel":"mid","frequencyHz":20000,"gainDb":-6.32181915673,"q":0.1,"thresholdDb":0,"ratio":2.37397999134,"kneeDb":0,"attackMs":0.1,"releaseMs":1000,"balance":0.895613187139},{"on":false,"shape":"high-pass-steep","channel":"side","frequencyHz":11543.7243765,"gainDb":-0.244034429498,"q":0.1,"thresholdDb":0,"ratio":1,"kneeDb":16.204333898,"attackMs":0.1,"releaseMs":1,"link":0.784671519929,"balance":-0.385272686529},{"on":false,"shape":"high-shelf-q","channel":"mid","frequencyHz":20,"gainDb":-17.1716301698,"q":4,"thresholdDb":17.3928799245,"ratio":20,"kneeDb":16.0122816884,"attackMs":100,"releaseMs":235.944653426,"balance":1},{"on":false,"shape":"low-pass-steep","frequencyHz":20,"gainDb":-5.27238479878,"q":10.0217893728,"dynamic":true,"thresholdDb":16.0181398381,"ratio":16.3769927302,"kneeDb":0,"attackMs":100,"releaseMs":86.1690786964,"link":0.254693030839,"balance":1},{"on":true,"shape":"high-shelf","channel":"side","frequencyHz":20,"gainDb":0,"q":18,"dynamic":true,"thresholdDb":24,"ratio":1,"kneeDb":0,"attackMs":100,"releaseMs":878.526536747,"link":1,"balance":-1}],"gainScale":2,"bandPass":{"on":false,"bands":[{"frequencyHz":20,"q":4.45043948264,"level":0.759425939409},{"frequencyHz":5964.53115155,"q":0.5},{"frequencyHz":19876.292537,"q":0.5,"level":1}]}}"#,
        hz: 20.0,
        plays: &[(Input::Sweep, 44_100.0), (Input::Noise, 44_100.0)],
    },
    NamedRow {
        what: "the bands at feedback 1 that summed to +28 dBFS",
        row: r#"{"kind":"phaser","bandCount":4,"crossoversHz":[616.586564692,7402.44714587,9202.29650034],"crossoverSlope":"12","bands":[{"solo":true,"mute":true,"phaser":{"stages":4,"rateRatio":4,"stageOffset":4,"sync":true,"division":"2/3","rateHz":1.01782143225,"depthOctaves":24,"centerHz":1960.89703366,"sweepFloorHz":1.77447386625,"sweepCeilingHz":3668.21559348,"spread":1,"stageSpreadOctaves":4,"startPhase":1,"feedback":1,"feedbackLowCutHz":46.2702664301,"feedbackHighCutHz":10510.5309734,"blend":1}},{"on":false,"solo":true,"phaser":{"stages":4,"rateRatio":4,"stageOffset":4,"sync":false,"division":"16/1","rateHz":0.0416946519274,"depthOctaves":24,"centerHz":1526.08808096,"sweepFloorHz":2.02232816872,"sweepCeilingHz":2061.5477777,"spread":1,"stageSpreadOctaves":4,"startPhase":1,"feedback":1,"feedbackLowCutHz":307.964202941,"feedbackHighCutHz":1597.33770192,"blend":1}},{"on":false,"phaser":{"routing":"series","stages":4,"rateRatio":4,"stageOffset":4,"sync":true,"division":"1/16.","rateHz":0.0393030836866,"depthOctaves":24,"centerHz":253.837904766,"stageClamp":true,"sweepFloorHz":5.26487386239,"sweepCeilingHz":5779.62278035,"spread":1,"stageSpreadOctaves":4,"startPhase":1,"feedback":1,"feedbackLowCutHz":31.1622871431,"feedbackHighCutHz":1328.67027611,"blend":1}},{"phaser":{"routing":"series","stages":4,"rateRatio":4,"stageOffset":4,"sync":true,"division":"1/6","rateHz":1.87227683051,"depthOctaves":24,"centerHz":1032.54257846,"stageClamp":true,"sweepFloorHz":1.36986161864,"sweepCeilingHz":15168.7595146,"spread":1,"stageSpreadOctaves":4,"startPhase":1,"feedback":1,"feedbackLowCutHz":182.079139127,"feedbackHighCutHz":2242.20511249,"blend":1}}]}"#,
        hz: 1961.0,
        plays: &[(Input::Sweep, 44_100.0)],
    },
    NamedRow {
        what: "the Hall at SIZE 0.1 and DECAY 60 s that reached +38 dBFS",
        row: r#"{"kind":"reverb","tank":"hall","preDelayMs":0,"filter2":{"cutoffHz":10266.8721707},"inputDiffusion":0,"sizeTimes":0.1,"decayS":60,"diffusion":0.102570212144,"modDepthMs":0,"modRateHz":0.05,"dampingHz":705.469344664,"shiftSemitones":24,"shimmerLowHz":20,"shimmerHighHz":20000,"forwardLevel":0.67604175675,"reverseLevel":1,"tap1Ms":2000,"tap1Division":"1/64","tap1Side":0.00220775145954,"tap1Cross":1,"tap2Ms":1863.36308361,"tap2Division":"1/2","tap2Level":0.982296409055,"tap2Side":-1,"tap3Ms":0,"tap3Division":"3/1","tap3Level":0.585324358439,"tap3Side":-1,"tap3Cross":0.936322842332,"tap4Ms":0,"tap4Division":"1/1.","tap4Level":0.865776228874,"tap4Side":1,"tap4Cross":1,"tap5Ms":2000,"tap5Sync":true,"tap5Division":"1/12","tap5Level":0.457128293262,"tap5Side":1,"tap5Cross":1,"tapStereo":0,"tapLowCutHz":3119.58153146,"tapHighCutHz":9636.18175012,"crossMs":80}"#,
        hz: PLAIN_HZ,
        plays: &[(Input::Sweep, 48_000.0)],
    },
    NamedRow {
        what: "the four bands at feedback 1 whose swelling loop the Phaser has to rein in",
        row: r#"{"kind":"phaser","bandCount":4,"crossoversHz":[46.9945249195,74.9578466639,1488.64929928],"crossoverSlope":"30","bands":[{"mute":true,"phaser":{"routing":"series","stages":4,"rateRatio":4,"stageOffset":4,"sync":true,"division":"1/64.","rateHz":0.0999829670152,"depthOctaves":24,"centerHz":256.677410473,"sweepFloorHz":1.33090772401,"sweepCeilingHz":17690.1896108,"spread":1,"stageSpreadOctaves":4,"startPhase":1,"feedback":1,"feedbackLowCutHz":25.7510524095,"feedbackHighCutHz":12278.9863405,"blend":1}},{"phaser":{"stages":4,"rateRatio":4,"stageOffset":4,"sync":true,"division":"8/1.","rateHz":0.0119888650168,"depthOctaves":24,"centerHz":362.420520771,"sweepFloorHz":1.20230115751,"sweepCeilingHz":9171.6679904,"spread":1,"stageSpreadOctaves":4,"startPhase":1,"feedback":1,"feedbackLowCutHz":276.184537523,"feedbackHighCutHz":10413.4352103,"blend":1}},{"phaser":{"routing":"series","stages":4,"rateRatio":4,"stageOffset":4,"sync":true,"division":"8/1","rateHz":1.07206188452,"depthOctaves":24,"centerHz":677.365204019,"sweepFloorHz":1.20350888121,"sweepCeilingHz":3992.20139421,"spread":1,"stageSpreadOctaves":4,"startPhase":1,"feedback":1,"feedbackLowCutHz":916.696527309,"feedbackHighCutHz":1720.78361138,"blend":1}},{"solo":true,"phaser":{"routing":"series","stages":4,"rateRatio":4,"stageOffset":4,"sync":false,"division":"1/48","rateHz":0.0249012484849,"depthOctaves":24,"centerHz":49.0889822988,"stageClamp":true,"sweepFloorHz":17.7038458875,"sweepCeilingHz":19888.7704971,"spread":1,"stageSpreadOctaves":4,"startPhase":1,"feedback":1,"feedbackLowCutHz":532.878772441,"feedbackHighCutHz":1776.20604848,"blend":1}}]}"#,
        hz: 256.7,
        plays: &[(Input::Sweep, 48_000.0), (Input::Noise, 44_100.0)],
    },
    NamedRow {
        what: "the 400 Hz sweep whose swelling loop the Phaser has to rein in",
        row: r#"{"kind":"phaser","bandCount":4,"crossoversHz":[59.8449737229,90.0969553336,2184.78079637],"crossoverSlope":"12","bands":[{"mute":true,"phaser":{"routing":"series","stages":4,"rateRatio":2.96035206555,"stageOffset":-4,"sync":false,"division":"1/8","rateHz":400,"depthOctaves":24,"centerHz":30,"sweepFloorHz":2.29240948961,"sweepCeilingHz":20000,"spread":1,"startPhase":1,"feedback":0.969573649367,"feedbackLowCutHz":59.5660757765,"feedbackHighCutHz":20000,"blend":0.859534046617}},{"mute":true,"phaser":{"routing":"series","stages":4,"rateRatio":0.585627779818,"stageOffset":-4,"sync":false,"division":"1/2","rateHz":400,"depthOctaves":24,"centerHz":137.582500445,"sweepFloorHz":1,"sweepCeilingHz":1000,"spread":0.0535688384172,"stageSpreadOctaves":0.535208664441,"startPhase":1,"feedback":1,"feedbackLowCutHz":20,"feedbackHighCutHz":1288.98133723,"blend":1}},{"solo":true,"mute":true,"inputDb":-4.98296658796,"outputDb":-18.4382467289,"wet":0,"phaser":{"stages":4,"rateRatio":3.0667477604,"stageOffset":1,"sync":false,"division":"1/1.","rateHz":0.01,"depthOctaves":0,"centerHz":38.3460413746,"stageClamp":true,"sweepFloorHz":1.71636498454,"sweepCeilingHz":20000,"spread":1,"stageSpreadOctaves":3.38860503346,"feedback":0.19504946119,"feedbackLowCutHz":319.635003376,"feedbackHighCutHz":20000,"blend":0}},{"solo":true,"mute":true,"inputDb":-14.48656153,"outputDb":-24,"phaser":{"stages":4,"rateRatio":4,"stageOffset":-4,"sync":true,"division":"8/1","rateHz":2.24162769116,"depthOctaves":3.26775148004,"centerHz":63.2516380011,"sweepFloorHz":1,"sweepCeilingHz":16299.3986223,"spread":0,"stageSpreadOctaves":4,"startPhase":1,"feedback":-0.892848405612,"feedbackLowCutHz":20,"feedbackHighCutHz":20000,"blend":1}}]}"#,
        hz: 400.0,
        plays: &[(Input::Tone, 44_100.0)],
    },
    NamedRow {
        what: "the bands that start a full rectifier mid-signal with no oversampling",
        row: r#"{"kind":"freak","crossoversHz":[118.127622136,1894.57787101,5671.28457627],"oversample":false,"subCutHz":112.085513581,"subCutSlope":"6","driveDb":36,"punish":1,"dry":1,"dryPlain":true,"ceiling":true,"ceilingKneeDb":12,"ceilingReleaseMs":2000,"ceilingAttackMs":10,"ceilingOnMix":true,"filter1":{"type":"band-pass","slopeDb":"24","cutoffHz":277.986319864,"resonant":false,"q":10},"filter2":{"cutoffHz":122.170633095,"resonant":false,"q":10},"biasLfoRateHz":0.0809624765562,"biasLfoDepth":4,"biasLfoSpread":1,"biasLfoStartPhase":1,"bands":[{"on":false,"order":"pre","solo":true,"curve":"fold","driveDb":60,"bias":4,"dynamics":1,"thresholdDb":0,"lift":2,"sharpen":2,"rangeDb":48,"attackMs":50,"releaseMs":500,"knee":1,"decimateHz":778.091515145,"foldRipples":1,"foldRippleCount":16,"phaseToneHz":5197.30724118,"phaseNormalize":1,"phaseSpread":0.25,"squeeze":{"thresholdDb":0,"ratio":20,"attackMs":100,"releaseMs":1000,"upDepth":1,"downDepth":1,"softClip":4,"expandThresholdDb":0,"expandRatio":20,"expandKneeDb":24,"expandAttackMs":100,"expandReleaseMs":1000,"detectSlope":"12","detectMs":50,"detectMode":"peak","detectStereo":"mean","detectHoldMs":100,"detectReleaseMs":500,"gateFloorDb":-24,"liftCapDb":48}},{"on":false,"order":"post","mute":true,"curve":"diode","driveDb":60,"bias":4,"biasPre":true,"dynamics":1,"thresholdDb":0,"lift":2,"sharpen":2,"rangeDb":48,"attackMs":50,"releaseMs":500,"linked":false,"knee":1,"decimateHz":33511.206723,"foldRipples":1,"foldRippleCount":16,"phaseToneHz":49.4624750663,"phaseNormalize":1,"phaseSpread":0.25,"squeeze":{"thresholdDb":0,"ratio":20,"attackMs":100,"releaseMs":1000,"upDepth":1,"downDepth":1,"softClip":4,"expandThresholdDb":0,"expandRatio":20,"expandKneeDb":24,"expandAttackMs":100,"expandReleaseMs":1000,"detectSlope":"12","detectMs":50,"detectHoldMs":100,"detectReleaseMs":500,"gateFloorDb":-24,"liftCapDb":48}},{"order":"post","solo":true,"curve":"full-rect","driveDb":60,"bias":4,"biasPre":true,"dynamics":1,"thresholdDb":0,"lift":2,"sharpen":2,"rangeDb":48,"attackMs":50,"releaseMs":500,"invertCopy":true,"knee":1,"decimateHz":249.36966393,"foldRipples":1,"foldRippleCount":16,"foldRippleShape":"triangle","phaseToneHz":115.702499644,"phaseNormalize":1,"phaseSpread":0.25,"squeeze":{"thresholdDb":0,"ratio":20,"attackMs":100,"releaseMs":1000,"upDepth":1,"downDepth":1,"softClip":4,"expandThresholdDb":0,"expandRatio":20,"expandKneeDb":24,"expandAttackMs":100,"expandReleaseMs":1000,"detectMs":50,"detectHoldMs":100,"detectReleaseMs":500,"gateFloorDb":-24,"liftCapDb":48}},{"on":false,"order":"pre","curve":"half-rect","stereo":"mid-side","driveDb":60,"bias":4,"biasPre":true,"dynamics":1,"thresholdDb":0,"lift":2,"sharpen":2,"rangeDb":48,"attackMs":50,"releaseMs":500,"invert":true,"invertCopy":true,"knee":1,"decimateHz":113.69842814,"foldRipples":1,"foldRippleCount":16,"foldRippleShape":"triangle","phaseToneHz":492.802478172,"phaseNormalize":1,"phaseSpread":0.25,"squeeze":{"thresholdDb":0,"ratio":20,"attackMs":100,"releaseMs":1000,"upDepth":1,"downDepth":1,"softClip":4,"expandThresholdDb":0,"expandRatio":20,"expandKneeDb":24,"expandAttackMs":100,"expandReleaseMs":1000,"detectSlope":"12","detectMs":50,"detectMode":"peak","detectHoldMs":100,"detectReleaseMs":500,"gateFloorDb":-24,"liftCapDb":48}}]}"#,
        hz: 112.1,
        plays: &[(Input::Sweep, 48_000.0)],
    },
];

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

fn switched(json: Json, switches: &[(&str, bool)]) -> Json {
    match json {
        Json::Object(entries) => Json::Object(
            entries
                .into_iter()
                .map(|(key, value)| match switches.iter().find(|(name, _)| *name == key) {
                    Some((_, on)) => (key, Json::Bool(*on)),
                    None => (key, switched(value, switches)),
                })
                .collect(),
        ),
        Json::Array(items) => Json::Array(items.into_iter().map(|item| switched(item, switches)).collect()),
        other => other,
    }
}

fn sounding(json: Json, draw: Draw) -> Json {
    switched(json, if matches!(draw, Draw::High | Draw::Loud) { &SOUNDING } else { &THAWED })
}

fn slot_of(kind: Kind, body: Json) -> Slot {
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
            let every_band = schema.get(BAND_COUNT).map(|text| (String::from(BAND_COUNT), Json::Number(text.as_str().map_or(1.0, |text| numbers(text)[1]))));
            Some(Json::Object(every_band.into_iter().chain([(key.clone(), Json::Array(row))]).collect()))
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

struct Setting {
    label: String,
    slot: Slot,
    turns: usize,
    again: Vec<Input>,
}

fn rotating(at: usize) -> Input {
    if at % 2 == 0 { Input::Sweep } else { ALL_BUT_SWEEP[at / 2 % ALL_BUT_SWEEP.len()] }
}

fn settings(kind: Kind) -> Vec<Setting> {
    let mut fields = Fields::new();
    Slot::manual(kind, &mut fields);
    let schema = fields.into_json();
    let mut dice = Dice(SEED ^ (kind as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let draw_all = |draw: Draw, dice: &mut Dice| drawn(&schema, "", draw, dice).unwrap_or_else(|| panic!("wanted {} to draw", kind.name()));
    let mut out = vec![Setting { label: String::from("its defaults"), slot: Slot { wet: 1.0, ..Slot::new(kind) }, turns: INPUTS.len(), again: Vec::new() }];
    for draw in [Draw::Low, Draw::High] {
        let body = sounding(draw_all(draw, &mut dice), draw);
        out.push(Setting { label: format!("every key at its {draw:?}"), slot: Slot { wet: 1.0, ..slot_of(kind, body) }, turns: INPUTS.len(), again: Vec::new() });
    }
    let loudest = LOUDEST_ROWS.iter().find(|(named, _)| *named == kind).map_or(&[][..], |(_, rows)| *rows);
    for row in 0..ROWS {
        let draw = ROW_DRAWS[row % ROW_DRAWS.len()];
        let mut slot = slot_of(kind, sounding(draw_all(draw, &mut dice), draw));
        if dice.chance(ALWAYS_FULL_WET) {
            slot.wet = 1.0;
        }
        let turned_again = (row < ROWS_TURNED_AGAIN).then(|| rotating(row));
        let again = turned_again.into_iter().chain(loudest.iter().filter(|(named, _)| *named == row).map(|(_, input)| *input)).collect();
        out.push(Setting { label: format!("random row {row}, drawn {draw:?}"), slot, turns: INPUTS_PER_ROW, again });
    }
    for part in parts(&schema) {
        for draw in PART_DRAWS {
            let body = drawn_part(&schema, &part, draw, &mut dice).unwrap_or_else(|| panic!("wanted {} to draw {}", kind.name(), named(&part)));
            out.push(Setting { label: format!("only {} drawn {draw:?}", named(&part)), slot: slot_of(kind, switched(body, &SOUNDING)), turns: INPUTS_PER_PART, again: Vec::new() });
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
        let tone = || (TAU * hz * at).sin();
        let pair = match input {
            Input::Click => if frame == 0 { [1.0, 1.0] } else { [0.0, 0.0] },
            Input::Noise => [dice.gauss(), dice.gauss()],
            Input::Burst => if at < BURST_SECONDS { [dice.gauss(), dice.gauss()] } else { [0.0, 0.0] },
            Input::Chord => [chord.iter().map(|f| (TAU * f * at).sin()).sum::<f64>(); 2],
            Input::Tone => [tone(); 2],
            Input::Bursts => if at % BURSTS_EVERY_SECONDS < BURSTS_ON_SECONDS { [tone(); 2] } else { [0.0, 0.0] },
            Input::Sweep => {
                phase += SWEEP_LOW_HZ * (climb * at).exp() / rate;
                [(TAU * phase).sin(); 2]
            }
            Input::Side => [tone(), -tone()],
        };
        sides[0][frame] = pair[0] as f32;
        sides[1][frame] = pair[1] as f32;
    }
    let peak = sides.iter().flatten().fold(0.0f32, |top, x| top.max(x.abs()));
    sides.iter_mut().flatten().for_each(|x| *x /= peak);
    sides
}

fn heard_by(case: &Case, seconds: f64) -> Stereo {
    static FED: [[OnceLock<Stereo>; RATES.len()]; INPUTS.len()] = [const { [const { OnceLock::new() }; RATES.len()] }; INPUTS.len()];
    let shared = RATES.iter().position(|rate| *rate == case.rate).filter(|_| seconds == SECONDS && !matches!(case.input, Input::Tone | Input::Bursts | Input::Side));
    match shared {
        Some(rate) => FED[case.input as usize][rate].get_or_init(|| fed(case.input, case.hz, case.rate, seconds)).clone(),
        None => fed(case.input, case.hz, case.rate, seconds),
    }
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

fn played(case: &Case, settle: usize, seconds: f64) -> Heard {
    let input = heard_by(case, seconds + settle as f64 * WINDOW_SECONDS);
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
    measured(&heard, case.rate, settle, seconds, effect.farthest())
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
        format!("a peak of {:+.1} dBFS, {:+.1} dB of growth to the end of the {} s after the {:.2} s its kind can reach from their loudest quarter before the middle, the first {WINDOW_SECONDS} s aside, and {:+.1} dB of climb there from the louder of that first {WINDOW_SECONDS} s and their loudest quarter of the first {SECONDS} s, at {:+.1} dBFS", db(heard.peak), growth(&heard), heard.seconds, heard.reach, climb(&heard), db(heard.late_peak))
    } else {
        return None;
    };
    let settings = case.slot.to_json().write().split_whitespace().collect::<Vec<_>>().join(" ");
    Some(format!("{why} | {} at {}, on {:?} at {} Hz{}, keyed by {:?} | {settings}", case.slot.kind().label(), case.label, case.input, case.rate, if matches!(case.input, Input::Tone | Input::Bursts | Input::Side) { format!(" ({:.0} Hz)", case.hz) } else { String::new() }, case.key))
}

fn named_rows() -> impl Iterator<Item = Case> {
    NAMED_ROWS.iter().flat_map(|NamedRow { what, row, hz, plays }| {
        let slot = json::parse(row).as_ref().and_then(Slot::from_json).unwrap_or_else(|| panic!("wanted {what} to read as a row"));
        plays.iter().map(move |&(input, rate)| Case { label: String::from(*what), slot, input, key: Key::Starved, rate, hz: *hz })
    })
}

fn plays(at: usize, turns: usize, keys: &[Key]) -> Vec<(Input, f64, Key)> {
    let inputs: Vec<Input> = if turns == INPUTS.len() { INPUTS.to_vec() } else { iter::once(Input::Sweep).chain((1..turns).map(|step| ALL_BUT_SWEEP[(at * turns + step) % ALL_BUT_SWEEP.len()])).collect() };
    inputs.into_iter().enumerate().map(|(step, input)| (input, RATES[(at + step) % RATES.len()], keys[(at + step) % keys.len()])).collect()
}

fn cases() -> Vec<Case> {
    let mut out: Vec<Case> = named_rows().collect();
    for kind in Kind::ALL.into_iter().filter(|kind| std::env::var("RUNAWAY_KINDS").map_or(true, |names| names.split(',').any(|name| name == kind.name()))) {
        let keys: &[Key] = if kind.takes_signal() { &KEYS } else { &[Key::Starved] };
        for (at, Setting { label, slot, turns, again }) in settings(kind).into_iter().enumerate() {
            let mut found = Vec::new();
            frequencies(&slot.to_json(), &mut found);
            let mut dice = Dice(SEED ^ ((at as u64 + 1) << 8) ^ kind as u64);
            let hz = if found.is_empty() { PLAIN_HZ } else { found[dice.below(found.len())] };
            let turned = plays(at, turns, keys);
            let again = again.into_iter().map(|input| (input, RATES[at / 2 % RATES.len()], keys[at % keys.len()])).filter(|play| !turned.contains(play));
            out.extend(turned.iter().copied().chain(again).map(|(input, rate, key)| Case { label: label.clone(), slot, input, key, rate, hz }));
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
fn no_effect_runs_away_at_any_setting_from_an_input_at_full_scale() {
    let cases = cases();
    let runaways: Vec<String> = side_by_side(&cases, verdict).into_iter().flatten().collect();
    assert!(
        runaways.is_empty(),
        "wanted no effect, at its defaults, every key at its low or high end, {ROWS} seeded random rows, each part of it drawn alone, or a row named for running away once or for reaching what holds it back, to run past {RUNAWAY_DBFS:+.0} dBFS, grow more than {GROWTH_DB} dB past {GROWTH_FLOOR_DBFS:+.0} dBFS over {SECONDS} s and still over the {PLAY_ON_SECONDS} s after the farthest its kind can reach, end those {PLAY_ON_SECONDS} s more than {CLIMB_DB} dB over the louder of their first {WINDOW_SECONDS} s and their loudest early quarter, or play NaN from a click, noise, a chord, a tone, tone bursts, a sweep or a side tone at full scale at {RATES:?} Hz, with every gain, trim and width held at unity or below, got {} of {} cases:\n{}",
        runaways.len(),
        cases.len(),
        runaways.join("\n")
    );
}

