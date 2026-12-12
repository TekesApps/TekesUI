# Virtual Collection & Large-Document Contract (#131)

- **Design Issue**: [#131](https://github.com/TekesApps/TekesUI/issues/131) (tracked in [#496](https://github.com/TekesApps/TekesUI/issues/496))
- **Parent Plan**: [#56](https://github.com/TekesApps/TekesUI/issues/56)
- **Dependencies**: #22, #25, #28, #42, #66, #67, #68
- **Related Baselines**: [ScrollArea Viewport & Lazy Content](scroll-viewport.md), [Markdown Projected Editing](markdown-projected-editing.md)

---

## 1. Context & Existing Reusable Contracts

TekesUI already owns strong typed collection, scrolling, text-editing, and reading-anchor primitives that this virtualization contract reuses without duplicating:

1. **Keyed Collection Models & Views (`crates/tekes-ui-controls/src/composition/`)**:
   - `KeyedSelectableListContent`: keyed list rows with stable keys (`K`), `ListBudget`, exposure tracking, and slot metric caching.
   - `TreeContent`: hierarchical node model with `TreeNodeKey`, expand/collapse state, and `TreeMetricCache`.
   - `DataTableContent`: keyed column/row table model (`KeyedDataTable`) with `TableBudget` and `TableContentMetrics`.
2. **Scroll Geometry & Viewport Physics (`crates/tekes-ui-controls/src/scroll_view.rs`, `layout.rs`, `composition/containers.rs`)**:
   - `ScrollArea` (exported from `tekes_ui_controls::ScrollArea`, backed by `ScrollView`) owns scroll offsets, content/viewport extents, `ScrollPolicy`, elastic rebound, momentum, `ScrollSnapAxis`, and `ScrollGeometry` coordinate transformations.
   - `ScrollContent` wires `ScrollArea` into the composition host with ancestor clipping and `ContentReadingState`.
3. **Read-Only Documents & Reading Checkpoints (`reading.rs`, `composition/content_reading/checkpoint.rs`)**:
   - `ReadingController` manages versioned read-only `TextSurface` updates (`ReadingDocumentVersion`, `TextRangeMapping`, `ReflowAnchor`) and explicit `FollowingLatest` vs history mode.
   - `ContentReadingCheckpoint` persists business-keyed reading positions (`ContentReadingPosition::FollowingLatest` or `History { item, within, screen_y, fallback }`) without coupling persistence to ephemeral `ComponentId`s.
4. **Editable Text & IME (`text_input.rs`, `text_surface.rs`)**:
   - `TextInput` and `TextSurface` own UTF-16/grapheme-safe editing, `NSTextInputClient` marked-text composition, undo/redo, and CoreText shaping.

---

## 2. Actual Gaps Addressed by This Contract

While `ScrollArea` and the collection models already separate data identity from rendering geometry, four concrete gaps prevented O(visible) scaling for large or variable-height datasets:

1. **Missing $O(\log N)$ Prefix-Sum Offset Index**:
   - Existing `ListView`, `TreeView`, and `DataTableView` store flat per-item height vectors and scan linearly or realize full child slices. Without a Fenwick-tree (`VirtualHeightIndex`) prefix-sum index, locating the first visible index at a scroll offset or updating a single row's measured height requires $O(N)$ work per frame.
2. **Windowing & Overscan Outside Small Flat Vectors**:
   - Without a shared `VirtualViewport` windowing primitive (`VirtualRange`), consumers have no standard way to slice `[overscan_start..overscan_end]` and replace offscreen items with `leading_spacer` and `trailing_spacer` extents while preserving total scroll extent (`total_height`).
3. **Mount / Eviction Budget & Post-Eviction Anchor Compensation**:
   - Dynamically measured rows, prepended history items, deletions, and key reorders mutate cumulative offsets above the viewport. Without `VirtualAnchor` capture/reconciliation and delta compensation (`update_measured_height`), scroll positions jump visibly during asynchronous measurement or background list updates.
4. **Explicit Non-Goals**:
   - **No replacement of `ScrollArea` physics**: elastic bounce, deceleration, scrollbar hit-testing, and `ScrollSnapAxis` stay solely in `ScrollArea`.
   - **No forced migration of small static collections**: non-virtualized `KeyedSelectableListContent`, `TreeContent`, `DataTableContent`, `ListView`, `TreeView`, and `DataTableView` keep their exact default behavior and zero extra overhead.
   - **No premature rewrite of `RichContent` or `TextInput` into virtual row widgets**: read-only `RichDocument` (#25) and single-surface `TextInput` IME/selection semantics remain intact; F3 large-document virtualization builds behind a block/line boundary (Section 5).

---

## 3. Single-Owner State Model

```
+-------------------------------------------------------------------+
| Data Source / Host Model (Business Keys + Domain State)           |
|  - KeyedSelectableListContent / TreeContent / DataTableContent    |
+---------------------------------+---------------------------------+
                                  | keys + reconcile
                                  v
+-------------------------------------------------------------------+
| VirtualViewport (tekes_ui_controls::virtualization)               |
|  - Owns ordered Vec<VirtualItemKey>                               |
|  - Owns VirtualHeightIndex (Fenwick tree + f32 heights)           |
|  - Owns overscan item count                                       |
|  - Computes VirtualRange + VirtualAnchor + scroll compensation    |
+---------------------------------+---------------------------------+
                                  | visible_range(scroll, vh)
                                  | total_height -> content extent
                                  v
+-------------------------------------------------------------------+
| ScrollArea (tekes_ui_controls::ScrollArea)                        |
|  - Owns scroll offset, elastic rebound, momentum, ScrollSnapAxis  |
|  - Owns viewport Rect & ScrollGeometry                            |
+-------------------------------------------------------------------+
```

Ownership boundaries are strict:
- **`VirtualViewport`** is the sole owner of the ordered key slice (`keys`), per-item height estimates/measurements (`VirtualHeightIndex`), and `overscan` margin. It is pure, deterministic, headless Rust (`std`-only) with $O(\log N)$ offset lookup and measurement updates.
- **`ScrollArea`** remains the sole owner of scroll offset, gesture/wheel deltas, rebound, snap points, and scrollbar interaction. The host feeds `VirtualViewport::total_height()` into `ScrollArea` layout extent and passes `ScrollArea.offset.y` + `viewport.height` into `VirtualViewport::visible_range(...)`.
- **View/Composition Adapters** own the bounded pool of mounted child slots corresponding to `overscan_start..overscan_end` and must never feed raw un-anchored scroll resets back into `ScrollArea` when offscreen items measure or reconcile.

---

## 4. Virtualization Lifecycle & Invariants

### 4.1 Stable `VirtualItemKey`
Every virtualized row, node, or block carries a caller-assigned `VirtualItemKey(pub u64)` derived from stable business identity rather than positional index. Positional indices are ephemeral across filtering, prepending, insertion, deletion, and sorting.

### 4.2 Visible Range & Overscan Windowing
Given `(scroll_offset, viewport_height)`:
1. Clamp scroll into `[0.0, total_height]` (non-finite or negative `scroll_offset` clamps to `0.0`).
2. If `keys.is_empty()` or `viewport_height` is non-finite or `<= 0.0`, return an empty range (`start = 0, end = 0, overscan_start = 0, overscan_end = 0`) with `trailing_spacer = total_height`.
3. Otherwise locate `start = index_at_offset(clamped_scroll)` and `end` covering `[clamped_scroll, clamped_scroll + viewport_height)` in $O(\log N)$ via Fenwick binary lifting.
4. Expand `[start..end)` by `overscan` on each side into `[overscan_start..overscan_end)` clamped to `[0..len]`.
5. Compute spacers:
   - `leading_spacer = offset_of(overscan_start)`
   - `trailing_spacer = (total_height - offset_of(overscan_end)).max(0.0)`
   - Invariant: `leading_spacer + sum(heights[overscan_start..overscan_end]) + trailing_spacer == total_height` (within `f32` precision).

### 4.3 Recycle & Eviction Budget
- Mounted child instances are bounded by `(end - start) + 2 * overscan` plus any pinned active items (focused row, active IME composition, active pointer drag, or pending accessibility target).
- Items moving out of `overscan_start..overscan_end` are detached/recycled into a bounded pool rather than destroyed and re-allocated per pixel of scroll; their measured heights remain cached in `VirtualHeightIndex` (and across key updates via `reconcile_keys`).
- Eviction never drops business state owned by the data model (selection, checked state, or `ContentReadingCheckpoint` history).

### 4.4 Height Estimation & Dynamic Measurement Delta Compensation
- Unmeasured items start at a sanitized `default_height` (`>= 1.0` pt; non-finite or `<= 0.0` defaults sanitize to `1.0`).
- When a mounted item is laid out and measured at `height` (any finite `>= 0.0`; non-finite or negative measurements are ignored):
  - `VirtualHeightIndex::set_measured_height` updates the Fenwick tree in $O(\log N)$ and returns `delta = next - old`.
  - `VirtualViewport::update_measured_height(index, height, scroll_offset)` checks `item_top < scroll_offset`. If the measured item starts strictly above the viewport top and `delta != 0.0`, the returned scroll offset shifts by `delta` (`(scroll_offset + delta).max(0.0)`) so visible items below it remain visually stationary. Items at or below `scroll_offset` leave `scroll_offset` untouched.
- When the backing key list changes (prepend, append, deletion, reorder):
  1. Call `capture_anchor(scroll_offset)` before mutating keys to record the top-visible `VirtualItemKey` and its `offset_in_viewport = offset_of(idx) - scroll_offset.max(0.0)`.
  2. Call `reconcile_keys(new_keys, scroll_offset, anchor)` to preserve measured heights of all surviving keys in $O(N)$ and compute `(new_offset_of(new_idx) - anchor.offset_in_viewport).max(0.0)` if the anchor key survives.

---

## 5. F3 Rich Document & Long-Text Virtualization Strategy

### 5.1 Rope Evaluation vs. Block/Line Virtualization
For F3 large rich documents and multi-megabyte text buffers, there are two complementary axes:

| Concern | Rope (Chunked B-Tree) | Block / Line Virtualization (`VirtualViewport`) |
|---|---|---|
| Primary problem solved | Sub-millisecond $O(\log N)$ edits, slicing, line/UTF-16 byte mapping on huge single-buffer text | $O(\text{visible})$ layout, CoreText shaping, paint, and memory for variable-height blocks/paragraphs |
| Edit / Undo / IME compatibility | Ideal backing store for huge editable text once `TextInput` storage abstracts over `&str` | Pairs directly with `RichDocument` blocks or per-paragraph `TextSurface` slices without breaking `TextInput` |
| Selection & A11y continuity | Keeps single contiguous UTF-16 offset space for `NSTextInputClient` | Requires document-level selection & `ContentReadingCheckpoint` coordination across recycled blocks |

**Architectural decision**:
- **Read-only F3 documents / logs / transcripts (`RichDocument`, `ReadingController`, `ContentReadingCheckpoint`)**: Use **block/paragraph virtualization** on top of `VirtualViewport`. Each block gets a stable `VirtualItemKey`, estimated line-count height, and on-demand CoreText/syntax shaping only inside `overscan_start..overscan_end`. Reading persistence continues to emit `ContentReadingCheckpoint` keyed by block identity + item-local `within` offset, and `FollowingLatest` stays decoupled in `ReadingController`.
- **Large editable text (`TextInput` / `TextSurface`)**: Keep `TextInput` as the single authority for UTF-16 / grapheme-safe selection, undo history, and `NSTextInputClient` IME preedit. Do **not** split an active IME composition across recycled row widgets. Instead, pair `VirtualViewport` line/block shaping caches (`ReflowAnchor`-anchored incremental shaping) with a future Rope chunk store inside `TextInput` only if single-buffer `String` edit latency becomes the measured bottleneck.

---

## 6. Failure, Stale-Index, and Backward-Compatibility Boundaries

- **Opt-In by Default**: All existing non-virtualized controls (`ListView`, `TreeView`, `DataTableView`, `KeyedSelectableListContent`, `TreeContent`, `DataTableContent`) retain their current behavior with zero runtime or API breakage. `VirtualRange::default()` represents an empty inert range.
- **NaN / Negative / Out-of-Bounds Safety**:
  - `VirtualHeightIndex::new` / `resize` sanitize invalid `default_height` (`<= 0.0` or non-finite) to `1.0`.
  - `set_measured_height` ignores out-of-bounds indices, negative heights, and non-finite floats, returning `0.0` without mutating tree state.
  - `index_at_offset` clamps `<= 0.0` / `NaN` to `0` and `>= total_height` to `len.saturating_sub(1)` (or `0` when empty).
  - `visible_range` returns an empty range when `keys.is_empty()` or `viewport_height` is non-finite / `<= 0.0`.
- **Stale Anchor / Stale Index**:
  - If an anchor key was deleted during `reconcile_keys`, `reconcile_keys` safely falls back to `scroll_offset.max(0.0)` instead of panicking or jumping to `0.0`.
  - Stale asynchronous layout callbacks referencing an old item index or superseded key list must validate against the current `VirtualViewport::keys()` before calling `update_measured_height`.

---

## 7. Usage Example & Staged Follow-Up Execution

### 7.1 Usage Example

```rust
use tekes_ui_controls::virtualization::{VirtualItemKey, VirtualViewport};

let keys: Vec<VirtualItemKey> = (1..=10_000).map(VirtualItemKey).collect();
let mut viewport = VirtualViewport::new(keys, 36.0).with_overscan(3);

// Initial visible window at scroll_offset = 1_800.0, viewport_height = 240.0
let mut scroll_y = 1_800.0;
let range = viewport.visible_range(scroll_y, 240.0);
assert!(range.overscan_start <= range.start);
assert!(range.overscan_end >= range.end);

// Measure an item above the viewport and compensate scroll_y
scroll_y = viewport.update_measured_height(10, 72.0, scroll_y);

// Capture anchor, prepend 2 new items, and reconcile without jumping
let anchor = viewport.capture_anchor(scroll_y);
let mut updated_keys = vec![VirtualItemKey(99_001), VirtualItemKey(99_002)];
updated_keys.extend_from_slice(viewport.keys());
scroll_y = viewport.reconcile_keys(updated_keys, scroll_y, anchor);
```

### 7.2 Staged Follow-Up Execution

1. **Stage 1 (Current — #496)**: Land design contract (`docs/design/virtual-collection-contract.md`), pure-Rust Fenwick `VirtualHeightIndex` + `VirtualViewport` (`crates/tekes-ui-controls/src/virtualization.rs`), and deterministic unit tests (`ux_batch5_virtualization.rs`).
2. **Stage 2**: Integrate `VirtualViewport` behind opt-in virtualization adapters on `KeyedSelectableListContent` / `ListView` and `DataTableContent` / `DataTableView` with bounded child slot pools and focus/AX pinning.
3. **Stage 3**: Extend `TreeContent` (flattened visible-node projection) and F3 `RichDocument` block layout with budgeted async shaping and `ContentReadingCheckpoint` verification.
4. **Stage 4**: Profile 100k+ item scroll, resize, and prepend latency under Gallery / native macOS benchmarks; evaluate Rope chunk storage for multi-MB editable `TextInput` workloads if profiling warrants it.
