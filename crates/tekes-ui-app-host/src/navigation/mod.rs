//! Navigation consumer of TekesUI ProcessComponent. No View or renderer is created.
mod host;
mod model;
pub use host::NavigationHost;
mod store;
use anyhow::{Context, Result, bail, ensure};
use model::Pending;
pub use model::*;
use serde_json::Value;
use std::{path::Path, sync::Arc};
pub use store::{Fault, scope_directory};
use store::{Store, build_failure};
use tekes_ui_module_runtime::{ComponentEmitter, ProcessModule, component::*};

pub const MODULE_ID: &str = "navigation";
pub const BACK: u64 = 0x4e01;
pub const FORWARD: u64 = 0x4e02;
pub const MAX_HISTORY_ENTRIES: usize = 256;

pub(crate) type PrepareCallback =
    Arc<dyn Fn(&Path, &NavigationScope) -> std::result::Result<(), NavigationError> + Send + Sync>;

/// Faults are only enabled by the dedicated acceptance executable's factory.
#[derive(Default)]
pub struct NavigationModule {
    store: Option<Store>,
    history: Option<History>,
    pending: Option<Pending>,
    recovery: Option<Offer>,
    recovery_ready: Option<RecoveryApplied>,
    ready: bool,
    window: u64,
    registration: u64,
    toolbar_state: Option<(bool, bool)>,
    sequence: u64,
    fault: Fault,
    in_process: bool,
    prepare: Option<PrepareCallback>,
}
impl std::fmt::Debug for NavigationModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NavigationModule")
            .field("ready", &self.ready)
            .field("window", &self.window)
            .field("registration", &self.registration)
            .field("sequence", &self.sequence)
            .field("in_process", &self.in_process)
            .finish_non_exhaustive()
    }
}
impl NavigationModule {
    pub fn new_in_process() -> Self {
        Self {
            in_process: true,
            ..Self::default()
        }
    }
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn set_prepare(&mut self, prepare: Option<PrepareCallback>) {
        self.prepare = prepare;
    }
    pub fn acceptance(fault: Fault) -> Self {
        Self {
            fault,
            ..Self::default()
        }
    }
    pub fn inject_acceptance_fault(&mut self, fault: Fault) {
        self.fault = fault;
    }
    fn unique(&mut self, prefix: &str, session: &Session) -> String {
        self.sequence += 1;
        format!(
            "{prefix}-{}-{}-{}-{}",
            session.host_epoch,
            session.instance,
            std::process::id(),
            self.sequence
        )
    }
    fn h(&self) -> Result<&History> {
        self.history.as_ref().context("navigation not opened")
    }
    fn s(&self) -> Result<&Store> {
        self.store.as_ref().context("navigation not opened")
    }
    fn nav_error(
        &self,
        kind: NavigationFailureKind,
        message: impl Into<String>,
    ) -> NavigationError {
        if let Some(store) = &self.store {
            store.failure(kind, message)
        } else {
            build_failure("", Path::new(""), kind, message)
        }
    }
    fn wrap_anyhow(
        &self,
        error: anyhow::Error,
        default_kind: NavigationFailureKind,
    ) -> NavigationError {
        if let Some(existing) = error.downcast_ref::<NavigationError>() {
            return existing.clone();
        }
        self.nav_error(default_kind, format!("{error:#}"))
    }
    fn next_toolbar(&mut self) -> Result<Option<(u64, u64, Vec<ToolbarAction>)>> {
        if self.window == 0 {
            return Ok(None);
        }
        let enabled = self.ready && self.pending.is_none();
        let h = self.h()?;
        let projection = (
            enabled && h.cursor.is_some_and(|i| i > 0),
            enabled && h.cursor.is_some_and(|i| i + 1 < h.entries.len()),
        );
        if self.toolbar_state == Some(projection) {
            return Ok(None);
        }
        self.toolbar_state = Some(projection);
        self.registration += 1;
        let items = [
            (BACK, "tekes-back", "Back", projection.0),
            (FORWARD, "tekes-forward", "Forward", projection.1),
        ]
        .into_iter()
        .map(|(id, icon, name, enabled)| ToolbarAction {
            command: tekes_ui_app_protocol::ToolbarItem {
                id,
                title: String::new(),
                enabled,
                geometry_dependent: false,
            },
            icon: Some(icon.into()),
            accessible_name: Some(name.into()),
            tooltip: Some(name.into()),
        })
        .collect();
        Ok(Some((self.registration, self.window, items)))
    }
    fn toolbar(&mut self, e: &ComponentEmitter) -> Result<()> {
        if let Some((revision, window, items)) = self.next_toolbar()? {
            e.emit(ComponentEvent::Toolbar {
                revision,
                scope: ToolbarScope::Window { window },
                items,
            })?;
        }
        Ok(())
    }
    fn finish(&mut self) -> Result<Reply> {
        let p = self.pending.as_ref().context("no pending transaction")?;
        let candidate = p.candidate.clone();
        self.s()?.commit(p, self.fault)?;
        self.history = Some(candidate.clone());
        // Cleanup is after the commit point: a cleanup error cannot turn a
        // durable history commit into an execution/persistence failure.
        if self.in_process && self.fault == Fault::None {
            if !self.s()?.root.join("nav.pending.json").exists()
                || self.s()?.clear_pending().is_ok()
            {
                self.pending = None;
            }
        } else if self.fault != Fault::BeforeCleanup && self.s()?.clear_pending().is_ok() {
            self.pending = None;
        }
        Ok(Reply::HistoryCommitted(candidate))
    }
    fn recover(&mut self, session: &Session) -> std::result::Result<Reply, NavigationError> {
        self.ready = false;
        self.recovery_ready = None;
        self.recovery = None;
        let expected_scope = self
            .history
            .as_ref()
            .map(|h| h.history_id.clone())
            .ok_or_else(|| {
                self.nav_error(
                    NavigationFailureKind::InvalidScopeOrTarget,
                    "navigation not opened",
                )
            })?;
        // Synchronous worker coordinator: a prior disk write/callback cannot run concurrently.
        let disk = self
            .s()
            .map_err(|e| self.wrap_anyhow(e, NavigationFailureKind::InvalidScopeOrTarget))?
            .history(&expected_scope)?;
        if let Some(p) = self.pending.clone() {
            let tx = &p.transaction;
            let nav_id = Some(tx.navigation_id.clone());
            p.candidate.validate(&disk.history_id).map_err(|error| {
                self.nav_error(
                    NavigationFailureKind::PendingReconciliation {
                        navigation_id: nav_id.clone(),
                    },
                    error.to_string(),
                )
            })?;
            let next_rev = tx.base_revision.checked_add(1).ok_or_else(|| {
                self.nav_error(
                    NavigationFailureKind::PendingReconciliation {
                        navigation_id: nav_id.clone(),
                    },
                    "revision exhausted",
                )
            })?;
            if tx.history_id != disk.history_id
                || p.candidate.current() != tx.target.as_ref()
                || p.candidate.revision != next_rev
                || p.candidate.last_commit_id.as_ref() != Some(&tx.navigation_id)
            {
                return Err(self.nav_error(
                    NavigationFailureKind::PendingReconciliation {
                        navigation_id: nav_id,
                    },
                    "invalid pending identity",
                ));
            }
            if disk == p.candidate {
                self.s()
                    .map_err(|e| self.wrap_anyhow(e, NavigationFailureKind::InvalidScopeOrTarget))?
                    .confirm_visible()
                    .map_err(|error| {
                        self.nav_error(
                            NavigationFailureKind::IoError {
                                file: NavigationStorageFile::History,
                            },
                            error.to_string(),
                        )
                    })?;
                self.history = Some(disk);
                self.s()
                    .map_err(|e| self.wrap_anyhow(e, NavigationFailureKind::InvalidScopeOrTarget))?
                    .clear_pending()
                    .map_err(|error| {
                        self.nav_error(
                            NavigationFailureKind::IoError {
                                file: NavigationStorageFile::Pending,
                            },
                            error.to_string(),
                        )
                    })?;
                self.pending = None;
            } else {
                if disk.revision != tx.base_revision {
                    return Err(self.nav_error(
                        NavigationFailureKind::PendingReconciliation {
                            navigation_id: nav_id,
                        },
                        "unrelated disk revision",
                    ));
                }
                let expected_candidate =
                    candidate(&disk, &tx.action, &tx.navigation_id).map_err(|error| {
                        self.nav_error(
                            NavigationFailureKind::PendingReconciliation {
                                navigation_id: nav_id.clone(),
                            },
                            error.to_string(),
                        )
                    })?;
                if expected_candidate != p.candidate {
                    return Err(self.nav_error(
                        NavigationFailureKind::PendingReconciliation {
                            navigation_id: nav_id,
                        },
                        "pending candidate differs from its action/base",
                    ));
                }
                self.history = Some(disk);
                if p.applied.is_some() {
                    self.finish().map_err(|error| {
                        self.nav_error(
                            NavigationFailureKind::PendingReconciliation {
                                navigation_id: nav_id,
                            },
                            error.to_string(),
                        )
                    })?;
                } else {
                    return Ok(Reply::NeedReceipt(tx.clone()));
                }
            }
        } else {
            self.history = Some(disk);
        }
        let history = self
            .h()
            .map_err(|e| self.wrap_anyhow(e, NavigationFailureKind::InvalidScopeOrTarget))?
            .clone();
        let offer = Offer {
            recovery_id: self.unique("restore", session),
            session: session.clone(),
            history,
        };
        self.recovery = Some(offer.clone());
        Ok(Reply::RestoreOffer(offer))
    }
    fn rollback_open(&mut self) {
        self.store = None;
        self.history = None;
        self.pending = None;
        self.recovery = None;
        self.recovery_ready = None;
        self.ready = false;
        self.window = 0;
        self.toolbar_state = None;
    }
    fn apply(&mut self, applied: Applied) -> Result<Reply> {
        let expected = self.pending.as_ref().context("no pending transaction")?;
        ensure!(
            expected.transaction == applied.transaction
                && applied.target == applied.transaction.target
                && !applied.context.is_empty(),
            "invalid execution receipt"
        );
        let p = Pending {
            transaction: applied.transaction.clone(),
            applied: Some(applied),
            candidate: expected.candidate.clone(),
        };
        self.pending = Some(p.clone());
        let result = (|| {
            if !(self.in_process && self.fault == Fault::None) {
                self.s()?.save_pending(&p)?;
            }
            self.finish()
        })();
        if result.is_err() {
            self.ready = false;
        }
        self.recovery = None;
        self.recovery_ready = None;
        result
    }
    fn command(
        &mut self,
        c: Command,
        session: &Session,
    ) -> std::result::Result<Reply, NavigationError> {
        match c {
            Command::Open {
                data_root,
                scope,
                window,
            } => {
                if self.store.is_some() || window == 0 {
                    return Err(self.nav_error(
                        NavigationFailureKind::InvalidScopeOrTarget,
                        "invalid/duplicate open",
                    ));
                }
                let validated = NavigationScope::new(&scope).map_err(|error| {
                    build_failure(
                        &scope,
                        &data_root,
                        NavigationFailureKind::InvalidScopeOrTarget,
                        error.to_string(),
                    )
                })?;
                if let Some(prepare) = &self.prepare {
                    prepare(&data_root, &validated)?;
                }
                let store = Store::open_scoped(&data_root, &validated)?;
                let h = store.history(validated.as_str())?;
                let pending = store.pending()?;
                self.store = Some(store);
                self.history = Some(h);
                self.pending = pending;
                self.window = window;
                match self.recover(session) {
                    Ok(reply) => Ok(reply),
                    Err(error) => {
                        // Release nav.lock and open state so Retry can re-open cleanly from disk.
                        self.rollback_open();
                        Err(error)
                    }
                }
            }
            Command::Recover => self.recover(session),
            other => self.other_command(other, session).map_err(|error| {
                let kind = if self.pending.is_some() {
                    NavigationFailureKind::PendingReconciliation {
                        navigation_id: self
                            .pending
                            .as_ref()
                            .map(|p| p.transaction.navigation_id.clone()),
                    }
                } else {
                    NavigationFailureKind::IoError {
                        file: NavigationStorageFile::History,
                    }
                };
                self.wrap_anyhow(error, kind)
            }),
        }
    }
    fn other_command(&mut self, c: Command, session: &Session) -> Result<Reply> {
        match c {
            Command::Open { .. } | Command::Recover => unreachable!(),
            Command::RecoveryApplied(applied) => {
                ensure!(
                    self.recovery.as_ref() == Some(&applied.offer)
                        && applied.offer.session == *session
                        && applied.offer.history == *self.h()?
                        && self.pending.is_none(),
                    "stale recovery session or baseline"
                );
                ensure!(
                    applied.target.as_ref() == applied.offer.history.current()
                        && !applied.context.is_empty(),
                    "restore did not publish offered target"
                );
                if let Some(old) = &self.recovery_ready {
                    ensure!(old == &applied, "different recovery context");
                }
                self.recovery_ready = Some(applied.clone());
                self.ready = true;
                Ok(Reply::RecoveryReady(applied))
            }
            Command::Navigate(action) => {
                ensure!(
                    self.ready && self.pending.is_none(),
                    "recovering or transaction busy"
                );
                let id = self.unique("navigation", session);
                let h = candidate(self.h()?, &action, &id)?;
                let tx = Transaction {
                    navigation_id: id,
                    session: session.clone(),
                    base_revision: self.h()?.revision,
                    history_id: h.history_id.clone(),
                    action,
                    target: h.current().cloned(),
                };
                let pending = Pending {
                    transaction: tx.clone(),
                    applied: None,
                    candidate: h,
                };
                // If journal durability fails, conservatively freeze until explicit recovery.
                self.pending = Some(pending.clone());
                if !(self.in_process && self.fault == Fault::None)
                    && let Err(error) = self.s()?.save_pending(&pending)
                {
                    self.ready = false;
                    return Err(error);
                }
                Ok(Reply::Execute(tx))
            }
            Command::Applied(applied) => {
                ensure!(
                    applied.transaction.session == *session && self.ready,
                    "old instance or recovering; use receipt reconciliation"
                );
                if self.pending.is_none() {
                    self.other_command(Command::CommitStatus(applied.transaction), session)
                } else {
                    self.apply(applied)
                }
            }
            Command::Reconcile(applied) => {
                ensure!(
                    !self.ready && self.recovery.is_none(),
                    "receipt reconciliation requires recovering handshake"
                );
                self.apply(applied)
            }
            Command::ReconcileFailed(tx) => {
                ensure!(
                    !self.ready && self.recovery.is_none(),
                    "failure reconciliation requires recovery handshake"
                );
                ensure!(
                    self.pending
                        .as_ref()
                        .is_some_and(|p| p.transaction == tx && p.applied.is_none()),
                    "unknown/already applied transaction"
                );
                if !(self.in_process && self.fault == Fault::None)
                    || self.s()?.root.join("nav.pending.json").exists()
                {
                    self.s()?.clear_pending()?;
                }
                self.pending = None;
                Ok(Reply::Aborted)
            }
            Command::Failed(tx) => {
                ensure!(
                    tx.session == *session
                        && self.ready
                        && self
                            .pending
                            .as_ref()
                            .is_some_and(|p| p.transaction == tx && p.applied.is_none()),
                    "unknown/already applied transaction"
                );
                if !(self.in_process && self.fault == Fault::None)
                    || self.s()?.root.join("nav.pending.json").exists()
                {
                    self.s()?.clear_pending()?;
                }
                self.pending = None;
                Ok(Reply::Aborted)
            }
            Command::CommitStatus(tx) => {
                let h = self.h()?;
                ensure!(
                    h.history_id == tx.history_id
                        && h.revision
                            == tx
                                .base_revision
                                .checked_add(1)
                                .context("revision exhausted")?
                        && h.current() == tx.target.as_ref()
                        && h.last_commit_id.as_ref() == Some(&tx.navigation_id),
                    "commit not confirmed at current baseline"
                );
                ensure!(
                    self.pending.is_none(),
                    "persistence/reconciliation still pending"
                );
                self.s()?.confirm_visible()?;
                Ok(Reply::HistoryCommitted(h.clone()))
            }
            Command::Inspect => Ok(Reply::State {
                history: self.h()?.clone(),
                pending: self.pending.as_ref().map(|p| p.transaction.clone()),
                ready: self.ready,
            }),
        }
    }
}
impl NavigationModule {
    fn parse_request(&self, request: RequestBody, in_process: bool) -> Result<Command> {
        match request {
            RequestBody::Message { topic, payload } if topic == "navigation" => {
                Ok(serde_json::from_value(payload)?)
            }
            RequestBody::Invoke {
                command,
                registration,
                window,
            } => {
                if in_process {
                    ensure!(
                        window != 0 && window == self.window && registration == self.registration,
                        "stale navigation toolbar registration"
                    );
                }
                match command {
                    BACK => Ok(Command::Navigate(Action::Back)),
                    FORWARD => Ok(Command::Navigate(Action::Forward)),
                    _ => bail!("unknown navigation action"),
                }
            }
            _ => bail!("unsupported navigation request"),
        }
    }
    pub(crate) fn handle_in_process(
        &mut self,
        request: RequestBody,
        session: &Session,
    ) -> InProcessOutcome {
        let result = match self.parse_request(request, true) {
            Ok(cmd) => self.command(cmd, session),
            Err(error) => Err(self.nav_error(
                NavigationFailureKind::InvalidScopeOrTarget,
                error.to_string(),
            )),
        };
        let toolbar = self.next_toolbar().ok().flatten();
        (result, toolbar)
    }
}

pub(crate) type InProcessToolbarUpdate = (u64, u64, Vec<ToolbarAction>);
pub(crate) type InProcessOutcome = (
    std::result::Result<Reply, NavigationError>,
    Option<InProcessToolbarUpdate>,
);
impl ProcessModule for NavigationModule {
    fn handle(&mut self, request: RequestBody, e: &ComponentEmitter) -> Result<Value> {
        let command = self.parse_request(request, false)?;
        let result = self
            .command(command, e.session())
            .map_err(anyhow::Error::new);
        self.toolbar(e)?;
        result.and_then(|r| Ok(serde_json::to_value(r)?))
    }
}
fn candidate(old: &History, action: &Action, id: &str) -> Result<History> {
    let mut h = old.clone();
    match action {
        Action::Push(entry) => {
            h.entries.truncate(h.cursor.map_or(0, |i| i + 1));
            h.entries.push(entry.clone());
            if h.entries.len() > MAX_HISTORY_ENTRIES {
                let excess = h.entries.len() - MAX_HISTORY_ENTRIES;
                h.entries.drain(..excess);
            }
            h.cursor = Some(h.entries.len() - 1);
        }
        Action::Back => {
            h.cursor = Some(h.cursor.filter(|i| *i > 0).context("at beginning")? - 1);
        }
        Action::Forward => {
            let i = h.cursor.context("empty history")?;
            ensure!(i + 1 < h.entries.len(), "at end");
            h.cursor = Some(i + 1);
        }
    }
    h.revision = h.revision.checked_add(1).context("revision exhausted")?;
    h.last_commit_id = Some(id.into());
    h.validate(&h.history_id)?;
    Ok(h)
}
/// Fixed-catalogue factory: only child worker entry constructs navigation state.
pub fn create() -> Box<dyn ProcessModule> {
    Box::<NavigationModule>::default()
}
pub fn definition() -> tekes_ui_module_runtime::ComponentDefinition {
    tekes_ui_module_runtime::ComponentDefinition {
        id: MODULE_ID,
        capabilities: Capabilities::HEADLESS,
        create,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_root(prefix: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "{prefix}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn open_in_process(
        module: &mut NavigationModule,
        data_root: &Path,
        scope: &str,
        session: &Session,
    ) -> std::result::Result<NavigationHost, NavigationError> {
        let (reply, _) = module.handle_in_process(
            RequestBody::Message {
                topic: "navigation".into(),
                payload: serde_json::to_value(Command::Open {
                    data_root: data_root.to_owned(),
                    scope: scope.into(),
                    window: 1,
                })
                .unwrap(),
            },
            session,
        );
        let offer = match reply? {
            Reply::RestoreOffer(offer) => offer,
            other => panic!("unexpected open reply: {other:?}"),
        };
        let mut host = NavigationHost::new(session.clone());
        let label = offer
            .history
            .current()
            .map_or("empty", |e| e.id.as_str())
            .to_owned();
        let applied = host
            .restore(offer, |_| {
                Ok(format!("window:{}:{label}", session.host_epoch))
            })
            .unwrap();
        let (reply, _) = module.handle_in_process(
            RequestBody::Message {
                topic: "navigation".into(),
                payload: serde_json::to_value(Command::RecoveryApplied(applied)).unwrap(),
            },
            session,
        );
        let ready = match reply? {
            Reply::RecoveryReady(r) => r,
            other => panic!("unexpected ready reply: {other:?}"),
        };
        host.ready(&ready).unwrap();
        Ok(host)
    }

    #[test]
    fn preparation_failure_preserves_legacy_input_and_retry_loads_prepared_history() {
        let root = temp_root("tekes-nav-prepare");
        std::fs::create_dir(&root).unwrap();
        let source = root.join("legacy.json");
        let prepared = History {
            version: SUPPORTED_HISTORY_VERSION,
            history_id: "project-a".into(),
            revision: 1,
            last_commit_id: Some("legacy-commit".into()),
            cursor: Some(0),
            entries: vec![Entry {
                id: "legacy-doc".into(),
                route: "document".into(),
                params: json!({}),
            }],
        };
        let original = serde_json::to_vec(&prepared).unwrap();
        std::fs::write(&source, &original).unwrap();
        let blocker = root.join("legacy.pending.json");
        std::fs::write(&blocker, b"unfinished").unwrap();
        let scope = NavigationScope::new("project-a").unwrap();
        let storage = scope.storage_dir(&root).unwrap();
        let failure = *build_failure(
            scope.as_str(),
            &storage,
            NavigationFailureKind::PendingReconciliation {
                navigation_id: None,
            },
            "legacy journal unresolved",
        )
        .failure;
        let blocked = failure.clone();
        let prepare: PrepareCallback = Arc::new(move |data_root, scope| {
            // The coordinator must not acquire the history lock ahead of preparation.
            assert!(!scope.lock_path(data_root).unwrap().exists());
            if data_root.join("legacy.pending.json").exists() {
                return Err(NavigationError::new(blocked.clone()));
            }
            let target = scope.history_path(data_root).unwrap();
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            std::fs::copy(data_root.join("legacy.json"), target).unwrap();
            Ok(())
        });
        let mut session = Session {
            module: MODULE_ID.into(),
            instance: 1,
            host_epoch: 5,
        };
        let mut module = NavigationModule::new_in_process();
        module.set_prepare(Some(prepare.clone()));
        let result = open_in_process(&mut module, &root, scope.as_str(), &session);
        assert_eq!(*result.expect_err("open must fail").failure, failure);
        assert!(!storage.exists());
        assert_eq!(std::fs::read(&source).unwrap(), original);

        std::fs::remove_file(blocker).unwrap();
        session.instance += 1;
        let mut retried = NavigationModule::new_in_process();
        retried.set_prepare(Some(prepare));
        let host = open_in_process(&mut retried, &root, scope.as_str(), &session).unwrap();
        assert!(host.input_open);
        assert_eq!(host.target.as_ref(), prepared.current());
        assert_eq!(std::fs::read(&source).unwrap(), original);
        drop(retried);
        std::fs::remove_dir_all(root).unwrap();
    }

    fn push_in_process(
        module: &mut NavigationModule,
        host: &mut NavigationHost,
        session: &Session,
        entry: Entry,
    ) -> History {
        let (reply, _) = module.handle_in_process(
            RequestBody::Message {
                topic: "navigation".into(),
                payload: serde_json::to_value(Command::Navigate(Action::Push(entry))).unwrap(),
            },
            session,
        );
        let tx = match reply.unwrap() {
            Reply::Execute(tx) => tx,
            other => panic!("unexpected execute reply: {other:?}"),
        };
        let receipt = host
            .execute(tx.clone(), |_| {
                Ok(format!(
                    "window:{}:{}",
                    session.host_epoch,
                    tx.target.as_ref().map_or("empty", |e| e.id.as_str())
                ))
            })
            .unwrap();
        let (reply, _) = module.handle_in_process(
            RequestBody::Message {
                topic: "navigation".into(),
                payload: serde_json::to_value(Command::Applied(receipt)).unwrap(),
            },
            session,
        );
        let history = match reply.unwrap() {
            Reply::HistoryCommitted(h) => h,
            other => panic!("unexpected commit reply: {other:?}"),
        };
        host.committed(&tx, &history).unwrap();
        history
    }

    fn step_in_process(
        module: &mut NavigationModule,
        host: &mut NavigationHost,
        session: &Session,
        action: Action,
    ) -> History {
        let (reply, _) = module.handle_in_process(
            RequestBody::Message {
                topic: "navigation".into(),
                payload: serde_json::to_value(Command::Navigate(action)).unwrap(),
            },
            session,
        );
        let tx = match reply.unwrap() {
            Reply::Execute(tx) => tx,
            other => panic!("unexpected execute reply: {other:?}"),
        };
        let receipt = host
            .execute(tx.clone(), |_| {
                Ok(format!(
                    "window:{}:{}",
                    session.host_epoch,
                    tx.target.as_ref().map_or("empty", |e| e.id.as_str())
                ))
            })
            .unwrap();
        let (reply, _) = module.handle_in_process(
            RequestBody::Message {
                topic: "navigation".into(),
                payload: serde_json::to_value(Command::Applied(receipt)).unwrap(),
            },
            session,
        );
        let history = match reply.unwrap() {
            Reply::HistoryCommitted(h) => h,
            other => panic!("unexpected commit reply: {other:?}"),
        };
        host.committed(&tx, &history).unwrap();
        history
    }

    #[test]
    fn in_process_navigation_caps_history_and_commits_single_write() {
        let dir = temp_root("tekes-nav-inproc");
        let scope_dir = scope_directory(&dir, "test-nav").unwrap();
        let session = Session {
            module: MODULE_ID.into(),
            instance: 1,
            host_epoch: 7,
        };
        let mut module = NavigationModule::new_in_process();
        let mut host = open_in_process(&mut module, &dir, "test-nav", &session).unwrap();

        let total = MAX_HISTORY_ENTRIES + 10;
        let mut last_history = None;
        for i in 0..total {
            let entry = Entry {
                id: format!("entry-{i}"),
                route: "doc".into(),
                params: json!({ "index": i }),
            };
            let history = push_in_process(&mut module, &mut host, &session, entry);
            assert!(
                !scope_dir.join("nav.pending.json").exists(),
                "in-process commit must not create nav.pending.json"
            );
            last_history = Some(history);
        }
        let history = last_history.unwrap();
        assert_eq!(history.entries.len(), MAX_HISTORY_ENTRIES);
        assert_eq!(history.cursor, Some(MAX_HISTORY_ENTRIES - 1));
        assert_eq!(history.entries[0].id, "entry-10");
        assert_eq!(
            history.entries[MAX_HISTORY_ENTRIES - 1].id,
            format!("entry-{}", total - 1)
        );
        drop(module);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn single_data_root_isolates_scopes_across_a_b_a_cold_reopens_and_concurrent_writers() {
        let data_root = temp_root("tekes-nav-aba");
        let session1 = Session {
            module: MODULE_ID.into(),
            instance: 1,
            host_epoch: 10,
        };
        let session2 = Session {
            module: MODULE_ID.into(),
            instance: 1,
            host_epoch: 20,
        };
        let session3 = Session {
            module: MODULE_ID.into(),
            instance: 1,
            host_epoch: 30,
        };

        // Open A, push A1, A2, A3, Back to A2 (cursor = 1).
        let mut mod_a = NavigationModule::new_in_process();
        let mut host_a = open_in_process(&mut mod_a, &data_root, "scope-A", &session1).unwrap();
        for name in ["A1", "A2", "A3"] {
            push_in_process(
                &mut mod_a,
                &mut host_a,
                &session1,
                Entry {
                    id: name.into(),
                    route: "doc".into(),
                    params: json!({ "scope": "A", "name": name }),
                },
            );
        }
        let hist_a = step_in_process(&mut mod_a, &mut host_a, &session1, Action::Back);
        assert_eq!(hist_a.cursor, Some(1));
        assert_eq!(hist_a.current().unwrap().id, "A2");

        // Concurrent writer on different scope B succeeds under the SAME data_root,
        // while a competing second writer on scope A fails with ScopeLocked.
        let mut mod_b_concurrent = NavigationModule::new_in_process();
        let mut host_b =
            open_in_process(&mut mod_b_concurrent, &data_root, "scope-B", &session2).unwrap();
        let mut mod_a_competing = NavigationModule::new_in_process();
        let err_locked =
            open_in_process(&mut mod_a_competing, &data_root, "scope-A", &session2).unwrap_err();
        assert_eq!(err_locked.failure.kind, NavigationFailureKind::ScopeLocked);
        drop(mod_a_competing);

        // Close A, write B1, B2 in B, close B.
        drop(mod_a);
        let alpha_bytes = std::fs::read(
            scope_directory(&data_root, "scope-A")
                .unwrap()
                .join("nav.json"),
        )
        .unwrap();
        for name in ["B1", "B2"] {
            push_in_process(
                &mut mod_b_concurrent,
                &mut host_b,
                &session2,
                Entry {
                    id: name.into(),
                    route: "doc".into(),
                    params: json!({ "scope": "B", "name": name }),
                },
            );
        }
        drop(mod_b_concurrent);
        let beta_bytes = std::fs::read(
            scope_directory(&data_root, "scope-B")
                .unwrap()
                .join("nav.json"),
        )
        .unwrap();
        assert_eq!(
            std::fs::read(
                scope_directory(&data_root, "scope-A")
                    .unwrap()
                    .join("nav.json")
            )
            .unwrap(),
            alpha_bytes
        );

        // Reopen A cold: entries, cursor, and target belong solely to A, and B is untouched.
        let mut mod_a_reopen = NavigationModule::new_in_process();
        let host_a2 = open_in_process(&mut mod_a_reopen, &data_root, "scope-A", &session3).unwrap();
        assert_eq!(host_a2.target.as_ref().unwrap().id, "A2");
        let (inspect_reply, _) = mod_a_reopen.handle_in_process(
            RequestBody::Message {
                topic: "navigation".into(),
                payload: serde_json::to_value(Command::Inspect).unwrap(),
            },
            &session3,
        );
        let Reply::State { history, ready, .. } = inspect_reply.unwrap() else {
            panic!("expected State");
        };
        assert!(ready);
        assert_eq!(history.history_id, "scope-A");
        assert_eq!(history.cursor, Some(1));
        assert_eq!(
            history
                .entries
                .iter()
                .map(|e| e.id.as_str())
                .collect::<Vec<_>>(),
            vec!["A1", "A2", "A3"]
        );
        assert_eq!(
            std::fs::read(
                scope_directory(&data_root, "scope-B")
                    .unwrap()
                    .join("nav.json")
            )
            .unwrap(),
            beta_bytes
        );

        drop(mod_a_reopen);
        std::fs::remove_dir_all(data_root).unwrap();
    }

    #[test]
    fn structured_failures_preserve_original_files_and_allow_inplace_retry() {
        let data_root = temp_root("tekes-nav-failures");
        let session = Session {
            module: MODULE_ID.into(),
            instance: 1,
            host_epoch: 100,
        };

        // 1. ScopeMismatch preserves bytes & releases lock so in-place retry succeeds after fix.
        let scope = "project-alpha";
        let dir = scope_directory(&data_root, scope).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let mismatched = json!({
            "version": 1,
            "history_id": "tekes-workbench",
            "revision": 2,
            "last_commit_id": "nav-1",
            "cursor": 0,
            "entries": [{ "id": "legacy-1", "route": "doc", "params": { "k": "v" } }]
        });
        let bad_bytes = serde_json::to_vec_pretty(&mismatched).unwrap();
        std::fs::write(dir.join("nav.json"), &bad_bytes).unwrap();

        let mut module = NavigationModule::new_in_process();
        let err = open_in_process(&mut module, &data_root, scope, &session).unwrap_err();
        assert_eq!(
            err.failure.kind,
            NavigationFailureKind::ScopeMismatch {
                expected: scope.into(),
                found: "tekes-workbench".into()
            }
        );
        assert!(err.failure.original_files_preserved);
        assert_eq!(std::fs::read(dir.join("nav.json")).unwrap(), bad_bytes);

        // Fix file in place and retry with the same NavigationModule (no restart needed).
        let mut fixed = mismatched;
        fixed["history_id"] = json!(scope);
        std::fs::write(
            dir.join("nav.json"),
            serde_json::to_vec_pretty(&fixed).unwrap(),
        )
        .unwrap();
        let host = open_in_process(&mut module, &data_root, scope, &session).unwrap();
        assert_eq!(host.target.as_ref().unwrap().id, "legacy-1");
        drop(module);

        // 2. UnsupportedFormatVersion (even with extra unknown fields) preserves bytes.
        let future_scope = "future-scope";
        let future_dir = scope_directory(&data_root, future_scope).unwrap();
        std::fs::create_dir_all(&future_dir).unwrap();
        let future_bytes = br#"{"version":2,"future_field":true,"history_id":"future-scope","revision":0,"last_commit_id":null,"cursor":null,"entries":[]}"#;
        std::fs::write(future_dir.join("nav.json"), future_bytes).unwrap();
        let mut future_mod = NavigationModule::new_in_process();
        let err = open_in_process(&mut future_mod, &data_root, future_scope, &session).unwrap_err();
        assert_eq!(
            err.failure.kind,
            NavigationFailureKind::UnsupportedFormatVersion {
                found: 2,
                supported: 1
            }
        );
        assert_eq!(
            std::fs::read(future_dir.join("nav.json")).unwrap(),
            future_bytes
        );
        drop(future_mod);

        // 3. Corrupt JSON and invalid cursor classify as UnreadableData { file: History }.
        for (name, bytes) in [
            ("corrupt-json", b"{not-json".as_slice()),
            (
                "bad-cursor",
                br#"{"version":1,"history_id":"bad-cursor","revision":1,"last_commit_id":null,"cursor":5,"entries":[]}"#.as_slice(),
            ),
        ] {
            let d = scope_directory(&data_root, name).unwrap();
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("nav.json"), bytes).unwrap();
            let mut m = NavigationModule::new_in_process();
            let err = open_in_process(&mut m, &data_root, name, &session).unwrap_err();
            assert_eq!(
                err.failure.kind,
                NavigationFailureKind::UnreadableData {
                    file: NavigationStorageFile::History
                }
            );
            assert_eq!(std::fs::read(d.join("nav.json")).unwrap(), bytes);
        }

        // 4. Corrupt nav.pending.json classifies as UnreadableData { file: Pending }.
        let p_scope = "corrupt-pending";
        let p_dir = scope_directory(&data_root, p_scope).unwrap();
        std::fs::create_dir_all(&p_dir).unwrap();
        std::fs::write(p_dir.join("nav.pending.json"), b"{bad-pending").unwrap();
        let mut pm = NavigationModule::new_in_process();
        let err = open_in_process(&mut pm, &data_root, p_scope, &session).unwrap_err();
        assert_eq!(
            err.failure.kind,
            NavigationFailureKind::UnreadableData {
                file: NavigationStorageFile::Pending
            }
        );
        assert_eq!(
            std::fs::read(p_dir.join("nav.pending.json")).unwrap(),
            b"{bad-pending"
        );

        std::fs::remove_dir_all(data_root).unwrap();
    }
}
