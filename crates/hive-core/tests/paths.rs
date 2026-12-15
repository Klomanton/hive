use hive_core::paths::Paths;
use hive_testkit::SandboxEnv;

#[test]
fn paths_honour_env_overrides() {
    // SandboxEnv sets the four HIVE_*_DIR overrides, serializes env mutation and restores the
    // previous values on drop.
    let env = SandboxEnv::new();

    let paths = Paths::from_env().expect("paths resolve");

    assert_eq!(paths.config_dir, env.config_dir());
    assert_eq!(paths.config_file, env.config_dir().join("config.toml"));
    assert_eq!(paths.data_dir, env.data_dir());
    assert_eq!(paths.db_file, env.db_file());
    assert_eq!(paths.logs_dir, env.data_dir().join("logs"));
    assert_eq!(paths.state_dir, env.state_dir());
    assert_eq!(paths.status_file, env.state_dir().join("status.json"));
    assert_eq!(paths.runtime_dir, env.runtime_dir());
    assert_eq!(paths.socket_file, env.socket_file());
    assert_eq!(paths.pid_file, env.runtime_dir().join("hived.pid"));
}
