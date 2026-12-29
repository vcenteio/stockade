use std::time::{Duration, Instant};

use super::agent_scope::{agent, default_config};
use super::agent_sections::click;
use super::*;
use crate::api::schema::{Method, ResponseResult, StepsInfo};

fn info(steps: serde_json::Value) -> StepsInfo {
    serde_json::from_value(serde_json::json!({
        "pane_id": "pane_1",
        "file": "/repo/STEPS.md",
        "task": {"id": 1, "title": "Fix login", "started_unix_ms": 1},
        "steps": steps,
    }))
    .unwrap()
}

fn three_steps() -> StepsInfo {
    info(serde_json::json!([
        {"name": "Plan", "status": "done", "spent_ms": 360_000},
        {"name": "Code", "status": "current", "spent_ms": 720_000, "details": "One commit per change."},
        {"name": "Docs", "status": "removed"},
    ]))
}

fn request(actions: &[ClientShellAction]) -> &crate::api::schema::Request {
    let [ClientShellAction::Endpoint { request, .. }] = actions else {
        panic!("expected one request, got {actions:?}");
    };
    request
}

fn answer(state: &mut ClientShellState, id: &str, steps: StepsInfo) {
    let (repaint, _) =
        state.handle_endpoint_result("boot-1", id, Ok(ResponseResult::Steps { steps }));
    assert!(repaint);
}

/// The panel as opened with the key for the agent in the focused pane.
fn open(steps: StepsInfo) -> ClientShellState {
    let mut projected = snapshot();
    let focused = projected.focused_pane_id.clone().unwrap();
    projected.agents = vec![agent(&focused, "ws_1")];
    let mut state = ClientShellState::new(default_config());
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    let mut outcome = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::ShowAgentSteps),
        &mut outcome,
    );
    let request = request(&outcome.actions);
    assert!(matches!(&request.method, Method::StepsList(target)
        if target.pane_id.as_deref() == Some(focused.as_str())));
    answer(&mut state, &request.id.clone(), steps);
    state
}

fn screen(state: &mut ClientShellState) -> String {
    frame_rows(&state.compose(106, 34).expect("frame").frame).join("\n")
}

#[test]
fn the_panel_shows_each_step_and_the_instructions_of_the_selected_one() {
    let mut state = open(three_steps());
    let text = screen(&mut state);
    for expected in [
        "Fix login",
        "✓ Plan",
        "6m",
        "● Code",
        "12m",
        "× Docs",
        "removed",
        "One commit per change.",
        "d remove",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in\n{text}");
    }
    state.handle_input_bytes(b"\x1b[B");
    let text = screen(&mut state);
    assert!(text.contains("No instructions"), "{text}");
    assert!(text.contains("d put back"), "{text}");
}

#[test]
fn the_same_key_removes_a_step_and_puts_it_back() {
    let mut state = open(three_steps());
    let removal = state.handle_input_bytes(b"d");
    let sent = request(&removal.actions);
    assert!(matches!(&sent.method, Method::StepsRemove(target) if target.step == "Code"));
    // Nothing else goes out until the server answers.
    assert!(state.handle_input_bytes(b"d").actions.is_empty());
    answer(&mut state, &sent.id.clone(), three_steps());

    state.handle_input_bytes(b"\x1b[B");
    let restore = state.handle_input_bytes(b"d");
    assert!(
        matches!(&request(&restore.actions).method, Method::StepsRestore(target)
        if target.step == "Docs")
    );
}

#[test]
fn a_new_step_goes_after_the_selected_one() {
    let mut state = open(three_steps());
    screen(&mut state);
    let add = state.hits.overlay_primary;
    click(&mut state, MouseButton::Left, add.x + 1, add.y);
    state.handle_input_bytes(b"\r");
    assert!(screen(&mut state).contains("instructions (optional)"));
    state.handle_input_bytes(b"adq bench\tRun it");
    let sent = state.handle_input_bytes(b"\r");
    let sent = request(&sent.actions);
    let Method::StepsAdd(params) = &sent.method else {
        panic!("expected steps.add, got {:?}", sent.method);
    };
    assert_eq!(params.name, "adq bench");
    assert_eq!(params.details.as_deref(), Some("Run it"));
    assert_eq!(params.after.as_deref(), Some("Code"));

    // A rejected step keeps the form, with the reason.
    let id = sent.id.clone();
    let rejected = ClientShellEndpointError {
        code: Some("step_exists".into()),
        message: "the task already has it".into(),
    };
    state.handle_endpoint_result("boot-1", &id, Err(rejected));
    let text = screen(&mut state);
    assert!(text.contains("already has it") && text.contains("adq bench"));
    assert!(state.visible_endpoint_notice.is_none());

    state.handle_input_bytes(b"\x1b");
    assert!(state.overlay.is_some(), "esc leaves the form first");
    state.handle_input_bytes(b"\x1b");
    assert!(state.overlay.is_none());
}

#[test]
fn an_open_panel_follows_the_agent() {
    let mut state = open(three_steps());
    let mut early = ClientShellInput::default();
    state.tick_steps_panel(Instant::now(), &mut early);
    assert!(early.actions.is_empty());

    let later = Instant::now() + Duration::from_secs(3);
    let mut due = ClientShellInput::default();
    state.tick_steps_panel(later, &mut due);
    let id = request(&due.actions).id.clone();
    let mut again = ClientShellInput::default();
    state.tick_steps_panel(later, &mut again);
    assert!(again.actions.is_empty(), "one question at a time");

    // The selection stays on its step when the list changes around it.
    answer(
        &mut state,
        &id,
        info(serde_json::json!([
            {"name": "Read", "status": "done"},
            {"name": "Plan", "status": "done"},
            {"name": "Code", "status": "done", "details": "One commit per change."},
            {"name": "Docs", "status": "current"},
        ])),
    );
    let text = screen(&mut state);
    assert!(text.contains("● Docs") && text.contains("One commit per change."));
}

#[test]
fn projects_without_steps_offer_nothing_to_change() {
    let mut empty = info(serde_json::json!([]));
    empty.file = None;
    empty.task = None;
    let mut state = open(empty);
    let text = screen(&mut state);
    assert!(text.contains("no STEPS.md"), "{text}");
    assert!(!text.contains("a add"), "{text}");
    assert!(state.handle_input_bytes(b"a").actions.is_empty());
    assert!(state.handle_input_bytes(b"d").actions.is_empty());
}

#[test]
fn a_small_terminal_still_shows_the_list_and_the_buttons() {
    let many: Vec<_> = (1..=20)
        .map(|n| serde_json::json!({"name": format!("Step {n}"), "status": if n == 18 { "current" } else { "pending" }}))
        .collect();
    let mut state = open(info(serde_json::Value::Array(many)));
    for (width, height) in [(60, 16), (40, 10), (20, 6)] {
        state.compose(width, height);
    }
    let text = frame_rows(&state.compose(60, 16).expect("frame").frame).join("\n");
    assert!(
        text.contains("Step 18") && text.contains("esc close"),
        "{text}"
    );
}
