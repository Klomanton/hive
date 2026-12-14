//! Sequence tracking of subscription events, see spec §6.
//!
//! A skipped `seq` means the client must refetch `state.snapshot` before applying further
//! events.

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
    /// The first event may start anywhere; every following number must be exactly `last + 1`.
    /// A gap returns `resync_required` and does not advance the cursor, so the client refetches
    /// `state.snapshot` and starts over with [`SeqGuard::from_last`] or a fresh guard.
    pub fn accept(&mut self, seq: u64) -> Result<(), crate::IpcError> {
        match self.last {
            None => {
                self.last = Some(seq);
                Ok(())
            }
            Some(last) if seq == last.saturating_add(1) => {
                self.last = Some(seq);
                Ok(())
            }
            Some(last) => Err(crate::IpcError::resync_required(format!(
                "event seq {seq} does not follow {last}; fetch state.snapshot"
            ))),
        }
    }

    /// Forgets the cursor (after a `state.snapshot` resync).
    pub fn reset(&mut self) {
        self.last = None;
    }
}
