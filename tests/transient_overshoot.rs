use bp::factory::PRESETS;
use bp::fx::params::Transient;
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};
use bp::json;
use std::f64::consts::TAU;
use std::num::NonZeroUsize;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{iter, panic, thread};

const RATES: [f64; 2] = [44_100.0, 48_000.0];
const BPM: f64 = 120.0;
const BLOCK: usize = 256;
const MAX_FRAMES: usize = 1024;
const SECONDS: f64 = 3.0;
const SHAPED_SECONDS: f64 = 1.3;
const TONE_HZ: f64 = 1000.0;
const BASS_HZ: f64 = 60.0;
const PLUCK_HZ: f64 = 440.0;
const CHORD_HZ: [f64; 4] = [65.41, 261.63, 329.63, 392.0];
const BURSTS_EVERY_SECONDS: f64 = 0.5;
const BURSTS_ON_SECONDS: f64 = 0.1;
const GATED_EVERY_SECONDS: f64 = 0.25;
const GATED_ON_SECONDS: f64 = 0.2;
const HITS_EVERY_SECONDS: f64 = 0.25;
const HIT_DECAY_SECONDS: f64 = 0.04;
const PLUCKS_EVERY_SECONDS: f64 = 0.5;
const PLUCK_DECAY_SECONDS: f64 = 0.15;
const SEED: u64 = 0x7EA5_1E47_0000_0001;
const SPEEDS: [f64; 5] = [Transient::MIN_SPEED, 0.5, 1.0, 2.0, Transient::MAX_SPEED];
const ENDS: [f64; 3] = [Transient::MIN_SPEED, 1.0, Transient::MAX_SPEED];
const HEARD: f32 = 1e-3;
const LEEWAY_DB: f32 = 0.01;
const OVER_THE_INPUT_DB: f32 = 24.0;
const ONSET_LIFT_DB: f32 = 9.5;
const LEVELS: [f32; 2] = [1.0, 0.25];
const SERVO: &str = "Instruments/Sequences/Servo.json";
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

const UNDER_THE_KNOBS_BEFORE: [(&str, u64); 156] = [
    ("Instruments/Sequences/Servo.json on Tone at +0 dBFS, 44100 Hz", 0x98bd9a087c580105),
    ("Instruments/Sequences/Servo.json on Tone at -12 dBFS, 44100 Hz", 0x906ffa5ac819b659),
    ("Instruments/Sequences/Servo.json on Tone at +0 dBFS, 48000 Hz", 0x2ff360fef4381d25),
    ("Instruments/Sequences/Servo.json on Tone at -12 dBFS, 48000 Hz", 0x32dc87acc24ccdfd),
    ("Instruments/Sequences/Servo.json on Bursts at +0 dBFS, 44100 Hz", 0xb9d74e880990cba9),
    ("Instruments/Sequences/Servo.json on Bursts at -12 dBFS, 44100 Hz", 0xfded77eddc78170d),
    ("Instruments/Sequences/Servo.json on Bursts at +0 dBFS, 48000 Hz", 0x563dcf66cc7848f5),
    ("Instruments/Sequences/Servo.json on Bursts at -12 dBFS, 48000 Hz", 0x3d3ca9dbea1b06dd),
    ("Instruments/Sequences/Servo.json on BassBursts at +0 dBFS, 44100 Hz", 0x8c9716453d0251b1),
    ("Instruments/Sequences/Servo.json on BassBursts at -12 dBFS, 44100 Hz", 0xe96d3a59807221d1),
    ("Instruments/Sequences/Servo.json on BassBursts at +0 dBFS, 48000 Hz", 0xa97541b7d9159749),
    ("Instruments/Sequences/Servo.json on BassBursts at -12 dBFS, 48000 Hz", 0xf1129f8070ed0245),
    ("Instruments/Sequences/Servo.json on Gated at +0 dBFS, 44100 Hz", 0x720b41beb8f2a35a),
    ("Instruments/Sequences/Servo.json on Gated at -12 dBFS, 44100 Hz", 0x741544a7813bb108),
    ("Instruments/Sequences/Servo.json on Gated at +0 dBFS, 48000 Hz", 0x485a4468bd045674),
    ("Instruments/Sequences/Servo.json on Gated at -12 dBFS, 48000 Hz", 0x09b779d0c14fcadb),
    ("Instruments/Sequences/Servo.json on Hits at +0 dBFS, 44100 Hz", 0xa95eb218264489d4),
    ("Instruments/Sequences/Servo.json on Hits at -12 dBFS, 44100 Hz", 0xbdfa14cbec655bb4),
    ("Instruments/Sequences/Servo.json on Hits at +0 dBFS, 48000 Hz", 0xb04872aa876bdbfd),
    ("Instruments/Sequences/Servo.json on Hits at -12 dBFS, 48000 Hz", 0x64d730ebab1a623e),
    ("Instruments/Sequences/Servo.json on Plucks at +0 dBFS, 44100 Hz", 0x1e28640e6f562a31),
    ("Instruments/Sequences/Servo.json on Plucks at -12 dBFS, 44100 Hz", 0x957c9bd7d94800c9),
    ("Instruments/Sequences/Servo.json on Plucks at +0 dBFS, 48000 Hz", 0xf1808f993519b85d),
    ("Instruments/Sequences/Servo.json on Plucks at -12 dBFS, 48000 Hz", 0x2289e6f2bdaa53a1),
    ("Instruments/Sequences/Servo.json on Chord at +0 dBFS, 44100 Hz", 0xbbfe1026bef5ab75),
    ("Instruments/Sequences/Servo.json on Chord at -12 dBFS, 44100 Hz", 0x577d1569b58dfcfd),
    ("Instruments/Sequences/Servo.json on Chord at +0 dBFS, 48000 Hz", 0x67c722c7a0408805),
    ("Instruments/Sequences/Servo.json on Chord at -12 dBFS, 48000 Hz", 0xbeaadd9a236eb861),
    ("Instruments/Sequences/Servo.json on Click at +0 dBFS, 44100 Hz", 0x62895ec1218f2ee5),
    ("Instruments/Sequences/Servo.json on Click at -12 dBFS, 44100 Hz", 0xd43d31a7af61e985),
    ("Instruments/Sequences/Servo.json on Click at +0 dBFS, 48000 Hz", 0x1e8a89724142ed21),
    ("Instruments/Sequences/Servo.json on Click at -12 dBFS, 48000 Hz", 0xd76a94431ca2dfb9),
    ("Instruments/Sequences/Servo.json on Noise at +0 dBFS, 44100 Hz", 0x45196ebc44b02530),
    ("Instruments/Sequences/Servo.json on Noise at -12 dBFS, 44100 Hz", 0x0f1f1cacb17385ea),
    ("Instruments/Sequences/Servo.json on Noise at +0 dBFS, 48000 Hz", 0x04c22cf9e67e8eb9),
    ("Instruments/Sequences/Servo.json on Noise at -12 dBFS, 48000 Hz", 0xe0e301cc6c5f2c3b),
    ("ATTACK +0 dB, SUSTAIN -12 dB, SPEED 100 % on Tone at +0 dBFS, 48000 Hz", 0x7e47ed32eccec9dd),
    ("ATTACK +0 dB, SUSTAIN -12 dB, SPEED 100 % on Tone at -12 dBFS, 48000 Hz", 0x810b65d1ad73a939),
    ("ATTACK +0 dB, SUSTAIN -12 dB, SPEED 100 % on Plucks at +0 dBFS, 48000 Hz", 0x9ccf34bc7b3c58e5),
    ("ATTACK +0 dB, SUSTAIN -12 dB, SPEED 100 % on Plucks at -12 dBFS, 48000 Hz", 0xfe45980cfde5e045),
    ("ATTACK +0 dB, SUSTAIN -12 dB, SPEED 100 % on Chord at +0 dBFS, 48000 Hz", 0x3e6ce5e4985f6f25),
    ("ATTACK +0 dB, SUSTAIN -12 dB, SPEED 100 % on Chord at -12 dBFS, 48000 Hz", 0xe0cf009e4efe0e8d),
    ("ATTACK +0 dB, SUSTAIN -12 dB, SPEED 100 % on Noise at +0 dBFS, 48000 Hz", 0x679eab7a56d22c72),
    ("ATTACK +0 dB, SUSTAIN -12 dB, SPEED 100 % on Noise at -12 dBFS, 48000 Hz", 0xde409a9c2db1c594),
    ("ATTACK +0 dB, SUSTAIN -12 dB, SPEED 100 % on Hits at +0 dBFS, 48000 Hz", 0x027f918dab844318),
    ("ATTACK +0 dB, SUSTAIN -12 dB, SPEED 100 % on Hits at -12 dBFS, 48000 Hz", 0xd2a8463e6099fd1c),
    ("ATTACK +0 dB, SUSTAIN -12 dB, SPEED 100 % on Bursts at +0 dBFS, 48000 Hz", 0x3a263828e1a2974d),
    ("ATTACK +0 dB, SUSTAIN -12 dB, SPEED 100 % on Bursts at -12 dBFS, 48000 Hz", 0xb1fcc623408a0425),
    ("ATTACK +0 dB, SUSTAIN -24 dB, SPEED 100 % on Tone at +0 dBFS, 48000 Hz", 0x485221266fec18b5),
    ("ATTACK +0 dB, SUSTAIN -24 dB, SPEED 100 % on Tone at -12 dBFS, 48000 Hz", 0x632ae1877b7c6a05),
    ("ATTACK +0 dB, SUSTAIN -24 dB, SPEED 100 % on Plucks at +0 dBFS, 48000 Hz", 0x17a47d2793a551f9),
    ("ATTACK +0 dB, SUSTAIN -24 dB, SPEED 100 % on Plucks at -12 dBFS, 48000 Hz", 0xe26c081def455849),
    ("ATTACK +0 dB, SUSTAIN -24 dB, SPEED 100 % on Chord at +0 dBFS, 48000 Hz", 0x38b2952a3b86ba61),
    ("ATTACK +0 dB, SUSTAIN -24 dB, SPEED 100 % on Chord at -12 dBFS, 48000 Hz", 0x0e56cbc757688e8d),
    ("ATTACK +0 dB, SUSTAIN -24 dB, SPEED 100 % on Noise at +0 dBFS, 48000 Hz", 0xa96fc7db49515760),
    ("ATTACK +0 dB, SUSTAIN -24 dB, SPEED 100 % on Noise at -12 dBFS, 48000 Hz", 0xb0b0111cbf01f11d),
    ("ATTACK +0 dB, SUSTAIN -24 dB, SPEED 100 % on Hits at +0 dBFS, 48000 Hz", 0x586c8d3fe1761207),
    ("ATTACK +0 dB, SUSTAIN -24 dB, SPEED 100 % on Hits at -12 dBFS, 48000 Hz", 0xf7c26b67dca80855),
    ("ATTACK +0 dB, SUSTAIN -24 dB, SPEED 100 % on Bursts at +0 dBFS, 48000 Hz", 0x8381e40e9e06e791),
    ("ATTACK +0 dB, SUSTAIN -24 dB, SPEED 100 % on Bursts at -12 dBFS, 48000 Hz", 0x6a7a26733720a315),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 100 % on Tone at +0 dBFS, 48000 Hz", 0xe9a39ceb730a1015),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 100 % on Tone at -12 dBFS, 48000 Hz", 0x8959ab35d192034d),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 100 % on Plucks at +0 dBFS, 48000 Hz", 0x57dad51c29168cf1),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 100 % on Plucks at -12 dBFS, 48000 Hz", 0xac84874b3782d42d),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 100 % on Chord at +0 dBFS, 48000 Hz", 0x66c278921ecdaa55),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 100 % on Chord at -12 dBFS, 48000 Hz", 0xd78f954e5c0d8765),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 100 % on Noise at +0 dBFS, 48000 Hz", 0x7d09bfca5e19b9e0),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 100 % on Noise at -12 dBFS, 48000 Hz", 0x3dd7225d5f7e3da6),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 100 % on Hits at +0 dBFS, 48000 Hz", 0xa80010c1e50f94a0),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 100 % on Hits at -12 dBFS, 48000 Hz", 0xe6d942560a59b593),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 100 % on Bursts at +0 dBFS, 48000 Hz", 0x9a84ac924cb3e3cd),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 100 % on Bursts at -12 dBFS, 48000 Hz", 0x6498e045a3566105),
    ("ATTACK +10 dB, SUSTAIN +0 dB, SPEED 100 % on Tone at +0 dBFS, 48000 Hz", 0xe07e55aae432df85),
    ("ATTACK +10 dB, SUSTAIN +0 dB, SPEED 100 % on Tone at -12 dBFS, 48000 Hz", 0x7333cba2715daee9),
    ("ATTACK +10 dB, SUSTAIN +0 dB, SPEED 100 % on Plucks at +0 dBFS, 48000 Hz", 0x4c7d1747bcd001e5),
    ("ATTACK +10 dB, SUSTAIN +0 dB, SPEED 100 % on Plucks at -12 dBFS, 48000 Hz", 0xe48604ea955c39fd),
    ("ATTACK +10 dB, SUSTAIN +0 dB, SPEED 100 % on Chord at +0 dBFS, 48000 Hz", 0x57fdb0f894f7f1d1),
    ("ATTACK +10 dB, SUSTAIN +0 dB, SPEED 100 % on Chord at -12 dBFS, 48000 Hz", 0xf835d3e14d1913b9),
    ("ATTACK +10 dB, SUSTAIN +0 dB, SPEED 100 % on Noise at +0 dBFS, 48000 Hz", 0xab1620c702dac079),
    ("ATTACK +10 dB, SUSTAIN +0 dB, SPEED 100 % on Noise at -12 dBFS, 48000 Hz", 0x86d6717dcb40f90a),
    ("ATTACK +10 dB, SUSTAIN +0 dB, SPEED 100 % on Hits at +0 dBFS, 48000 Hz", 0x548afa235d96708e),
    ("ATTACK +10 dB, SUSTAIN +0 dB, SPEED 100 % on Hits at -12 dBFS, 48000 Hz", 0x4c9ce98cd2b54873),
    ("ATTACK +10 dB, SUSTAIN +0 dB, SPEED 100 % on Bursts at +0 dBFS, 48000 Hz", 0xf1d97d9533183469),
    ("ATTACK +10 dB, SUSTAIN +0 dB, SPEED 100 % on Bursts at -12 dBFS, 48000 Hz", 0x9f73a164c6506eb5),
    ("ATTACK +13 dB, SUSTAIN -6 dB, SPEED 100 % on Tone at +0 dBFS, 48000 Hz", 0x47e4ab416ff5ad2d),
    ("ATTACK +13 dB, SUSTAIN -6 dB, SPEED 100 % on Tone at -12 dBFS, 48000 Hz", 0xbf8ad81f8e42459d),
    ("ATTACK +13 dB, SUSTAIN -6 dB, SPEED 100 % on Plucks at +0 dBFS, 48000 Hz", 0xe614ad8e3bbe381d),
    ("ATTACK +13 dB, SUSTAIN -6 dB, SPEED 100 % on Plucks at -12 dBFS, 48000 Hz", 0x299c5fd6ba46eff5),
    ("ATTACK +13 dB, SUSTAIN -6 dB, SPEED 100 % on Chord at +0 dBFS, 48000 Hz", 0x81b43102d23eaee5),
    ("ATTACK +13 dB, SUSTAIN -6 dB, SPEED 100 % on Chord at -12 dBFS, 48000 Hz", 0xa378c0a910506221),
    ("ATTACK +13 dB, SUSTAIN -6 dB, SPEED 100 % on Noise at +0 dBFS, 48000 Hz", 0xa099cf79265e0463),
    ("ATTACK +13 dB, SUSTAIN -6 dB, SPEED 100 % on Noise at -12 dBFS, 48000 Hz", 0x224b48aeb0d0a9a0),
    ("ATTACK +13 dB, SUSTAIN -6 dB, SPEED 100 % on Hits at +0 dBFS, 48000 Hz", 0x12f0b2ac1a8997e5),
    ("ATTACK +13 dB, SUSTAIN -6 dB, SPEED 100 % on Hits at -12 dBFS, 48000 Hz", 0x23978230f14992d2),
    ("ATTACK +13 dB, SUSTAIN -6 dB, SPEED 100 % on Bursts at +0 dBFS, 48000 Hz", 0x113ac4dcd9691895),
    ("ATTACK +13 dB, SUSTAIN -6 dB, SPEED 100 % on Bursts at -12 dBFS, 48000 Hz", 0x92cfb97f016a3709),
    ("ATTACK -15 dB, SUSTAIN -24 dB, SPEED 100 % on Tone at +0 dBFS, 48000 Hz", 0xbe48fc13398d5cd5),
    ("ATTACK -15 dB, SUSTAIN -24 dB, SPEED 100 % on Tone at -12 dBFS, 48000 Hz", 0x5343144480ea7c51),
    ("ATTACK -15 dB, SUSTAIN -24 dB, SPEED 100 % on Plucks at +0 dBFS, 48000 Hz", 0x93bb24adcc637af5),
    ("ATTACK -15 dB, SUSTAIN -24 dB, SPEED 100 % on Plucks at -12 dBFS, 48000 Hz", 0xb920791d9bdf15f9),
    ("ATTACK -15 dB, SUSTAIN -24 dB, SPEED 100 % on Chord at +0 dBFS, 48000 Hz", 0xa190485daa9ab971),
    ("ATTACK -15 dB, SUSTAIN -24 dB, SPEED 100 % on Chord at -12 dBFS, 48000 Hz", 0x4dd37bf324b2c221),
    ("ATTACK -15 dB, SUSTAIN -24 dB, SPEED 100 % on Noise at +0 dBFS, 48000 Hz", 0x1a24731f42e262df),
    ("ATTACK -15 dB, SUSTAIN -24 dB, SPEED 100 % on Noise at -12 dBFS, 48000 Hz", 0x858308805a11b1c8),
    ("ATTACK -15 dB, SUSTAIN -24 dB, SPEED 100 % on Hits at +0 dBFS, 48000 Hz", 0x801a837bfbf6f388),
    ("ATTACK -15 dB, SUSTAIN -24 dB, SPEED 100 % on Hits at -12 dBFS, 48000 Hz", 0x48000c1155f3ba83),
    ("ATTACK -15 dB, SUSTAIN -24 dB, SPEED 100 % on Bursts at +0 dBFS, 48000 Hz", 0x1eccc8d9d85e4461),
    ("ATTACK -15 dB, SUSTAIN -24 dB, SPEED 100 % on Bursts at -12 dBFS, 48000 Hz", 0x0a02c4bd296e49bd),
    ("ATTACK +4 dB, SUSTAIN -6 dB, SPEED 20 % on Tone at +0 dBFS, 48000 Hz", 0xb9674487c83451f5),
    ("ATTACK +4 dB, SUSTAIN -6 dB, SPEED 20 % on Tone at -12 dBFS, 48000 Hz", 0x6d07518646913d05),
    ("ATTACK +4 dB, SUSTAIN -6 dB, SPEED 20 % on Plucks at +0 dBFS, 48000 Hz", 0x8039cbbc391ae65d),
    ("ATTACK +4 dB, SUSTAIN -6 dB, SPEED 20 % on Plucks at -12 dBFS, 48000 Hz", 0x02693a8717de9cdd),
    ("ATTACK +4 dB, SUSTAIN -6 dB, SPEED 20 % on Chord at +0 dBFS, 48000 Hz", 0x8354ec1c9b162825),
    ("ATTACK +4 dB, SUSTAIN -6 dB, SPEED 20 % on Chord at -12 dBFS, 48000 Hz", 0xb43f9f283ff73739),
    ("ATTACK +4 dB, SUSTAIN -6 dB, SPEED 20 % on Noise at +0 dBFS, 48000 Hz", 0x66cd9291abf23b23),
    ("ATTACK +4 dB, SUSTAIN -6 dB, SPEED 20 % on Noise at -12 dBFS, 48000 Hz", 0x3fe4dbf556d17e44),
    ("ATTACK +4 dB, SUSTAIN -6 dB, SPEED 20 % on Hits at +0 dBFS, 48000 Hz", 0x9f939950627276e0),
    ("ATTACK +4 dB, SUSTAIN -6 dB, SPEED 20 % on Hits at -12 dBFS, 48000 Hz", 0x8be9756d8ee052db),
    ("ATTACK +4 dB, SUSTAIN -6 dB, SPEED 20 % on Bursts at +0 dBFS, 48000 Hz", 0xeb83e1411b22b645),
    ("ATTACK +4 dB, SUSTAIN -6 dB, SPEED 20 % on Bursts at -12 dBFS, 48000 Hz", 0x3627ec04cbded235),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 500 % on Tone at +0 dBFS, 48000 Hz", 0x2948422328a1bc71),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 500 % on Tone at -12 dBFS, 48000 Hz", 0x301fcdaf79a45d4d),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 500 % on Plucks at +0 dBFS, 48000 Hz", 0x35c2c80ece619f9d),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 500 % on Plucks at -12 dBFS, 48000 Hz", 0x9a6d5cb628d78b41),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 500 % on Chord at +0 dBFS, 48000 Hz", 0x87ae2df33891d675),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 500 % on Chord at -12 dBFS, 48000 Hz", 0xcc38d828d043807d),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 500 % on Noise at +0 dBFS, 48000 Hz", 0xe5f740af695d3a35),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 500 % on Noise at -12 dBFS, 48000 Hz", 0x5d0e2c178b74cf31),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 500 % on Hits at +0 dBFS, 48000 Hz", 0x4d461de8eff42ed1),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 500 % on Hits at -12 dBFS, 48000 Hz", 0xed40e0fbc89dcdb7),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 500 % on Bursts at +0 dBFS, 48000 Hz", 0x39abcb1f88be3659),
    ("ATTACK +10 dB, SUSTAIN -12 dB, SPEED 500 % on Bursts at -12 dBFS, 48000 Hz", 0x301ca70de3ea6cc1),
    ("ATTACK +0 dB, SUSTAIN +12 dB, SPEED 100 % on Tone at +0 dBFS, 48000 Hz", 0xf4604bb1c07b5249),
    ("ATTACK +0 dB, SUSTAIN +12 dB, SPEED 100 % on Tone at -12 dBFS, 48000 Hz", 0x85916e124f0083f1),
    ("ATTACK +0 dB, SUSTAIN +12 dB, SPEED 100 % on Plucks at +0 dBFS, 48000 Hz", 0x62afff9058d42029),
    ("ATTACK +0 dB, SUSTAIN +12 dB, SPEED 100 % on Plucks at -12 dBFS, 48000 Hz", 0x2650af2478791c2d),
    ("ATTACK +0 dB, SUSTAIN +12 dB, SPEED 100 % on Chord at +0 dBFS, 48000 Hz", 0x87248707230f1b85),
    ("ATTACK +0 dB, SUSTAIN +12 dB, SPEED 100 % on Chord at -12 dBFS, 48000 Hz", 0xeb538761a6ea2615),
    ("ATTACK +0 dB, SUSTAIN +12 dB, SPEED 100 % on Noise at +0 dBFS, 48000 Hz", 0x54bfc3dce47b051a),
    ("ATTACK +0 dB, SUSTAIN +12 dB, SPEED 100 % on Noise at -12 dBFS, 48000 Hz", 0x5e1fa97da9f391ec),
    ("ATTACK -10 dB, SUSTAIN +6 dB, SPEED 100 % on Tone at +0 dBFS, 48000 Hz", 0xd40aa6e3c6eb4be5),
    ("ATTACK -10 dB, SUSTAIN +6 dB, SPEED 100 % on Tone at -12 dBFS, 48000 Hz", 0x0fa9480c25b1cab5),
    ("ATTACK -10 dB, SUSTAIN +6 dB, SPEED 100 % on Plucks at +0 dBFS, 48000 Hz", 0x43da4342e1b0385d),
    ("ATTACK -10 dB, SUSTAIN +6 dB, SPEED 100 % on Plucks at -12 dBFS, 48000 Hz", 0x168c94ea33e5df41),
    ("ATTACK -10 dB, SUSTAIN +6 dB, SPEED 100 % on Chord at +0 dBFS, 48000 Hz", 0x01c8a04802cb4589),
    ("ATTACK -10 dB, SUSTAIN +6 dB, SPEED 100 % on Chord at -12 dBFS, 48000 Hz", 0x0dcd0d13ffeaa249),
    ("ATTACK -10 dB, SUSTAIN +6 dB, SPEED 100 % on Noise at +0 dBFS, 48000 Hz", 0xd2882d468e40256c),
    ("ATTACK -10 dB, SUSTAIN +6 dB, SPEED 100 % on Noise at -12 dBFS, 48000 Hz", 0xb5c1c5ddd03588ce),
    ("ATTACK +6 dB, SUSTAIN +6 dB, SPEED 100 % on Tone at +0 dBFS, 48000 Hz", 0x976faf767e93c8b9),
    ("ATTACK +6 dB, SUSTAIN +6 dB, SPEED 100 % on Tone at -12 dBFS, 48000 Hz", 0x9a9a6eae4d872601),
    ("ATTACK +6 dB, SUSTAIN +6 dB, SPEED 100 % on Plucks at +0 dBFS, 48000 Hz", 0x73fb021f72025725),
    ("ATTACK +6 dB, SUSTAIN +6 dB, SPEED 100 % on Plucks at -12 dBFS, 48000 Hz", 0x19350e0ccf5bb591),
    ("ATTACK +6 dB, SUSTAIN +6 dB, SPEED 100 % on Chord at +0 dBFS, 48000 Hz", 0x2f9c8bb07bc40aa5),
    ("ATTACK +6 dB, SUSTAIN +6 dB, SPEED 100 % on Chord at -12 dBFS, 48000 Hz", 0x4d9b2e41792e85e5),
    ("ATTACK +6 dB, SUSTAIN +6 dB, SPEED 100 % on Noise at +0 dBFS, 48000 Hz", 0x50320a3c71cf75c0),
    ("ATTACK +6 dB, SUSTAIN +6 dB, SPEED 100 % on Noise at -12 dBFS, 48000 Hz", 0xd2c54d8601d385a6),
];

type Stereo = [Vec<f32>; 2];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Input {
    Tone,
    Bursts,
    BassBursts,
    Gated,
    Hits,
    Plucks,
    Chord,
    Click,
    Noise,
}

const EVERY_INPUT: [Input; 9] = [Input::Tone, Input::Bursts, Input::BassBursts, Input::Gated, Input::Hits, Input::Plucks, Input::Chord, Input::Click, Input::Noise];
const AFTER_A_GAP: [Input; 4] = [Input::Bursts, Input::BassBursts, Input::Gated, Input::Hits];
const HELD: [Input; 4] = [Input::Tone, Input::Plucks, Input::Chord, Input::Noise];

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
}

fn fed(input: Input, rate: f64, level: f32, seconds: f64) -> Stereo {
    let mut dice = Dice(SEED);
    let length = (seconds * rate) as usize;
    let mut sides = [vec![0.0f32; length], vec![0.0f32; length]];
    for frame in 0..length {
        let at = frame as f64 / rate;
        let tone = || (TAU * TONE_HZ * at).sin();
        let pair = match input {
            Input::Tone => [tone(); 2],
            Input::Bursts => if at % BURSTS_EVERY_SECONDS < BURSTS_ON_SECONDS { [tone(); 2] } else { [0.0; 2] },
            Input::BassBursts => if at % BURSTS_EVERY_SECONDS < BURSTS_ON_SECONDS { [(TAU * BASS_HZ * at).sin(); 2] } else { [0.0; 2] },
            Input::Gated => if at % GATED_EVERY_SECONDS < GATED_ON_SECONDS { [dice.signed(), dice.signed()] } else { [0.0; 2] },
            Input::Hits => {
                let fall = (-(at % HITS_EVERY_SECONDS) / HIT_DECAY_SECONDS).exp();
                [fall * dice.signed(), fall * dice.signed()]
            }
            Input::Plucks => {
                let since = at % PLUCKS_EVERY_SECONDS;
                [(-since / PLUCK_DECAY_SECONDS).exp() * (TAU * PLUCK_HZ * since).sin(); 2]
            }
            Input::Chord => [CHORD_HZ.iter().map(|hz| (TAU * hz * at).sin()).sum::<f64>(); 2],
            Input::Click => if frame == 0 { [1.0; 2] } else { [0.0; 2] },
            Input::Noise => [dice.signed(), dice.signed()],
        };
        sides[0][frame] = pair[0] as f32;
        sides[1][frame] = pair[1] as f32;
    }
    let peak = sides.iter().flatten().fold(0.0f32, |top, x| top.max(x.abs()));
    sides.iter_mut().flatten().for_each(|x| *x *= level / peak);
    sides
}

fn at_full_scale(input: Input, rate_at: usize) -> &'static Stereo {
    static FED: [[OnceLock<Stereo>; RATES.len()]; EVERY_INPUT.len()] = [const { [const { OnceLock::new() }; RATES.len()] }; EVERY_INPUT.len()];
    FED[input as usize][rate_at].get_or_init(|| fed(input, RATES[rate_at], 1.0, SHAPED_SECONDS))
}

fn shaped(attack_db: f64, sustain_db: f64, speed: f64) -> Slot {
    let transient = Transient { attack_db, sustain_db, speed, ..Transient::DEFAULT };
    Slot { wet: 1.0, params: Params::Transient(transient), ..Slot::new(Kind::Transient) }
}

fn servo() -> Slot {
    let (_, text) = PRESETS.iter().find(|(listed, _)| *listed == SERVO).unwrap_or_else(|| panic!("wanted {SERVO} in the bank"));
    let json = json::parse(text).unwrap_or_else(|| panic!("wanted {SERVO} to parse"));
    let rows = json.get("rack").and_then(|rack| rack.as_array()).unwrap_or_else(|| panic!("wanted {SERVO} to carry a rack"));
    let row = rows.iter().find(|row| row.get("kind").and_then(|kind| kind.as_str()) == Some("transient")).unwrap_or_else(|| panic!("wanted a Transient row in {SERVO}"));
    let slot = Slot::from_json(row).unwrap_or_else(|| panic!("wanted {SERVO}'s Transient to read as a row"));
    Slot { wet: 1.0, ..slot }
}

fn played(slot: &Slot, input: &Stereo, rate: f64) -> Stereo {
    let mut heard = input.clone();
    let mut effect = Effect::new(Kind::Transient, rate, MAX_FRAMES);
    let [left, right] = &mut heard;
    let mut done = 0;
    while done < left.len() {
        let n = BLOCK.min(left.len() - done);
        let clock = Clock { sample_rate: rate, bpm: BPM, beat: Some(Beat { anchor: 0.0, since: done as i64, frames_per_beat: rate * 60.0 / BPM }) };
        effect.process(&mut left[done..done + n], &mut right[done..done + n], slot, &clock);
        done += n;
    }
    heard
}

fn db(level: f32) -> f32 {
    20.0 * level.max(1e-12).log10()
}

fn loudest(heard: &Stereo) -> f32 {
    heard.iter().flatten().fold(0.0f32, |top, x| top.max(x.abs()))
}

fn lift_db(input: &Stereo, heard: &Stereo) -> f32 {
    let lift = input.iter().flatten().zip(heard.iter().flatten()).filter(|(dry, _)| dry.abs() > HEARD).fold(0.0f32, |top, (dry, wet)| top.max(wet.abs() / dry.abs()));
    db(lift)
}

fn fingerprint(heard: &Stereo) -> u64 {
    let mut hash = FNV_OFFSET;
    for sample in heard[0].iter().chain(&heard[1]) {
        for byte in sample.to_bits().to_le_bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME);
        }
    }
    hash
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

struct Case {
    attack_db: f64,
    sustain_db: f64,
    speed: f64,
    input: Input,
    rate_at: usize,
}

impl Case {
    fn named(&self) -> String {
        format!("ATTACK {:+} dB, SUSTAIN {:+} dB, SPEED {:.0} % on full-scale {:?} at {} Hz", self.attack_db, self.sustain_db, self.speed * 100.0, self.input, RATES[self.rate_at])
    }

    fn heard(&self) -> (&'static Stereo, Stereo) {
        let input = at_full_scale(self.input, self.rate_at);
        (input, played(&shaped(self.attack_db, self.sustain_db, self.speed), input, RATES[self.rate_at]))
    }
}

fn cases(knobs: &[(f64, f64)], speeds: &[f64], inputs: &[Input]) -> Vec<Case> {
    let mut out = Vec::new();
    for (knob_at, &(attack_db, sustain_db)) in knobs.iter().enumerate() {
        for (speed_at, &speed) in speeds.iter().enumerate() {
            for (input_at, &input) in inputs.iter().enumerate() {
                out.push(Case { attack_db, sustain_db, speed, input, rate_at: (knob_at + speed_at + input_at) % RATES.len() });
            }
        }
    }
    out
}

fn lifted_past(cases: &[Case], top: impl Fn(&Case) -> f32 + Sync) -> Vec<String> {
    let lifts = side_by_side(cases, |case| {
        let (input, heard) = case.heard();
        lift_db(input, &heard)
    });
    cases.iter().zip(lifts).filter(|(case, lift)| *lift > top(case) + LEEWAY_DB).map(|(case, lift)| format!("{}: {lift:+.2} dB against {:+.2}", case.named(), top(case))).collect()
}

#[test]
fn sustain_lifts_no_sample_past_its_own_knob_hits_after_a_gap_included() {
    let cases = cases(&[(0.0, 6.0), (0.0, 12.0), (0.0, Transient::SUSTAIN_DB)], &SPEEDS, &AFTER_A_GAP);
    let over = lifted_past(&cases, |case| case.sustain_db as f32);
    assert!(over.is_empty(), "wanted SUSTAIN to lift no sample past its own knob, the first hit after a gap included, where SUSTAIN +24 dB lifted the first hit after a gap by up to +36.0 dB, and tone bursts at SPEED 20 % by +34.6 dB to +34.1 dBFS, got {over:#?}");
}

#[test]
fn attack_lifts_no_onset_past_its_own_knob() {
    let cases = cases(&[(14.0, 0.0), (Transient::ATTACK_DB, 0.0)], &SPEEDS, &[Input::Tone, Input::Bursts, Input::Plucks, Input::Chord, Input::Hits]);
    let over = lifted_past(&cases, |case| case.attack_db as f32);
    assert!(over.is_empty(), "wanted ATTACK to lift no onset past its own knob, where ATTACK +15 dB lifted a full-scale onset by up to +17.3 dB, got {over:#?}");
}

#[test]
fn attack_and_sustain_never_stack_past_the_louder_knob() {
    let knobs = [(Transient::ATTACK_DB, Transient::SUSTAIN_DB), (Transient::ATTACK_DB, 6.0), (10.0, 12.0), (5.0, 6.0), (4.0, 3.0)];
    let inputs = [Input::Bursts, Input::BassBursts, Input::Gated, Input::Hits, Input::Plucks];
    let cases = cases(&knobs, &SPEEDS, &inputs);
    let over = lifted_past(&cases, |case| case.attack_db.max(case.sustain_db) as f32);
    assert!(over.is_empty(), "wanted ATTACK's lift and SUSTAIN's to never stack on one hit past the louder of the two knobs, where ATTACK +15 dB with SUSTAIN +24 dB lifted gated noise by up to +52.6 dB and tone bursts at SPEED 20 % to +45.9 dBFS, got {over:#?}");
}

#[test]
fn no_shaping_lifts_a_full_scale_input_more_than_24_db_over_it() {
    let ends = [-Transient::ATTACK_DB, 0.0, Transient::ATTACK_DB];
    let knobs: Vec<(f64, f64)> = ends.into_iter().flat_map(|attack| [-Transient::SUSTAIN_DB, 0.0, Transient::SUSTAIN_DB].map(|sustain| (attack, sustain))).collect();
    let cases = cases(&knobs, &ENDS, &EVERY_INPUT);
    let peaks = side_by_side(&cases, |case| loudest(&case.heard().1));
    let over: Vec<String> = cases.iter().zip(peaks).filter(|(_, peak)| db(*peak) > OVER_THE_INPUT_DB + LEEWAY_DB).map(|(case, peak)| format!("{}: {:+.2} dBFS", case.named(), db(peak))).collect();
    assert!(over.is_empty(), "wanted no ATTACK, SUSTAIN and SPEED at their ends, LEVEL at 0 dB, to lift a full-scale input more than {OVER_THE_INPUT_DB} dB over it, where ATTACK +15 dB with SUSTAIN +24 dB reached +45.9 dBFS, got {over:#?}");
}

#[test]
fn a_sustain_cut_still_lifts_each_hit_by_its_own_onset_lift() {
    for (rate_at, rate) in RATES.into_iter().enumerate() {
        let (input, heard) = Case { attack_db: 0.0, sustain_db: -Transient::SUSTAIN_DB, speed: 1.0, input: Input::Bursts, rate_at }.heard();
        let lift = lift_db(input, &heard);
        assert!((lift - ONSET_LIFT_DB).abs() <= LEEWAY_DB, "wanted SUSTAIN -24 dB to still lift each tone burst's onset by {ONSET_LIFT_DB} dB, as it always has, at {rate} Hz, got {lift:+.2} dB");
    }
}

fn under_the_knobs() -> Vec<(String, Slot, Input, f64, f32)> {
    let ordinary = [(0.0, -12.0, 1.0), (0.0, -Transient::SUSTAIN_DB, 1.0), (10.0, -12.0, 1.0), (10.0, 0.0, 1.0), (13.0, -6.0, 1.0), (-Transient::ATTACK_DB, -Transient::SUSTAIN_DB, 1.0), (4.0, -6.0, Transient::MIN_SPEED), (10.0, -12.0, Transient::MAX_SPEED), (0.0, 12.0, 1.0), (-10.0, 6.0, 1.0), (6.0, 6.0, 1.0)];
    let mut rows = vec![(String::from(SERVO), servo(), EVERY_INPUT.to_vec(), RATES.to_vec())];
    for (attack_db, sustain_db, speed) in ordinary {
        let inputs = if sustain_db > 0.0 { HELD.to_vec() } else { HELD.into_iter().chain([Input::Hits, Input::Bursts]).collect() };
        rows.push((format!("ATTACK {attack_db:+} dB, SUSTAIN {sustain_db:+} dB, SPEED {:.0} %", speed * 100.0), shaped(attack_db, sustain_db, speed), inputs, vec![RATES[1]]));
    }
    let mut out = Vec::new();
    for (name, slot, inputs, rates) in rows {
        for input in inputs {
            for &rate in &rates {
                for level in LEVELS {
                    out.push((format!("{name} on {input:?} at {:+.0} dBFS, {rate} Hz", db(level)), slot, input, rate, level));
                }
            }
        }
    }
    out
}

#[test]
fn servo_and_every_setting_that_stays_under_its_knobs_render_as_before() {
    let cases = under_the_knobs();
    let hashes = side_by_side(&cases, |(_, slot, input, rate, level)| fingerprint(&played(slot, &fed(*input, *rate, *level, SECONDS), *rate)));
    let changed: Vec<String> = cases
        .iter()
        .zip(hashes)
        .filter(|((label, ..), got)| UNDER_THE_KNOBS_BEFORE.iter().find(|(listed, _)| listed == label).is_none_or(|(_, wanted)| wanted != got))
        .map(|((label, ..), got)| format!("    (\"{label}\", {got:#018x}),"))
        .collect();
    assert!(changed.is_empty(), "wanted Servo's Transient, a sustain cut, a punchy attack over a cut, and every setting whose lifts stay under its knobs, to render bit for bit as before, got these, as fixture lines:\n{}", changed.join("\n"));
}
