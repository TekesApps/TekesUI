# tekes-ui-dynamic

Optional, protocol-agnostic dynamic content runtime layered cleanly **above** `tekes-ui-controls` and `ContentHost`.

- Zero reverse dependencies: `tekes-ui-controls`, `tekes-ui-tokens`, `tekes-ui-scene`, `tekes-ui-text`, and `tekes-ui-app-host` never depend on this crate.
- Zero external/network/filesystem I/O and zero `serde`/`serde_json` dependency.
- Protocol-specific syntax and wire encodings belong in separate adapter crates (next batch: `#572` for A2UI v1.0).
- Provides normalized `DataOp::Set` / `DataOp::Delete` (explicit `Null` distinct from deletion), `EvalScope`, `InvocationPolicy`, per-session `SessionId` + monotonic `SurfaceGeneration`, stable `ComponentId` incremental reconciliation over real `ContentHost`, keyless-template misbinding protection, `DraftSyncState` IME/draft protection, and deterministic `ResourceQuota` enforcement.

Design reference: `docs/design/dynamic-ui.md` (tracking `#570`, scope `#571`).
