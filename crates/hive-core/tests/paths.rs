use hive_core::paths::Paths;

#[test]
fn paths_honour_env_overrides() {
    // This test mutates process-wide environment variables, so it must remain the only one
    // in this test binary that does so.
    let dir = tempfile::tempdir().expect("tempdir");
    let base = dir.path();
    std::env::set_var("HIVE_CONFIG_DIR", base.join("cfg"));
    std::env::set_var("HIVE_DATA_DIR", base.join("data"));
    std::env::set_var("HIVE_STATE_DIR", base.join("state"));
    std::env::set_var("HIVE_RUNTIME_DIR", base.join("run"));

    let paths = Paths::from_env().expect("paths resolve");

    assert_eq!(paths.config_dir, base.join("cfg"));
    assert_eq!(paths.config_file, base.join("cfg").join("config.toml"));
    assert_eq!(paths.data_dir, base.join("data"));
    assert_eq!(paths.db_file, base.join("data").join("hive.db"));
    assert_eq!(paths.logs_dir, base.join("data").join("logs"));
    assert_eq!(paths.state_dir, base.join("state"));
    assert_eq!(paths.status_file, base.join("state").join("status.json"));
    assert_eq!(paths.runtime_dir, base.join("run"));
    assert_eq!(paths.socket_file, base.join("run").join("hived.sock"));
    assert_eq!(paths.pid_file, base.join("run").join("hived.pid"));
}
