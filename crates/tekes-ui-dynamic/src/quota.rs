//! Deterministic resource limits protecting the dynamic runtime from unbounded input.

/// Per-session and per-surface resource budgets enforced atomically before committing mutations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResourceQuota {
    pub max_surfaces_per_session: usize,
    pub max_nodes_per_surface: usize,
    pub max_tree_depth: usize,
    pub max_expr_depth: usize,
    pub max_data_bytes: usize,
    pub max_data_depth: usize,
    pub max_template_items: usize,
    pub max_in_flight_rpcs_per_surface: usize,
}

impl Default for ResourceQuota {
    fn default() -> Self {
        Self {
            max_surfaces_per_session: 16,
            max_nodes_per_surface: 1_000,
            max_tree_depth: 50,
            max_expr_depth: 100,
            max_data_bytes: 2 * 1024 * 1024,
            max_data_depth: 32,
            max_template_items: 500,
            max_in_flight_rpcs_per_surface: 16,
        }
    }
}
