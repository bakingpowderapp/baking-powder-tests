use bp::draw::Rect;
use bp::face::{Face, Faced, H, View, W};
use bp::fx::params::Freak;
use bp::fx::{Kind, Params, Slot};
use bp::project::DEFAULT_BPM;
use support::SAMPLE_RATE;

const OVERSAMPLE: (&str, &str) = ("MASTER", "OVERSAMPLE");
const CELLS: usize = 512;
const PAGES: usize = 16;
const SAMPLES_A_PASS: usize = 2;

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
