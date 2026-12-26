//! Generic three-state command responder chain for `AppHost`.
//!
//! Resolves semantic commands along `Component -> Parent -> ContentHost -> Container -> Window -> Application`
//! using the exact same pure query rules for menu validation, shortcuts, explicit targets,
//! and programmatic dispatch. Contains no product, Agent, or document-ID heuristics.

use anyhow::Result;
use tekes_ui_controls::composition::ComponentId;

pub use tekes_ui_controls::composition::CommandStatus;

/// Standard `Cmd+W` / `File -> Close` command routed through the responder chain.
pub const CLOSE_COMMAND: u64 = 0x434C_4F53;

/// Origin of a command query or dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CommandSource {
    Menu,
    Shortcut,
    Toolbar,
    Accessibility,
    Programmatic,
}

/// Optional explicit object target bound to a menu action, accessibility action, or toolbar item.
/// Explicit targets never drift to focus or fall back to unrelated siblings on staleness.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ExplicitCommandTarget {
    Component {
        window_id: u64,
        container_id: String,
        panel_instance: u64,
        component: ComponentId,
        mount: u64,
    },
    Container {
        window_id: u64,
        container_id: String,
        panel_instance: u64,
    },
    Window {
        window_id: u64,
    },
}

impl ExplicitCommandTarget {
    pub fn window_id(&self) -> u64 {
        match self {
            Self::Component { window_id, .. }
            | Self::Container { window_id, .. }
            | Self::Window { window_id } => *window_id,
        }
    }
}

/// Exact owner that answered a command query with `Enabled` or `Disabled`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandOwner {
    Component {
        container_id: String,
        panel_instance: u64,
        component: ComponentId,
        mount: u64,
    },
    Container {
        container_id: String,
        panel_instance: u64,
    },
    WindowDocument {
        container_id: String,
        panel_instance: u64,
    },
    Window,
    Application,
}

/// Pure result of resolving a command against the current responder chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandResolution {
    pub command: u64,
    pub status: CommandStatus,
    pub owner: Option<CommandOwner>,
    pub focus_epoch: Option<u64>,
}

/// Result of attempting to dispatch a command after re-validation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandDispatchOutcome {
    Executed(CommandResolution),
    Blocked(CommandResolution),
}

/// Optional cross-window application-level command responder invoked only after
/// the active window scope returns `CommandStatus::Unsupported`.
pub struct ApplicationCommandResponder {
    pub(crate) query: Box<dyn Fn(u64) -> CommandStatus>,
    pub(crate) execute: Box<dyn FnMut(u64) -> Result<()>>,
}

impl ApplicationCommandResponder {
    pub fn new(
        query: impl Fn(u64) -> CommandStatus + 'static,
        execute: impl FnMut(u64) -> Result<()> + 'static,
    ) -> Self {
        Self {
            query: Box::new(query),
            execute: Box::new(execute),
        }
    }
}

impl std::fmt::Debug for ApplicationCommandResponder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApplicationCommandResponder")
            .finish_non_exhaustive()
    }
}
