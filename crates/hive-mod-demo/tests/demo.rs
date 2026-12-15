use hive_mod_api::{Filter, Health, Module, ModuleError, SideEffect};
use hive_mod_demo::DemoModule;
use serde_json::json;

fn module() -> DemoModule {
    DemoModule::new()
}

#[test]
fn fetch_returns_all_fixture_items() {
    let module = module();
    let result = module.fetch(&Filter::default()).expect("fetch");
    assert_eq!(result.items.len(), 20);
    assert!(!result.truncated);
    let ids: Vec<&str> = result.items.iter().map(|item| item.id.as_str()).collect();
    assert!(ids.contains(&"demo-1"));
    assert!(ids.contains(&"demo-19"));
    assert!(ids.contains(&"demo-error"));
    assert!(result.items.iter().any(|item| item.truncated_group));
}

#[test]
fn fetch_query_filter_narrows_items() {
    let module = module();
    let result = module
        .fetch(&Filter {
            query: Some("DEMO-ERROR".to_owned()),
            group: None,
        })
        .expect("filtered fetch");
    assert_eq!(result.items.len(), 1);
    assert_eq!(result.items[0].id, "demo-error");

    let by_title = module
        .fetch(&Filter {
            query: Some("pipeline stepper".to_owned()),
            group: None,
        })
        .expect("title fetch");
    assert_eq!(by_title.items.len(), 1);
    assert_eq!(by_title.items[0].id, "demo-6");

    let by_group = module
        .fetch(&Filter {
            query: None,
            group: Some("salistica".to_owned()),
        })
        .expect("group fetch");
    assert!(!by_group.items.is_empty());
    assert!(by_group
        .items
        .iter()
        .all(|item| item.subtitle.as_deref() == Some("salistica")));
}

#[test]
fn describe_known_item_has_three_actions() {
    let module = module();
    let detail = module.describe("demo-1").expect("describe demo-1");
    assert_eq!(detail.item.id, "demo-1");
    assert!(!detail.description.is_empty());
    assert_eq!(detail.actions.len(), 3);
    let ids: Vec<&str> = detail.actions.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, vec!["status.in_progress", "status.review", "comment"]);

    let comment = &detail.actions[2];
    assert_eq!(comment.side_effect, SideEffect::Write);
    assert!(comment.requires_confirmation);
    assert_eq!(comment.idempotent_per, None);
    assert_eq!(comment.rate_limit_per_min, Some(5));
    assert_eq!(comment.fields.len(), 1);
    assert_eq!(comment.fields[0].id, "text");
    assert!(comment.fields[0].required);
}

#[test]
fn describe_unknown_item_is_not_found() {
    let module = module();
    assert!(matches!(
        module.describe("missing"),
        Err(ModuleError::NotFound(_))
    ));
}

#[test]
fn all_write_actions_require_confirmation() {
    let module = module();
    let items = module.fetch(&Filter::default()).expect("fetch").items;
    for item in &items {
        for action in module.actions(item) {
            let validation = action.validate();
            assert!(
                validation.is_ok(),
                "action {} on {} must satisfy ActionSpec::validate: {validation:?}",
                action.id,
                item.id
            );
            if action.side_effect == SideEffect::Write {
                assert!(
                    action.requires_confirmation,
                    "action {} on {} must require confirmation",
                    action.id, item.id
                );
            }
            assert_eq!(action.rate_limit_per_min, Some(5));
        }
    }
}

#[test]
fn dry_run_does_not_mutate_state() {
    let module = module();
    let before = module.describe("demo-1").expect("describe").item;
    assert_eq!(before.state.as_deref(), Some("todo"));

    let result = module
        .perform("status.in_progress", &json!({"item_id": "demo-1"}), true)
        .expect("dry run");
    assert!(result.dry_run);
    assert!(result.payload_preview.is_some());

    let after = module.describe("demo-1").expect("describe").item;
    assert_eq!(after.state.as_deref(), Some("todo"));
    let fetched = module.fetch(&Filter::default()).expect("fetch");
    assert_eq!(
        fetched
            .items
            .iter()
            .find(|i| i.id == "demo-1")
            .and_then(|i| i.state.as_deref()),
        Some("todo")
    );
}

#[test]
fn real_perform_updates_state_in_fetch_and_describe() {
    let module = module();
    let result = module
        .perform("status.in_progress", &json!({"item_id": "demo-1"}), false)
        .expect("perform status");
    assert!(!result.dry_run);
    assert!(result.message.contains("demo-1"));
    assert_eq!(
        module
            .describe("demo-1")
            .expect("describe")
            .item
            .state
            .as_deref(),
        Some("in_progress")
    );
    let fetched = module.fetch(&Filter::default()).expect("fetch");
    assert_eq!(
        fetched
            .items
            .iter()
            .find(|i| i.id == "demo-1")
            .and_then(|i| i.state.as_deref()),
        Some("in_progress")
    );

    module
        .perform("status.review", &json!({"item_id": "demo-1"}), false)
        .expect("perform review");
    assert_eq!(
        module
            .describe("demo-1")
            .expect("describe")
            .item
            .state
            .as_deref(),
        Some("review")
    );
}

#[test]
fn demo_error_perform_fails() {
    let module = module();
    let err = module
        .perform(
            "status.in_progress",
            &json!({"item_id": "demo-error"}),
            false,
        )
        .expect_err("demo-error must fail");
    assert!(matches!(err, ModuleError::Failed(_)));
    assert!(err.to_string().contains("intentional"));
}

#[test]
fn comment_requires_text() {
    let module = module();
    assert!(matches!(
        module.perform("comment", &json!({"item_id": "demo-1"}), false),
        Err(ModuleError::Invalid(_))
    ));
    assert!(matches!(
        module.perform(
            "comment",
            &json!({"item_id": "demo-1", "text": "   "}),
            false
        ),
        Err(ModuleError::Invalid(_))
    ));

    let result = module
        .perform(
            "comment",
            &json!({"item_id": "demo-1", "text": "Looks good"}),
            false,
        )
        .expect("comment");
    assert!(!result.dry_run);
    assert!(result.message.contains("Looks good"));
}

#[test]
fn unknown_action_and_item_fail() {
    let module = module();
    assert!(module
        .perform("bogus", &json!({"item_id": "demo-1"}), false)
        .is_err());
    assert!(matches!(
        module.perform("status.review", &json!({"item_id": "nope"}), false),
        Err(ModuleError::NotFound(_))
    ));
    assert!(module.perform("status.review", &json!({}), false).is_err());
}

#[test]
fn configure_validates_items_per_refresh() {
    let module = module();
    let ok = toml::from_str::<toml::Value>("items_per_refresh = 20").expect("toml");
    module.configure(&ok).expect("20 is valid");

    for invalid in [0, 1000] {
        let value =
            toml::from_str::<toml::Value>(&format!("items_per_refresh = {invalid}")).expect("toml");
        assert!(
            matches!(module.configure(&value), Err(ModuleError::Invalid(_))),
            "{invalid} must be rejected"
        );
    }

    let not_int = toml::from_str::<toml::Value>("items_per_refresh = \"twenty\"").expect("toml");
    assert!(matches!(
        module.configure(&not_int),
        Err(ModuleError::Invalid(_))
    ));
}

#[test]
fn health_is_ready() {
    let module = module();
    assert_eq!(module.health(), Health::Ready);
}

#[test]
fn fixture_is_valid_json_with_twenty_entries() {
    let path = hive_testkit::module_fixture("demo_items.json");
    let text = std::fs::read_to_string(&path).expect("read fixture");
    let value: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
    let items = value.as_array().expect("array");
    assert_eq!(items.len(), 20);
    assert!(items.iter().any(|item| item["id"] == "demo-error"));
    assert!(items.iter().any(|item| item["id"] == "demo-1"));
    assert!(items.iter().any(|item| item["id"] == "demo-19"));
}
