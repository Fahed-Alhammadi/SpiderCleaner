//! Named points where a test can stop an operation, to play a crash.
//!
//! Outside tests the only implementation is [`NoFailpoints`], which never stops anything.

/// A point in an operation. Each one lies right after a step that changed the disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FailPoint {
    AfterIntent,
    AfterManifest,
    AfterRename,
    AfterMovedRecord,
    AfterVerify,
    AfterRollbackRename,
    AfterRestoreIntent,
    AfterRestoreRename,
    AfterRestoredRecord,
    AfterPurgeIntent,
    DuringPurge,
    AfterPurgeRemove,
}

impl FailPoint {
    pub const ALL: [FailPoint; 12] = [
        FailPoint::AfterIntent,
        FailPoint::AfterManifest,
        FailPoint::AfterRename,
        FailPoint::AfterMovedRecord,
        FailPoint::AfterVerify,
        FailPoint::AfterRollbackRename,
        FailPoint::AfterRestoreIntent,
        FailPoint::AfterRestoreRename,
        FailPoint::AfterRestoredRecord,
        FailPoint::AfterPurgeIntent,
        FailPoint::DuringPurge,
        FailPoint::AfterPurgeRemove,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            FailPoint::AfterIntent => "after-intent",
            FailPoint::AfterManifest => "after-manifest",
            FailPoint::AfterRename => "after-rename",
            FailPoint::AfterMovedRecord => "after-moved-record",
            FailPoint::AfterVerify => "after-verify",
            FailPoint::AfterRollbackRename => "after-rollback-rename",
            FailPoint::AfterRestoreIntent => "after-restore-intent",
            FailPoint::AfterRestoreRename => "after-restore-rename",
            FailPoint::AfterRestoredRecord => "after-restored-record",
            FailPoint::AfterPurgeIntent => "after-purge-intent",
            FailPoint::DuringPurge => "during-purge",
            FailPoint::AfterPurgeRemove => "after-purge-remove",
        }
    }

    pub fn parse(text: &str) -> Option<FailPoint> {
        FailPoint::ALL.into_iter().find(|p| p.as_str() == text)
    }
}

/// The answer of a failpoint that stops the operation where it is. Nothing is cleaned up after
/// it, as after a real crash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InjectedCrash;

pub trait Failpoints: Send + Sync {
    fn hit(&self, point: FailPoint) -> Result<(), InjectedCrash>;
}

/// Never stops anything. The only implementation outside tests.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoFailpoints;

impl Failpoints for NoFailpoints {
    fn hit(&self, _point: FailPoint) -> Result<(), InjectedCrash> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_point_is_listed_once_and_has_its_own_name() {
        let mut names: Vec<_> = FailPoint::ALL.iter().map(|p| p.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 12);
        for point in FailPoint::ALL {
            assert_eq!(FailPoint::parse(point.as_str()), Some(point));
            assert_eq!(NoFailpoints.hit(point), Ok(()));
        }
        assert_eq!(FailPoint::parse("after"), None);
    }
}
