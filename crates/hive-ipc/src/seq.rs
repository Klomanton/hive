//! Sequence tracking of subscription events (T5).
//!
//! A skipped `seq` means the client must refetch `state.snapshot` before applying further
//! events. The full implementation belongs to T5; the skeleton exists so the red specification
//! test compiles and documents the expected behaviour.

/// Tracks the monotonic sequence numbers of an `events.subscribe` stream.
#[derive(Debug, Clone, Default)]
pub struct SeqGuard {
    last: Option<u64>,
}

impl SeqGuard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_last(last: u64) -> Self {
        Self { last: Some(last) }
    }

    pub fn last(&self) -> Option<u64> {
        self.last
    }

    /// Accepts the next event sequence number.
    ///
    /// Expected behaviour: the first event may start anywhere; every following number must be
    /// exactly `last + 1`. A gap returns `resync_required` so the client refetches
    /// `state.snapshot` and starts over.
    pub fn accept(&mut self, _seq: u64) -> Result<(), crate::IpcError> {
        todo!("T5: seq gap must require a state.snapshot resync")
    }
}
