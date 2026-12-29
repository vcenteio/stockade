use super::*;
use crate::config::AgentPanelScopeConfig;

pub(super) fn agent(pane_id: &str, workspace_id: &str) -> ClientShellAgent {
    ClientShellAgent {
        pane_id: pane_id.into(),
        workspace_id: workspace_id.into(),
        tab_id: "tab_1".into(),
        name: Some(pane_id.into()),
        display_agent: None,
        agent: Some("pi".into()),
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status: AgentStatus::Idle,
        state_change_seq: 1,
        state_changed_unix_ms: None,
        background_jobs: Default::default(),
        step: None,
        state_labels: Vec::new(),
        tokens: Vec::new(),
        focused: false,
    }
}

/// Two spaces with an agent each; the first is focused.
fn two_spaces() -> ClientShellSnapshot {
    let mut projected = snapshot();
    let mut second = projected.workspaces[0].clone();
    second.workspace_id = "ws_2".into();
    second.number = 2;
    second.focused = false;
    projected.workspaces.push(second);
    projected.agents = vec![agent("pane_1", "ws_1"), agent("pane_2", "ws_2")];
    projected
}

pub(super) fn state(projected: ClientShellSnapshot, config: ClientShellConfig) -> ClientShellState {
    let mut state = ClientShellState::new(config);
    state.set_snapshot(Box::new(projected));
    state.set_pane_surface(surface());
    state
}

pub(super) fn default_config() -> ClientShellConfig {
    ClientShellConfig::from_config(&Config::default())
}

pub(super) fn listed(state: &mut ClientShellState) -> Vec<String> {
    state.compose(106, 60).expect("frame");
    let hits = &state.hits;
    hits.agents
        .iter()
        .map(|(_, pane_id)| pane_id.clone())
        .chain(
            hits.endpoint_agents
                .iter()
                .map(|(_, endpoint, pane_id)| format!("{}/{pane_id}", endpoint.storage_key())),
        )
        .collect()
}

fn toggle(state: &mut ClientShellState) {
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::ToggleAgentPanelScope),
        &mut ClientShellInput::default(),
    );
}

pub(super) fn focuses_a_pane(outcome: &ClientShellInput) -> bool {
    outcome.actions.iter().any(|action| {
        matches!(
            action,
            ClientShellAction::Endpoint { request, .. }
                if matches!(request.method, crate::api::schema::Method::PaneFocus(_))
        )
    })
}

#[test]
fn scope_follows_the_focused_space() {
    let mut state = state(two_spaces(), default_config());
    assert_eq!(listed(&mut state), ["pane_1", "pane_2"]);

    toggle(&mut state);
    assert_eq!(listed(&mut state), ["pane_1"]);

    let mut moved = two_spaces();
    moved.focused_workspace_id = Some("ws_2".into());
    state.set_snapshot(Box::new(moved));
    assert_eq!(listed(&mut state), ["pane_2"]);

    toggle(&mut state);
    assert_eq!(listed(&mut state), ["pane_1", "pane_2"]);
}

#[test]
fn scoped_agent_keys_match_the_listed_agents() {
    let mut state = state(two_spaces(), default_config());
    let second_agent =
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::FocusAgent(1));
    let mut all = ClientShellInput::default();
    state.record_binding(second_agent.clone(), &mut all);
    assert!(focuses_a_pane(&all));

    toggle(&mut state);
    let mut scoped = ClientShellInput::default();
    state.record_binding(second_agent, &mut scoped);
    assert!(!focuses_a_pane(&scoped));
}

#[test]
fn clicking_the_title_toggles_and_remembers_the_scope() {
    let path = std::env::temp_dir().join(format!(
        "stockade-agent-scope-{}-{}.json",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos()
    ));
    let mut state = state(
        two_spaces(),
        default_config().with_preferences_path(path.clone()),
    );
    listed(&mut state);
    let title = state.hits.agent_scope_toggle;
    assert!(title.width > 0);
    assert!(title.right() <= state.hits.agent_sort_toggle.x);
    state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: title.x + 1,
        row: title.y,
        modifiers: KeyModifiers::empty(),
    })]);
    assert_eq!(listed(&mut state), ["pane_1"]);

    let reloaded = ClientShellState::new(default_config().with_preferences_path(path.clone()));
    assert_eq!(
        reloaded.config.agent_panel_scope,
        AgentPanelScopeConfig::Current
    );
    std::fs::remove_file(path).expect("remove preferences");
}

#[test]
fn an_api_view_wins_over_the_panel_scope() {
    let mut projected = two_spaces();
    projected.agent_view_label = Some("review".into());
    projected.agent_order = vec!["pane_2".into()];
    let mut config = default_config();
    config.agent_panel_scope = AgentPanelScopeConfig::Current;
    let mut state = state(projected, config);
    assert_eq!(listed(&mut state), ["pane_2"]);
    assert_eq!(state.hits.agent_scope_toggle, Rect::default());
}

#[test]
fn scope_leaves_out_other_machines_with_the_same_ids() {
    let mut state = state(two_spaces(), default_config());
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
    let mut remote = two_spaces();
    remote.boot_id = "remote-boot".into();
    state.set_endpoint_snapshot(&remote_id, Box::new(remote));
    assert_eq!(listed(&mut state).len(), 4);

    toggle(&mut state);
    let local = ClientEndpointId::Local.storage_key();
    assert_eq!(listed(&mut state), [format!("{local}/pane_1")]);
}

#[test]
fn an_empty_space_says_so() {
    let mut projected = two_spaces();
    projected.agents.remove(0);
    let mut config = default_config();
    config.agent_panel_scope = AgentPanelScopeConfig::Current;
    let mut state = state(projected, config);
    let frame = state.compose(106, 30).expect("frame");
    let text = frame
        .frame
        .cells
        .iter()
        .map(|cell| cell.symbol.as_str())
        .collect::<String>();
    assert!(text.contains("no agents in this space"));
}

#[test]
fn ages_are_drawn_and_schedule_their_next_repaint() {
    let mut projected = two_spaces();
    let now = crate::time::unix_ms();
    projected.agents[0].state_changed_unix_ms = Some(now - 5 * 60_000 - 1_000);
    let mut state = state(projected, default_config());
    let frame = state.compose(106, 30).expect("frame");
    let text = frame
        .frame
        .cells
        .iter()
        .map(|cell| cell.symbol.as_str())
        .collect::<String>();
    assert!(text.contains("pane_1 · 5m"));
    assert!(!state.tick_agent_ages(now + 30_000));
    assert!(state.tick_agent_ages(now + 60_000));
    assert!(!state.tick_agent_ages(now + 60_000));
}

#[test]
fn an_agent_waiting_for_its_jobs_is_drawn_as_waiting() {
    let mut projected = two_spaces();
    projected.agents[0].background_jobs.running = 2;
    projected.agents[0].background_jobs.waiting = true;
    projected.agents[1].background_jobs.running = 1;
    let mut state = state(projected, default_config());
    let frame = state.compose(106, 30).expect("frame");
    let text = frame
        .frame
        .cells
        .iter()
        .map(|cell| cell.symbol.as_str())
        .collect::<String>();
    // The agent and its space; the other agent of the pair has jobs but is not waiting.
    assert_eq!(text.matches('◔').count(), 2);
    assert!(text.contains("pane_1 · 2 jobs"));
    assert!(text.contains("pane_2 · 1 job "));
}
