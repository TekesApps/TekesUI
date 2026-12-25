//! Offline A2UI v1.0 consumer library demonstrating:
//! - pure `ContentHost` embedding across Flows A, B, C, and fault scenarios;
//! - thin `impl ContainerContent` wrapper plugged into `AppHost` `LocalContainer::from_source`;
//! - clear separation between `BASIC_CORE_V1_CATALOG_ID` runtime validation and
//!   `OFFICIAL_BASIC_CATALOG_ID` target-form fixtures;
//! - optional offscreen GPU 4-theme 1x/2x render and native launch entrypoints (macOS).

#[cfg(target_os = "macos")]
pub mod apphost_embed;
pub mod cpu_replay;
pub mod fixtures;
#[cfg(target_os = "macos")]
pub mod render_entry;
