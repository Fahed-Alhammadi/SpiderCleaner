//! The same interface for a system that is neither Unix nor Windows. SpiderCleaner is not
//! built for one. The file keeps the crate compiling there.
//!
//! No root can be opened, so no other function can ever be reached. Each one still exists with
//! the same signature, so the crates above build unchanged.

use crate::{FsError, ObjectStat, RootMode, TreeLimits, TreeMeasure, TreeSnapshot};
use spidercleaner_core::{FileIdentity, Fingerprint, MutationPermit, RelPath};
use std::convert::Infallible;
use std::path::{Path, PathBuf};

/// One opened root. Cannot exist on this system yet.
#[derive(Debug)]
pub struct FsRoot {
    never: Infallible,
}

/// A folder of our own. Cannot exist on this system yet.
#[derive(Debug)]
pub struct PrivateDir {
    never: Infallible,
}

impl FsRoot {
    pub fn create_sandbox(_empty_dir: &Path, _permit: &MutationPermit) -> Result<FsRoot, FsError> {
        Err(FsError::Unsupported)
    }

    pub fn open_sandbox(_dir: &Path) -> Result<FsRoot, FsError> {
        Err(FsError::Unsupported)
    }

    /// Release builds only, as on the other systems. No real root can be opened here yet.
    #[cfg(not(debug_assertions))]
    pub fn open_real(_dir: &Path, _permit: &MutationPermit) -> Result<FsRoot, FsError> {
        Err(FsError::Unsupported)
    }

    pub fn mode(&self) -> RootMode {
        match self.never {}
    }

    pub fn owner_uid(&self, _rel: &RelPath) -> Result<u32, FsError> {
        match self.never {}
    }

    pub fn identity(&self) -> FileIdentity {
        match self.never {}
    }

    pub fn display_path(&self, _rel: &RelPath) -> PathBuf {
        match self.never {}
    }

    pub fn stat(&self, _rel: &RelPath) -> Result<ObjectStat, FsError> {
        match self.never {}
    }

    pub fn identities_on_path(&self, _rel: &RelPath) -> Result<Vec<FileIdentity>, FsError> {
        match self.never {}
    }

    pub fn list_dir(&self, _rel: &RelPath) -> Result<Vec<(String, ObjectStat)>, FsError> {
        match self.never {}
    }

    pub fn snapshot_tree(
        &self,
        _rel: &RelPath,
        _limits: TreeLimits,
    ) -> Result<TreeSnapshot, FsError> {
        match self.never {}
    }

    pub fn measure_tree(
        &self,
        _rel: &RelPath,
        _limits: TreeLimits,
    ) -> Result<TreeMeasure, FsError> {
        match self.never {}
    }

    pub fn fingerprint(&self, _rel: &RelPath, _limits: TreeLimits) -> Result<Fingerprint, FsError> {
        match self.never {}
    }

    pub fn read_file(&self, _rel: &RelPath, _max_bytes: u64) -> Result<Vec<u8>, FsError> {
        match self.never {}
    }

    pub fn create_private_dir(
        &self,
        _permit: &MutationPermit,
        _rel: &RelPath,
    ) -> Result<FileIdentity, FsError> {
        match self.never {}
    }

    pub fn write_new_file(
        &self,
        _permit: &MutationPermit,
        _rel: &RelPath,
        _bytes: &[u8],
    ) -> Result<(), FsError> {
        match self.never {}
    }

    pub fn append_durable(
        &self,
        _permit: &MutationPermit,
        _rel: &RelPath,
        _bytes: &[u8],
    ) -> Result<(), FsError> {
        match self.never {}
    }

    pub fn open_lock_file(
        &self,
        _permit: &MutationPermit,
        _rel: &RelPath,
    ) -> Result<std::fs::File, FsError> {
        match self.never {}
    }

    pub fn rename_noreplace(
        &self,
        _permit: &MutationPermit,
        _from: &RelPath,
        _to: &RelPath,
        _expect: FileIdentity,
    ) -> Result<(), FsError> {
        match self.never {}
    }

    pub fn open_private_dir(
        &self,
        _permit: &MutationPermit,
        _rel: &RelPath,
        _marker: &str,
    ) -> Result<PrivateDir, FsError> {
        match self.never {}
    }
}

impl PrivateDir {
    pub fn identity(&self) -> FileIdentity {
        match self.never {}
    }

    pub fn path(&self) -> &RelPath {
        match self.never {}
    }

    pub fn remove_tree(&self, _permit: &MutationPermit, _below: &RelPath) -> Result<(), FsError> {
        match self.never {}
    }

    pub fn check_not_in_use(&self, _below: &RelPath) -> Result<(), FsError> {
        match self.never {}
    }

    pub fn remove_file(&self, _permit: &MutationPermit, _below: &RelPath) -> Result<(), FsError> {
        match self.never {}
    }

    pub fn remove_empty_dir(
        &self,
        _permit: &MutationPermit,
        _below: &RelPath,
    ) -> Result<(), FsError> {
        match self.never {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_root_can_be_opened() {
        let here = Path::new(".");
        let permit = spidercleaner_core::BuildSafety::current(spidercleaner_core::DEV_IDENTIFIER)
            .sandbox_permit();
        assert_eq!(
            FsRoot::create_sandbox(here, &permit).unwrap_err(),
            FsError::Unsupported
        );
        assert_eq!(
            FsRoot::open_sandbox(here).unwrap_err(),
            FsError::Unsupported
        );
    }
}
