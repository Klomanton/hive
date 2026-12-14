use hive_ipc::{ErrorCode, SeqGuard};

/// Spec §6: a skipped `seq` means the client has missed events and must refetch
/// `state.snapshot` before applying further ones (T5). Red skeleton until T5.
#[test]
#[ignore = "blocked by T5"]
fn seq_gap_requires_snapshot_resync() {
    let mut guard = SeqGuard::new();
    guard.accept(10).expect("first event");
    guard.accept(11).expect("contiguous event");

    let err = guard.accept(13).expect_err("gap must be rejected");
    assert_eq!(err.code, ErrorCode::ResyncRequired);
    assert_eq!(guard.last(), Some(11), "gap must not advance the cursor");
}
