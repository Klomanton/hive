//! Iced views of the hive GUI.
//!
//! Each module renders one page or widget: `topbar` (brand, section tabs, page actions),
//! `projects` (sidebar project/session list with filtering), `session_header` (fixed 50 px
//! session title/status/toggle bar), `session_context` (right-hand 312 px session context
//! panel), `session_tabs`, `console` (terminal canvas), `status`, `status_bar`,
//! `status_badge`, `history`, `subs`, `modules`,
//! `terminal`, `palette` (project palette), `command_palette` (Ctrl+K palette),
//! `shortcuts` (Ctrl+/ help overlay), `action_dialog`, `update_dialog` (update notice),
//! `folder_picker`, `select` (searchable select overlay), `settings` (overlay panel) and
//! `empty` (reusable empty-state card).

pub mod action_dialog;
pub mod command_palette;
pub mod console;
pub mod empty;
pub mod folder_picker;
pub mod history;
pub mod modules;
pub mod palette;
pub mod projects;
pub mod select;
pub mod session_context;
pub mod session_header;
pub mod session_tabs;
pub mod settings;
pub mod shortcuts;
pub mod status;
pub mod status_badge;
pub mod status_bar;
pub mod subs;
pub mod terminal;
pub mod topbar;
pub mod update_dialog;
