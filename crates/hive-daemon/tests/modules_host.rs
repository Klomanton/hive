use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hive_daemon::modules::host::{ModuleHost, DEFAULT_TIMEOUT};
use hive_mod_api::{
    ActionResult, ActionSpec, Capabilities, FetchResult, Filter, Health, Item, ItemDetail, Module,
    ModuleError, Registry,
};
use serde_json::Value;

#[derive(Debug, Clone, Copy)]
enum Behavior {
    Healthy,
    PanicFetch,
    HangFetch,
    UnavailableHealth,
    PanicFirstDescribe,
}

struct DummyModule {
    id: &'static str,
    behavior: Behavior,
    describe_calls: AtomicUsize,
}

impl DummyModule {
    fn new(id: &'static str, behavior: Behavior) -> Self {
        Self {
            id,
            behavior,
            describe_calls: AtomicUsize::new(0),
        }
    }
}

impl Module for DummyModule {
    fn id(&self) -> &str {
        self.id
    }

    fn version(&self) -> &str {
        "1.0.0"
    }

    fn display_name(&self) -> &str {
        "Dummy module"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            items: true,
            actions: false,
            refresh: true,
        }
    }

    fn fetch(&self, _filter: &Filter) -> Result<FetchResult, ModuleError> {
        match self.behavior {
            Behavior::PanicFetch => panic!("intentional fetch panic"),
            Behavior::HangFetch => {
                std::thread::sleep(Duration::from_secs(10));
                Ok(FetchResult {
                    items: vec![Item {
                        id: format!("{}-late", self.id),
                        title: "Late item".to_owned(),
                        ..Item::default()
                    }],
                    truncated: false,
                })
            }
            _ => Ok(FetchResult {
                items: vec![Item {
                    id: format!("{}-1", self.id),
                    title: format!("Item from {}", self.id),
                    ..Item::default()
                }],
                truncated: false,
            }),
        }
    }

    fn describe(&self, item_id: &str) -> Result<ItemDetail, ModuleError> {
        if matches!(self.behavior, Behavior::PanicFirstDescribe) {
            let call = self.describe_calls.fetch_add(1, Ordering::SeqCst);
            if call == 0 {
                panic!("intentional describe panic");
            }
        }
        Ok(ItemDetail {
            item: Item {
                id: item_id.to_owned(),
                title: format!("Item {item_id}"),
                ..Item::default()
            },
            description: format!("Description of {item_id}"),
            fields: Vec::new(),
            actions: Vec::new(),
        })
    }

    fn actions(&self, _item: &Item) -> Vec<ActionSpec> {
        Vec::new()
    }

    fn perform(
        &self,
        _action: &str,
        _payload: &Value,
        dry_run: bool,
    ) -> Result<ActionResult, ModuleError> {
        Ok(ActionResult {
            message: "performed".to_owned(),
            dry_run,
            payload_preview: None,
        })
    }

    fn configure(&self, _config: &toml::Value) -> Result<(), ModuleError> {
        Ok(())
    }

    fn health(&self) -> Health {
        match self.behavior {
            Behavior::UnavailableHealth => Health::Unavailable("source is offline".to_owned()),
            _ => Health::Ready,
        }
    }
}

fn host_with(modules: Vec<Arc<dyn Module>>) -> ModuleHost {
    let mut registry = Registry::new();
    for module in modules {
        registry.register(module).expect("register dummy module");
    }
    ModuleHost::new(Arc::new(registry))
}

#[test]
#[ignore = "blocked by T72"]
fn panicking_module_fetch_is_isolated_and_empty_registry_is_empty() {
    assert_eq!(DEFAULT_TIMEOUT, Duration::from_secs(3));

    let empty = host_with(Vec::new());
    assert!(empty.list().is_empty());
    assert!(empty.is_empty());

    let panic_module: Arc<dyn Module> = Arc::new(DummyModule::new("panic", Behavior::PanicFetch));
    let healthy: Arc<dyn Module> = Arc::new(DummyModule::new("healthy", Behavior::Healthy));
    let host = host_with(vec![panic_module, healthy]);

    let err = host
        .call_fetch("panic", &Filter::default(), Duration::from_secs(1))
        .expect_err("panicking fetch must return an error");
    assert!(
        matches!(err, ModuleError::Failed(ref message) if message.contains("intentional fetch panic")),
        "unexpected panic error: {err:?}"
    );

    let fetched = host
        .call_fetch("healthy", &Filter::default(), Duration::from_secs(1))
        .expect("healthy module still fetches");
    assert_eq!(fetched.items.len(), 1);
    assert_eq!(fetched.items[0].id, "healthy-1");
}

#[test]
#[ignore = "blocked by T72"]
fn hanging_module_fetch_times_out_within_deadline() {
    let hang: Arc<dyn Module> = Arc::new(DummyModule::new("hang", Behavior::HangFetch));
    let host = host_with(vec![hang]);

    let started = Instant::now();
    let err = host
        .call_fetch("hang", &Filter::default(), Duration::from_millis(100))
        .expect_err("hanging fetch must time out");
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(2),
        "timeout took too long: {elapsed:?}"
    );
    assert!(
        matches!(err, ModuleError::Unavailable(ref message) if message.contains("timed out")),
        "unexpected timeout error: {err:?}"
    );
}

#[test]
#[ignore = "blocked by T72"]
fn unavailable_health_surfaces_in_module_list() {
    let offline: Arc<dyn Module> =
        Arc::new(DummyModule::new("offline", Behavior::UnavailableHealth));
    let host = host_with(vec![offline]);

    let modules = host.list();
    assert_eq!(modules.len(), 1);
    let info = &modules[0];
    assert_eq!(info.id, "offline");
    assert_eq!(info.version, "1.0.0");
    assert_eq!(info.display_name, "Dummy module");
    assert!(info.enabled);
    assert_eq!(
        info.health,
        Health::Unavailable("source is offline".to_owned())
    );
}

#[test]
#[ignore = "blocked by T72"]
fn panicking_describe_does_not_take_down_host() {
    let flaky: Arc<dyn Module> = Arc::new(DummyModule::new("flaky", Behavior::PanicFirstDescribe));
    let host = host_with(vec![flaky]);

    let err = host
        .call_describe("flaky", "item-1", Duration::from_secs(1))
        .expect_err("first describe panics");
    assert!(
        matches!(err, ModuleError::Failed(ref message) if message.contains("intentional describe panic")),
        "unexpected describe panic error: {err:?}"
    );

    let detail = host
        .call_describe("flaky", "item-1", Duration::from_secs(1))
        .expect("second describe works after a panic");
    assert_eq!(detail.item.id, "item-1");
    assert_eq!(detail.description, "Description of item-1");
    assert_eq!(host.list().len(), 1);
}
