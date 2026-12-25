//! The states of a plan and of a job, and the only steps between them.
//!
//! The texts are the ones stored in the database.

use serde::{Deserialize, Serialize};

/// Where a stored plan is in its life. No state leads back to `Ready`, so a plan runs once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlanState {
    Ready,
    Executing,
    Finished,
    Expired,
    Discarded,
}

/// What can happen to a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlanEvent {
    /// Started with the right digest, in time.
    Start,
    /// Its time passed before it was started.
    Expire,
    /// The user closed the confirmation.
    Discard,
    /// Its job ended, whatever the outcome.
    Finish,
}

/// A step the tables do not allow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TransitionError {
    #[error("a plan that is {from:?} cannot take {event:?}")]
    Plan { from: PlanState, event: PlanEvent },
    #[error("a job that is {from:?} cannot take {event:?}")]
    Job { from: JobState, event: JobEvent },
}

impl PlanState {
    pub const ALL: [PlanState; 5] = [
        PlanState::Ready,
        PlanState::Executing,
        PlanState::Finished,
        PlanState::Expired,
        PlanState::Discarded,
    ];

    /// The state after `event`. An executing plan never expires, and nothing follows an end
    /// state.
    pub const fn next(self, event: PlanEvent) -> Result<PlanState, TransitionError> {
        match (self, event) {
            (PlanState::Ready, PlanEvent::Start) => Ok(PlanState::Executing),
            (PlanState::Ready, PlanEvent::Expire) => Ok(PlanState::Expired),
            (PlanState::Ready, PlanEvent::Discard) => Ok(PlanState::Discarded),
            (PlanState::Executing, PlanEvent::Finish) => Ok(PlanState::Finished),
            (from, event) => Err(TransitionError::Plan { from, event }),
        }
    }

    pub const fn is_end(self) -> bool {
        matches!(
            self,
            PlanState::Finished | PlanState::Expired | PlanState::Discarded
        )
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            PlanState::Ready => "ready",
            PlanState::Executing => "executing",
            PlanState::Finished => "finished",
            PlanState::Expired => "expired",
            PlanState::Discarded => "discarded",
        }
    }

    pub fn parse(text: &str) -> Option<PlanState> {
        Self::ALL.into_iter().find(|s| s.as_str() == text)
    }
}

/// Where a job is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum JobState {
    Running,
    CancelRequested,
    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JobEvent {
    RequestCancel,
    Finish,
}

impl JobState {
    pub const ALL: [JobState; 3] = [
        JobState::Running,
        JobState::CancelRequested,
        JobState::Finished,
    ];

    pub const fn next(self, event: JobEvent) -> Result<JobState, TransitionError> {
        match (self, event) {
            (JobState::Running, JobEvent::RequestCancel) => Ok(JobState::CancelRequested),
            (JobState::Running | JobState::CancelRequested, JobEvent::Finish) => {
                Ok(JobState::Finished)
            }
            (from, event) => Err(TransitionError::Job { from, event }),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            JobState::Running => "running",
            JobState::CancelRequested => "cancel-requested",
            JobState::Finished => "finished",
        }
    }

    pub fn parse(text: &str) -> Option<JobState> {
        Self::ALL.into_iter().find(|s| s.as_str() == text)
    }
}

/// How a job, and with it its plan, ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum JobOutcome {
    /// Every action was done.
    Completed,
    /// Some actions were done, some skipped or failed.
    Partial,
    /// Nothing was done and something went wrong.
    Failed,
    /// Nothing was done and nothing went wrong: every action was skipped, each with its reason
    /// (the folder is in use, the place is taken, the application is installed again).
    Skipped,
    Cancelled,
    /// The process died while the job ran. Set at the next start, after reconciliation.
    Interrupted,
}

impl JobOutcome {
    pub const ALL: [JobOutcome; 6] = [
        JobOutcome::Completed,
        JobOutcome::Partial,
        JobOutcome::Failed,
        JobOutcome::Skipped,
        JobOutcome::Cancelled,
        JobOutcome::Interrupted,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            JobOutcome::Completed => "completed",
            JobOutcome::Partial => "partial",
            JobOutcome::Failed => "failed",
            JobOutcome::Skipped => "skipped",
            JobOutcome::Cancelled => "cancelled",
            JobOutcome::Interrupted => "interrupted",
        }
    }

    pub fn parse(text: &str) -> Option<JobOutcome> {
        Self::ALL.into_iter().find(|s| s.as_str() == text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN_EVENTS: [PlanEvent; 4] = [
        PlanEvent::Start,
        PlanEvent::Expire,
        PlanEvent::Discard,
        PlanEvent::Finish,
    ];

    #[test]
    fn the_plan_table() {
        use PlanEvent::*;
        use PlanState::*;
        let allowed = [
            (Ready, Start, Executing),
            (Ready, Expire, Expired),
            (Ready, Discard, Discarded),
            (Executing, Finish, Finished),
        ];
        for from in PlanState::ALL {
            for event in PLAN_EVENTS {
                let expected = allowed
                    .iter()
                    .find(|(f, e, _)| *f == from && *e == event)
                    .map(|(_, _, to)| *to);
                match expected {
                    Some(to) => assert_eq!(from.next(event), Ok(to)),
                    None => {
                        assert_eq!(from.next(event), Err(TransitionError::Plan { from, event }))
                    }
                }
            }
        }
    }

    #[test]
    fn no_plan_state_leads_back_to_ready_and_end_states_are_final() {
        for from in PlanState::ALL {
            for event in PLAN_EVENTS {
                assert_ne!(from.next(event), Ok(PlanState::Ready));
                if from.is_end() {
                    assert!(from.next(event).is_err(), "{from:?} {event:?}");
                }
            }
        }
        // An executing plan is consumed, not expired, and cannot be started again.
        assert!(PlanState::Executing.next(PlanEvent::Expire).is_err());
        assert!(PlanState::Executing.next(PlanEvent::Start).is_err());
        assert!(PlanState::Executing.next(PlanEvent::Discard).is_err());
    }

    #[test]
    fn the_job_table() {
        use JobEvent::*;
        use JobState::*;
        assert_eq!(Running.next(RequestCancel), Ok(CancelRequested));
        assert_eq!(Running.next(Finish), Ok(Finished));
        assert_eq!(CancelRequested.next(Finish), Ok(Finished));
        assert!(CancelRequested.next(RequestCancel).is_err());
        assert!(Finished.next(RequestCancel).is_err());
        assert_eq!(
            Finished.next(Finish),
            Err(TransitionError::Job {
                from: Finished,
                event: Finish
            })
        );
    }

    #[test]
    fn the_texts_are_the_stored_ones_and_match_json() {
        let plan: Vec<&str> = PlanState::ALL.iter().map(|s| s.as_str()).collect();
        assert_eq!(
            plan,
            ["ready", "executing", "finished", "expired", "discarded"]
        );
        let job: Vec<&str> = JobState::ALL.iter().map(|s| s.as_str()).collect();
        assert_eq!(job, ["running", "cancel-requested", "finished"]);
        let outcome: Vec<&str> = JobOutcome::ALL.iter().map(|s| s.as_str()).collect();
        assert_eq!(
            outcome,
            [
                "completed",
                "partial",
                "failed",
                "skipped",
                "cancelled",
                "interrupted"
            ]
        );
        for s in PlanState::ALL {
            assert_eq!(PlanState::parse(s.as_str()), Some(s));
            assert_eq!(
                serde_json::to_string(&s).unwrap(),
                format!("\"{}\"", s.as_str())
            );
        }
        for s in JobState::ALL {
            assert_eq!(JobState::parse(s.as_str()), Some(s));
            assert_eq!(
                serde_json::to_string(&s).unwrap(),
                format!("\"{}\"", s.as_str())
            );
        }
        for s in JobOutcome::ALL {
            assert_eq!(JobOutcome::parse(s.as_str()), Some(s));
            assert_eq!(
                serde_json::to_string(&s).unwrap(),
                format!("\"{}\"", s.as_str())
            );
        }
        assert_eq!(PlanState::parse("Ready"), None);
        assert_eq!(JobState::parse(""), None);
        assert_eq!(JobOutcome::parse("done"), None);
    }
}
