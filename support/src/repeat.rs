use crate::{BLOCK, FRAMES_PER_BEAT, SAMPLE_RATE};
use bp::fx::params::Repeat;
use bp::fx::{Beat, Clock, Effect, Kind, Params, Slot};

pub const CROSSFADE: usize = 144;
pub const SETTLED: usize = CROSSFADE + 2;
pub const RAMP_SCALE: f32 = 2_097_152.0;
pub const A_FRAME: f64 = 1.25;

pub fn at(beat: f64) -> usize {
    (beat * FRAMES_PER_BEAT).round() as usize
}

pub fn ramp(beats: f64) -> Vec<f32> {
    let frames = at(beats);
    assert!(frames < RAMP_SCALE as usize, "wanted a ramp short enough to name every frame exactly, got {frames} frames");
    (0..frames).map(|frame| (frame + 1) as f32 / RAMP_SCALE).collect()
}

pub fn steady(beats: f64, level: f32) -> Vec<f32> {
    vec![level; at(beats)]
}

pub fn heard(sample: f32) -> f64 {
    f64::from(sample) * f64::from(RAMP_SCALE) - 1.0
}

pub fn slot(repeat: Repeat) -> Slot {
    Slot { params: Params::Repeat(repeat), ..Slot::new(Kind::Repeat) }
}

pub struct Deck {
    pub effect: Effect,
    pub slot: Slot,
    anchor: f64,
    since: i64,
    frames_per_beat: f64,
}

impl Deck {
    pub fn new(repeat: Repeat) -> Deck {
        Deck::from(repeat, 0.0)
    }

    pub fn from(repeat: Repeat, beat: f64) -> Deck {
        Deck { effect: Effect::new(Kind::Repeat, SAMPLE_RATE, BLOCK), slot: slot(repeat), anchor: beat, since: 0, frames_per_beat: FRAMES_PER_BEAT }
    }

    pub fn at_tempo(mut self, bpm: f64) -> Deck {
        self.frames_per_beat = SAMPLE_RATE * 60.0 / bpm;
        self
    }

    pub fn seek(&mut self, beat: f64) {
        self.anchor = beat;
        self.since = 0;
    }

    pub fn restart(&mut self) {
        self.effect.restart();
    }

    pub fn play(&mut self, input: &[f32]) -> Vec<f32> {
        self.run(input, input, true).0
    }

    pub fn play_both(&mut self, left: &[f32], right: &[f32]) -> (Vec<f32>, Vec<f32>) {
        self.run(left, right, true)
    }

    pub fn stopped(&mut self, input: &[f32]) -> Vec<f32> {
        self.run(input, input, false).0
    }

    pub fn phase(&self) -> f32 {
        self.effect.signal()
    }

    pub fn through(&self) -> f32 {
        self.effect.gauge()
    }

    fn run(&mut self, left: &[f32], right: &[f32], playing: bool) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (left.to_vec(), right.to_vec());
        let mut done = 0;
        while done < l.len() {
            let n = BLOCK.min(l.len() - done);
            let beat = playing.then_some(Beat { anchor: self.anchor, since: self.since, frames_per_beat: self.frames_per_beat });
            let clock = Clock { sample_rate: SAMPLE_RATE, bpm: SAMPLE_RATE * 60.0 / self.frames_per_beat, beat };
            self.effect.process(&mut l[done..done + n], &mut r[done..done + n], &self.slot, &clock);
            if playing {
                self.since += n as i64;
            }
            done += n;
        }
        (l, r)
    }
}

pub fn dry_off(out: &[f32], input: &[f32], from: usize, until: usize) -> Option<String> {
    (from..until.min(out.len())).find(|frame| out[*frame] != input[*frame]).map(|frame| format!("frame {frame}, beat {:.4}: wanted the input untouched from frame {from} to {until}, got {:e} against {:e}", frame as f64 / FRAMES_PER_BEAT, out[frame], input[frame]))
}

pub fn pass_off(out: &[f32], from: usize, until: usize, origin: f64, step: f64) -> Option<String> {
    let wanted = |frame: usize| origin + step * (frame - from) as f64;
    (from + SETTLED..until.min(out.len())).find(|frame| (heard(out[*frame]) - wanted(*frame)).abs() > A_FRAME).map(|frame| format!("frame {frame}, beat {:.4}: wanted the pass from frame {from} to {until} to play the ramp from frame {origin:.1} at {step} a frame, so frame {:.1} here, got frame {:.1}", frame as f64 / FRAMES_PER_BEAT, wanted(frame), heard(out[frame])))
}

pub fn silent_off(out: &[f32], from: usize, until: usize) -> Option<String> {
    (from + SETTLED..until.min(out.len())).find(|frame| out[*frame] != 0.0).map(|frame| format!("frame {frame}, beat {:.4}: wanted silence from frame {from} to {until} once the crossfade is over, got {:e}", frame as f64 / FRAMES_PER_BEAT, out[frame]))
}
