use bp::app::App;
use bp::project::{Project, Track};
use support::{call, fixed_ids};

const UNHEARD: &str = "Kept, but not heard:";
const LEFT_DIVISION: &str = "tracks/0/rack/2/leftDivision: the row's face hides it as the row stands; tracks/0/rack/2/leftSync true shows it";
const ARP_GATE: &str = "tracks/0/rack/0/arp/gate: the row's face hides it as the row stands; tracks/0/rack/0/arp/on true shows it";
const STEPPED_ARP: &str = r#"{"path":"tracks/0/rack/0/arp","value":{"on":true,"stepMode":true,"sync":true}}"#;
const NO_MIDI_ROW: &str = "the rack written has no midi row, so the track's own stays at 0";

fn opened() -> App {
    let mut project = Project::new();
    project.tracks.clear();
    project.add_track_outside(0, Track { name: String::from("A"), ..Track::blank() });
    let text = format!("{{\"project\":{},\"keyboard\":false,\"palette\":false}}", fixed_ids(project).to_json().write());
    let mut app = App::new();
    assert!(app.resume(&text), "wanted the session to resume");
    app.take_requests();
    app
}

fn written(app: &mut App, args: &str) -> String {
    let reply = call(app, "write", args);
    assert!(!reply.failed, "wanted {args} taken, got {}", reply.text);
    reply.text
}

fn previewed(args: &str) -> String {
    args.replacen('{', r#"{"preview":true,"#, 1)
}

fn unheard(reply: &str) -> Vec<&str> {
    reply.lines().skip_while(|line| *line != UNHEARD).skip(1).take_while(|line| line.starts_with(' ')).map(str::trim).collect()
}

fn told_in_both(app: &mut App, args: &str) -> [String; 2] {
    [written(app, &previewed(args)), written(app, args)]
}

#[test]
fn a_row_added_by_kind_alone_lists_none_of_the_keys_its_face_hides_at_their_defaults() {
    for args in [
        r#"{"path":"tracks/0/rack/end","insert":{"kind":"delay"}}"#,
        r#"{"path":"tracks/0/rack/2","value":{"kind":"delay"}}"#,
        r#"{"path":"tracks/0/rack/end","value":{"kind":"compressor"}}"#,
        r#"{"path":"tracks/0/rack/2","insert":{"kind":"volume-lfo"}}"#,
        r#"{"path":"tracks/0/rack/2","value":{"kind":"utility"}}"#,
    ] {
        let mut app = opened();
        for reply in told_in_both(&mut app, args) {
            assert!(unheard(&reply).is_empty(), "wanted {args} to name no key under {UNHEARD}, the agent having sent none but kind, got {reply}");
        }
    }
}

#[test]
fn a_delay_inserted_alone_into_a_band_lists_none_of_the_keys_its_face_hides() {
    let mut app = opened();
    written(&mut app, r#"{"path":"tracks/0/rack/2","value":{"kind":"parallel","bandCount":2}}"#);
    let args = r#"{"path":"tracks/0/rack/2/bands/0","insert":{"kind":"delay"}}"#;
    for reply in told_in_both(&mut app, args) {
        assert!(reply.contains("in tracks/0/rack/2/bands/0"), "wanted the delay inserted in band 0, got {reply}");
        assert!(unheard(&reply).is_empty(), "wanted a delay inserted alone into a band to name no key under {UNHEARD}, got {reply}");
    }
}

#[test]
fn a_rack_or_track_written_without_its_midi_row_lists_none_of_the_kept_rows_hidden_keys() {
    for args in [r#"{"path":"tracks/0/rack","value":[{"kind":"core"}]}"#, r#"{"path":"tracks/0","value":{"name":"A","rack":[{"kind":"core"}]}}"#] {
        let mut app = opened();
        written(&mut app, STEPPED_ARP);
        for reply in told_in_both(&mut app, args) {
            assert!(reply.contains(NO_MIDI_ROW), "wanted {args} to keep the track's own midi row, got {reply}");
            assert!(unheard(&reply).is_empty(), "wanted {args} to name none of the kept midi row's arp keys, its style, gate and timeMs hidden in stepMode with sync on, got {reply}");
        }
    }
    let mut app = opened();
    let reply = written(&mut app, r#"{"edits":[{"path":"tracks/0/rack/0/arp/gate","value":0.5},{"path":"tracks/0/rack","value":[{"kind":"core"}]}]}"#);
    assert_eq!(unheard(&reply), [ARP_GATE], "wanted the arp gate an earlier edit wrote still named as hidden, the arp being off, after a rack written without its midi row kept that row, got {reply}");
}

#[test]
fn a_key_the_agent_sends_that_the_face_hides_is_listed_alone() {
    for args in [r#"{"path":"tracks/0/rack/2","value":{"kind":"delay","leftDivision":"1/8"}}"#, r#"{"path":"tracks/0/rack/end","insert":{"kind":"delay","leftDivision":"1/8"}}"#] {
        let mut app = opened();
        for reply in told_in_both(&mut app, args) {
            assert_eq!(unheard(&reply), [LEFT_DIVISION], "wanted {args} to name leftDivision alone, the one hidden key it sent, got {reply}");
        }
    }
}
