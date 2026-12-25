use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use hive_daemon::modules::cache::ModuleCache;
use hive_daemon::modules::host::{ModuleHost, DEFAULT_TIMEOUT};
use hive_mod_api::{
    ActionResult, ActionSpec, Capabilities, FetchResult, Filter, Health, Item, ItemDetail, Module,
    ModuleError, Registry,
};
use hive_mod_demo::DemoModule;
use hive_store::Store;
use serde_json::Value;

struct StubModule {
    id: &'static str,
    fetch_count: AtomicUsize,
    fail: AtomicBool,
    truncated_group: bool,
}

impl StubModule {
    fn new(id: &'static str, truncated_group: bool) -> Self {
        Self {
            id,
            fetch_count: AtomicUsize::new(0),
            fail: AtomicBool::new(false),
            truncated_group,
        }
    }

    fn fetch_count(&self) -> usize {
        self.fetch_count.load(Ordering::SeqCst)
    }

    fn set_failing(&self, fail: bool) {
        self.fail.store(fail, Ordering::SeqCst);
    }
}

impl Module for StubModule {
    fn id(&self) -> &str {
        self.id
    }

    fn version(&self) -> &str {
        "1.0.0"
    }

    fn display_name(&self) -> &str {
        "Stub module"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            items: true,
            actions: false,
            refresh: true,
        }
    }

    fn fetch(&self, _filter: &Filter) -> Result<FetchResult, ModuleError> {
        self.fetch_count.fetch_add(1, Ordering::SeqCst);
        if self.fail.load(Ordering::SeqCst) {
            return Err(ModuleError::Unavailable("offline source".to_owned()));
        }
        Ok(FetchResult {
            items: vec![Item {
                id: format!("{}-1", self.id),
                title: format!("Item from {}", self.id),
                truncated_group: self.truncated_group,
                ..Item::default()
            }],
            truncated: self.truncated_group,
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
        Health::Ready
    }
}

fn temp_store() -> (tempfile::TempDir, Arc<Mutex<Store>>) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open(dir.path().join("hive.db")).expect("open store");
    (dir, Arc::new(Mutex::new(store)))
}

fn host_with(module: Arc<dyn Module>) -> Arc<ModuleHost> {
    let mut registry = Registry::new();
    registry.register(module).expect("register module");
    Arc::new(ModuleHost::new(Arc::new(registry)))
}

#[test]
fn refresh_stores_demo_items_and_items_reads_them_back() {
    assert_eq!(DEFAULT_TIMEOUT, std::time::Duration::from_secs(3));
    let (_dir, store) = temp_store();
    let demo: Arc<dyn Module> = Arc::new(DemoModule::new());
    let host = host_with(demo);
    let cache = ModuleCache::new(Arc::clone(&store));

    let items = cache
        .refresh(&host, "demo", &Filter::default(), 1_000)
        .expect("refresh demo");
    assert_eq!(items.len(), 20);
    assert_eq!(items[0].id, "demo-1");

    let cached = cache.items("demo").expect("cached demo items");
    assert_eq!(cached.len(), 20);
    assert_eq!(cached[0].id, "demo-1");
    assert_eq!(
        store
            .lock()
            .expect("store lock")
            .module_items_fetched_at("demo")
            .expect("fetched_at"),
        Some(1_000)
    );
}

#[test]
fn fresh_cache_skips_fetch_and_expired_cache_refetches() {
    let (_dir, store) = temp_store();
    let stub = Arc::new(StubModule::new("counter", false));
    let module: Arc<dyn Module> = stub.clone();
    let host = host_with(module);
    let cache = ModuleCache::new(store);

    let first = cache
        .items_or_fetch(&host, "counter", &Filter::default(), 1_000)
        .expect("initial fetch");
    assert_eq!(first.items.len(), 1);
    assert!(!first.from_cache);
    assert!(!first.stale);
    assert!(first.error.is_none());
    assert_eq!(stub.fetch_count(), 1);

    let fresh = cache
        .items_or_fetch(&host, "counter", &Filter::default(), 1_030)
        .expect("fresh cache lookup");
    assert_eq!(fresh.items.len(), 1);
    assert!(fresh.from_cache);
    assert!(!fresh.stale);
    assert!(fresh.error.is_none());
    assert_eq!(stub.fetch_count(), 1, "fresh cache must skip fetch");

    let expired = cache
        .items_or_fetch(&host, "counter", &Filter::default(), 1_100)
        .expect("expired cache refetches");
    assert_eq!(expired.items.len(), 1);
    assert!(!expired.from_cache);
    assert!(!expired.stale);
    assert_eq!(stub.fetch_count(), 2, "expired cache must refetch");
}

#[test]
fn failing_module_returns_stale_cached_snapshot_and_reports_error() {
    let (_dir, store) = temp_store();
    let stub = Arc::new(StubModule::new("flaky", true));
    let module: Arc<dyn Module> = stub.clone();
    let host = host_with(module);
    let cache = ModuleCache::new(store);

    let seeded = cache
        .items_or_fetch(&host, "flaky", &Filter::default(), 1_000)
        .expect("seed cache");
    assert_eq!(seeded.items.len(), 1);
    assert!(seeded.items[0].truncated_group);
    assert_eq!(stub.fetch_count(), 1);

    stub.set_failing(true);
    let degraded = cache
        .items_or_fetch(&host, "flaky", &Filter::default(), 1_100)
        .expect("cached snapshot is served on failure");
    assert_eq!(degraded.items.len(), 1);
    assert_eq!(degraded.items[0].id, "flaky-1");
    assert!(
        degraded.items[0].truncated_group,
        "snapshot must be preserved"
    );
    assert!(degraded.stale, "failed refresh must mark snapshot stale");
    assert!(
        matches!(degraded.error, Some(ModuleError::Unavailable(ref message)) if message.contains("offline source")),
        "unexpected degradation error: {:?}",
        degraded.error
    );
    assert_eq!(stub.fetch_count(), 2);
}

#[test]
fn unknown_module_is_an_error() {
    let (_dir, store) = temp_store();
    let demo: Arc<dyn Module> = Arc::new(DemoModule::new());
    let host = host_with(demo);
    let cache = ModuleCache::new(store);

    let err = cache
        .items_or_fetch(&host, "missing", &Filter::default(), 1_000)
        .expect_err("unknown module must be an error");
    assert!(matches!(err, ModuleError::NotFound(_)), "err = {err:?}");
}

#[test]
fn filtered_refresh_keeps_full_snapshot_and_filters_on_read() {
    let (_dir, store) = temp_store();
    let demo: Arc<dyn Module> = Arc::new(DemoModule::new());
    let host = host_with(demo);
    let cache = ModuleCache::new(Arc::clone(&store));

    let group_filter = Filter {
        query: None,
        group: Some("HIVE".to_owned()),
    };
    let filtered = cache
        .refresh(&host, "demo", &group_filter, 1_000)
        .expect("filtered refresh");
    assert!(!filtered.is_empty());
    assert!(filtered.iter().all(|item| item
        .subtitle
        .as_deref()
        .is_some_and(|subtitle| subtitle.to_lowercase().contains("hive"))));

    let snapshot = cache.items("demo").expect("cached snapshot");
    assert_eq!(
        snapshot.len(),
        20,
        "filtered refresh must keep the full unfiltered snapshot"
    );

    let cached = cache
        .items_or_fetch(&host, "demo", &group_filter, 1_010)
        .expect("fresh filtered cache lookup");
    assert!(cached.from_cache);
    assert!(!cached.stale);
    assert_eq!(cached.items.len(), filtered.len());
    assert!(cached.items.iter().all(|item| item
        .subtitle
        .as_deref()
        .is_some_and(|subtitle| subtitle.to_lowercase().contains("hive"))));

    let query_filter = Filter {
        query: Some("DEMO-1".to_owned()),
        group: None,
    };
    let queried = cache
        .items_or_fetch(&host, "demo", &query_filter, 1_020)
        .expect("query filtered cache lookup");
    assert!(queried.from_cache);
    assert!(!queried.items.is_empty());
    assert!(queried.items.iter().all(|item| {
        item.title.to_lowercase().contains("demo-1") || item.id.to_lowercase().contains("demo-1")
    }));
    assert_eq!(cache.items("demo").expect("snapshot").len(), 20);
}

#[test]
fn failed_refresh_stale_fallback_keeps_filter_applied() {
    let (_dir, store) = temp_store();
    let stub = Arc::new(StubModule::new("flaky", true));
    let module: Arc<dyn Module> = stub.clone();
    let host = host_with(module);
    let cache = ModuleCache::new(store);

    cache
        .refresh(&host, "flaky", &Filter::default(), 1_000)
        .expect("seed snapshot");
    stub.set_failing(true);

    let matching = Filter {
        query: Some("flaky-1".to_owned()),
        group: None,
    };
    let stale = cache
        .refresh_or_stale(&host, "flaky", &matching, 1_100)
        .expect("stale fallback with filter");
    assert!(stale.stale);
    assert!(stale.from_cache);
    assert_eq!(stale.items.len(), 1);
    assert_eq!(stale.items[0].id, "flaky-1");
    assert!(stale.error.is_some());

    let excluded = Filter {
        query: Some("no-such-item".to_owned()),
        group: None,
    };
    let stale_filtered = cache
        .refresh_or_stale(&host, "flaky", &excluded, 1_200)
        .expect("stale fallback with non-matching filter");
    assert!(stale_filtered.stale);
    assert!(
        stale_filtered.items.is_empty(),
        "filter must be applied to the stale snapshot: {:?}",
        stale_filtered.items
    );
    assert!(cache
        .items_filtered("flaky", &excluded)
        .expect("filtered snapshot read")
        .is_empty());
}
