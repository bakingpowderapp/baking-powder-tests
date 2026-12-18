use bp::app::{App, Event, Opened, Request};
use bp::arp::Arp;
use bp::draw::Rect;
use bp::face::{CELL, H, PITCH, READOUT_ROWS};
use bp::factory::PRESETS;
use bp::fx::{Kind, Slot};
use bp::json::{self, Json};
use bp::keyboard::Key;
use bp::project::{CHAINS, Clip, Layer, Project, Row, Track, is_track_id};
use support::{CHORD, CORE_ROW, HEIGHT, WIDTH, call, core, face_rect, list_left, midi, painted};

const RAIL: i32 = 45;
const TILE: i32 = 120;
const BORDER: i32 = 8;
const RACK_X: i32 = 6;
const RACK_SHORT_OF_FACE: i32 = 10;
const MIDI_SLOT: i32 = 1;
const HEAD: i32 = 2;
const SEND_A_FROM_RIGHT: i32 = 130;
const SEND_A_ABOVE_FACE_BOTTOM: i32 = 52;
const FLAT_BUTTON: (i32, i32) = (12, 5);
const PATH: &str = "/tmp/row-ids-kept-under-test.json";
const FILE_CELL_CENTRE: (i32, i32) = (60, 26);
const SETTINGS_ITEM_CENTRE: (i32, i32) = (60, 389);
const SAVES_ROWS_TOP: i32 = 90;
const ROW_PITCH: i32 = 33;
const ROW_MIDDLE: i32 = 14;
const INSIDE_ROW: i32 = 20;
const GAS: &str = "Instruments/Basses/Gas.json";
const ALCOVE: &str = "Effects/Reverb/Alcove.json";
const POLISH: &str = "Effects/Racks/Polish.json";
const FACET: &str = "Effects/Delay/Facet.json";
const REVERB: usize = 2;
const DELAY: usize = 3;
const FIRST_TWIN: usize = 2;
const SECOND_TWIN: usize = 3;
const SECOND_MIDI: usize = 1;
const EQ: usize = 4;
const WRITTEN_ID: &str = "zzzz";

#[derive(Clone)]
struct Seen {
    host: String,
    at: usize,
    id: String,
    row: Row,
}

fn wet(kind: Kind, wet: f64) -> Row {
    Row::Effect(Slot { wet, ..Slot::new(kind) })
}

fn seeded(level: f64) -> Row {
    match core(level) {
        Row::Core(layer) => Row::Core(Layer { seed: (level * 1000.0) as u64, ..layer }),
        other => other,
    }
}

fn parallel() -> Row {
    let mut row = Row::from_json(&json::parse(r#"{"kind":"parallel","bandCount":2,"wet":0.41}"#).expect("wanted the parallel row's JSON")).expect("wanted the parallel row");
    let mut chains = [0; CHAINS];
    chains[..2].fill(1);
    row.set_chains(chains);
    row
}

fn song() -> Project {
    let mut project = Project::new();
    project.tracks.clear();
    let a = vec![midi(Arp::DEFAULT), seeded(0.21), wet(Kind::Reverb, 0.31), wet(Kind::Delay, 0.32), wet(Kind::Compressor, 0.35), parallel(), wet(Kind::Chorus, 0.33), wet(Kind::Eq, 0.34)];
    let b = vec![midi(Arp::DEFAULT), seeded(0.22), wet(Kind::Phaser, 0.36)];
    let c = vec![midi(Arp { on: true, ..Arp::DEFAULT }), seeded(0.23), wet(Kind::Utility, 0.37)];
    for (name, rack) in [("A", a), ("B", b), ("C", c)] {
        project.tracks.push(Track { name: String::from(name), rack, clips: vec![Clip::chord(0, String::new(), &CHORD)], ..Track::blank() });
    }
    project.sends[0].rack = vec![wet(Kind::Reverb, 0.38)];
    project.master.rack = vec![wet(Kind::Compressor, 0.39)];
    project.identify();
    project
}

fn one_track(rack: Vec<Row>) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = rack;
    project.identify();
    project
}

fn resumed(project: &Project, selected: Option<usize>, open: usize) -> (App, Rect) {
    let selected = selected.map_or(String::new(), |track| format!(",\"selected\":{track}"));
    let session = format!("{{\"project\":{},\"palette\":false,\"keyboard\":false{selected},\"open\":{open}}}", project.to_json().write());
    let mut app = App::new();
    assert!(app.resume(&session), "wanted the session to resume");
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    let face = face_rect(&painted(&mut app));
    (app, Rect::new(RACK_X, face.y, face.x - RACK_SHORT_OF_FACE, H))
}

fn with_factory(app: &mut App, name: &str) {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name).join("Factory");
    let _ = std::fs::remove_dir_all(&root);
    for (path, text) in PRESETS.into_iter().filter(|(path, _)| [GAS, ALCOVE, POLISH, FACET].contains(path)) {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().expect("wanted a preset's folder")).unwrap_or_else(|error| panic!("wanted {}: {error}", file.display()));
        std::fs::write(&file, text).unwrap_or_else(|error| panic!("wanted {} written: {error}", file.display()));
    }
    app.factory(root.to_str().map(String::from).expect("wanted the factory's path as text"));
    app.take_requests();
}

fn factory_text(path: &str) -> &'static str {
    PRESETS.iter().find(|(known, _)| *known == path).map(|(_, text)| *text).unwrap_or_else(|| panic!("wanted {path} in the factory"))
}

fn slot_y(rack: Rect, row: usize) -> i32 {
    let slot = if row == 0 { MIDI_SLOT } else { HEAD + row as i32 - 1 };
    rack.y + slot * PITCH + CELL / 2
}

fn name_of(rack: Rect, row: usize) -> (i32, i32) {
    (rack.x + rack.w / 2, slot_y(rack, row))
}

fn handle(rack: Rect, row: usize) -> (i32, i32) {
    (rack.x + CELL / 2, slot_y(rack, row))
}

fn drag(app: &mut App, (x, y): (i32, i32), (to_x, to_y): (i32, i32)) {
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Move { x, y: (y + to_y) / 2 });
    app.event(Event::Move { x: to_x, y: to_y });
    app.event(Event::Up { x: to_x, y: to_y });
    app.event(Event::Leave);
    painted(app);
}

fn press(app: &mut App, at: (i32, i32)) {
    drag(app, at, at);
}

fn select_track(app: &mut App, index: usize) {
    press(app, (TILE / 2, RAIL + index as i32 * (TILE - BORDER) + 2 * BORDER));
}

fn key(app: &mut App, key: Key, command: bool) {
    app.event(Event::Key { key, shift: false, command, repeat: false });
    painted(app);
}

fn step(app: &mut App, redo: bool) {
    app.event(Event::Key { key: Key::Char('z'), shift: redo, command: true, repeat: false });
    painted(app);
}

fn unpick(app: &mut App) {
    for _ in 0..4 {
        key(app, Key::Escape, false);
    }
}

fn opened(app: &mut App, name: &str, text: &str) {
    assert_eq!(app.opened(String::from(name), Some(text), None), Opened::Preset, "wanted {name} taken as a preset");
    painted(app);
}

fn read(app: &mut App, args: &str) -> Json {
    let reply = call(app, "read", args);
    assert!(!reply.failed, "wanted read {args} answered, got {}", reply.text);
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted read {args} to answer JSON, got {}", reply.text))
}

fn written(app: &mut App, args: &str) -> String {
    let reply = call(app, "write", args);
    assert!(!reply.failed, "wanted the write taken: {args}, got {}", reply.text);
    reply.text
}

fn revision(reply: &str) -> u64 {
    reply.split("revision ").nth(1).and_then(|rest| rest.split(|sign: char| !sign.is_ascii_digit()).next()).and_then(|digits| digits.parse().ok()).unwrap_or_else(|| panic!("wanted a revision in {reply}"))
}

fn row_id(app: &mut App, row: usize) -> String {
    read(app, &format!(r#"{{"path":"tracks/0/rack/{row}/id"}}"#)).as_str().map(String::from).unwrap_or_default()
}

fn wet_at(app: &mut App, row: usize) -> f64 {
    read(app, &format!(r#"{{"path":"tracks/0/rack/{row}/wet"}}"#)).as_f64().unwrap_or(f64::NAN)
}

fn open_row(app: &mut App) -> Option<String> {
    read(app, "{}").get("openRow").and_then(Json::as_str).map(String::from)
}

fn remembered_session(app: &mut App) -> Option<String> {
    app.take_requests().into_iter().rev().find_map(|request| if let Request::Remember { json } = request { Some(json) } else { None })
}

fn save(app: &mut App) {
    app.event(Event::Key { key: Key::Char('s'), shift: false, command: true, repeat: false });
    let save = app.take_requests().into_iter().find_map(|request| match request {
        Request::Write { save, .. } | Request::SaveAs { save, .. } => Some(save),
        _ => None,
    }).expect("wanted cmd-S to ask for a save");
    app.saved(String::from(PATH), save);
}

fn click(app: &mut App, (x, y): (i32, i32)) {
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    painted(app);
}

fn seen_of(document: &Json) -> Vec<Seen> {
    let mut seen = Vec::new();
    let mut take = |host: String, owner: &Json| {
        for (at, entry) in owner.get("rack").and_then(Json::as_array).unwrap_or(&[]).iter().enumerate() {
            let id = String::from(entry.get("id").and_then(Json::as_str).unwrap_or(""));
            let row = Row::from_json(entry).unwrap_or_else(|| panic!("wanted {host} row {at} to read"));
            seen.push(Seen { host: host.clone(), at, id, row });
        }
    };
    for track in document.get("tracks").and_then(Json::as_array).unwrap_or(&[]) {
        take(format!("track {}", track.get("id").and_then(Json::as_str).unwrap_or("?")), track);
    }
    for (send, owner) in document.get("returns").and_then(Json::as_array).unwrap_or(&[]).iter().enumerate() {
        take(format!("send {send}"), owner);
    }
    if let Some(master) = document.get("master") {
        take(String::from("master"), master);
    }
    seen
}

struct Watch {
    last: Vec<Seen>,
    known: Vec<(Row, Option<String>)>,
    faults: Vec<String>,
    step: String,
}

impl Watch {
    fn new(app: &mut App) -> Watch {
        let mut watch = Watch { last: seen_of(&read(app, "{}")), known: Vec::new(), faults: Vec::new(), step: String::from("the song as opened") };
        watch.learn();
        watch.sound();
        watch
    }

    fn fault(&mut self, text: String) {
        self.faults.push(format!("{}: {text}", self.step));
    }

    fn sound(&mut self) {
        let mut faults = Vec::new();
        for (index, seen) in self.last.iter().enumerate() {
            if !is_track_id(&seen.id) {
                faults.push(format!("{} row {} holds a blank or bad id {:?}", seen.host, seen.at, seen.id));
            }
            if self.last[..index].iter().any(|earlier| earlier.id == seen.id) {
                faults.push(format!("{} row {} holds {}, which an earlier row holds", seen.host, seen.at, seen.id));
            }
        }
        faults.into_iter().for_each(|fault| self.fault(fault));
    }

    fn learn(&mut self) {
        let rows: Vec<(Row, String)> = self.last.iter().map(|seen| (seen.row, seen.id.clone())).collect();
        for (row, id) in rows {
            let copies = self.last.iter().filter(|other| other.row == row).count();
            match self.known.iter_mut().find(|(known, _)| *known == row) {
                Some((_, held)) if copies > 1 || held.as_deref() != Some(id.as_str()) => *held = None,
                Some(_) => {}
                None => self.known.push((row, (copies == 1).then_some(id))),
            }
        }
    }

    fn after(&mut self, app: &mut App, step: &str) {
        self.step = String::from(step);
        let before = std::mem::replace(&mut self.last, seen_of(&read(app, "{}")));
        self.sound();
        let mut faults = Vec::new();
        for old in &before {
            let alone = before.iter().filter(|other| other.row == old.row).count() == 1;
            let now: Vec<&Seen> = self.last.iter().filter(|other| other.row == old.row).collect();
            if alone && !now.is_empty() && !now.iter().any(|kept| kept.id == old.id) {
                faults.push(format!("{} row {}, a {} left as it was, held {} and now holds {:?}", old.host, old.at, old.row.label(), old.id, now.iter().map(|kept| format!("{} at {} row {}", kept.id, kept.host, kept.at)).collect::<Vec<String>>()));
            }
            if alone && now.iter().any(|kept| kept.host == old.host) && !now.iter().any(|kept| kept.host == old.host && kept.id == old.id) && now.iter().any(|kept| kept.id == old.id) {
                faults.push(format!("{} row {}, a {} held {}, which its copy on another host took", old.host, old.at, old.row.label(), old.id));
            }
        }
        for now in &self.last {
            if let Some(old) = before.iter().find(|old| old.id == now.id)
                && !old.row.same_kind(&now.row)
            {
                faults.push(format!("{} went from a {} to a {}", now.id, old.row.label(), now.row.label()));
            }
            if self.last.iter().filter(|other| other.row == now.row).count() == 1
                && !before.iter().any(|old| old.row == now.row)
                && let Some((_, Some(id))) = self.known.iter().find(|(known, _)| *known == now.row)
                && *id != now.id
            {
                faults.push(format!("{} row {}, a {}, came back holding {} where it held {id}", now.host, now.at, now.row.label(), now.id));
            }
        }
        faults.into_iter().for_each(|fault| self.fault(fault));
        self.learn();
    }

    fn id_at(&self, host: usize, at: usize) -> String {
        let hosts = self.hosts();
        self.last.iter().find(|seen| seen.host == hosts[host] && seen.at == at).map(|seen| seen.id.clone()).unwrap_or_default()
    }

    fn host_ids(&self, host: usize) -> Vec<String> {
        let hosts = self.hosts();
        self.last.iter().filter(|seen| seen.host == hosts[host]).map(|seen| seen.id.clone()).collect()
    }

    fn hosts(&self) -> Vec<String> {
        let mut hosts: Vec<String> = Vec::new();
        for seen in &self.last {
            if !hosts.contains(&seen.host) {
                hosts.push(seen.host.clone());
            }
        }
        hosts
    }

    fn kept(&mut self, what: &str, was: &str, now: &str) {
        if was != now {
            self.fault(format!("{what} held {was} and now holds {now}"));
        }
    }

    fn holds(&mut self, what: &str, ids: &[String]) {
        let lost: Vec<&String> = ids.iter().filter(|id| !self.last.iter().any(|seen| seen.id == **id)).collect();
        if !lost.is_empty() {
            self.fault(format!("{what} lost {lost:?}"));
        }
    }

    fn sound_after(self) {
        assert!(self.faults.is_empty(), "wanted every rack row to keep its id wherever it went, a copy or a new row to draw its own, and no id blank or held twice, got {:#?}", self.faults);
    }
}

#[test]
fn rack_rows_keep_their_ids_through_every_change() {
    let (mut app, rack) = resumed(&song(), Some(0), CORE_ROW);
    with_factory(&mut app, "row_ids_kept");
    let mut watch = Watch::new(&mut app);

    drag(&mut app, handle(rack, 2), handle(rack, 3));
    watch.after(&mut app, "row 2 dragged below row 3");
    step(&mut app, false);
    watch.after(&mut app, "the drag undone");
    step(&mut app, true);
    watch.after(&mut app, "the drag redone");

    press(&mut app, name_of(rack, 2));
    key(&mut app, Key::Char('c'), true);
    select_track(&mut app, 1);
    key(&mut app, Key::Char('v'), true);
    watch.after(&mut app, "row 2 copied and pasted on B");

    select_track(&mut app, 0);
    press(&mut app, name_of(rack, 3));
    let cut = vec![watch.id_at(0, 3)];
    key(&mut app, Key::Char('c'), true);
    key(&mut app, Key::Delete, false);
    watch.after(&mut app, "row 3 copied and deleted");
    select_track(&mut app, 2);
    key(&mut app, Key::Char('v'), true);
    watch.after(&mut app, "the deleted row pasted on C");
    watch.holds("a row cut and pasted", &cut);

    select_track(&mut app, 0);
    press(&mut app, name_of(rack, 2));
    let was = watch.id_at(0, 2);
    key(&mut app, Key::Char('b'), false);
    watch.after(&mut app, "row 2 bypassed");
    let now = watch.id_at(0, 2);
    watch.kept("the bypassed row", &was, &now);
    press(&mut app, handle(rack, 2));
    watch.after(&mut app, "row 2's times raised by its grip");
    let now = watch.id_at(0, 2);
    watch.kept("the row run twice", &was, &now);

    press(&mut app, name_of(rack, 2));
    key(&mut app, Key::Char('d'), true);
    watch.after(&mut app, "row 2 duplicated");

    unpick(&mut app);
    select_track(&mut app, 0);
    unpick(&mut app);
    key(&mut app, Key::Char('d'), true);
    watch.after(&mut app, "track A duplicated");

    select_track(&mut app, 1);
    unpick(&mut app);
    key(&mut app, Key::Char('c'), true);
    select_track(&mut app, 3);
    key(&mut app, Key::Char('v'), true);
    watch.after(&mut app, "a track copied and pasted");

    select_track(&mut app, 2);
    unpick(&mut app);
    let cut = watch.host_ids(2);
    key(&mut app, Key::Char('c'), true);
    key(&mut app, Key::Delete, false);
    watch.after(&mut app, "a track copied and deleted");
    select_track(&mut app, 0);
    key(&mut app, Key::Char('v'), true);
    watch.after(&mut app, "the deleted track pasted back");
    watch.holds("a track cut and pasted", &cut);

    select_track(&mut app, 1);
    key(&mut app, Key::Char('g'), true);
    watch.after(&mut app, "a track grouped");
    step(&mut app, false);
    watch.after(&mut app, "the group undone");

    select_track(&mut app, 0);
    let landing = vec![watch.id_at(0, 2)];
    let face = face_rect(&painted(&mut app));
    drag(&mut app, handle(rack, 2), (WIDTH - SEND_A_FROM_RIGHT, face.y + H - SEND_A_ABOVE_FACE_BOTTOM));
    watch.after(&mut app, "row 2 dragged onto send A");
    if !watch.last.iter().any(|seen| seen.host == "send 0" && seen.id == landing[0]) {
        watch.fault(format!("wanted row 2, {}, landed on send A", landing[0]));
    }
    step(&mut app, false);
    watch.after(&mut app, "the landing undone");
    step(&mut app, true);
    watch.after(&mut app, "the landing redone");
    watch.holds("a row landed on a send", &landing);

    let was = watch.id_at(0, 2);
    written(&mut app, r#"{"path":"tracks/0/rack/2/wet","value":0.55}"#);
    watch.after(&mut app, "an agent's wet on row 2");
    let now = watch.id_at(0, 2);
    watch.kept("the row an agent set", &was, &now);
    written(&mut app, r#"{"path":"tracks/0/rack/2","insert":{"kind":"flanger"}}"#);
    watch.after(&mut app, "an agent's flanger inserted");
    written(&mut app, r#"{"path":"tracks/0/rack/2","move":4}"#);
    watch.after(&mut app, "an agent's row move");
    written(&mut app, r#"{"path":"tracks/0/rack/4","value":null}"#);
    watch.after(&mut app, "an agent's row removal");
    written(&mut app, r#"{"path":"tracks/1","move":0}"#);
    watch.after(&mut app, "an agent's track move");
    written(&mut app, r#"{"path":"tracks/0","duplicate":true}"#);
    watch.after(&mut app, "an agent's track duplicate");
    written(&mut app, r#"{"path":"tracks/1","value":null}"#);
    watch.after(&mut app, "an agent's track removal");
    let whole = read(&mut app, "{}");
    written(&mut app, &format!(r#"{{"path":"","value":{}}}"#, whole.write()));
    watch.after(&mut app, "an agent writing the song back as read");
    let rack_read = whole.get("tracks").and_then(Json::as_array).and_then(|tracks| tracks.first()).and_then(|track| track.get("rack")).cloned().expect("wanted track 0's rack");
    written(&mut app, &format!(r#"{{"path":"tracks/0/rack","value":{}}}"#, rack_read.write()));
    watch.after(&mut app, "an agent writing a rack back as read");
    let mut copy = whole.get("tracks").and_then(Json::as_array).and_then(|tracks| tracks.first()).cloned().expect("wanted track 0");
    if let Json::Object(fields) = &mut copy {
        fields.retain(|(key, _)| key != "id");
    }
    written(&mut app, &format!(r#"{{"path":"tracks/0","insert":{}}}"#, copy.write()));
    watch.after(&mut app, "an agent inserting above track 0 a copy of it, its row ids and all");
    let holder = vec![watch.id_at(1, 1)];
    written(&mut app, &format!(r#"{{"path":"tracks/0/rack/2","value":{{"id":"{}","kind":"chorus","wet":0.61}}}}"#, holder[0]));
    watch.after(&mut app, "an agent writing a row with the id a later track's Core holds");
    watch.holds("the later Core", &holder);
    let holder = vec![watch.id_at(1, 1)];
    written(&mut app, &format!(r#"{{"path":"tracks/0/rack/3/id","value":"{}"}}"#, holder[0]));
    watch.after(&mut app, "an agent writing a row's id as the one a later track's Core holds");
    watch.holds("the later Core", &holder);

    let session = remembered_session(&mut app).expect("wanted the app to remember its session");
    let was = watch.last.clone();
    let mut again = App::new();
    assert!(again.resume(&session), "wanted the remembered session to resume");
    painted(&mut again);
    let mut resumed = Watch::new(&mut again);
    let moved: Vec<String> = was.iter().zip(&resumed.last).filter(|(old, new)| old.id != new.id).map(|(old, new)| format!("{} row {} from {} to {}", old.host, old.at, old.id, new.id)).collect();
    if was.len() != resumed.last.len() || !moved.is_empty() {
        watch.fault(format!("resuming changed {moved:?} of {} rows, now {}", was.len(), resumed.last.len()));
    }
    for undo in 0..30 {
        step(&mut again, false);
        resumed.after(&mut again, &format!("undo {undo} in the resumed session"));
    }
    watch.faults.append(&mut resumed.faults);
    for undo in 0..30 {
        step(&mut app, false);
        watch.after(&mut app, &format!("undo {undo}"));
    }
    for redo in 0..30 {
        step(&mut app, true);
        watch.after(&mut app, &format!("redo {redo}"));
    }

    select_track(&mut app, 0);
    let (midi_id, core_id) = (watch.id_at(0, 0), watch.id_at(0, 1));
    opened(&mut app, "Rack.json", r#"{"kind":"rack","rack":[{"kind":"core","level":0.6},{"kind":"reverb","wet":0.7},{"kind":"compressor","wet":0.8}]}"#);
    watch.after(&mut app, "a rack preset dropped on track A");
    let now = (watch.id_at(0, 0), watch.id_at(0, 1));
    watch.kept("the MIDI row under a rack preset", &midi_id, &now.0);
    watch.kept("the Core under a rack preset", &core_id, &now.1);
    opened(&mut app, "Effects.json", r#"{"kind":"rack","rack":[{"kind":"delay","wet":0.71},{"kind":"eq","wet":0.72}]}"#);
    watch.after(&mut app, "an effects rack preset joining track A");
    for (row, name, text) in [(2, "Reverb.json", r#"{"kind":"reverb","wet":0.73}"#), (1, "Core.json", r#"{"kind":"core","level":0.74}"#), (0, "Midi.json", r#"{"kind":"midi","transposeSemitones":3}"#)] {
        press(&mut app, name_of(rack, row));
        let was = watch.id_at(0, row);
        opened(&mut app, name, text);
        watch.after(&mut app, &format!("{name} dropped on the open row {row}"));
        let now = watch.id_at(0, row);
        watch.kept(&format!("row {row} under {name}"), &was, &now);
    }

    save(&mut app);
    written(&mut app, r#"{"path":"tracks/0/rack/2/wet","value":0.64}"#);
    written(&mut app, r#"{"path":"tracks/0/rack/3","insert":{"kind":"utility","wet":0.65}}"#);
    watch.after(&mut app, "two writes after a save");
    save(&mut app);
    click(&mut app, FILE_CELL_CENTRE);
    click(&mut app, SETTINGS_ITEM_CENTRE);
    let left = list_left(&painted(&mut app), SAVES_ROWS_TOP);
    click(&mut app, (left + INSIDE_ROW, SAVES_ROWS_TOP + ROW_PITCH + ROW_MIDDLE));
    watch.after(&mut app, "the older version restored");
    watch.sound_after();
}

#[test]
fn rack_rows_keep_their_ids_through_bands_presets_and_flatten() {
    let (mut app, _) = resumed(&song(), Some(0), CORE_ROW);
    let mut watch = Watch::new(&mut app);

    written(&mut app, r#"{"path":"tracks/0/rack/2","move":"tracks/0/rack/5/bands/1"}"#);
    watch.after(&mut app, "an agent moving the reverb into band 1");
    written(&mut app, r#"{"path":"tracks/0/rack/4/bands/0","value":null}"#);
    watch.after(&mut app, "an agent removing band 0");
    written(&mut app, r#"{"path":"tracks/0/rack/4/bandCount","value":3}"#);
    watch.after(&mut app, "an agent raising bandCount");
    written(&mut app, r#"{"path":"tracks/0/rack/4/bandCount","value":1}"#);
    watch.after(&mut app, "an agent lowering bandCount");
    let flattened = revision(&written(&mut app, r#"{"path":"tracks/2/rack/0","flatten":true}"#));
    watch.after(&mut app, "an agent flattening C's arp");
    written(&mut app, r#"{"path":"tracks/1/rack/2","insert":{"kind":"delay","wet":0.67}}"#);
    watch.after(&mut app, "an agent inserting a delay on B");
    let removed = revision(&written(&mut app, r#"{"path":"tracks/0/rack/2","value":null}"#));
    watch.after(&mut app, "an agent removing A's row 2");
    for (revision, what) in [(removed, "the removal"), (flattened, "the flatten")] {
        let reply = call(&mut app, "undo", &format!(r#"{{"revision":{revision}}}"#));
        assert!(!reply.failed, "wanted {what} undone by its revision, got {}", reply.text);
        watch.after(&mut app, &format!("an agent undoing {what} by its revision"));
    }
    call(&mut app, "undo", "{}");
    watch.after(&mut app, "an agent's undo");
    watch.sound_after();

    let (mut app, rack) = resumed(&song(), Some(0), CORE_ROW);
    with_factory(&mut app, "row_ids_kept_presets");
    let mut watch = Watch::new(&mut app);
    let reverb = watch.id_at(0, 2);
    written(&mut app, &format!(r#"{{"path":"tracks/0/rack/2/preset","value":"{ALCOVE}"}}"#));
    watch.after(&mut app, "an agent's reverb preset on the reverb");
    let now = watch.id_at(0, 2);
    watch.kept("the reverb under an agent's reverb preset", &reverb, &now);
    let delay = watch.id_at(0, 3);
    written(&mut app, &format!(r#"{{"path":"tracks/0/rack/3/preset","value":"{FACET}"}}"#));
    watch.after(&mut app, "an agent's delay preset on the delay");
    let now = watch.id_at(0, 3);
    watch.kept("the delay under an agent's delay preset", &delay, &now);
    written(&mut app, &format!(r#"{{"path":"tracks/0/rack/4/preset","value":"{ALCOVE}"}}"#));
    watch.after(&mut app, "an agent's reverb preset on the compressor");
    let (midi_id, core_id) = (watch.id_at(0, 0), watch.id_at(0, 1));
    written(&mut app, &format!(r#"{{"path":"tracks/0/preset","value":"{GAS}"}}"#));
    watch.after(&mut app, "an agent's two-Core instrument on A");
    let now = (watch.id_at(0, 0), watch.id_at(0, 1));
    watch.kept("A's MIDI row under an agent's instrument", &midi_id, &now.0);
    watch.kept("A's Core under an agent's instrument", &core_id, &now.1);
    let b = watch.host_ids(1);
    written(&mut app, &format!(r#"{{"path":"tracks/1/preset","value":"{POLISH}"}}"#));
    watch.after(&mut app, "an agent's effects rack on B");
    watch.holds("B under an agent's effects rack", &b);
    step(&mut app, false);
    watch.after(&mut app, "the effects rack undone");
    step(&mut app, false);
    watch.after(&mut app, "the instrument undone");
    step(&mut app, true);
    step(&mut app, true);
    watch.after(&mut app, "both redone");

    select_track(&mut app, 2);
    let c = watch.host_ids(2);
    opened(&mut app, "Gas.json", factory_text(GAS));
    watch.after(&mut app, "a two-Core instrument dropped on C");
    watch.holds("C under a two-Core instrument", &c);
    press(&mut app, name_of(rack, 2));
    opened(&mut app, "Polish.json", factory_text(POLISH));
    watch.after(&mut app, "an effects rack dropped on C with row 2 open");
    press(&mut app, name_of(rack, 2));
    opened(&mut app, "Alcove.json", factory_text(ALCOVE));
    watch.after(&mut app, "a reverb preset dropped on C with another kind open");
    watch.sound_after();

    let mut project = song();
    project.tracks.truncate(1);
    project.tracks[0].rack = vec![midi(Arp { on: true, ..Arp::DEFAULT }), midi(Arp { on: true, ..Arp::DEFAULT }), seeded(0.21), wet(Kind::Reverb, 0.31), wet(Kind::Delay, 0.32)];
    project.identify();
    let (mut app, _) = resumed(&project, None, SECOND_MIDI);
    let mut watch = Watch::new(&mut app);
    let printed = watch.host_ids(0);
    let face = face_rect(&painted(&mut app));
    let (x, y) = (face.x + FLAT_BUTTON.0 * PITCH + CELL / 2, face.y + (READOUT_ROWS + FLAT_BUTTON.1) * PITCH + CELL / 2);
    click(&mut app, (x, y));
    watch.after(&mut app, "FLATTEN on the second MIDI row");
    let arp_off = watch.last.iter().any(|seen| seen.at == SECOND_MIDI && matches!(seen.row, Row::Midi(row) if !row.arp.on));
    if watch.hosts().iter().filter(|host| host.starts_with("track")).count() != 1 || !arp_off {
        watch.fault(String::from("wanted FLATTEN to print the second MIDI row in place, its arp off, on its own track"));
    }
    let kept = watch.host_ids(0);
    watch.kept("the rack FLATTEN printed in place", &printed.join(" "), &kept.join(" "));
    step(&mut app, false);
    watch.after(&mut app, "FLATTEN undone");
    step(&mut app, true);
    watch.after(&mut app, "FLATTEN redone");
    watch.sound_after();
}

#[test]
fn a_redo_keeps_a_row_id_written_after_the_undo() {
    let project = one_track(vec![midi(Arp::DEFAULT), core(0.5), wet(Kind::Reverb, 0.3), wet(Kind::Delay, 0.3)]);
    let (mut app, rack) = resumed(&project, Some(0), REVERB);
    let first = row_id(&mut app, REVERB);
    written(&mut app, &format!(r#"{{"path":"tracks/0/rack/{DELAY}/wet","value":0.6}}"#));
    step(&mut app, false);
    written(&mut app, &format!(r#"{{"path":"tracks/0/rack/{REVERB}/id","value":"{WRITTEN_ID}"}}"#));
    let kept = row_id(&mut app, REVERB);
    assert_ne!(kept, first, "wanted the id write to give the reverb an id of its own other than {first}");
    press(&mut app, name_of(rack, REVERB));
    assert_eq!(open_row(&mut app), Some(format!("tracks/0/rack/{REVERB}")), "wanted the reverb's face open");
    step(&mut app, true);
    assert_eq!(wet_at(&mut app, DELAY), 0.6, "wanted the redo to set the delay's wet again");
    assert_eq!(row_id(&mut app, REVERB), kept, "wanted the reverb to keep {kept}, the id it took after the undo, through the redo of the delay's wet, where {first} was its id before");
    assert_eq!(open_row(&mut app), Some(format!("tracks/0/rack/{REVERB}")), "wanted the reverb's face to stay open through a redo that leaves the reverb alone");
    step(&mut app, false);
    assert_eq!(wet_at(&mut app, DELAY), 0.3, "wanted the undo to take the delay's wet back");
    assert_eq!(row_id(&mut app, REVERB), kept, "wanted the reverb to keep {kept} through the undo of the delay's wet");
}

#[test]
fn a_redo_keeps_twin_rows_where_a_drag_after_the_undo_left_them() {
    let project = one_track(vec![midi(Arp::DEFAULT), core(0.5), wet(Kind::Delay, 0.3), wet(Kind::Delay, 0.3), wet(Kind::Eq, 0.3)]);
    let (mut app, rack) = resumed(&project, Some(0), SECOND_TWIN);
    let (first, second) = (row_id(&mut app, FIRST_TWIN), row_id(&mut app, SECOND_TWIN));
    written(&mut app, &format!(r#"{{"path":"tracks/0/rack/{EQ}/wet","value":0.6}}"#));
    step(&mut app, false);
    drag(&mut app, handle(rack, SECOND_TWIN), handle(rack, FIRST_TWIN));
    assert_eq!((row_id(&mut app, FIRST_TWIN), row_id(&mut app, SECOND_TWIN)), (second.clone(), first.clone()), "wanted the drag to carry the open delay above its twin");
    assert_eq!(open_row(&mut app), Some(format!("tracks/0/rack/{FIRST_TWIN}")), "wanted the open delay's face to go with it");
    step(&mut app, true);
    assert_eq!(wet_at(&mut app, EQ), 0.6, "wanted the redo to set the EQ's wet again");
    assert_eq!((row_id(&mut app, FIRST_TWIN), row_id(&mut app, SECOND_TWIN)), (second, first), "wanted the twin delays to keep the places the drag gave them through the redo of the EQ's wet");
    assert_eq!(open_row(&mut app), Some(format!("tracks/0/rack/{FIRST_TWIN}")), "wanted the open delay's face to stay on row {FIRST_TWIN} through a redo that leaves both delays alone");
}
