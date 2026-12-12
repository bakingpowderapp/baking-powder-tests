use bp::app::{App, Event};
use bp::draw::{Fill, Rect, Tone};
use bp::json::Json;
use bp::keyboard::Key;
use bp::project::{Clip, Project, TICKS_PER_BEAT, Track};
use support::{HEIGHT, WIDTH, painted, session};

const RAIL: i32 = 45;
const TILE: i32 = 120;
const BORDER: i32 = 8;
const VOL_W: i32 = 28;
const COLUMN_W: i32 = TILE + VOL_W + BORDER;
const STRIP_GAP: i32 = 2;
const LANE_H: i32 = TILE - 2 * BORDER;
const GROUP: usize = 0;
const KICK: usize = 1;
const SNARE: usize = 2;
const KICK_BEAT: i32 = 0;
const SNARE_BEAT: i32 = 8;
const HAT_BEAT: i32 = 16;
const LATE_BEAT: i32 = 24;
const CLIP_BEATS: i32 = 4;
const FOLD_MARK: (i32, i32) = (16, 62);
const SWEEP_MARGIN: i32 = 4;
const SWEEP_DOWN: i32 = 20;
const TONES: [Tone; 3] = [Tone::Ink25, Tone::Ink50, Tone::Ink75];

fn clip(beat: i32) -> Clip {
    Clip { start: beat * TICKS_PER_BEAT, length: CLIP_BEATS * TICKS_PER_BEAT, label: String::new(), notes: Vec::new(), file: None }
}

fn holding(beats: &[i32]) -> Track {
    Track { clips: beats.iter().map(|&beat| clip(beat)).collect(), ..Track::blank() }
}

fn drums(members: Vec<Track>, folded: bool) -> Project {
    let mut project = Project::new();
    project.tracks.clear();
    project.add_track_outside(GROUP, Track::group());
    for (at, member) in members.into_iter().enumerate() {
        project.add_track(at + 1, member);
    }
    project.tracks[GROUP].folded = folded;
    project
}

fn two(folded: bool) -> Project {
    drums(vec![holding(&[KICK_BEAT]), holding(&[SNARE_BEAT])], folded)
}

fn opened(project: &Project, picked: &[(usize, i32)]) -> App {
    let picks: Vec<String> = picked.iter().map(|(track, beat)| format!("[{track},{beat}]")).collect();
    let session = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false,\"picked\":[{}]}}", project.to_json().write(), picks.join(","));
    let mut app = App::new();
    app.resume(&session);
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    app
}

fn rows(members: usize) -> Vec<(i32, i32)> {
    let area = (RAIL + BORDER + STRIP_GAP, LANE_H - 2 * STRIP_GAP);
    let pitch = (area.1 + STRIP_GAP) / members as i32;
    (0..members as i32).map(|row| (area.0 + row * pitch, pitch - STRIP_GAP)).collect()
}

fn strips(fills: &[Fill], members: usize) -> Vec<(usize, Rect, Tone)> {
    let rows = rows(members);
    let mut found: Vec<(usize, Rect, Tone)> = fills
        .iter()
        .filter(|fill| TONES.contains(&fill.tone) && fill.rect.x >= COLUMN_W)
        .filter_map(|fill| rows.iter().position(|&row| row == (fill.rect.y, fill.rect.h)).map(|row| (row, fill.rect, fill.tone)))
        .collect();
    found.sort_by_key(|(row, rect, _)| (*row, rect.x));
    found
}

fn tones(fills: &[Fill], members: usize) -> Vec<(usize, Tone)> {
    strips(fills, members).into_iter().map(|(row, _, tone)| (row, tone)).collect()
}

fn lane_bodies(fills: &[Fill], slot: usize) -> Vec<Rect> {
    let top = RAIL + slot as i32 * (TILE - BORDER) + BORDER;
    let mut found: Vec<Rect> = fills.iter().filter(|fill| fill.tone == Tone::Ink25 && fill.rect.x >= COLUMN_W && fill.rect.y > top && fill.rect.y + fill.rect.h < top + LANE_H && fill.rect.h > LANE_H / 2).map(|fill| fill.rect).collect();
    found.sort_by_key(|rect| rect.x);
    found
}

fn sweep(app: &mut App, from: (i32, i32), to: (i32, i32)) {
    app.event(Event::Modifiers { shift: true, command: false });
    app.event(Event::Move { x: from.0, y: from.1 });
    app.event(Event::Down { x: from.0, y: from.1, clicks: 1 });
    app.event(Event::Move { x: (from.0 + to.0) / 2, y: (from.1 + to.1) / 2 });
    app.event(Event::Move { x: to.0, y: to.1 });
    app.event(Event::Up { x: to.0, y: to.1 });
    app.event(Event::Modifiers { shift: false, command: false });
    app.event(Event::Leave);
}

fn picked(app: &mut App) -> Vec<(usize, f64)> {
    let json = session(app);
    let picks = json.get("picked").and_then(Json::as_array).map(<[Json]>::to_vec).unwrap_or_default();
    picks
        .iter()
        .filter_map(|pick| {
            let pair = pick.as_array()?;
            Some((pair.first()?.as_f64()? as usize, pair.get(1)?.as_f64()?))
        })
        .collect()
}

#[test]
fn a_folded_groups_member_clips_are_painted_as_ink50_strips() {
    let mut app = opened(&two(true), &[]);
    let found = tones(&painted(&mut app), 2);
    assert_eq!(found, vec![(0, Tone::Ink50), (1, Tone::Ink50)], "wanted the kick's and the snare's clips each painted as one Ink50 strip in the folded group's lane, none at Ink25");
}

#[test]
fn every_member_clip_gets_a_strip_on_its_members_row() {
    let project = drums(vec![holding(&[KICK_BEAT, LATE_BEAT]), holding(&[SNARE_BEAT]), holding(&[HAT_BEAT, LATE_BEAT])], true);
    let mut app = opened(&project, &[]);
    let found = tones(&painted(&mut app), 3);
    let wanted = vec![(0, Tone::Ink50), (0, Tone::Ink50), (1, Tone::Ink50), (2, Tone::Ink50), (2, Tone::Ink50)];
    assert_eq!(found, wanted, "wanted three member rows stacked in the folded lane, two strips on the kick's, one on the snare's and two on the hat's, all Ink50");
}

#[test]
fn a_strip_spans_the_member_clip_as_the_open_lane_paints_it() {
    let mut folded = opened(&two(true), &[]);
    let spans: Vec<(i32, i32)> = strips(&painted(&mut folded), 2).into_iter().map(|(_, rect, _)| (rect.x, rect.w)).collect();
    let mut open = opened(&two(false), &[]);
    let fills = painted(&mut open);
    let bodies: Vec<(i32, i32)> = [KICK, SNARE].into_iter().flat_map(|slot| lane_bodies(&fills, slot)).map(|rect| (rect.x, rect.w)).collect();
    assert_eq!(bodies.len(), 2, "wanted one plain Ink25 clip body on each open member's lane, found {bodies:?}");
    assert_eq!(spans, bodies, "wanted each strip to run from its clip's start to its end as the member's own lane paints the clip");
}

#[test]
fn an_open_group_paints_no_member_strips_and_its_members_keep_their_plain_clips() {
    let mut app = opened(&two(false), &[]);
    let fills = painted(&mut app);
    let found = strips(&fills, 2);
    assert!(found.is_empty(), "wanted no member strips in an open group's lane, found {found:?}");
    for (name, slot) in [("kick", KICK), ("snare", SNARE)] {
        assert_eq!(lane_bodies(&fills, slot).len(), 1, "wanted the {name}'s clip painted as a plain Ink25 body on its own lane");
    }
}

#[test]
fn a_picked_member_clip_paints_its_strip_ink75() {
    let mut app = opened(&two(true), &[(SNARE, SNARE_BEAT)]);
    let found = tones(&painted(&mut app), 2);
    assert_eq!(found, vec![(0, Tone::Ink50), (1, Tone::Ink75)], "wanted the picked snare clip's strip raised to Ink75 and the kick's left at Ink50");
}

#[test]
fn picking_every_member_clip_raises_every_strip_to_ink75() {
    let mut app = opened(&two(true), &[(KICK, KICK_BEAT), (SNARE, SNARE_BEAT)]);
    let found = tones(&painted(&mut app), 2);
    assert_eq!(found, vec![(0, Tone::Ink75), (1, Tone::Ink75)], "wanted both picked member clips painted as Ink75 strips");
}

#[test]
fn sweeping_a_folded_lane_picks_the_member_clip_and_raises_its_strip() {
    let mut app = opened(&two(true), &[]);
    let kick = strips(&painted(&mut app), 2).into_iter().find(|(row, _, _)| *row == 0).map(|(_, rect, _)| rect).expect("wanted the kick's strip in the folded lane");
    sweep(&mut app, (kick.x - SWEEP_MARGIN, kick.y + SWEEP_MARGIN), (kick.x + kick.w + SWEEP_MARGIN, kick.y + SWEEP_DOWN));
    assert_eq!(picked(&mut app), vec![(KICK, f64::from(KICK_BEAT))], "wanted a shift-sweep across the kick's strip to pick the kick's clip alone");
    let found = tones(&painted(&mut app), 2);
    assert_eq!(found, vec![(0, Tone::Ink75), (1, Tone::Ink50)], "wanted the swept kick's strip at Ink75 and the snare's still Ink50");
}

#[test]
fn letting_go_of_the_pick_returns_the_strip_to_ink50() {
    let mut app = opened(&two(true), &[(KICK, KICK_BEAT)]);
    assert_eq!(tones(&painted(&mut app), 2), vec![(0, Tone::Ink75), (1, Tone::Ink50)], "wanted the picked kick's strip at Ink75 before Escape");
    app.event(Event::Key { key: Key::Escape, shift: false, command: false, repeat: false });
    assert!(picked(&mut app).is_empty(), "wanted Escape to let go of the picked clip");
    let found = tones(&painted(&mut app), 2);
    assert_eq!(found, vec![(0, Tone::Ink50), (1, Tone::Ink50)], "wanted both strips back at Ink50 once nothing is picked");
}

#[test]
fn folding_turns_the_members_clips_into_strips_and_unfolding_back() {
    let mut app = opened(&two(false), &[]);
    assert!(strips(&painted(&mut app), 2).is_empty(), "wanted no strips while the group is open");
    let (x, y) = FOLD_MARK;
    let press = |app: &mut App| {
        app.event(Event::Move { x, y });
        app.event(Event::Down { x, y, clicks: 1 });
        app.event(Event::Up { x, y });
        app.event(Event::Leave);
    };
    press(&mut app);
    assert_eq!(tones(&painted(&mut app), 2), vec![(0, Tone::Ink50), (1, Tone::Ink50)], "wanted Ink50 strips once the fold arrow folds the group");
    press(&mut app);
    assert!(strips(&painted(&mut app), 2).is_empty(), "wanted the strips gone once the fold arrow opens the group again");
}
