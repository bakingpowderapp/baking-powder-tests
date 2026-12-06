use crate::{centre, clip_block, painted};
use bp::app::{App, Event, Request};
use bp::draw::{DrawList, Fill, Rect, Tone};
use bp::face::{CELL, FRAME, PITCH};
use bp::font;
use bp::json::{self, Json};
use bp::keyboard::Key;
use bp::project::{Note, Project};
use bp::theory::{Root, flat_spelled};
use std::collections::HashSet;

pub const KEYS: i32 = 2 * PITCH;
pub const GUTTER: i32 = 20;
pub const LOW: u8 = 12;
pub const TOP: u8 = 107;
const WIDEST_CELLS: i32 = 8;
const BAR_BEATS: f32 = 4.0;

pub struct Rolled {
    pub app: App,
    session: Json,
}

pub fn name(pitch: u8) -> String {
    flat_spelled(&format!("{}{}", Root::ALL[usize::from(pitch % 12)].name(), i32::from(pitch / 12) - 1))
}

pub fn written(fills: &[Fill], text: &str, tone: Tone) -> Vec<Rect> {
    let mut list = DrawList::new();
    list.text(0, 0, text, tone, 1);
    let glyphs: Vec<Rect> = list.fills().iter().map(|fill| fill.rect).collect();
    let Some(first) = glyphs.first().copied() else {
        return Vec::new();
    };
    let inked: HashSet<(i32, i32, i32, i32)> = fills.iter().filter(|fill| fill.tone == tone).map(|fill| (fill.rect.x, fill.rect.y, fill.rect.w, fill.rect.h)).collect();
    let runs: Vec<Rect> = fills.iter().filter(|fill| fill.tone == tone && fill.rect.h == 1).map(|fill| fill.rect).collect();
    let lone = |rect: Rect| [Rect::new(rect.x - font::ADVANCE, rect.y, font::ADVANCE, rect.h), Rect::new(rect.x + rect.w, rect.y, font::ADVANCE, rect.h)].iter().all(|side| !runs.iter().any(|run| run.overlaps(*side)));
    let mut found: Vec<Rect> = inked
        .iter()
        .filter(|&&(_, _, w, h)| (w, h) == (first.w, first.h))
        .map(|&(x, y, _, _)| (x - first.x, y - first.y))
        .filter(|&(dx, dy)| glyphs.iter().all(|glyph| inked.contains(&(glyph.x + dx, glyph.y + dy, glyph.w, glyph.h))))
        .map(|(x, y)| Rect::new(x, y, font::width(text, 1), font::GLYPH_H))
        .filter(|&rect| lone(rect))
        .collect();
    found.sort_by_key(|rect| (rect.y, rect.x));
    found.dedup();
    found
}

fn tall_lines(fills: &[Fill]) -> Vec<Rect> {
    let tallest = fills.iter().filter(|fill| fill.tone == Tone::Ink100 && fill.rect.w == FRAME).map(|fill| fill.rect.h).max().expect("wanted the roll's tall lines painted");
    let mut lines: Vec<Rect> = fills.iter().filter(|fill| fill.tone == Tone::Ink100 && fill.rect.w == FRAME && fill.rect.h == tallest).map(|fill| fill.rect).collect();
    lines.sort_by_key(|line| line.x);
    lines.dedup();
    lines
}

pub fn corner(fills: &[Fill]) -> (i32, i32) {
    let first = tall_lines(fills)[0];
    (first.x, first.y - PITCH)
}

pub fn rows(fills: &[Fill]) -> Vec<Rect> {
    let (left, _) = corner(fills);
    let lines: Vec<Rect> = fills.iter().filter(|fill| fill.tone == Tone::Ink100 && fill.rect.x == left && fill.rect.h == FRAME && fill.rect.w > WIDEST_CELLS * KEYS).map(|fill| fill.rect).collect();
    let Some(widest) = lines.iter().map(|line| line.w).max() else {
        return Vec::new();
    };
    let mut ys: Vec<i32> = lines.iter().filter(|line| line.w == widest).map(|line| line.y).collect();
    ys.sort_unstable();
    ys.dedup();
    ys.windows(2).map(|pair| Rect::new(left + KEYS + FRAME, pair[0] + FRAME, widest - KEYS - 2 * FRAME, pair[1] - pair[0] - FRAME)).collect()
}

pub fn blocks(fills: &[Fill]) -> Vec<Rect> {
    let bands = rows(fills);
    let mut found: Vec<Rect> = fills
        .iter()
        .filter(|fill| matches!(fill.tone, Tone::Ink100 | Tone::Ink75))
        .map(|fill| fill.rect)
        .filter(|rect| bands.iter().any(|band| rect.y == band.y && rect.h == band.h && rect.x >= band.x && rect.x < band.x + band.w && rect.w > 0))
        .collect();
    found.sort_by_key(|rect| (rect.y, rect.x));
    found.dedup();
    found
}

pub fn beat_x(fills: &[Fill], beat: f32) -> i32 {
    let lines = tall_lines(fills);
    let keys = lines.iter().filter(|line| line.x < lines[0].x + KEYS).count();
    assert!(lines.len() >= keys + 2, "wanted the clip's first two bar lines after the key lines, got lines at {lines:?}");
    let (first, bar) = (lines[keys].x, lines[keys + 1].x);
    first + (beat * (bar - first) as f32 / BAR_BEATS).round() as i32
}

pub fn cell(fills: &[Fill], label: &str) -> Option<(Rect, bool)> {
    let (_, top) = corner(fills);
    let header = |rect: &Rect| rect.y >= top && rect.y + rect.h <= top + CELL;
    let off = written(fills, label, Tone::Ink100).into_iter().filter(header).map(|rect| (rect, false));
    let on = written(fills, label, Tone::Ground).into_iter().filter(header).map(|rect| (rect, true));
    let found: Vec<(Rect, bool)> = off.chain(on).collect();
    assert!(found.len() <= 1, "wanted {label} at most once in the roll's header, found {found:?}");
    found.first().copied()
}

pub fn labels(fills: &[Fill]) -> Vec<(String, i32)> {
    let (left, top) = corner(fills);
    let gutter = Rect::new(left + FRAME, top + PITCH, GUTTER, i32::MAX / 2);
    let mut found: Vec<(String, i32)> = (LOW..=TOP)
        .flat_map(|pitch| {
            let text = name(pitch);
            written(fills, &text, Tone::Ink100).into_iter().filter(|rect| gutter.contains(rect.x, rect.y) && rect.x + rect.w <= gutter.x + gutter.w).map(move |rect| (text.clone(), rect.y + rect.h / 2)).collect::<Vec<_>>()
        })
        .collect();
    found.sort_by_key(|(_, y)| *y);
    found
}

impl Rolled {
    pub fn open(project: &Project) -> Rolled {
        let text = format!("{{\"project\":{},\"palette\":false,\"keyboard\":false}}", project.to_json().write());
        let mut app = App::new();
        assert!(app.resume(&text), "wanted the session to resume");
        let session = json::parse(&text).expect("wanted the session to parse");
        let mut rolled = Rolled { app, session };
        let clip = clip_block(&rolled.fills());
        rolled.press(centre(clip));
        rolled.session();
        rolled
    }

    pub fn fills(&mut self) -> Vec<Fill> {
        painted(&mut self.app)
    }

    pub fn press(&mut self, (x, y): (i32, i32)) {
        self.app.event(Event::Down { x, y, clicks: 1 });
        self.app.event(Event::Up { x, y });
        self.app.event(Event::Leave);
    }

    pub fn drag(&mut self, from: (i32, i32), to: (i32, i32)) {
        self.app.event(Event::Down { x: from.0, y: from.1, clicks: 1 });
        self.app.event(Event::Move { x: (from.0 + to.0) / 2, y: (from.1 + to.1) / 2 });
        self.app.event(Event::Move { x: to.0, y: to.1 });
        self.app.event(Event::Up { x: to.0, y: to.1 });
        self.app.event(Event::Leave);
    }

    pub fn key(&mut self, key: Key, shift: bool, command: bool) {
        self.app.event(Event::Key { key, shift, command, repeat: false });
        self.app.event(Event::KeyUp { key });
    }

    pub fn session(&mut self) -> &Json {
        if let Some(text) = self.app.take_requests().into_iter().rev().find_map(|request| if let Request::Remember { json } = request { Some(json) } else { None }) {
            self.session = json::parse(&text).expect("wanted the remembered session to parse");
        }
        &self.session
    }

    pub fn project(&mut self) -> Project {
        Project::from_json(self.session().get("project").expect("wanted the session to hold the project")).expect("wanted the remembered project to read")
    }

    pub fn notes(&mut self) -> Vec<Note> {
        self.project().tracks[0].clips[0].notes.clone()
    }

    pub fn pitches(&mut self) -> Vec<u8> {
        let mut pitches: Vec<u8> = self.notes().iter().map(|note| note.pitch).collect();
        pitches.sort_unstable();
        pitches
    }

    pub fn cell(&mut self, label: &str) -> Option<(Rect, bool)> {
        cell(&self.fills(), label)
    }

    pub fn toggle(&mut self, label: &str) -> bool {
        let (spot, _) = self.cell(label).unwrap_or_else(|| panic!("wanted {label} in the roll's header"));
        self.press(centre(spot));
        let (_, on) = self.cell(label).unwrap_or_else(|| panic!("wanted {label} in the roll's header after its press"));
        on
    }

    pub fn rows(&mut self) -> Vec<Rect> {
        rows(&self.fills())
    }

    pub fn draw(&mut self, row: Rect, beat: f32) -> Option<u8> {
        let before = self.notes();
        let x = beat_x(&self.fills(), beat);
        self.press((x, row.y + row.h / 2));
        let mut after = self.notes();
        for note in &before {
            if let Some(at) = after.iter().position(|kept| kept == note) {
                after.remove(at);
            }
        }
        match after.as_slice() {
            [] => None,
            [drawn] => Some(drawn.pitch),
            more => panic!("wanted one note drawn, got {more:?}"),
        }
    }

    pub fn drawn_rows(&mut self, beat: f32) -> Vec<u8> {
        let bands = self.rows();
        bands.into_iter().map(|band| self.draw(band, beat).unwrap_or_else(|| panic!("wanted a press on the row at y {} to draw a note", band.y))).collect()
    }
}
