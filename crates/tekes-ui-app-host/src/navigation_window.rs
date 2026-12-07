//! Nonblocking in-process window adapter. The bounded navigation state and store run on a dedicated coordinator thread without spawning a child OS process.
use crate::{navigation::*, toolbar_source::ComponentSource};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, Sender},
    },
    time::{SystemTime, UNIX_EPOCH},
};
use tekes_ui_module_runtime::{ProcessStatus, component::*};
use tekes_ui_platform_macos::WindowWake;

const MAX_TRACE_BYTES: u64 = 1024 * 1024;

type StatusChangeCallback = Box<dyn FnMut(&NavigationStatus)>;
type ScopeChangeCallback =
    Box<dyn FnMut(&NavigationScope) -> Result<Option<NavigationScopeUpdate>>>;
type WorkspaceSwitchCallback =
    Box<dyn FnMut(&NavigationRecoveryFailure) -> Result<NavigationWorkspaceSwitch>>;
type OpenSettingsCallback = Box<dyn FnMut(&NavigationRecoveryFailure) -> Result<()>>;

/// A host-requested change to the history scope of an existing window.
#[derive(Debug)]
pub struct NavigationScopeUpdate {
    /// If omitted, keep the window's current navigation data root.
    pub data_root: Option<PathBuf>,
    pub scope: NavigationScope,
    pub initial_entries: Vec<Entry>,
    pub window_title: Option<String>,
}

/// Host response when the user chooses **Switch Workspace** from the in-window recovery UI.
#[derive(Debug)]
#[non_exhaustive]
pub enum NavigationWorkspaceSwitch {
    /// User cancelled workspace selection; remain in recovery state.
    Cancelled,
    /// Host handled the workspace change externally.
    Handled,
    /// Rebind this window's navigation to a different scope (and optional data root) in place.
    Rebind {
        data_root: Option<PathBuf>,
        scope: NavigationScope,
        initial_entries: Vec<Entry>,
        window_title: Option<String>,
    },
    /// Open a separate window for the selected workspace.
    OpenWindow(Box<crate::WindowOpenRequest>),
}

/// Scoped navigation assembly options for [`crate::AppWindow::navigation`].
///
/// Consumers declare one `data_root` and one stable [`NavigationScope`]. The framework maps each
/// scope deterministically to an isolated storage directory (`<data_root>/scopes/<sha256>/`) for
/// `nav.json`, `nav.lock`, `nav.pending.json`, and trace logs.
///
/// # Example
///
/// ```no_run
/// use std::path::PathBuf;
/// use tekes_ui_app_host::{
///     NavigationOptions, NavigationScope, NavigationStatus, NavigationWorkspaceSwitch,
/// };
///
/// fn make_options(data_root: PathBuf, project_id: &str) -> anyhow::Result<NavigationOptions> {
///     let scope = NavigationScope::new(format!("my-app:{project_id}"))?;
///     Ok(NavigationOptions::new(data_root, scope)?
///         .on_status_change(|status: &NavigationStatus| {
///             let _ = status;
///         })
///         .on_workspace_switch(|_failure| Ok(NavigationWorkspaceSwitch::Cancelled)))
/// }
/// ```
pub struct NavigationOptions {
    data_root: PathBuf,
    scope: NavigationScope,
    storage_dir: PathBuf,
    initial_entries: Vec<Entry>,
    view_command: Option<fn(&Entry) -> Result<u64>>,
    prepare: Option<PrepareCallback>,
    on_scope_change: Option<ScopeChangeCallback>,
    on_status_change: Option<StatusChangeCallback>,
    on_workspace_switch: Option<WorkspaceSwitchCallback>,
    on_open_settings: Option<OpenSettingsCallback>,
}

impl std::fmt::Debug for NavigationOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NavigationOptions")
            .field("data_root", &self.data_root)
            .field("scope", &self.scope)
            .field("storage_dir", &self.storage_dir)
            .field("initial_entries", &self.initial_entries)
            .field("has_prepare", &self.prepare.is_some())
            .field("has_scope_change", &self.on_scope_change.is_some())
            .field("has_status_callback", &self.on_status_change.is_some())
            .field("has_workspace_switch", &self.on_workspace_switch.is_some())
            .field("has_open_settings", &self.on_open_settings.is_some())
            .finish_non_exhaustive()
    }
}

impl NavigationOptions {
    /// Create scoped navigation options from an explicit [`NavigationScope`].
    pub fn new(data_root: impl Into<PathBuf>, scope: NavigationScope) -> Result<Self> {
        let data_root = data_root.into();
        let storage_dir = scope.storage_dir(&data_root)?;
        Ok(Self {
            data_root,
            scope,
            storage_dir,
            initial_entries: Vec::new(),
            view_command: None,
            prepare: None,
            on_scope_change: None,
            on_status_change: None,
            on_workspace_switch: None,
            on_open_settings: None,
        })
    }

    /// Convenience constructor that validates `scope` and isolates storage under `data_root`.
    pub fn scoped(data_root: impl Into<PathBuf>, scope: impl Into<String>) -> Result<Self> {
        let scope = NavigationScope::new(scope)?;
        Self::new(data_root, scope)
    }

    pub fn initial_entries(mut self, entries: Vec<Entry>) -> Self {
        self.initial_entries = entries;
        self
    }

    pub fn view_command(mut self, command: fn(&Entry) -> Result<u64>) -> Self {
        self.view_command = Some(command);
        self
    }

    /// Prepare the active scope before its history, pending journal, or lock is opened.
    ///
    /// The callback runs off the UI thread on the navigation coordinator in each open attempt,
    /// including Retry and scope rebind. An error goes through the normal recovery UI and status
    /// notifications. Keep this operation bounded and safe to repeat, including if two windows
    /// try opening the same scope concurrently. The scoped store lock is not held yet.
    pub fn on_prepare(
        mut self,
        callback: impl Fn(&Path, &NavigationScope) -> std::result::Result<(), NavigationError>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.prepare = Some(Arc::new(callback));
        self
    }

    /// Follow a host-owned project or workspace selection while the window remains open.
    ///
    /// This callback runs on the UI thread after the old scope's in-flight navigation has
    /// settled and before polling for a new entry. Return `None` while the selection is
    /// unchanged. The consumer must not enqueue entries from the previous selection once
    /// it reports a different scope. Use `on_workspace_switch` for recovery actions.
    pub fn on_scope_change(
        mut self,
        callback: impl FnMut(&NavigationScope) -> Result<Option<NavigationScopeUpdate>> + 'static,
    ) -> Self {
        self.on_scope_change = Some(Box::new(callback));
        self
    }

    pub fn on_status_change(mut self, callback: impl FnMut(&NavigationStatus) + 'static) -> Self {
        self.on_status_change = Some(Box::new(callback));
        self
    }

    pub fn on_workspace_switch(
        mut self,
        callback: impl FnMut(&NavigationRecoveryFailure) -> Result<NavigationWorkspaceSwitch> + 'static,
    ) -> Self {
        self.on_workspace_switch = Some(Box::new(callback));
        self
    }

    pub fn on_open_settings(
        mut self,
        callback: impl FnMut(&NavigationRecoveryFailure) -> Result<()> + 'static,
    ) -> Self {
        self.on_open_settings = Some(Box::new(callback));
        self
    }

    pub fn data_root(&self) -> &Path {
        &self.data_root
    }

    pub fn scope(&self) -> &NavigationScope {
        &self.scope
    }

    pub fn storage_directory(&self) -> PathBuf {
        self.storage_dir.clone()
    }

    pub fn history_path(&self) -> PathBuf {
        self.storage_dir.join("nav.json")
    }

    pub fn pending_path(&self) -> PathBuf {
        self.storage_dir.join("nav.pending.json")
    }

    pub fn lock_path(&self) -> PathBuf {
        self.storage_dir.join("nav.lock")
    }

    pub fn initial_entries_slice(&self) -> &[Entry] {
        &self.initial_entries
    }

    pub fn view_command_fn(&self) -> Option<fn(&Entry) -> Result<u64>> {
        self.view_command
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationActivationKind {
    Restore,
    Push,
    Back,
    Forward,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavigationActivation {
    pub kind: NavigationActivationKind,
    pub entry: Entry,
}

#[derive(Clone)]
pub enum Publication {
    Restore(Offer),
    Execute(Transaction),
}
impl Publication {
    pub(super) fn target(&self) -> Option<&Entry> {
        match self {
            Self::Restore(o) => o.history.current(),
            Self::Execute(t) => t.target.as_ref(),
        }
    }
}

enum WorkerOutput {
    Toolbar {
        window: u64,
        items: Vec<ToolbarAction>,
    },
    Response {
        request: u64,
        result: Box<std::result::Result<Reply, NavigationError>>,
    },
}

type WorkerControl = (Sender<(u64, RequestBody)>, std::thread::JoinHandle<()>);

struct SharedNavigationState {
    events: VecDeque<WorkerOutput>,
    toolbar_source: Option<ComponentSource>,
    status: ProcessStatus,
}

pub struct WindowNavigation {
    session: Session,
    instance_counter: u64,
    wake: WindowWake,
    request_tx: Option<Sender<(u64, RequestBody)>>,
    worker: Option<std::thread::JoinHandle<()>>,
    shared: Arc<Mutex<SharedNavigationState>>,
    next_request: u64,
    pub host: NavigationHost,
    pub busy: bool,
    pub publication: Option<Publication>,
    options: NavigationOptions,
    opened: bool,
    pending: HashMap<u64, Command>,
    pub actions: Vec<ToolbarAction>,
    window: u64,
    seed: VecDeque<Entry>,
    transaction: Option<Transaction>,
    pub error: Option<String>,
    pub failure: Option<NavigationRecoveryFailure>,
    pub status: NavigationStatus,
    status_dirty: bool,
    trace_tx: Option<std::sync::mpsc::SyncSender<String>>,
    trace_worker: Option<std::thread::JoinHandle<()>>,
}

impl Drop for WindowNavigation {
    fn drop(&mut self) {
        self.stop_worker();
        self.stop_trace_worker();
    }
}

fn spawn_navigation_worker(
    shared: Arc<Mutex<SharedNavigationState>>,
    session: Session,
    wake: WindowWake,
    prepare: Option<PrepareCallback>,
) -> Result<WorkerControl> {
    let (request_tx, request_rx) = mpsc::channel::<(u64, RequestBody)>();
    let worker = std::thread::Builder::new()
        .name("apphost-navigation".into())
        .spawn(move || {
            let mut module = NavigationModule::new_in_process();
            module.set_prepare(prepare);
            while let Ok((id, request)) = request_rx.recv() {
                let (result, toolbar) = module.handle_in_process(request, &session);
                let mut guard = shared.lock().unwrap();
                if let Some((revision, win, items)) = toolbar {
                    guard.toolbar_source = Some(ComponentSource {
                        session: session.clone(),
                        registration: revision,
                        window: win,
                    });
                    guard
                        .events
                        .push_back(WorkerOutput::Toolbar { window: win, items });
                }
                guard.events.push_back(WorkerOutput::Response {
                    request: id,
                    result: Box::new(result),
                });
                drop(guard);
                wake.wake();
            }
            shared.lock().unwrap().status = ProcessStatus::Closed;
        })?;
    Ok((request_tx, worker))
}

fn spawn_trace_worker(
    storage_dir: &Path,
) -> Result<(
    std::sync::mpsc::SyncSender<String>,
    std::thread::JoinHandle<()>,
)> {
    let (trace_tx, trace_rx) = std::sync::mpsc::sync_channel::<String>(256);
    let trace_path = storage_dir.join("window-events.jsonl");
    let trace_worker = std::thread::Builder::new()
        .name("apphost-nav-trace".into())
        .spawn(move || {
            if let Some(parent) = trace_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&trace_path)
                .ok();
            let mut bytes_written = file
                .as_ref()
                .and_then(|f| f.metadata().ok())
                .map_or(0, |m| m.len());
            while let Ok(line) = trace_rx.recv() {
                append_bounded_trace_line(
                    &trace_path,
                    &mut file,
                    &mut bytes_written,
                    &line,
                    MAX_TRACE_BYTES,
                );
            }
        })?;
    Ok((trace_tx, trace_worker))
}

impl WindowNavigation {
    pub fn new(options: NavigationOptions, wake: WindowWake, window: u64) -> Result<Self> {
        let epoch = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos() as u64;
        let instance_counter = 1;
        let session = Session {
            module: MODULE_ID.into(),
            instance: instance_counter,
            host_epoch: epoch,
        };
        let status = ProcessStatus::Ready {
            pid: std::process::id(),
            capabilities: Capabilities::HEADLESS,
        };
        let shared = Arc::new(Mutex::new(SharedNavigationState {
            events: VecDeque::new(),
            toolbar_source: None,
            status,
        }));
        let (request_tx, worker) = spawn_navigation_worker(
            shared.clone(),
            session.clone(),
            wake.clone(),
            options.prepare.clone(),
        )?;
        wake.wake();
        let host = NavigationHost::new(session.clone());
        let (trace_tx, trace_worker) = spawn_trace_worker(&options.storage_directory())?;
        let nav_status = NavigationStatus::Recovering {
            scope: options.scope().as_str().to_owned(),
        };
        let mut nav = Self {
            session,
            instance_counter,
            wake,
            request_tx: Some(request_tx),
            worker: Some(worker),
            shared,
            next_request: 0,
            host,
            window,
            busy: true,
            publication: None,
            options,
            opened: false,
            pending: HashMap::new(),
            actions: vec![],
            seed: VecDeque::new(),
            transaction: None,
            error: None,
            failure: None,
            status: nav_status,
            status_dirty: true,
            trace_tx: Some(trace_tx),
            trace_worker: Some(trace_worker),
        };
        nav.emit_status();
        Ok(nav)
    }

    fn stop_worker(&mut self) {
        self.request_tx.take();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }

    fn stop_trace_worker(&mut self) {
        self.trace_tx.take();
        if let Some(handle) = self.trace_worker.take() {
            let _ = handle.join();
        }
    }

    fn emit_status(&mut self) {
        self.status_dirty = true;
        if let Some(callback) = &mut self.options.on_status_change {
            callback(&self.status);
        }
    }

    pub fn take_status_update(&mut self) -> Option<NavigationStatus> {
        if self.status_dirty {
            self.status_dirty = false;
            Some(self.status.clone())
        } else {
            None
        }
    }

    pub fn options(&self) -> &NavigationOptions {
        &self.options
    }

    pub fn has_workspace_switch(&self) -> bool {
        self.options.on_workspace_switch.is_some()
    }

    pub fn has_open_settings(&self) -> bool {
        self.options.on_open_settings.is_some()
    }

    pub(crate) fn scope_update(&mut self) -> Result<Option<NavigationScopeUpdate>> {
        if self.busy || !self.host.input_open || self.failure.is_some() || self.error.is_some() {
            return Ok(None);
        }
        let Some(callback) = &mut self.options.on_scope_change else {
            return Ok(None);
        };
        Ok(callback(&self.options.scope)?.filter(|update| {
            update.scope != self.options.scope
                || update
                    .data_root
                    .as_ref()
                    .is_some_and(|root| root != &self.options.data_root)
        }))
    }

    pub fn invoke_workspace_switch(&mut self) -> Result<NavigationWorkspaceSwitch> {
        let Some(failure) = self.failure.clone() else {
            return Ok(NavigationWorkspaceSwitch::Cancelled);
        };
        let Some(callback) = &mut self.options.on_workspace_switch else {
            return Ok(NavigationWorkspaceSwitch::Cancelled);
        };
        callback(&failure)
    }

    pub fn invoke_open_settings(&mut self) -> Result<()> {
        let Some(failure) = self.failure.clone() else {
            return Ok(());
        };
        let Some(callback) = &mut self.options.on_open_settings else {
            return Ok(());
        };
        callback(&failure)
    }

    pub fn record_failure(&mut self, failure: NavigationRecoveryFailure) {
        self.busy = false;
        self.host.input_open = false;
        self.publication = None;
        self.seed.clear();
        self.error = Some(format!("{}: {}", failure.headline(), failure.message));
        self.failure = Some(failure.clone());
        self.status = NavigationStatus::Failed(failure);
        self.emit_status();
    }

    pub fn retry_recovery(&mut self) -> Result<()> {
        self.stop_worker();
        self.instance_counter = self
            .instance_counter
            .checked_add(1)
            .context("navigation instance exhausted")?;
        self.session.instance = self.instance_counter;
        self.host.rebind(self.session.clone());
        {
            let mut guard = self.shared.lock().unwrap();
            guard.events.clear();
            guard.toolbar_source = None;
            guard.status = ProcessStatus::Ready {
                pid: std::process::id(),
                capabilities: Capabilities::HEADLESS,
            };
        }
        let (request_tx, worker) = spawn_navigation_worker(
            self.shared.clone(),
            self.session.clone(),
            self.wake.clone(),
            self.options.prepare.clone(),
        )?;
        self.request_tx = Some(request_tx);
        self.worker = Some(worker);
        self.opened = false;
        self.busy = true;
        self.pending.clear();
        self.publication = None;
        self.transaction = None;
        self.seed.clear();
        self.actions.clear();
        self.error = None;
        self.failure = None;
        self.status = NavigationStatus::Recovering {
            scope: self.options.scope().as_str().to_owned(),
        };
        self.emit_status();
        self.wake.wake();
        Ok(())
    }

    pub fn rebind_scope(
        &mut self,
        data_root: Option<PathBuf>,
        scope: NavigationScope,
        initial_entries: Vec<Entry>,
    ) -> Result<()> {
        let next_root = data_root.unwrap_or_else(|| self.options.data_root().to_owned());
        let next_storage = scope.storage_dir(&next_root)?;

        self.stop_worker();
        self.stop_trace_worker();

        self.options.data_root = next_root;
        self.options.scope = scope;
        self.options.storage_dir = next_storage;
        self.options.initial_entries = initial_entries;

        let epoch = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos() as u64;
        self.instance_counter = 1;
        self.session = Session {
            module: MODULE_ID.into(),
            instance: self.instance_counter,
            host_epoch: epoch,
        };
        self.host = NavigationHost::new(self.session.clone());
        {
            let mut guard = self.shared.lock().unwrap();
            guard.events.clear();
            guard.toolbar_source = None;
            guard.status = ProcessStatus::Ready {
                pid: std::process::id(),
                capabilities: Capabilities::HEADLESS,
            };
        }
        let (request_tx, worker) = spawn_navigation_worker(
            self.shared.clone(),
            self.session.clone(),
            self.wake.clone(),
            self.options.prepare.clone(),
        )?;
        let (trace_tx, trace_worker) = spawn_trace_worker(&self.options.storage_directory())?;
        self.request_tx = Some(request_tx);
        self.worker = Some(worker);
        self.trace_tx = Some(trace_tx);
        self.trace_worker = Some(trace_worker);
        self.opened = false;
        self.busy = true;
        self.pending.clear();
        self.publication = None;
        self.transaction = None;
        self.seed.clear();
        self.actions.clear();
        self.error = None;
        self.failure = None;
        self.status = NavigationStatus::Recovering {
            scope: self.options.scope().as_str().to_owned(),
        };
        self.emit_status();
        self.wake.wake();
        Ok(())
    }

    pub fn status(&self) -> ProcessStatus {
        self.shared.lock().unwrap().status.clone()
    }
    pub(crate) fn toolbar_source(&self) -> Option<ComponentSource> {
        self.shared.lock().unwrap().toolbar_source.clone()
    }
    pub fn trace(&self, value: serde_json::Value) {
        if let Some(tx) = &self.trace_tx {
            let _ = tx.try_send(value.to_string());
        }
    }
    fn enqueue_request(&mut self, body: RequestBody) -> Result<u64> {
        self.next_request = self
            .next_request
            .checked_add(1)
            .context("navigation request ID exhausted")?;
        let id = self.next_request;
        self.request_tx
            .as_ref()
            .context("navigation coordinator stopped")?
            .send((id, body))
            .context("navigation coordinator stopped")?;
        Ok(id)
    }
    pub fn send(&mut self, command: Command) -> Result<()> {
        self.trace(json!({"event":"send","command":command}));
        let id = self.enqueue_request(RequestBody::Message {
            topic: "navigation".into(),
            payload: serde_json::to_value(&command)?,
        })?;
        self.pending.insert(id, command);
        self.busy = true;
        Ok(())
    }
    fn classify_host_reply_error(
        &self,
        _command: &Command,
        error: anyhow::Error,
    ) -> NavigationRecoveryFailure {
        if let Some(existing) = error.downcast_ref::<NavigationError>() {
            return (*existing.failure).clone();
        }
        NavigationRecoveryFailure {
            kind: if self.transaction.is_some() {
                NavigationFailureKind::PendingReconciliation {
                    navigation_id: self.transaction.as_ref().map(|tx| tx.navigation_id.clone()),
                }
            } else {
                NavigationFailureKind::InvalidScopeOrTarget
            },
            scope: self.options.scope().as_str().to_owned(),
            storage_dir: self.options.storage_directory(),
            history_path: self.options.history_path(),
            pending_path: self.options.pending_path(),
            original_files_preserved: true,
            message: format!("{error:#}"),
        }
    }
    pub fn poll(&mut self) -> Result<()> {
        if self.failure.is_some() || self.error.is_some() {
            return Ok(());
        }
        if !self.opened && matches!(self.status(), ProcessStatus::Ready { .. }) {
            self.opened = true;
            self.send(Command::Open {
                data_root: self.options.data_root().to_owned(),
                scope: self.options.scope().as_str().to_owned(),
                window: self.window,
            })?;
        }
        let events: Vec<_> = self.shared.lock().unwrap().events.drain(..).collect();
        for output in events {
            match output {
                WorkerOutput::Toolbar { window, items, .. } if window == self.window => {
                    self.actions = items
                }
                WorkerOutput::Toolbar { .. } => {}
                WorkerOutput::Response { request, result } => {
                    let cmd = self
                        .pending
                        .remove(&request)
                        .context("unmatched navigation response")?;
                    match *result {
                        Ok(reply) => {
                            if let Err(error) = self.reply(reply) {
                                let failure = self.classify_host_reply_error(&cmd, error);
                                self.record_failure(failure);
                                return Ok(());
                            }
                        }
                        Err(nav_err) => {
                            self.record_failure(*nav_err.failure);
                            return Ok(());
                        }
                    }
                }
            }
        }
        if let ProcessStatus::Failed { message } = self.status() {
            self.record_failure(NavigationRecoveryFailure {
                kind: NavigationFailureKind::InvalidScopeOrTarget,
                scope: self.options.scope().as_str().to_owned(),
                storage_dir: self.options.storage_directory(),
                history_path: self.options.history_path(),
                pending_path: self.options.pending_path(),
                original_files_preserved: true,
                message: format!("navigation worker: {message}"),
            });
            return Ok(());
        }
        if !self.busy
            && let Some(entry) = self.seed.pop_front()
        {
            self.send(Command::Navigate(Action::Push(entry)))?;
        }
        Ok(())
    }
    fn reply(&mut self, reply: Reply) -> Result<()> {
        self.trace(json!({"event":"reply","reply":reply}));
        match reply {
            Reply::RestoreOffer(offer) => {
                self.host.input_open = false;
                if offer.history.entries.is_empty() {
                    self.seed = self.options.initial_entries.clone().into();
                }
                self.publication = Some(Publication::Restore(offer));
            }
            Reply::Execute(tx) => self.publication = Some(Publication::Execute(tx)),
            Reply::RecoveryReady(applied) => {
                self.host.ready(&applied)?;
                self.busy = false;
                self.error = None;
                self.failure = None;
                self.status = NavigationStatus::Ready {
                    scope: applied.offer.history.history_id.clone(),
                    revision: applied.offer.history.revision,
                    current: applied.offer.history.current().cloned(),
                };
                self.emit_status();
            }
            Reply::HistoryCommitted(history) => {
                let tx = self
                    .transaction
                    .take()
                    .context("commit without pending execution")?;
                self.host.committed(&tx, &history)?;
                self.busy = false;
                self.status = NavigationStatus::Ready {
                    scope: history.history_id.clone(),
                    revision: history.revision,
                    current: history.current().cloned(),
                };
                self.emit_status();
                host_diag!(
                    "NAV_COMMITTED revision={} entry={:?} order={:?}",
                    history.revision,
                    history.current().map(|e| &e.id),
                    history.current().map(|e| &e.params)
                );
            }
            Reply::NeedReceipt(tx) => match self.host.receipt(&tx) {
                Ok(receipt) => {
                    self.transaction = Some(tx);
                    self.send(Command::Reconcile(receipt))?;
                }
                Err(error) => {
                    return Err(anyhow::Error::new(NavigationError::new(
                        NavigationRecoveryFailure {
                            kind: NavigationFailureKind::PendingReconciliation {
                                navigation_id: Some(tx.navigation_id.clone()),
                            },
                            scope: self.options.scope().as_str().to_owned(),
                            storage_dir: self.options.storage_directory(),
                            history_path: self.options.history_path(),
                            pending_path: self.options.pending_path(),
                            original_files_preserved: true,
                            message: error.to_string(),
                        },
                    )));
                }
            },
            Reply::Aborted => {
                self.busy = false;
            }
            Reply::State { .. } => {}
        }
        Ok(())
    }
    pub fn publication_label(&self) -> Result<Option<String>> {
        let Some(publication) = &self.publication else {
            return Ok(None);
        };
        document_label(publication.target()).map(Some)
    }

    pub fn publication_view_command(&self) -> Result<Option<u64>> {
        self.publication
            .as_ref()
            .and_then(|p| p.target())
            .zip(self.options.view_command)
            .map(|(target, command)| command(target))
            .transpose()
    }

    pub fn publication_activation(&self) -> Option<NavigationActivation> {
        let publication = self.publication.as_ref()?;
        match publication {
            Publication::Restore(offer) => {
                offer
                    .history
                    .current()
                    .cloned()
                    .map(|entry| NavigationActivation {
                        kind: NavigationActivationKind::Restore,
                        entry,
                    })
            }
            Publication::Execute(tx) => tx.target.clone().map(|entry| NavigationActivation {
                kind: match tx.action {
                    Action::Push(_) => NavigationActivationKind::Push,
                    Action::Back => NavigationActivationKind::Back,
                    Action::Forward => NavigationActivationKind::Forward,
                },
                entry,
            }),
        }
    }

    pub fn title(&self) -> Option<&str> {
        self.publication
            .as_ref()
            .and_then(|p| p.target())
            .or(self.host.target.as_ref())
            .map(|e| {
                e.params
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or(e.id.as_str())
            })
    }
    pub fn published(&mut self) -> Result<()> {
        let publication = self.publication.take().context("no pending publication")?;
        let context = format!(
            "window:{}:{}",
            self.session.host_epoch,
            document_label(publication.target())?
        );
        match publication {
            Publication::Restore(offer) => {
                let applied = self.host.restore(offer, |_| Ok(context))?;
                self.send(Command::RecoveryApplied(applied))?;
            }
            Publication::Execute(tx) => {
                let receipt = self.host.execute(tx.clone(), |_| Ok(context))?;
                self.transaction = Some(tx);
                self.send(Command::Applied(receipt))?;
            }
        }
        Ok(())
    }
    pub fn invoke(&mut self, source: &ComponentSource, command: u64) -> Result<()> {
        if self.busy || !self.host.input_open || self.error.is_some() || self.failure.is_some() {
            return Ok(());
        }
        ensure!(source.session == self.session, "stale navigation session");
        let id = self.enqueue_request(RequestBody::Invoke {
            command,
            registration: source.registration,
            window: source.window,
        })?;
        self.pending.insert(id, Command::Inspect);
        self.busy = true;
        self.trace(json!({"event":"toolbar-invocation","command":command,"session":source.session,"registration":source.registration,"window":source.window}));
        Ok(())
    }
}
fn append_bounded_trace_line(
    path: &std::path::Path,
    file: &mut Option<std::fs::File>,
    bytes_written: &mut u64,
    line: &str,
    max_bytes: u64,
) {
    use std::io::Write;
    let line_len = line.len() as u64 + 1;
    if *bytes_written > 0 && bytes_written.saturating_add(line_len) > max_bytes {
        if let Some(mut old) = file.take() {
            let _ = old.flush();
        }
        let rotated = std::path::PathBuf::from(format!("{}.1", path.display()));
        let _ = std::fs::rename(path, rotated);
        *file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(path)
            .ok();
        *bytes_written = 0;
    }
    if let Some(active) = file.as_mut()
        && writeln!(active, "{line}").is_ok()
    {
        let _ = active.flush();
        *bytes_written = bytes_written.saturating_add(line_len);
    }
}
fn document_label(target: Option<&Entry>) -> Result<String> {
    let Some(entry) = target else {
        return Ok("empty".into());
    };
    ensure!(
        !entry.route.trim().is_empty() && !entry.id.trim().is_empty(),
        "invalid route identity"
    );
    Ok(entry
        .params
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or(&entry.id)
        .to_owned())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn document_navigation_has_no_layout_parameters() {
        let entry = Entry {
            id: "Document A".into(),
            route: "demo-document".into(),
            params: json!({"document_id":"a"}),
        };
        assert_eq!(document_label(Some(&entry)).unwrap(), "Document A");
    }
    #[test]
    fn trace_log_rotates_past_byte_cap() {
        let dir = std::env::temp_dir().join(format!(
            "tekes-nav-trace-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("window-events.jsonl");
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok();
        let mut bytes_written = 0;
        for i in 0..8 {
            append_bounded_trace_line(
                &path,
                &mut file,
                &mut bytes_written,
                &format!("entry-{i:02}"),
                24,
            );
        }
        drop(file);
        let active = std::fs::read_to_string(&path).unwrap();
        let rotated = std::fs::read_to_string(dir.join("window-events.jsonl.1")).unwrap();
        assert!(active.len() <= 24);
        assert!(rotated.len() <= 24);
        assert!(active.contains("entry-07"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
