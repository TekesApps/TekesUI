//! Headless pure-Rust UX state primitives: optimistic mutations, SWR resources,
//! URL query encoding/parsing, pointer-dwell prefetch intent, offline edit queues,
//! Lamport LWW CRDTs, and anti-dark-pattern choice symmetry auditing.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::time::Duration;
use tekes_ui_scene::Point;

/// Monotonic token identifying an optimistic mutation in [`OptimisticState`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OptimisticToken(pub u64);

#[derive(Clone, Debug, PartialEq)]
struct PendingOptimistic<T> {
    token: OptimisticToken,
    value: T,
    key: Option<String>,
}

/// Race-fenced optimistic state container with rollback and idempotency support.
#[derive(Clone, Debug, PartialEq)]
pub struct OptimisticState<T = ()> {
    committed: T,
    pending: VecDeque<PendingOptimistic<T>>,
    next_token: u64,
    highest_committed_token: u64,
    seen_keys: HashSet<String>,
}

impl<T> OptimisticState<T> {
    /// Creates a new [`OptimisticState`] seeded with the committed value.
    pub fn new(committed: T) -> Self {
        Self {
            committed,
            pending: VecDeque::new(),
            next_token: 1,
            highest_committed_token: 0,
            seen_keys: HashSet::new(),
        }
    }

    /// Returns the latest optimistic value if any mutations are pending, or the committed value.
    pub fn value(&self) -> &T {
        self.pending
            .back()
            .map_or(&self.committed, |entry| &entry.value)
    }

    /// Returns the last server-confirmed committed value.
    pub fn committed(&self) -> &T {
        &self.committed
    }

    /// Returns `true` if there is at least one unconfirmed optimistic mutation.
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Returns the number of currently pending optimistic mutations.
    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    /// Applies an optimistic update and returns its monotonic token.
    pub fn apply_optimistic(&mut self, next: T) -> OptimisticToken {
        let token = OptimisticToken(self.next_token);
        self.next_token = self.next_token.saturating_add(1);
        self.pending.push_back(PendingOptimistic {
            token,
            value: next,
            key: None,
        });
        token
    }

    /// Applies an optimistic update guarded by an idempotency key.
    ///
    /// Returns `None` if `key` was already applied and not rolled back.
    pub fn apply_idempotent(&mut self, key: impl Into<String>, next: T) -> Option<OptimisticToken> {
        let key = key.into();
        if !self.seen_keys.insert(key.clone()) {
            return None;
        }
        let token = OptimisticToken(self.next_token);
        self.next_token = self.next_token.saturating_add(1);
        self.pending.push_back(PendingOptimistic {
            token,
            value: next,
            key: Some(key),
        });
        Some(token)
    }

    /// Commits the pending mutation identified by `token`, fencing stale or unknown tokens.
    ///
    /// Committing a newer token also retires all earlier pending mutations up through `token`.
    pub fn commit(&mut self, token: OptimisticToken) -> bool {
        if token.0 < self.highest_committed_token || token.0 == 0 {
            return false;
        }
        let Some(pos) = self.pending.iter().position(|entry| entry.token == token) else {
            return false;
        };
        let mut committed_entry = None;
        for _ in 0..=pos {
            committed_entry = self.pending.pop_front();
        }
        if let Some(entry) = committed_entry {
            self.committed = entry.value;
            self.highest_committed_token = token.0;
            true
        } else {
            false
        }
    }

    /// Rolls back the pending mutation identified by `token`.
    ///
    /// If the mutation carried an idempotency key, the key is released for retry.
    pub fn rollback(&mut self, token: OptimisticToken) -> bool {
        let Some(pos) = self.pending.iter().position(|entry| entry.token == token) else {
            return false;
        };
        if let Some(removed) = self.pending.remove(pos) {
            if let Some(key) = removed.key {
                self.seen_keys.remove(&key);
            }
            true
        } else {
            false
        }
    }
}

/// Lifecycle phase of a [`RevalidatingResource`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ResourcePhase {
    #[default]
    Idle,
    Loading,
    Revalidating,
    Ready,
    Failed,
}

/// Generation-fenced stale-while-revalidate (SWR) resource state machine.
#[derive(Clone, Debug, PartialEq)]
pub struct RevalidatingResource<T = ()> {
    phase: ResourcePhase,
    data: Option<T>,
    error: Option<String>,
    generation: u64,
    fetch_started_at: Option<Duration>,
}

impl<T> Default for RevalidatingResource<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> RevalidatingResource<T> {
    /// Creates an idle resource with no cached data.
    pub fn new() -> Self {
        Self {
            phase: ResourcePhase::Idle,
            data: None,
            error: None,
            generation: 0,
            fetch_started_at: None,
        }
    }

    /// Creates a ready resource pre-populated with initial data.
    pub fn with_initial(value: T) -> Self {
        Self {
            phase: ResourcePhase::Ready,
            data: Some(value),
            error: None,
            generation: 0,
            fetch_started_at: None,
        }
    }

    /// Returns the current lifecycle phase.
    pub fn phase(&self) -> ResourcePhase {
        self.phase
    }

    /// Returns cached or resolved data if present, including stale data while revalidating or failed.
    pub fn data(&self) -> Option<&T> {
        self.data.as_ref()
    }

    /// Returns the latest error message if the last active fetch failed.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Starts a fetch at `now`, returning a new generation token used to fence stale responses.
    pub fn begin_fetch(&mut self, now: Duration) -> u64 {
        self.generation = self.generation.saturating_add(1);
        self.fetch_started_at = Some(now);
        self.error = None;
        self.phase = if self.data.is_some() {
            ResourcePhase::Revalidating
        } else {
            ResourcePhase::Loading
        };
        self.generation
    }

    /// Resolves the resource if `generation` matches the latest fetch.
    pub fn resolve(&mut self, generation: u64, value: T) -> bool {
        if generation == 0 || generation != self.generation {
            return false;
        }
        self.data = Some(value);
        self.error = None;
        self.phase = ResourcePhase::Ready;
        self.fetch_started_at = None;
        true
    }

    /// Marks the resource failed if `generation` matches the latest fetch, preserving stale data.
    pub fn fail(&mut self, generation: u64, message: impl Into<String>) -> bool {
        if generation == 0 || generation != self.generation {
            return false;
        }
        self.error = Some(message.into());
        self.phase = ResourcePhase::Failed;
        self.fetch_started_at = None;
        true
    }

    /// Returns `true` when initial loading has lasted at least `delay` with no cached data.
    pub fn should_show_spinner(&self, now: Duration, delay: Duration) -> bool {
        self.phase == ResourcePhase::Loading
            && self.data.is_none()
            && self
                .fetch_started_at
                .is_some_and(|start| now.saturating_sub(start) >= delay)
    }
}

/// Deterministic, sorted URL query parameter bag with RFC-3986 percent encoding.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UrlQueryState {
    params: BTreeMap<String, String>,
}

impl UrlQueryState {
    /// Creates an empty [`UrlQueryState`].
    pub fn new() -> Self {
        Self {
            params: BTreeMap::new(),
        }
    }

    /// Parses a full URL (`...?k=v#frag`), leading-`?` query string, or raw `k=v&...` pairs.
    pub fn parse(input: &str) -> Self {
        let without_fragment = input.split('#').next().unwrap_or("");
        let query = if let Some((_, q)) = without_fragment.split_once('?') {
            q
        } else if without_fragment.contains("://") || without_fragment.starts_with('/') {
            ""
        } else {
            without_fragment
        };

        let mut state = Self::new();
        for pair in query.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (raw_k, raw_v) = match pair.split_once('=') {
                Some((k, v)) => (k, v),
                None => (pair, ""),
            };
            let key = percent_decode(raw_k);
            if key.is_empty() {
                continue;
            }
            let value = percent_decode(raw_v);
            state.params.insert(key, value);
        }
        state
    }

    /// Looks up a decoded parameter value by key.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.params.get(key).map(String::as_str)
    }

    /// Inserts or replaces a query parameter.
    pub fn set(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.params.insert(key.into(), value.into());
    }

    /// Removes a query parameter and returns its previous value if present.
    pub fn remove(&mut self, key: &str) -> Option<String> {
        self.params.remove(key)
    }

    /// Returns the number of parameters.
    pub fn len(&self) -> usize {
        self.params.len()
    }

    /// Returns `true` when there are no parameters.
    pub fn is_empty(&self) -> bool {
        self.params.is_empty()
    }

    /// Encodes parameters sorted by key using RFC-3986 unreserved characters and uppercase `%XX`.
    pub fn encode(&self) -> String {
        let mut out = String::new();
        for (idx, (k, v)) in self.params.iter().enumerate() {
            if idx > 0 {
                out.push('&');
            }
            percent_encode_into(k, &mut out);
            out.push('=');
            percent_encode_into(v, &mut out);
        }
        out
    }

    /// Formats `base` combined with the encoded query parameters, preserving any `#fragment`.
    pub fn format_with_base(&self, base: &str) -> String {
        if self.params.is_empty() {
            return base.to_owned();
        }
        let encoded = self.encode();
        let (base_no_frag, frag_opt) = match base.split_once('#') {
            Some((b, f)) => (b, Some(f)),
            None => (base, None),
        };

        let mut out = String::from(base_no_frag);
        if base_no_frag.ends_with('?') || base_no_frag.ends_with('&') {
            out.push_str(&encoded);
        } else if base_no_frag.contains('?') {
            out.push('&');
            out.push_str(&encoded);
        } else {
            out.push('?');
            out.push_str(&encoded);
        }
        if let Some(frag) = frag_opt {
            out.push('#');
            out.push_str(frag);
        }
        out
    }
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'A'..=b'F' => Some(b - b'A' + 10),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    match String::from_utf8(out) {
        Ok(s) => s,
        Err(err) => String::from_utf8_lossy(err.as_bytes()).into_owned(),
    }
}

fn percent_encode_into(input: &str, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
}

/// Dwell- and velocity-gated hover prefetch intent recognizer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrefetchIntent {
    dwell: Duration,
    max_speed_pt_per_s: f32,
    hovered: Option<u64>,
    entered_at: Option<Duration>,
    last_pos: Option<Point>,
    last_time: Option<Duration>,
    triggered: bool,
}

impl PrefetchIntent {
    /// Creates a new [`PrefetchIntent`] requiring `dwell` at or below `max_speed_pt_per_s`.
    pub fn new(dwell: Duration, max_speed_pt_per_s: f32) -> Self {
        let clamped_speed = if max_speed_pt_per_s.is_finite() {
            max_speed_pt_per_s.max(0.0)
        } else {
            0.0
        };
        Self {
            dwell,
            max_speed_pt_per_s: clamped_speed,
            hovered: None,
            entered_at: None,
            last_pos: None,
            last_time: None,
            triggered: false,
        }
    }

    /// Processes a pointer move over `target_id` at `pos` and timestamp `now`.
    ///
    /// Returns `Some(target_id)` once when the pointer dwells cleanly on the same target.
    pub fn pointer_move(&mut self, target_id: u64, pos: Point, now: Duration) -> Option<u64> {
        if !pos.x.is_finite() || !pos.y.is_finite() {
            self.cancel();
            return None;
        }

        if self.hovered != Some(target_id) {
            self.hovered = Some(target_id);
            self.entered_at = Some(now);
            self.last_pos = Some(pos);
            self.last_time = Some(now);
            self.triggered = false;
            return None;
        }

        let speed_exceeded =
            if let (Some(prev_pos), Some(prev_time)) = (self.last_pos, self.last_time) {
                let dist = (pos.x - prev_pos.x).hypot(pos.y - prev_pos.y);
                let dt = now.saturating_sub(prev_time).as_secs_f32();
                if dt == 0.0 {
                    dist > 0.0
                } else {
                    let speed = dist / dt;
                    !speed.is_finite() || speed > self.max_speed_pt_per_s
                }
            } else {
                false
            };

        self.last_pos = Some(pos);
        self.last_time = Some(now);

        if speed_exceeded {
            self.entered_at = Some(now);
            return None;
        }

        if !self.triggered
            && self
                .entered_at
                .is_some_and(|start| now.saturating_sub(start) >= self.dwell)
        {
            self.triggered = true;
            return Some(target_id);
        }

        None
    }

    /// Cancels any active hover dwell and clears pointer tracking state.
    pub fn cancel(&mut self) {
        self.hovered = None;
        self.entered_at = None;
        self.last_pos = None;
        self.last_time = None;
        self.triggered = false;
    }

    /// Resets the currently tracked target state (e.g. on pointer leave).
    pub fn reset_target(&mut self) {
        self.cancel();
    }
}

/// Queued local edit entry awaiting synchronization in [`LocalEditQueue`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingEdit<Op = ()> {
    pub id: u64,
    pub idempotency_key: String,
    pub op: Op,
    pub attempts: u32,
}

/// Bounded offline-aware local mutation queue with single in-flight sync and idempotency keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalEditQueue<Op = ()> {
    capacity: usize,
    offline: bool,
    queue: VecDeque<PendingEdit<Op>>,
    in_flight: Option<u64>,
    next_id: u64,
    seen_keys: HashSet<String>,
}

impl<Op> LocalEditQueue<Op> {
    /// Creates a new [`LocalEditQueue`] with `capacity` clamped to at least `1`.
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            offline: false,
            queue: VecDeque::new(),
            in_flight: None,
            next_id: 1,
            seen_keys: HashSet::new(),
        }
    }

    /// Switches offline mode on or off; while offline, [`Self::next_to_sync`] yields `None`.
    pub fn set_offline(&mut self, offline: bool) {
        self.offline = offline;
    }

    /// Returns `true` if the queue is currently offline.
    pub fn is_offline(&self) -> bool {
        self.offline
    }

    /// Returns the number of unacknowledged edits in the queue (including any in-flight edit).
    pub fn len(&self) -> usize {
        self.queue.len()
    }

    /// Returns `true` when no unacknowledged edits remain.
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Enqueues a new edit guarded by `key`, returning its assigned edit ID.
    ///
    /// Returns `None` if `key` is empty, already queued/acknowledged, or the queue is at capacity.
    pub fn enqueue(&mut self, key: impl Into<String>, op: Op) -> Option<u64> {
        let key = key.into();
        if key.is_empty() || self.queue.len() >= self.capacity || self.seen_keys.contains(&key) {
            return None;
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        self.seen_keys.insert(key.clone());
        self.queue.push_back(PendingEdit {
            id,
            idempotency_key: key,
            op,
            attempts: 0,
        });
        Some(id)
    }

    /// Returns the next edit to sync if online and no edit is currently in flight.
    pub fn next_to_sync(&mut self) -> Option<&PendingEdit<Op>> {
        if self.offline || self.in_flight.is_some() {
            return None;
        }
        let id = self.queue.front()?.id;
        self.in_flight = Some(id);
        self.queue.front()
    }

    /// Acknowledges completion of the currently in-flight edit matching `id`.
    pub fn ack(&mut self, id: u64) -> bool {
        if self.in_flight != Some(id) {
            return false;
        }
        if self.queue.front().is_some_and(|entry| entry.id == id) {
            self.queue.pop_front();
            self.in_flight = None;
            true
        } else {
            false
        }
    }

    /// Records a failed sync attempt for the in-flight edit matching `id` and releases it for retry.
    pub fn fail_retry(&mut self, id: u64) -> bool {
        if self.in_flight != Some(id) {
            return false;
        }
        if let Some(entry) = self.queue.front_mut().filter(|entry| entry.id == id) {
            entry.attempts = entry.attempts.saturating_add(1);
            self.in_flight = None;
            true
        } else {
            false
        }
    }
}

/// Last-Write-Wins (LWW) CRDT register ordered by `(clock, writer_peer_id)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LwwRegister<T = ()> {
    value: T,
    clock: u64,
    peer_id: u64,
    writer_peer_id: u64,
}

impl<T> LwwRegister<T> {
    /// Creates a new [`LwwRegister`] initialized for `peer_id` at clock `0`.
    pub fn new(value: T, peer_id: u64) -> Self {
        Self {
            value,
            clock: 0,
            peer_id,
            writer_peer_id: peer_id,
        }
    }

    /// Returns the current winning register value.
    pub fn value(&self) -> &T {
        &self.value
    }

    /// Returns the current Lamport clock.
    pub fn clock(&self) -> u64 {
        self.clock
    }

    /// Returns this replica's local peer ID.
    pub fn peer_id(&self) -> u64 {
        self.peer_id
    }

    /// Writes a new local value, advancing the Lamport clock by `1`.
    pub fn set(&mut self, value: T) {
        self.clock = self.clock.saturating_add(1);
        self.writer_peer_id = self.peer_id;
        self.value = value;
    }
}

impl<T: Clone> LwwRegister<T> {
    /// Merges `other` into `self`, returning `true` if `self`'s value/timestamp was updated.
    pub fn merge(&mut self, other: &Self) -> bool {
        if (other.clock, other.writer_peer_id) > (self.clock, self.writer_peer_id) {
            self.value = other.value.clone();
            self.clock = other.clock;
            self.writer_peer_id = other.writer_peer_id;
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LwwEntry<V> {
    value: Option<V>,
    clock: u64,
    peer_id: u64,
}

/// Last-Write-Wins (LWW) CRDT map with Lamport clocks and tombstone removals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LwwMap<K = String, V = String> {
    peer_id: u64,
    clock: u64,
    entries: BTreeMap<K, LwwEntry<V>>,
}

impl<K: Ord + Clone, V> LwwMap<K, V> {
    /// Creates an empty [`LwwMap`] owned by `peer_id`.
    pub fn new(peer_id: u64) -> Self {
        Self {
            peer_id,
            clock: 0,
            entries: BTreeMap::new(),
        }
    }

    /// Inserts or updates `key` with `value`, advancing the replica's Lamport clock.
    pub fn insert(&mut self, key: K, value: V) {
        self.clock = self.clock.saturating_add(1);
        self.entries.insert(
            key,
            LwwEntry {
                value: Some(value),
                clock: self.clock,
                peer_id: self.peer_id,
            },
        );
    }

    /// Records a tombstone removal for `key`, advancing the replica's Lamport clock.
    pub fn remove(&mut self, key: &K) {
        self.clock = self.clock.saturating_add(1);
        self.entries.insert(
            key.clone(),
            LwwEntry {
                value: None,
                clock: self.clock,
                peer_id: self.peer_id,
            },
        );
    }

    /// Returns the current live value for `key`, or `None` if absent or tombstoned.
    pub fn get(&self, key: &K) -> Option<&V> {
        self.entries.get(key).and_then(|entry| entry.value.as_ref())
    }

    /// Returns the number of live (non-tombstoned) keys in the map.
    pub fn len(&self) -> usize {
        self.entries
            .values()
            .filter(|entry| entry.value.is_some())
            .count()
    }

    /// Returns `true` when no live keys exist in the map.
    pub fn is_empty(&self) -> bool {
        !self.entries.values().any(|entry| entry.value.is_some())
    }
}

impl<K: Ord + Clone, V: Clone> LwwMap<K, V> {
    /// Merges `other` into `self`, synchronizing the Lamport clock and per-key winners.
    ///
    /// Returns `true` if any key entry in `self` was inserted or replaced.
    pub fn merge(&mut self, other: &Self) -> bool {
        let mut changed = false;
        for (key, other_entry) in &other.entries {
            match self.entries.get_mut(key) {
                Some(current) => {
                    if (other_entry.clock, other_entry.peer_id) > (current.clock, current.peer_id) {
                        *current = other_entry.clone();
                        changed = true;
                    }
                }
                None => {
                    self.entries.insert(key.clone(), other_entry.clone());
                    changed = true;
                }
            }
        }
        if other.clock > self.clock {
            self.clock = other.clock;
        }
        changed
    }
}

/// Metadata describing an action choice for anti-dark-pattern symmetry auditing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChoiceDescriptor {
    pub label: String,
    pub is_primary: bool,
    pub is_destructive: bool,
    pub is_cancel: bool,
    pub visible: bool,
}

impl ChoiceDescriptor {
    /// Builds a [`ChoiceDescriptor`] from a [`crate::ButtonVariant`], enforcing that
    /// `DestructiveSolid` carries primary-level prominence while `Destructive` remains
    /// a non-primary inline destructive action.
    pub fn from_button_variant(
        label: impl Into<String>,
        variant: crate::ButtonVariant,
        is_cancel: bool,
        visible: bool,
    ) -> Self {
        Self {
            label: label.into(),
            is_primary: matches!(
                variant,
                crate::ButtonVariant::Primary | crate::ButtonVariant::DestructiveSolid
            ),
            is_destructive: matches!(
                variant,
                crate::ButtonVariant::Destructive | crate::ButtonVariant::DestructiveSolid
            ),
            is_cancel,
            visible,
        }
    }
}

/// Symmetry or anti-dark-pattern issues detected by [`audit_choice_symmetry`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChoiceSymmetryIssue {
    MissingCancelPath,
    DestructivePrimaryWithoutSafeDefault,
    HiddenCancelOption,
    AsymmetricProminence,
}

/// Audits a set of presented action choices for manipulative asymmetry or missing safe exits.
pub fn audit_choice_symmetry(choices: &[ChoiceDescriptor]) -> Vec<ChoiceSymmetryIssue> {
    let mut issues = Vec::new();

    let has_hidden_cancel = choices.iter().any(|c| c.is_cancel && !c.visible);
    let has_visible_safe_cancel = choices
        .iter()
        .any(|c| c.visible && c.is_cancel && !c.is_destructive);
    let has_destructive = choices.iter().any(|c| c.visible && c.is_destructive);
    let has_primary_destructive = choices
        .iter()
        .any(|c| c.visible && c.is_destructive && c.is_primary);
    let visible_primary_count = choices.iter().filter(|c| c.visible && c.is_primary).count();

    if has_hidden_cancel {
        issues.push(ChoiceSymmetryIssue::HiddenCancelOption);
    }
    if has_destructive && !has_visible_safe_cancel {
        issues.push(ChoiceSymmetryIssue::MissingCancelPath);
    }
    if has_primary_destructive && !has_visible_safe_cancel {
        issues.push(ChoiceSymmetryIssue::DestructivePrimaryWithoutSafeDefault);
    }
    if visible_primary_count > 1 {
        issues.push(ChoiceSymmetryIssue::AsymmetricProminence);
    }

    issues
}
