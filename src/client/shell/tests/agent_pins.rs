use super::agent_scope::{default_config, listed};
use super::agent_sections::{click, every_state, panel, state, urgency_config};
use super::*;

/// Right-click the listed agent and choose the only item of its menu.
fn toggle_pin(state: &mut ClientShellState, pane_id: &str) {
    listed(state);
    let rect = state
        .hits
        .agents
        .iter()
        .find(|(_, listed)| listed == pane_id)
        .map(|(rect, _)| *rect)
        .expect("listed agent");
    click(state, MouseButton::Right, rect.x + 1, rect.y);
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::ContextMenu(_))
    ));
    state.activate_context_menu_item(0, &mut ClientShellInput::default());
}

/// `every_state` with a pane behind each agent.
fn with_panes() -> ClientShellSnapshot {
    let mut projected = every_state();
    let pane = projected.panes[0].clone();
    for agent in &projected.agents {
        let mut pane = pane.clone();
        pane.pane_id = agent.pane_id.clone();
        projected.panes.push(pane);
    }
    projected
}

#[test]
fn pinned_agents_come_first_in_the_order_they_were_pinned() {
    let mut state = state(with_panes(), urgency_config());
    toggle_pin(&mut state, "working");
    toggle_pin(&mut state, "blocked");
    assert_eq!(
        listed(&mut state),
        ["working", "blocked", "done", "waiting"]
    );
    let rows = panel(&mut state);
    assert!(rows[0].contains("pinned") && rows[0].ends_with(" 2"));
    assert!(!rows.iter().any(|row| row.contains("needs you")));

    toggle_pin(&mut state, "working");
    assert_eq!(listed(&mut state)[0], "blocked");
}

#[test]
fn pins_also_lead_the_other_orders() {
    let mut state = state(with_panes(), default_config());
    toggle_pin(&mut state, "blocked");
    assert_eq!(listed(&mut state)[..2], ["blocked", "idle_1"]);
    let rows = panel(&mut state);
    assert!(rows[0].contains("pinned"));
    assert!(rows
        .iter()
        .any(|row| row.contains("others") && row.ends_with(" 5")));
}

#[test]
fn a_pinned_idle_agent_is_not_hidden() {
    let mut state = state(with_panes(), urgency_config());
    state.toggle_agent_pin(
        ClientEndpointId::Local,
        "idle_2".into(),
        &mut ClientShellInput::default(),
    );
    assert_eq!(listed(&mut state)[0], "idle_2");
}

#[test]
fn pins_are_saved_and_closed_panes_are_forgotten() {
    let path = std::env::temp_dir().join(format!(
        "stockade-agent-pins-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos()
    ));
    let configured = || urgency_config().with_preferences_path(path.clone());
    let mut first = state(with_panes(), configured());
    toggle_pin(&mut first, "done");

    let mut without_done = with_panes();
    without_done.panes.retain(|pane| pane.pane_id != "done");
    without_done.agents.retain(|agent| agent.pane_id != "done");
    let mut second = state(with_panes(), configured());
    assert_eq!(listed(&mut second)[0], "done");
    second.set_snapshot(Box::new(without_done));
    toggle_pin(&mut second, "working");

    let third = ClientShellState::new(configured());
    let pinned = third
        .config
        .agent_pins
        .iter()
        .map(|pin| pin.pane_id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(pinned, ["working"]);
    std::fs::remove_file(path).expect("remove preferences");
}

#[test]
fn the_pin_key_uses_the_focused_agent() {
    let mut projected = with_panes();
    projected.focused_pane_id = Some("done".into());
    let mut state = state(projected, urgency_config());
    let key = crate::input::KeybindMatch::Action(crate::input::KeybindAction::ToggleAgentPin);
    state.record_binding(key.clone(), &mut ClientShellInput::default());
    assert_eq!(listed(&mut state)[0], "done");
    state.record_binding(key, &mut ClientShellInput::default());
    assert!(state.config.agent_pins.is_empty());
}
