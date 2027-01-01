//! The fork's own database. Everything herdr persists stays in its JSON files.
//!
//! All servers of a user share it, so a change reads the task again inside its transaction
//! instead of trusting what this server has in memory.

use std::path::Path;
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};

use super::task::{StepStatus, Task, TaskStep};
use super::StepsError;

/// Requests run on the server's event loop, so another server's write may only hold it briefly.
const BUSY_TIMEOUT: Duration = Duration::from_millis(250);

/// Entry `n` takes the schema from version `n` to `n + 1`. Released entries never change.
const MIGRATIONS: &[&str] = &[
    "
CREATE TABLE task (
    id INTEGER PRIMARY KEY,
    owner TEXT NOT NULL,
    agent TEXT NOT NULL,
    file TEXT NOT NULL,
    title TEXT,
    current_step INTEGER,
    current_since_ms INTEGER,
    started_ms INTEGER NOT NULL,
    finished_ms INTEGER
);
CREATE UNIQUE INDEX task_active ON task (owner) WHERE finished_ms IS NULL;
CREATE TABLE task_step (
    task_id INTEGER NOT NULL REFERENCES task (id) ON DELETE CASCADE,
    id INTEGER NOT NULL,
    position INTEGER NOT NULL,
    name TEXT NOT NULL,
    details TEXT NOT NULL,
    added INTEGER NOT NULL,
    status TEXT NOT NULL,
    note TEXT,
    spent_ms INTEGER NOT NULL,
    PRIMARY KEY (task_id, id)
);
",
    "ALTER TABLE task_step ADD COLUMN removed INTEGER NOT NULL DEFAULT 0;",
    // Tasks given up before this stay recorded as finished: nothing tells them apart.
    "ALTER TABLE task ADD COLUMN abandoned INTEGER NOT NULL DEFAULT 0;",
];

pub(crate) struct Store {
    connection: Connection,
}

impl Store {
    pub(crate) fn open(path: &Path) -> Result<Self, StepsError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|error| unavailable(path, error))?;
        }
        create_private(path).map_err(|error| unavailable(path, error))?;
        Connection::open(path)
            .map_err(StepsError::from)
            .and_then(Self::prepare)
            .map_err(|error| unavailable(path, error.message))
    }

    #[cfg(test)]
    pub(crate) fn in_memory() -> Self {
        Self::prepare(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn prepare(mut connection: Connection) -> Result<Self, StepsError> {
        connection.busy_timeout(BUSY_TIMEOUT)?;
        connection.pragma_update(None, "foreign_keys", true)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: usize =
            transaction.query_row("PRAGMA user_version", [], |row| row.get::<_, u32>(0))? as usize;
        if version > MIGRATIONS.len() {
            return Err(StepsError::new(
                "steps_unavailable",
                "a newer stockade wrote it",
            ));
        }
        for migration in &MIGRATIONS[version..] {
            transaction.execute_batch(migration)?;
        }
        transaction.pragma_update(None, "user_version", MIGRATIONS.len() as u32)?;
        transaction.commit()?;
        Ok(Self { connection })
    }

    pub(crate) fn active(&mut self, owner: &str) -> Result<Option<Task>, StepsError> {
        let transaction = self.connection.transaction()?;
        load_active(&transaction, owner)
    }

    /// The owner's finished and abandoned tasks, the most recent first.
    pub(crate) fn finished(&mut self, owner: &str, limit: u32) -> Result<Vec<Task>, StepsError> {
        let transaction = self.connection.transaction()?;
        let ids = transaction
            .prepare(
                "SELECT id FROM task WHERE owner = ?1 AND finished_ms IS NOT NULL
                 ORDER BY finished_ms DESC, id DESC LIMIT ?2",
            )?
            .query_map(params![owner, limit], |row| row.get::<_, i64>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        ids.into_iter().map(|id| load(&transaction, id)).collect()
    }

    /// Every unfinished task with its owner, the most recent first.
    pub(crate) fn all_active(&mut self, limit: u32) -> Result<Vec<(String, Task)>, StepsError> {
        let transaction = self.connection.transaction()?;
        let owners = transaction
            .prepare("SELECT owner FROM task WHERE finished_ms IS NULL ORDER BY id DESC LIMIT ?1")?
            .query_map([limit], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut tasks = Vec::with_capacity(owners.len());
        for owner in owners {
            if let Some(task) = load_active(&transaction, &owner)? {
                tasks.push((owner, task));
            }
        }
        Ok(tasks)
    }

    /// Replace the owner's active task with what `change` returns, stored in that order: a
    /// finished task has to come before the one that follows it. An error changes nothing.
    pub(crate) fn change(
        &mut self,
        owner: &str,
        change: impl FnOnce(Option<Task>) -> Result<Vec<Task>, StepsError>,
    ) -> Result<Vec<Task>, StepsError> {
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut tasks = change(load_active(&transaction, owner)?)?;
        for task in &mut tasks {
            save(&transaction, owner, task)?;
        }
        transaction.commit()?;
        Ok(tasks)
    }
}

fn load_active(transaction: &Transaction, owner: &str) -> Result<Option<Task>, StepsError> {
    let id = transaction
        .query_row(
            "SELECT id FROM task WHERE owner = ?1 AND finished_ms IS NULL",
            [owner],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    id.map(|id| load(transaction, id)).transpose()
}

fn load(transaction: &Transaction, id: i64) -> Result<Task, StepsError> {
    let mut task = transaction.query_row(
        "SELECT id, agent, file, title, current_step, current_since_ms, started_ms,
         finished_ms, abandoned
         FROM task WHERE id = ?1",
        [id],
        |row| {
            let step: Option<i64> = row.get(4)?;
            let since: Option<i64> = row.get(5)?;
            Ok(Task {
                id: Some(row.get(0)?),
                agent: row.get(1)?,
                file: row.get(2)?,
                title: row.get(3)?,
                steps: Vec::new(),
                current: step.zip(since.map(from_db)),
                // Zero stands for a task that has not started.
                started_unix_ms: Some(from_db(row.get(6)?)).filter(|ms| *ms > 0),
                finished_unix_ms: row.get::<_, Option<i64>>(7)?.map(from_db),
                abandoned: row.get(8)?,
            })
        },
    )?;
    task.steps = transaction
        .prepare(
            "SELECT id, name, details, added, status, note, spent_ms, removed
             FROM task_step WHERE task_id = ?1 ORDER BY position",
        )?
        .query_map([task.id], |row| {
            Ok(TaskStep {
                id: row.get(0)?,
                name: row.get(1)?,
                details: row.get(2)?,
                added: row.get(3)?,
                status: status_from_db(&row.get::<_, String>(4)?),
                note: row.get(5)?,
                spent_ms: from_db(row.get(6)?),
                removed: row.get(7)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(task)
}

fn save(transaction: &Transaction, owner: &str, task: &mut Task) -> Result<(), StepsError> {
    let id = match task.id {
        Some(id) => id,
        None => {
            transaction.execute(
                "INSERT INTO task (owner, agent, file, started_ms) VALUES (?1, ?2, ?3, 0)",
                params![owner, task.agent, task.file],
            )?;
            transaction.last_insert_rowid()
        }
    };
    task.id = Some(id);
    transaction.execute(
        "UPDATE task SET current_step = ?2, current_since_ms = ?3, finished_ms = ?4,
         started_ms = ?5, title = ?6, abandoned = ?7 WHERE id = ?1",
        params![
            id,
            task.current.map(|(step, _)| step),
            task.current.map(|(_, since)| to_db(since)),
            task.finished_unix_ms.map(to_db),
            to_db(task.started_unix_ms.unwrap_or(0)),
            task.title,
            task.abandoned,
        ],
    )?;
    transaction.execute("DELETE FROM task_step WHERE task_id = ?1", [id])?;
    let mut insert = transaction.prepare(
        "INSERT INTO task_step (task_id, id, position, name, details, added, status, note, spent_ms, removed)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
    )?;
    for (position, step) in (1_i64..).zip(&task.steps) {
        insert.execute(params![
            id,
            step.id,
            position,
            step.name,
            step.details,
            step.added,
            status_to_db(step.status),
            step.note,
            to_db(step.spent_ms),
            step.removed,
        ])?;
    }
    Ok(())
}

fn status_to_db(status: StepStatus) -> &'static str {
    match status {
        StepStatus::Pending => "pending",
        StepStatus::Done => "done",
        StepStatus::Skipped => "skipped",
    }
}

fn status_from_db(status: &str) -> StepStatus {
    match status {
        "done" => StepStatus::Done,
        "skipped" => StepStatus::Skipped,
        _ => StepStatus::Pending,
    }
}

fn to_db(ms: u64) -> i64 {
    i64::try_from(ms).unwrap_or(i64::MAX)
}

fn from_db(ms: i64) -> u64 {
    u64::try_from(ms).unwrap_or(0)
}

/// Task titles and steps can name private work, so only the user may read them.
fn create_private(path: &Path) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path).map(drop)
}

fn unavailable(path: &Path, error: impl std::fmt::Display) -> StepsError {
    StepsError::new(
        "steps_unavailable",
        format!("cannot use {}: {error}", path.display()),
    )
}

impl From<rusqlite::Error> for StepsError {
    fn from(error: rusqlite::Error) -> Self {
        StepsError::new("steps_unavailable", error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::super::task::test_task;
    use super::*;

    #[test]
    fn a_task_survives_closing_the_database() {
        let dir = super::super::test_dir("store");
        let path = dir.join("state/stockade.db");
        let mut task = test_task(10);
        task.go_to("Code", 20).unwrap();
        task.skip(&["Docs"], Some("none".into()), 30).unwrap();
        task.add("Ship", Some("Tag it."), None).unwrap();
        task.remove("Code", 40).unwrap();
        let saved = Store::open(&path)
            .unwrap()
            .change("me", |_| Ok(vec![task]))
            .unwrap();

        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.active("me").unwrap().as_ref(), saved.first());
        assert_eq!(store.active("other").unwrap(), None);
        assert_eq!(store.all_active(10).unwrap().len(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_new_task_takes_the_place_of_the_active_one() {
        let mut store = Store::in_memory();
        store.change("me", |_| Ok(vec![test_task(1)])).unwrap();
        store
            .change("me", |active| {
                let mut old = active.unwrap();
                old.abandon(2);
                Ok(vec![old, test_task(3)])
            })
            .unwrap();
        assert_eq!(
            store.active("me").unwrap().unwrap().started_unix_ms,
            Some(3)
        );
        let all: u32 = store
            .connection
            .query_row("SELECT count(*) FROM task", [], |row| row.get(0))
            .unwrap();
        assert_eq!(all, 2, "finished tasks stay as history");
        let abandoned: u32 = store
            .connection
            .query_row("SELECT count(*) FROM task WHERE abandoned", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(abandoned, 1, "the replaced task was not finished");
        let old = store.finished("me", 5).unwrap();
        assert_eq!(old.len(), 1);
        assert!(old[0].abandoned);
        assert_eq!(old[0].finished_unix_ms, Some(2));
        assert!(store.finished("other", 5).unwrap().is_empty());
    }

    #[test]
    fn a_rejected_change_leaves_the_task_alone() {
        let mut store = Store::in_memory();
        store.change("me", |_| Ok(vec![test_task(1)])).unwrap();
        let before = store.active("me").unwrap();
        let result = store.change("me", |active| {
            let mut task = active.unwrap();
            task.go_to("Code", 2)?;
            task.go_to("Nowhere", 3)?;
            Ok(vec![task])
        });
        assert_eq!(result.unwrap_err().code, "step_not_found");
        assert_eq!(store.active("me").unwrap(), before);
    }

    #[test]
    fn a_database_from_the_first_version_keeps_its_tasks() {
        let dir = super::super::test_dir("upgrade");
        let path = dir.join("stockade.db");
        let first = Connection::open(&path).unwrap();
        first.execute_batch(MIGRATIONS[0]).unwrap();
        first
            .execute_batch(
                "PRAGMA user_version = 1;
                 INSERT INTO task VALUES (1, 'me', 'claude', 'f', NULL, 1, 5, 5, NULL);
                 INSERT INTO task_step VALUES (1, 1, 1, 'Plan', '', 0, 'pending', NULL, 0);",
            )
            .unwrap();
        drop(first);
        let task = Store::open(&path).unwrap().active("me").unwrap().unwrap();
        assert_eq!(task.progress().unwrap().name, "Plan");
        assert!(!task.steps[0].removed);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_database_from_a_newer_version_is_left_untouched() {
        let dir = super::super::test_dir("newer");
        let path = dir.join("stockade.db");
        let connection = Connection::open(&path).unwrap();
        connection.pragma_update(None, "user_version", 999).unwrap();
        drop(connection);
        let error = Store::open(&path).err().unwrap();
        assert!(error.message.contains("newer stockade"), "{error:?}");
        std::fs::write(&path, "not a database, but long enough to have a header").unwrap();
        assert_eq!(Store::open(&path).err().unwrap().code, "steps_unavailable");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
