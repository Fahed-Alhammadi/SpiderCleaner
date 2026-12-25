//! The manifest: what one quarantined object is and where it came from.
//!
//! It is written into the item folder before the object is moved there. With the manifests alone
//! the list of items can be rebuilt.

use crate::RecoveryError;
use serde::{Deserialize, Serialize};
use spidercleaner_core::{
    AppKey, Category, Classification, FileIdentity, Fingerprint, ItemId, JobId, PlanDigest, PlanId,
    RelPath,
};
use spidercleaner_fsops::FsError;

pub const MANIFEST_VERSION: u32 = 1;
pub(crate) const MANIFEST_FILE: &str = "manifest.json";
pub(crate) const MANIFEST_MAX_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub v: u32,
    pub item: ItemId,
    pub job: JobId,
    pub plan: PlanId,
    pub plan_digest: PlanDigest,
    pub app: AppKey,
    pub category: Category,
    pub class: Classification,
    /// The identity of the root that `original` is below.
    pub root: FileIdentity,
    /// Where the object was. A restore puts it back there and nowhere else.
    pub original: RelPath,
    /// What the object was right before the move.
    pub fingerprint: Fingerprint,
    pub quarantined_at_ms: u64,
}

impl Manifest {
    pub(crate) fn to_bytes(&self) -> Result<Vec<u8>, RecoveryError> {
        let mut bytes = serde_json::to_vec(self).map_err(|_| {
            RecoveryError::Fs(FsError::Io {
                op: "encode_manifest",
                kind: std::io::ErrorKind::InvalidData,
            })
        })?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// Reads a manifest. `None` for anything that is not a version 1 manifest.
    pub(crate) fn from_bytes(bytes: &[u8]) -> Option<Manifest> {
        let manifest: Manifest = serde_json::from_slice(bytes).ok()?;
        (manifest.v == MANIFEST_VERSION && !manifest.original.is_root()).then_some(manifest)
    }
}
