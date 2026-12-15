//! Test support for hive: a fake `pi --mode rpc` process and shared JSON fixtures.

pub mod fake_pi;
pub mod fixtures;
pub mod sandbox;
pub mod scenario;

pub use fake_pi::{binary_path, FakePi};
pub use fixtures::{
    bar_fixture, fixture_path, fixtures_dir, module_fixture, pi_fixture, read_lines, repo_path,
    repo_root, scenario_path, subs_fixture, write_session_file,
};
pub use sandbox::SandboxEnv;
pub use scenario::{Scenario, ScenarioError, Step};
