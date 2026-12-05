use bp::app::{App, Event, Request};
use bp::browser::{Action, Browser, Found, Item, Under};
use bp::draw::{DrawList, Fill, Rect, Tone};
use bp::face::{CELL, FRAME, H, PITCH};
use bp::project::Project;
use support::{BLOCK, SAMPLE_RATE, browser_rect, painted, wav};

const ROOT: &str = "/x/Sounds";
const SOUND: &str = "/x/Sounds/kick.wav";
const NARROWEST: i32 = 5 * PITCH;
const WIDEST: i32 = 16 * PITCH;
const FIND_FITS: i32 = 8;
const BAR_Y: i32 = CELL / 2;
const MAX_FRAMES: usize = 512;
const KICK_FRAMES: usize = 24_000;

fn wave() -> Found {
    Found { path: String::from(SOUND), name: String::from("kick.wav"), item: Item::Wave(u64::MAX) }
}

fn shelf(w: i32, playing: Option<&str>) -> Browser {
    let mut browser = Browser::new();
    browser.layout(w, H, None);
    browser.resume(vec![String::from(ROOT)], vec![String::from(ROOT)], Vec::new());
    browser.listed(ROOT, vec![wave()]);
    browser.layout(w, H, playing);
    browser
}

fn drawn(browser: &Browser) -> Vec<Fill> {
    let mut list = DrawList::new();
    browser.draw(&mut list, false);
    list.fills().to_vec()
}

fn boxes(fills: &[Fill], top: i32, from: i32) -> Vec<Rect> {
    let mut found: Vec<Rect> = fills.iter().filter(|fill| fill.tone == Tone::Ink100 && fill.rect.y == top && fill.rect.h == FRAME && fill.rect.w >= CELL && fill.rect.x >= from).map(|fill| Rect::new(fill.rect.x, top, fill.rect.w, CELL)).collect();
    found.sort_by_key(|rect| rect.x);
    found.dedup();
    found
}

fn marks(fills: &[Fill], cell: Rect) -> usize {
    let inner = Rect::new(cell.x + FRAME, cell.y + FRAME, cell.w - 2 * FRAME, cell.h - 2 * FRAME);
    fills.iter().filter(|fill| fill.rect != inner && fill.rect.w > 0 && fill.rect.h > 0 && inner.intersect(fill.rect) == fill.rect).count()
}

fn hit(browser: &mut Browser, x: i32) -> &'static str {
    browser.hover(Some((x, BAR_Y)));
    let hit = match browser.under() {
        None => "nothing",
        Some(Under::Search { .. }) => "search",
        Some(Under::Hearts(_)) => "hearts",
        Some(Under::Collapse | Under::Clear) => "collapse",
        Some(Under::Big) => "big",
        Some(Under::Refresh) => "refresh",
        Some(Under::Locate) => "find",
        Some(_) => "a row",
    };
    browser.hover(None);
    hit
}

fn pressed(browser: &mut Browser, x: i32) -> Option<Action> {
    let (_, down) = browser.down(x, BAR_Y, 1);
    let (_, up) = browser.up(x, BAR_Y, false);
    down.or(up)
}

fn header(w: i32, playing: Option<&str>, failures: &mut Vec<String>) -> Vec<(Rect, &'static str)> {
    let mut browser = shelf(w, playing);
    let fills = drawn(&browser);
    let state = if playing.is_some() { "previewing" } else { "silent" };
    let seats: Vec<(Rect, &'static str)> = boxes(&fills, 0, 0).into_iter().map(|seat| (seat, hit(&mut browser, seat.x + seat.w / 2))).collect();
    for x in 0..w {
        let under = hit(&mut browser, x);
        if !seats.iter().any(|(seat, held)| seat.contains(x, BAR_Y) && *held == under) {
            failures.push(format!("{w} px wide, {state}: a press at x {x} hits {under}, where no box painted for it stands"));
        }
    }
    for (seat, held) in &seats {
        if marks(&fills, *seat) == 0 || *held == "nothing" {
            failures.push(format!("{w} px wide, {state}: the box at x {} is painted empty or a press on it hits nothing, it hits {held}", seat.x));
        }
    }
    for (at, (seat, held)) in seats.iter().enumerate() {
        if *held != "search" && seats[..at].iter().any(|(_, earlier)| earlier == held) {
            failures.push(format!("{w} px wide, {state}: a second {held} box at x {}", seat.x));
        }
    }
    seats
}

fn open() -> App {
    let session = format!("{{\"project\":{},\"aside\":\"browser\",\"keyboard\":false,\"folders\":[\"{ROOT}\"],\"unfolded\":[\"{ROOT}\"]}}", Project::new().to_json().write());
    let mut app = App::new();
    app.resume(&session);
    app.take_requests();
    app.listed(ROOT, vec![wave()]);
    app.take_requests();
    app
}

fn serve(app: &mut App) {
    loop {
        let requests = app.take_requests();
        if requests.is_empty() {
            return;
        }
        for request in requests {
            if let Request::Read { path } = request {
                app.read(path, Some(wav(&vec![8_192; KICK_FRAMES])));
            }
        }
    }
}

fn press_sound(app: &mut App) {
    let browser = browser_rect(&painted(app));
    let (x, y) = (browser.x + 2 * PITCH + (browser.w - 2 * PITCH) / 2, browser.y + PITCH + CELL / 2);
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
    serve(app);
}

fn bar(app: &mut App) -> Vec<Rect> {
    let fills = painted(app);
    let browser = browser_rect(&fills);
    boxes(&fills, browser.y - PITCH, browser.x)
}

#[test]
fn the_header_paints_a_box_for_each_thing_a_press_hits_and_find_only_while_a_sound_previews() {
    let mut failures = Vec::new();
    for w in NARROWEST..=WIDEST {
        let (silent, previewing) = (header(w, None, &mut failures), header(w, Some(SOUND), &mut failures));
        let finds = |seats: &[(Rect, &str)]| seats.iter().filter(|(_, held)| *held == "find").count();
        let search = |seats: &[(Rect, &str)]| seats.iter().filter(|(_, held)| *held == "search").map(|(seat, _)| seat.w).max().unwrap_or(0);
        let fits = usize::from(w / PITCH >= FIND_FITS);
        if finds(&silent) != 0 || finds(&previewing) != fits {
            failures.push(format!("{w} px wide: wanted no find box while silent and {fits} while previewing, got {} and {}", finds(&silent), finds(&previewing)));
        }
        if previewing.len() != silent.len() + fits || search(&silent) - search(&previewing) != fits as i32 * PITCH {
            failures.push(format!("{w} px wide: wanted the search box to give the find box its room and take it back, got {} boxes and a {} px search box silent, {} and {} px previewing", silent.len(), search(&silent), previewing.len(), search(&previewing)));
        }
        if let Some((seat, _)) = previewing.iter().find(|(_, held)| *held == "find") {
            let at = seat.x + seat.w / 2;
            let (found, typed) = (pressed(&mut shelf(w, Some(SOUND)), at), pressed(&mut shelf(w, None), at));
            if !matches!(found, Some(Action::Locate)) || matches!(typed, Some(Action::Locate)) {
                failures.push(format!("{w} px wide: wanted a press at x {at} to find the previewing sound, and with nothing previewing to fall to the search box"));
            }
        }
    }
    assert!(failures.is_empty(), "wanted the browser's top row to paint exactly the boxes a press hits, none empty, at every width: {failures:#?}");
}

#[test]
fn the_find_box_stands_in_the_apps_browser_only_while_a_sound_previews() {
    let mut app = open();
    let _renderer = app.audio_started(SAMPLE_RATE, MAX_FRAMES, BLOCK as u32);
    app.take_requests();
    let silent = bar(&mut app);
    press_sound(&mut app);
    let previewing = bar(&mut app);
    let added: Vec<&Rect> = previewing.iter().filter(|seat| seat.w == CELL && !silent.contains(seat)).collect();
    assert_eq!((previewing.len(), added.len()), (silent.len() + 1, 1), "wanted one more box in the browser's top row while the pressed sound previews, got {previewing:?} after {silent:?}");
    let widest = |seats: &[Rect]| seats.iter().map(|seat| seat.w).max().unwrap_or(0);
    assert_eq!(widest(&silent) - widest(&previewing), PITCH, "wanted the search box to give up one box of room to the find box");
    press_sound(&mut app);
    assert_eq!(bar(&mut app), silent, "wanted the top row as it was once the sound is stopped, the search box back across the find box's room");
}
