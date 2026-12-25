//! Optional **A2UI v1.0** protocol adapter, validator, function engine, security boundary,
//! and native TekesUI `basic-core-v1` and opt-in `basic-core-v2` / `basic-core-v3` catalogs layered strictly over [`tekes_ui_dynamic`].
//!
//! All A2UI v1.0-specific wire syntax (`@index`, `updateDataModel` null-as-delete,
//! `@accessibility`, `@metadata.extensions`, `allowedCallers`, `requiresUserActivation`,
//! and official error envelopes) is confined to this crate.

mod adapter;
mod capabilities;
mod error;
mod functions;
mod icon_map;
mod icon_path;
mod identifiers;
mod native_catalog;
mod protocol;
mod regex_engine;
mod url_policy;

pub use adapter::{A2uiAdapter, A2uiDiagnostic, A2uiDiagnosticSeverity};
pub use capabilities::{
    AgentCapabilities, AgentCapabilitiesV1, ArgSchemaMeta, CatalogMetadata, ComponentSchemaMeta,
    FunctionReturnType, FunctionSchemaMeta, OFFICIAL_BASIC_ICON_NAMES, PropSchema,
    RendererCapabilities, RendererCapabilitiesV1, RendererDataModel,
    basic_core_v1_catalog_definition, basic_core_v2_catalog_definition,
    basic_core_v3_catalog_definition, build_renderer_capabilities, renderer_data_model_for_session,
    validate_catalog_definition,
};
pub use error::{A2uiError, A2uiErrorCode, A2uiErrorPayload, ErrorTarget};
pub use functions::{
    coerce_check_result, coerce_dynamic_boolean, evaluate_format_string,
    register_basic_v1_functions, register_format_string,
};
pub use icon_map::{
    BASIC_ICON_GAPS, BASIC_V3_ICON_EXTENSIONS, IconMapping, map_basic_icon_name,
    map_basic_v3_icon_name,
};
pub use icon_path::{ICON_PATH_CATALOG_ID, IconPathCatalog};
pub use identifiers::{
    is_single_at_reserved_key, is_valid_uax31, unescape_literal_object, validate_component_id,
    validate_component_name, validate_extension_key,
};
pub use native_catalog::{
    A2uiImageWidget, BasicCatalogHostPorts, BasicCoreAssembly, BitmapAssetProvider,
    BitmapMediaOutcome, MEDIA_CATALOG_ID, MediaPlayerHost, MediaPlayerKind, MediaPlayerRequest,
    NoopBitmapAssetProvider, PHASE1_SUPPORTED_COMPONENTS, PHASE2_3_DEFERRED_ITEMS,
    SECURE_INPUT_CATALOG_ID, SecureSubmitSink, SessionBoundBitmapStore, assemble_basic_core_v1,
    assemble_basic_core_v2, assemble_basic_core_v3, build_basic_core_v1_catalog,
    build_basic_core_v2_catalog, build_basic_core_v3_catalog, build_media_catalog,
    build_secure_input_catalog, media_catalog_definition, secure_input_catalog_definition,
};
pub use protocol::{
    A2uiActionPayload, A2uiCallAgentFunctionPayload, A2uiFunctionResponsePayload,
    A2uiInboundMessage, A2uiJsonError, A2uiOutboundMessage, A2uiValidationMode,
    decode_envelope_json,
};
pub use regex_engine::{CompiledA2uiRegex, MAX_REGEX_INPUT_CODE_POINTS, MAX_REGEX_PATTERN_LEN};
pub use url_policy::{
    UrlBlockedDiagnostic, UrlContext, validate_media_url, validate_navigation_url,
};

/// Official A2UI protocol version enforced by this adapter.
pub const A2UI_PROTOCOL_VERSION: &str = "1.0";

/// Official A2UI v1.0 Basic Catalog identifier (complete target form only).
///
/// Never advertised in `a2uiRendererCapabilities` by this partial-capability adapter;
/// only a future fully verified release covering all 18 components and variants may do so.
pub const OFFICIAL_BASIC_CATALOG_ID: &str =
    "https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json";

/// Independent versioned subset catalog identifier for partial P1 Basic Catalog support.
pub const BASIC_CORE_V1_CATALOG_ID: &str =
    "https://tekes.app/a2ui/v1_0/catalogs/basic-core-v1/catalog.json";

/// Opt-in subset that adds multi-weight and extended main-axis layout to Row and Column.
pub const BASIC_CORE_V2_CATALOG_ID: &str =
    "https://tekes.app/a2ui/v1_0/catalogs/basic-core-v2/catalog.json";

/// Opt-in forms and image capabilities. The wire protocol remains A2UI 1.0.
pub const BASIC_CORE_V3_CATALOG_ID: &str =
    "https://tekes.app/a2ui/v1_0/catalogs/basic-core-v3/catalog.json";

/// Configuration controlling validation strictness, resource limits, and formatting locale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct A2uiConfig {
    pub validation_mode: A2uiValidationMode,
    pub max_envelope_bytes: usize,
    pub max_expr_depth: usize,
    pub max_tree_depth: usize,
    pub allow_svg_path: bool,
    /// BCP 47 formatting locale. Assembly uses a non-default value here
    /// before the locale supplied on BasicCatalogHostPorts.
    pub locale: String,
    pub timestamp_override: Option<String>,
}

impl Default for A2uiConfig {
    fn default() -> Self {
        Self {
            validation_mode: A2uiValidationMode::Strict,
            max_envelope_bytes: 1024 * 1024,
            max_expr_depth: 100,
            max_tree_depth: 50,
            allow_svg_path: false,
            locale: "en-US".to_owned(),
            timestamp_override: None,
        }
    }
}
