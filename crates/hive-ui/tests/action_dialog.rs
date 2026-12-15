use hive_mod_api::{
    ActionResult, ActionSpec, FieldKind, FieldSpec, Filter, Module, ModuleError, SideEffect,
};
use hive_mod_demo::DemoModule;
use hive_ui::action_dialog::{ActionDialog, ActionDialogState};
use serde_json::json;

fn demo_action(action_id: &str) -> ActionSpec {
    let module = DemoModule::new();
    let fetched = module
        .fetch(&Filter::default())
        .expect("demo fetch succeeds");
    let item = fetched
        .items
        .into_iter()
        .find(|item| item.id == "demo-1")
        .expect("demo-1 is present");
    module
        .actions(&item)
        .into_iter()
        .find(|action| action.id == action_id)
        .unwrap_or_else(|| panic!("demo action `{action_id}` is declared"))
}

fn custom_action(id: &str, fields: Vec<FieldSpec>) -> ActionSpec {
    ActionSpec {
        id: id.to_owned(),
        label: "Custom action".to_owned(),
        side_effect: SideEffect::Write,
        requires_confirmation: true,
        fields,
        idempotent_per: None,
        rate_limit_per_min: Some(5),
    }
}

/// Spec §9.2 / UC-5: the comment action renders a required text field and validation fails until
/// it is filled. Red skeleton.
#[test]
#[ignore = "blocked by T74"]
fn comment_action_requires_text_and_validates() {
    let mut dialog = ActionDialog::from_spec(demo_action("comment"));
    assert_eq!(dialog.state, ActionDialogState::Editing);
    assert!(dialog.requires_confirmation());

    let fields = dialog.fields();
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].spec.id, "text");
    assert_eq!(fields[0].spec.kind, FieldKind::Text);
    assert!(fields[0].spec.required);
    assert_eq!(fields[0].text, "");
    assert_eq!(fields[0].selected, None);

    assert!(dialog.validate().is_err());
    assert!(dialog.request_dry_run().is_err());
    assert_eq!(dialog.state, ActionDialogState::Editing);

    assert_eq!(dialog.set_text("text", "   "), Ok(()));
    assert!(dialog.validate().is_err());

    assert_eq!(dialog.set_text("text", "Working on it"), Ok(()));
    assert_eq!(dialog.validate(), Ok(()));
    assert_eq!(
        dialog.payload_preview().expect("valid payload"),
        json!({"text": "Working on it"})
    );
}

/// Spec §9.3: `status.in_progress` declares no fields and validates immediately. Red skeleton.
#[test]
#[ignore = "blocked by T74"]
fn in_progress_action_has_no_fields() {
    let dialog = ActionDialog::from_spec(demo_action("status.in_progress"));
    assert_eq!(dialog.state, ActionDialogState::Editing);
    assert!(dialog.fields().is_empty());
    assert_eq!(dialog.validate(), Ok(()));
    assert_eq!(dialog.payload_preview().expect("valid payload"), json!({}));
    assert!(dialog.requires_confirmation());
}

/// Spec §9.1: select fields render options and the selected index maps to the option string in
/// the payload preview. Red skeleton.
#[test]
#[ignore = "blocked by T74"]
fn select_field_maps_selected_index_to_option_value() {
    let spec = custom_action(
        "set_state",
        vec![FieldSpec {
            id: "state".to_owned(),
            label: "State".to_owned(),
            kind: FieldKind::Select {
                options: vec![
                    "todo".to_owned(),
                    "in_progress".to_owned(),
                    "review".to_owned(),
                ],
            },
            required: true,
        }],
    );
    let mut dialog = ActionDialog::from_spec(spec);
    let field = &dialog.fields()[0];
    assert_eq!(
        field.options(),
        [
            "todo".to_owned(),
            "in_progress".to_owned(),
            "review".to_owned()
        ]
        .as_slice()
    );
    assert_eq!(field.selected, None);
    assert!(dialog.validate().is_err());

    assert!(dialog.select("state", 3).is_err());
    assert!(dialog.validate().is_err());

    assert_eq!(dialog.select("state", 1), Ok(()));
    assert_eq!(dialog.fields()[0].selected, Some(1));
    assert_eq!(dialog.validate(), Ok(()));
    assert_eq!(
        dialog.payload_preview().expect("valid payload"),
        json!({"state": "in_progress"})
    );
}

/// Spec §9.1: duration fields accept minute/hour syntax and reject invalid values. Red skeleton.
#[test]
#[ignore = "blocked by T74"]
fn duration_field_validates_and_previews_minutes() {
    let spec = custom_action(
        "log_time",
        vec![FieldSpec {
            id: "duration".to_owned(),
            label: "Duration".to_owned(),
            kind: FieldKind::Duration,
            required: true,
        }],
    );
    let mut dialog = ActionDialog::from_spec(spec);
    assert_eq!(dialog.fields()[0].selected, None);
    assert!(dialog.validate().is_err());

    assert_eq!(dialog.set_text("duration", "abc"), Ok(()));
    assert!(dialog.validate().is_err());
    assert_eq!(dialog.set_text("duration", "0m"), Ok(()));
    assert!(dialog.validate().is_err());

    assert_eq!(dialog.set_text("duration", "45m"), Ok(()));
    assert_eq!(dialog.validate(), Ok(()));
    assert_eq!(
        dialog.payload_preview().expect("valid payload"),
        json!({"duration": 45})
    );

    assert_eq!(dialog.set_text("duration", "1h30m"), Ok(()));
    assert_eq!(dialog.validate(), Ok(()));
    assert_eq!(
        dialog.payload_preview().expect("valid payload"),
        json!({"duration": 90})
    );
}

/// Spec §9.2: a dry-run preview shows the payload and never transitions the dialog to Done.
/// Red skeleton.
#[test]
#[ignore = "blocked by T74"]
fn dry_run_preview_shows_payload_and_never_becomes_done() {
    let mut dialog = ActionDialog::from_spec(demo_action("comment"));
    dialog.set_text("text", "hello").expect("set comment text");

    let payload = dialog.request_dry_run().expect("dry-run request");
    assert_eq!(payload, json!({"text": "hello"}));
    assert_eq!(dialog.state, ActionDialogState::Previewing);
    assert_eq!(
        dialog.payload_preview().expect("payload remains available"),
        json!({"text": "hello"})
    );

    let dry_run_result = ActionResult {
        message: "dry run: comment on demo-1".to_owned(),
        dry_run: true,
        payload_preview: Some(json!({"module": "demo", "action": "comment"})),
    };
    let state = dialog.apply_result(Ok(dry_run_result));
    assert_eq!(state, ActionDialogState::Previewing);
    assert_eq!(dialog.state, ActionDialogState::Previewing);
    assert!(!matches!(dialog.state, ActionDialogState::Done(_)));
}

/// Spec §9.2: confirmation is only accepted after the dry-run preview; confirming from Editing
/// leaves the dialog unchanged. Red skeleton.
#[test]
#[ignore = "blocked by T74"]
fn confirm_from_editing_is_rejected() {
    let mut dialog = ActionDialog::from_spec(demo_action("status.in_progress"));
    assert_eq!(dialog.confirm(), ActionDialogState::Editing);
    assert_eq!(dialog.state, ActionDialogState::Editing);

    dialog.request_dry_run().expect("dry-run request");
    assert_eq!(dialog.state, ActionDialogState::Previewing);
    assert_eq!(dialog.confirm(), ActionDialogState::Submitting);
    assert_eq!(dialog.state, ActionDialogState::Submitting);
}

/// Spec §9.2 / UC-5: cancelling yields Cancelled and never Done, even if a late result arrives.
/// Red skeleton.
#[test]
#[ignore = "blocked by T74"]
fn cancel_yields_cancelled_and_never_done() {
    let mut editing = ActionDialog::from_spec(demo_action("status.in_progress"));
    assert_eq!(editing.cancel(), ActionDialogState::Cancelled);
    assert_eq!(editing.state, ActionDialogState::Cancelled);

    let late_result = ActionResult {
        message: "demo-1 moved to in_progress".to_owned(),
        dry_run: false,
        payload_preview: None,
    };
    assert_eq!(
        editing.apply_result(Ok(late_result)),
        ActionDialogState::Cancelled
    );
    assert!(!matches!(editing.state, ActionDialogState::Done(_)));

    let mut previewing = ActionDialog::from_spec(demo_action("status.review"));
    previewing.request_dry_run().expect("dry-run request");
    assert_eq!(previewing.cancel(), ActionDialogState::Cancelled);

    let mut submitting = ActionDialog::from_spec(demo_action("status.review"));
    submitting.request_dry_run().expect("dry-run request");
    submitting.confirm();
    assert_eq!(submitting.cancel(), ActionDialogState::Cancelled);
}

/// Spec §9.2: a module error moves the dialog to Failed with a human-readable reason. Red
/// skeleton.
#[test]
#[ignore = "blocked by T74"]
fn failed_result_yields_failed_with_reason() {
    let mut dialog = ActionDialog::from_spec(demo_action("comment"));
    dialog.set_text("text", "boom").expect("set comment text");
    dialog.request_dry_run().expect("dry-run request");
    dialog.confirm();

    let state = dialog.apply_result(Err(ModuleError::Failed(
        "intentional degradation: demo-error always fails".to_owned(),
    )));
    match &state {
        ActionDialogState::Failed(reason) => {
            assert!(reason.contains("intentional degradation: demo-error always fails"))
        }
        other => panic!("expected Failed state, got {other:?}"),
    }
    assert_eq!(dialog.state, state);
}

/// UC-5: a successful real result moves the dialog to Done with the module message. Red
/// skeleton.
#[test]
#[ignore = "blocked by T74"]
fn successful_result_yields_done_with_message() {
    let mut dialog = ActionDialog::from_spec(demo_action("status.in_progress"));
    dialog.request_dry_run().expect("dry-run request");
    assert_eq!(dialog.confirm(), ActionDialogState::Submitting);

    let state = dialog.apply_result(Ok(ActionResult {
        message: "demo-1 moved to in_progress".to_owned(),
        dry_run: false,
        payload_preview: None,
    }));
    assert_eq!(
        state,
        ActionDialogState::Done("demo-1 moved to in_progress".to_owned())
    );
    assert_eq!(
        dialog.state,
        ActionDialogState::Done("demo-1 moved to in_progress".to_owned())
    );
}

/// Spec §9.1: unknown field ids error on both `set_text` and `select`. Red skeleton.
#[test]
#[ignore = "blocked by T74"]
fn unknown_field_id_set_and_select_error() {
    let spec = custom_action(
        "combo",
        vec![
            FieldSpec {
                id: "text".to_owned(),
                label: "Text".to_owned(),
                kind: FieldKind::Text,
                required: false,
            },
            FieldSpec {
                id: "choice".to_owned(),
                label: "Choice".to_owned(),
                kind: FieldKind::Select {
                    options: vec!["a".to_owned(), "b".to_owned()],
                },
                required: false,
            },
        ],
    );
    let mut dialog = ActionDialog::from_spec(spec);

    let err = dialog
        .set_text("missing", "value")
        .expect_err("unknown field id errors");
    assert!(err.contains("missing"), "error names the field: {err}");

    let err = dialog
        .select("missing", 0)
        .expect_err("unknown field id errors");
    assert!(err.contains("missing"), "error names the field: {err}");

    assert!(dialog.set_text("choice", "a").is_err());
    assert!(dialog.select("text", 0).is_err());
}
