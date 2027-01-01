//! One piece of work and its own copy of the project's steps.

use super::file::{clean_details, clean_name, same_name, StepDefinition, MAX_STEPS};
use super::StepsError;

const MAX_NOTE_CHARS: usize = 300;
const PENDING_ADVICE: &str = "enter each one with `stockade steps set`, skip the ones the task \
                              does not need with `stockade steps skip` and a reason, or record the \
                              ones already done with `stockade steps mark --done`";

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
    /// The user took it out of this task. Its status stays for when it comes back.
    pub(crate) removed: bool,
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
    /// Missing while nobody works on it: the list can be changed before.
    pub(crate) started_unix_ms: Option<u64>,
    pub(crate) finished_unix_ms: Option<u64>,
    /// Another task took its place before it was done.
    pub(crate) abandoned: bool,
}

/// What the agent panel shows for a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StepProgress {
    pub(crate) name: String,
    pub(crate) position: u32,
    pub(crate) total: u32,
}

impl Task {
    pub(crate) fn new(agent: String, file: String, definitions: Vec<StepDefinition>) -> Self {
        let steps = (1..)
            .zip(definitions)
            .map(|(id, step)| TaskStep {
                id,
                name: step.name,
                details: step.details,
                added: false,
                status: StepStatus::Pending,
                removed: false,
                note: None,
                spent_ms: 0,
            })
            .collect();
        Self {
            id: None,
            agent,
            file,
            title: None,
            current: None,
            steps,
            started_unix_ms: None,
            finished_unix_ms: None,
            abandoned: false,
        }
    }

    pub(crate) fn progress(&self) -> Option<StepProgress> {
        let index = self.current_index()?;
        let count = |steps: &[TaskStep]| {
            let kept = steps.iter().filter(|step| !step.removed).count();
            u32::try_from(kept).unwrap_or(u32::MAX)
        };
        Some(StepProgress {
            name: self.steps[index].name.clone(),
            position: count(&self.steps[..=index]),
            total: count(&self.steps),
        })
    }

    /// Move to `step`. Going forward finishes the current step and is refused while others in
    /// between are pending; going back leaves the current one to be done again.
    pub(crate) fn go_to(&mut self, step: &str, now: u64) -> Result<(), StepsError> {
        let target = self.find_kept(step)?;
        let from = self.current_index();
        if from == Some(target) {
            return Ok(());
        }
        let passed = match from {
            Some(from) => from + 1..target.max(from + 1),
            None if self.started_unix_ms.is_none() => 0..target,
            None => 0..0,
        };
        if let Some(pending) = pending_names(&self.steps[passed]) {
            return Err(StepsError::new(
                "steps_pending",
                format!(
                    "still pending before \"{}\": {pending}; {PENDING_ADVICE}",
                    self.steps[target].name
                ),
            ));
        }
        self.leave_current(now);
        if let Some(from) = from.filter(|from| *from < target) {
            self.steps[from].status = StepStatus::Done;
        }
        self.started_unix_ms.get_or_insert(now);
        self.enter(target, now);
        Ok(())
    }

    /// Skip `steps`, all or none. Skipping the current one moves on to the next still pending.
    pub(crate) fn skip(
        &mut self,
        steps: &[&str],
        reason: Option<String>,
        now: u64,
    ) -> Result<(), StepsError> {
        let targets = steps
            .iter()
            .map(|step| self.find_kept(step))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(done) = targets
            .iter()
            .map(|target| &self.steps[*target])
            .find(|step| step.status == StepStatus::Done)
        {
            return Err(StepsError::new(
                "step_done",
                format!("\"{}\" is already done", done.name),
            ));
        }
        let note = reason
            .map(|reason| {
                clean_details(&reason)
                    .chars()
                    .take(MAX_NOTE_CHARS)
                    .collect::<String>()
            })
            .filter(|reason| !reason.is_empty());
        let current = self
            .current_index()
            .filter(|current| targets.contains(current));
        if current.is_some() {
            self.leave_current(now);
        }
        for target in targets {
            self.steps[target].status = StepStatus::Skipped;
            self.steps[target].note.clone_from(&note);
        }
        if let Some(current) = current {
            self.enter_next(current, now);
        }
        Ok(())
    }

    /// Record `steps` that were done without being reported, all or none. The current one is
    /// done when the agent moves on, so it is refused.
    pub(crate) fn mark_done(&mut self, steps: &[&str]) -> Result<(), StepsError> {
        let targets = steps
            .iter()
            .map(|step| self.find_kept(step))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(current) = self
            .current_index()
            .filter(|current| targets.contains(current))
        {
            return Err(StepsError::new(
                "step_current",
                format!(
                    "\"{}\" is the current step; it counts as done when you move on",
                    self.steps[current].name
                ),
            ));
        }
        for target in targets {
            self.steps[target].status = StepStatus::Done;
            self.steps[target].note = None;
        }
        Ok(())
    }

    /// Take `step` out of this task. Only the user does this.
    pub(crate) fn remove(&mut self, step: &str, now: u64) -> Result<(), StepsError> {
        let target = self.find(step)?;
        let was_current = self.current_index() == Some(target);
        if was_current {
            self.leave_current(now);
        }
        self.steps[target].removed = true;
        if was_current {
            self.enter_next(target, now);
        }
        Ok(())
    }

    /// Put a removed step back.
    pub(crate) fn restore(&mut self, step: &str, now: u64) -> Result<(), StepsError> {
        let target = self.find(step)?;
        self.steps[target].removed = false;
        // The task had run out of steps to be in.
        let idle = self.started_unix_ms.is_some() && self.current.is_none();
        if idle && self.steps[target].status == StepStatus::Pending {
            self.enter(target, now);
        }
        Ok(())
    }

    /// Start the task at its first step, keeping changes made to the list before.
    pub(crate) fn begin(&mut self, title: Option<String>, now: u64) {
        self.title = clean_title(title);
        self.started_unix_ms = Some(now);
        let first = self
            .steps
            .iter()
            .position(|step| step.status == StepStatus::Pending && !step.removed);
        if let Some(first) = first {
            self.enter(first, now);
        }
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
                removed: false,
                note: None,
                spent_ms: 0,
            },
        );
        Ok(())
    }

    /// End the task. The current step counts as done; any other still pending refuses it.
    pub(crate) fn finish(&mut self, now: u64) -> Result<(), StepsError> {
        let current = self.current_index();
        let others = (0..)
            .zip(&self.steps)
            .filter(|(index, _)| Some(*index) != current)
            .map(|(_, step)| step);
        if let Some(pending) = pending_names(others) {
            return Err(StepsError::new(
                "steps_pending",
                format!("still pending: {pending}; {PENDING_ADVICE}"),
            ));
        }
        if let Some(index) = current {
            self.leave_current(now);
            self.steps[index].status = StepStatus::Done;
        }
        self.finished_unix_ms = Some(now);
        Ok(())
    }

    /// Why another task cannot take the place of this one without the agent saying so.
    pub(crate) fn still_open(&self) -> StepsError {
        let title = self
            .title
            .as_ref()
            .map(|title| format!(" \"{title}\""))
            .unwrap_or_default();
        let left = pending_names(&self.steps)
            .map(|names| format!(", with these steps left: {names}"))
            .unwrap_or_default();
        StepsError::new(
            "task_open",
            format!(
                "the task{title} is still open{left}; finish it and run `stockade steps done`, \
                 or start with --replace to give it up"
            ),
        )
    }

    /// End the task because another one takes its place, without claiming the step was done.
    pub(crate) fn abandon(&mut self, now: u64) {
        self.leave_current(now);
        self.finished_unix_ms = Some(now);
        self.abandoned = true;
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

    /// Go to the first step after `index` that is still to be done.
    fn enter_next(&mut self, index: usize, now: u64) {
        let next = (index + 1..self.steps.len()).find(|next| {
            let step = &self.steps[*next];
            step.status == StepStatus::Pending && !step.removed
        });
        if let Some(next) = next {
            self.enter(next, now);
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

    fn find_kept(&self, step: &str) -> Result<usize, StepsError> {
        let index = self.find(step)?;
        if self.steps[index].removed {
            return Err(StepsError::new(
                "step_removed",
                format!(
                    "the user removed \"{}\" from this task",
                    self.steps[index].name
                ),
            ));
        }
        Ok(index)
    }

    /// A step by name, or by its position among the ones that were not removed.
    fn find(&self, step: &str) -> Result<usize, StepsError> {
        let wanted = clean_name(step);
        let by_name = self
            .steps
            .iter()
            .position(|candidate| same_name(&candidate.name, &wanted));
        let by_position = || {
            let position = wanted.parse::<usize>().ok()?.checked_sub(1)?;
            (0..self.steps.len())
                .filter(|index| !self.steps[*index].removed)
                .nth(position)
        };
        by_name.or_else(by_position).ok_or_else(|| {
            let names = self
                .steps
                .iter()
                .filter(|step| !step.removed)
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

/// The names of the steps still to be done, or nothing when there are none.
fn pending_names<'a>(steps: impl IntoIterator<Item = &'a TaskStep>) -> Option<String> {
    let names: Vec<_> = steps
        .into_iter()
        .filter(|step| step.status == StepStatus::Pending && !step.removed)
        .map(|step| format!("\"{}\"", step.name))
        .collect();
    (!names.is_empty()).then(|| names.join(", "))
}

fn clean_title(title: Option<String>) -> Option<String> {
    title
        .map(|title| clean_name(&title))
        .filter(|title| !title.is_empty())
}

#[cfg(test)]
pub(super) fn test_task(now: u64) -> Task {
    let steps = super::file::parse("## Plan\nThink.\n## Code\n## Tests\n## Docs\n").unwrap();
    let mut task = Task::new("claude".into(), "/repo/STEPS.md".into(), steps);
    task.begin(None, now);
    task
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
    fn steps_done_without_being_reported_are_marked_all_or_none() {
        let mut task = test_task(10);
        task.skip(&["Code"], Some("no".into()), 20).unwrap();
        assert_eq!(
            task.mark_done(&["Tests", "Plan"]).unwrap_err().code,
            "step_current"
        );
        assert_eq!(statuses(&task), [Pending, Skipped, Pending, Pending]);

        task.mark_done(&["Code", "Tests"]).unwrap();
        assert_eq!(statuses(&task), [Pending, Done, Done, Pending]);
        assert_eq!(task.steps[1].note, None);
        // Now nothing pending stands between the agent and the last step.
        task.go_to("Docs", 30).unwrap();
        task.finish(40).unwrap();
        assert_eq!(statuses(&task), [Done, Done, Done, Done]);
    }

    #[test]
    fn moving_forward_finishes_a_step_and_never_passes_over_pending_ones() {
        let mut task = test_task(0);
        assert_eq!(current(&task).unwrap(), "1/4 Plan");
        let before = task.clone();
        let error = task.go_to("Docs", 5_000).unwrap_err();
        assert_eq!(error.code, "steps_pending");
        assert!(error.message.contains("\"Code\", \"Tests\""), "{error:?}");
        assert_eq!(task, before, "a refused move changes nothing");

        task.skip(&["Code"], Some("none".into()), 0).unwrap();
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
        task.skip(&["Code"], Some("no code\u{7} here".into()), 0)
            .unwrap();
        assert_eq!(current(&task).unwrap(), "1/4 Plan");
        assert_eq!(task.steps[1].note.as_deref(), Some("no code here"));
        task.skip(&["Plan"], None, 0).unwrap();
        assert_eq!(current(&task).unwrap(), "3/4 Tests");
        task.skip(&["Tests"], None, 0).unwrap();
        task.skip(&["Docs"], None, 0).unwrap();
        assert_eq!(current(&task), None);
        task.go_to("Docs", 0).unwrap();
        assert_eq!(statuses(&task), [Skipped, Skipped, Skipped, Pending]);
    }

    #[test]
    fn several_steps_are_skipped_together_or_not_at_all() {
        let mut task = test_task(0);
        task.go_to("Code", 1).unwrap();
        let before = task.clone();
        for (steps, code) in [
            (["Tests", "Plan"], "step_done"),
            (["Tests", "Nowhere"], "step_not_found"),
        ] {
            let error = task.skip(&steps, Some("x".into()), 2).unwrap_err();
            assert_eq!(error.code, code);
            assert_eq!(task, before);
        }
        task.skip(&["Code", "3"], Some("text only".into()), 2)
            .unwrap();
        assert_eq!(statuses(&task), [Done, Skipped, Skipped, Pending]);
        assert_eq!(task.steps[2].note.as_deref(), Some("text only"));
        assert_eq!(current(&task).unwrap(), "4/4 Docs");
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
    fn removed_steps_do_not_count_and_agents_cannot_enter_them() {
        let mut task = test_task(0);
        task.remove("Code", 0).unwrap();
        task.go_to("2", 1_000).unwrap();
        assert_eq!(current(&task).unwrap(), "2/3 Tests");
        assert_eq!(statuses(&task), [Done, Pending, Pending, Pending]);
        assert_eq!(task.go_to("Code", 0).unwrap_err().code, "step_removed");
        assert_eq!(
            task.skip(&["Code"], None, 0).unwrap_err().code,
            "step_removed"
        );

        // Removing the current step moves on, and a step comes back as it was.
        task.remove("Tests", 3_000).unwrap();
        assert_eq!(current(&task).unwrap(), "2/2 Docs");
        task.remove("Plan", 3_000).unwrap();
        task.restore("Plan", 3_000).unwrap();
        assert_eq!(task.steps[0].status, Done);
        task.restore("Tests", 3_000).unwrap();
        assert_eq!(task.steps[2].spent_ms, 2_000);
        assert_eq!(current(&task).unwrap(), "3/3 Docs");
    }

    #[test]
    fn a_task_left_without_steps_resumes_when_one_returns() {
        let mut task = test_task(0);
        for step in ["Plan", "Code", "Tests", "Docs"] {
            task.remove(step, 0).unwrap();
        }
        assert_eq!(current(&task), None);
        task.restore("Tests", 0).unwrap();
        assert_eq!(current(&task).unwrap(), "1/1 Tests");
    }

    #[test]
    fn changes_made_before_the_task_starts_are_kept() {
        let steps = super::super::file::parse("## Plan\n## Code\n## Tests\n").unwrap();
        let mut task = Task::new("claude".into(), String::new(), steps);
        task.remove("Plan", 1).unwrap();
        task.restore("Plan", 1).unwrap();
        task.remove("Plan", 1).unwrap();
        task.add("Bench", None, Some("Code")).unwrap();
        assert_eq!(current(&task), None);
        let mut direct = task.clone();
        task.begin(Some("Fix".into()), 9);
        assert_eq!(current(&task).unwrap(), "1/3 Code");
        assert_eq!(task.started_unix_ms, Some(9));

        // Entering a step without an explicit start does not pass over the ones before it.
        assert_eq!(direct.go_to("Tests", 9).unwrap_err().code, "steps_pending");
        assert_eq!(direct.started_unix_ms, None);
        direct.go_to("Code", 9).unwrap();
        assert_eq!(direct.started_unix_ms, Some(9));
    }

    #[test]
    fn unknown_steps_name_the_ones_there_are() {
        let error = test_task(0).go_to("Deploy", 0).unwrap_err();
        assert_eq!(error.code, "step_not_found");
        assert!(error.message.contains("Plan, Code, Tests, Docs"));
        assert!(test_task(0).go_to("5", 0).is_err());
    }

    #[test]
    fn finishing_is_refused_while_other_steps_are_pending() {
        let mut task = test_task(0);
        task.go_to("Code", 1).unwrap();
        let error = task.finish(2).unwrap_err();
        assert_eq!(error.code, "steps_pending");
        assert!(error.message.contains("\"Tests\", \"Docs\""), "{error:?}");
        assert_eq!(current(&task).unwrap(), "2/4 Code");
        assert_eq!(task.finished_unix_ms, None);

        task.skip(&["Tests"], Some("none".into()), 2).unwrap();
        task.remove("Docs", 2).unwrap();
        task.finish(2).unwrap();
        assert_eq!(statuses(&task), [Done, Done, Skipped, Pending]);
        assert_eq!(current(&task), None);
        assert_eq!(task.finished_unix_ms, Some(2));
    }
}
