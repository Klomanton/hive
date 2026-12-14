//! Test support for hive: a fake `pi --mode rpc` process and shared JSON fixtures.

pub mod fake_pi;
pub mod fixtures;
pub mod scenario;

pub use fake_pi::{binary_path, FakePi};
pub use fixtures::{
    fixture_path, fixtures_dir, pi_fixture, read_lines, scenario_path, write_session_file,
};
pub use scenario::{Scenario, ScenarioError, Step};
