use clap::Command;

use super::projection::{self, Leaf, ParseError};
use crate::api::schema::steps::{
    StepsAddProjection, StepsSetProjection, StepsSkipProjection, StepsStartProjection,
    StepsTargetProjection,
};
use crate::api::schema::{Method, Request};

macro_rules! leaf {
    ($name:literal, $about:literal, $projection:ident, $method:ident) => {
        Leaf {
            name: $name,
            about: $about,
            id: concat!("cli:steps:", $name),
            arguments: $projection::arguments,
            method: |matches| Ok(Method::$method($projection::from_matches(matches)?)),
        }
    };
}

/// Bundled at build time so the printed skill always matches this binary's commands.
pub(super) const SKILL: &str = include_str!("../../skills/stockade-steps/SKILL.md");

const LEAVES: &[Leaf] = &[
    leaf!(
        "list",
        "Show the steps and the one the agent is in",
        StepsTargetProjection,
        StepsList
    ),
    leaf!(
        "start",
        "Start a task with the steps of the project's STEPS.md",
        StepsStartProjection,
        StepsStart
    ),
    leaf!(
        "set",
        "Move to a step, starting a task if there is none",
        StepsSetProjection,
        StepsSet
    ),
    leaf!(
        "skip",
        "Skip steps this task does not need",
        StepsSkipProjection,
        StepsSkip
    ),
    leaf!(
        "add",
        "Add a step to this task only",
        StepsAddProjection,
        StepsAdd
    ),
    leaf!(
        "done",
        "Finish the task, once no other step is pending",
        StepsTargetProjection,
        StepsFinish
    ),
];

pub(crate) fn command() -> Command {
    Command::new("steps")
        .about("Follow the steps of the project's STEPS.md")
        .subcommands(LEAVES.iter().map(Leaf::command))
        .subcommand(Command::new("skill").about("Print the agent skill for these commands"))
}

pub(super) fn run_steps_command(args: &[String]) -> std::io::Result<i32> {
    if args == ["skill"] {
        crate::platform::begin_cli_output();
        print!("{SKILL}");
        return Ok(0);
    }
    let caller = super::target::caller_pane_id();
    let cwd = std::env::current_dir()
        .ok()
        .and_then(|cwd| cwd.into_os_string().into_string().ok());
    super::run_json_request(request(args, caller, cwd))
}

fn request(
    args: &[String],
    caller: Option<String>,
    cwd: Option<String>,
) -> Result<Request, ParseError> {
    let mut request = projection::group_request(command(), LEAVES, args)?;
    let (pane_slot, cwd_slot) = match &mut request.method {
        Method::StepsList(params) | Method::StepsFinish(params) => {
            (&mut params.pane_id, &mut params.cwd)
        }
        Method::StepsStart(params) => (&mut params.pane_id, &mut params.cwd),
        Method::StepsSet(params) => (&mut params.pane_id, &mut params.cwd),
        Method::StepsSkip(params) => {
            // The form that servers from before `steps` existed understand.
            if params.steps.len() == 1 {
                params.step = params.steps.pop();
            }
            (&mut params.pane_id, &mut params.cwd)
        }
        Method::StepsAdd(params) => (&mut params.pane_id, &mut params.cwd),
        _ => return Ok(request),
    };
    // Another pane's agent works in its own directory, not in this one.
    if pane_slot.is_none() {
        let Some(caller) = caller else {
            return Err(ParseError::Usage(
                "--pane is required outside a stockade pane".into(),
            ));
        };
        *pane_slot = Some(super::normalize_pane_id(&caller));
        *cwd_slot = cwd;
    }
    Ok(request)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(args: &[&str], caller: Option<&str>) -> Result<serde_json::Value, String> {
        let args: Vec<_> = args.iter().map(|arg| (*arg).to_owned()).collect();
        match request(&args, caller.map(str::to_owned), Some("/repo".into())) {
            Ok(request) => {
                let request = serde_json::to_value(request).unwrap();
                Ok(serde_json::json!([request["method"], request["params"]]))
            }
            Err(ParseError::Usage(message)) => Err(message),
            Err(ParseError::Clap(error)) => Err(error.to_string()),
            Err(ParseError::Io(error)) => Err(error.to_string()),
        }
    }

    #[test]
    fn commands_default_to_the_pane_and_directory_they_run_in() {
        for (args, expected) in [
            (
                vec!["list"],
                serde_json::json!(["steps.list", {"pane_id": "w1:p1", "cwd": "/repo"}]),
            ),
            (
                vec!["start", "--title", "Fix", "--replace"],
                serde_json::json!(["steps.start", {"pane_id": "w1:p1", "cwd": "/repo", "title": "Fix", "replace": true}]),
            ),
            (
                vec!["set", "Unit tests"],
                serde_json::json!(["steps.set", {"pane_id": "w1:p1", "cwd": "/repo", "step": "Unit tests"}]),
            ),
            (
                vec!["skip", "Docs", "--reason", "none"],
                serde_json::json!(["steps.skip", {"pane_id": "w1:p1", "cwd": "/repo", "step": "Docs", "reason": "none"}]),
            ),
            (
                vec!["skip", "Docs", "4", "--reason", "none"],
                serde_json::json!(["steps.skip", {"pane_id": "w1:p1", "cwd": "/repo", "steps": ["Docs", "4"], "reason": "none"}]),
            ),
            (
                vec!["add", "Bench", "--after", "Code", "--details", "Run it"],
                serde_json::json!(["steps.add", {"pane_id": "w1:p1", "cwd": "/repo", "name": "Bench", "after": "Code", "details": "Run it"}]),
            ),
            (
                vec!["done", "--pane", "w2:p2"],
                serde_json::json!(["steps.finish", {"pane_id": "w2:p2"}]),
            ),
        ] {
            assert_eq!(params(&args, Some("w1:p1")).unwrap(), expected, "{args:?}");
        }
        command().debug_assert();
    }

    #[test]
    fn a_pane_and_a_reason_to_skip_are_required() {
        assert!(params(&["list"], None).unwrap_err().contains("--pane"));
        assert!(params(&["list", "--pane", "w1:p1"], None).is_ok());
        assert!(params(&["skip", "Docs"], Some("w1:p1"))
            .unwrap_err()
            .contains("--reason"));
    }
}
