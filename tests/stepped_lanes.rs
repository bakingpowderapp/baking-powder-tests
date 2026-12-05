use bp::app::{App, Event};
use bp::arp::Arp;
use bp::draw::{Fill, Tone};
use bp::face::Faced;
use bp::fx::{self, Kind, Slot};
use bp::grid::{BAR_W, BEAT_W};
use bp::json::{self, Json};
use bp::param::{step_at, step_travel};
use bp::project::{Aim, Clip, Curve, Node, Project, Row, TICKS_PER_BEAT, stepped};
use support::{CHORD, CORE_ROW, FRAMES_PER_BEAT, LEVEL, call, core, effect, midi, painted, peak_of, remembered, song_render, worst_delta};

const GLIDE: (&str, &str) = ("MONO", "GLIDE CURVE");
const SYNC: (&str, &str) = ("OSC 1", "HARD SYNC");
const OSC_LEVEL: (&str, &str) = ("OSC 1", "LEVEL");
const SWAP: (&str, &str) = ("STRIP", "SWAP L/R");
const PANNED_ROW: usize = CORE_ROW + 1;
const SWAP_ROW: usize = CORE_ROW + 2;
const FLIP_BEAT: i32 = 2;
const CELLS: usize = 1024;
const NODE_BEAT: i32 = 2;
const EXACT: f32 = 1e-6;
const SETTLED: f32 = 1e-4;
const APART: f32 = 0.01;
const NUDGE: f64 = 1e-9;

fn song(rack: Vec<Row>) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = rack;
    project.tracks[0].clips.push(Clip::chord(0, String::new(), &CHORD));
    project
}

fn plain() -> Project {
    song(vec![midi(Arp::DEFAULT), core(LEVEL)])
}

fn devices() -> Vec<(Row, Vec<Row>, usize, String)> {
    let effects = Kind::ALL.into_iter().map(|kind| (effect(kind), vec![midi(Arp::DEFAULT), core(LEVEL), effect(kind)], CORE_ROW + 1, format!(r#"{{"kind":"midi"}},{{"kind":"core"}},{{"kind":"{}"}}"#, kind.name())));
    let own = String::from(r#"{"kind":"midi"},{"kind":"core"}"#);
    [(midi(Arp::DEFAULT), plain().tracks[0].rack.clone(), 0, own.clone()), (core(LEVEL), plain().tracks[0].rack.clone(), CORE_ROW, own)].into_iter().chain(effects).collect()
}

fn faced(row: &Row) -> &dyn Faced {
    match row {
        Row::Midi(midi) => midi,
        Row::Core(layer) => &layer.patch,
        Row::Effect(slot) => slot,
        Row::Bus(bus) => &bus.face,
    }
}

fn node(beat: i32, travel: f32, bend: f32) -> Node {
    Node { tick: beat * TICKS_PER_BEAT, travel, bend }
}

fn laid(project: &mut Project, row: usize, (band, name): (&str, &str), nodes: &[Node]) -> Curve {
    let aim = Aim::knob(row, band, name);
    let steps = project.tracks[0].rack[row].steps(band, name).len();
    for node in nodes {
        project.tracks[0].automation.set_node(&aim, None, steps, *node);
    }
    project.tracks[0].automation.curve(&aim).cloned().unwrap_or_else(|| panic!("wanted a lane laid on {band} {name}"))
}

fn centres(steps: usize, at: &[usize]) -> Vec<f32> {
    at.iter().map(|&step| step_travel(steps, step) as f32).collect()
}

fn travels(curve: &Curve) -> Vec<f32> {
    curve.nodes.iter().map(|node| node.travel).collect()
}

fn path(row: &Row, (band, name): (&str, &str)) -> String {
    row.knobs().iter().find(|knob| (knob.band, knob.name) == (band, name)).map(|knob| knob.path.clone()).unwrap_or_else(|| panic!("wanted a key for {band} {name}"))
}

fn written(rack: &str, row: usize, key: &str, nodes: &str) -> Project {
    let text = format!(r#"{{"kind":"project","tracks":[{{"kind":"midi","rack":[{rack}],"curves":[{{"row":{row},"param":"{key}","nodes":[{nodes}]}}]}}]}}"#);
    Project::from_json(&json::parse(&text).unwrap_or_else(|| panic!("wanted valid JSON, got {text}"))).unwrap_or_else(|| panic!("wanted a project to open from {text}"))
}

fn written_on_core(control: (&str, &str), nodes: &str) -> Curve {
    let project = written(r#"{"kind":"midi"},{"kind":"core"}"#, CORE_ROW, &path(&core(LEVEL), control), nodes);
    project.tracks[0].automation.curve(&Aim::knob(CORE_ROW, control.0, control.1)).cloned().unwrap_or_else(|| panic!("wanted the written lane to land on the Core's {} {}", control.0, control.1))
}

fn saved_nodes(project: &Project) -> Vec<Json> {
    let json = project.to_json();
    let curves = json.get("tracks").and_then(Json::as_array).and_then(|tracks| tracks[0].get("curves")).and_then(Json::as_array).map(<[Json]>::to_vec).unwrap_or_default();
    curves.first().and_then(|curve| curve.get("nodes")).and_then(Json::as_array).map(<[Json]>::to_vec).unwrap_or_default()
}

fn utility(set: impl Fn(&mut fx::params::Utility)) -> Row {
    let mut slot = Slot::new(Kind::Utility);
    if let fx::Params::Utility(utility) = &mut slot.params {
        set(utility);
    }
    Row::Effect(slot)
}

fn panned(swap: bool) -> Project {
    song(vec![midi(Arp::DEFAULT), core(LEVEL), utility(|strip| strip.balance = -1.0), utility(|strip| strip.swap = swap)])
}

fn beats(count: f64) -> usize {
    (count * FRAMES_PER_BEAT) as usize
}

fn band_lines(fills: &[Fill]) -> (i32, Vec<i32>) {
    let lines: Vec<&Fill> = fills.iter().filter(|fill| fill.tone == Tone::Ink50 && fill.rect.h == 1 && fill.rect.w >= 4 * BAR_W).collect();
    let left = lines.iter().map(|line| line.rect.x).min().expect("wanted the lane's bands ruled across it");
    let mut heights: Vec<i32> = lines.iter().map(|line| line.rect.y).collect();
    heights.sort_unstable_by(|a, b| b.cmp(a));
    heights.dedup();
    (left, heights)
}

#[test]
fn a_point_on_a_stepped_lane_snaps_to_its_band_and_holds_until_the_next() {
    let mut project = plain();
    let glide = laid(&mut project, CORE_ROW, GLIDE, &[node(2, 0.1, 0.5), node(4, 0.5, 0.5), node(8, 0.99, 0.5)]);
    let [low, middle, high] = [0, 1, 2].map(|step| step_travel(3, step));
    assert_eq!(glide.steps, 3, "wanted a three-way switch to give its lane three bands");
    assert_eq!(travels(&glide), centres(3, &[0, 1, 2]), "wanted each point at the middle of the band it was laid in, the first step at the bottom");
    assert!(glide.nodes.iter().all(|node| node.bend == 0.0), "wanted no bend kept on a stepped lane, got {:?}", glide.nodes);
    let heard: Vec<f64> = [0.0, 2.0, 3.999, 4.0, 7.999, 8.0, 100.0].into_iter().map(|beat| glide.at(beat)).collect();
    let wanted: Vec<f64> = [low, low, low, middle, middle, high, high].into_iter().map(|travel| f64::from(travel as f32)).collect();
    assert_eq!(heard, wanted, "wanted each step held right up to the next point, then the jump, with no ramp between");
    let sync = laid(&mut project, CORE_ROW, SYNC, &[node(0, 0.0, 0.0), node(4, 1.0, 0.0), node(8, 0.49, 0.0), node(12, 0.51, 0.0)]);
    assert_eq!(sync.steps, 2, "wanted an on/off to give its lane two bands");
    assert_eq!(travels(&sync), centres(2, &[0, 1, 0, 1]), "wanted an on/off lane's points in the off band below and the on band above");
    let level = laid(&mut project, CORE_ROW, OSC_LEVEL, &[node(0, 0.2, 0.0), node(4, 0.8, 0.0), node(8, 0.3, 0.5)]);
    assert_eq!((level.steps, travels(&level)), (0, vec![0.2, 0.8, 0.3]), "wanted a continuous lane's points left where they were laid");
    assert_eq!(level.nodes[2].bend, 0.5, "wanted a continuous lane to keep its bend");
    assert!((level.at(2.0) - 0.5).abs() < 1e-6, "wanted a continuous lane still ramping between its points, got {} halfway from 0.2 to 0.8", level.at(2.0));
}

#[test]
fn a_lane_written_in_the_project_json_lands_on_steps_as_a_drawn_one_does() {
    let mut drawn = plain();
    let glide = written_on_core(GLIDE, r#"{"beat":0,"value":2},{"beat":4,"value":1},{"beat":8,"value":0},{"beat":12,"value":7}"#);
    assert_eq!(glide, laid(&mut drawn, CORE_ROW, GLIDE, &[node(0, 0.9, 0.0), node(4, 0.5, 0.0), node(8, 0.1, 0.0), node(12, 1.0, 0.0)]), "wanted a written switch lane to be the lane drawn through the same bands, a value past the last step landing on the last");
    let old = written_on_core(SYNC, r#"{"beat":0,"value":1,"bend":0},{"beat":4,"value":0,"bend":0.5}"#);
    assert_eq!((old.steps, travels(&old)), (2, centres(2, &[1, 0])), "wanted an on/off lane saved as 1 then 0 to open as on then off");
    assert_eq!((old.at(3.999), old.at(4.0)), (step_travel(2, 1), step_travel(2, 0)), "wanted the old lane on until its second point, then off, where it used to ramp between");
    assert!(old.nodes.iter().all(|node| node.bend == 0.0), "wanted the old lane's bends dropped, got {:?}", old.nodes);
    let between = written_on_core(SYNC, r#"{"beat":0,"value":0.7},{"beat":4,"value":0.3},{"beat":8,"value":0.5}"#);
    assert_eq!(travels(&between), centres(2, &[1, 0, 1]), "wanted an old point drawn between off and on to land on the nearer, halfway being on");
    let mut app = App::new();
    app.resume(&format!("{{\"project\":{},\"keyboard\":false,\"palette\":false}}", plain().to_json().write()));
    app.take_requests();
    let reply = call(&mut app, "write", &format!(r#"{{"path":"tracks/0/curves","value":[{{"row":{CORE_ROW},"param":"{}","nodes":[{{"beat":0,"value":2}},{{"beat":4,"value":0}}]}}]}}"#, path(&core(LEVEL), GLIDE)));
    assert!(!reply.failed, "wanted an agent's lane written into the open song, got {}", reply.text);
    let mut saved = plain();
    let high_then_low = laid(&mut saved, CORE_ROW, GLIDE, &[node(0, 0.9, 0.0), node(4, 0.1, 0.0)]);
    assert_eq!(remembered(&mut app).tracks[0].automation.curve(&Aim::knob(CORE_ROW, GLIDE.0, GLIDE.1)), Some(&high_then_low), "wanted a lane an agent writes into the open song to be the lane drawn through the same bands");
    let nodes = saved_nodes(&saved);
    let said: Vec<(Option<f64>, Option<f64>)> = nodes.iter().map(|node| (node.get("beat").and_then(Json::as_f64), node.get("value").and_then(Json::as_f64))).collect();
    assert_eq!(said, vec![(Some(0.0), Some(2.0)), (Some(4.0), Some(0.0))], "wanted a stepped lane saved as each point's beat and the number of its step");
    assert!(nodes.iter().all(|node| node.get("bend").is_none() && node.get("travel").is_none()), "wanted no bend or travel saved beside a step, got {:?}", nodes.iter().map(Json::write).collect::<Vec<_>>());
}

#[test]
fn a_lane_on_an_on_off_is_heard_off_until_its_point_then_on_as_the_cell_itself_is() {
    let frames = beats(4.0);
    let (off, on) = (song_render(&panned(false), frames), song_render(&panned(true), frames));
    assert!(peak_of(&off[0]) > APART && worst_delta(&off[0], &off[1]) > APART, "wanted the chord panned to one side, so a swap is heard");
    let mut project = panned(false);
    laid(&mut project, SWAP_ROW, SWAP, &[node(0, 0.0, 0.0), node(FLIP_BEAT, 1.0, 0.0)]);
    assert!(project.tracks[0].rack[PANNED_ROW].is_effect(), "wanted the panning strip above the swapped one");
    let lane = song_render(&project, frames);
    let (before, after) = (0..beats(f64::from(FLIP_BEAT) - 0.1), beats(f64::from(FLIP_BEAT) + 0.25)..frames);
    for side in [0, 1] {
        let early = worst_delta(&lane[side][before.clone()], &off[side][before.clone()]);
        assert!(early < EXACT, "wanted the swap left off right up to its point, with no ramp flipping it on the way, got channel {side} {early} from the unswapped song before beat {FLIP_BEAT}");
        let late = worst_delta(&lane[side][after.clone()], &on[side][after.clone()]);
        assert!(late < SETTLED, "wanted the lane's on band heard as the cell switched on is, got channel {side} {late} from the swapped song after beat {FLIP_BEAT}");
    }
    assert!(worst_delta(&lane[0][after.clone()], &off[0][after]) > APART, "wanted the swap heard once its point is passed");
}

#[test]
fn a_stepped_lane_is_ruled_into_one_band_a_step_and_a_dragged_point_lands_in_the_band_under_the_pointer() {
    let mut project = plain();
    let aim = Aim::knob(CORE_ROW, GLIDE.0, GLIDE.1);
    laid(&mut project, CORE_ROW, GLIDE, &[node(NODE_BEAT, 0.1, 0.0)]);
    let session = format!("{{\"project\":{},\"auto\":\"track\",\"keyboard\":false,\"palette\":false}}", project.to_json().write());
    let mut app = App::new();
    app.resume(&session);
    let (left, lines) = band_lines(&painted(&mut app));
    app.take_requests();
    assert_eq!(lines.len(), 4, "wanted a three-step lane ruled by four lines into three bands, got lines at {lines:?}");
    let x = left + (f64::from(NODE_BEAT) * BEAT_W) as i32;
    let middle_of = |band: usize| (lines[band] + lines[band + 1]) / 2;
    let mut from = 0;
    for to in [2, 1, 0] {
        app.event(Event::Down { x, y: middle_of(from), clicks: 1 });
        app.event(Event::Move { x, y: middle_of(to) });
        app.event(Event::Up { x, y: middle_of(to) });
        let curve = remembered(&mut app).tracks[0].automation.curve(&aim).cloned().expect("wanted the lane kept through the drag");
        assert_eq!(travels(&curve), centres(3, &[to]), "wanted the point dragged into band {to} of three, counted from the bottom, to land on step {to}");
        from = to;
    }
}

#[test]
fn a_stepped_cell_is_the_same_cell_wherever_in_its_steps_band_a_lane_puts_it() {
    let mut failures = Vec::new();
    let mut cells = 0;
    for (row, ..) in devices() {
        for cell in 0..CELLS {
            let Some((band, name)) = faced(&row).armable(cell) else {
                continue;
            };
            let words = row.steps(band, name);
            cells += usize::from(!words.is_empty());
            for (step, word) in words.iter().enumerate() {
                let (low, high) = (step as f64 / words.len() as f64, (step + 1) as f64 / words.len() as f64);
                let mut centred = row;
                centred.set_travel(band, name, step_travel(words.len(), step));
                let read = faced(&centred).setting_of(cell).map(|(_, _, value)| value);
                if read != Some(step as f64) {
                    failures.push(format!("{} {band} {name}: wanted the cell to read {step} on step {step}, {word}, got {read:?}", row.label()));
                }
                for travel in [low + NUDGE, high - NUDGE] {
                    let mut turned = row;
                    turned.set_travel(band, name, travel);
                    let spelled = faced(&turned).spelling(band, name, travel).map(|(spelled, _)| spelled);
                    if turned != centred || spelled.as_deref() != Some(*word) {
                        failures.push(format!("{} {band} {name} at travel {travel}: wanted the row left exactly as step {step}, {word}, leaves it, and that word said, got {spelled:?}", row.label()));
                    }
                }
            }
        }
    }
    assert!(cells > 50, "wanted every device's stepped cells tried, got {cells}");
    assert!(failures.is_empty(), "wanted every on/off, switch and menu to hold a whole step, read and heard the same anywhere in the step's band: {failures:#?}");
}

#[test]
fn a_point_laid_on_the_line_between_two_bands_is_on_one_step_for_the_lane_the_engine_and_the_save() {
    let mut failures = Vec::new();
    let mut edges = 0;
    for (row, rack, at, written_rack) in devices() {
        for knob in row.knobs().iter().filter(|knob| knob.scale.steps() > 1) {
            let steps = knob.scale.steps();
            for edge in 1..steps {
                edges += 1;
                let line = edge as f64 / steps as f64;
                let raw = Node { tick: 0, travel: line as f32, bend: 0.0 };
                let snapped = step_at(steps, f64::from(stepped(steps, raw).travel));
                let mut project = song(rack.clone());
                let curve = laid(&mut project, at, (knob.band, knob.name), &[raw]);
                let (lane, heard) = (step_at(steps, f64::from(curve.nodes[0].travel)), step_at(steps, curve.at(0.0)));
                let saved = saved_nodes(&project).first().and_then(|node| node.get("value")).and_then(Json::as_f64);
                let reopened = Project::from_json(&project.to_json()).and_then(|project| project.tracks[0].automation.curves.first().map(|curve| step_at(steps, f64::from(curve.nodes[0].travel))));
                if [lane, heard] != [snapped; 2] || saved != Some(snapped as f64) || reopened != Some(snapped) {
                    failures.push(format!("{} {} {} laid on the line under step {edge} of {steps}: the snap picks step {snapped}, the lane holds {lane}, the engine hears {heard}, the save says {saved:?} and it reopens on {reopened:?}", row.label(), knob.band, knob.name));
                }
                let nodes = format!(r#"{{"beat":0,"value":{edge},"travel":{line}}}"#);
                let read = written(&written_rack, at, &knob.path, &nodes).tracks[0].automation.curves.first().map(|curve| step_at(steps, f64::from(curve.nodes[0].travel)));
                if read != Some(edge) {
                    failures.push(format!("{} {} {} written as step {edge} of {steps} with travel {line} beside it: wanted step {edge}, got {read:?}", row.label(), knob.band, knob.name));
                }
            }
        }
    }
    assert!(edges > 500, "wanted every stepped knob's band lines tried, got {edges}");
    assert!(failures.is_empty(), "wanted a point on a band's edge on one step however it is read, and a written step kept whatever travel is written beside it: {failures:#?}");
}
