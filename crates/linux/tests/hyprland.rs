#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::collections::HashMap;

use hop_linux::hyprland::{
    Hyprland, Place, Returned, bring_forward, go_back, remember_unless_ours, where_focus_is,
};
use hop_policy::MachineName;

const TERMINAL: &str = "0x55fbf27eb520";
const VIEWER_PID: u32 = 4242;

const ACTIVE_TERMINAL: &str = r#"{"address":"0x55fbf27eb520","mapped":true,"hidden":false,"at":[0,0],"size":[2560,1440],"workspace":{"id":3,"name":"3"},"floating":false,"monitor":0,"class":"Alacritty","title":"shell","pid":934899,"xwayland":false,"pinned":false,"fullscreen":0}"#;
const ACTIVE_VIEWER: &str = r#"{"address":"0x55fbf2800000","workspace":{"id":-1337,"name":"name:screen-hop"},"class":"screen-hop","title":"screen-hop mac-mini","pid":4242,"fullscreen":2}"#;
const WORKSPACE_THREE: &str = r#"{"id":3,"name":"3","monitor":"DP-3","monitorID":0,"windows":1,"hasfullscreen":false,"lastwindow":"0x55fbf27eb520","ispersistent":false}"#;
const CLIENTS_WITH_TERMINAL: &str = r#"[{"address":"0x55fbf27eb520","workspace":{"id":3,"name":"3"},"pid":934899},{"address":"0x55fbf2800000","workspace":{"id":-1337,"name":"name:screen-hop"},"pid":4242}]"#;
const CLIENTS_WITHOUT_TERMINAL: &str = r#"[{"address":"0x55fbf2800000","workspace":{"id":-1337,"name":"name:screen-hop"},"pid":4242}]"#;

struct Recorded {
    answers: HashMap<String, String>,
    lua_works: bool,
    asked: RefCell<Vec<String>>,
}

impl Recorded {
    fn new(answers: &[(&str, &str)]) -> Recorded {
        Recorded {
            answers: answers
                .iter()
                .map(|(command, answer)| ((*command).to_owned(), (*answer).to_owned()))
                .collect(),
            lua_works: true,
            asked: RefCell::new(vec![]),
        }
    }

    fn legacy_only(self) -> Recorded {
        Recorded {
            lua_works: false,
            ..self
        }
    }

    fn dispatched(&self) -> Vec<String> {
        self.asked
            .borrow()
            .iter()
            .filter(|command| command.starts_with("dispatch"))
            .cloned()
            .collect()
    }
}

impl Hyprland for Recorded {
    fn ask(&self, command: &str) -> std::io::Result<String> {
        self.asked.borrow_mut().push(command.to_owned());
        let lua = command.starts_with("dispatch hl.");
        let answer = match (command.starts_with("dispatch"), lua, self.lua_works) {
            (true, true, false) => "error: hl.dispatch is not available".to_owned(),
            (true, false, true) => "error: expected a dispatcher".to_owned(),
            (true, _, _) => "ok".to_owned(),
            (false, _, _) => self.answers.get(command).cloned().unwrap_or_default(),
        };
        Ok(answer)
    }
}

fn terminal_on_three() -> Place {
    Place {
        window: Some(TERMINAL.to_owned()),
        window_pid: Some(934_899),
        workspace: Some(3),
    }
}

#[test]
fn the_place_in_front_is_the_active_window_and_workspace() {
    let hyprland = Recorded::new(&[
        ("j/activewindow", ACTIVE_TERMINAL),
        ("j/activeworkspace", WORKSPACE_THREE),
    ]);
    assert_eq!(where_focus_is(&hyprland), terminal_on_three());
}

#[test]
fn showing_again_from_the_viewer_keeps_the_place_from_before() {
    let hyprland = Recorded::new(&[
        ("j/activewindow", ACTIVE_VIEWER),
        (
            "j/activeworkspace",
            r#"{"id":-1337,"name":"name:screen-hop"}"#,
        ),
    ]);
    let kept = remember_unless_ours(&hyprland, VIEWER_PID, Some(terminal_on_three()));
    assert_eq!(kept, Some(terminal_on_three()));
}

#[test]
fn back_focuses_the_terminal_that_was_in_front() {
    let hyprland = Recorded::new(&[("j/clients", CLIENTS_WITH_TERMINAL)]);
    assert_eq!(go_back(&hyprland, &terminal_on_three()), Returned::Window);
    assert_eq!(
        hyprland.dispatched(),
        vec![format!(
            "dispatch hl.dsp.focus({{ window = \"address:{TERMINAL}\" }})"
        )]
    );
}

#[test]
fn back_falls_back_to_the_workspace_when_the_window_is_gone() {
    let hyprland = Recorded::new(&[("j/clients", CLIENTS_WITHOUT_TERMINAL)]);
    assert_eq!(
        go_back(&hyprland, &terminal_on_three()),
        Returned::Workspace
    );
    assert_eq!(
        hyprland.dispatched(),
        vec!["dispatch hl.dsp.focus({ workspace = \"3\" })".to_owned()]
    );
}

#[test]
fn back_with_nothing_remembered_goes_nowhere() {
    let hyprland = Recorded::new(&[("j/clients", CLIENTS_WITH_TERMINAL)]);
    assert_eq!(go_back(&hyprland, &Place::default()), Returned::Nowhere);
    assert!(hyprland.dispatched().is_empty());
}

#[test]
fn a_hyprland_without_lua_dispatch_gets_the_classic_dispatchers() {
    let hyprland = Recorded::new(&[("j/clients", CLIENTS_WITH_TERMINAL)]).legacy_only();
    assert_eq!(go_back(&hyprland, &terminal_on_three()), Returned::Window);
    assert_eq!(
        hyprland.dispatched().last().cloned(),
        Some(format!("dispatch focuswindow address:{TERMINAL}"))
    );
}

#[test]
fn the_viewer_comes_forward_on_its_own_workspace() {
    let hyprland = Recorded::new(&[]);
    let peer = MachineName::parse("mac-mini").unwrap();
    assert!(bring_forward(&hyprland, &peer, true));
    assert_eq!(
        hyprland.dispatched(),
        vec![
            "dispatch hl.dsp.focus({ workspace = \"name:screen-hop\" })".to_owned(),
            "dispatch hl.dsp.focus({ window = \"title:^screen-hop mac-mini$\" })".to_owned(),
        ]
    );
}
