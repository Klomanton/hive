//! Method names of the v1 protocol, see spec §6.1.

pub const METHOD_HELLO: &str = "hello";
pub const METHOD_PROJECTS_LIST: &str = "projects.list";
pub const METHOD_PROJECTS_ADD: &str = "projects.add";
pub const METHOD_PROJECTS_REMOVE: &str = "projects.remove";
pub const METHOD_SESSIONS_LIST: &str = "sessions.list";
pub const METHOD_SESSIONS_CREATE: &str = "sessions.create";
pub const METHOD_SESSIONS_RESUME: &str = "sessions.resume";
pub const METHOD_SESSIONS_PROMPT: &str = "sessions.prompt";
pub const METHOD_SESSIONS_STEER: &str = "sessions.steer";
pub const METHOD_SESSIONS_FOLLOW_UP: &str = "sessions.follow_up";
pub const METHOD_SESSIONS_ABORT: &str = "sessions.abort";
pub const METHOD_SESSIONS_CLOSE: &str = "sessions.close";
pub const METHOD_SESSIONS_MESSAGES: &str = "sessions.messages";
pub const METHOD_SESSIONS_SET_MODEL: &str = "sessions.set_model";
pub const METHOD_SESSIONS_SET_THINKING: &str = "sessions.set_thinking";
pub const METHOD_SESSIONS_RENAME: &str = "sessions.rename";
pub const METHOD_SESSIONS_TERMINAL: &str = "sessions.terminal";
pub const METHOD_SESSIONS_INPUT: &str = "sessions.input";
pub const METHOD_SESSIONS_RESIZE: &str = "sessions.resize";
pub const METHOD_STATE_SNAPSHOT: &str = "state.snapshot";
pub const METHOD_EVENTS_SUBSCRIBE: &str = "events.subscribe";
pub const METHOD_SUBS_STATUS: &str = "subs.status";
pub const METHOD_MODULES_LIST: &str = "modules.list";
pub const METHOD_MODULES_ITEMS: &str = "modules.items";
pub const METHOD_MODULES_ITEM: &str = "modules.item";
pub const METHOD_MODULES_ACT: &str = "modules.act";
pub const METHOD_MODULES_CONFIGURE: &str = "modules.configure";
pub const METHOD_SETTINGS_APPLY: &str = "settings.apply";
pub const METHOD_NOTIFY_TEST: &str = "notify.test";
pub const METHOD_DAEMON_SHUTDOWN: &str = "daemon.shutdown";

/// All methods implemented by protocol version 1.
pub const METHODS: &[&str] = &[
    METHOD_HELLO,
    METHOD_PROJECTS_LIST,
    METHOD_PROJECTS_ADD,
    METHOD_PROJECTS_REMOVE,
    METHOD_SESSIONS_LIST,
    METHOD_SESSIONS_CREATE,
    METHOD_SESSIONS_RESUME,
    METHOD_SESSIONS_PROMPT,
    METHOD_SESSIONS_STEER,
    METHOD_SESSIONS_FOLLOW_UP,
    METHOD_SESSIONS_ABORT,
    METHOD_SESSIONS_CLOSE,
    METHOD_SESSIONS_MESSAGES,
    METHOD_SESSIONS_SET_MODEL,
    METHOD_SESSIONS_SET_THINKING,
    METHOD_SESSIONS_RENAME,
    METHOD_SESSIONS_TERMINAL,
    METHOD_SESSIONS_INPUT,
    METHOD_SESSIONS_RESIZE,
    METHOD_STATE_SNAPSHOT,
    METHOD_EVENTS_SUBSCRIBE,
    METHOD_SUBS_STATUS,
    METHOD_MODULES_LIST,
    METHOD_MODULES_ITEMS,
    METHOD_MODULES_ITEM,
    METHOD_MODULES_ACT,
    METHOD_MODULES_CONFIGURE,
    METHOD_SETTINGS_APPLY,
    METHOD_NOTIFY_TEST,
    METHOD_DAEMON_SHUTDOWN,
];

pub fn is_known_method(method: &str) -> bool {
    METHODS.contains(&method)
}
