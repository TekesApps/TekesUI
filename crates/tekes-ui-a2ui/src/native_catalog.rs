//! Versioned TekesUI Basic Core catalogs mapping A2UI v1.0
//! components onto real `tekes-ui-controls` widgets with Gold7 tokens, accessibility
//! overrides, fail-closed media/URL policies, and honest rejection of deferred variants.
//!
//! No mocks, no autonomous I/O, no plaintext fallback for `obscured`, and no advertisement
//! of `OFFICIAL_BASIC_CATALOG_ID`.

mod date_time;
mod media;
mod secure;
pub use secure::SecureSubmitSink;

/// A secure field is opt-in and submits exclusively to a private, local sink.
/// It never accepts an initial secret or a data binding.
pub const SECURE_INPUT_CATALOG_ID: &str =
    "https://tekes.app/a2ui/v1_0/catalogs/secure-input-v1/catalog.json";

pub fn build_secure_input_catalog(sink: std::rc::Rc<dyn SecureSubmitSink>) -> LocalCatalog {
    let mut catalog = LocalCatalog::new(SECURE_INPUT_CATALOG_ID, crate::A2UI_PROTOCOL_VERSION);
    catalog.register_component(secure::SecureFieldAdapter::new(sink));
    catalog
}

pub fn secure_input_catalog_definition() -> serde_json::Value {
    serde_json::json!({
        "$schema":"https://json-schema.org/draft/2020-12/schema",
        "$id":SECURE_INPUT_CATALOG_ID,
        "catalogId":SECURE_INPUT_CATALOG_ID,
        "protocolVersion":crate::A2UI_PROTOCOL_VERSION,
        "title":"TekesUI local secure input",
        "description":"Local-only input. The value must be an empty string. Return submits to the host without model bindings or agent events.",
        "components":{
            "TextField":{"type":"object","properties":{
                "component":{"const":"TextField"},
                "variant":{"type":"string","enum":["obscured"]},
                "label":{"type":"string"},
                "value":{"type":"string","enum":[""]}
            },"required":["component","variant","value"]}
        }
    })
}

pub use media::{
    MEDIA_CATALOG_ID, MediaPlayerHost, MediaPlayerKind, MediaPlayerRequest, build_media_catalog,
    media_catalog_definition,
};

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tekes_ui_controls::composition::{
    AccessibilityAction, Button, ButtonContents, CheckboxContent, Component, ComponentId,
    CompositionError, Content, ContentActionKind, ContentActionPayload, ContentEvent,
    ContentKeyEvent, ContentResponse, ContentRole, ContentSemantics, ContentTextInput,
    ContentTextLayout, ContentTheme, CurveGeometryContext, CurveSubtreeCapability,
    DecimalNumberFormat, DialogContent, HostRevealGeometry, IconContent, IconRenderError,
    ImageContent, ImageFit, ImageLoadOutcome, ImageLoadStatus, ImageSemantics, Lifecycle,
    ListContent, ModalViewportContent, NumberFieldContent, OverlayScope, PointerEvent,
    RadioGroupContent, RequiredFocusResult, RequiredFocusSpace, SearchFieldContent, SemanticPart,
    SeparatorContent, SliderContent, StackContent, SurfaceContent, TabItem, TabsContent,
    TextContent, TextFieldContent,
};
use tekes_ui_controls::extended::{Axis, Slider};
use tekes_ui_controls::layout::{
    AlignmentOverride, LayoutDirection, MeasuredChild, layout_measured_children_with_direction,
};
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ButtonVariant, CheckState, TextEditBaseline, TextSurface,
};
use tekes_ui_dynamic::{
    BuildContext, CatalogComponentAdapter, DenyAllUrlPolicy, DraftSyncState, DynamicRuntime,
    DynamicValue, LocalCatalog, LocalCatalogRegistry, MediaAssetProvider, MediaRequestStatus,
    NoopMediaProvider, RemoteTextOutcome, ResourceQuota, RuntimeError, RuntimeErrorKind, SessionId,
    SurfaceGeneration, SurfaceInstanceKey, UpdateOutcome, UrlOpenerPolicy,
};
use tekes_ui_render::gpu::BitmapImageLease;
use tekes_ui_scene::{CornerRadii, Quad, Rect, Scene, Size};
use tekes_ui_tokens::proposal::layout::MainAxisDistribution;
use tekes_ui_tokens::{Spacing, proposal, surface_palette};

use crate::adapter::A2uiAdapter;
use crate::capabilities::{
    basic_core_v1_catalog_definition, basic_core_v2_catalog_definition, validate_catalog_definition,
};
use crate::error::A2uiError;
use crate::functions::register_basic_v1_functions;
use crate::icon_map::map_basic_icon_name;
use crate::url_policy::{UrlBlockedDiagnostic, validate_media_url};
use crate::{
    A2uiConfig, BASIC_CORE_V1_CATALOG_ID, BASIC_CORE_V2_CATALOG_ID, BASIC_CORE_V3_CATALOG_ID,
};

/// Phase 1 components wired to real native TekesUI controls inside `basic-core-v1`.
pub const PHASE1_SUPPORTED_COMPONENTS: [&str; 15] = [
    "Text",
    "Image",
    "Icon",
    "Row",
    "Column",
    "List",
    "Card",
    "Tabs",
    "Modal",
    "Divider",
    "Button",
    "TextField",
    "CheckBox",
    "ChoicePicker",
    "Slider",
];

/// Capabilities excluded from basic-core-v1 and their opt-in alternatives.
pub const PHASE2_3_DEFERRED_ITEMS: &[(&str, &str)] = &[
    (
        "TextField.variant=obscured",
        "requires secure-input-v1 and a local submission sink",
    ),
    ("DateTimeInput", "v3 provides bounded ISO date/time entry"),
    (
        "ChoicePicker.displayStyle=chips",
        "v3 provides a wrapping chip container",
    ),
    (
        "Row/Column multi-weight & spaceAround/spaceEvenly/stretch",
        "v2 adds weighted distribution; v3 adds per-child cross-axis alignment",
    ),
    (
        "Image.fit=fill/none/scaleDown & Image.variant=avatar",
        "v3 adds all image fit modes and a circular avatar clip",
    ),
    ("Icon.name.svgPath", "disabled by default security policy"),
    (
        "Video & AudioPlayer",
        "basic-media-v1 requires a host player factory",
    ),
    (
        "ContentSemantics.live",
        "priority is available on SemanticScope; platform announcement and VoiceOver verification deferred to #5",
    ),
];

/// Internal ID allocator kept far above `#571`'s `ComponentId(1..)` sequence so
/// composite helper slots (e.g. `DialogContent` wrapper, `ChoicePicker` items) never collide.
static NEXT_INTERNAL_ID: AtomicU64 = AtomicU64::new(1 << 48);

fn alloc_internal_id() -> ComponentId {
    ComponentId(NEXT_INTERNAL_ID.fetch_add(1, Ordering::Relaxed))
}

/// Outcome returned by a host [`BitmapAssetProvider`] for a validated media URL.
///
/// The adapter never performs autonomous file/network I/O or decoding; hosts register
/// premultiplied RGBA bytes with `Renderer::register_bitmap_image` and supply the
/// resulting [`BitmapImageLease`].
#[derive(Clone, Debug)]
pub enum BitmapMediaOutcome {
    Pending,
    Ready {
        lease: BitmapImageLease,
        logical_size: Size,
    },
    Missing,
    Failed(String),
}

/// Optional host port providing session- and generation-bound [`BitmapImageLease`]s.
pub trait BitmapAssetProvider: fmt::Debug {
    fn request_bitmap(&mut self, surface: &SurfaceInstanceKey, url: &str) -> BitmapMediaOutcome;
}

/// Fail-closed default [`BitmapAssetProvider`] that performs no I/O and returns `Missing`.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopBitmapAssetProvider;

impl BitmapAssetProvider for NoopBitmapAssetProvider {
    fn request_bitmap(&mut self, _surface: &SurfaceInstanceKey, _url: &str) -> BitmapMediaOutcome {
        BitmapMediaOutcome::Missing
    }
}

type BitmapStoreKey = (SessionId, String, SurfaceGeneration, String);

/// Process-local host store binding [`BitmapImageLease`] handles strictly to
/// `(SessionId, surface_id, SurfaceGeneration, url)`.
///
/// Requests from a mismatched session, surface, or stale generation never hit another
/// surface's entry and return [`BitmapMediaOutcome::Missing`].
#[derive(Clone, Debug, Default)]
pub struct SessionBoundBitmapStore {
    entries: BTreeMap<BitmapStoreKey, (BitmapImageLease, Size)>,
    request_count: u64,
}

impl SessionBoundBitmapStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(
        &mut self,
        session_id: SessionId,
        surface_id: impl Into<String>,
        generation: SurfaceGeneration,
        url: impl Into<String>,
        lease: BitmapImageLease,
        logical_size: Size,
    ) {
        self.entries.insert(
            (session_id, surface_id.into(), generation, url.into()),
            (lease, logical_size),
        );
    }

    pub fn get(
        &self,
        session_id: &SessionId,
        surface_id: &str,
        generation: SurfaceGeneration,
        url: &str,
    ) -> Option<&(BitmapImageLease, Size)> {
        self.entries.get(&(
            session_id.clone(),
            surface_id.to_owned(),
            generation,
            url.to_owned(),
        ))
    }

    pub fn remove_surface(
        &mut self,
        session_id: &SessionId,
        surface_id: &str,
        generation: SurfaceGeneration,
    ) {
        self.entries.retain(|(sid, sf, entry_gen, _), _| {
            !(sid == session_id && sf == surface_id && *entry_gen == generation)
        });
    }

    pub fn remove_session(&mut self, session_id: &SessionId) {
        self.entries.retain(|(sid, _, _, _), _| sid != session_id);
    }

    pub fn request_count(&self) -> u64 {
        self.request_count
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl BitmapAssetProvider for SessionBoundBitmapStore {
    fn request_bitmap(&mut self, surface: &SurfaceInstanceKey, url: &str) -> BitmapMediaOutcome {
        self.request_count = self.request_count.saturating_add(1);
        match self.get(
            &surface.session_id,
            &surface.surface_id,
            surface.generation,
            url,
        ) {
            Some((lease, logical_size)) => BitmapMediaOutcome::Ready {
                lease: lease.clone(),
                logical_size: *logical_size,
            },
            None => BitmapMediaOutcome::Missing,
        }
    }
}

/// Host capability ports supplied when assembling a native basic-core catalog.
///
/// Defaults are strictly fail-closed (`DenyAllUrlPolicy`, `NoopMediaProvider`, no bitmap store).
pub struct BasicCatalogHostPorts {
    pub url_opener: Arc<Mutex<Box<dyn UrlOpenerPolicy + Send>>>,
    pub media_provider: Arc<Mutex<Box<dyn MediaAssetProvider + Send>>>,
    pub bitmap_provider: Option<Arc<Mutex<Box<dyn BitmapAssetProvider + Send>>>>,
    pub blocked_urls: Arc<Mutex<Vec<UrlBlockedDiagnostic>>>,
    pub locale: String,
}

impl fmt::Debug for BasicCatalogHostPorts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BasicCatalogHostPorts")
            .field("locale", &self.locale)
            .field("has_bitmap_provider", &self.bitmap_provider.is_some())
            .finish_non_exhaustive()
    }
}

impl Default for BasicCatalogHostPorts {
    fn default() -> Self {
        Self {
            url_opener: Arc::new(Mutex::new(Box::new(DenyAllUrlPolicy))),
            media_provider: Arc::new(Mutex::new(Box::new(NoopMediaProvider))),
            bitmap_provider: None,
            blocked_urls: Arc::new(Mutex::new(Vec::new())),
            locale: "en-US".to_owned(),
        }
    }
}

/// Complete ready-to-run assembly for downstream consumers embedding A2UI v1.0.
#[derive(Debug)]
pub struct BasicCoreAssembly {
    pub adapter: A2uiAdapter,
    pub runtime: DynamicRuntime,
    pub blocked_urls: Arc<Mutex<Vec<UrlBlockedDiagnostic>>>,
}

/// Build the real native `basic-core-v1` [`LocalCatalog`] backed by production TekesUI controls
/// and all 14 Basic Catalog v1.0 functions.
pub fn build_basic_core_v1_catalog(
    ports: &BasicCatalogHostPorts,
) -> Result<LocalCatalog, RuntimeError> {
    build_basic_catalog(ports, CoreVersion::V1)
}

/// Opt in to multi-weight Row/Column layout without changing the v1 catalog.
pub fn build_basic_core_v2_catalog(
    ports: &BasicCatalogHostPorts,
) -> Result<LocalCatalog, RuntimeError> {
    build_basic_catalog(ports, CoreVersion::V2)
}

/// Opt in to the expanded forms and image catalog without changing v1/v2.
pub fn build_basic_core_v3_catalog(
    ports: &BasicCatalogHostPorts,
) -> Result<LocalCatalog, RuntimeError> {
    build_basic_catalog(ports, CoreVersion::V3)
}

pub(crate) fn date_time_schema() -> serde_json::Value {
    date_time::schema()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CoreVersion {
    V1,
    V2,
    V3,
}

fn build_basic_catalog(
    ports: &BasicCatalogHostPorts,
    version: CoreVersion,
) -> Result<LocalCatalog, RuntimeError> {
    let id = match version {
        CoreVersion::V1 => BASIC_CORE_V1_CATALOG_ID,
        CoreVersion::V2 => BASIC_CORE_V2_CATALOG_ID,
        CoreVersion::V3 => BASIC_CORE_V3_CATALOG_ID,
    };
    let mut cat = LocalCatalog::new(id, "1.0");
    cat.register_component(TextAdapter);
    cat.register_component(ImageAdapter {
        version,
        media_provider: Arc::clone(&ports.media_provider),
        bitmap_provider: ports.bitmap_provider.clone(),
        blocked_urls: Arc::clone(&ports.blocked_urls),
    });
    cat.register_component(IconAdapter::Basic(version));
    cat.register_component(StackAdapter::new("Row", Axis::Horizontal, version));
    cat.register_component(StackAdapter::new("Column", Axis::Vertical, version));
    cat.register_component(ListAdapter);
    cat.register_component(CardAdapter);
    cat.register_component(TabsAdapter);
    cat.register_component(ModalAdapter);
    cat.register_component(DividerAdapter);
    cat.register_component(ButtonAdapter);
    cat.register_component(TextFieldAdapter);
    cat.register_component(CheckBoxAdapter);
    cat.register_component(ChoicePickerAdapter(version));
    if version == CoreVersion::V3 {
        cat.register_component(date_time::DateTimeAdapter);
    }
    cat.register_component(SliderAdapter);

    register_basic_v1_functions(
        &mut cat,
        Arc::clone(&ports.url_opener),
        Arc::clone(&ports.blocked_urls),
        ports.locale.clone(),
    )?;
    Ok(cat)
}

/// Public one-call downstream assembly wiring `A2uiAdapter`, strict `basic-core-v1` schema
/// metadata, `LocalCatalogRegistry`, all 15 native component adapters, and all 14 functions.
pub fn assemble_basic_core_v1(
    config: A2uiConfig,
    quota: ResourceQuota,
    ports: BasicCatalogHostPorts,
) -> Result<BasicCoreAssembly, A2uiError> {
    assemble_basic_core(config, quota, ports, CoreVersion::V1)
}

/// Assemble only the opt-in v2 catalog, using A2UI protocol version 1.0.
pub fn assemble_basic_core_v2(
    config: A2uiConfig,
    quota: ResourceQuota,
    ports: BasicCatalogHostPorts,
) -> Result<BasicCoreAssembly, A2uiError> {
    assemble_basic_core(config, quota, ports, CoreVersion::V2)
}

/// Assemble the opt-in v3 component catalog and its matching protocol metadata.
pub fn assemble_basic_core_v3(
    config: A2uiConfig,
    quota: ResourceQuota,
    ports: BasicCatalogHostPorts,
) -> Result<BasicCoreAssembly, A2uiError> {
    assemble_basic_core(config, quota, ports, CoreVersion::V3)
}

fn assemble_basic_core(
    mut config: A2uiConfig,
    quota: ResourceQuota,
    mut ports: BasicCatalogHostPorts,
    version: CoreVersion,
) -> Result<BasicCoreAssembly, A2uiError> {
    // A non-default protocol locale takes precedence. Keep hosts that set
    // their locale only on the low-level catalog builder working as before.
    if config.locale == A2uiConfig::default().locale {
        config.locale.clone_from(&ports.locale);
    } else {
        ports.locale.clone_from(&config.locale);
    }
    let blocked_urls = Arc::clone(&ports.blocked_urls);
    let catalog = build_basic_catalog(&ports, version)
        .map_err(|err| A2uiError::from_runtime_error(&err, ""))?;
    let mut registry = LocalCatalogRegistry::new();
    registry
        .register_catalog(catalog)
        .map_err(|err| A2uiError::from_runtime_error(&err, ""))?;

    let mut quota = quota;
    quota.max_expr_depth = quota.max_expr_depth.min(config.max_expr_depth);
    let mut adapter = A2uiAdapter::new(config);
    let definition = match version {
        CoreVersion::V1 => basic_core_v1_catalog_definition(),
        CoreVersion::V2 => basic_core_v2_catalog_definition(),
        CoreVersion::V3 => crate::basic_core_v3_catalog_definition(),
    };
    let meta = validate_catalog_definition(&definition)?;
    adapter.register_catalog_metadata(meta)?;

    Ok(BasicCoreAssembly {
        adapter,
        runtime: DynamicRuntime::new(registry, quota),
        blocked_urls,
    })
}

// ---------------------------------------------------------------------------
// Accessibility override wrapper & unwrap helpers
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct A2uiAccessibleWrapper {
    inner: Box<dyn Component>,
    label: Option<String>,
    description: Option<String>,
    hidden: bool,
    feedback: Option<FieldFeedback>,
}

// Keep the interactive owner mounted even when @checks are added or removed.
// The caption is painted separately and exposed once, on the field's AX node.
#[derive(Debug, Default)]
struct FieldFeedback {
    caption: Option<Box<Content>>,
    control: Rect,
}

impl FieldFeedback {
    fn update(&mut self, message: Option<String>) {
        match (self.caption.as_mut(), message) {
            (_, None) => self.caption = None,
            (Some(caption), Some(message)) => caption
                .component_mut::<TextContent>()
                .unwrap()
                .set_text(message),
            (None, Some(message)) => {
                self.caption = Some(Box::new(
                    Content::new(alloc_internal_id(), TextContent::caption(message))
                        .with_error_foreground(),
                ))
            }
        }
    }
}

impl A2uiAccessibleWrapper {
    fn control_frame(&self, frame: Rect) -> Rect {
        self.feedback
            .as_ref()
            .filter(|f| f.caption.is_some())
            .map_or(frame, |f| f.control)
    }

    fn with_caption(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        mut measured: MeasuredChild,
    ) -> MeasuredChild {
        if let Some(caption) = self.feedback.as_mut().and_then(|f| f.caption.as_mut()) {
            measured.size.height +=
                Spacing::Micro.value() + caption.measure(text, measured.size).size.height;
        }
        measured
    }

    fn update_overrides(
        &mut self,
        label: Option<String>,
        description: Option<String>,
        hidden: bool,
    ) {
        self.label = label;
        self.description = description;
        self.hidden = hidden;
    }
}

impl Component for A2uiAccessibleWrapper {
    fn rectangular_input_geometry(&self) -> bool {
        self.inner.rectangular_input_geometry()
    }
    fn pointer_event_in_region(&mut self, event: &ContentEvent, inside: bool) -> ContentResponse {
        self.inner.pointer_event_in_region(event, inside)
    }
    fn participates_in_focus_traversal(&self) -> bool {
        self.inner.participates_in_focus_traversal()
    }
    fn help(&self) -> Option<(&str, u64)> {
        if let Some(desc) = &self.description {
            return Some((desc.as_str(), 1));
        }
        self.inner.help()
    }
    fn focus_decoration_above_siblings(&self) -> bool {
        self.inner.focus_decoration_above_siblings()
    }
    fn prepare_text_input(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        let control = self.control_frame(frame);
        self.inner.prepare_text_input(text, control, clip);
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        let measured = self.inner.measure(text, available);
        self.with_caption(text, measured)
    }
    fn measure_intrinsic(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        available: Size,
    ) -> MeasuredChild {
        let measured = self.inner.measure_intrinsic(text, available);
        self.with_caption(text, measured)
    }
    fn validate(&self) -> Result<(), CompositionError> {
        self.inner.validate()
    }
    fn active(&self) -> bool {
        self.inner.active()
    }
    fn window_active_changed(&mut self, active: bool) {
        self.inner.window_active_changed(active);
    }
    fn presentation_runnable_changed(&mut self, runnable: bool) {
        self.inner.presentation_runnable_changed(runnable);
    }
    fn paints_children(&self) -> bool {
        self.inner.paints_children()
    }
    fn paints_child(&self, index: usize) -> bool {
        self.inner.paints_child(index)
    }
    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        if let Some(feedback) = &mut self.feedback
            && let Some(caption) = &mut feedback.caption
        {
            let mut control = frame;
            control.size.height = self
                .inner
                .measure(text, frame.size)
                .size
                .height
                .min(frame.size.height);
            feedback.control = control;
            let y = control.max_y() + Spacing::Micro.value();
            let height = caption.measure(text, frame.size).size.height;
            caption.arrange(
                text,
                Rect::new(frame.min_x(), y, frame.size.width, height),
                clip.intersection(&frame).unwrap_or_default(),
            );
        }
        let control = self.control_frame(frame);
        self.inner.arrange(text, control, clip);
    }
    fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        theme: ContentTheme,
    ) {
        let control = self.control_frame(frame);
        self.inner.paint(scene, text, control, clip, theme);
        if let Some(caption) = self.feedback.as_mut().and_then(|f| f.caption.as_mut()) {
            caption.paint(scene, text, theme);
        }
    }
    fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        self.inner.event(event)
    }
    fn pointer_event(&mut self, pointer: &PointerEvent) -> ContentResponse {
        self.inner.pointer_event(pointer)
    }
    fn pointer_capture_current(&self) -> bool {
        self.inner.pointer_capture_current()
    }
    fn pointer_regions(&self, frame: Rect, clip: Rect) -> Vec<Rect> {
        self.inner.pointer_regions(self.control_frame(frame), clip)
    }
    fn key_event(&mut self, key: &ContentKeyEvent) -> ContentResponse {
        self.inner.key_event(key)
    }
    fn overlay_key_event(&mut self, key: &ContentKeyEvent) -> ContentResponse {
        self.inner.overlay_key_event(key)
    }
    fn overlay_event(&mut self, event: &ContentEvent) -> ContentResponse {
        self.inner.overlay_event(event)
    }
    fn overlay_pointer_event(&mut self, pointer: &PointerEvent) -> ContentResponse {
        self.inner.overlay_pointer_event(pointer)
    }
    fn overlay_open(&self) -> bool {
        self.inner.overlay_open()
    }
    fn overlay_scope(&self) -> Option<OverlayScope> {
        self.inner.overlay_scope()
    }
    fn overlay_presented(&self) -> bool {
        self.inner.overlay_presented()
    }
    fn paint_overlay(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        theme: ContentTheme,
    ) {
        self.inner.paint_overlay(scene, text, frame, clip, theme);
    }
    fn set_overlay_bounds(&mut self, bounds: Option<Rect>) {
        self.inner.set_overlay_bounds(bounds);
    }
    fn accessibility_action(
        &mut self,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> ContentResponse {
        self.inner.accessibility_action(part, action)
    }
    fn semantic_hidden(&self) -> bool {
        self.inner.semantic_hidden()
    }
    fn semantic_parts(&self) -> Vec<SemanticPart> {
        self.inner.semantic_parts()
    }
    fn semantic_frame(&self, frame: Rect) -> Rect {
        self.inner.semantic_frame(self.control_frame(frame))
    }
    fn semantic_part_parent(&self, part: usize) -> Option<usize> {
        self.inner.semantic_part_parent(part)
    }
    fn semantic_part_help(&self, part: usize) -> Option<(&str, u64)> {
        self.inner.semantic_part_help(part)
    }
    fn semantic_part_value_range(&self, part: usize) -> Option<std::ops::RangeInclusive<f64>> {
        self.inner.semantic_part_value_range(part)
    }
    fn semantic_part_text_layout(&self, part: usize) -> Option<ContentTextLayout> {
        self.inner.semantic_part_text_layout(part)
    }
    fn semantic_text_layout(&self) -> Option<ContentTextLayout> {
        self.inner.semantic_text_layout()
    }
    fn value_range(&self) -> Option<std::ops::RangeInclusive<f64>> {
        self.inner.value_range()
    }
    fn text_input_snapshot(&self) -> Option<ContentTextInput> {
        self.inner.text_input_snapshot()
    }
    fn native_key_binding(&self) -> Option<Vec<u8>> {
        self.inner.native_key_binding()
    }
    fn text_cursor_regions(&self) -> Vec<Rect> {
        self.inner.text_cursor_regions()
    }
    fn pointer_hand_cursor_regions(&self) -> Vec<Rect> {
        self.inner.pointer_hand_cursor_regions()
    }
    fn observes_passive_hover(&self) -> bool {
        self.inner.observes_passive_hover()
    }
    fn passive_hover_changed(&mut self, hovered: bool) -> bool {
        self.inner.passive_hover_changed(hovered)
    }
    fn forwards_unhandled_scroll_to_siblings(&self) -> bool {
        self.inner.forwards_unhandled_scroll_to_siblings()
    }
    fn reading_scroll_source(&self) -> bool {
        self.inner.reading_scroll_source()
    }
    fn focus_boundary(&mut self, reverse: bool) -> ContentResponse {
        self.inner.focus_boundary(reverse)
    }
    fn delegates_text_keys(&self) -> bool {
        self.inner.delegates_text_keys()
    }
    fn bubble_handled_event(&self, event: &ContentEvent) -> bool {
        self.inner.bubble_handled_event(event)
    }
    fn blocks_event_bubbling(&self, event: &ContentEvent) -> bool {
        self.inner.blocks_event_bubbling(event)
    }
    fn preserves_activation_focus(&self) -> bool {
        self.inner.preserves_activation_focus()
    }
    fn interactive(&self) -> bool {
        self.inner.interactive()
    }
    fn children(&self) -> &[Content] {
        self.inner.children()
    }
    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        self.inner.children_mut()
    }
    fn focusable(&self) -> bool {
        self.inner.focusable()
    }
    fn set_focus(&mut self, focused: bool, visible: bool) {
        self.inner.set_focus(focused, visible);
    }
    fn set_focus_from_traversal(&mut self, reverse: bool) {
        self.inner.set_focus_from_traversal(reverse);
    }
    fn cancel_pointer(&mut self) -> ContentResponse {
        self.inner.cancel_pointer()
    }
    fn composing(&self) -> bool {
        self.inner.composing()
    }
    fn lifecycle(&mut self, event: Lifecycle) {
        self.inner.lifecycle(event);
    }
    fn text_surface(&self) -> Option<&TextSurface> {
        self.inner.text_surface()
    }
    fn requires_text_services(&self) -> bool {
        self.inner.requires_text_services()
    }
    fn requires_icon_services(&self) -> bool {
        self.inner.requires_icon_services()
    }
    fn icon_error(&self) -> Option<IconRenderError> {
        self.inner.icon_error()
    }
    fn action_kinds(&self, result: &ContentResponse) -> Vec<ContentActionKind> {
        self.inner.action_kinds(result)
    }
    fn action_payload(&self, kind: ContentActionKind) -> Option<ContentActionPayload> {
        self.inner.action_payload(kind)
    }
    fn action_payload_current(&self, payload: &ContentActionPayload) -> bool {
        self.inner.action_payload_current(payload)
    }
    fn fixed_slots(&self) -> bool {
        self.inner.fixed_slots()
    }
    fn default_surface(&self) -> Option<&'static str> {
        self.inner.default_surface()
    }
    fn child_theme(&self, theme: ContentTheme) -> ContentTheme {
        self.inner.child_theme(theme)
    }
    fn reveal(&mut self, descendant: Rect) -> Rect {
        self.inner.reveal(descendant)
    }
    fn semantics(&self) -> ContentSemantics {
        let mut sem = self.inner.semantics();
        if let Some(label) = &self.label {
            sem.name = label.clone();
        }
        if let Some(desc) = &self.description {
            sem.description = match (self.inner.as_ref() as &dyn std::any::Any)
                .downcast_ref::<ChoicePickerWidget>()
                .and_then(|widget| widget.error_msg.as_deref())
            {
                Some(error) => Some(format!("{desc}\n{error}")),
                None => Some(desc.clone()),
            };
        }
        if let Some(caption) = self.feedback.as_ref().and_then(|f| f.caption.as_ref()) {
            let error = caption.component::<TextContent>().unwrap().text();
            sem.invalid = true;
            sem.description = Some(match sem.description {
                Some(desc) => format!("{desc}\n{error}"),
                None => error.to_owned(),
            });
        }
        sem
    }
    fn semantic_subtree_hidden(&self) -> bool {
        self.hidden || self.inner.semantic_subtree_hidden()
    }
    fn delegated_owner(&self) -> Option<&dyn Component> {
        Some(self.inner.as_ref())
    }
    fn delegated_owner_mut(&mut self) -> Option<&mut dyn Component> {
        Some(self.inner.as_mut())
    }
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        self.inner.curve_subtree_capability()
    }
    fn set_clip_region(&mut self, region: Option<tekes_ui_scene::ClipRegion>) {
        self.inner.set_clip_region(region);
    }
    fn set_curve_geometry_context(&mut self, context: Option<CurveGeometryContext>) {
        self.inner.set_curve_geometry_context(context);
    }
    fn delegates_curve_focus(&self) -> bool {
        self.inner.delegates_curve_focus()
    }
    fn requires_focus_reveal(&self) -> bool {
        self.inner.requires_focus_reveal()
    }
    fn host_reveal_geometry_constraint(&self) -> Option<HostRevealGeometry> {
        self.inner.host_reveal_geometry_constraint()
    }
    fn required_focus_space(&self) -> RequiredFocusSpace {
        self.inner.required_focus_space()
    }
    fn required_focus_result(&self) -> Option<RequiredFocusResult> {
        self.inner.required_focus_result()
    }
    fn focus_boundary_visible(&self) -> bool {
        self.inner.focus_boundary_visible()
    }
    fn delegates_focus_boundary_to_panel(&self) -> bool {
        self.inner.delegates_focus_boundary_to_panel()
    }
    fn host_reveal_passthrough(&self) -> bool {
        self.inner.host_reveal_passthrough()
    }
}

fn wrap_with_a11y(
    id: ComponentId,
    inner: impl Component + 'static,
    ctx: &BuildContext<'_>,
) -> Content {
    if ctx.accessibility.label.is_some()
        || ctx.accessibility.description.is_some()
        || ctx.accessibility.hidden
    {
        Content::new(
            id,
            A2uiAccessibleWrapper {
                inner: Box::new(inner),
                label: ctx.accessibility.label.clone(),
                description: ctx.accessibility.description.clone(),
                hidden: ctx.accessibility.hidden,
                feedback: None,
            },
        )
    } else {
        Content::new(id, inner)
    }
}

fn wrap_checkable(
    id: ComponentId,
    inner: impl Component + 'static,
    ctx: &BuildContext<'_>,
) -> Content {
    let mut feedback = FieldFeedback::default();
    feedback.update(first_check_error(ctx));
    Content::new(
        id,
        A2uiAccessibleWrapper {
            inner: Box::new(inner),
            label: ctx.accessibility.label.clone(),
            description: ctx.accessibility.description.clone(),
            hidden: ctx.accessibility.hidden,
            feedback: Some(feedback),
        },
    )
}

fn update_a11y_wrapper(content: &mut Content, ctx: &BuildContext<'_>) -> bool {
    if let Some(wrap) = content.component_mut::<A2uiAccessibleWrapper>() {
        if let Some(feedback) = &mut wrap.feedback {
            feedback.update(first_check_error(ctx));
        }
        wrap.update_overrides(
            ctx.accessibility.label.clone(),
            ctx.accessibility.description.clone(),
            ctx.accessibility.hidden,
        );
        true
    } else {
        ctx.accessibility.label.is_none()
            && ctx.accessibility.description.is_none()
            && !ctx.accessibility.hidden
    }
}

fn inner_ref<T: Component + 'static>(content: &Content) -> Option<&T> {
    if let Some(direct) = content.component::<T>() {
        return Some(direct);
    }
    let wrap = content.component::<A2uiAccessibleWrapper>()?;
    let any_ref: &dyn std::any::Any = wrap.inner.as_ref();
    any_ref.downcast_ref::<T>()
}

fn inner_mut<T: Component + 'static>(content: &mut Content) -> Option<&mut T> {
    if content.component::<T>().is_some() {
        return content.component_mut::<T>();
    }
    let wrap = content.component_mut::<A2uiAccessibleWrapper>()?;
    let any_mut: &mut dyn std::any::Any = wrap.inner.as_mut();
    any_mut.downcast_mut::<T>()
}

/// Strip HTML tags, inline Markdown images, and unwrap Markdown links `[label](url)` -> `label`.
fn sanitize_basic_markdown(input: &str) -> String {
    let mut no_html = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => no_html.push(ch),
            _ => {}
        }
    }
    // Remove Markdown images `![alt](url)` and unwrap links `[label](url)` -> `label`.
    let mut out = String::with_capacity(no_html.len());
    let chars: Vec<char> = no_html.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '!'
            && i + 1 < chars.len()
            && chars[i + 1] == '['
            && let Some(close_br) = chars[i + 2..].iter().position(|&c| c == ']')
        {
            let after = i + 2 + close_br + 1;
            if after < chars.len()
                && chars[after] == '('
                && let Some(close_p) = chars[after + 1..].iter().position(|&c| c == ')')
            {
                i = after + 1 + close_p + 1;
                continue;
            }
        }
        if chars[i] == '['
            && let Some(close_br) = chars[i + 1..].iter().position(|&c| c == ']')
        {
            let label_end = i + 1 + close_br;
            if label_end + 1 < chars.len()
                && chars[label_end + 1] == '('
                && let Some(close_p) = chars[label_end + 2..].iter().position(|&c| c == ')')
            {
                for &c in &chars[i + 1..label_end] {
                    out.push(c);
                }
                i = label_end + 2 + close_p + 1;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn dynamic_to_display_string(val: Option<&DynamicValue>) -> String {
    match val {
        Some(DynamicValue::String(s)) => sanitize_basic_markdown(s),
        Some(DynamicValue::Number(n)) => {
            if n.fract() == 0.0 && n.is_finite() {
                format!("{n:.0}")
            } else {
                format!("{n}")
            }
        }
        Some(DynamicValue::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn first_check_error(ctx: &BuildContext<'_>) -> Option<String> {
    ctx.checks.iter().find(|c| !c.valid).and_then(|c| {
        c.message
            .clone()
            .filter(|message| !message.trim().is_empty())
            .or_else(|| Some("Invalid value".to_owned()))
    })
}

// ---------------------------------------------------------------------------
// 1. Text
// ---------------------------------------------------------------------------

fn text_role_for_variant(variant: &str) -> proposal::TextRole {
    match variant {
        "h1" => proposal::TextRole::DocH1,
        "h2" => proposal::TextRole::DocH2,
        "h3" => proposal::TextRole::DocH3,
        "caption" => proposal::TextRole::UiCaption,
        _ => proposal::TextRole::UiBody,
    }
}

#[derive(Debug)]
struct TextAdapter;
impl CatalogComponentAdapter for TextAdapter {
    fn component_type(&self) -> &str {
        "Text"
    }
    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        _children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let text = dynamic_to_display_string(ctx.props.get("text"));
        let variant = ctx
            .props
            .get("variant")
            .and_then(DynamicValue::as_str)
            .unwrap_or("body");
        let node = TextContent::new(text).with_role(text_role_for_variant(variant));
        let mut content = wrap_with_a11y(id, node, ctx);
        if variant == "caption" {
            content = content.with_secondary_foreground();
        }
        Ok(content)
    }
    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if !update_a11y_wrapper(content, ctx) {
            return Ok(UpdateOutcome::NeedsRebuild);
        }
        let text = dynamic_to_display_string(ctx.props.get("text"));
        let variant = ctx
            .props
            .get("variant")
            .and_then(DynamicValue::as_str)
            .unwrap_or("body");
        let role = text_role_for_variant(variant);
        if let Some(t) = inner_mut::<TextContent>(content) {
            let was_caption = t.role() == proposal::TextRole::UiCaption;
            let now_caption = role == proposal::TextRole::UiCaption;
            if was_caption != now_caption {
                return Ok(UpdateOutcome::NeedsRebuild);
            }
            t.set_text(text);
            t.set_role(role);
            Ok(UpdateOutcome::Applied)
        } else {
            Ok(UpdateOutcome::NeedsRebuild)
        }
    }
}

// ---------------------------------------------------------------------------
// 2. Image (real ImageContent + BitmapImageLease; zero autonomous I/O; URL guard)
// ---------------------------------------------------------------------------

use tekes_ui_controls::composition::ImageObjectFit;

fn image_logical_size_for_variant(
    variant: &str,
    version: CoreVersion,
) -> Result<Size, RuntimeError> {
    match variant {
        "icon" => Ok(Size::new(24.0, 24.0)),
        "avatar" if version == CoreVersion::V3 => Ok(Size::new(48.0, 48.0)),
        "smallFeature" => Ok(Size::new(64.0, 64.0)),
        "mediumFeature" => Ok(Size::new(160.0, 120.0)),
        "largeFeature" => Ok(Size::new(320.0, 200.0)),
        "header" => Ok(Size::new(480.0, 160.0)),
        other => Err(RuntimeError::new(
            RuntimeErrorKind::InvalidNodeSpec,
            format!("unsupported Image.variant '{other}'"),
        )),
    }
}

fn image_fit_for_wire(
    ctx: &BuildContext<'_>,
    version: CoreVersion,
) -> Result<ImageObjectFit, RuntimeError> {
    let extended = version == CoreVersion::V3;
    let raw = ctx
        .props
        .get("fit")
        .and_then(DynamicValue::as_str)
        .unwrap_or(if extended { "fill" } else { "contain" });
    match raw {
        "contain" => Ok(ImageObjectFit::Contain),
        "cover" => Ok(ImageObjectFit::Cover),
        "fill" if extended => Ok(ImageObjectFit::Fill),
        "none" if extended => Ok(ImageObjectFit::None),
        "scaleDown" if extended => Ok(ImageObjectFit::ScaleDown),
        other => Err(RuntimeError::new(
            RuntimeErrorKind::InvalidNodeSpec,
            format!("unsupported Image.fit '{other}'"),
        )),
    }
}

fn push_avatar_clip(scene: &mut Scene, frame: Rect) -> Result<(), tekes_ui_scene::FragmentError> {
    use tekes_ui_scene::{ClipShape, Point, ShapeTable};
    let mut table = ShapeTable::new(1, 1);
    let shape = ClipShape::normalize(
        frame,
        CornerRadii::uniform(frame.size.width * 0.5),
        Point::default(),
    )?;
    let key = table.intern(shape)?;
    scene.try_import_clip_shapes(&table, Default::default())?;
    scene.push_shape_clip(key);
    Ok(())
}

/// Real native A2UI `Image` wrapper backed by `tekes_ui_controls::composition::ImageContent`.
///
/// Paints a real `TransformedImageQuad` when a valid session- and generation-bound
/// [`BitmapImageLease`] is ready, and a calm Gold7-tokenized placeholder frame otherwise.
#[derive(Debug)]
pub struct A2uiImageWidget {
    inner: ImageContent,
    alt: String,
    description: Option<String>,
    variant: String,
    fit: ImageObjectFit,
    preferred_size: Option<Size>,
    url: Option<String>,
    status: MediaRequestStatus,
    blocked: bool,
}

impl A2uiImageWidget {
    pub fn image_content(&self) -> &ImageContent {
        &self.inner
    }

    /// Legacy v1/v2 view. For v3 use [`Self::object_fit`] to distinguish all five modes.
    /// Fill occupies the frame like Cover. None and ScaleDown use the Contain fallback.
    pub fn fit(&self) -> ImageFit {
        match self.fit {
            ImageObjectFit::Cover | ImageObjectFit::Fill => ImageFit::Cover,
            ImageObjectFit::Contain | ImageObjectFit::None | ImageObjectFit::ScaleDown => {
                ImageFit::Contain
            }
        }
    }

    pub fn object_fit(&self) -> ImageObjectFit {
        self.fit
    }

    fn image_frame(&self, frame: Rect) -> Rect {
        if self.variant != "avatar" {
            return frame;
        }
        let side = frame.size.width.min(frame.size.height);
        let center = frame.center();
        Rect::new(center.x - side * 0.5, center.y - side * 0.5, side, side)
    }

    pub fn variant(&self) -> &str {
        &self.variant
    }

    pub fn is_blocked(&self) -> bool {
        self.blocked
    }

    fn apply_outcome(&mut self, outcome: BitmapMediaOutcome, blocked: bool) {
        self.blocked = blocked;
        let Ok(req) = self.inner.begin_load() else {
            return;
        };
        let load = match outcome {
            BitmapMediaOutcome::Ready {
                lease,
                logical_size,
            } => {
                self.status = MediaRequestStatus::Pending;
                ImageLoadOutcome::Ready {
                    lease,
                    logical_size,
                }
            }
            BitmapMediaOutcome::Pending => {
                self.status = MediaRequestStatus::Pending;
                return;
            }
            BitmapMediaOutcome::Missing => {
                self.status = MediaRequestStatus::Unavailable;
                ImageLoadOutcome::Missing
            }
            BitmapMediaOutcome::Failed(reason) => {
                self.status = MediaRequestStatus::Rejected {
                    reason: reason.clone(),
                };
                ImageLoadOutcome::Failed(reason)
            }
        };
        let _ = self.inner.complete(req, load);
    }

    fn placeholder_label(&self) -> &str {
        if self.blocked {
            "图片已拦截"
        } else {
            match self.inner.status() {
                ImageLoadStatus::Loading => "图片加载中",
                ImageLoadStatus::Failed => "图片加载失败",
                ImageLoadStatus::Missing => "图片不可用",
                ImageLoadStatus::Ready => "",
            }
        }
    }
}

impl Component for A2uiImageWidget {
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Local
    }

    fn set_clip_region(&mut self, region: Option<tekes_ui_scene::ClipRegion>) {
        self.inner.set_clip_region(region);
    }

    fn set_curve_geometry_context(&mut self, context: Option<CurveGeometryContext>) {
        self.inner.set_curve_geometry_context(context);
    }

    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        // In v3 the layout hint is stable across loading and completion. The host size
        // describes the source for object-fit and must not replace the viewport size.
        if let Some(size) = self.preferred_size {
            return MeasuredChild::new(Size::new(
                size.width.min(available.width).max(0.0),
                size.height.min(available.height).max(0.0),
            ));
        }
        self.inner.measure(text, available)
    }

    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        let frame = self.image_frame(frame);
        self.inner.arrange(text, frame, clip);
    }

    fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        theme: ContentTheme,
    ) {
        let frame = self.image_frame(frame);
        let Some(visible) = frame.intersection(&clip) else {
            return;
        };
        if visible.size.width <= 0.0 || visible.size.height <= 0.0 {
            return;
        }
        let avatar = self.variant == "avatar";
        if self.inner.status() == ImageLoadStatus::Ready && !self.blocked {
            if avatar && let Err(error) = push_avatar_clip(scene, frame) {
                scene.record_composition_error(error);
                return;
            }
            self.inner.paint(scene, text, frame, clip, theme);
            if avatar {
                scene.pop_clip();
            }
            return;
        }
        if let Ok(colors) =
            surface_palette::resolve_surface(theme.palette(), theme.surface(), "skeleton", "rest")
        {
            let radius = if avatar {
                frame.size.width * 0.5
            } else {
                proposal::metric("radius", "radius-control").unwrap_or(6.0)
            };
            let mut quad = Quad::new(frame, colors.background);
            quad.corner_radii = CornerRadii::uniform(radius);
            if let Some(border) = colors.boundary {
                quad.border_width = 1.0;
                quad.border_color = border;
            }
            scene.push_quad(quad);
            if !avatar && frame.size.width >= 48.0 && frame.size.height >= 28.0 {
                let caption = self.placeholder_label();
                let pad = Spacing::Regular.value();
                let label_rect = Rect::new(
                    frame.min_x() + pad,
                    frame.min_y() + (frame.size.height - 16.0) * 0.5,
                    (frame.size.width - pad * 2.0).max(0.0),
                    16.0,
                );
                let ink = surface_palette::resolve_surface(
                    theme.palette(),
                    theme.surface(),
                    "data-category-label",
                    "rest",
                )
                .map(|c| c.text)
                .unwrap_or(colors.text);
                text.draw(
                    scene,
                    caption,
                    proposal::TextRole::UiCaption,
                    label_rect,
                    ButtonTextAlign::Center,
                    ink,
                );
            }
        }
    }

    fn lifecycle(&mut self, event: Lifecycle) {
        self.inner.lifecycle(event);
    }

    fn semantics(&self) -> ContentSemantics {
        let mut sem = ContentSemantics::new(ContentRole::Image, &self.alt);
        sem.description = self.description.clone().or_else(|| {
            if self.blocked {
                Some("Image blocked by URL policy".to_owned())
            } else if self.inner.status() == ImageLoadStatus::Ready {
                None
            } else {
                match &self.status {
                    MediaRequestStatus::Pending => Some("Loading image".to_owned()),
                    MediaRequestStatus::Unavailable => Some("Image unavailable".to_owned()),
                    MediaRequestStatus::Rejected { reason } => Some(reason.clone()),
                }
            }
        });
        sem
    }

    fn validate(&self) -> Result<(), CompositionError> {
        self.inner.validate()
    }
}

struct ImageAdapter {
    version: CoreVersion,
    media_provider: Arc<Mutex<Box<dyn MediaAssetProvider + Send>>>,
    bitmap_provider: Option<Arc<Mutex<Box<dyn BitmapAssetProvider + Send>>>>,
    blocked_urls: Arc<Mutex<Vec<UrlBlockedDiagnostic>>>,
}

impl fmt::Debug for ImageAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImageAdapter")
            .field("has_bitmap_provider", &self.bitmap_provider.is_some())
            .finish_non_exhaustive()
    }
}

impl CatalogComponentAdapter for ImageAdapter {
    fn component_type(&self) -> &str {
        "Image"
    }
    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        _children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let variant = ctx
            .props
            .get("variant")
            .and_then(DynamicValue::as_str)
            .unwrap_or("mediumFeature");
        let logical_size = image_logical_size_for_variant(variant, self.version)?;
        let fit = image_fit_for_wire(ctx, self.version)?;
        let alt = ctx
            .accessibility
            .label
            .clone()
            .or_else(|| {
                ctx.props
                    .get("description")
                    .and_then(DynamicValue::as_str)
                    .map(ToOwned::to_owned)
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Image".to_owned());
        let description = ctx.accessibility.description.clone().or_else(|| {
            ctx.props
                .get("description")
                .and_then(DynamicValue::as_str)
                .map(ToOwned::to_owned)
        });
        let (outcome, blocked, url) = self.resolve_media(ctx);
        let sem = if ctx.accessibility.hidden {
            ImageSemantics::Decorative
        } else {
            ImageSemantics::Alternative(alt.clone())
        };
        let inner = ImageContent::loading(logical_size, sem)
            .map_err(|err| {
                RuntimeError::new(
                    RuntimeErrorKind::InvalidNodeSpec,
                    format!("invalid ImageContent configuration: {err}"),
                )
            })?
            .with_object_fit(fit);
        let mut widget = A2uiImageWidget {
            inner,
            alt,
            description,
            variant: variant.to_owned(),
            fit,
            preferred_size: (self.version == CoreVersion::V3).then_some(logical_size),
            url,
            status: MediaRequestStatus::Pending,
            blocked,
        };
        widget.apply_outcome(outcome, blocked);
        Ok(wrap_with_a11y(id, widget, ctx))
    }
    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if !update_a11y_wrapper(content, ctx) {
            return Ok(UpdateOutcome::NeedsRebuild);
        }
        let variant = ctx
            .props
            .get("variant")
            .and_then(DynamicValue::as_str)
            .unwrap_or("mediumFeature");
        let _ = image_logical_size_for_variant(variant, self.version)?;
        let fit = image_fit_for_wire(ctx, self.version)?;
        let alt = ctx
            .accessibility
            .label
            .clone()
            .or_else(|| {
                ctx.props
                    .get("description")
                    .and_then(DynamicValue::as_str)
                    .map(ToOwned::to_owned)
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "Image".to_owned());
        let description = ctx.accessibility.description.clone().or_else(|| {
            ctx.props
                .get("description")
                .and_then(DynamicValue::as_str)
                .map(ToOwned::to_owned)
        });
        if let Some(widget) = inner_mut::<A2uiImageWidget>(content) {
            if widget.variant != variant || widget.fit != fit || widget.alt != alt {
                return Ok(UpdateOutcome::NeedsRebuild);
            }
            let (outcome, blocked, url) = self.resolve_media(ctx);
            widget.description = description;
            widget.url = url;
            widget.apply_outcome(outcome, blocked);
            Ok(UpdateOutcome::Applied)
        } else {
            Ok(UpdateOutcome::NeedsRebuild)
        }
    }
}

impl ImageAdapter {
    fn resolve_media(&self, ctx: &BuildContext<'_>) -> (BitmapMediaOutcome, bool, Option<String>) {
        let Some(url) = ctx.props.get("url").and_then(DynamicValue::as_str) else {
            return (BitmapMediaOutcome::Missing, true, None);
        };
        if let Err(diag) = validate_media_url(url) {
            if let Ok(mut list) = self.blocked_urls.lock() {
                list.push(diag);
            }
            return (
                BitmapMediaOutcome::Failed("URL_BLOCKED".to_owned()),
                true,
                Some(url.to_owned()),
            );
        }
        if let Some(bitmap_provider) = &self.bitmap_provider {
            let outcome = bitmap_provider
                .lock()
                .map(|mut p| p.request_bitmap(ctx.surface, url))
                .unwrap_or(BitmapMediaOutcome::Missing);
            return (outcome, false, Some(url.to_owned()));
        }
        let status = self
            .media_provider
            .lock()
            .map(|mut p| p.request_media(ctx.surface, url))
            .unwrap_or(MediaRequestStatus::Unavailable);
        let outcome = match status {
            MediaRequestStatus::Pending => BitmapMediaOutcome::Pending,
            MediaRequestStatus::Unavailable => BitmapMediaOutcome::Missing,
            MediaRequestStatus::Rejected { reason } => BitmapMediaOutcome::Failed(reason),
        };
        (outcome, false, Some(url.to_owned()))
    }
}

// ---------------------------------------------------------------------------
// 3. Icon (59 standard camelCase names mapped to tekes-ui-icons::Glyph)
// ---------------------------------------------------------------------------

#[derive(Debug)]
enum IconAdapter {
    Basic(CoreVersion),
    Approved(crate::IconPathCatalog),
}

pub(crate) fn build_icon_path_catalog(paths: crate::IconPathCatalog) -> LocalCatalog {
    let mut catalog = LocalCatalog::new(crate::ICON_PATH_CATALOG_ID, crate::A2UI_PROTOCOL_VERSION);
    catalog.register_component(IconAdapter::Approved(paths));
    catalog
}

impl IconAdapter {
    fn resolve(&self, ctx: &BuildContext<'_>) -> Result<tekes_ui_icons::Glyph, RuntimeError> {
        let name = ctx.props.get("name");
        let denied = || {
            RuntimeError::new(
                RuntimeErrorKind::HostPolicyRejected,
                "Icon path not approved for this catalog",
            )
        };
        let version = match self {
            Self::Approved(paths) => {
                return name
                    .and_then(|value| paths.resolve(value))
                    .ok_or_else(denied);
            }
            Self::Basic(version) => *version,
        };
        if name
            .and_then(DynamicValue::as_object)
            .is_some_and(|value| value.contains_key("svgPath"))
        {
            return Err(denied());
        }
        let raw = name.and_then(DynamicValue::as_str).unwrap_or("");
        let mapped = if version == CoreVersion::V3 {
            crate::map_basic_v3_icon_name(raw)
        } else {
            map_basic_icon_name(raw)
        };
        tekes_ui_icons::Glyph::resolve_with_extensions(
            mapped.canonical_glyph_name(),
            crate::BASIC_V3_ICON_EXTENSIONS,
        )
        .ok_or_else(|| RuntimeError::new(RuntimeErrorKind::InvalidNodeSpec, "unknown icon glyph"))
    }
}

impl CatalogComponentAdapter for IconAdapter {
    fn component_type(&self) -> &str {
        "Icon"
    }

    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        _children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let mut icon = IconContent::from_glyph(self.resolve(ctx)?);
        if let Some(label) = &ctx.accessibility.label {
            icon = icon.with_accessible_name(label);
        }
        Ok(wrap_with_a11y(id, icon, ctx))
    }

    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        let glyph = self.resolve(ctx)?;
        if !update_a11y_wrapper(content, ctx) {
            return Ok(UpdateOutcome::NeedsRebuild);
        }
        if let Some(icon) = inner_mut::<IconContent>(content) {
            icon.set_glyph_value(glyph);
            Ok(UpdateOutcome::Applied)
        } else {
            Ok(UpdateOutcome::NeedsRebuild)
        }
    }
}

// ---------------------------------------------------------------------------
// 4. Row & Column (versioned main-axis layout with in-place updates)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
enum Justify {
    Standard(MainAxisDistribution),
    SpaceAround,
    SpaceEvenly,
    Stretch,
}

fn parse_stack_justify(
    ctx: &BuildContext<'_>,
    version: CoreVersion,
) -> Result<Justify, RuntimeError> {
    let raw = ctx
        .props
        .get("justify")
        .and_then(DynamicValue::as_str)
        .unwrap_or("start");
    match raw {
        "start" => Ok(Justify::Standard(MainAxisDistribution::Start)),
        "center" => Ok(Justify::Standard(MainAxisDistribution::Center)),
        "end" => Ok(Justify::Standard(MainAxisDistribution::End)),
        "spaceBetween" => Ok(Justify::Standard(MainAxisDistribution::SpaceBetween)),
        "spaceAround" if version != CoreVersion::V1 => Ok(Justify::SpaceAround),
        "spaceEvenly" if version != CoreVersion::V1 => Ok(Justify::SpaceEvenly),
        "stretch" if version != CoreVersion::V1 => Ok(Justify::Stretch),
        other => Err(RuntimeError::new(
            RuntimeErrorKind::InvalidNodeSpec,
            match version {
                CoreVersion::V1 => format!(
                    "unsupported justify '{other}' in basic-core-v1 (supported: start, center, end, spaceBetween)"
                ),
                CoreVersion::V2 | CoreVersion::V3 => {
                    format!("unsupported justify '{other}' in {version:?}")
                }
            },
        )),
    }
}

fn parse_stack_align(
    ctx: &BuildContext<'_>,
) -> Result<(proposal::layout::CrossAxisAlignment, bool), RuntimeError> {
    let raw = ctx
        .props
        .get("align")
        .and_then(DynamicValue::as_str)
        .unwrap_or("stretch");
    parse_cross_axis(raw)
}

type CrossAxis = (proposal::layout::CrossAxisAlignment, bool);

fn parse_cross_axis(raw: &str) -> Result<CrossAxis, RuntimeError> {
    match raw {
        "start" => Ok((proposal::layout::CrossAxisAlignment::Leading, false)),
        "center" => Ok((proposal::layout::CrossAxisAlignment::Center, false)),
        "end" => Ok((proposal::layout::CrossAxisAlignment::Trailing, false)),
        "stretch" => Ok((proposal::layout::CrossAxisAlignment::Leading, true)),
        other => Err(RuntimeError::new(
            RuntimeErrorKind::InvalidNodeSpec,
            format!(
                "unsupported align '{other}' in basic-core-v1 (supported: start, center, end, stretch)"
            ),
        )),
    }
}

#[derive(Debug, Default)]
enum ChildAlignment {
    #[default]
    Inherit,
    Static(Vec<Option<CrossAxis>>),
    Template(CrossAxis),
}

impl ChildAlignment {
    fn parse(ctx: &BuildContext<'_>, version: CoreVersion) -> Result<Self, RuntimeError> {
        if version != CoreVersion::V3 {
            return Ok(Self::Inherit);
        }
        let invalid = || {
            RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                "invalid projected child alignment",
            )
        };
        match ctx.props.get("__cross_axis_align") {
            None => Ok(Self::Inherit),
            Some(DynamicValue::String(value)) => parse_cross_axis(value).map(Self::Template),
            Some(DynamicValue::Array(values)) => values
                .iter()
                .map(|value| match value {
                    DynamicValue::Null => Ok(None),
                    DynamicValue::String(raw) => parse_cross_axis(raw).map(Some),
                    _ => Err(invalid()),
                })
                .collect::<Result<_, _>>()
                .map(Self::Static),
            _ => Err(invalid()),
        }
    }

    fn at(&self, index: usize) -> Option<CrossAxis> {
        match self {
            Self::Inherit => None,
            Self::Static(values) => values.get(index).copied().flatten(),
            Self::Template(value) => Some(*value),
        }
    }
}

fn parse_flex_index(
    ctx: &BuildContext<'_>,
    child_count: usize,
) -> Result<Option<usize>, RuntimeError> {
    let Some(val) = ctx.props.get("__flex_index") else {
        return Ok(None);
    };
    let Some(n) = val.as_f64() else {
        return Err(RuntimeError::new(
            RuntimeErrorKind::InvalidNodeSpec,
            "__flex_index must be a finite non-negative integer",
        ));
    };
    if !n.is_finite() || n < 0.0 || n.fract() != 0.0 {
        return Err(RuntimeError::new(
            RuntimeErrorKind::InvalidNodeSpec,
            "__flex_index must be a finite non-negative integer",
        ));
    }
    let idx = n as usize;
    if idx >= child_count {
        return Ok(None);
    }
    Ok(Some(idx))
}

#[derive(Debug)]
enum StackFlex {
    Legacy(Option<usize>),
    Static(Vec<f64>),
    Template(f64),
}

impl StackFlex {
    fn parse(
        ctx: &BuildContext<'_>,
        version: CoreVersion,
        count: usize,
    ) -> Result<Self, RuntimeError> {
        if version == CoreVersion::V1 {
            return parse_flex_index(ctx, count).map(Self::Legacy);
        }
        // Reconciliation can update the parent before inserting/removing children.
        // Keep projected indices intact and resolve template count at measurement.
        let invalid = || {
            RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                "invalid projected stack weights",
            )
        };
        match (
            ctx.props.get("__flex_weights"),
            ctx.props.get("__template_weight"),
        ) {
            (None, None) => Ok(Self::Static(Vec::new())),
            (None, Some(DynamicValue::Number(n))) if n.is_finite() && *n > 0.0 => {
                Ok(Self::Template(*n))
            }
            (Some(DynamicValue::Array(values)), None) => values
                .iter()
                .map(|value| {
                    value
                        .as_f64()
                        .filter(|n| n.is_finite() && *n >= 0.0)
                        .ok_or_else(invalid)
                })
                .collect::<Result<_, _>>()
                .map(Self::Static),
            _ => Err(invalid()),
        }
    }

    fn weight(&self, index: usize) -> f64 {
        match self {
            Self::Legacy(i) => {
                if *i == Some(index) {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Static(weights) => weights.get(index).copied().unwrap_or(0.0),
            Self::Template(n) => *n,
        }
    }
}

fn main_length(size: Size, horizontal: bool) -> f32 {
    let n = if horizontal { size.width } else { size.height };
    if n.is_finite() { n.max(0.0) } else { 0.0 }
}

fn with_main(mut size: Size, horizontal: bool, length: f32) -> Size {
    if horizontal {
        size.width = length;
    } else {
        size.height = length;
    }
    size
}

#[derive(Debug)]
struct A2uiStackContent {
    axis: Axis,
    gap: f32,
    justify: Justify,
    align: proposal::layout::CrossAxisAlignment,
    stretch_cross: bool,
    flex: StackFlex,
    child_alignment: ChildAlignment,
    children: Vec<Content>,
}

impl A2uiStackContent {
    fn new(
        axis: Axis,
        gap: f32,
        justify: Justify,
        align: proposal::layout::CrossAxisAlignment,
        stretch_cross: bool,
        flex: StackFlex,
        children: Vec<Content>,
    ) -> Self {
        Self {
            axis,
            gap,
            justify,
            align,
            stretch_cross,
            flex,
            child_alignment: ChildAlignment::default(),
            children,
        }
    }

    fn measure_children(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        available: Size,
        arranging: bool,
    ) -> Vec<MeasuredChild> {
        let horizontal = self.axis == Axis::Horizontal;
        let limit = if horizontal {
            available.width
        } else {
            available.height
        };
        let legacy = matches!(self.flex, StackFlex::Legacy(_));
        let mut measured = Vec::with_capacity(self.children.len());
        let mut fixed = 0.0;
        let mut participants = 0usize;
        let mut largest = 0.0_f64;
        for (i, child) in self.children.iter_mut().enumerate() {
            let weight = self.flex.weight(i);
            if weight > 0.0 && (legacy || limit.is_finite()) {
                largest = largest.max(weight);
                participants += 1;
                measured.push(MeasuredChild::new(Size::default()));
            } else {
                // Fixed nested stacks must leave room for weighted siblings.
                let m = if legacy {
                    child.measure(text, available)
                } else {
                    child.measure_intrinsic(text, available)
                };
                let length = main_length(m.size, horizontal);
                fixed += length;
                participants += usize::from(length > 0.0);
                measured.push(m);
            }
        }
        if largest > 0.0 {
            let remaining =
                (limit - fixed - self.gap * participants.saturating_sub(1) as f32).max(0.0);
            // Normalize first so even several f64::MAX weights have a finite sum.
            let total: f64 = (0..self.children.len())
                .map(|i| self.flex.weight(i) / largest)
                .sum();
            for (i, child) in self.children.iter_mut().enumerate() {
                let weight = self.flex.weight(i);
                if weight == 0.0 {
                    continue;
                }
                let share = (f64::from(remaining) * (weight / largest / total)) as f32;
                let constraint = with_main(available, horizontal, share);
                // A nested stack's regular measure may fill its cross axis.
                // Preserve its intrinsic cross size for a non-stretch override.
                let mut m = if matches!(self.child_alignment.at(i), Some((_, false))) {
                    child.measure_intrinsic(text, constraint)
                } else {
                    child.measure(text, constraint)
                };
                if share.is_finite() {
                    let length = if legacy && !arranging {
                        main_length(m.size, horizontal).max(share)
                    } else {
                        share
                    };
                    m.size = with_main(m.size, horizontal, length);
                }
                measured[i] = m;
            }
        }
        measured
    }

    fn measure_stack(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        available: Size,
        intrinsic: bool,
    ) -> MeasuredChild {
        let horizontal = self.axis == Axis::Horizontal;
        let measured = self.measure_children(text, available, false);
        let mut main = 0.0_f32;
        let mut cross = 0.0_f32;
        let mut non_empty = 0usize;
        for m in &measured {
            let m_main = main_length(m.size, horizontal);
            let m_cross = if horizontal {
                m.size.height
            } else {
                m.size.width
            };
            if m_main > 0.0 {
                main += m_main;
                non_empty += 1;
            }
            if m_cross.is_finite() {
                cross = cross.max(m_cross);
            }
        }
        if non_empty > 1 {
            main += self.gap * (non_empty - 1) as f32;
        }
        let mut size = if horizontal {
            Size::new(main, cross)
        } else {
            Size::new(cross, main)
        };
        if available.width.is_finite() && (!intrinsic || matches!(self.flex, StackFlex::Legacy(_)))
        {
            size.width = available.width.max(0.0);
        }
        // The runtime mounts the surface under a vertical StackContent. Like
        // StackContent::into_content_with_distribution, request the available
        // main axis for distribution, but keep intrinsic measurements natural.
        if !horizontal
            && !intrinsic
            && !matches!(self.flex, StackFlex::Legacy(_))
            && !matches!(self.justify, Justify::Standard(MainAxisDistribution::Start))
            && available.height.is_finite()
        {
            size.height = size.height.max(available.height);
        }
        MeasuredChild::new(size)
    }

    fn distribution(
        &self,
        bounds: Size,
        measured: &mut [MeasuredChild],
    ) -> (MainAxisDistribution, f32) {
        if let Justify::Standard(mode) = self.justify {
            return (mode, self.gap);
        }
        let horizontal = self.axis == Axis::Horizontal;
        let mut count = 0usize;
        let mut natural = 0.0;
        for (i, m) in measured.iter().enumerate() {
            // Weighted slots already consume all remaining space.
            if self.flex.weight(i) > 0.0 {
                return (MainAxisDistribution::Start, self.gap);
            }
            let length = main_length(m.size, horizontal);
            natural += length;
            count += usize::from(length > 0.0);
        }
        if count == 0 {
            return (MainAxisDistribution::Start, self.gap);
        }
        let extra =
            (main_length(bounds, horizontal) - natural - self.gap * (count - 1) as f32).max(0.0);
        // Centering the complete group leaves half a distributed gap at either
        // edge for spaceAround and one full distributed gap for spaceEvenly.
        match self.justify {
            Justify::SpaceAround => (
                MainAxisDistribution::Center,
                self.gap + extra / count as f32,
            ),
            Justify::SpaceEvenly => (
                MainAxisDistribution::Center,
                self.gap + extra / (count + 1) as f32,
            ),
            Justify::Stretch => {
                for m in measured {
                    let length = main_length(m.size, horizontal);
                    if length > 0.0 {
                        m.size = with_main(m.size, horizontal, length + extra / count as f32);
                    }
                }
                (MainAxisDistribution::Start, self.gap)
            }
            Justify::Standard(_) => unreachable!(),
        }
    }
}

impl Component for A2uiStackContent {
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Recursive
    }

    fn ignores_pointer_actions(&self) -> bool {
        true
    }

    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.measure_stack(text, available, false)
    }

    fn measure_intrinsic(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        available: Size,
    ) -> MeasuredChild {
        self.measure_stack(text, available, true)
    }

    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        let horizontal = self.axis == Axis::Horizontal;
        let mut measured = self.measure_children(text, frame.size, true);
        let (distribution, gap) = self.distribution(frame.size, &mut measured);
        let cross_len = if horizontal {
            frame.size.height
        } else {
            frame.size.width
        };
        for (i, m) in measured.iter_mut().enumerate() {
            let stretch = self
                .child_alignment
                .at(i)
                .map_or(self.stretch_cross, |(_, stretch)| stretch);
            if stretch && cross_len.is_finite() && cross_len >= 0.0 {
                if horizontal {
                    m.size.height = cross_len;
                } else {
                    m.size.width = cross_len;
                }
            }
        }
        let policy = if horizontal {
            proposal::layout::ROW
        } else {
            proposal::layout::COLUMN
        };
        let placements = layout_measured_children_with_direction(
            frame,
            self.axis,
            &measured,
            gap,
            policy,
            AlignmentOverride {
                main_axis: Some(distribution),
                cross_axis: Some(self.align),
            },
            LayoutDirection::Ltr,
        );
        for (i, (ch, mut p)) in self.children.iter_mut().zip(placements).enumerate() {
            // Preserve the shared layout's main axis, including its gap and
            // overflow policy. Only replace the overridden cross coordinate.
            if let Some((align, _)) = self.child_alignment.at(i) {
                let remaining = cross_len - main_length(p.frame.size, !horizontal);
                let offset = match align {
                    proposal::layout::CrossAxisAlignment::Center => remaining * 0.5,
                    proposal::layout::CrossAxisAlignment::Trailing => remaining,
                    _ => 0.0,
                };
                if horizontal {
                    p.frame.origin.y = frame.min_y() + offset;
                } else {
                    p.frame.origin.x = frame.min_x() + offset;
                }
            }
            ch.arrange(text, p.frame, clip);
        }
    }

    fn children(&self) -> &[Content] {
        &self.children
    }

    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.children)
    }

    fn semantics(&self) -> ContentSemantics {
        ContentSemantics::new(ContentRole::Group, "")
    }
}

#[derive(Debug)]
struct StackAdapter {
    name: &'static str,
    axis: Axis,
    version: CoreVersion,
}

impl StackAdapter {
    fn new(name: &'static str, axis: Axis, version: CoreVersion) -> Self {
        Self {
            name,
            axis,
            version,
        }
    }
}

impl CatalogComponentAdapter for StackAdapter {
    fn component_type(&self) -> &str {
        self.name
    }
    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let justify = parse_stack_justify(ctx, self.version)?;
        let (align, stretch_cross) = parse_stack_align(ctx)?;
        let flex = StackFlex::parse(ctx, self.version, children.len())?;
        let mut stack = A2uiStackContent::new(
            self.axis,
            Spacing::Regular.value(),
            justify,
            align,
            stretch_cross,
            flex,
            children,
        );
        stack.child_alignment = ChildAlignment::parse(ctx, self.version)?;
        Ok(wrap_with_a11y(id, stack, ctx))
    }
    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if !update_a11y_wrapper(content, ctx) {
            return Ok(UpdateOutcome::NeedsRebuild);
        }
        let justify = parse_stack_justify(ctx, self.version)?;
        let (align, stretch_cross) = parse_stack_align(ctx)?;
        if let Some(stack) = inner_mut::<A2uiStackContent>(content) {
            let flex = StackFlex::parse(ctx, self.version, stack.children.len())?;
            stack.child_alignment = ChildAlignment::parse(ctx, self.version)?;
            stack.justify = justify;
            stack.align = align;
            stack.stretch_cross = stretch_cross;
            stack.flex = flex;
            Ok(UpdateOutcome::Applied)
        } else {
            Ok(UpdateOutcome::NeedsRebuild)
        }
    }
}

// ---------------------------------------------------------------------------
// 5. List
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct ListAdapter;
impl CatalogComponentAdapter for ListAdapter {
    fn component_type(&self) -> &str {
        "List"
    }
    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let dir = ctx
            .props
            .get("direction")
            .and_then(DynamicValue::as_str)
            .unwrap_or("vertical");
        let align_raw = ctx
            .props
            .get("align")
            .and_then(DynamicValue::as_str)
            .unwrap_or("stretch");
        let (align, _stretch_cross) = parse_stack_align(ctx)?;
        let name = ctx.accessibility.label.as_deref().unwrap_or("List");
        if dir == "horizontal" {
            if align_raw == "stretch" {
                Ok(wrap_with_a11y(
                    id,
                    StackContent::horizontal(Spacing::Regular.value(), children),
                    ctx,
                ))
            } else {
                Ok(wrap_with_a11y(
                    id,
                    A2uiStackContent::new(
                        Axis::Horizontal,
                        Spacing::Regular.value(),
                        Justify::Standard(MainAxisDistribution::Start),
                        align,
                        false,
                        StackFlex::Legacy(None),
                        children,
                    ),
                    ctx,
                ))
            }
        } else {
            Ok(wrap_with_a11y(id, ListContent::new(name, children), ctx))
        }
    }
    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if !update_a11y_wrapper(content, ctx) {
            return Ok(UpdateOutcome::NeedsRebuild);
        }
        let dir = ctx
            .props
            .get("direction")
            .and_then(DynamicValue::as_str)
            .unwrap_or("vertical");
        let horizontal = dir == "horizontal";
        let align_raw = ctx
            .props
            .get("align")
            .and_then(DynamicValue::as_str)
            .unwrap_or("stretch");
        let (align, _stretch_cross) = parse_stack_align(ctx)?;
        if horizontal {
            if inner_ref::<ListContent>(content).is_some() {
                return Ok(UpdateOutcome::NeedsRebuild);
            }
            if align_raw == "stretch" {
                if inner_ref::<StackContent>(content).is_some() {
                    Ok(UpdateOutcome::Applied)
                } else {
                    Ok(UpdateOutcome::NeedsRebuild)
                }
            } else if let Some(stack) = inner_mut::<A2uiStackContent>(content) {
                stack.align = align;
                stack.stretch_cross = false;
                Ok(UpdateOutcome::Applied)
            } else {
                Ok(UpdateOutcome::NeedsRebuild)
            }
        } else if let Some(list) = inner_mut::<ListContent>(content) {
            if let Some(label) = &ctx.accessibility.label {
                list.set_name(label);
            }
            Ok(UpdateOutcome::Applied)
        } else {
            Ok(UpdateOutcome::NeedsRebuild)
        }
    }
}

// ---------------------------------------------------------------------------
// 6. Card (Gold7 elevated panel surface, hairline border, single owned padding)
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct CardAdapter;
impl CatalogComponentAdapter for CardAdapter {
    fn component_type(&self) -> &str {
        "Card"
    }
    fn is_fixed_slot(&self) -> bool {
        true
    }
    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        mut children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let child = children.pop().ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::InvalidNodeSpec, "Card requires one child")
        })?;
        let surface = SurfaceContent::panel(child).with_border(true);
        Ok(wrap_with_a11y(id, surface, ctx))
    }
    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if !update_a11y_wrapper(content, ctx) {
            return Ok(UpdateOutcome::NeedsRebuild);
        }
        Ok(UpdateOutcome::Applied)
    }
}

// ---------------------------------------------------------------------------
// 7. Tabs
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct TabsAdapter;
impl CatalogComponentAdapter for TabsAdapter {
    fn component_type(&self) -> &str {
        "Tabs"
    }
    fn is_fixed_slot(&self) -> bool {
        true
    }
    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        if children.is_empty() {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                "Tabs requires at least one tab child",
            ));
        }
        let mut items = Vec::with_capacity(children.len());
        for (idx, panel) in children.into_iter().enumerate() {
            let title = ctx
                .props
                .get(&format!("__tab_title_{idx}"))
                .and_then(DynamicValue::as_str)
                .unwrap_or("Tab");
            let label = Content::new(alloc_internal_id(), TextContent::new(title));
            items.push(TabItem::new(label, panel).with_name(title));
        }
        Ok(wrap_with_a11y(id, TabsContent::new(items, 0), ctx))
    }
    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if !update_a11y_wrapper(content, ctx) {
            return Ok(UpdateOutcome::NeedsRebuild);
        }
        if let Some(tabs) = inner_ref::<TabsContent>(content) {
            let children = tabs.children();
            let current_count = children.len() / 2;
            let expected_count = ctx
                .props
                .get("__tab_count")
                .and_then(DynamicValue::as_f64)
                .map(|n| n as usize)
                .unwrap_or(current_count);
            if current_count != expected_count {
                return Ok(UpdateOutcome::NeedsRebuild);
            }
            for idx in 0..current_count {
                let expected_title = ctx
                    .props
                    .get(&format!("__tab_title_{idx}"))
                    .and_then(DynamicValue::as_str)
                    .unwrap_or("Tab");
                let actual_title = children
                    .get(idx * 2)
                    .and_then(Content::component::<TextContent>)
                    .map(TextContent::text)
                    .unwrap_or("");
                if actual_title != expected_title {
                    return Ok(UpdateOutcome::NeedsRebuild);
                }
            }
            Ok(UpdateOutcome::Applied)
        } else {
            Ok(UpdateOutcome::NeedsRebuild)
        }
    }
}

// ---------------------------------------------------------------------------
// 8. Modal (ModalViewportContent + DialogContent; cross-panel isolation tracked by #465)
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct ModalAdapter;
impl CatalogComponentAdapter for ModalAdapter {
    fn component_type(&self) -> &str {
        "Modal"
    }
    fn is_fixed_slot(&self) -> bool {
        true
    }
    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        mut children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        if children.len() != 2 {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                "Modal requires trigger and content children",
            ));
        }
        let body = children.pop().expect("body");
        let trigger = children.pop().expect("trigger");
        let dialog_name = ctx.accessibility.label.as_deref().unwrap_or("Modal");
        let header = Content::new(alloc_internal_id(), TextContent::heading(dialog_name));
        let footer = Content::new(
            alloc_internal_id(),
            StackContent::horizontal(0.0, Vec::new()),
        );
        let dialog = DialogContent::new(dialog_name, header, body, footer);
        let dialog_node = Content::new(alloc_internal_id(), dialog);
        let viewport =
            ModalViewportContent::new(vec![trigger, dialog_node]).with_accessible_name(dialog_name);
        Ok(wrap_with_a11y(id, viewport, ctx))
    }
    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if !update_a11y_wrapper(content, ctx) {
            return Ok(UpdateOutcome::NeedsRebuild);
        }
        let expected_name = ctx.accessibility.label.as_deref().unwrap_or("Modal");
        if let Some(viewport) = inner_ref::<ModalViewportContent>(content) {
            let actual_name = viewport
                .children()
                .get(1)
                .and_then(Content::component::<DialogContent>)
                .map(|d| d.semantics().name)
                .unwrap_or_default();
            if actual_name != expected_name {
                return Ok(UpdateOutcome::NeedsRebuild);
            }
            Ok(UpdateOutcome::Applied)
        } else {
            Ok(UpdateOutcome::NeedsRebuild)
        }
    }
}

// ---------------------------------------------------------------------------
// 9. Divider
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct DividerAdapter;
impl CatalogComponentAdapter for DividerAdapter {
    fn component_type(&self) -> &str {
        "Divider"
    }
    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        _children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let axis = match ctx.props.get("axis").and_then(DynamicValue::as_str) {
            Some("vertical") => Axis::Vertical,
            _ => Axis::Horizontal,
        };
        Ok(wrap_with_a11y(id, SeparatorContent::new(axis), ctx))
    }
    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if !update_a11y_wrapper(content, ctx) {
            return Ok(UpdateOutcome::NeedsRebuild);
        }
        let axis = match ctx.props.get("axis").and_then(DynamicValue::as_str) {
            Some("vertical") => Axis::Vertical,
            _ => Axis::Horizontal,
        };
        if let Some(sep) = inner_ref::<SeparatorContent>(content) {
            if sep.axis() != axis {
                return Ok(UpdateOutcome::NeedsRebuild);
            }
            Ok(UpdateOutcome::Applied)
        } else {
            Ok(UpdateOutcome::NeedsRebuild)
        }
    }
}

// ---------------------------------------------------------------------------
// 10. Button (@checks auto-disable, variant mapping, rejects NestedInteractive)
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct ButtonAdapter;
impl CatalogComponentAdapter for ButtonAdapter {
    fn component_type(&self) -> &str {
        "Button"
    }
    fn is_interactive(&self) -> bool {
        true
    }
    fn is_fixed_slot(&self) -> bool {
        true
    }
    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        mut children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let child = children.pop().ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                "Button requires one child",
            )
        })?;
        let variant = match ctx.props.get("variant").and_then(DynamicValue::as_str) {
            Some("primary") => ButtonVariant::Primary,
            Some("borderless") => ButtonVariant::Quiet,
            _ => ButtonVariant::Secondary,
        };
        let disabled = ctx.checks.iter().any(|c| !c.valid);
        let derived_name = ctx
            .accessibility
            .label
            .clone()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                inner_ref::<TextContent>(&child)
                    .map(|t| t.text().trim().to_owned())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| "Button".to_owned());
        let mut btn = Button::new(ButtonContents::Custom(Box::new(child)))
            .with_variant(variant)
            .with_disabled(disabled)
            .with_accessible_name(derived_name);
        if let Some(desc) = &ctx.accessibility.description {
            btn = btn.with_help(desc);
        }
        Ok(wrap_with_a11y(id, btn, ctx))
    }
    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if !update_a11y_wrapper(content, ctx) {
            return Ok(UpdateOutcome::NeedsRebuild);
        }
        let variant = match ctx.props.get("variant").and_then(DynamicValue::as_str) {
            Some("primary") => ButtonVariant::Primary,
            Some("borderless") => ButtonVariant::Quiet,
            _ => ButtonVariant::Secondary,
        };
        let disabled = ctx.checks.iter().any(|c| !c.valid);
        if let Some(btn) = inner_mut::<Button>(content) {
            btn.set_variant(variant);
            btn.set_disabled(disabled);
            if let Some(label) = &ctx.accessibility.label {
                btn.set_accessible_name(Some(label.clone()));
            }
            if let Some(desc) = &ctx.accessibility.description {
                btn.set_help(Some(desc.clone()));
            }
            Ok(UpdateOutcome::Applied)
        } else {
            Ok(UpdateOutcome::NeedsRebuild)
        }
    }
}

// ---------------------------------------------------------------------------
// 11. TextField (shortText / longText / number; obscured strictly rejected)
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct TextFieldAdapter;
impl CatalogComponentAdapter for TextFieldAdapter {
    fn component_type(&self) -> &str {
        "TextField"
    }
    fn is_interactive(&self) -> bool {
        true
    }
    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        _children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let variant = ctx
            .props
            .get("variant")
            .and_then(DynamicValue::as_str)
            .unwrap_or("shortText");
        let label = ctx
            .accessibility
            .label
            .as_deref()
            .or_else(|| ctx.props.get("label").and_then(DynamicValue::as_str))
            .unwrap_or("Field");
        match variant {
            "obscured" => Err(RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                "TextField variant 'obscured' is not supported without inline password masking (plaintext fallback forbidden)",
            )),
            "number" => {
                let initial = ctx
                    .props
                    .get("value")
                    .and_then(|v| match v {
                        DynamicValue::Number(n) if n.is_finite() => Some(*n),
                        DynamicValue::String(s) => {
                            s.trim().parse::<f64>().ok().filter(|n| n.is_finite())
                        }
                        _ => None,
                    })
                    .unwrap_or(0.0);
                let num = NumberFieldContent::new(
                    label,
                    initial,
                    -1e12,
                    1e12,
                    1.0,
                    DecimalNumberFormat {
                        suffix: String::new(),
                    },
                )
                .ok_or_else(|| {
                    RuntimeError::new(
                        RuntimeErrorKind::InvalidNodeSpec,
                        "failed to initialize NumberFieldContent",
                    )
                })?;
                Ok(wrap_checkable(id, num, ctx))
            }
            "longText" | "shortText" => {
                let value = ctx
                    .props
                    .get("value")
                    .and_then(DynamicValue::as_str)
                    .unwrap_or("");
                let mut field = if variant == "longText" {
                    TextFieldContent::multiline(label, value)
                } else {
                    TextFieldContent::new(label, value)
                };
                if let Some(ph) = ctx.props.get("placeholder").and_then(DynamicValue::as_str) {
                    field.set_placeholder(Some(ph.to_owned()));
                }
                if let Some(desc) = &ctx.accessibility.description {
                    field.set_help(desc.clone());
                }
                field.set_error(first_check_error(ctx));
                Ok(wrap_with_a11y(id, field, ctx))
            }
            other => Err(RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                format!("unsupported TextField variant '{other}'"),
            )),
        }
    }
    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if !update_a11y_wrapper(content, ctx) {
            return Ok(UpdateOutcome::NeedsRebuild);
        }
        let variant = ctx
            .props
            .get("variant")
            .and_then(DynamicValue::as_str)
            .unwrap_or("shortText");
        if variant == "obscured" {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                "TextField variant 'obscured' is not supported without inline password masking",
            ));
        }
        if let Some(field) = inner_mut::<TextFieldContent>(content) {
            let now_multiline = variant == "longText";
            if variant == "number" || field.is_multiline() != now_multiline {
                return Ok(UpdateOutcome::NeedsRebuild);
            }
            if let Some(label) = ctx
                .accessibility
                .label
                .as_deref()
                .or_else(|| ctx.props.get("label").and_then(DynamicValue::as_str))
            {
                field.set_label(label);
            }
            field.set_placeholder(
                ctx.props
                    .get("placeholder")
                    .and_then(DynamicValue::as_str)
                    .map(ToOwned::to_owned),
            );
            field.set_help(ctx.accessibility.description.clone().unwrap_or_default());
            field.set_error(first_check_error(ctx));
            Ok(UpdateOutcome::Applied)
        } else if let Some(num) = inner_mut::<NumberFieldContent>(content) {
            if variant != "number" {
                return Ok(UpdateOutcome::NeedsRebuild);
            }
            if let Some(v) = ctx
                .props
                .get("value")
                .and_then(DynamicValue::as_f64)
                .filter(|n| n.is_finite())
            {
                let _ = num.set_value(v);
            }
            Ok(UpdateOutcome::Applied)
        } else {
            Ok(UpdateOutcome::NeedsRebuild)
        }
    }
    fn text_edit_baseline(&self, content: &Content) -> Option<TextEditBaseline> {
        inner_ref::<TextFieldContent>(content).map(|f| f.input().external_baseline())
    }
    fn is_composing(&self, content: &Content) -> bool {
        inner_ref::<TextFieldContent>(content).is_some_and(|f| f.input().marked().is_some())
    }
    fn read_committed_input(&self, content: &Content) -> Option<DynamicValue> {
        if let Some(field) = inner_ref::<TextFieldContent>(content) {
            if field.input().marked().is_some() {
                return None;
            }
            return Some(DynamicValue::String(field.text().to_owned()));
        }
        inner_ref::<NumberFieldContent>(content).map(|n| DynamicValue::Number(n.value()))
    }
    fn apply_controlled_text(
        &self,
        content: &mut Content,
        draft: &mut DraftSyncState,
        generation: SurfaceGeneration,
        text: String,
    ) -> Option<RemoteTextOutcome> {
        let field = inner_mut::<TextFieldContent>(content)?;
        Some(draft.apply_remote_value(field, generation, text))
    }
    fn flush_controlled_text(
        &self,
        content: &mut Content,
        draft: &mut DraftSyncState,
        generation: SurfaceGeneration,
    ) -> Option<RemoteTextOutcome> {
        let field = inner_mut::<TextFieldContent>(content)?;
        draft.flush_pending(field, generation)
    }
    fn flush_cancelled_composition(
        &self,
        content: &mut Content,
        draft: &mut DraftSyncState,
        generation: SurfaceGeneration,
    ) -> Option<RemoteTextOutcome> {
        let field = inner_mut::<TextFieldContent>(content)?;
        draft.flush_after_composition_cancel(field, generation)
    }
    fn sync_editor_to_draft(
        &self,
        content: &Content,
        draft: &mut DraftSyncState,
    ) -> Option<String> {
        let field = inner_ref::<TextFieldContent>(content)?;
        draft.sync_from_editor(field, |_| Ok(())).ok().flatten()
    }
}

// ---------------------------------------------------------------------------
// 12. CheckBox
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct CheckBoxAdapter;
impl CatalogComponentAdapter for CheckBoxAdapter {
    fn component_type(&self) -> &str {
        "CheckBox"
    }
    fn is_interactive(&self) -> bool {
        true
    }
    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        _children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let label = ctx
            .accessibility
            .label
            .as_deref()
            .or_else(|| ctx.props.get("label").and_then(DynamicValue::as_str))
            .unwrap_or("CheckBox");
        let checked = ctx
            .props
            .get("value")
            .is_some_and(crate::functions::coerce_dynamic_boolean);
        let state = if checked {
            CheckState::Checked
        } else {
            CheckState::Unchecked
        };
        let mut cb = CheckboxContent::new(label, state);
        cb.set_error(ctx.checks.iter().any(|c| !c.valid));
        Ok(wrap_checkable(id, cb, ctx))
    }
    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if !update_a11y_wrapper(content, ctx) {
            return Ok(UpdateOutcome::NeedsRebuild);
        }
        let next_label = ctx
            .accessibility
            .label
            .as_deref()
            .or_else(|| ctx.props.get("label").and_then(DynamicValue::as_str))
            .unwrap_or("CheckBox");
        if let Some(cb) = inner_mut::<CheckboxContent>(content) {
            if cb.semantics().name != next_label {
                return Ok(UpdateOutcome::NeedsRebuild);
            }
            let checked = ctx
                .props
                .get("value")
                .is_some_and(crate::functions::coerce_dynamic_boolean);
            cb.set_checked(if checked {
                CheckState::Checked
            } else {
                CheckState::Unchecked
            });
            cb.set_error(ctx.checks.iter().any(|c| !c.valid));
            Ok(UpdateOutcome::Applied)
        } else {
            Ok(UpdateOutcome::NeedsRebuild)
        }
    }
    fn read_committed_input(&self, content: &Content) -> Option<DynamicValue> {
        let cb = inner_ref::<CheckboxContent>(content)?;
        Some(DynamicValue::Bool(
            cb.model().checked == CheckState::Checked,
        ))
    }
}

// ---------------------------------------------------------------------------
// 13. Slider
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct SliderAdapter;
impl CatalogComponentAdapter for SliderAdapter {
    fn component_type(&self) -> &str {
        "Slider"
    }
    fn is_interactive(&self) -> bool {
        true
    }
    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        _children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let min = ctx
            .props
            .get("min")
            .and_then(DynamicValue::as_f64)
            .unwrap_or(0.0);
        let max = ctx
            .props
            .get("max")
            .and_then(DynamicValue::as_f64)
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::InvalidNodeSpec,
                    "Slider requires numeric 'max'",
                )
            })?;
        let val = ctx
            .props
            .get("value")
            .and_then(DynamicValue::as_f64)
            .unwrap_or(min);
        let steps = ctx
            .props
            .get("steps")
            .and_then(DynamicValue::as_f64)
            .map(|s| s.max(1.0));
        let span = (max - min).max(1e-6);
        let step = match steps {
            Some(s) => (span / s).max(1e-6),
            None => 1.0_f64.min(span),
        };
        let model = Slider::new(val, min, max, step).ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                "invalid Slider bounds or step",
            )
        })?;
        let name = ctx
            .accessibility
            .label
            .as_deref()
            .or_else(|| ctx.props.get("label").and_then(DynamicValue::as_str))
            .unwrap_or("Slider");
        Ok(wrap_checkable(id, SliderContent::new(name, model), ctx))
    }
    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if !update_a11y_wrapper(content, ctx) {
            return Ok(UpdateOutcome::NeedsRebuild);
        }
        let min = ctx
            .props
            .get("min")
            .and_then(DynamicValue::as_f64)
            .unwrap_or(0.0);
        let max = ctx
            .props
            .get("max")
            .and_then(DynamicValue::as_f64)
            .ok_or_else(|| {
                RuntimeError::new(
                    RuntimeErrorKind::InvalidNodeSpec,
                    "Slider requires numeric 'max'",
                )
            })?;
        let steps = ctx
            .props
            .get("steps")
            .and_then(DynamicValue::as_f64)
            .map(|s| s.max(1.0));
        let span = (max - min).max(1e-6);
        let step = match steps {
            Some(s) => (span / s).max(1e-6),
            None => 1.0_f64.min(span),
        };
        if let Some(slider) = inner_mut::<SliderContent>(content) {
            let mut probe = slider.model();
            probe.disabled = false;
            let range = probe.range();
            let cur_min = *range.start();
            let cur_max = *range.end();
            probe.set(cur_min);
            probe.key(tekes_ui_controls::ControlKey::Right);
            let cur_step = probe.value() - cur_min;
            if (cur_min - min).abs() > 1e-9
                || (cur_max - max).abs() > 1e-9
                || (cur_step - step.min((max - min).max(0.0))).abs() > 1e-6
            {
                return Ok(UpdateOutcome::NeedsRebuild);
            }
            if let Some(val) = ctx.props.get("value").and_then(DynamicValue::as_f64) {
                slider.set_value(val);
            }
            if let Some(name) = ctx
                .accessibility
                .label
                .as_deref()
                .or_else(|| ctx.props.get("label").and_then(DynamicValue::as_str))
            {
                slider.set_name(name);
            }
            Ok(UpdateOutcome::Applied)
        } else {
            Ok(UpdateOutcome::NeedsRebuild)
        }
    }
    fn read_committed_input(&self, content: &Content) -> Option<DynamicValue> {
        inner_ref::<SliderContent>(content).map(|s| DynamicValue::Number(s.value()))
    }
}

// ---------------------------------------------------------------------------
// 14. ChoicePicker (mutuallyExclusive -> RadioGroupContent, multipleSelection -> CheckboxContent list;
//     visible group label, real SearchFieldContent when filterable, preserves hidden selections,
//     visible @checks error caption, dynamic options; v3 additionally offers wrapping chips)
// ---------------------------------------------------------------------------

mod chips;

#[derive(Debug)]
struct FilterableOptionSlot {
    label_lower: String,
    value: String,
    visible: bool,
    inner: Vec<Content>,
}

impl FilterableOptionSlot {
    fn checkbox(&self) -> Option<&CheckboxContent> {
        self.inner.first()?.component::<CheckboxContent>()
    }

    fn checkbox_mut(&mut self) -> Option<&mut CheckboxContent> {
        self.inner.first_mut()?.component_mut::<CheckboxContent>()
    }
}

impl Component for FilterableOptionSlot {
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Recursive
    }
    fn ignores_pointer_actions(&self) -> bool {
        true
    }
    fn active(&self) -> bool {
        self.visible && self.checkbox().is_some_and(Component::active)
    }
    fn semantic_hidden(&self) -> bool {
        !self.visible || self.checkbox().is_some_and(Component::semantic_hidden)
    }
    fn semantic_subtree_hidden(&self) -> bool {
        !self.visible
            || self
                .checkbox()
                .is_some_and(Component::semantic_subtree_hidden)
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        if !self.visible {
            return MeasuredChild::new(Size::new(0.0, 0.0));
        }
        self.inner
            .first_mut()
            .map(|c| c.measure(text, available))
            .unwrap_or_else(|| MeasuredChild::new(Size::new(0.0, 0.0)))
    }
    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        if !self.visible {
            return;
        }
        if let Some(c) = self.inner.first_mut() {
            c.arrange(text, frame, clip);
        }
    }
    fn children(&self) -> &[Content] {
        &self.inner
    }
    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.inner)
    }
    fn semantics(&self) -> ContentSemantics {
        self.checkbox()
            .map(Component::semantics)
            .unwrap_or_else(|| ContentSemantics::new(ContentRole::Checkbox, ""))
    }
}

#[derive(Debug)]
struct ChoicePickerWidget {
    label: String,
    multiple: bool,
    chips: bool,
    filterable: bool,
    options: Vec<(String, String)>,
    error_msg: Option<String>,
    selected_set: BTreeSet<String>,
    last_query: String,
    visible_radio_indices: Vec<usize>,
    /// Layout order inside `children`:
    /// - optional `label_node` (index 0)
    /// - optional `search_node` (when `filterable`)
    /// - option slots (multi) OR single `RadioGroupContent` slot (single)
    /// - optional `error_node` (when `error_msg.is_some()`)
    search_idx: Option<usize>,
    options_start: usize,
    options_count: usize,
    error_idx: usize,
    children: Vec<Content>,
}

impl ChoicePickerWidget {
    fn sync_from_controls(&mut self) {
        if self.chips {
            return;
        }
        if self.multiple {
            for slot in &self.children[self.options_start..self.options_start + self.options_count]
            {
                if let Some(opt_slot) = slot.component::<FilterableOptionSlot>()
                    && opt_slot.visible
                    && let Some(cb) = opt_slot.checkbox()
                {
                    if cb.model().checked == CheckState::Checked {
                        self.selected_set.insert(opt_slot.value.clone());
                    } else {
                        self.selected_set.remove(&opt_slot.value);
                    }
                }
            }
        } else if let Some(radio) = self
            .children
            .get(self.options_start)
            .and_then(Content::component::<RadioGroupContent>)
        {
            if let Some(vis_pos) = radio.model().selected
                && let Some(&orig_idx) = self.visible_radio_indices.get(vis_pos)
                && let Some((_, val)) = self.options.get(orig_idx)
            {
                self.selected_set.clear();
                self.selected_set.insert(val.clone());
            } else {
                // Only clear values that are currently visible; preserve hidden selection.
                for &orig_idx in &self.visible_radio_indices {
                    if let Some((_, val)) = self.options.get(orig_idx) {
                        self.selected_set.remove(val);
                    }
                }
            }
        }
    }

    fn apply_filter(&mut self, query: &str) {
        let q = query.trim().to_lowercase();
        if q == self.last_query {
            return;
        }
        // Snapshot any visible changes before changing visibility.
        self.sync_from_controls();
        self.last_query = q.clone();
        if self.chips {
            if let Some(flow) = self.children[self.options_start].component_mut::<chips::ChipFlow>()
            {
                flow.filter(&q);
            }
        } else if self.multiple {
            for slot in
                &mut self.children[self.options_start..self.options_start + self.options_count]
            {
                if let Some(opt_slot) = slot.component_mut::<FilterableOptionSlot>() {
                    opt_slot.visible = q.is_empty() || opt_slot.label_lower.contains(&q);
                }
            }
        } else {
            self.visible_radio_indices = self
                .options
                .iter()
                .enumerate()
                .filter_map(|(i, (lbl, _))| {
                    (q.is_empty() || lbl.to_lowercase().contains(&q)).then_some(i)
                })
                .collect();
            let labels: Vec<String> = self
                .visible_radio_indices
                .iter()
                .map(|&i| self.options[i].0.clone())
                .collect();
            let selected_pos = self.visible_radio_indices.iter().position(|&orig_idx| {
                self.options
                    .get(orig_idx)
                    .is_some_and(|(_, v)| self.selected_set.contains(v))
            });
            let mut radio = RadioGroupContent::new(&self.label, labels);
            let _ = radio.set_selected(selected_pos);
            if let Some(slot) = self.children.get_mut(self.options_start) {
                *slot = Content::new(alloc_internal_id(), radio);
            }
        }
    }

    fn sync_search_query(&mut self) {
        let Some(sidx) = self.search_idx else {
            return;
        };
        let query = self
            .children
            .get(sidx)
            .and_then(Content::component::<SearchFieldContent>)
            .map(|sf| sf.query().to_owned());
        if let Some(q) = query {
            self.apply_filter(&q);
        }
    }

    fn selected_values(&self) -> Vec<DynamicValue> {
        if self.chips {
            return self.children[self.options_start]
                .component::<chips::ChipFlow>()
                .map(chips::ChipFlow::selected_values)
                .unwrap_or_default();
        }
        let mut out = Vec::new();
        if self.multiple {
            let mut seen = BTreeSet::new();
            for slot in &self.children[self.options_start..self.options_start + self.options_count]
            {
                if let Some(opt_slot) = slot.component::<FilterableOptionSlot>() {
                    let is_selected = if opt_slot.visible {
                        opt_slot
                            .checkbox()
                            .is_some_and(|cb| cb.model().checked == CheckState::Checked)
                    } else {
                        self.selected_set.contains(&opt_slot.value)
                    };
                    if is_selected && seen.insert(opt_slot.value.clone()) {
                        out.push(DynamicValue::String(opt_slot.value.clone()));
                    }
                }
            }
        } else if let Some(radio) = self
            .children
            .get(self.options_start)
            .and_then(Content::component::<RadioGroupContent>)
        {
            if let Some(vis_pos) = radio.model().selected
                && let Some(&orig_idx) = self.visible_radio_indices.get(vis_pos)
                && let Some((_, val)) = self.options.get(orig_idx)
            {
                out.push(DynamicValue::String(val.clone()));
            } else {
                // Hidden selection preserved while filtered out.
                for val in &self.selected_set {
                    let is_visible = self
                        .visible_radio_indices
                        .iter()
                        .any(|&i| self.options.get(i).is_some_and(|(_, v)| v == val));
                    if !is_visible {
                        out.push(DynamicValue::String(val.clone()));
                        break;
                    }
                }
            }
        }
        out
    }

    fn apply_selected(&mut self, selected: &[String]) {
        self.selected_set = selected.iter().cloned().collect();
        if self.multiple {
            for slot in
                &mut self.children[self.options_start..self.options_start + self.options_count]
            {
                if let Some(opt_slot) = slot.component_mut::<FilterableOptionSlot>() {
                    let checked = if self.selected_set.contains(&opt_slot.value) {
                        CheckState::Checked
                    } else {
                        CheckState::Unchecked
                    };
                    if let Some(cb) = opt_slot.checkbox_mut() {
                        cb.set_checked(checked);
                    }
                }
            }
        } else if let Some(radio) = self
            .children
            .get_mut(self.options_start)
            .and_then(Content::component_mut::<RadioGroupContent>)
        {
            let vis_pos = self.visible_radio_indices.iter().position(|&orig_idx| {
                self.options
                    .get(orig_idx)
                    .is_some_and(|(_, v)| self.selected_set.contains(v))
            });
            let _ = radio.set_selected(vis_pos);
        }
    }
}

impl Component for ChoicePickerWidget {
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Recursive
    }
    fn ignores_pointer_actions(&self) -> bool {
        true
    }
    fn interactive(&self) -> bool {
        false
    }
    fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        if self.chips {
            // Search and chip events have distinct focus owners.
            self.sync_search_query();
            return ContentResponse::default();
        }
        let mut changed = false;
        if let Some(sidx) = self.search_idx
            && let Some(sf) = self.children.get_mut(sidx)
        {
            let r = sf
                .component_mut::<SearchFieldContent>()
                .map(|s| s.event(event));
            if let Some(resp) = r
                && resp.changed
            {
                changed = true;
            }
        }
        self.sync_search_query();
        self.sync_from_controls();
        ContentResponse::consumed(changed)
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.sync_search_query();
        let mut h = 0.0_f32;
        let gap = Spacing::Micro.value();
        let mut first = true;
        for (idx, ch) in self.children.iter_mut().enumerate() {
            let is_hidden_opt = self.multiple
                && idx >= self.options_start
                && idx < self.options_start + self.options_count
                && ch
                    .component::<FilterableOptionSlot>()
                    .is_some_and(|s| !s.visible);
            if is_hidden_opt || (self.error_idx == idx && self.error_msg.is_none()) {
                continue;
            }
            if !first {
                h += gap;
            }
            first = false;
            h += ch.measure(text, available).size.height;
        }
        MeasuredChild::new(Size::new(available.width, h.max(24.0)))
    }
    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.sync_search_query();
        let mut y = frame.min_y();
        let gap = Spacing::Micro.value();
        for (idx, ch) in self.children.iter_mut().enumerate() {
            let is_hidden_opt = self.multiple
                && idx >= self.options_start
                && idx < self.options_start + self.options_count
                && ch
                    .component::<FilterableOptionSlot>()
                    .is_some_and(|s| !s.visible);
            if is_hidden_opt || (self.error_idx == idx && self.error_msg.is_none()) {
                continue;
            }
            let sz = ch.measure(text, frame.size).size;
            ch.arrange(
                text,
                Rect::new(frame.min_x(), y, frame.size.width, sz.height),
                clip,
            );
            y += sz.height + gap;
        }
    }
    fn children(&self) -> &[Content] {
        &self.children
    }
    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.children)
    }
    fn semantics(&self) -> ContentSemantics {
        let mut sem = ContentSemantics::new(ContentRole::Group, &self.label);
        if let Some(err) = &self.error_msg {
            sem.invalid = true;
            sem.description = Some(err.clone());
        }
        sem
    }
}

fn parse_choice_options(ctx: &BuildContext<'_>) -> Vec<(String, String)> {
    let options = ctx
        .props
        .get("options")
        .and_then(DynamicValue::as_array)
        .unwrap_or(&[]);
    let mut out = Vec::with_capacity(options.len());
    for opt in options {
        if let Some(obj) = opt.as_object() {
            let lbl = obj
                .get("label")
                .and_then(DynamicValue::as_str)
                .unwrap_or("")
                .to_owned();
            let val = obj
                .get("value")
                .and_then(DynamicValue::as_str)
                .unwrap_or("")
                .to_owned();
            out.push((lbl, val));
        }
    }
    out
}

#[derive(Debug)]
struct ChoicePickerAdapter(CoreVersion);
impl CatalogComponentAdapter for ChoicePickerAdapter {
    fn component_type(&self) -> &str {
        "ChoicePicker"
    }
    fn is_interactive(&self) -> bool {
        true
    }
    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        _children: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        let display = ctx
            .props
            .get("displayStyle")
            .and_then(DynamicValue::as_str)
            .unwrap_or("checkbox");
        let chips = display == "chips";
        if chips && self.0 != CoreVersion::V3 {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                "ChoicePicker displayStyle 'chips' requires basic-core-v3",
            ));
        }
        let variant = ctx
            .props
            .get("variant")
            .and_then(DynamicValue::as_str)
            .unwrap_or("mutuallyExclusive");
        let multiple = variant == "multipleSelection";
        let filterable = ctx
            .props
            .get("filterable")
            .and_then(DynamicValue::as_bool)
            .unwrap_or(false);
        let label = ctx
            .accessibility
            .label
            .as_deref()
            .or_else(|| ctx.props.get("label").and_then(DynamicValue::as_str))
            .unwrap_or("Options")
            .to_owned();
        let options = parse_choice_options(ctx);
        let error_msg = first_check_error(ctx);
        let selected: Vec<String> = ctx
            .props
            .get("value")
            .and_then(DynamicValue::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(DynamicValue::as_str)
                    .map(ToOwned::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let selected_set: BTreeSet<String> = selected.iter().cloned().collect();

        let mut children = Vec::new();
        children.push(Content::new(
            alloc_internal_id(),
            TextContent::label(&label),
        ));

        let search_idx = if filterable {
            let mut sf = SearchFieldContent::new(format!("{label} 筛选"), "");
            sf.set_placeholder(Some("筛选选项…".to_owned()));
            let idx = children.len();
            children.push(Content::new(alloc_internal_id(), sf));
            Some(idx)
        } else {
            None
        };

        let options_start = children.len();
        let (options_count, visible_radio_indices) = if chips {
            children.push(Content::new(
                alloc_internal_id(),
                chips::ChipFlow::new(&label, multiple, &options, &selected),
            ));
            (1, Vec::new())
        } else if multiple {
            for (lbl, val) in &options {
                let st = if selected_set.contains(val) {
                    CheckState::Checked
                } else {
                    CheckState::Unchecked
                };
                let cb = Content::new(alloc_internal_id(), CheckboxContent::new(lbl, st));
                children.push(Content::new(
                    alloc_internal_id(),
                    FilterableOptionSlot {
                        label_lower: lbl.to_lowercase(),
                        value: val.clone(),
                        visible: true,
                        inner: vec![cb],
                    },
                ));
            }
            (options.len(), Vec::new())
        } else {
            let vis: Vec<usize> = (0..options.len()).collect();
            let opt_labels: Vec<String> = options.iter().map(|(l, _)| l.clone()).collect();
            let mut radio = RadioGroupContent::new(&label, opt_labels);
            if let Some(first) = selected.first()
                && let Some(idx) = options.iter().position(|(_, v)| v == first)
            {
                let _ = radio.set_selected(Some(idx));
            }
            children.push(Content::new(alloc_internal_id(), radio));
            (1, vis)
        };

        let error_idx = children.len();
        children.push(
            Content::new(
                alloc_internal_id(),
                chips::ValidationCaption(TextContent::caption(
                    error_msg.as_deref().unwrap_or_default(),
                )),
            )
            .with_error_foreground(),
        );

        let widget = ChoicePickerWidget {
            label,
            multiple,
            chips,
            filterable,
            options,
            error_msg,
            selected_set,
            last_query: String::new(),
            visible_radio_indices,
            search_idx,
            options_start,
            options_count,
            error_idx,
            children,
        };
        Ok(wrap_with_a11y(id, widget, ctx))
    }
    fn update(
        &self,
        ctx: &BuildContext<'_>,
        content: &mut Content,
    ) -> Result<UpdateOutcome, RuntimeError> {
        if !update_a11y_wrapper(content, ctx) {
            return Ok(UpdateOutcome::NeedsRebuild);
        }
        let display = ctx
            .props
            .get("displayStyle")
            .and_then(DynamicValue::as_str)
            .unwrap_or("checkbox");
        let chips = display == "chips";
        if chips && self.0 != CoreVersion::V3 {
            return Err(RuntimeError::new(
                RuntimeErrorKind::InvalidNodeSpec,
                "ChoicePicker displayStyle 'chips' requires basic-core-v3",
            ));
        }
        let variant = ctx
            .props
            .get("variant")
            .and_then(DynamicValue::as_str)
            .unwrap_or("mutuallyExclusive");
        let multiple = variant == "multipleSelection";
        let filterable = ctx
            .props
            .get("filterable")
            .and_then(DynamicValue::as_bool)
            .unwrap_or(false);
        let label = ctx
            .accessibility
            .label
            .as_deref()
            .or_else(|| ctx.props.get("label").and_then(DynamicValue::as_str))
            .unwrap_or("Options");
        let options = parse_choice_options(ctx);
        let error_msg = first_check_error(ctx);
        let selected: Vec<String> = ctx
            .props
            .get("value")
            .and_then(DynamicValue::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(DynamicValue::as_str)
                    .map(ToOwned::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        if let Some(widget) = inner_mut::<ChoicePickerWidget>(content) {
            if widget.label != label
                || widget.multiple != multiple
                || widget.filterable != filterable
                || widget.chips != chips
            {
                return Ok(UpdateOutcome::NeedsRebuild);
            }
            if chips {
                let Some(flow) =
                    widget.children[widget.options_start].component_mut::<chips::ChipFlow>()
                else {
                    return Ok(UpdateOutcome::NeedsRebuild);
                };
                if widget.options != options {
                    flow.replace_options(&options, &widget.last_query, &selected);
                    widget.options = options;
                } else {
                    flow.apply_selected(&selected);
                }
            } else {
                if widget.options != options {
                    return Ok(UpdateOutcome::NeedsRebuild);
                }
                widget.apply_selected(&selected);
            }
            if widget.error_msg != error_msg {
                let Some(caption) =
                    widget.children[widget.error_idx].component_mut::<chips::ValidationCaption>()
                else {
                    return Ok(UpdateOutcome::NeedsRebuild);
                };
                caption.0.set_text(error_msg.as_deref().unwrap_or_default());
                widget.error_msg = error_msg;
            }
            Ok(UpdateOutcome::Applied)
        } else {
            Ok(UpdateOutcome::NeedsRebuild)
        }
    }
    fn read_committed_input(&self, content: &Content) -> Option<DynamicValue> {
        inner_ref::<ChoicePickerWidget>(content).map(|w| DynamicValue::Array(w.selected_values()))
    }
}
