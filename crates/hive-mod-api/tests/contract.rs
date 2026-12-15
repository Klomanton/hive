use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use hive_mod_api::{
    idempotency_key, is_valid_module_id, is_valid_semver, validate_action_spec, ActionResult,
    ActionSpec, Capabilities, FetchResult, FieldKind, FieldSpec, Filter, Health, Item, ItemDetail,
    Module, ModuleError, Registry, SideEffect,
};
use serde_json::Value;

struct DummyModule {
    id: &'static str,
    version: &'static str,
    configure_calls: AtomicU32,
    last_config: Mutex<Option<toml::Value>>,
}

impl DummyModule {
    fn new(id: &'static str, version: &'static str) -> Self {
        Self {
            id,
            version,
            configure_calls: AtomicU32::new(0),
            last_config: Mutex::new(None),
        }
    }

    fn configure_calls(&self) -> u32 {
        self.configure_calls.load(Ordering::SeqCst)
    }

    fn last_config(&self) -> Option<toml::Value> {
        self.last_config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

impl Module for DummyModule {
    fn id(&self) -> &str {
        self.id
    }

    fn version(&self) -> &str {
        self.version
    }

    fn display_name(&self) -> &str {
        "Dummy"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            items: true,
            actions: false,
            refresh: true,
        }
    }

    fn fetch(&self, _filter: &Filter) -> Result<FetchResult, ModuleError> {
        Ok(FetchResult {
            items: Vec::new(),
            truncated: false,
        })
    }

    fn describe(&self, item_id: &str) -> Result<ItemDetail, ModuleError> {
        Err(ModuleError::NotFound(item_id.to_owned()))
    }

    fn actions(&self, _item: &Item) -> Vec<ActionSpec> {
        Vec::new()
    }

    fn perform(
        &self,
        _action: &str,
        _payload: &Value,
        _dry_run: bool,
    ) -> Result<ActionResult, ModuleError> {
        Err(ModuleError::Unavailable("dummy".to_owned()))
    }

    fn configure(&self, config: &toml::Value) -> Result<(), ModuleError> {
        self.configure_calls.fetch_add(1, Ordering::SeqCst);
        *self
            .last_config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(config.clone());
        Ok(())
    }

    fn health(&self) -> Health {
        Health::Ready
    }
}

fn dummy(id: &'static str, version: &'static str) -> Arc<dyn Module> {
    Arc::new(DummyModule::new(id, version))
}

#[test]
fn module_id_validation() {
    for valid in ["demo", "a", "nexus-1", "my_module", "0-x"] {
        assert!(is_valid_module_id(valid), "{valid} should be valid");
    }
    for invalid in ["", "Demo", "bad id", "bad/id", "проект", "a.b"] {
        assert!(!is_valid_module_id(invalid), "{invalid} should be invalid");
    }
}

#[test]
fn semver_validation() {
    for valid in ["1.0.0", "0.0.0", "10.20.30"] {
        assert!(is_valid_semver(valid), "{valid} should be valid");
    }
    for invalid in [
        "",
        "1",
        "1.2",
        "1.2.3.4",
        "v1.2.3",
        "1.2.x",
        "1..3",
        "1.2.3-beta",
    ] {
        assert!(!is_valid_semver(invalid), "{invalid} should be invalid");
    }
}

#[test]
fn empty_registry_works() {
    let registry = Registry::new();
    assert!(registry.is_empty());
    assert!(registry.ids().is_empty());
    assert!(registry.list().is_empty());
    assert!(registry.get("demo").is_none());
    assert!(registry.enabled(&["demo".to_owned()]).is_empty());
}

#[test]
fn registry_register_get_and_enabled_order() {
    let mut registry = Registry::new();
    registry
        .register(dummy("zeta", "1.0.0"))
        .expect("register zeta");
    registry
        .register(dummy("alpha", "2.3.4"))
        .expect("register alpha");
    assert!(!registry.is_empty());
    assert_eq!(registry.ids(), vec!["alpha".to_owned(), "zeta".to_owned()]);

    let alpha = registry.get("alpha").expect("alpha exists");
    assert_eq!(alpha.id(), "alpha");
    assert_eq!(alpha.version(), "2.3.4");
    assert_eq!(alpha.display_name(), "Dummy");
    assert_eq!(registry.list().len(), 2);

    let enabled = registry.enabled(&["zeta".to_owned(), "missing".to_owned(), "alpha".to_owned()]);
    let enabled_ids: Vec<String> = enabled.iter().map(|m| m.id().to_owned()).collect();
    assert_eq!(enabled_ids, vec!["zeta".to_owned(), "alpha".to_owned()]);
}

#[test]
fn configure_works_through_arc_dyn_module() {
    let mut registry = Registry::new();
    let module = Arc::new(DummyModule::new("demo", "1.0.0"));
    registry.register(module.clone()).expect("register demo");

    let config = toml::from_str::<toml::Value>("enabled = true").expect("toml");
    registry
        .get("demo")
        .expect("demo module")
        .configure(&config)
        .expect("configure through Arc<dyn Module>");

    assert_eq!(module.configure_calls(), 1);
    assert_eq!(module.last_config(), Some(config));
}

fn valid_action_spec() -> ActionSpec {
    ActionSpec {
        id: "comment".to_owned(),
        label: "Add comment".to_owned(),
        side_effect: SideEffect::Write,
        requires_confirmation: true,
        fields: vec![FieldSpec {
            id: "text".to_owned(),
            label: "Comment".to_owned(),
            kind: FieldKind::Text,
            required: true,
        }],
        idempotent_per: None,
        rate_limit_per_min: Some(5),
    }
}

#[test]
fn action_spec_validation_enforces_write_confirmation_and_field_ids() {
    let good = valid_action_spec();
    assert!(good.validate().is_ok());
    assert!(validate_action_spec(&good).is_ok());

    let mut bad_write = valid_action_spec();
    assert_eq!(bad_write.side_effect, SideEffect::Write);
    bad_write.requires_confirmation = false;
    assert!(matches!(bad_write.validate(), Err(ModuleError::Invalid(_))));
    assert!(matches!(
        validate_action_spec(&bad_write),
        Err(ModuleError::Invalid(_))
    ));

    let mut empty_id = valid_action_spec();
    empty_id.id.clear();
    assert!(matches!(empty_id.validate(), Err(ModuleError::Invalid(_))));

    let mut empty_label = valid_action_spec();
    empty_label.label = "   ".to_owned();
    assert!(matches!(
        empty_label.validate(),
        Err(ModuleError::Invalid(_))
    ));

    let mut empty_field_id = valid_action_spec();
    empty_field_id.fields[0].id.clear();
    assert!(matches!(
        empty_field_id.validate(),
        Err(ModuleError::Invalid(_))
    ));

    let mut duplicate_fields = valid_action_spec();
    let duplicate = duplicate_fields.fields[0].clone();
    duplicate_fields.fields.push(duplicate);
    assert!(matches!(
        duplicate_fields.validate(),
        Err(ModuleError::Invalid(_))
    ));
}

#[test]
fn registry_rejects_invalid_and_duplicates() {
    let mut registry = Registry::new();
    assert!(matches!(
        registry.register(dummy("Bad Id", "1.0.0")),
        Err(ModuleError::Invalid(_))
    ));
    assert!(matches!(
        registry.register(dummy("demo", "1.0")),
        Err(ModuleError::Invalid(_))
    ));
    assert!(registry.is_empty());

    registry
        .register(dummy("demo", "1.0.0"))
        .expect("first register");
    assert!(matches!(
        registry.register(dummy("demo", "2.0.0")),
        Err(ModuleError::Rejected(_))
    ));
    assert_eq!(registry.list().len(), 1);
}

#[test]
fn idempotency_key_is_stable_and_distinct() {
    let base = idempotency_key("demo", "demo-1", "comment", Some("day"), "2026-12-14");
    assert_eq!(base, "demo:demo-1:comment:day:2026-12-14".to_owned());
    assert_eq!(
        base,
        idempotency_key("demo", "demo-1", "comment", Some("day"), "2026-12-14")
    );

    assert_ne!(
        base,
        idempotency_key("demo2", "demo-1", "comment", Some("day"), "2026-12-14")
    );
    assert_ne!(
        base,
        idempotency_key("demo", "demo-2", "comment", Some("day"), "2026-12-14")
    );
    assert_ne!(
        base,
        idempotency_key("demo", "demo-1", "status.review", Some("day"), "2026-12-14")
    );
    assert_ne!(
        base,
        idempotency_key("demo", "demo-1", "comment", Some("session"), "2026-12-14")
    );
    assert_ne!(
        base,
        idempotency_key("demo", "demo-1", "comment", Some("day"), "2026-12-15")
    );
}

#[test]
fn idempotency_policy_mapping() {
    assert_eq!(
        idempotency_key("demo", "demo-1", "comment", Some("day"), "scope")
            .split(':')
            .nth(3),
        Some("day")
    );
    assert_eq!(
        idempotency_key("demo", "demo-1", "comment", Some("session"), "scope")
            .split(':')
            .nth(3),
        Some("session")
    );
    assert_eq!(
        idempotency_key("demo", "demo-1", "comment", None, "scope")
            .split(':')
            .nth(3),
        Some("once")
    );
    assert_ne!(
        idempotency_key("demo", "demo-1", "comment", None, "scope"),
        idempotency_key("demo", "demo-1", "comment", Some("day"), "scope")
    );
}
