//! One piece of work and its own copy of the project's steps.

use super::file::{clean_details, clean_name, same_name, StepDefinition, MAX_STEPS};
use super::StepsError;

const MAX_NOTE_CHARS: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StepStatus {
    Pending,
    Done,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TaskStep {
    /// Stable within the task, unlike the position.
    pub(crate) id: i64,
    pub(crate) name: String,
    pub(crate) details: String,
    /// Only this task has the step; the project's file does not.
    pub(crate) added: bool,
    pub(crate) status: StepStatus,
    /// Why the step was skipped.
    pub(crate) note: Option<String>,
    /// Time in the step before the current visit.
    pub(crate) spent_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Task {
    /// Missing until the task is stored.
    pub(crate) id: Option<i64>,
    pub(crate) agent: String,
    /// The steps file the list was copied from.
    pub(crate) file: String,
    pub(crate) title: Option<String>,
    pub(crate) steps: Vec<TaskStep>,
    /// Id of the step the agent is in and when it got there.
    pub(crate) current: Option<(i64, u64)>,
    pub(crate) started_unix_ms: u64,
    pub(crate) finished_unix_ms: Option<u64>,
}

/// What the agent panel shows for a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StepProgress {
    pub(crate) name: String,
    pub(crate) position: u32,
    pub(crate) total: u32,
}

impl Task {
    pub(crate) fn new(
        agent: String,
        file: String,
        title: Option<String>,
        definitions: Vec<StepDefinition>,
        now: u64,
    ) -> Self {
        let steps: Vec<_> = (1..)
            .zip(definitions)
            .map(|(id, step)| TaskStep {
                id,
                name: step.name,
                details: step.details,
                added: false,
                status: StepStatus::Pending,
                note: None,
                spent_ms: 0,
            })
            .collect();
        Self {
            id: None,
            agent,
            file,
            title: title
                .map(|title| clean_name(&title))
                .filter(|title| !title.is_empty()),
            current: steps.first().map(|step| (step.id, now)),
            steps,
            started_unix_ms: now,
            finished_unix_ms: None,
        }
    }

    pub(crate) fn progress(&self) -> Option<StepProgress> {
        let index = self.current_index()?;
        Some(StepProgress {
            name: self.steps[index].name.clone(),
            position: u32::try_from(index + 1).unwrap_or(u32::MAX),
            total: u32::try_from(self.steps.len()).unwrap_or(u32::MAX),
        })
    }

    /// Move to `step`. Going forward finishes the current step and skips the pending ones in
    /// between; going back leaves the current one to be done again.
    pub(crate) fn go_to(&mut self, step: &str, now: u64) -> Result<(), StepsError> {
        let target = self.find(step)?;
        if let Some(from) = self.current_index() {
            if from == target {
                return Ok(());
            }
            self.leave_current(now);
            if from < target {
                self.steps[from].status = StepStatus::Done;
                for passed in &mut self.steps[from + 1..target] {
                    if passed.status == StepStatus::Pending {
                        passed.status = StepStatus::Skipped;
                    }
                }
            }
        }
        self.enter(target, now);
        Ok(())
    }

    /// Skip `step`. Skipping the current one moves on to the next that is still pending.
    pub(crate) fn skip(
        &mut self,
        step: &str,
        reason: Option<String>,
        now: u64,
    ) -> Result<(), StepsError> {
        let target = self.find(step)?;
        let was_current = self.current_index() == Some(target);
        if was_current {
            self.leave_current(now);
        }
        self.steps[target].status = StepStatus::Skipped;
        self.steps[target].note = reason
            .map(|reason| {
                clean_details(&reason)
                    .chars()
                    .take(MAX_NOTE_CHARS)
                    .collect::<String>()
            })
            .filter(|reason| !reason.is_empty());
        if was_current {
            let next = (target + 1..self.steps.len())
                .find(|index| self.steps[*index].status == StepStatus::Pending);
            if let Some(next) = next {
                self.enter(next, now);
            }
        }
        Ok(())
    }

    /// Add a step to this task only, after `after` or else after the current step.
    pub(crate) fn add(
        &mut self,
        name: &str,
        details: Option<&str>,
        after: Option<&str>,
    ) -> Result<(), StepsError> {
        let name = clean_name(name);
        if name.is_empty() {
            return Err(StepsError::new("invalid_step", "the step needs a name"));
        }
        if self.steps.iter().any(|step| same_name(&step.name, &name)) {
            return Err(StepsError::new(
                "step_exists",
                format!("the task already has a step \"{name}\""),
            ));
        }
        if self.steps.len() >= MAX_STEPS {
            return Err(StepsError::new(
                "too_many_steps",
                format!("a task can have at most {MAX_STEPS} steps"),
            ));
        }
        let index = match after {
            Some(after) => self.find(after)? + 1,
            None => self
                .current_index()
                .map_or(self.steps.len(), |index| index + 1),
        };
        let id = self.steps.iter().map(|step| step.id).max().unwrap_or(0) + 1;
        self.steps.insert(
            index,
            TaskStep {
                id,
                name,
                details: clean_details(details.unwrap_or_default()),
                added: true,
                status: StepStatus::Pending,
                note: None,
                spent_ms: 0,
            },
        );
        Ok(())
    }

    /// End the task. The current step counts as done; steps never reached stay pending.
    pub(crate) fn finish(&mut self, now: u64) {
        if let Some(index) = self.current_index() {
            self.leave_current(now);
            self.steps[index].status = StepStatus::Done;
        }
        self.finished_unix_ms = Some(now);
    }

    /// End the task because another one takes its place, without claiming the step was done.
    pub(crate) fn abandon(&mut self, now: u64) {
        self.leave_current(now);
        self.finished_unix_ms = Some(now);
    }

    pub(crate) fn current_index(&self) -> Option<usize> {
        let (id, _) = self.current?;
        self.steps.iter().position(|step| step.id == id)
    }

    /// Time in the step so far, counting the visit in progress.
    pub(crate) fn spent_ms(&self, step: &TaskStep, now: u64) -> u64 {
        match self.current {
            Some((id, since)) if id == step.id => {
                step.spent_ms.saturating_add(now.saturating_sub(since))
            }
            _ => step.spent_ms,
        }
    }

    fn enter(&mut self, index: usize, now: u64) {
        let step = &mut self.steps[index];
        step.status = StepStatus::Pending;
        step.note = None;
        self.current = Some((step.id, now));
    }

    fn leave_current(&mut self, now: u64) {
        let Some(index) = self.current_index() else {
            return;
        };
        self.steps[index].spent_ms = self.spent_ms(&self.steps[index], now);
        self.current = None;
    }

    /// A step by name, or by its position in the list.
    fn find(&self, step: &str) -> Result<usize, StepsError> {
        let wanted = clean_name(step);
        let by_name = self
            .steps
            .iter()
            .position(|candidate| same_name(&candidate.name, &wanted));
        let by_position = || {
            let position = wanted.parse::<usize>().ok()?;
            (1..=self.steps.len())
                .contains(&position)
                .then(|| position - 1)
        };
        by_name.or_else(by_position).ok_or_else(|| {
            let names = self
                .steps
                .iter()
                .map(|step| step.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            StepsError::new(
                "step_not_found",
                format!("no step \"{wanted}\"; the steps are: {names}"),
            )
        })
    }
}

#[cfg(test)]
pub(super) fn test_task(now: u64) -> Task {
    let steps = super::file::parse("## Plan\nThink.\n## Code\n## Tests\n## Docs\n").unwrap();
    Task::new("claude".into(), "/repo/STEPS.md".into(), None, steps, now)
}

#[cfg(test)]
mod tests {
    use super::StepStatus::{Done, Pending, Skipped};
    use super::*;

    fn statuses(task: &Task) -> Vec<StepStatus> {
        task.steps.iter().map(|step| step.status).collect()
    }

    fn current(task: &Task) -> Option<String> {
        task.progress()
            .map(|at| format!("{}/{} {}", at.position, at.total, at.name))
    }

    #[test]
    fn moving_forward_finishes_a_step_and_marks_the_ones_passed_over() {
        let mut task = test_task(0);
        assert_eq!(current(&task).unwrap(), "1/4 Plan");
        task.go_to("tests", 5_000).unwrap();
        assert_eq!(statuses(&task), [Done, Skipped, Pending, Pending]);
        assert_eq!(current(&task).unwrap(), "3/4 Tests");
        assert_eq!(task.steps[0].spent_ms, 5_000);
    }

    #[test]
    fn going_back_reopens_the_step_and_adds_to_its_time() {
        let mut task = test_task(0);
        task.go_to("Code", 1_000).unwrap();
        task.go_to("3", 3_000).unwrap();
        task.go_to("Code", 4_000).unwrap();
        assert_eq!(statuses(&task), [Done, Pending, Pending, Pending]);
        assert_eq!(task.spent_ms(&task.steps[1], 4_500), 2_500);
        assert_eq!(task.spent_ms(&task.steps[2], 4_500), 1_000);
        // Reporting the same step again keeps its clock.
        task.go_to("Code", 5_000).unwrap();
        assert_eq!(task.spent_ms(&task.steps[1], 5_000), 3_000);
    }

    #[test]
    fn skipping_the_current_step_moves_to_the_next_pending_one() {
        let mut task = test_task(0);
        task.skip("Code", Some("no code\u{7} here".into()), 0)
            .unwrap();
        assert_eq!(current(&task).unwrap(), "1/4 Plan");
        assert_eq!(task.steps[1].note.as_deref(), Some("no code here"));
        task.skip("Plan", None, 0).unwrap();
        assert_eq!(current(&task).unwrap(), "3/4 Tests");
        task.skip("Tests", None, 0).unwrap();
        task.skip("Docs", None, 0).unwrap();
        assert_eq!(current(&task), None);
        task.go_to("Docs", 0).unwrap();
        assert_eq!(statuses(&task), [Skipped, Skipped, Skipped, Pending]);
    }

    #[test]
    fn added_steps_belong_to_the_task() {
        let mut task = test_task(0);
        task.add("Benchmark", Some("Run it."), None).unwrap();
        task.add("Announce", None, Some("Docs")).unwrap();
        let names: Vec<_> = task.steps.iter().map(|step| step.name.as_str()).collect();
        assert_eq!(
            names,
            ["Plan", "Benchmark", "Code", "Tests", "Docs", "Announce"]
        );
        assert!(task.steps[1].added && !task.steps[2].added);
        assert_eq!(
            task.add("PLAN", None, None).unwrap_err().code,
            "step_exists"
        );
        assert_eq!(task.add(" ", None, None).unwrap_err().code, "invalid_step");
    }

    #[test]
    fn unknown_steps_name_the_ones_there_are() {
        let error = test_task(0).go_to("Deploy", 0).unwrap_err();
        assert_eq!(error.code, "step_not_found");
        assert!(error.message.contains("Plan, Code, Tests, Docs"));
        assert!(test_task(0).go_to("5", 0).is_err());
    }

    #[test]
    fn finishing_does_not_claim_steps_that_were_never_reached() {
        let mut task = test_task(0);
        task.go_to("Code", 1).unwrap();
        task.finish(2);
        assert_eq!(statuses(&task), [Done, Done, Pending, Pending]);
        assert_eq!(current(&task), None);
        assert_eq!(task.finished_unix_ms, Some(2));
    }
}
