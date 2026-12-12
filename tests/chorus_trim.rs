use bp::arp::Arp;
use bp::audio::Audio;
use bp::core::Params as CoreParams;
use bp::core::params::Envelope;
use bp::fx::Slot;
use bp::fx::params::ChorusStage;
use bp::project::{Project, Row, VELOCITY};
use support::{AUDIBLE, BLOCK, SAMPLE_RATE, core_layer, midi, one_stage, peak_of, worst_delta};

const KEY: u8 = 60;
const RENDER_SECONDS: f64 = 0.25;
const WET: f64 = 0.5904;
const DOUBLE_DB: f64 = 6.020_599_913_28;
const ALIKE: f32 = 1e-4;

fn click() -> CoreParams {
    let mut patch = CoreParams::DEFAULT;
    patch.osc1.level = 0.0;
    patch.noise.on = true;
    patch.noise.level = 1.0;
    patch.amp = Envelope { attack_ms: 1.0, decay_ms: 1.0, sustain: 0.0, release_ms: 1.0, ..Envelope::DEFAULT };
    patch
}

fn chorus(wet: f64, trim_db: f64) -> Row {
    Row::Effect(Slot { wet, ..one_stage(ChorusStage { crossfade: true, trim_db, ..ChorusStage::DEFAULT }) })
}

fn rendered(rack: Vec<Row>) -> Vec<f32> {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = [midi(Arp::DEFAULT), Row::Core(core_layer(1.0, click()))].into_iter().chain(rack).collect();
    let (mut audio, mut renderer) = Audio::open(SAMPLE_RATE, BLOCK, support::inline());
    renderer.patient();
    renderer.start_workers(0, || None);
    audio.sync(&project, None, &[], &[]);
    audio.note_on(0, KEY, VELOCITY);
    let mut out = Vec::new();
    let total = (RENDER_SECONDS * SAMPLE_RATE) as usize;
    let (mut left, mut right) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    while out.len() < total {
        let n = BLOCK.min(total - out.len());
        renderer.render(&mut left[..n], &mut right[..n]);
        out.extend_from_slice(&left[..n]);
    }
    out
}

#[test]
fn the_trim_scales_the_whole_output_after_the_mix() {
    for wet in [0.0, WET] {
        let plain = rendered(vec![chorus(wet, 0.0)]);
        let doubled = rendered(vec![chorus(wet, DOUBLE_DB)]);
        assert!(peak_of(&plain) > AUDIBLE, "wanted the click heard through the chorus at wet {wet}");
        let twice: Vec<f32> = plain.iter().map(|sample| 2.0 * sample).collect();
        let delta = worst_delta(&twice, &doubled);
        assert!(delta < ALIKE, "at wet {wet} a +6 dB trim strayed {delta} from twice the untrimmed output, so the trim missed part of the mix");
    }
}
