use super::agent_scope::{agent, default_config, focuses_a_pane, listed, state as new_state};
use super::*;
use crate::config::AgentPanelSortConfig;

pub(super) fn urgency_config() -> ClientShellConfig {
    let mut config = default_config();
    config.agent_panel_sort = AgentPanelSortConfig::Urgency;
    config
}

/// One agent per section and a second idle one, in the opposite order.
pub(super) fn every_state() -> ClientShellSnapshot {
    let mut projected = snapshot();
    projected.workspaces[0].label = "alpha".into();
    let mut agents = Vec::new();
    for (pane_id, status) in [
        ("idle_1", AgentStatus::Idle),
        ("idle_2", AgentStatus::Idle),
        ("waiting", AgentStatus::Working),
        ("working", AgentStatus::Working),
        ("done", AgentStatus::Done),
        ("blocked", AgentStatus::Blocked),
    ] {
        let mut entry = agent(pane_id, "ws_1");
        entry.agent_status = status;
        if status == AgentStatus::Done {
            entry.state_change_seq = 2;
        }
        if pane_id == "waiting" {
            entry.background_jobs.running = 2;
            entry.background_jobs.waiting = true;
        }
        agents.push(entry);
    }
    projected.agents = agents;
    projected
}

/// Agents only count as done when the client saw them work first.
pub(super) fn state(projected: ClientShellSnapshot, config: ClientShellConfig) -> ClientShellState {
    let mut earlier = projected.clone();
    for agent in &mut earlier.agents {
        if agent.agent_status == AgentStatus::Done {
            agent.agent_status = AgentStatus::Working;
            agent.state_change_seq = 1;
        }
    }
    let mut state = new_state(earlier, config);
    state.set_snapshot(Box::new(projected));
    state
}

/// Text of the agent panel, one string per row and without the sidebar border.
pub(super) fn panel(state: &mut ClientShellState) -> Vec<String> {
    let frame = state.compose(106, 60).expect("frame").frame;
    let body = state.hits.agent_body;
    (body.y..body.bottom())
        .map(|y| {
            let start = usize::from(y) * usize::from(frame.width) + usize::from(body.x);
            frame.cells[start..start + usize::from(body.width)]
                .iter()
                .map(|cell| cell.symbol.as_str())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        // The last row holds the button that collapses the sidebar.
        .filter(|row| !row.is_empty() && row.trim() != "«")
        .collect()
}

pub(super) fn click(state: &mut ClientShellState, button: MouseButton, x: u16, y: u16) {
    state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(button),
        column: x,
        row: y,
        modifiers: KeyModifiers::empty(),
    })]);
}

#[test]
fn sections_follow_urgency_and_count_their_agents() {
    let mut state = state(every_state(), urgency_config());
    assert_eq!(
        listed(&mut state),
        ["blocked", "done", "working", "waiting"]
    );
    let words = panel(&mut state)
        .iter()
        .map(|row| row.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>();
    assert_eq!(
        words,
        [
            "needs you 1",
            "● alpha",
            "blocked",
            "done 1",
            "● alpha",
            "done",
            "working 1",
            "● alpha working",
            "waiting 1",
            "◔ alpha 2 jobs",
            "▸ idle 2",
        ]
    );
}

#[test]
fn other_orders_have_no_headers() {
    let mut state = state(every_state(), default_config());
    assert_eq!(listed(&mut state).len(), 6);
    assert!(!panel(&mut state)
        .iter()
        .any(|row| row.contains("needs you")));
}

#[test]
fn idle_agents_open_with_a_click_and_the_agent_keys_follow() {
    let fifth = crate::input::KeybindMatch::Action(crate::input::KeybindAction::FocusAgent(4));
    let mut state = state(every_state(), urgency_config());
    listed(&mut state);
    let mut collapsed = ClientShellInput::default();
    state.record_binding(fifth.clone(), &mut collapsed);
    assert!(!focuses_a_pane(&collapsed));

    let toggle = state.hits.idle_agents_toggle;
    assert!(toggle.width > 0);
    click(&mut state, MouseButton::Left, toggle.x + 1, toggle.y);
    assert_eq!(listed(&mut state).len(), 6);
    let mut expanded = ClientShellInput::default();
    state.record_binding(fifth, &mut expanded);
    assert!(focuses_a_pane(&expanded));
}

#[test]
fn the_focused_idle_agent_stays_listed() {
    let mut projected = every_state();
    projected.agents[1].focused = true;
    let mut state = state(projected, urgency_config());
    assert_eq!(
        listed(&mut state).last().map(String::as_str),
        Some("idle_2")
    );
    assert!(panel(&mut state).iter().any(|row| row.ends_with(" 2")));
}

#[test]
fn clicking_the_order_goes_through_all_three() {
    let mut state = state(every_state(), default_config());
    for expected in [
        AgentPanelSortConfig::Priority,
        AgentPanelSortConfig::Urgency,
        AgentPanelSortConfig::Spaces,
    ] {
        listed(&mut state);
        let toggle = state.hits.agent_sort_toggle;
        click(&mut state, MouseButton::Left, toggle.x, toggle.y);
        assert_eq!(state.config.agent_panel_sort, expected);
    }
}

#[test]
fn a_single_line_keeps_the_age_when_the_name_is_long() {
    let mut projected = every_state();
    projected.workspaces[0].label = "a-rather-long-space-name".into();
    projected.agents.retain(|agent| agent.pane_id == "working");
    projected.agents[0].state_changed_unix_ms = Some(crate::time::unix_ms() - 4 * 60_000 - 1_000);
    let mut state = state(projected, urgency_config());
    let row = panel(&mut state)[1].clone();
    assert!(row.ends_with(" 4m"), "{row:?}");
    assert!(!row.contains("working"), "{row:?}");
}

#[test]
fn the_collapsed_sidebar_counts_the_idle_agents_it_leaves_out() {
    let mut state = state(every_state(), urgency_config());
    state.sidebar_collapsed = true;
    assert_eq!(listed(&mut state).len(), 4);
    let toggle = state.hits.idle_agents_toggle;
    click(&mut state, MouseButton::Left, toggle.x, toggle.y);
    assert_eq!(listed(&mut state).len(), 6);
}

#[test]
fn an_api_view_has_no_sections() {
    let mut projected = every_state();
    projected.agent_view_label = Some("review".into());
    projected.agent_order = vec!["idle_1".into(), "blocked".into()];
    let mut state = state(projected, urgency_config());
    assert_eq!(listed(&mut state), ["idle_1", "blocked"]);
    assert!(!panel(&mut state)
        .iter()
        .any(|row| row.contains("needs you")));
}

#[test]
fn agents_of_a_disconnected_machine_go_last_and_out_of_the_other_counts() {
    let mut state = state(every_state(), urgency_config());
    let profile = crate::client::endpoint::SavedSshEndpoint {
        id: crate::client::endpoint::ProfileId::parse("a".repeat(32)).expect("profile id"),
        label: "Build".into(),
        target: "dev@build".into(),
        session: "agents".into(),
        enabled: true,
    };
    let remote_id = ClientEndpointId::Ssh(profile.id.clone());
    state.set_endpoint_catalog(&[profile]);
    state.set_endpoint_status(&remote_id, ClientEndpointStatus::Online);
    let mut remote = every_state();
    remote.boot_id = "remote-boot".into();
    state.set_endpoint_snapshot(&remote_id, Box::new(remote));
    assert!(panel(&mut state)[0].ends_with(" 2"));

    state.set_endpoint_status(&remote_id, ClientEndpointStatus::Reconnecting);
    let rows = panel(&mut state);
    assert!(rows[0].contains("needs you") && rows[0].ends_with(" 1"));
    assert!(rows
        .iter()
        .any(|row| row.contains("offline") && row.ends_with(" 6")));
}

/// The space row that shows the state of `projected`'s only space.
fn space_icon(projected: ClientShellSnapshot) -> String {
    let mut state = state(projected, default_config());
    let frame = state.compose(106, 60).expect("frame").frame;
    let rect = state.hits.workspaces[0].rect;
    let start = usize::from(rect.y) * usize::from(frame.width) + usize::from(rect.x);
    frame.cells[start..start + usize::from(rect.width)]
        .iter()
        .map(|cell| cell.symbol.as_str())
        .collect()
}

#[test]
fn a_space_waits_only_when_none_of_its_agents_is_busy() {
    let mut projected = every_state();
    projected.workspaces[0].agent_status = AgentStatus::Working;
    assert!(space_icon(projected.clone()).contains('●'));
    projected
        .agents
        .retain(|agent| agent.pane_id == "waiting" || agent.pane_id == "idle_1");
    assert!(space_icon(projected).contains('◔'));
}
