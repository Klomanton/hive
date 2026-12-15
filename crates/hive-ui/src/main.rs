//! `hive`: desktop GUI of the hive agent workspace.

fn main() -> iced::Result {
    if std::env::args()
        .skip(1)
        .any(|arg| arg == "--version" || arg == "-V")
    {
        println!("hive {}", hive_core::VERSION);
        return Ok(());
    }
    hive_ui::app::run()
}
