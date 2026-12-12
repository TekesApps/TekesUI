//! Pure-Rust virtualization engine for large and variable-height collections.
//!
//! Provides an $O(\log N)$ Fenwick prefix-sum height index (`VirtualHeightIndex`)
//! and a headless viewport windowing/anchoring engine (`VirtualViewport`) without
//! altering `ScrollArea` scroll physics or non-virtualized collections.

use std::collections::HashMap;

/// Stable caller-assigned identity for a virtualized item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VirtualItemKey(pub u64);

fn sanitize_default_height(height: f32) -> f32 {
    if height.is_finite() && height > 0.0 {
        height.max(1.0)
    } else {
        1.0
    }
}

fn sanitize_scroll(scroll_offset: f32) -> f32 {
    if scroll_offset.is_finite() {
        scroll_offset.max(0.0)
    } else {
        0.0
    }
}

/// $O(\log N)$ Fenwick-tree prefix-sum index for variable-height items.
#[derive(Clone, Debug, PartialEq)]
pub struct VirtualHeightIndex {
    tree: Vec<f64>,
    heights: Vec<f32>,
    default_height: f32,
}

impl VirtualHeightIndex {
    /// Builds an index of `count` items initialized to a sanitized `default_height` ($\ge 1.0$) in $O(N)$ time.
    pub fn new(count: usize, default_height: f32) -> Self {
        let default_height = sanitize_default_height(default_height);
        let heights = vec![default_height; count];
        let mut index = Self {
            tree: Vec::new(),
            heights,
            default_height,
        };
        index.rebuild_tree();
        index
    }

    /// Number of indexed items.
    pub fn len(&self) -> usize {
        self.heights.len()
    }

    /// Returns `true` when the index contains zero items.
    pub fn is_empty(&self) -> bool {
        self.heights.is_empty()
    }

    /// Sanitized default height used for unmeasured or resized-in items.
    pub fn default_height(&self) -> f32 {
        self.default_height
    }

    /// Total cumulative height across all indexed items.
    pub fn total_height(&self) -> f32 {
        self.prefix_sum(self.heights.len()) as f32
    }

    /// Stored height for `index`, or `None` if out of bounds.
    pub fn height_of(&self, index: usize) -> Option<f32> {
        self.heights.get(index).copied()
    }

    /// Cumulative vertical offset of `index` (clamped to `len()`) in $O(\log N)$ time.
    pub fn offset_of(&self, index: usize) -> f32 {
        self.prefix_sum(index) as f32
    }

    /// Finds the item index whose `[start, end)` vertical span contains `offset` in $O(\log N)$ time.
    ///
    /// Returns `0` when empty or `offset <= 0.0` (or `NaN`), and `len().saturating_sub(1)`
    /// when `offset >= total_height()`.
    pub fn index_at_offset(&self, offset: f32) -> usize {
        let n = self.heights.len();
        if n == 0 || offset.is_nan() || offset <= 0.0 {
            return 0;
        }
        let total = self.prefix_sum(n);
        let target = f64::from(offset);
        if target >= total || offset >= (total as f32) {
            return n - 1;
        }

        let mut bit = 1usize << (usize::BITS - 1 - n.leading_zeros());
        let mut pos = 0usize;
        let mut acc = 0.0_f64;
        while bit > 0 {
            let next = pos + bit;
            if next <= n && acc + self.tree[next] <= target {
                acc += self.tree[next];
                pos = next;
            }
            bit >>= 1;
        }

        // Guard against 1-ULP f64 rounding differences between binary lifting and prefix_sum.
        let mut idx = pos.min(n - 1);
        while idx > 0 && self.prefix_sum(idx) > target {
            idx -= 1;
        }
        while idx + 1 < n && self.prefix_sum(idx + 1) <= target {
            idx += 1;
        }
        idx
    }

    /// Updates the measured height at `index` in $O(\log N)$ time, returning the signed height delta.
    ///
    /// Out-of-bounds indices, negative heights, and non-finite floats are ignored and return `0.0`.
    pub fn set_measured_height(&mut self, index: usize, height: f32) -> f32 {
        if index >= self.heights.len() || !height.is_finite() || height < 0.0 {
            return 0.0;
        }
        let old = self.heights[index];
        let delta = f64::from(height) - f64::from(old);
        if delta == 0.0 {
            return 0.0;
        }
        self.heights[index] = height;
        let mut i = index + 1;
        let n = self.heights.len();
        while i <= n {
            self.tree[i] += delta;
            i += i & i.wrapping_neg();
        }
        delta as f32
    }

    /// Resizes the index to `count` items, preserving existing heights and filling additions with `default_height`.
    pub fn resize(&mut self, count: usize, default_height: f32) {
        self.default_height = sanitize_default_height(default_height);
        self.heights.resize(count, self.default_height);
        self.rebuild_tree();
    }

    fn replace_heights(&mut self, heights: Vec<f32>) {
        self.heights = heights;
        self.rebuild_tree();
    }

    fn rebuild_tree(&mut self) {
        let n = self.heights.len();
        self.tree.clear();
        self.tree.resize(n + 1, 0.0);
        for (idx, &h) in self.heights.iter().enumerate() {
            let i = idx + 1;
            let val = self.tree[i] + f64::from(h);
            self.tree[i] = val;
            let parent = i + (i & i.wrapping_neg());
            if parent <= n {
                self.tree[parent] += val;
            }
        }
    }

    fn prefix_sum(&self, count: usize) -> f64 {
        let mut i = count.min(self.heights.len());
        let mut sum = 0.0_f64;
        while i > 0 {
            sum += self.tree[i];
            i -= i & i.wrapping_neg();
        }
        sum
    }
}

/// Captured scroll anchor identifying an item and its offset relative to the viewport top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VirtualAnchor {
    pub key: VirtualItemKey,
    pub offset_in_viewport: f32,
}

/// Half-open visible and overscanned item ranges paired with spacer extents.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VirtualRange {
    pub start: usize,
    pub end: usize,
    pub overscan_start: usize,
    pub overscan_end: usize,
    pub leading_spacer: f32,
    pub trailing_spacer: f32,
    pub total_height: f32,
}

/// Headless virtualized viewport coordinator owning key order, `VirtualHeightIndex`, and overscan.
#[derive(Clone, Debug, PartialEq)]
pub struct VirtualViewport {
    keys: Vec<VirtualItemKey>,
    heights: VirtualHeightIndex,
    overscan: usize,
}

impl VirtualViewport {
    /// Creates a new viewport for `keys` using `default_height` for unmeasured rows.
    pub fn new(keys: Vec<VirtualItemKey>, default_height: f32) -> Self {
        let heights = VirtualHeightIndex::new(keys.len(), default_height);
        Self {
            keys,
            heights,
            overscan: 0,
        }
    }

    /// Configures the number of extra items to include before and after the visible window.
    pub fn with_overscan(mut self, overscan: usize) -> Self {
        self.overscan = overscan;
        self
    }

    /// Configured overscan item count on each edge.
    pub fn overscan(&self) -> usize {
        self.overscan
    }

    /// Number of items in the viewport.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Returns `true` when there are zero items.
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Ordered slice of item keys currently tracked by this viewport.
    pub fn keys(&self) -> &[VirtualItemKey] {
        &self.keys
    }

    /// Total content height across all items.
    pub fn total_height(&self) -> f32 {
        self.heights.total_height()
    }

    /// Read-only access to the underlying `VirtualHeightIndex`.
    pub fn height_index(&self) -> &VirtualHeightIndex {
        &self.heights
    }

    /// Computes the visible and overscanned `[start..end)` ranges and spacer heights for `scroll_offset` and `viewport_height`.
    pub fn visible_range(&self, scroll_offset: f32, viewport_height: f32) -> VirtualRange {
        let total_height = self.heights.total_height();
        let n = self.keys.len();
        if n == 0 || !viewport_height.is_finite() || viewport_height <= 0.0 {
            return VirtualRange {
                start: 0,
                end: 0,
                overscan_start: 0,
                overscan_end: 0,
                leading_spacer: 0.0,
                trailing_spacer: total_height,
                total_height,
            };
        }

        let clamped_scroll = sanitize_scroll(scroll_offset).min(total_height);
        let start = self.heights.index_at_offset(clamped_scroll);
        let viewport_end = f64::from(clamped_scroll) + f64::from(viewport_height);
        let total_f64 = self.heights.prefix_sum(n);

        let end = if viewport_end >= total_f64 || viewport_end >= f64::from(total_height) {
            n
        } else {
            let last = self.heights.index_at_offset(viewport_end as f32);
            let last_end = if f64::from(self.heights.offset_of(last)) < viewport_end {
                (last + 1).min(n)
            } else {
                last
            };
            last_end.max(start + 1).min(n)
        };

        let overscan_start = start.saturating_sub(self.overscan);
        let overscan_end = end.saturating_add(self.overscan).min(n);
        let leading_spacer = self.heights.offset_of(overscan_start);
        let trailing_spacer = (total_height - self.heights.offset_of(overscan_end)).max(0.0);

        VirtualRange {
            start,
            end,
            overscan_start,
            overscan_end,
            leading_spacer,
            trailing_spacer,
            total_height,
        }
    }

    /// Captures the item at `scroll_offset` along with its offset relative to the viewport top.
    pub fn capture_anchor(&self, scroll_offset: f32) -> Option<VirtualAnchor> {
        if self.keys.is_empty() {
            return None;
        }
        let scroll = sanitize_scroll(scroll_offset);
        let idx = self.heights.index_at_offset(scroll);
        let key = self.keys[idx];
        let offset_in_viewport = self.heights.offset_of(idx) - scroll;
        Some(VirtualAnchor {
            key,
            offset_in_viewport,
        })
    }

    /// Reconciles `new_keys` while preserving surviving measured heights and pinning `anchor` if it survives.
    pub fn reconcile_keys(
        &mut self,
        new_keys: Vec<VirtualItemKey>,
        scroll_offset: f32,
        anchor: Option<VirtualAnchor>,
    ) -> f32 {
        let default_height = self.heights.default_height();
        let prior_heights: HashMap<VirtualItemKey, f32> = self
            .keys
            .iter()
            .copied()
            .zip(self.heights.heights.iter().copied())
            .collect();
        let next_heights: Vec<f32> = new_keys
            .iter()
            .map(|key| prior_heights.get(key).copied().unwrap_or(default_height))
            .collect();
        self.keys = new_keys;
        self.heights.replace_heights(next_heights);

        if let Some((new_idx, offset_in_viewport)) = anchor
            .filter(|a| a.offset_in_viewport.is_finite())
            .and_then(|a| {
                self.keys
                    .iter()
                    .position(|&k| k == a.key)
                    .map(|idx| (idx, a.offset_in_viewport))
            })
        {
            return (self.heights.offset_of(new_idx) - offset_in_viewport).max(0.0);
        }
        sanitize_scroll(scroll_offset)
    }

    /// Applies a measured `height` at `index` and compensates `scroll_offset` when the item starts above the viewport top.
    pub fn update_measured_height(&mut self, index: usize, height: f32, scroll_offset: f32) -> f32 {
        let scroll = sanitize_scroll(scroll_offset);
        if index >= self.keys.len() {
            return scroll;
        }
        let item_top = self.heights.offset_of(index);
        let delta = self.heights.set_measured_height(index, height);
        if delta != 0.0 && item_top < scroll {
            (scroll + delta).max(0.0)
        } else {
            scroll
        }
    }
}
