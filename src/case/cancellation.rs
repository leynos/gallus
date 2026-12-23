//! Per-invocation cancellation for one width case.
//!
//! A token is a small shared flag, created for exactly one case run. Setting it
//! requests cancellation of that run's in-progress work; it never disturbs
//! another invocation because each case owns its own token. The flag is checked
//! with relaxed ordering: it carries control intent only, and every effectful
//! observation that follows it (a child exit, a directory removal) has its own
//! synchronisation.
//!
//! ```rust
//! use gallus::case::CancellationToken;
//!
//! let token = CancellationToken::new();
//! assert!(!token.is_cancelled(), "a fresh token is not cancelled");
//! token.cancel();
//! assert!(token.is_cancelled(), "cancelling sets the flag");
//! ```

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// A shared flag requesting cancellation of one case run.
#[derive(Debug, Clone, Default)]
pub struct CancellationToken {
    cancelled: Arc<AtomicBool>,
}

impl CancellationToken {
    /// Creates a token in the uncancelled state.
    ///
    /// # Returns
    ///
    /// A fresh, shareable cancellation token.
    #[must_use]
    pub fn new() -> Self { Self::default() }

    /// Requests cancellation of the case that owns this token.
    ///
    /// Cancelling an already-cancelled token is a no-op, so a Python signal
    /// delivered while a previous cancellation is still being observed is
    /// harmless.
    pub fn cancel(&self) { self.cancelled.store(true, Ordering::Relaxed); }

    /// Reports whether cancellation has been requested.
    ///
    /// # Returns
    ///
    /// `true` once [`Self::cancel`] has been called on any clone.
    #[must_use]
    pub fn is_cancelled(&self) -> bool { self.cancelled.load(Ordering::Relaxed) }
}

#[cfg(test)]
mod tests {
    //! Tests for per-invocation cancellation flag sharing.

    use super::CancellationToken;

    #[test]
    fn a_clone_observes_cancellation() {
        let token = CancellationToken::new();
        let observer = token.clone();
        assert!(
            !observer.is_cancelled(),
            "a fresh token must not report cancellation"
        );
        token.cancel();
        assert!(
            observer.is_cancelled(),
            "a clone must observe cancellation through the shared flag"
        );
    }

    #[test]
    fn cancelling_twice_is_idempotent() {
        let token = CancellationToken::new();
        token.cancel();
        token.cancel();
        assert!(
            token.is_cancelled(),
            "repeated cancellation must remain cancelled"
        );
    }
}
