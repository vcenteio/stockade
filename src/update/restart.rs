//! The offer to stop running servers once a compatible new binary is installed.

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::Path;

#[cfg(not(windows))]
pub(super) fn offer_to_stop_kept_servers(
    mut decisions: Vec<super::RunningServerUpdateDecision>,
    release: &super::ReleaseInfo,
) -> Vec<super::RunningServerUpdateDecision> {
    if !io::stdin().is_terminal() {
        return decisions;
    }
    for decision in &mut decisions {
        let plan = &decision.plan;
        if decision.action != super::RunningServerUpdateAction::None || plan.requires_server_restart
        {
            continue;
        }
        let agents = running_agents(plan.socket_path())
            .unwrap_or_else(|_| "agents it could not list".to_string());
        eprintln!();
        eprintln!(
            "{} {} still runs v{}, with {agents}.",
            plan.target_noun(),
            plan.label(),
            super::version_label(plan.server.version.as_deref()),
        );
        eprintln!("stopping it closes its panes: running commands end and unsent text is lost.");
        let question = format!("stop it now to finish the update to {}?", release.label());
        // A prompt that cannot be answered leaves the server alone.
        if ask(&question, &mut io::stdin().lock(), &mut io::stderr()).unwrap_or(false) {
            decision.action = super::RunningServerUpdateAction::StopOldServer;
        }
    }
    decisions
}

#[cfg(not(windows))]
fn ask(question: &str, input: &mut impl BufRead, output: &mut impl Write) -> io::Result<bool> {
    loop {
        write!(output, "{question} [y/N] ")?;
        output.flush()?;
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            return Ok(false);
        }
        if let Some(answer) = super::parse_stop_old_servers_after_update_response(&line, false) {
            return Ok(answer);
        }
        writeln!(output, "please answer y or n")?;
    }
}

#[cfg(not(windows))]
fn running_agents(socket_path: &Path) -> Result<String, String> {
    let response = super::server_update_request_at(
        socket_path,
        super::SERVER_STOP_RESPONSE_TIMEOUT,
        "update:agent:list",
        crate::api::schema::Method::AgentList(crate::api::schema::EmptyParams::default()),
        "agent list",
    )?;
    let agents = response["result"]["agents"]
        .as_array()
        .ok_or("agent list response has no agents")?;
    Ok(describe_agents(agents))
}

#[cfg(not(windows))]
fn describe_agents(agents: &[serde_json::Value]) -> String {
    let (mut working, mut waiting, mut blocked) = (0, 0, 0);
    for agent in agents {
        match agent["agent_status"].as_str() {
            _ if agent["waiting"] == true => waiting += 1,
            Some("working") => working += 1,
            Some("blocked") => blocked += 1,
            _ => {}
        }
    }
    let total = match agents.len() {
        0 => return "no agents".to_string(),
        1 => "1 agent".to_string(),
        count => format!("{count} agents"),
    };
    let busy: Vec<String> = [
        (working, "working"),
        (waiting, "waiting for jobs"),
        (blocked, "waiting for you"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, state)| format!("{count} {state}"))
    .collect();
    if busy.is_empty() {
        format!("{total}, none working")
    } else {
        format!("{total} ({})", busy.join(", "))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_question_defaults_to_no_and_repeats_unclear_answers() {
        for (input, expected) in [
            ("", false),
            ("\n", false),
            ("no\n", false),
            ("y\n", true),
            ("later\nyes\n", true),
        ] {
            let mut output = Vec::new();
            assert_eq!(
                ask("stop?", &mut input.as_bytes(), &mut output).unwrap(),
                expected,
                "{input:?}"
            );
        }
    }

    #[test]
    fn agents_are_counted_by_what_a_restart_would_interrupt() {
        let agents = [
            serde_json::json!({"agent_status": "working"}),
            serde_json::json!({"agent_status": "working", "waiting": true}),
            serde_json::json!({"agent_status": "blocked"}),
            serde_json::json!({"agent_status": "idle"}),
        ];
        assert_eq!(
            describe_agents(&agents),
            "4 agents (1 working, 1 waiting for jobs, 1 waiting for you)"
        );
        assert_eq!(describe_agents(&agents[3..]), "1 agent, none working");
        assert_eq!(describe_agents(&[]), "no agents");
    }
}
