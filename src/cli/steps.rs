use clap::{Arg, ArgAction, Command};

use super::projection::{self, Leaf, ParseError};
use crate::api::schema::steps::{
    StepsAddProjection, StepsHistoryProjection, StepsMarkProjection, StepsSetProjection,
    StepsSkipProjection, StepsStartProjection, StepsTargetProjection,
};
use crate::api::schema::{Method, Request, StepInfo, StepInfoStatus, StepsInfo};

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
        "history",
        "Show the tasks already finished or given up",
        StepsHistoryProjection,
        StepsHistory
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
        "mark",
        "Record steps that were done without being reported",
        StepsMarkProjection,
        StepsMark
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
        .subcommands(LEAVES.iter().map(|leaf| {
            match leaf.name {
                // Always print JSON.
                "list" | "history" => leaf.command(),
                _ => leaf.command().arg(
                    Arg::new("json")
                        .long("json")
                        .action(ArgAction::SetTrue)
                        .help("Print the whole list as JSON, like `list`"),
                ),
            }
        }))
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
    let request = match request(args, caller, cwd) {
        Ok(request) => request,
        Err(error) => return super::run_json_request(Err(error)),
    };
    let response = super::send_request(&request)?;
    let text = if wants_json(args) {
        None
    } else {
        serde_json::from_value(response["result"]["steps"].clone())
            .ok()
            .and_then(|info| summary(&request.method, &info))
    };
    let Some(text) = text else {
        return super::print_response(&response);
    };
    crate::platform::begin_cli_output();
    println!("{text}");
    Ok(0)
}

fn wants_json(args: &[String]) -> bool {
    projection::parse(command(), args, |matches| {
        Ok(matches.subcommand().is_some_and(|(name, matches)| {
            !matches!(name, "list" | "history") && matches.get_flag("json")
        }))
    })
    .unwrap_or(false)
}

/// What an agent needs to go on after a change, instead of the whole list: the step it is in,
/// with the instructions when it has yet to read them. Nothing for requests that ask for the list.
fn summary(method: &Method, info: &StepsInfo) -> Option<String> {
    let count = |status| {
        let steps = info.steps.iter();
        steps.filter(|step| step.status == status).count()
    };
    let (prefix, details) = match method {
        Method::StepsStart(_) | Method::StepsSet(_) => ("", true),
        Method::StepsSkip(_) => ("Skipped. ", info.entered),
        Method::StepsMark(_) => ("Marked done. ", info.entered),
        Method::StepsAdd(_) => ("Added. ", info.entered),
        Method::StepsFinish(_) => {
            return Some(format!(
                "Task finished: {} done, {} skipped.",
                count(StepInfoStatus::Done),
                count(StepInfoStatus::Skipped)
            ));
        }
        _ => return None,
    };
    let kept: Vec<_> = info
        .steps
        .iter()
        .filter(|step| step.status != StepInfoStatus::Removed)
        .collect();
    let is = |status| move |step: &&&StepInfo| step.status == status;
    let current = kept
        .iter()
        .position(|step| step.status == StepInfoStatus::Current);
    let Some(index) = current else {
        let left = match kept.iter().find(is(StepInfoStatus::Pending)) {
            Some(step) => format!("In no step; \"{}\" is still pending.", step.name),
            None => "No steps left; run `stockade steps done`.".into(),
        };
        return Some(format!("{prefix}{left}"));
    };
    let step = kept[index];
    let place = format!("{prefix}Step {}/{}: {}", index + 1, kept.len(), step.name);
    if !details {
        return Some(place);
    }
    // Steps before this one can be pending too, after going back or when the user adds some.
    let next = kept[index + 1..]
        .iter()
        .chain(&kept[..index])
        .find(is(StepInfoStatus::Pending));
    let next = match next {
        Some(next) => format!("Next: {}", next.name),
        None => "Last step: run `stockade steps done` when it is finished.".into(),
    };
    let details = step.details.trim();
    Some(if details.is_empty() {
        format!("{place}\n{next}")
    } else {
        format!("{place}\n\n{details}\n\n{next}")
    })
}

fn request(
    args: &[String],
    caller: Option<String>,
    cwd: Option<String>,
) -> Result<Request, ParseError> {
    let mut request = projection::group_request(command(), LEAVES, args)?;
    // The history is in the database; no directory matters.
    let mut no_cwd = None;
    let (pane_slot, cwd_slot) = match &mut request.method {
        Method::StepsHistory(params) => (&mut params.pane_id, &mut no_cwd),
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
        Method::StepsMark(params) => (&mut params.pane_id, &mut params.cwd),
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
                vec!["history", "--limit", "2"],
                serde_json::json!(["steps.history", {"pane_id": "w1:p1", "limit": 2}]),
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
                vec!["mark", "Docs", "4", "--done"],
                serde_json::json!(["steps.mark", {"pane_id": "w1:p1", "cwd": "/repo", "steps": ["Docs", "4"], "done": true}]),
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

    fn text(args: &[&str], entered: bool, steps: &[(&str, &str)]) -> Option<String> {
        let args: Vec<_> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let Ok(request) = request(&args, Some("w1:p1".into()), None) else {
            panic!("{args:?} is not a request");
        };
        let steps: Vec<_> = steps
            .iter()
            .map(|(name, status)| {
                serde_json::json!({"name": name, "status": status, "details": format!("Do {name}.")})
            })
            .collect();
        let info = serde_json::json!({"pane_id": "w1:p1", "steps": steps, "entered": entered});
        summary(&request.method, &serde_json::from_value(info).unwrap())
    }

    #[test]
    fn a_new_step_comes_with_its_instructions_and_the_next_one() {
        let steps = [
            ("Plan", "done"),
            ("Idea", "removed"),
            ("Code", "current"),
            ("Tests", "skipped"),
            ("Docs", "pending"),
        ];
        let full = "Step 2/4: Code\n\nDo Code.\n\nNext: Docs";
        assert_eq!(text(&["set", "Code"], true, &steps).unwrap(), full);
        // Entering the same step again is a way to read it again.
        assert_eq!(text(&["set", "Code"], false, &steps).unwrap(), full);
        let skip = ["skip", "Tests", "--reason", "x"];
        assert_eq!(
            text(&skip, true, &steps).unwrap(),
            format!("Skipped. {full}")
        );
        assert_eq!(
            text(&skip, false, &steps).unwrap(),
            "Skipped. Step 2/4: Code"
        );
        assert_eq!(
            text(&["mark", "Tests", "--done"], false, &steps).unwrap(),
            "Marked done. Step 2/4: Code"
        );
        assert_eq!(
            text(&["add", "Docs"], false, &steps).unwrap(),
            "Added. Step 2/4: Code"
        );
        assert_eq!(
            text(&["done"], false, &steps).unwrap(),
            "Task finished: 1 done, 1 skipped."
        );
        assert_eq!(text(&["list"], false, &steps), None);
    }

    #[test]
    fn the_end_of_the_list_says_what_is_left() {
        let skip = ["skip", "Docs", "--reason", "x"];
        let last = text(
            &["set", "Docs"],
            true,
            &[("Plan", "done"), ("Docs", "current")],
        );
        assert!(last
            .unwrap()
            .ends_with("Last step: run `stockade steps done` when it is finished."));
        let earlier = text(
            &["set", "Docs"],
            true,
            &[("Plan", "pending"), ("Docs", "current")],
        );
        assert!(earlier.unwrap().ends_with("Next: Plan"));
        assert_eq!(
            text(&skip, false, &[("Plan", "pending"), ("Docs", "skipped")]).unwrap(),
            "Skipped. In no step; \"Plan\" is still pending."
        );
        assert_eq!(
            text(&skip, false, &[("Plan", "done"), ("Docs", "skipped")]).unwrap(),
            "Skipped. No steps left; run `stockade steps done`."
        );
    }

    #[test]
    fn json_is_a_choice_and_never_a_text() {
        let json = |args: &[&str]| {
            let args: Vec<_> = args.iter().map(|arg| (*arg).to_owned()).collect();
            wants_json(&args)
        };
        assert!(json(&["set", "Code", "--json"]));
        assert!(json(&["skip", "Code", "Docs", "--json", "--reason", "x"]));
        assert!(!json(&["set", "Code"]));
        assert!(!json(&["start", "--title", "--json"]));
        assert!(!json(&["list"]));
        assert!(!json(&["history"]));
    }

    #[test]
    fn a_pane_and_a_reason_to_skip_are_required() {
        assert!(params(&["list"], None).unwrap_err().contains("--pane"));
        assert!(params(&["list", "--pane", "w1:p1"], None).is_ok());
        assert!(params(&["skip", "Docs"], Some("w1:p1"))
            .unwrap_err()
            .contains("--reason"));
        assert!(params(&["mark", "Docs"], Some("w1:p1"))
            .unwrap_err()
            .contains("--done"));
    }
}
