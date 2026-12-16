use bp::app::App;
use bp::json::{self, Json};
use bp::project::{Clip, Project, TICKS_PER_BAR, TICKS_PER_BEAT};
use support::{CHORD, HEIGHT, WIDTH, call};

const WRITTEN: [(&str, i32); 3] = [("Verse", 0), ("Fill", 4), ("Echo", 0)];
const KEPT: [&str; 2] = ["Verse", "Fill"];
const DROPPED: &str = "dropped clip 2, as clip 0 holds beat 0 first";

fn one_track() -> Project {
    let mut project = Project::new();
    project.tracks.truncate(1);
    project
}

fn clip_names(app: &mut App) -> Vec<String> {
    let reply = call(app, "read", r#"{"path":"tracks/0/clips"}"#);
    assert!(!reply.failed, "wanted the clips read back, got {}", reply.text);
    let clips = json::parse(&reply.text).unwrap_or_else(|| panic!("wanted the clips read back as JSON, got {}", reply.text));
    clips.as_array().unwrap_or(&[]).iter().map(|clip| String::from(clip.get("name").and_then(Json::as_str).unwrap_or_default())).collect()
}

#[test]
fn a_track_keeps_the_first_of_two_clips_at_one_start_from_a_song_file_and_from_an_agents_write_which_names_the_one_dropped() {
    let mut song = one_track();
    song.tracks[0].clips = WRITTEN.iter().map(|(name, beat)| Clip::chord(beat * TICKS_PER_BEAT, String::from(*name), &CHORD)).collect();
    let file = song.to_json().write();
    let read = Project::from_json(&json::parse(&file).expect("wanted the song file to parse")).expect("wanted the song file to read");
    let labels: Vec<&str> = read.tracks[0].clips.iter().map(|clip| clip.label.as_str()).collect();
    assert_eq!(labels, KEPT, "wanted a song file holding Verse and Echo at beat 0 and Fill at beat 4 to read back with Verse, written first at beat 0, and Fill alone");
    let text = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false}}", one_track().to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
    app.draw(WIDTH, HEIGHT);
    app.take_requests();
    let clips: Vec<String> = WRITTEN.iter().map(|(name, beat)| format!(r#"{{"startBeat":{beat},"lengthBeats":{},"name":"{name}"}}"#, TICKS_PER_BAR / TICKS_PER_BEAT)).collect();
    let written = call(&mut app, "write", &format!(r#"{{"path":"tracks/0/clips","value":[{}]}}"#, clips.join(",")));
    assert!(!written.failed, "wanted the three clips written, got {}", written.text);
    assert!(written.text.contains(DROPPED), "wanted the reply to name Echo, written third at beat 0, as dropped for Verse, got {}", written.text);
    assert_eq!(clip_names(&mut app), KEPT, "wanted the write to keep Verse, written first at beat 0, and Fill, and drop Echo");
}
