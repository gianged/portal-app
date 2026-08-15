use time::OffsetDateTime;

use crate::ids::UserId;

/// Verifier for the time-limited, viewer-bound download links minted by
/// [`FileStorage::presign_get`](super::file_storage::FileStorage::presign_get).
/// Both halves share one secret, so the same adapter implements both ports.
pub trait SignedUrlVerifier: Send + Sync {
    /// `true` only when `sig` matches `key`/`exp`/`user` and the link has not
    /// expired at `now`. Every mismatch, malformed signature, and expiry is
    /// `false`; there is no error channel to leak which one failed.
    fn verify_for(&self, key: &str, user: UserId, exp: i64, sig: &str, now: OffsetDateTime)
    -> bool;
}
