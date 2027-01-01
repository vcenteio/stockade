//! Which step of the project's `STEPS.md` each agent is in.
//!
//! An agent works on one task at a time. A task owns a copy of the steps, so changing them
//! for one task touches neither the project's file nor other tasks.

pub(crate) mod file;
mod store;
pub(crate) mod task;

use std::collections::HashMap;
use std::path::PathBuf;

use crate::api::schema::AgentSessionInfo;
use store::Store;
use task::{StepProgress, Task};

const DATABASE_FILE: &str = "stockade.db";
/// Far more than anyone has open; bounds the work at startup.
const MAX_LOADED_TASKS: u32 = 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StepsError {
    pub(crate) code: &'static str,
    pub(crate) message: String,
}

impl StepsError {
    pub(crate) fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// Who a task belongs to. The agent's conversation when it is known, so that the task follows
/// it to another pane and a new conversation starts without one; otherwise the pane.
pub(crate) fn owner(agent: &str, session: Option<&AgentSessionInfo>, pane_id: &str) -> String {
    match session {
        Some(session) => {
            serde_json::json!(["session", session.agent, session.kind, session.value]).to_string()
        }
        None => {
            let server = crate::session::active_name().unwrap_or_default();
            serde_json::json!(["pane", server, pane_id, agent]).to_string()
        }
    }
}

pub(crate) struct AgentSteps {
    /// Where the database goes; missing in tests, which keep it in memory.
    path: Option<PathBuf>,
    store: Option<Store>,
    /// What the agent panel shows, by owner, so that drawing it never reads the database.
    progress: HashMap<String, StepProgress>,
}

impl AgentSteps {
    /// The user's database. It is only created once an agent uses the steps, and a broken one
    /// disables them without stopping the server.
    pub(crate) fn load() -> Self {
        let mut steps = Self {
            path: (!cfg!(test)).then(|| crate::config::state_dir().join(DATABASE_FILE)),
            store: None,
            progress: HashMap::new(),
        };
        if steps.path.as_ref().is_some_and(|path| path.exists()) {
            if let Err(error) = steps.store() {
                tracing::warn!(error = %error.message, "agent steps are unavailable");
            }
        }
        steps
    }

    pub(crate) fn progress(
        &self,
        agent: &str,
        session: Option<&AgentSessionInfo>,
        pane_id: &str,
    ) -> Option<&StepProgress> {
        if self.progress.is_empty() {
            return None;
        }
        self.progress.get(&owner(agent, session, pane_id))
    }

    pub(crate) fn active(&mut self, owner: &str) -> Result<Option<Task>, StepsError> {
        // Asking about the steps is no reason to create the database.
        if self.store.is_none() && self.path.as_ref().is_some_and(|path| !path.exists()) {
            return Ok(None);
        }
        let task = self.store()?.active(owner)?;
        self.remember(owner, task.as_ref());
        Ok(task)
    }

    /// The owner's tasks that are over, the most recent first.
    pub(crate) fn finished(&mut self, owner: &str, limit: u32) -> Result<Vec<Task>, StepsError> {
        // As in `active`: asking creates nothing.
        if self.store.is_none() && self.path.as_ref().is_some_and(|path| !path.exists()) {
            return Ok(Vec::new());
        }
        self.store()?.finished(owner, limit)
    }

    /// Change the owner's active task; see [`Store::change`]. Returns the last task stored.
    pub(crate) fn change(
        &mut self,
        owner: &str,
        change: impl FnOnce(Option<Task>) -> Result<Vec<Task>, StepsError>,
    ) -> Result<Option<Task>, StepsError> {
        let task = self.store()?.change(owner, change)?.pop();
        self.remember(owner, task.as_ref());
        Ok(task)
    }

    fn remember(&mut self, owner: &str, task: Option<&Task>) {
        match task.and_then(Task::progress) {
            Some(progress) => {
                self.progress.insert(owner.to_owned(), progress);
            }
            None => {
                self.progress.remove(owner);
            }
        }
    }

    fn store(&mut self) -> Result<&mut Store, StepsError> {
        if self.store.is_none() {
            let mut store = match &self.path {
                Some(path) => Store::open(path)?,
                #[cfg(test)]
                None => Store::in_memory(),
                #[cfg(not(test))]
                None => return Err(StepsError::new("steps_unavailable", "no state directory")),
            };
            for (owner, task) in store.all_active(MAX_LOADED_TASKS)? {
                self.remember(&owner, Some(&task));
            }
            self.store = Some(store);
        }
        self.store
            .as_mut()
            .ok_or_else(|| StepsError::new("steps_unavailable", "the database is closed"))
    }
}

/// A new empty directory for one test.
#[cfg(test)]
pub(crate) fn test_dir(name: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir =
        std::env::temp_dir().join(format!("stockade-steps-{name}-{}-{id}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_comes_back_after_a_restart() {
        let dir = test_dir("restart");
        let open = || AgentSteps {
            path: Some(dir.join(DATABASE_FILE)),
            store: None,
            progress: HashMap::new(),
        };
        let mut steps = open();
        assert_eq!(steps.active("me").unwrap(), None);
        assert!(!dir.join(DATABASE_FILE).exists(), "asking creates nothing");
        let owner = owner("claude", None, "w1:p1");
        steps
            .change(&owner, |_| Ok(vec![task::test_task(1)]))
            .unwrap();

        let mut restarted = open();
        restarted.store().unwrap();
        let progress = restarted.progress("claude", None, "w1:p1").unwrap();
        assert_eq!((progress.name.as_str(), progress.total), ("Plan", 4));
        assert_eq!(restarted.progress("codex", None, "w1:p1"), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_conversation_keeps_its_task_in_another_pane() {
        let session = |value: &str| AgentSessionInfo {
            source: "herdr:claude".into(),
            agent: "claude".into(),
            kind: crate::agent_resume::AgentSessionRefKind::Id,
            value: value.into(),
        };
        let first = owner("claude", Some(&session("a")), "w1:p1");
        assert_eq!(first, owner("claude", Some(&session("a")), "w2:p9"));
        assert_ne!(first, owner("claude", Some(&session("b")), "w1:p1"));
        assert_ne!(first, owner("claude", None, "w1:p1"));
    }
}
