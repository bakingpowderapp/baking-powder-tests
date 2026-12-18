use bp::app::App;
use bp::arp::{Arp, Articulation};
use bp::core::Params as CoreParams;
use bp::core::params::Envelope;
use bp::factory::PRESETS;
use bp::fx::{Kind, Slot};
use bp::json::{self, Json};
use bp::keyboard::Key;
use bp::mcp::Reply;
use bp::project::{Clip, Cores, Document, Note, Preset, Project, Row, Track, VELOCITY};
use bp::rack::{Action, Offer, Pick, Rack, SHOWN};
use support::{AUDIBLE, NO_END, call, channels_apart, core_layer, effect, fixed_ids, frames, midi, peak_of, song_render};

const OLD: [(Kind, Kind); 5] = [(Kind::Chorus, Kind::ChorusN), (Kind::Delay, Kind::DelayN), (Kind::Flanger, Kind::FlangerN), (Kind::Phaser, Kind::PhaserN), (Kind::Reverb, Kind::ReverbN)];
const SEARCHED: [(&str, Kind); 5] = [("chorus", Kind::ChorusN), ("delay", Kind::DelayN), ("flanger", Kind::FlangerN), ("phaser", Kind::PhaserN), ("reverb", Kind::ReverbN)];
const W: i32 = 400;
const LONGEST_LIST: usize = 200;
const PITCH: u8 = 60;
const PLUCK_BEATS: f32 = 0.25;
const HEARD_SECONDS: f64 = 1.5;
const ROW: &str = "tracks/0/rack/1";

#[derive(Clone, Copy, Debug)]
enum Picker {
    MidiRack,
    AudioRack,
    MidiBand,
    AudioBand,
}

const PICKERS: [Picker; 4] = [Picker::MidiRack, Picker::AudioRack, Picker::MidiBand, Picker::AudioBand];

impl Picker {
    fn offer(self) -> Offer {
        match self {
            Picker::MidiRack => Offer { cores: Cores::Required, paste: false, chained: false },
            Picker::AudioRack => Offer { cores: Cores::Refused, paste: false, chained: false },
            Picker::MidiBand => Offer { cores: Cores::Required, paste: false, chained: true },
            Picker::AudioBand => Offer { cores: Cores::Refused, paste: false, chained: true },
        }
    }

    fn rows(self) -> Vec<Row> {
        match self {
            Picker::MidiRack | Picker::MidiBand => vec![midi(Arp::DEFAULT), pluck()],
            Picker::AudioRack | Picker::AudioBand => vec![effect(Kind::Utility)],
        }
    }
}

fn offered(picker: Picker, typed: &str) -> Vec<Pick> {
    let rows = picker.rows();
    let offer = picker.offer();
    let mut picks = Vec::new();
    for chosen in 0..LONGEST_LIST {
        let mut rack = Rack::new(W, SHOWN);
        assert!(rack.search(&rows), "wanted the {picker:?} picker's search to open");
        for c in typed.chars() {
            rack.type_key(Key::Char(c), false, false, offer);
        }
        let moved = (0..chosen).all(|_| rack.type_key(Key::Down, false, false, offer).0);
        if !moved {
            break;
        }
        match rack.type_key(Key::Return, false, false, offer) {
            (_, Some(Action::Insert(pick))) => picks.push(pick),
            (_, None) => break,
            (_, Some(other)) => panic!("wanted Return in the {picker:?} picker to insert, got {other:?}"),
        }
    }
    picks
}

fn kinds(picks: &[Pick]) -> Vec<Kind> {
    picks.iter().filter_map(|pick| if let Pick::Effect(kind) = pick { Some(*kind) } else { None }).collect()
}

fn pluck() -> Row {
    let mut patch = CoreParams::DEFAULT;
    patch.amp = Envelope { attack_ms: 1.0, decay_ms: 80.0, sustain: 0.0, release_ms: 20.0, ..Envelope::DEFAULT };
    Row::Core(core_layer(0.5, patch))
}

fn song(last: Row) -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project.tracks[0].rack = vec![midi(Arp::DEFAULT), pluck(), last];
    let hit = Note { pitch: PITCH, start: 0.0, length: PLUCK_BEATS, velocity: VELOCITY, articulation: Articulation::PLAIN };
    project.tracks[0].clips = vec![Clip::midi(0, String::from("hit"), vec![hit], NO_END)];
    project
}

fn opened() -> App {
    let mut project = Project::new();
    project.tracks = vec![Track { name: String::from("one"), rack: vec![effect(Kind::Utility)], ..Track::audio() }];
    let text = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false}}", fixed_ids(project).to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
    app.take_requests();
    app
}

fn write(app: &mut App, path: &str, value: &str) -> Reply {
    call(app, "write", &format!(r#"{{"path":"{path}","value":{value}}}"#))
}

fn taken(app: &mut App, path: &str, value: &str) -> String {
    let reply = write(app, path, value);
    assert!(!reply.failed, "wanted {value} written at {path}, got {}", reply.text);
    reply.text
}

fn read(app: &mut App, path: &str) -> Json {
    let reply = call(app, "read", &format!(r#"{{"path":"{path}"}}"#));
    assert!(!reply.failed, "wanted {path} read, got {}", reply.text);
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {path} read as JSON, got {}", reply.text))
}

fn phased(name: &str) -> Option<Kind> {
    OLD.iter().map(|(old, _)| *old).find(|old| old.name() == name)
}

#[test]
fn each_old_kind_names_its_n_kind_and_only_those_five_go_unoffered() {
    for kind in Kind::ALL {
        let wanted = OLD.iter().find(|(old, _)| *old == kind).map(|(_, new)| *new);
        assert_eq!(kind.successor(), wanted, "wanted {}'s successor {wanted:?}", kind.label());
        assert_eq!(kind.offered(), wanted.is_none(), "wanted {} offered exactly when it has no successor", kind.label());
    }
    for (old, new) in OLD {
        assert!(new.offered() && new.successor().is_none(), "wanted {}, the successor of {}, offered and succeeded by nothing", new.label(), old.label());
    }
}

#[test]
fn no_picker_lists_an_old_kind_and_every_one_lists_every_n_kind() {
    for picker in PICKERS {
        let listed = kinds(&offered(picker, ""));
        let old: Vec<&str> = listed.iter().filter(|kind| !kind.offered()).map(|kind| kind.label()).collect();
        assert!(old.is_empty(), "wanted the {picker:?} picker to list none of the five phased out, got {old:?}");
        for (_, new) in OLD {
            assert!(listed.contains(&new), "wanted the {picker:?} picker to list {}", new.label());
        }
        let missing: Vec<&str> = Kind::ALL.into_iter().filter(|kind| kind.offered() && *kind != Kind::Parallel && !listed.contains(kind)).map(Kind::label).collect();
        assert!(missing.is_empty(), "wanted the {picker:?} picker still to list every other effect, missing {missing:?}");
    }
}

#[test]
fn a_search_for_an_old_name_offers_its_n_kind_alone() {
    for picker in PICKERS {
        for (typed, new) in SEARCHED {
            let found = kinds(&offered(picker, typed));
            assert!(found.contains(&new), "wanted a search for {typed} in the {picker:?} picker to offer {}, got {found:?}", new.label());
            let old: Vec<&str> = found.iter().filter(|kind| !kind.offered()).map(|kind| kind.label()).collect();
            assert!(old.is_empty(), "wanted a search for {typed} in the {picker:?} picker to offer no phased out kind, got {old:?}");
        }
    }
}

#[test]
fn a_song_holding_every_old_kind_loads_saves_and_plays_each() {
    for (old, _) in OLD {
        let project = song(effect(old));
        let loaded = Project::from_json(&json::parse(&project.to_json().write()).expect("wanted the song's JSON to parse")).unwrap_or_else(|| panic!("wanted a song holding {} to load", old.label()));
        let kept: Vec<Option<Kind>> = loaded.tracks[0].rack.iter().map(|row| if let Row::Effect(slot) = row { Some(slot.kind()) } else { None }).collect();
        assert_eq!(kept.last().copied().flatten(), Some(old), "wanted the loaded song to keep its {} row, got {kept:?}", old.label());
        assert_eq!(loaded.tracks[0].rack.last(), project.tracks[0].rack.last(), "wanted the {} row loaded exactly as saved", old.label());
        let heard = song_render(&project, frames(HEARD_SECONDS));
        assert_eq!(channels_apart(&song_render(&loaded, frames(HEARD_SECONDS)), &heard), [None, None], "wanted the loaded song to play its {} row as the saved one did", old.label());
        let passed = song_render(&song(Row::Effect(Slot { bypass: true, ..Slot::new(old) })), frames(HEARD_SECONDS));
        assert!(peak_of(&heard[0]).max(peak_of(&heard[1])) > AUDIBLE, "wanted the song through {} heard", old.label());
        assert!(heard.iter().flatten().all(|x| x.is_finite()), "wanted the song through {} finite", old.label());
        assert_ne!(channels_apart(&heard, &passed), [None, None], "wanted the {} row to play, the song sounding otherwise than with it bypassed", old.label());
    }
}

#[test]
fn every_factory_effect_preset_of_an_old_kind_still_loads_as_that_kind_and_plays() {
    let presets: Vec<(&str, &str, Kind)> = PRESETS.iter().filter_map(|(path, text)| Some((*path, *text, phased(json::parse(text)?.get("kind")?.as_str()?)?))).collect();
    assert!(!presets.is_empty(), "wanted factory effect presets of the phased out kinds to check");
    for (path, text, old) in presets {
        let json = json::parse(text).unwrap_or_else(|| panic!("wanted the factory preset {path} to parse"));
        let Some(Document::Preset(Preset::Row(Row::Effect(slot), ..))) = Document::from_json(&json) else {
            panic!("wanted the factory preset {path} to read as an effect row preset");
        };
        assert_eq!(slot.kind(), old, "wanted the factory preset {path} to load as a {} row", old.name());
        let heard = song_render(&song(Row::Effect(slot)), frames(HEARD_SECONDS));
        assert!(heard.iter().flatten().all(|x| x.is_finite()) && peak_of(&heard[0]).max(peak_of(&heard[1])) > AUDIBLE, "wanted the factory preset {path} to play");
        let mut app = opened();
        taken(&mut app, "tracks/0/rack/end", text);
        assert_eq!(read(&mut app, &format!("{ROW}/kind")).as_str(), Some(old.name()), "wanted the factory preset {path} written as a row to stay a {} row", old.name());
    }
}

#[test]
fn an_mcp_write_of_an_old_kind_is_taken_and_reads_back_with_its_keys() {
    for (old, new) in OLD {
        let mut app = opened();
        taken(&mut app, "tracks/0/rack/end", &format!(r#"{{"kind":"{}"}}"#, old.name()));
        assert_eq!(read(&mut app, &format!("{ROW}/kind")).as_str(), Some(old.name()), "wanted a {} row written by kind kept as {}", old.name(), old.name());
        taken(&mut app, &format!("{ROW}/wet"), "0.5");
        assert_eq!(read(&mut app, &format!("{ROW}/wet")).as_f64(), Some(0.5), "wanted the {} row's wet written and kept", old.name());
        let reply = call(&mut app, "manual", &format!(r#"{{"row":"{}"}}"#, old.name()));
        let manual = json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {}'s manual as JSON, got {}", old.name(), reply.text));
        let line = manual.get("phasedOut").and_then(Json::as_str).unwrap_or_else(|| panic!("wanted {}'s manual to give a phasedOut line, got {}", old.name(), reply.text));
        assert!(line.contains(new.name()), "wanted {}'s phasedOut line to name {}, got {line}", old.name(), new.name());
        let reply = call(&mut app, "manual", &format!(r#"{{"row":"{}"}}"#, new.name()));
        let manual = json::parse(&reply.text).unwrap_or_else(|| panic!("wanted {}'s manual as JSON, got {}", new.name(), reply.text));
        assert!(manual.get("phasedOut").is_none(), "wanted no phasedOut line on {}", new.name());
    }
}

