use super::agent_sections::{every_state, panel, state, urgency_config};
use super::*;

fn with_step(name: &str) -> ClientShellSnapshot {
    let mut projected = every_state();
    for agent in &mut projected.agents {
        agent.step = Some(crate::protocol::ClientShellStep {
            name: name.into(),
            position: 3,
            total: 5,
        });
    }
    projected
}

fn words(projected: ClientShellSnapshot, config: ClientShellConfig) -> Vec<String> {
    panel(&mut state(projected, config))
        .iter()
        .map(|row| row.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

#[test]
fn the_step_takes_the_place_of_the_agent_name() {
    let rows = words(with_step("Tests"), urgency_config());
    // Two lines for agents that need attention, one for the others.
    assert_eq!(rows[1..3], ["● alpha", "3/5 Tests"]);
    assert!(rows.contains(&"● alpha 3/5 Tests".into()), "{rows:?}");
    assert!(rows.contains(&"◔ alpha 3/5 Tests".into()), "{rows:?}");
    assert!(!rows.iter().any(|row| row.contains("blocked")), "{rows:?}");
}

#[test]
fn a_long_step_name_never_hides_the_position() {
    let rows = words(
        with_step("Update the documentation of every module"),
        urgency_config(),
    );
    assert!(rows[2].starts_with("3/5 Update the"), "{rows:?}");
    assert!(rows.contains(&"● alpha 3/5".into()), "{rows:?}");
}

#[test]
fn custom_rows_without_the_step_keep_the_agent_name() {
    let mut config = urgency_config();
    config.agents.rows = vec![
        vec![
            crate::config::AgentSidebarToken::StateIcon,
            crate::config::AgentSidebarToken::Workspace,
        ],
        vec![crate::config::AgentSidebarToken::Agent],
    ];
    let rows = words(with_step("Tests"), config);
    assert_eq!(rows[2], "blocked");
    assert!(!rows.iter().any(|row| row.contains("3/5")), "{rows:?}");
}
