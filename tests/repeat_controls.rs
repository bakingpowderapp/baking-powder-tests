use bp::app::App;
use bp::division::{Division, LABELS};
use bp::face::Faced;
use bp::fx::params::repeat::{RATE_LABELS, RATES};
use bp::fx::params::{Repeat, RepeatStyle};
use bp::fx::{Kind, Params, Slot};
use bp::json::{self, Json};
use bp::project::Project;
use support::call;

const CELLS: usize = 64;
const BAND: &str = "ROLL";
const CONTROLS: [&str; 6] = ["EVERY", "LENGTH", "POSITION", "RATE", "STYLE", "DICE"];
const KEYS: [&str; 6] = ["every", "length", "position", "rate", "style", "dice"];
const GONE: [&str; 12] = ["interval", "offset", "offsetSixteenths", "grid", "gate", "chance", "variation", "mix", "volume", "decay", "pitch", "filter"];
const BAR: usize = 7;

fn repeat_of(slot: &Slot) -> Repeat {
    match slot.params {
        Params::Repeat(repeat) => repeat,
        other => panic!("wanted a Repeat row, got {other:?}"),
    }
}

fn row(repeat: Repeat) -> Slot {
    Slot { params: Params::Repeat(repeat), ..Slot::new(Kind::Repeat) }
}

fn set(name: &str, value: f64) -> Repeat {
    let mut slot = Slot::new(Kind::Repeat);
    assert!(slot.assign(BAND, name, value).is_some(), "wanted a {name} control on Repeat's face");
    repeat_of(&slot)
}

fn shown(slot: &Slot, name: &str) -> f64 {
    (0..CELLS).filter_map(|cell| slot.setting_of(cell)).find(|(band, param, _)| (*band, *param) == (BAND, name)).map(|(_, _, value)| value).unwrap_or_else(|| panic!("wanted a {name} control on Repeat's face"))
}

fn opened(text: &str) -> Repeat {
    let json = json::parse(text).unwrap_or_else(|| panic!("wanted {text} to parse"));
    repeat_of(&Slot::from_json(&json).unwrap_or_else(|| panic!("wanted {text} to open as a row")))
}

fn manual() -> Json {
    let mut app = App::new();
    assert!(app.resume(&format!("{{\"project\":{},\"palette\":false,\"keyboard\":false}}", Project::new().to_json().write())), "wanted the session to resume");
    let reply = call(&mut app, "manual", r#"{"row":"repeat"}"#);
    assert!(!reply.failed, "wanted the Repeat row's manual, got {}", reply.text);
    json::parse(&reply.text).unwrap_or_else(|| panic!("wanted the Repeat row's manual as JSON, got {}", reply.text))
}

#[test]
fn at_rest_a_roll_is_a_quarter_note_of_sixteenths_at_the_end_of_every_bar() {
    let rest = Repeat { every: Division::Bar, length: Division::Quarter, position: 0, rate: Division::Sixteenth, style: RepeatStyle::Stutter, dice: 0.0 };
    assert!(Repeat::DEFAULT == rest, "wanted Repeat at rest on EVERY 1/1, LENGTH 1/4, the last slot, RATE 1/16, Stutter and no DICE, got {:?}", Repeat::DEFAULT);
    assert!(repeat_of(&Slot::new(Kind::Repeat)) == rest, "wanted a new Repeat row at rest");
}

#[test]
fn the_face_has_six_controls() {
    let slot = Slot::new(Kind::Repeat);
    let named: Vec<(&str, &str)> = (0..CELLS).filter_map(|cell| slot.setting_of(cell)).map(|(band, name, _)| (band, name)).collect();
    let wanted: Vec<(&str, &str)> = CONTROLS.iter().map(|name| (BAND, *name)).collect();
    assert_eq!(named, wanted, "wanted Repeat's face to hold EVERY, LENGTH, POSITION, RATE, STYLE and DICE and nothing else");
    let rest: Vec<f64> = CONTROLS.iter().map(|name| shown(&slot, name)).collect();
    assert_eq!(rest, [BAR as f64, 13.0, 4.0, 12.0, 0.0, 0.0], "wanted the controls at rest showing 1/1, 1/4, slot 4, 1/16, Stutter and no dice");
}

#[test]
fn every_and_length_take_every_division() {
    for (at, division) in Division::ALL.into_iter().enumerate() {
        assert!(set("EVERY", at as f64).every == division, "wanted EVERY to take {}", division.name());
        assert!(set("LENGTH", at as f64).length == division, "wanted LENGTH to take {}", division.name());
    }
    assert!(Division::ALL.iter().any(|division| division.name().ends_with('.')) && Division::ALL.contains(&Division::Twelfth), "wanted dotted and triplet values among the divisions");
}

#[test]
fn rate_runs_from_a_bar_to_a_sixty_fourth() {
    assert_eq!(RATES, &Division::ALL[BAR..], "wanted RATE to list every division from a bar down");
    assert_eq!((RATES.len(), RATES[0], RATES[RATES.len() - 1]), (19, Division::Bar, Division::SixtyFourth), "wanted nineteen rates from 1/1 to 1/64");
    assert_eq!(RATE_LABELS, &LABELS[BAR..], "wanted each rate spelled as its division is");
    assert!(RATES.contains(&Division::SixteenthDotted) && RATES.contains(&Division::Twelfth), "wanted dotted and triplet rates");
    for (at, rate) in RATES.iter().enumerate() {
        assert!(set("RATE", at as f64).rate == *rate, "wanted RATE to take {}", rate.name());
    }
    assert!(set("RATE", 99.0).rate == Division::SixtyFourth, "wanted a RATE past the list held to 1/64");
}

#[test]
fn style_lists_its_six_ways_in_order() {
    assert_eq!(RepeatStyle::ALL, [RepeatStyle::Stutter, RepeatStyle::Build, RepeatStyle::Fade, RepeatStyle::Drop, RepeatStyle::Reverse, RepeatStyle::Chop], "wanted the six styles in the order the face lists them");
    assert_eq!(RepeatStyle::LABELS, ["Stutter", "Build", "Fade", "Drop", "Reverse", "Chop"], "wanted each style named");
    for (at, style) in RepeatStyle::ALL.iter().copied().enumerate() {
        assert!(set("STYLE", at as f64).style == style, "wanted STYLE to take {style:?}");
    }
}

#[test]
fn dice_runs_from_nothing_to_everything() {
    assert_eq!(set("DICE", 0.4).dice, 0.4, "wanted DICE to take a share");
    assert_eq!((set("DICE", 3.0).dice, set("DICE", -1.0).dice), (1.0, 0.0), "wanted DICE held between 0 and 1");
}

#[test]
fn a_row_at_rest_saves_its_lists_and_dice_and_leaves_the_slot_out() {
    let saved = Slot::new(Kind::Repeat).to_json();
    let word = |key: &str| saved.get(key).and_then(Json::as_str);
    assert_eq!((word("every"), word("length"), word("rate"), word("style")), (Some("1/1"), Some("1/4"), Some("1/16"), Some("stutter")), "wanted a Repeat at rest saved with its lists by name, got {}", saved.write());
    assert_eq!(saved.get("dice").and_then(Json::as_f64), Some(0.0), "wanted the dice saved at rest, got {}", saved.write());
    assert!(saved.get("position").is_none(), "wanted the last slot left out of the song, got {}", saved.write());
    assert!(opened(&saved.write()) == Repeat::DEFAULT, "wanted the saved row to open at rest");
}

#[test]
fn a_turned_row_saves_each_control_under_its_own_key_and_opens_as_it_was() {
    let turned = Repeat { every: Division::Half, length: Division::EighthDotted, position: 2, rate: Division::Twelfth, style: RepeatStyle::Fade, dice: 0.6 };
    let saved = row(turned).to_json();
    let word = |key: &str| saved.get(key).and_then(Json::as_str).map(String::from);
    let number = |key: &str| saved.get(key).and_then(Json::as_f64);
    assert_eq!((word("every"), word("length"), word("rate"), word("style")), (Some(String::from("1/2")), Some(String::from("1/8.")), Some(String::from("1/12")), Some(String::from("fade"))), "wanted the lists saved by name, got {}", saved.write());
    assert_eq!((number("position"), number("dice")), (Some(2.0), Some(0.6)), "wanted the slot and the dice saved as numbers, got {}", saved.write());
    assert!(opened(&saved.write()) == turned, "wanted the saved row to open as it was, got {:?}", opened(&saved.write()));
}

#[test]
fn a_rate_outside_the_list_opens_at_rest() {
    assert!(opened(r#"{"kind":"repeat","rate":"1/8"}"#).rate == Division::Eighth, "wanted a listed rate read");
    for rate in ["2/1", "16/1", "1/1.", "fast"] {
        let read = opened(&format!(r#"{{"kind":"repeat","rate":"{rate}"}}"#)).rate;
        assert!(read == Division::Sixteenth, "wanted a rate of {rate}, which RATE does not list, read as 1/16, got {}", read.name());
    }
    assert!(opened(r#"{"kind":"repeat","every":"16/1","length":"2/1"}"#) == Repeat { every: Division::Bars16, length: Division::Bars2, ..Repeat::DEFAULT }, "wanted EVERY and LENGTH to read divisions longer than a bar");
}

#[test]
fn a_row_holding_only_the_old_controls_opens_at_rest() {
    let old = opened(r#"{"kind":"repeat","interval":"1/8","offsetSixteenths":2,"grid":"1/16","gate":0.5,"chance":0.5,"variation":0.3,"mix":"gate","volume":0.5,"decay":0.2}"#);
    assert!(old == Repeat::DEFAULT, "wanted the controls Repeat no longer has passed over, got {old:?}");
}

#[test]
fn every_control_takes_a_lane() {
    let paths: Vec<&str> = Kind::Repeat.knobs().iter().map(|knob| knob.path.as_str()).collect();
    assert_eq!(paths, ["position", "dice", "every", "length", "rate", "style"], "wanted a lane offered on each of the six controls under its song key");
    let slot = Slot::new(Kind::Repeat);
    let armable: Vec<(&str, &str)> = (0..CELLS).filter_map(|cell| slot.armable(cell)).collect();
    let wanted: Vec<(&str, &str)> = CONTROLS.iter().map(|name| (BAND, *name)).collect();
    assert_eq!(armable, wanted, "wanted every control on the face armable for a lane");
}

#[test]
fn the_manual_lists_the_six_controls_and_none_of_the_old_ones() {
    let manual = manual();
    let missing: Vec<&str> = KEYS.into_iter().filter(|key| manual.get(key).is_none()).collect();
    assert!(missing.is_empty(), "wanted the manual to list every control, missing {missing:?} in {}", manual.write());
    let left: Vec<&str> = GONE.into_iter().filter(|key| manual.get(key).is_some()).collect();
    assert!(left.is_empty(), "wanted none of the old Repeat's controls in the manual, got {left:?}");
    let position = manual.get("position").and_then(Json::as_str).unwrap_or_default();
    assert!(position.contains("whole number from 1") && position.contains("last slot"), "wanted the manual to say position is a whole number from 1 and that the last slot is the default, got {position:?}");
    let rate = manual.get("rate").and_then(Json::as_str).unwrap_or_default();
    assert!(rate.contains("1/1") && rate.contains("1/64") && !rate.contains("2/1"), "wanted the manual to list the rates from 1/1 to 1/64 and none longer, got {rate:?}");
    let style = manual.get("style").and_then(Json::as_str).unwrap_or_default();
    let unnamed: Vec<&str> = ["stutter", "build", "fade", "drop", "reverse", "chop"].into_iter().filter(|name| !style.contains(name)).collect();
    assert!(unnamed.is_empty(), "wanted the manual to name every style, missing {unnamed:?} in {style:?}");
}
