use std::path::PathBuf;

use super::responses::{encode_error, encode_success};
use crate::agent_steps::file::{self, StepDefinition};
use crate::agent_steps::task::{StepStatus, Task};
use crate::agent_steps::StepsError;
use crate::api::schema::{
    AgentSessionInfo, ResponseResult, StepInfo, StepInfoStatus, StepsAddParams, StepsHistory,
    StepsHistoryEntry, StepsHistoryParams, StepsInfo, StepsMarkParams, StepsSetParams,
    StepsSkipParams, StepsStartParams, StepsStepTarget, StepsTarget, StepsTask,
};
use crate::app::App;

const DEFAULT_HISTORY: u32 = 5;
/// Requests run on the server's event loop, so one answer stays small.
const MAX_HISTORY: u32 = 50;

/// The pane a request is about, resolved.
struct StepsPane {
    pane_id: String,
    agent: Option<String>,
    session: Option<AgentSessionInfo>,
    cwd: Option<PathBuf>,
}

impl StepsPane {
    fn owner(&self) -> Option<String> {
        let agent = self.agent.as_deref()?;
        Some(crate::agent_steps::owner(
            agent,
            self.session.as_ref(),
            &self.pane_id,
        ))
    }

    /// Who the pane's task belongs to, for requests that need an agent.
    fn agent_owner(&self) -> Result<String, StepsError> {
        self.owner().ok_or_else(|| {
            StepsError::new(
                "agent_not_found",
                format!("pane {} has no agent", self.pane_id),
            )
        })
    }

    fn definitions(&self) -> Result<Option<(PathBuf, Vec<StepDefinition>)>, StepsError> {
        let Some(dir) = self.cwd.as_deref().and_then(file::find) else {
            return Ok(None);
        };
        file::read(&dir)
            .map(Some)
            .map_err(|error| StepsError::new("invalid_steps_file", error))
    }

    /// A task with the project's steps as they are now, not started yet.
    fn new_task(&self) -> Result<Task, StepsError> {
        let Some((path, steps)) = self.definitions()? else {
            let place = self
                .cwd
                .as_deref()
                .map(|cwd| format!(" for {}", cwd.display()))
                .unwrap_or_default();
            return Err(StepsError::new(
                "steps_file_not_found",
                format!("there is no {}{place}", file::STEPS_FILE),
            ));
        };
        Ok(Task::new(
            self.agent.clone().unwrap_or_default(),
            path.display().to_string(),
            steps,
        ))
    }
}

impl App {
    pub(super) fn handle_steps_list(&mut self, id: String, params: StepsTarget) -> String {
        let result = self
            .steps_pane(params.pane_id, params.cwd)
            .and_then(|pane| {
                let task = match pane.owner() {
                    Some(owner) => self.agent_steps.active(&owner)?,
                    None => None,
                };
                if let Some(task) = task {
                    return Ok(task_info(pane.pane_id, &task, crate::time::unix_ms()));
                }
                let (file, steps) = match pane.definitions()? {
                    Some((path, steps)) => (Some(path.display().to_string()), steps),
                    None => (None, Vec::new()),
                };
                Ok(StepsInfo {
                    pane_id: pane.pane_id,
                    file,
                    task: None,
                    steps: steps
                        .into_iter()
                        .map(|step| StepInfo {
                            name: step.name,
                            status: StepInfoStatus::Pending,
                            details: step.details,
                            added: false,
                            reason: None,
                            spent_ms: 0,
                        })
                        .collect(),
                    entered: false,
                })
            });
        respond(id, result)
    }

    pub(super) fn handle_steps_history(
        &mut self,
        id: String,
        params: StepsHistoryParams,
    ) -> String {
        let limit = params.limit.unwrap_or(DEFAULT_HISTORY).min(MAX_HISTORY);
        let result = self.steps_pane(params.pane_id, None).and_then(|pane| {
            let tasks = self.agent_steps.finished(&pane.agent_owner()?, limit)?;
            let now = crate::time::unix_ms();
            Ok(StepsHistory {
                pane_id: pane.pane_id,
                tasks: tasks.iter().map(|task| history_entry(task, now)).collect(),
            })
        });
        match result {
            Ok(history) => encode_success(id, ResponseResult::StepsHistory { history }),
            Err(error) => encode_error(id, error.code, error.message),
        }
    }

    pub(super) fn handle_steps_start(&mut self, id: String, params: StepsStartParams) -> String {
        let StepsStartParams {
            pane_id,
            cwd,
            title,
            replace,
        } = params;
        self.change_steps(id, pane_id, cwd, |pane, active, now| {
            let (old, mut task) = match active {
                Some(task) if task.started_unix_ms.is_none() => (None, task),
                Some(task) if !replace => return Err(task.still_open()),
                old => (old, pane.new_task()?),
            };
            task.begin(title, now);
            let old = old.map(|mut old| {
                old.abandon(now);
                old
            });
            Ok(old.into_iter().chain([task]).collect())
        })
    }

    pub(super) fn handle_steps_set(&mut self, id: String, params: StepsSetParams) -> String {
        self.change_steps(id, params.pane_id, params.cwd, |pane, active, now| {
            let mut task = active.map_or_else(|| pane.new_task(), Ok)?;
            task.go_to(&params.step, now)?;
            Ok(vec![task])
        })
    }

    pub(super) fn handle_steps_skip(&mut self, id: String, params: StepsSkipParams) -> String {
        self.change_steps(id, params.pane_id, params.cwd, |pane, active, now| {
            let steps: Vec<_> = params
                .step
                .iter()
                .chain(&params.steps)
                .map(String::as_str)
                .collect();
            if steps.is_empty() {
                return Err(StepsError::new("invalid_step", "name the steps to skip"));
            }
            let mut task = active.map_or_else(|| pane.new_task(), Ok)?;
            task.skip(&steps, Some(params.reason), now)?;
            Ok(vec![task])
        })
    }

    pub(super) fn handle_steps_mark(&mut self, id: String, params: StepsMarkParams) -> String {
        self.change_steps(id, params.pane_id, params.cwd, |pane, active, _| {
            let steps: Vec<_> = params.steps.iter().map(String::as_str).collect();
            if steps.is_empty() || !params.done {
                return Err(StepsError::new(
                    "invalid_step",
                    "name the steps that are done",
                ));
            }
            let mut task = active.map_or_else(|| pane.new_task(), Ok)?;
            task.mark_done(&steps)?;
            Ok(vec![task])
        })
    }

    pub(super) fn handle_steps_add(&mut self, id: String, params: StepsAddParams) -> String {
        self.change_steps(id, params.pane_id, params.cwd, |pane, active, _| {
            let mut task = active.map_or_else(|| pane.new_task(), Ok)?;
            task.add(
                &params.name,
                params.details.as_deref(),
                params.after.as_deref(),
            )?;
            Ok(vec![task])
        })
    }

    pub(super) fn handle_steps_remove(&mut self, id: String, params: StepsStepTarget) -> String {
        self.change_steps(id, Some(params.pane_id), None, |pane, active, now| {
            let mut task = active.map_or_else(|| pane.new_task(), Ok)?;
            task.remove(&params.step, now)?;
            Ok(vec![task])
        })
    }

    pub(super) fn handle_steps_restore(&mut self, id: String, params: StepsStepTarget) -> String {
        self.change_steps(id, Some(params.pane_id), None, |pane, active, now| {
            let mut task = active.map_or_else(|| pane.new_task(), Ok)?;
            task.restore(&params.step, now)?;
            Ok(vec![task])
        })
    }

    pub(super) fn handle_steps_finish(&mut self, id: String, params: StepsTarget) -> String {
        self.change_steps(id, params.pane_id, params.cwd, |_, active, now| {
            let mut task =
                active.ok_or_else(|| StepsError::new("no_task", "the agent is not on a task"))?;
            task.finish(now)?;
            Ok(vec![task])
        })
    }

    fn change_steps(
        &mut self,
        id: String,
        pane_id: Option<String>,
        cwd: Option<String>,
        change: impl FnOnce(&StepsPane, Option<Task>, u64) -> Result<Vec<Task>, StepsError>,
    ) -> String {
        let result = self.steps_pane(pane_id, cwd).and_then(|pane| {
            let owner = pane.agent_owner()?;
            let now = crate::time::unix_ms();
            let mut before = None;
            let task = self
                .agent_steps
                .change(&owner, |active| {
                    before = active.as_ref().map(|task| (task.id, task.current));
                    change(&pane, active, now)
                })?
                .ok_or_else(|| StepsError::new("no_task", "the agent is not on a task"))?;
            let mut info = task_info(pane.pane_id, &task, now);
            info.entered = task.current.is_some() && before != Some((task.id, task.current));
            Ok(info)
        });
        respond(id, result)
    }

    fn steps_pane(
        &self,
        pane_id: Option<String>,
        cwd: Option<String>,
    ) -> Result<StepsPane, StepsError> {
        let info = self
            .resolve_optional_pane(pane_id.as_deref())
            .and_then(|(ws_idx, pane)| self.pane_metadata(ws_idx, pane))
            .ok_or_else(|| {
                let name = pane_id.as_deref().unwrap_or("with the focus");
                StepsError::new("pane_not_found", format!("pane {name} not found"))
            })?;
        let cwd = cwd
            .map(PathBuf::from)
            .filter(|cwd| cwd.is_absolute())
            .or_else(|| info.foreground_cwd.map(PathBuf::from))
            .or_else(|| info.cwd.map(PathBuf::from));
        Ok(StepsPane {
            pane_id: info.pane_id,
            agent: info.agent,
            session: info.agent_session,
            cwd,
        })
    }
}

fn respond(id: String, result: Result<StepsInfo, StepsError>) -> String {
    match result {
        Ok(steps) => encode_success(id, ResponseResult::Steps { steps }),
        Err(error) => encode_error(id, error.code, error.message),
    }
}

fn task_info(pane_id: String, task: &Task, now: u64) -> StepsInfo {
    StepsInfo {
        pane_id,
        file: Some(task.file.clone()),
        task: Some(task_summary(task)),
        steps: task_steps(task, now),
        entered: false,
    }
}

/// A task that is over, without the instructions of its steps.
fn history_entry(task: &Task, now: u64) -> StepsHistoryEntry {
    let mut steps = task_steps(task, now);
    for step in &mut steps {
        step.details.clear();
    }
    StepsHistoryEntry {
        task: task_summary(task),
        file: task.file.clone(),
        steps,
    }
}

fn task_summary(task: &Task) -> StepsTask {
    StepsTask {
        id: task.id.unwrap_or_default(),
        title: task.title.clone(),
        started_unix_ms: task.started_unix_ms,
        finished_unix_ms: task.finished_unix_ms,
        abandoned: task.abandoned,
    }
}

fn task_steps(task: &Task, now: u64) -> Vec<StepInfo> {
    let current = task.current_index();
    task.steps
        .iter()
        .enumerate()
        .map(|(index, step)| StepInfo {
            name: step.name.clone(),
            status: match step.status {
                _ if step.removed => StepInfoStatus::Removed,
                _ if current == Some(index) => StepInfoStatus::Current,
                StepStatus::Pending => StepInfoStatus::Pending,
                StepStatus::Done => StepInfoStatus::Done,
                StepStatus::Skipped => StepInfoStatus::Skipped,
            },
            details: step.details.clone(),
            added: step.added,
            reason: step.note.clone(),
            spent_ms: task.spent_ms(step, now),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::*;
    use crate::config::Config;
    use crate::detect::{Agent, AgentState};
    use crate::workspace::Workspace;

    struct Fixture {
        app: App,
        pane_id: String,
        repo: PathBuf,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.repo);
        }
    }

    impl Fixture {
        /// A pane without an agent, in a checkout without steps.
        fn new() -> Self {
            let (_api_tx, api_rx) = tokio::sync::mpsc::unbounded_channel();
            let mut app = App::new(
                &Config::default(),
                crate::app::AppPolicy::TEST,
                None,
                api_rx,
                crate::api::EventHub::default(),
            );
            app.state.workspaces = vec![Workspace::test_new("steps")];
            app.state.ensure_test_terminals();
            let pane = app.state.workspaces[0].tabs[0].root_pane;
            let pane_id = app.public_pane_id(0, pane).unwrap();
            let repo = crate::agent_steps::test_dir("api");
            std::fs::create_dir(repo.join(".git")).unwrap();
            Self { app, pane_id, repo }
        }

        fn with_agent() -> Self {
            let mut fixture = Self::new();
            let (_, pane_id) = fixture.app.parse_pane_id(&fixture.pane_id).unwrap();
            fixture
                .app
                .handle_internal_event(crate::events::AppEvent::StateChanged {
                    pane_id,
                    agent: Some(Agent::Claude),
                    state: AgentState::Working,
                    visible_blocker: false,
                    visible_working: true,
                    process_exited: false,
                    observed_at: std::time::Instant::now(),
                });
            fixture
        }

        fn write(&self, steps: &str) {
            std::fs::write(self.repo.join("STEPS.md"), steps).unwrap();
        }

        /// The steps as "status name", or the error code.
        fn call(&mut self, method: &str, params: Value) -> Result<Vec<String>, String> {
            let response = self.respond(method, params);
            if let Some(code) = response["error"]["code"].as_str() {
                return Err(code.to_owned());
            }
            let steps = response["result"]["steps"]["steps"].as_array().unwrap();
            Ok(steps
                .iter()
                .map(|step| {
                    let text = |key: &str| step[key].as_str().unwrap().to_owned();
                    format!("{} {}", text("status"), text("name"))
                })
                .collect())
        }

        fn respond(&mut self, method: &str, params: Value) -> Value {
            let mut request = json!({"id": "t", "method": method, "params": params});
            request["params"]["pane_id"] = json!(self.pane_id);
            request["params"]["cwd"] = json!(self.repo);
            let response = self
                .app
                .handle_api_request(serde_json::from_value(request).unwrap());
            serde_json::from_str(&response).unwrap()
        }

        fn shown(&self) -> Option<String> {
            let step = self.app.collect_agent_infos().remove(0).step?;
            Some(format!("{}/{} {}", step.position, step.total, step.name))
        }
    }

    #[test]
    fn an_agent_follows_the_steps_of_its_project() {
        let mut fixture = Fixture::with_agent();
        fixture.write("## Plan\n## Code\n## Tests\n");
        assert_eq!(
            fixture.call("steps.list", json!({})).unwrap(),
            ["pending Plan", "pending Code", "pending Tests"]
        );
        assert_eq!(fixture.shown(), None, "looking does not start a task");

        fixture
            .call("steps.start", json!({"title": "Fix it"}))
            .unwrap();
        assert_eq!(fixture.shown().unwrap(), "1/3 Plan");
        fixture.call("steps.set", json!({"step": "code"})).unwrap();
        fixture.call("steps.add", json!({"name": "Bench"})).unwrap();
        assert_eq!(fixture.shown().unwrap(), "2/4 Code");
        fixture
            .call(
                "steps.skip",
                json!({"step": "Bench", "reason": "no hot path"}),
            )
            .unwrap();

        assert_eq!(
            fixture.call("steps.skip", json!({"reason": "none named"})),
            Err("invalid_step".into())
        );

        // The task has its own copy: the file may change meanwhile.
        fixture.write("## Other\n");
        assert_eq!(
            fixture.call("steps.set", json!({"step": "Tests"})).unwrap(),
            ["done Plan", "done Code", "skipped Bench", "current Tests"]
        );
        fixture.call("steps.finish", json!({})).unwrap();
        assert_eq!(fixture.shown(), None);
        assert_eq!(
            fixture.call("steps.list", json!({})).unwrap(),
            ["pending Other"]
        );
    }

    #[test]
    fn a_response_says_when_the_agent_got_to_another_step() {
        let mut fixture = Fixture::with_agent();
        fixture.write("## Plan\n## Code\n## Tests\n## Docs\n");
        for (method, params, entered) in [
            ("steps.start", json!({}), true),
            ("steps.list", json!({}), false),
            ("steps.set", json!({"step": "Plan"}), false),
            ("steps.set", json!({"step": "Code"}), true),
            ("steps.skip", json!({"step": "Tests", "reason": "x"}), false),
            ("steps.skip", json!({"step": "Code", "reason": "x"}), true),
            ("steps.add", json!({"name": "Bench"}), false),
            (
                "steps.mark",
                json!({"steps": ["Tests"], "done": true}),
                false,
            ),
            ("steps.skip", json!({"step": "Bench", "reason": "x"}), false),
            ("steps.finish", json!({}), false),
        ] {
            let response = fixture.respond(method, params.clone());
            let steps = &response["result"]["steps"];
            assert!(steps.is_object(), "{response}");
            assert_eq!(steps["entered"] == true, entered, "{method} {params}");
        }
    }

    #[test]
    fn the_user_changes_the_list_before_and_during_the_task() {
        let mut fixture = Fixture::with_agent();
        fixture.write("## Plan\n## Code\n## Docs\n");
        fixture
            .call("steps.add", json!({"name": "Bench", "after": "Code"}))
            .unwrap();
        fixture
            .call("steps.remove", json!({"step": "Plan"}))
            .unwrap();
        assert_eq!(fixture.shown(), None, "the agent has not started");
        assert_eq!(
            fixture
                .call("steps.start", json!({"title": "Fix"}))
                .unwrap(),
            [
                "removed Plan",
                "current Code",
                "pending Bench",
                "pending Docs"
            ]
        );
        assert_eq!(fixture.shown().unwrap(), "1/3 Code");
        fixture
            .call("steps.restore", json!({"step": "Plan"}))
            .unwrap();
        assert_eq!(fixture.shown().unwrap(), "2/4 Code");
        // Another task only takes its place on request, and starts from the file again.
        assert_eq!(
            fixture.call("steps.start", json!({"title": "Next"})),
            Err("task_open".into())
        );
        assert_eq!(fixture.shown().unwrap(), "2/4 Code");
        assert_eq!(
            fixture
                .call("steps.start", json!({"replace": true}))
                .unwrap(),
            ["current Plan", "pending Code", "pending Docs"]
        );
    }

    #[test]
    fn finished_and_abandoned_tasks_can_be_read_back() {
        let mut fixture = Fixture::with_agent();
        fixture.write("## Plan\nThink.\n## Code\n");
        let history = |fixture: &mut Fixture, params: Value| {
            fixture.respond("steps.history", params)["result"]["history"]["tasks"].clone()
        };
        assert_eq!(history(&mut fixture, json!({})), json!([]));

        fixture
            .call("steps.start", json!({"title": "Dropped"}))
            .unwrap();
        fixture
            .call("steps.start", json!({"title": "Kept", "replace": true}))
            .unwrap();
        fixture
            .call("steps.skip", json!({"step": "Code", "reason": "no code"}))
            .unwrap();
        fixture.call("steps.finish", json!({})).unwrap();

        let tasks = history(&mut fixture, json!({}));
        let kept = &tasks[0];
        assert_eq!(kept["task"]["title"], "Kept");
        assert_eq!(kept["task"]["abandoned"], Value::Null);
        assert_eq!(kept["steps"][0]["status"], "done");
        assert_eq!(kept["steps"][0]["details"], Value::Null);
        assert_eq!(kept["steps"][1]["reason"], "no code");
        let dropped = &tasks[1];
        assert_eq!(dropped["task"]["abandoned"], true);
        assert_eq!(dropped["steps"][0]["status"], "pending");
        assert_eq!(history(&mut fixture, json!({"limit": 1})), json!([kept]));
    }

    #[test]
    fn another_conversation_in_the_pane_starts_without_a_task() {
        let mut fixture = Fixture::with_agent();
        fixture.write("## Plan\n");
        let (ws, pane) = fixture.app.parse_pane_id(&fixture.pane_id).unwrap();
        let terminal = fixture.app.state.workspaces[ws]
            .pane_state(pane)
            .unwrap()
            .attached_terminal_id
            .clone();
        let talk = |fixture: &mut Fixture, id: &str| {
            let session = crate::agent_resume::PersistedAgentSession {
                source: "herdr:claude".into(),
                agent: "claude".into(),
                session_ref: crate::agent_resume::AgentSessionRef::id(id).unwrap(),
            };
            let terminal = fixture.app.state.terminals.get_mut(&terminal).unwrap();
            terminal.set_persisted_agent_session(session);
        };
        talk(&mut fixture, "first");
        fixture.call("steps.start", json!({})).unwrap();
        talk(&mut fixture, "second");
        assert_eq!(fixture.shown(), None);
        assert_eq!(
            fixture.call("steps.finish", json!({})),
            Err("no_task".into())
        );
        talk(&mut fixture, "first");
        assert_eq!(fixture.shown().unwrap(), "1/1 Plan");
    }

    #[test]
    fn projects_without_steps_and_panes_without_agents_are_told_apart() {
        let mut fixture = Fixture::with_agent();
        assert_eq!(
            fixture.call("steps.list", json!({})),
            Ok(Vec::<String>::new())
        );
        assert_eq!(
            fixture.call("steps.start", json!({})),
            Err("steps_file_not_found".into())
        );
        fixture.write("no headings");
        assert_eq!(
            fixture.call("steps.list", json!({})),
            Err("invalid_steps_file".into())
        );

        let mut empty = Fixture::new();
        empty.write("## Plan\n");
        assert_eq!(
            empty.call("steps.list", json!({})).unwrap(),
            ["pending Plan"]
        );
        assert_eq!(
            empty.call("steps.set", json!({"step": "Plan"})),
            Err("agent_not_found".into())
        );
    }
}
