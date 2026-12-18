use bp::app::App;
use bp::draw::Rect;
use bp::face::{Face, Faced, H, View, W};
use bp::fx::params::Freak;
use bp::fx::{Kind, Params, Slot};
use bp::json::{self, Json};
use bp::mcp::Reply;
use bp::project::{DEFAULT_BPM, Project, Track};
use support::{SAMPLE_RATE, call, effect, fixed_ids};

const OVERSAMPLE: (&str, &str) = ("MASTER", "OVERSAMPLE");
const KEY: &str = "oversample";
const CELLS: usize = 512;
const PAGES: usize = 16;
const ROW: usize = 1;
const SAMPLES_A_PASS: usize = 2;
const DROPPED: &str = "dropped, oversample takes no lane";
const NAMES_NOTHING: &str = "its param, row or send names nothing here to move";

fn cells_of(slot: &Slot, (band, name): (&str, &str)) -> Vec<usize> {
    let cells: Vec<usize> = (0..CELLS).filter(|&cell| slot.setting_of(cell).is_some_and(|(b, n, _)| (b, n) == (band, name))).collect();
    assert!(!cells.is_empty(), "wanted a {band} {name} cell on {}'s face", slot.kind().label());
    cells
}

fn shown(slot: &Slot, cell: usize) -> (View, Rect) {
    (0..PAGES)
        .find_map(|page| {
            let view = View { page, tray: None };
            let points: Vec<(i32, i32)> = (0..H).flat_map(|y| (0..W).map(move |x| (x, y))).filter(|&(x, y)| slot.index_at(x, y, view) == Some(cell)).collect();
            let (left, right) = (points.iter().map(|p| p.0).min()?, points.iter().map(|p| p.0).max()?);
            let (top, bottom) = (points.iter().map(|p| p.1).min()?, points.iter().map(|p| p.1).max()?);
            Some((view, Rect::new(left, top, right - left + 1, bottom - top + 1)))
        })
        .unwrap_or_else(|| panic!("wanted cell {cell} shown on some page of the face"))
}

fn freak(slot: &Slot) -> Freak {
    match slot.params {
        Params::Freak(freak) => freak,
        _ => panic!("wanted Freak's params"),
    }
}

fn opened() -> App {
    let mut project = Project::new();
    project.tracks = vec![Track { name: String::from("one"), rack: vec![effect(Kind::Utility), effect(Kind::Freak)], ..Track::audio() }];
    let text = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false}}", fixed_ids(project).to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
    app.take_requests();
    app
}

fn write(app: &mut App, path: &str, value: &str) -> Reply {
    call(app, "write", &format!(r#"{{"path":"{path}","value":{value}}}"#))
}

fn track(app: &mut App) -> Json {
    let reply = call(app, "read", r#"{"path":"tracks/0"}"#);
    assert!(!reply.failed, "wanted the track read, got {}", reply.text);
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted the track read as JSON, got {}", reply.text))
}

fn lanes(track: &Json, list: &str) -> usize {
    track.get(list).and_then(Json::as_array).map_or(0, <[Json]>::len)
}

fn laned_knob() -> String {
    Kind::Freak.knobs().first().map(|knob| knob.path.clone()).expect("wanted Freak to have a knob that takes a lane")
}

#[test]
fn oversample_is_no_knob_a_lane_can_take_and_its_cell_arms_nothing() {
    assert!(Kind::Freak.knobs().iter().all(|knob| (knob.band, knob.name) != OVERSAMPLE), "wanted OVERSAMPLE among none of Freak's lane knobs");
    assert!(!Params::Freak(Freak::DEFAULT).automatable(OVERSAMPLE.0, OVERSAMPLE.1), "wanted OVERSAMPLE out of Freak's automatable params");
    let slot = Slot::new(Kind::Freak);
    for cell in cells_of(&slot, OVERSAMPLE) {
        assert_eq!(slot.armable(cell), None, "wanted the OVERSAMPLE cell {cell} never armed for a lane");
        let (view, area) = shown(&slot, cell);
        let armed: Vec<(i32, i32)> = (area.y..area.y + area.h).flat_map(|y| (area.x..area.x + area.w).map(move |x| (x, y))).filter(|&(x, y)| slot.armable_at(x, y, view).is_some_and(|named| named == OVERSAMPLE)).collect();
        assert!(armed.is_empty(), "wanted no point of the OVERSAMPLE cell {cell} on page {} to arm it, armed at {} points", view.page, armed.len());
    }
}

#[test]
fn a_press_still_switches_oversample_and_with_it_two_samples_a_pass_of_latency() {
    let mut slot = Slot::new(Kind::Freak);
    let was = freak(&slot);
    let (view, area) = shown(&slot, cells_of(&slot, OVERSAMPLE)[0]);
    let (x, y) = (area.x + area.w / 2, area.y + area.h / 2);
    let mut face = Face::new();
    face.turn(view.page);
    let before = slot;
    slot.down(&mut face, x, y, DEFAULT_BPM, &before);
    slot.up(&mut face, x, y);
    let now = freak(&slot);
    assert_ne!(now.oversample, was.oversample, "wanted a press on OVERSAMPLE to switch it by hand");
    let latency = |freak: Freak| Slot { params: Params::Freak(freak), ..Slot::new(Kind::Freak) }.latency(SAMPLE_RATE);
    let on = Freak { oversample: true, ..was };
    let off = Freak { oversample: false, ..was };
    assert_eq!(latency(on) - latency(off), SAMPLES_A_PASS * on.most_times(), "wanted OVERSAMPLE on to add two samples of latency for each pass of the band with the most times");
}

#[test]
fn an_mcp_curve_or_lfo_on_oversample_is_dropped_as_taking_no_lane() {
    let mut app = opened();
    let curve = write(&mut app, "tracks/0/curves/end", &format!(r#"{{"row":{ROW},"param":"{KEY}","nodes":[{{"beat":0,"value":0}},{{"beat":4,"value":1}}]}}"#));
    assert!(!curve.failed && curve.text.contains(DROPPED), "wanted a curve on oversample dropped with {DROPPED:?}, got {}", curve.text);
    let lfo = write(&mut app, "tracks/0/lfos/end", &format!(r#"{{"row":{ROW},"param":"{KEY}","amount":1}}"#));
    assert!(!lfo.failed && lfo.text.contains(DROPPED), "wanted an LFO on oversample dropped with {DROPPED:?}, got {}", lfo.text);
    let held = track(&mut app);
    assert_eq!((lanes(&held, "curves"), lanes(&held, "lfos")), (0, 0), "wanted no lane kept on oversample, got {}", held.write());
    let nothing = write(&mut app, "tracks/0/curves/end", &format!(r#"{{"row":{ROW},"param":"oversampled","nodes":[{{"beat":0,"value":1}}]}}"#));
    assert!(nothing.text.contains(NAMES_NOTHING) && !nothing.text.contains("takes no lane"), "wanted a curve on a key Freak lacks told apart as naming nothing, got {}", nothing.text);
    let knob = laned_knob();
    let kept = write(&mut app, "tracks/0/curves/end", &format!(r#"{{"row":{ROW},"param":"{knob}","nodes":[{{"beat":0,"value":0.5}}]}}"#));
    assert!(!kept.failed && !kept.text.contains("dropped"), "wanted a curve on Freak's {knob} kept, got {}", kept.text);
    assert_eq!(lanes(&track(&mut app), "curves"), 1, "wanted the curve on {knob} kept beside none on oversample");
}

#[test]
fn a_song_holding_a_lane_on_oversample_loads_without_it() {
    let mut project = Project::new();
    project.tracks = vec![Track { name: String::from("one"), rack: vec![effect(Kind::Utility), effect(Kind::Freak)], ..Track::audio() }];
    let mut song = fixed_ids(project).to_json();
    let knob = laned_knob();
    let lanes = format!(r#"{{"curves":[{{"row":{ROW},"param":"{KEY}","nodes":[{{"beat":0,"value":1}}]}},{{"row":{ROW},"param":"{knob}","nodes":[{{"beat":0,"value":0.5}}]}}],"lfos":[{{"row":{ROW},"param":"{KEY}","amount":1}}]}}"#);
    let Some(Json::Object(added)) = json::parse(&lanes) else { panic!("wanted the lanes to parse") };
    let Some(Json::Array(tracks)) = (match &mut song {
        Json::Object(fields) => fields.iter_mut().find(|(key, _)| key == "tracks").map(|(_, value)| value),
        _ => None,
    }) else {
        panic!("wanted the song to hold its tracks");
    };
    let Some(Json::Object(fields)) = tracks.first_mut() else { panic!("wanted the song's first track") };
    fields.retain(|(key, _)| key != "curves" && key != "lfos");
    fields.extend(added);
    let loaded = Project::from_json(&song).expect("wanted the song holding a lane on oversample to load");
    let automation = &loaded.tracks[0].automation;
    assert_eq!((automation.curves.len(), automation.lfos.len()), (1, 0), "wanted the song to load without its curve and LFO on oversample, keeping the curve on {knob}");
}
