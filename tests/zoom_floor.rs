use bp::app::{App, Event};
use bp::draw::{DrawList, Fill, Frame, Lens, Miniature, Rect, Theme, Tone};
use bp::keyboard::Key;
use bp::project::Project;
use support::{HEIGHT, WIDTH, centre, painted};

const FLOOR: i32 = 25;
const STEP: i32 = 5;
const PRESSES: usize = 20;
const FILE_CELL_CENTRE: (i32, i32) = (60, 26);
const SETTINGS_ITEM_CENTRE: (i32, i32) = (60, 389);
const FIRST_ROW_MIDDLE: i32 = 71;
const FAR_DOWN: i32 = 4_000;
const OPAQUE: u32 = 0xFF00_0000;
const GREY: u32 = 0x0001_0101;
const TONES: [Tone; 7] = [Tone::Ground, Tone::Ink25, Tone::Ink375, Tone::Ink50, Tone::Ink625, Tone::Ink75, Tone::Ink100];
const THEMES: [Theme; 3] = [Theme { dark: false, contrast: 100 }, Theme { dark: true, contrast: 100 }, Theme { dark: false, contrast: 50 }];

fn open(extra: &str) -> App {
    let mut app = App::new();
    assert!(app.resume(&format!("{{\"project\":{},\"keyboard\":false,\"palette\":false{extra}}}", Project::new().to_json().write())), "wanted the session to resume");
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    app
}

fn percent(app: &mut App, pixels: i32) -> i32 {
    app.lens(WIDTH, HEIGHT, pixels).percent
}

fn click(app: &mut App, (x, y): (i32, i32)) {
    app.event(Event::Move { x, y });
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Up { x, y });
}

fn zoom_box(app: &mut App) -> Rect {
    let mut washed: Vec<Rect> = Vec::new();
    for x in 0..WIDTH / 2 {
        app.event(Event::Move { x, y: FIRST_ROW_MIDDLE });
        if let Some(rect) = painted(app).iter().find(|fill| fill.tone == Tone::Ink375 && fill.rect.contains(x, FIRST_ROW_MIDDLE)).map(|fill| fill.rect)
            && washed.last() != Some(&rect)
        {
            washed.push(rect);
        }
    }
    assert_eq!(washed.len(), 2, "wanted CONTRAST and ZOOM side by side on the settings' first row, found {washed:?}");
    washed[1]
}

fn dragged_down(app: &mut App, from: (i32, i32)) {
    let (x, y) = from;
    app.event(Event::Down { x, y, clicks: 1 });
    app.event(Event::Move { x, y: y + FAR_DOWN / 2 });
    app.event(Event::Move { x, y: y + FAR_DOWN });
    app.event(Event::Up { x, y: y + FAR_DOWN });
}

fn flat(tone: Tone, w: i32, h: i32) -> Vec<Fill> {
    let mut list = DrawList::new();
    list.fill(Rect::new(0, 0, w, h), tone);
    list.fills().to_vec()
}

fn level(theme: Theme, fill: Fill) -> u32 {
    (theme.rgba(fill)[0].clamp(0.0, 1.0) * 255.0).round() as u32
}

#[test]
fn command_minus_steps_the_zoom_down_to_25_percent_on_any_display_and_stops_there() {
    for pixels in [1, 2] {
        let mut app = open("");
        assert_eq!(percent(&mut app, pixels), 100, "wanted the zoom to open at 100% on a {pixels}x display");
        let mut seen = Vec::new();
        for _ in 0..PRESSES {
            app.event(Event::Key { key: Key::Char('-'), shift: false, command: true, repeat: false });
            seen.push(percent(&mut app, pixels));
        }
        let wanted: Vec<i32> = (0..PRESSES as i32).map(|press| (100 - STEP * (press + 1)).max(FLOOR)).collect();
        assert_eq!(seen, wanted, "wanted Command minus on a {pixels}x display to step 5% at a time down to 25% and stay there, never wrapping");
        let stuck = app.event(Event::Key { key: Key::Char('-'), shift: false, command: true, repeat: false });
        assert!(!stuck && percent(&mut app, pixels) == FLOOR, "wanted a Command minus at 25% to change nothing");
    }
}

#[test]
fn the_zoom_drag_in_settings_stops_at_25_percent() {
    let mut app = open("");
    percent(&mut app, 1);
    click(&mut app, FILE_CELL_CENTRE);
    click(&mut app, SETTINGS_ITEM_CENTRE);
    let zoom = centre(zoom_box(&mut app));
    dragged_down(&mut app, zoom);
    assert_eq!(percent(&mut app, 1), FLOOR, "wanted ZOOM dragged far down to stop at 25% on a 1x display");
    dragged_down(&mut app, zoom);
    assert_eq!(percent(&mut app, 1), FLOOR, "wanted a second drag down from 25% to stay there");
}

#[test]
fn a_saved_zoom_under_50_percent_is_honoured() {
    let mut app = open(",\"zoom\":30");
    assert_eq!(percent(&mut app, 1), 30, "wanted a saved zoom of 30% honoured on a 1x display");
    assert_eq!(percent(&mut app, 2), 30, "wanted a saved zoom of 30% honoured on a 2x display");
}

#[test]
fn a_lens_at_one_pixel_per_unit_or_more_hands_back_the_fills_untouched() {
    let fills = flat(Tone::Ink50, WIDTH, HEIGHT);
    let mut miniature = Miniature::default();
    for (percent, pixels) in [(100, 1), (150, 1), (50, 2), (75, 2), (25, 4)] {
        match miniature.frame(&fills, THEMES[0], Lens { percent, pixels }, WIDTH, HEIGHT) {
            Frame::Fills(given) => assert!(std::ptr::eq(given, fills.as_slice()), "wanted the very fills handed back at {percent}% on a {pixels}x display"),
            Frame::Picture(_) => panic!("wanted fills, not a picture, at {percent}% on a {pixels}x display"),
        }
    }
}

#[test]
fn a_flat_tone_comes_back_at_its_own_level_at_every_step_from_25_to_95_percent() {
    let (w, h) = (WIDTH + 1, HEIGHT + 1);
    let mut miniature = Miniature::default();
    for theme in THEMES {
        for tone in TONES {
            let fills = flat(tone, w, h);
            let wanted = OPAQUE | GREY * level(theme, fills[0]);
            for percent in (FLOOR..100).step_by(STEP as usize) {
                let Frame::Picture(picture) = miniature.frame(&fills, theme, Lens { percent, pixels: 1 }, w, h) else {
                    panic!("wanted a picture at {percent}%");
                };
                let off: Vec<(usize, u32)> = picture.pixels.iter().copied().enumerate().filter(|(_, pixel)| *pixel != wanted).take(4).collect();
                assert!(off.is_empty(), "wanted every pixel of {tone:?} in {theme:?} at {percent}% to be {wanted:#010x}, got (pixel, colour) {off:?}");
            }
        }
    }
}

#[test]
fn the_picture_is_the_window_in_device_pixels_rounded_up() {
    let mut miniature = Miniature::default();
    for ((percent, pixels, w, h), size) in [((25, 1, 1440, 900), (360, 225)), ((30, 1, 1441, 901), (433, 271)), ((45, 2, 1000, 700), (900, 630)), ((35, 2, 1001, 3), (701, 3))] {
        let fills = flat(Tone::Ink25, w, h);
        let Frame::Picture(picture) = miniature.frame(&fills, THEMES[0], Lens { percent, pixels }, w, h) else {
            panic!("wanted a picture at {percent}% on a {pixels}x display");
        };
        assert_eq!((picture.width, picture.height, picture.pixels.len()), (size.0, size.1, size.0 * size.1), "wanted a {w} by {h} window at {percent}% on a {pixels}x display drawn {} by {} device pixels", size.0, size.1);
    }
}
