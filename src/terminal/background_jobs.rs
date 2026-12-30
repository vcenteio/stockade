//! Work an agent left running after its turn ended, as reported by its integration.

use crate::api::schema::AgentBackgroundJob;

/// More than any agent runs at once; bounds what a report can store.
pub(crate) const MAX_BACKGROUND_JOBS: usize = 64;

pub(crate) enum BackgroundJobsReport {
    /// `by_user` is false when the agent resumed because a job ended.
    TurnStarted {
        by_user: bool,
    },
    TurnEnded {
        jobs: Vec<AgentBackgroundJob>,
    },
}

#[derive(Debug, Clone, Default)]
pub struct BackgroundJobs {
    jobs: Vec<AgentBackgroundJob>,
    /// The agent ended its turn with this list and has not started another.
    turn_over: bool,
    last_seq: Option<u64>,
}

impl BackgroundJobs {
    /// Apply a report and return whether anything changed.
    ///
    /// A job is awaited until the user sends another message, and keeps that when a later
    /// report lists it again, so a server left running does not hide every later completion.
    pub(crate) fn report(&mut self, seq: Option<u64>, report: BackgroundJobsReport) -> bool {
        if let Some(seq) = seq {
            if self.last_seq.is_some_and(|last| seq <= last) {
                return false;
            }
            self.last_seq = Some(seq);
        }
        let (jobs, turn_over) = match report {
            BackgroundJobsReport::TurnStarted { by_user } => {
                let mut jobs = self.jobs.clone();
                for job in &mut jobs {
                    job.awaited &= !by_user;
                }
                (jobs, false)
            }
            BackgroundJobsReport::TurnEnded { mut jobs } => {
                jobs.truncate(MAX_BACKGROUND_JOBS);
                for job in &mut jobs {
                    job.awaited = self
                        .jobs
                        .iter()
                        .find(|known| known.id == job.id)
                        .is_none_or(|known| known.awaited);
                }
                (jobs, true)
            }
        };
        let changed = jobs != self.jobs || turn_over != self.turn_over;
        self.jobs = jobs;
        self.turn_over = turn_over;
        changed
    }

    /// Forget the jobs of an agent or session that is gone. Reports older than that stay stale.
    pub(crate) fn clear(&mut self) {
        self.jobs.clear();
        self.turn_over = false;
    }

    pub(crate) fn jobs(&self) -> &[AgentBackgroundJob] {
        &self.jobs
    }

    /// The turn is over, but the agent resumes by itself when a job ends.
    pub(crate) fn waiting(&self) -> bool {
        self.turn_over && !self.jobs.is_empty()
    }

    /// The agent waits to finish what it was asked, so the end of this turn is no completion.
    /// Jobs from before the user's last message do not count: that message got its answer.
    pub(crate) fn turn_continues(&self) -> bool {
        self.turn_over && self.jobs.iter().any(|job| job.awaited)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(id: &str) -> AgentBackgroundJob {
        AgentBackgroundJob {
            id: id.into(),
            kind: None,
            label: None,
            awaited: true,
        }
    }

    fn awaited(jobs: &BackgroundJobs) -> Vec<(&str, bool)> {
        jobs.jobs()
            .iter()
            .map(|job| (job.id.as_str(), job.awaited))
            .collect()
    }

    fn ended(jobs: &mut BackgroundJobs, seq: Option<u64>, ids: &[&str]) -> bool {
        let list = ids.iter().map(|id| job(id)).collect();
        jobs.report(seq, BackgroundJobsReport::TurnEnded { jobs: list })
    }

    fn started(jobs: &mut BackgroundJobs, by_user: bool) -> bool {
        jobs.report(None, BackgroundJobsReport::TurnStarted { by_user })
    }

    #[test]
    fn a_job_is_awaited_until_the_user_moves_on() {
        let mut jobs = BackgroundJobs::default();
        assert!(ended(&mut jobs, None, &["server"]));
        assert!(jobs.waiting() && jobs.turn_continues());

        assert!(started(&mut jobs, true));
        assert!(!jobs.waiting() && !jobs.turn_continues());
        ended(&mut jobs, None, &["server"]);
        assert!(jobs.waiting(), "the job still runs after the answer");
        assert!(!jobs.turn_continues(), "but the answer was complete");

        started(&mut jobs, true);
        ended(&mut jobs, None, &["server", "build"]);
        assert_eq!(awaited(&jobs), [("server", false), ("build", true)]);
        assert!(jobs.turn_continues());

        // The build ends and the agent resumes: only the server is left.
        started(&mut jobs, false);
        ended(&mut jobs, None, &["server"]);
        assert!(jobs.waiting() && !jobs.turn_continues());
        ended(&mut jobs, None, &[]);
        assert!(!jobs.waiting());
    }

    #[test]
    fn remaining_jobs_stay_awaited_when_one_ends() {
        let mut jobs = BackgroundJobs::default();
        ended(&mut jobs, None, &["a", "b"]);
        started(&mut jobs, false);
        assert!(!jobs.waiting(), "a resumed turn is work, not waiting");
        ended(&mut jobs, None, &["b"]);
        assert!(jobs.waiting());
        ended(&mut jobs, None, &[]);
        assert!(!jobs.waiting());
    }

    #[test]
    fn stale_and_repeated_reports_change_nothing() {
        let mut jobs = BackgroundJobs::default();
        assert!(ended(&mut jobs, Some(5), &["a"]));
        assert!(!ended(&mut jobs, Some(4), &[]));
        assert!(!ended(&mut jobs, Some(6), &["a"]));
        jobs.clear();
        assert!(!ended(&mut jobs, Some(6), &["a"]));
        assert!(jobs.jobs().is_empty());
    }
}
