use hive_pi::{parse_record, ExtensionUiRequest, ExtensionUiResponse, Record};
use hive_testkit::{pi_fixture, read_lines};
use hive_ui::prompt_dialog::{DialogQueue, DialogState, PromptDialog, PromptDialogKind};

fn request_from_line(line: &str) -> ExtensionUiRequest {
    match parse_record(line).expect("parse record") {
        Record::UiRequest(request) => request,
        other => panic!("expected extension_ui_request, got {other:?}"),
    }
}

fn ask_user_request() -> ExtensionUiRequest {
    read_lines(pi_fixture("ask_user"))
        .expect("read ask_user fixture")
        .into_iter()
        .find_map(|line| match parse_record(&line).expect("parse record") {
            Record::UiRequest(request) => Some(request),
            _ => None,
        })
        .expect("ask_user fixture contains an extension_ui_request")
}

/// Spec §5.4: `confirm` renders a yes/no dialog with title/message and answers `confirmed`
/// (T12).
#[test]
#[ignore = "blocked by T12"]
fn confirm_dialog_renders_and_submits_confirmed_response() {
    let dialog = PromptDialog::from_request(&ask_user_request());
    assert_eq!(dialog.id, "ui-1");
    assert_eq!(dialog.method, "confirm");
    assert_eq!(dialog.title.as_deref(), Some("Clear session?"));
    assert_eq!(
        dialog.message.as_deref(),
        Some("All messages will be lost.")
    );

    let mut dialog = dialog;
    match &mut dialog.kind {
        PromptDialogKind::Confirm { confirmed } => *confirmed = true,
        other => panic!("expected Confirm dialog, got {other:?}"),
    }
    assert_eq!(
        dialog.submit(),
        ExtensionUiResponse::confirmed("ui-1", true)
    );
    assert_eq!(dialog.cancel(), ExtensionUiResponse::cancelled("ui-1"));
}

/// Spec §5.4: `select` renders the request options and answers with the chosen option text
/// (T12).
#[test]
#[ignore = "blocked by T12"]
fn select_dialog_renders_options_and_submits_value() {
    let request = request_from_line(
        r#"{"type":"extension_ui_request","id":"ui-sel-1","method":"select","title":"Pick an option","options":["Alpha","Beta"],"timeout":5000}"#,
    );
    let mut dialog = PromptDialog::from_request(&request);
    assert_eq!(dialog.method, "select");
    assert_eq!(dialog.title.as_deref(), Some("Pick an option"));
    match &dialog.kind {
        PromptDialogKind::Select { options, selected } => {
            assert_eq!(options, &vec!["Alpha".to_owned(), "Beta".to_owned()]);
            assert_eq!(*selected, None);
        }
        other => panic!("expected Select dialog, got {other:?}"),
    }

    if let PromptDialogKind::Select { selected, .. } = &mut dialog.kind {
        *selected = Some(0);
    }
    assert_eq!(
        dialog.submit(),
        ExtensionUiResponse::value("ui-sel-1", "Alpha")
    );

    if let PromptDialogKind::Select { selected, .. } = &mut dialog.kind {
        *selected = Some(1);
    }
    assert_eq!(
        dialog.submit(),
        ExtensionUiResponse::value("ui-sel-1", "Beta")
    );
    assert_eq!(dialog.cancel(), ExtensionUiResponse::cancelled("ui-sel-1"));
}

/// Spec §5.4: `input` and `editor` carry editable text and submit it as the response value
/// (T12).
#[test]
#[ignore = "blocked by T12"]
fn input_and_editor_dialogs_submit_their_text() {
    let input = request_from_line(
        r#"{"type":"extension_ui_request","id":"ui-input-1","method":"input","title":"Your name","placeholder":"Ada"}"#,
    );
    let mut dialog = PromptDialog::from_request(&input);
    assert_eq!(dialog.method, "input");
    match &mut dialog.kind {
        PromptDialogKind::Input { text, submit } => {
            assert!(text.is_empty());
            *text = "Ada".to_owned();
            *submit = true;
        }
        other => panic!("expected Input dialog, got {other:?}"),
    }
    assert_eq!(
        dialog.submit(),
        ExtensionUiResponse::value("ui-input-1", "Ada")
    );

    let editor = request_from_line(
        r#"{"type":"extension_ui_request","id":"ui-editor-1","method":"editor","title":"Notes","value":"draft"}"#,
    );
    let mut dialog = PromptDialog::from_request(&editor);
    assert_eq!(dialog.method, "editor");
    match &mut dialog.kind {
        PromptDialogKind::Editor { text } => {
            assert_eq!(text, "draft");
            text.push_str(" + more");
        }
        other => panic!("expected Editor dialog, got {other:?}"),
    }
    assert_eq!(
        dialog.submit(),
        ExtensionUiResponse::value("ui-editor-1", "draft + more")
    );
}

/// Spec §5.4: timeout expiration is shown on the dialog and produces a cancelled response
/// (T12).
#[test]
#[ignore = "blocked by T12"]
fn expired_dialog_shows_expired_state_and_cancel_is_cancelled() {
    let mut dialog = PromptDialog::from_request(&ask_user_request());
    assert_eq!(dialog.state, DialogState::Open);

    dialog.mark_expired();
    assert_eq!(dialog.state, DialogState::Expired);
    assert_eq!(dialog.cancel(), ExtensionUiResponse::cancelled("ui-1"));
}

/// Spec §5.4: multiple dialogs form a FIFO queue with the head shown first (T12).
#[test]
#[ignore = "blocked by T12"]
fn dialog_queue_is_fifo() {
    let first = PromptDialog::from_request(&request_from_line(
        r#"{"type":"extension_ui_request","id":"ui-a","method":"confirm","title":"First"}"#,
    ));
    let second = PromptDialog::from_request(&request_from_line(
        r#"{"type":"extension_ui_request","id":"ui-b","method":"confirm","title":"Second"}"#,
    ));

    let mut queue = DialogQueue::new();
    assert!(queue.is_empty());
    queue.push(first);
    queue.push(second);
    assert_eq!(queue.len(), 2);
    assert_eq!(queue.front().map(|dialog| dialog.id.as_str()), Some("ui-a"));

    let removed = queue.remove("ui-a").expect("first dialog removed");
    assert_eq!(removed.id, "ui-a");
    assert_eq!(queue.front().map(|dialog| dialog.id.as_str()), Some("ui-b"));
    assert_eq!(queue.len(), 1);
}
