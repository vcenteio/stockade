use serde::{Deserialize, Serialize};

use crate::cli::pane::bindings::text;
use crate::cli::projection::{boolean, optional_text, Field, Input};

fn pane() -> Field<Option<String>> {
    Field::new(None).input(
        Input::value("pane", "ID", |slot, value| {
            *slot = Some(crate::cli::normalize_pane_id(value));
            Ok(())
        })
        .help("Pane of the agent (default: the pane this runs in)"),
    )
}

/// Filled in by the CLI from its own directory; not an option.
fn cwd() -> Field<Option<String>> {
    Field::new(None)
}

fn step() -> Field<String> {
    Field::new(String::new()).input(
        Input::positional("step", 0, |slot, value| {
            *slot = value.to_owned();
            Ok(())
        })
        .value_name("STEP"),
    )
}

crate::cli::projection::cli_params! {
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
    pub struct StepsTarget => StepsTargetProjection {
        /// The focused pane when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub pane_id: Option<String> => pane(),
        /// Where to look for the project's STEPS.md. The pane's directory when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cwd: Option<String> => cwd(),
    }
}

crate::cli::projection::cli_params! {
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
    pub struct StepsStartParams => StepsStartProjection {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub pane_id: Option<String> => pane(),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cwd: Option<String> => cwd(),
        /// What the task is about.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub title: Option<String> => Field::new(None).input(optional_text("title", "TEXT")),
        /// Give up the task that is still open. Without it, an open task refuses a new one.
        #[serde(default, skip_serializing_if = "super::is_false")]
        pub replace: bool => Field::new(false).input(
            boolean("replace", true).help("Give up the task that is still open")
        ),
    }
}

crate::cli::projection::cli_params! {
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
    pub struct StepsSetParams => StepsSetProjection {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub pane_id: Option<String> => pane(),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cwd: Option<String> => cwd(),
        /// Name of the step, or its position in the list.
        pub step: String => step(),
    }
}

crate::cli::projection::cli_params! {
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
    pub struct StepsSkipParams => StepsSkipProjection {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub pane_id: Option<String> => pane(),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cwd: Option<String> => cwd(),
        /// Name of the step, or its position in the list.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub step: Option<String> => Field::new(None::<String>),
        /// Several steps to skip for the same reason: all of them, or none if one is refused.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub steps: Vec<String> => Field::new(Vec::new()).input(
            Input::positional("steps", 0, |slot: &mut Vec<String>, value| {
                slot.push(value.to_owned());
                Ok(())
            })
            .value_name("STEP")
            // Otherwise the options after the names would be read as names.
            .configure(|argument| argument.num_args(1..).allow_hyphen_values(false))
        ),
        /// Why the task does not need them.
        pub reason: String => Field::new(String::new()).input(text("reason", "TEXT").required()),
    }
}

crate::cli::projection::cli_params! {
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
    pub struct StepsMarkParams => StepsMarkProjection {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub pane_id: Option<String> => pane(),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cwd: Option<String> => cwd(),
        /// Names or positions of the steps: all of them are marked, or none if one is refused.
        pub steps: Vec<String> => Field::new(Vec::new()).input(
            Input::positional("steps", 0, |slot: &mut Vec<String>, value| {
                slot.push(value.to_owned());
                Ok(())
            })
            .value_name("STEP")
            // Otherwise the options after the names would be read as names.
            .configure(|argument| argument.num_args(1..).allow_hyphen_values(false))
        ),
        /// Must be true: the steps were done. It is the only mark there is.
        pub done: bool => Field::new(false).input(
            boolean("done", true)
                .help("Mark the steps as done")
                .configure(|argument| argument.required(true))
        ),
    }
}

crate::cli::projection::cli_params! {
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
    pub struct StepsAddParams => StepsAddProjection {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub pane_id: Option<String> => pane(),
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub cwd: Option<String> => cwd(),
        pub name: String => Field::new(String::new()).input(
            Input::positional("name", 0, |slot, value| {
                *slot = value.to_owned();
                Ok(())
            })
            .value_name("NAME")
        ),
        /// What to do in the step.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub details: Option<String> => Field::new(None).input(optional_text("details", "TEXT")),
        /// The step it comes after. The current one when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub after: Option<String> => Field::new(None).input(optional_text("after", "STEP")),
    }
}

crate::cli::projection::cli_params! {
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
    pub struct StepsHistoryParams => StepsHistoryProjection {
        /// The focused pane when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub pane_id: Option<String> => pane(),
        /// How many tasks to return, the most recent first: 5 when omitted, 50 at most.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub limit: Option<u32> => Field::new(None).input(
            Input::value("limit", "N", |slot: &mut Option<u32>, value| {
                *slot = Some(crate::cli::parse_u32_flag("--limit", value)?);
                Ok(())
            })
            .help("How many tasks to show (default: 5)")
        ),
    }
}

/// The tasks an agent finished or gave up in its conversation, the most recent first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StepsHistory {
    pub pane_id: String,
    pub tasks: Vec<StepsHistoryEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StepsHistoryEntry {
    pub task: StepsTask,
    /// The STEPS.md the steps came from.
    pub file: String,
    /// Without their details.
    pub steps: Vec<StepInfo>,
}

/// A step of the agent's task, for changes only the user makes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StepsStepTarget {
    pub pane_id: String,
    pub step: String,
}

/// The task an agent is on and its steps. Without a task, the steps a new one would get.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StepsInfo {
    pub pane_id: String,
    /// The STEPS.md the steps come from; absent when the project has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<StepsTask>,
    pub steps: Vec<StepInfo>,
    /// This request put the agent in its current step, so it has yet to read the details.
    #[serde(default, skip_serializing_if = "super::is_false")]
    pub entered: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StepsTask {
    pub id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Absent while the agent has not started on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_unix_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_unix_ms: Option<u64>,
    /// Another task took its place before it was done.
    #[serde(default, skip_serializing_if = "super::is_false")]
    pub abandoned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct StepInfo {
    pub name: String,
    pub status: StepInfoStatus,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub details: String,
    /// Only this task has the step; STEPS.md does not.
    #[serde(default, skip_serializing_if = "super::is_false")]
    pub added: bool,
    /// Why the step was skipped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Time spent in the step so far.
    #[serde(default)]
    pub spent_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StepInfoStatus {
    Pending,
    Current,
    Done,
    Skipped,
    /// The user took the step out of this task.
    Removed,
    /// A status this version does not know.
    #[serde(other)]
    Unknown,
}

/// The step an agent is in, for lists of agents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AgentStep {
    pub name: String,
    pub position: u32,
    pub total: u32,
}
