use hive_mod_api::{Filter, Module};
use hive_mod_demo::DemoModule;
use hive_ui::modules::{ItemRow, ModuleTab, ModuleTabState};

fn demo_tab() -> (DemoModule, ModuleTab) {
    let module = DemoModule::new();
    let fetched = module
        .fetch(&Filter::default())
        .expect("demo fetch succeeds");
    let mut tab = ModuleTab::new(module.id(), module.display_name());
    tab.set_items(fetched.items);
    (module, tab)
}

fn row_ids(rows: &[ItemRow]) -> Vec<&str> {
    rows.iter().map(|row| row.id.as_str()).collect()
}

/// UC-5 / spec §9.3: the demo module renders 20 fixture items grouped by subtitle in source
/// order. Red skeleton.
#[test]
#[ignore = "blocked by T73"]
fn demo_items_render_in_groups_and_preserve_order() {
    let (module, tab) = demo_tab();
    assert_eq!(module.id(), "demo");
    assert_eq!(tab.module_id, "demo");
    assert_eq!(tab.display_name, "Demo tasks");
    assert_eq!(
        tab.items().len(),
        20,
        "demo module fixture exposes 20 items"
    );

    let expected_ids = [
        "demo-1",
        "demo-2",
        "demo-3",
        "demo-4",
        "demo-5",
        "demo-6",
        "demo-7",
        "demo-8",
        "demo-9",
        "demo-10",
        "demo-11",
        "demo-12",
        "demo-13",
        "demo-14",
        "demo-15",
        "demo-16",
        "demo-17",
        "demo-18",
        "demo-19",
        "demo-error",
    ];
    assert_eq!(row_ids(&tab.items()), expected_ids);

    let groups = tab.groups();
    assert_eq!(groups.len(), 3);
    assert_eq!(groups[0].subtitle.as_deref(), Some("hive"));
    assert_eq!(groups[1].subtitle.as_deref(), Some("salistica"));
    assert_eq!(groups[2].subtitle.as_deref(), Some("infra"));
    assert_eq!(
        row_ids(&groups[0].items),
        vec!["demo-1", "demo-4", "demo-7", "demo-10", "demo-13", "demo-16", "demo-19"]
    );
    assert_eq!(
        row_ids(&groups[1].items),
        vec!["demo-2", "demo-5", "demo-8", "demo-11", "demo-14", "demo-17"]
    );
    assert_eq!(
        row_ids(&groups[2].items),
        vec![
            "demo-3",
            "demo-6",
            "demo-9",
            "demo-12",
            "demo-15",
            "demo-18",
            "demo-error"
        ]
    );
}

/// Spec §9.3 / §12: state, query and label filters narrow the visible rows. Red skeleton.
#[test]
#[ignore = "blocked by T73"]
fn filters_by_state_query_and_label() {
    let (_module, mut tab) = demo_tab();

    tab.state_filter = Some("review".to_owned());
    let review_rows = tab.items();
    assert_eq!(review_rows.len(), 6);
    assert!(review_rows
        .iter()
        .all(|row| row.state.as_deref() == Some("review")));
    assert_eq!(tab.groups().iter().map(|g| g.items.len()).sum::<usize>(), 6);

    tab.state_filter = None;
    tab.query = Some("QUOTA".to_owned());
    assert_eq!(row_ids(&tab.items()), vec!["demo-7"]);

    tab.query = Some("demo-2".to_owned());
    assert_eq!(row_ids(&tab.items()), vec!["demo-2"]);

    tab.query = None;
    tab.label_filter = Some("MODULES".to_owned());
    assert_eq!(row_ids(&tab.items()), vec!["demo-2", "demo-9", "demo-16"]);

    tab.query = Some("pipeline".to_owned());
    tab.label_filter = Some("ui".to_owned());
    assert!(tab.items().is_empty());
}

/// Spec §9.3: `demo-error` is present in the fixture and the truncated group exposes a marker.
/// Red skeleton.
#[test]
#[ignore = "blocked by T73"]
fn demo_error_item_and_truncated_marker() {
    let (_module, tab) = demo_tab();
    let rows = tab.items();
    let demo_error = rows
        .iter()
        .find(|row| row.id == "demo-error")
        .expect("demo-error item is present");
    assert_eq!(demo_error.title, "Intentional failure probe");
    assert_eq!(demo_error.subtitle.as_deref(), Some("infra"));
    assert!(demo_error.labels.iter().any(|label| label == "error"));

    assert!(tab.has_truncated_marker());
    let truncated = rows
        .iter()
        .find(|row| row.id == "demo-17")
        .expect("demo-17 is present");
    assert!(truncated.truncated_group);
    let regular = rows
        .iter()
        .find(|row| row.id == "demo-1")
        .expect("demo-1 is present");
    assert!(!regular.truncated_group);
}

/// UC-5 / spec §12: the agent prompt carries the module, item id, title and optional context.
/// Red skeleton.
#[test]
#[ignore = "blocked by T73"]
fn run_agent_prompt_contains_item_context() {
    let (_module, tab) = demo_tab();
    let prompt = tab
        .run_agent_prompt("demo-1")
        .expect("prompt for a loaded item");
    assert!(
        prompt.contains("demo"),
        "prompt mentions the module id: {prompt}"
    );
    assert!(
        prompt.contains("demo-1"),
        "prompt contains item id: {prompt}"
    );
    assert!(
        prompt.contains("Wire module tab into workspace"),
        "prompt contains item title: {prompt}"
    );
    assert!(
        prompt.contains("Subtitle: hive"),
        "prompt has subtitle: {prompt}"
    );
    assert!(prompt.contains("State: todo"), "prompt has state: {prompt}");
    assert!(prompt.contains("Module: demo"));
    assert!(prompt.contains("Item: demo-1"));
    assert!(prompt.contains("Title: Wire module tab into workspace"));
    assert!(tab.run_agent_prompt("no-such-item").is_none());
}

/// Spec §9.1 / §14: a module error only affects its own tab and keeps the reason visible. Red
/// skeleton.
#[test]
#[ignore = "blocked by T73"]
fn module_error_is_isolated_per_tab() {
    let (_module, mut demo) = demo_tab();
    let mut other = ModuleTab::new("other", "Other tasks");
    let other_item = hive_mod_api::Item {
        id: "other-1".to_owned(),
        title: "Other task".to_owned(),
        ..Default::default()
    };
    other.set_items(vec![other_item.clone()]);

    demo.set_error("fetch timed out after 3s");
    match &demo.state {
        ModuleTabState::Error(reason) => assert!(reason.contains("fetch timed out after 3s")),
        state => panic!("expected Error state, got {state:?}"),
    }
    assert!(demo
        .empty_text()
        .expect("error tab shows explanatory text")
        .contains("fetch timed out after 3s"));
    assert!(demo.items().is_empty());

    assert_eq!(other.state, ModuleTabState::Ready(vec![other_item]));
    assert_eq!(row_ids(&other.items()), vec!["other-1"]);
    assert!(other.empty_text().is_none());
}

/// Spec §12: loading, disabled and empty tabs show explanatory text instead of an empty list.
/// Red skeleton.
#[test]
#[ignore = "blocked by T73"]
fn empty_and_disabled_tabs_show_explanatory_text() {
    let mut tab = ModuleTab::new("demo", "Demo tasks");
    assert_eq!(tab.state, ModuleTabState::Loading);
    assert!(tab
        .empty_text()
        .expect("loading tab has explanatory text")
        .to_lowercase()
        .contains("loading"));

    tab.set_disabled();
    assert_eq!(tab.state, ModuleTabState::Disabled);
    assert!(tab
        .empty_text()
        .expect("disabled tab has explanatory text")
        .to_lowercase()
        .contains("disabled"));

    let mut empty = ModuleTab::new("empty", "Empty source");
    empty.set_items(Vec::new());
    assert_eq!(empty.state, ModuleTabState::Ready(Vec::new()));
    assert!(empty
        .empty_text()
        .expect("empty ready tab has explanatory text")
        .to_lowercase()
        .contains("no items"));
}

/// Spec §9.1 / §9.3: item rows expose the three action specs declared by the demo module. Red
/// skeleton.
#[test]
#[ignore = "blocked by T73"]
fn item_row_exposes_module_action_specs() {
    let (module, mut tab) = demo_tab();
    tab.set_actions(&module);

    let rows = tab.items();
    assert!(
        rows.iter().all(|row| row.actions.len() == 3),
        "every demo item exposes 3 actions"
    );

    let row = rows
        .iter()
        .find(|row| row.id == "demo-1")
        .expect("demo-1 is present");
    let action_ids: Vec<&str> = row.actions.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(
        action_ids,
        vec!["status.in_progress", "status.review", "comment"]
    );

    let comment = row
        .actions
        .iter()
        .find(|a| a.id == "comment")
        .expect("comment action");
    assert_eq!(comment.fields.len(), 1);
    assert_eq!(comment.fields[0].id, "text");
    assert!(comment.fields[0].required);
    assert!(comment.requires_confirmation);
}
