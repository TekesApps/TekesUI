//! Shared Settings schema, drafts and optional local persistence / UI forms.
//! Original shared forms compose the accepted public controls; AppHost integration is separate.
mod error;
#[cfg(feature = "ui")]
mod form;
#[cfg(feature = "ui")]
mod layout;
mod model;
#[cfg(feature = "ui")]
mod nav;
#[cfg(feature = "ui")]
mod sidebar;
#[cfg(feature = "fs-store")]
mod store;

pub use error::{Result, SettingsError};
#[cfg(feature = "ui")]
pub use form::{FormIntent, SettingsForm};
#[cfg(feature = "ui")]
pub use layout::{
    SettingsEmptyState, SettingsHero, SettingsPage, SettingsRow, SettingsSection, SettingsSummary,
    apply_group_edges, replace_settings_items, set_settings_row_visible, settings_action,
    settings_actions, settings_conditional_row, settings_content_max_width,
    settings_destructive_action, settings_details, settings_disclosure, settings_footer,
    settings_group, settings_inline_switch, settings_items, settings_label_action,
    settings_nav_disclosure, settings_notice, settings_notice_slot, settings_optional_caption,
    settings_panel, settings_primary_action, settings_radio, settings_results,
};
pub use model::{
    Draft, Field, FieldPresentation, FieldType, Group, Item, OptionValue, Page, Schema, Snapshot,
    Submission, Table, Value,
};
#[cfg(feature = "ui")]
pub use nav::{
    SettingsHeader, SettingsNavHeaderGap, settings_detail_body, settings_nav_group,
    settings_nav_header, settings_nav_header_with_action, settings_nav_item, settings_nav_label,
    settings_nav_shell,
};
#[cfg(feature = "ui")]
pub use sidebar::SettingsSidebar;
#[cfg(feature = "fs-store")]
pub use store::{CommitFailure, FileProvider};
