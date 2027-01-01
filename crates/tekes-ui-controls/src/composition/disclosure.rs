//! Controlled composition over the original Disclosure model/runtime/reveal.
use super::*;
use crate::{
    extended::Disclosure,
    layout_view::{DisclosureHeaderStyle, DisclosureView},
};
use std::sync::atomic::{AtomicU64, Ordering};
use tekes_ui_scene::ImageQuad;

static NEXT_INTENT: AtomicU64 = AtomicU64::new(1);
/// Owned event-time request. Unique generations distinguish callbacks even
/// across replacement mounts. Only the latest request at its confirmed revision
/// can be settled; this is unrelated to consumer persistence/session identities.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisclosureIntent {
    expanded: bool,
    generation: u64,
    revision: u64,
}
impl DisclosureIntent {
    pub fn expanded(&self) -> bool {
        self.expanded
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
}

#[derive(Debug)]
struct Trigger {
    model: Disclosure,
    view: DisclosureView,
    title: Vec<Content>,
    name: String,
    rtl: bool,
    size: Size,
    pending: Option<DisclosureIntent>,
    last_intent: Option<DisclosureIntent>,
    revision: u64,
    image: Option<IconImage>,
    icon_error: Option<IconRenderError>,
    window_active: bool,
    input_arranged: bool,
    trigger_focusable: bool,
    preserve_activation_focus: bool,
    header_style: DisclosureHeaderStyle,
}
impl Trigger {
    fn request(&mut self, activated: bool) -> ContentResponse {
        self.last_intent = activated.then(|| DisclosureIntent {
            expanded: !self.model.open,
            generation: NEXT_INTENT
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
                .expect("Disclosure intent generation exhausted"),
            revision: self.revision,
        });
        if activated {
            self.pending = self.last_intent.clone();
        }
        ContentResponse {
            consumed: activated,
            changed: activated,
            activated,
            ..Default::default()
        }
    }
    fn revoke(&mut self) {
        self.revision = self
            .revision
            .checked_add(1)
            .expect("Disclosure revision exhausted");
        self.pending = None;
        self.last_intent = None;
    }
    fn title_measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> Size {
        let m = DisclosureView::content_insets(&mut TextAdapter(text));
        let width = match self.header_style {
            DisclosureHeaderStyle::SettingsSectionHeader => {
                let side = 12.0 * m.scale;
                let gap = proposal::metric("spacing", "space-snug").unwrap_or(6.0) * m.scale;
                (available.width - side - gap).max(0.)
            }
            DisclosureHeaderStyle::NavigationSectionHeader => {
                (available.width - m.section_inset - m.trailing_slot_width).max(0.)
            }
            DisclosureHeaderStyle::SectionHeader
            | DisclosureHeaderStyle::GroupRow
            | DisclosureHeaderStyle::NavigationGroupHeader => {
                (available.width - m.section_inset * 2.).max(0.)
            }
            DisclosureHeaderStyle::Default => {
                (available.width - m.inset * 2. - m.icon_side - m.icon_gap).max(0.)
            }
        };
        self.size = self.title[0]
            .measure_intrinsic(text, Size::new(width, available.height))
            .size;
        let min_h = match self.header_style {
            DisclosureHeaderStyle::GroupRow | DisclosureHeaderStyle::NavigationGroupHeader => {
                m.group_row_height
            }
            DisclosureHeaderStyle::SectionHeader
            | DisclosureHeaderStyle::NavigationSectionHeader => m.section_row_height,
            DisclosureHeaderStyle::Default | DisclosureHeaderStyle::SettingsSectionHeader => {
                m.row_height
            }
        };
        let v_pad = match self.header_style {
            DisclosureHeaderStyle::Default => m.icon_gap * 2.,
            DisclosureHeaderStyle::SettingsSectionHeader => {
                tekes_ui_tokens::Spacing::Tight.value() * 2.
            }
            DisclosureHeaderStyle::GroupRow | DisclosureHeaderStyle::NavigationGroupHeader => {
                tekes_ui_tokens::Spacing::Tight.value() * 2.
            }
            // Keep SectionHeader at exact 24pt even at 110% text scale (17.6 + 4 = 21.6 <= 24).
            DisclosureHeaderStyle::SectionHeader
            | DisclosureHeaderStyle::NavigationSectionHeader => {
                tekes_ui_tokens::Spacing::Micro.value() * 2.
            }
        };
        Size::new(available.width, min_h.max(self.size.height + v_pad))
    }
}
impl Component for Trigger {
    fn rectangular_input_geometry(&self) -> bool {
        self.input_arranged
    }
    fn validate(&self) -> Result<(), CompositionError> {
        if self.title.len() != 1 {
            return Err(CompositionError::InvalidSlotCount);
        }
        if self.name.trim().is_empty() {
            return Err(CompositionError::EmptyAccessibleName);
        }
        validate_title(&self.title[0])
    }
    fn children(&self) -> &[Content] {
        &self.title
    }
    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.title)
    }
    fn fixed_slots(&self) -> bool {
        true
    }
    fn paints_children(&self) -> bool {
        true
    }
    fn requires_icon_services(&self) -> bool {
        matches!(
            self.header_style,
            DisclosureHeaderStyle::Default | DisclosureHeaderStyle::NavigationSectionHeader
        )
    }
    fn icon_error(&self) -> Option<IconRenderError> {
        self.icon_error
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.input_arranged = false;
        self.icon_error = None;
        MeasuredChild::new(self.title_measure(text, available))
    }
    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.title_measure(text, frame.size);
        let (title, _) = DisclosureView::content_frames(
            &mut TextAdapter(text),
            self.size,
            frame,
            self.rtl,
            self.header_style,
        );
        self.title[0].arrange(text, title, title.intersection(&clip).unwrap_or_default());
        // The original reducer uses this Host rectangular allocation/clip.
        // This is ordinary input geometry, not curved or prepared capability.
        self.input_arranged = frame.intersection(&clip).is_some();
    }
    fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        theme: ContentTheme,
    ) {
        self.icon_error = None;
        self.view
            .set_surface(theme.surface())
            .expect("validated Disclosure Surface");
        let layout = self.view.render_content(
            scene,
            &mut TextAdapter(text),
            &self.model,
            self.size,
            frame,
            clip,
            theme.palette,
            self.rtl,
            self.header_style,
        );
        let (ink, icon_ink) =
            self.view
                .content_inks_for_style(theme.palette, theme.surface(), self.header_style);
        self.title[0].arrange(
            text,
            layout.content,
            layout.content.intersection(&clip).unwrap_or_default(),
        );
        self.title[0].paint(
            scene,
            text,
            ContentTheme {
                foreground: Some(ink),
                icon_foreground: Some(icon_ink),
                ..theme
            },
        );
        if matches!(
            self.header_style,
            DisclosureHeaderStyle::GroupRow | DisclosureHeaderStyle::NavigationGroupHeader
        ) {
            self.image = None;
            return;
        }
        if self.header_style == DisclosureHeaderStyle::NavigationSectionHeader {
            let backing = text.backing_scale();
            if let Some(service) = text.icon_renderer()
                && let Some(visible) = layout.visible
            {
                let chevron_rect = self.view.icon_frame();
                let chevron_ink = if self.view.is_hovered() {
                    icon_ink
                } else {
                    theme.palette.color("tertiary-text").unwrap_or(icon_ink)
                };
                struct TrailingChevron<'a> {
                    service: &'a mut dyn crate::layout_view::IconRenderer,
                    image: &'a mut Option<IconImage>,
                    backing: f32,
                }
                impl crate::layout_view::IconRenderer for TrailingChevron<'_> {
                    fn draw_icon(
                        &mut self,
                        scene: &mut Scene,
                        name: &str,
                        frame: Rect,
                        tint: Rgba,
                    ) {
                        if let Ok(image) =
                            self.service
                                .prepare_icon(name, frame.size.width, self.backing, tint)
                        {
                            scene.push_image(ImageQuad {
                                rect: frame,
                                image: image.id(),
                                opacity: 1.,
                            });
                            *self.image = Some(image);
                        }
                    }
                }
                self.view.render_inline_indicator(
                    scene,
                    &mut TrailingChevron {
                        service,
                        image: &mut self.image,
                        backing,
                    },
                    &self.model,
                    self.rtl,
                    chevron_rect,
                    visible,
                    (theme.palette, chevron_ink),
                );
            } else {
                self.image = None;
            }
            return;
        }
        if self.header_style == DisclosureHeaderStyle::SettingsSectionHeader {
            let backing = text.backing_scale();
            if let Some(service) = text.icon_renderer()
                && let Some(visible) = layout.visible
            {
                let chevron_rect = self.view.icon_frame();
                struct SettingsChevron<'a> {
                    service: &'a mut dyn crate::layout_view::IconRenderer,
                    image: &'a mut Option<IconImage>,
                    backing: f32,
                }
                impl crate::layout_view::IconRenderer for SettingsChevron<'_> {
                    fn draw_icon(
                        &mut self,
                        scene: &mut Scene,
                        name: &str,
                        frame: Rect,
                        tint: Rgba,
                    ) {
                        if let Ok(image) =
                            self.service
                                .prepare_icon(name, frame.size.width, self.backing, tint)
                        {
                            scene.push_image(ImageQuad {
                                rect: frame,
                                image: image.id(),
                                opacity: 1.,
                            });
                            *self.image = Some(image);
                        }
                    }
                }
                self.view.render_inline_indicator(
                    scene,
                    &mut SettingsChevron {
                        service,
                        image: &mut self.image,
                        backing,
                    },
                    &self.model,
                    self.rtl,
                    chevron_rect,
                    visible,
                    (theme.palette, icon_ink),
                );
            } else {
                self.image = None;
            }
            return;
        }
        if self.header_style == DisclosureHeaderStyle::SectionHeader {
            let backing = text.backing_scale();
            if (self.view.is_hovered() || !self.model.open)
                && let Some(service) = text.icon_renderer()
                && let Some(visible) = layout.visible
            {
                let side = 12.0;
                let gap = proposal::metric("spacing", "space-snug").unwrap_or(6.0);
                let natural_w = self.size.width.min(layout.content.size.width);
                let chevron_x = if self.rtl {
                    (layout.content.min_x() - gap - side).max(frame.min_x())
                } else {
                    (layout.content.min_x() + natural_w + gap).min(frame.max_x() - side)
                };
                let chevron_rect = Rect::new(
                    chevron_x,
                    layout.content.center().y - side * 0.5,
                    side,
                    side,
                );
                struct OptionalChevron<'a> {
                    service: &'a mut dyn crate::layout_view::IconRenderer,
                    image: &'a mut Option<IconImage>,
                    backing: f32,
                }
                impl crate::layout_view::IconRenderer for OptionalChevron<'_> {
                    fn draw_icon(
                        &mut self,
                        scene: &mut Scene,
                        name: &str,
                        frame: Rect,
                        tint: Rgba,
                    ) {
                        if let Ok(image) =
                            self.service
                                .prepare_icon(name, frame.size.width, self.backing, tint)
                        {
                            scene.push_image(ImageQuad {
                                rect: frame,
                                image: image.id(),
                                opacity: 1.,
                            });
                            *self.image = Some(image);
                        }
                    }
                }
                self.view.render_inline_indicator(
                    scene,
                    &mut OptionalChevron {
                        service,
                        image: &mut self.image,
                        backing,
                    },
                    &self.model,
                    self.rtl,
                    chevron_rect,
                    visible,
                    (theme.palette, icon_ink),
                );
            } else {
                self.image = None;
            }
            return;
        }
        let backing = text.backing_scale();
        let Some(service) = text.icon_renderer() else {
            self.icon_error = Some(IconRenderError::UnsupportedRenderer);
            self.image = None;
            return;
        };
        struct Prepared<'a> {
            service: &'a mut dyn crate::layout_view::IconRenderer,
            image: &'a mut Option<IconImage>,
            error: &'a mut Option<IconRenderError>,
            backing: f32,
        }
        impl crate::layout_view::IconRenderer for Prepared<'_> {
            fn draw_icon(&mut self, scene: &mut Scene, name: &str, frame: Rect, tint: Rgba) {
                match self
                    .service
                    .prepare_icon(name, frame.size.width, self.backing, tint)
                {
                    Ok(image) => {
                        scene.push_image(ImageQuad {
                            rect: frame,
                            image: image.id(),
                            opacity: 1.,
                        });
                        *self.image = Some(image);
                    }
                    Err(e) => {
                        *self.image = None;
                        *self.error = Some(e);
                    }
                }
            }
        }
        self.view.render_content_indicator(
            scene,
            &mut Prepared {
                service,
                image: &mut self.image,
                error: &mut self.icon_error,
                backing,
            },
            &self.model,
            self.rtl,
            clip,
            (theme.palette, icon_ink),
        );
    }
    fn window_active_changed(&mut self, active: bool) {
        self.window_active = active;
        self.view.set_window_active(active);
        if !active {
            self.input_arranged = false;
            self.revoke();
        }
    }
    fn focus_decoration_above_siblings(&self) -> bool {
        self.view.focus_decoration_above_siblings(&self.model)
    }
    fn focusable(&self) -> bool {
        self.trigger_focusable && !self.model.disabled && self.window_active
    }
    fn preserves_activation_focus(&self) -> bool {
        self.preserve_activation_focus || !self.trigger_focusable
    }
    fn set_focus(&mut self, focused: bool, visible: bool) {
        if focused {
            self.view.focus(visible);
        } else {
            self.view.blur();
        }
    }
    fn semantics(&self) -> ContentSemantics {
        let mut s = ContentSemantics::new(ContentRole::Button, self.name.clone());
        s.disabled = self.model.disabled;
        s.expanded = Some(self.model.open);
        s
    }
    fn action_payload(&self, kind: ContentActionKind) -> Option<ContentActionPayload> {
        (kind == ContentActionKind::Activate)
            .then(|| self.last_intent.clone())
            .flatten()
            .map(ContentActionPayload::DisclosureExpansion)
    }
    fn accessibility_action(
        &mut self,
        part: Option<usize>,
        action: &AccessibilityAction,
    ) -> ContentResponse {
        self.last_intent = None;
        if part.is_some() {
            return ContentResponse::default();
        }
        match action {
            AccessibilityAction::Press => {
                let a = self.view.request_activate(&self.model);
                self.request(a)
            }
            AccessibilityAction::Focus if self.focusable() => {
                self.view.focus(true);
                ContentResponse::consumed(true)
            }
            _ => ContentResponse::default(),
        }
    }
    fn key_event(&mut self, key: &ContentKeyEvent) -> ContentResponse {
        if key.down && key.repeat && matches!(key.key, Some(ControlKey::Enter | ControlKey::Space))
        {
            self.last_intent = None;
            return ContentResponse::consumed(false);
        }
        key.key
            .map(|key_code| {
                self.event(&ContentEvent::Key {
                    key: key_code,
                    down: key.down,
                })
            })
            .unwrap_or_default()
    }
    fn event(&mut self, event: &ContentEvent) -> ContentResponse {
        self.last_intent = None;
        match event {
            ContentEvent::PointerMove(p) => {
                self.view.pointer_move(*p);
                ContentResponse::consumed(true)
            }
            ContentEvent::PointerDown(p) => {
                let a = self.view.request_pointer_down(*p, &self.model);
                ContentResponse {
                    consumed: a,
                    changed: a,
                    capture_pointer: a,
                    ..Default::default()
                }
            }
            ContentEvent::PointerUp(p) => {
                let a = self.view.request_pointer_up(*p, &self.model);
                self.request(a)
            }
            ContentEvent::Key { key, down } => {
                let e = self.view.request_key_event(*key, *down, &self.model);
                let mut r = self.request(e.changed);
                r.consumed = e.consumed;
                r
            }
            ContentEvent::TextCommand(
                TextEditCommand::InsertNewline | TextEditCommand::InsertLineBreak,
            ) => {
                let e = self
                    .view
                    .request_key_event(ControlKey::Enter, true, &self.model);
                self.request(e.changed)
            }
            ContentEvent::Cancel => {
                let changed = self.view.request_cancel();
                self.revoke();
                ContentResponse::consumed(changed)
            }
            _ => ContentResponse::default(),
        }
    }
    fn lifecycle(&mut self, event: Lifecycle) {
        if event == Lifecycle::Unmounted {
            self.input_arranged = false;
            self.revoke();
            self.view.cancel();
            self.image = None;
        }
    }
}

/// One passive trigger title and an independently mounted body. The explicit
/// trigger ID is the sole action/focus/AX owner; the container itself is a Group.
/// Expansion is confirmed, never optimistically toggled by input delivery.
#[derive(Debug)]
pub struct DisclosureContent {
    children: Vec<Content>,
    header_height: f32,
    body_height: f32,
    body_layout: crate::layout_view::DisclosureBodyLayout,
    arranged_children: Option<[(ComponentId, u64); 2]>,
    arranged_body_clip: HostRevealVerticalClip,
}
impl DisclosureContent {
    pub fn new(trigger: ComponentId, title: Content, body: Content, expanded: bool) -> Self {
        fn name(c: &Content) -> String {
            let own = c.component.semantics().name;
            if own.trim().is_empty() {
                c.component
                    .children()
                    .iter()
                    .map(name)
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ")
            } else {
                own
            }
        }
        let name = name(&title);
        let mut this = Self {
            children: vec![
                Content::new(
                    trigger,
                    Trigger {
                        model: Disclosure {
                            open: expanded,
                            disabled: false,
                        },
                        view: DisclosureView::default(),
                        title: vec![title],
                        name,
                        rtl: false,
                        size: Size::default(),
                        pending: None,
                        last_intent: None,
                        revision: 0,
                        image: None,
                        icon_error: None,
                        window_active: true,
                        input_arranged: false,
                        trigger_focusable: true,
                        preserve_activation_focus: false,
                        header_style: DisclosureHeaderStyle::Default,
                    },
                ),
                body,
            ],
            header_height: 0.,
            body_height: 0.,
            body_layout: Default::default(),
            arranged_children: None,
            arranged_body_clip: HostRevealVerticalClip {
                top: 0.,
                bottom: 0.,
            },
        };
        this.sync_body();
        this
    }
    /// Configure whether the sole trigger participates in explicit focus,
    /// accessibility Focus and Tab traversal. Defaults to true. False preserves
    /// the current input owner during Pointer/AX Press without disabling actions.
    pub fn with_trigger_focusable(mut self, focusable: bool) -> Self {
        self.trigger_mut().trigger_focusable = focusable;
        self
    }
    /// Keep the trigger keyboard/AX-focusable while preserving the current text
    /// input focus on pointer clicks and AX Press activations.
    pub fn with_preserve_activation_focus(mut self, preserve: bool) -> Self {
        self.trigger_mut().preserve_activation_focus = preserve;
        self
    }
    /// Settings-detail collapsible heading: title aligns flush with peer section
    /// headings (`0pt` leading inset) and an always-visible chevron follows right
    /// after the title text. Headless-safe without icon services; paints the
    /// standard chevron when an `IconRenderer` is attached.
    pub fn with_settings_section_header_layout(mut self) -> Self {
        self.trigger_mut().header_style = DisclosureHeaderStyle::SettingsSectionHeader;
        self
    }
    /// Use a plain section heading: transparent at rest with no hover fill slab,
    /// `space-relaxed` (12pt) horizontal insets matching list items, secondary→primary
    /// hover ink, and an optional trailing chevron on hover or when collapsed.
    pub fn with_section_header_layout(mut self) -> Self {
        self.trigger_mut().header_style = DisclosureHeaderStyle::SectionHeader;
        self
    }

    /// Opt-in navigation section header: `24pt` transparent row with an
    /// always-visible `12pt` trailing chevron locked to `R_center = W - 22pt`
    /// and a reserved `28pt` trailing slot. Requires icon services.
    pub fn with_navigation_section_header_layout(mut self) -> Self {
        self.trigger_mut().header_style = DisclosureHeaderStyle::NavigationSectionHeader;
        self
    }
    /// Use a collapsible group row: 28pt height matching navigation list rows,
    /// `space-nav-row-inset` (8pt) horizontal insets, transparent rest with `radius-row`
    /// hover wash, and no automatic disclosure chevron (so the title slot can own
    /// an open/closed folder icon).
    pub fn with_group_row_layout(mut self) -> Self {
        self.trigger_mut().header_style = DisclosureHeaderStyle::GroupRow;
        self
    }
    /// Navigation group/project header row: `28pt` height matching navigation list
    /// rows, `space-nav-row-inset` (8pt) horizontal insets, no automatic disclosure
    /// chevron, and strictly transparent at both rest and hover (no hover fill slab).
    /// Trailing action buttons retain their own independent hover feedback.
    pub fn with_navigation_group_header_layout(mut self) -> Self {
        self.trigger_mut().header_style = DisclosureHeaderStyle::NavigationGroupHeader;
        self
    }
    fn trigger(&self) -> &Trigger {
        self.children[0]
            .component::<Trigger>()
            .expect("fixed Disclosure trigger")
    }
    fn trigger_mut(&mut self) -> &mut Trigger {
        self.children[0]
            .component_mut::<Trigger>()
            .expect("fixed Disclosure trigger")
    }
    fn sync_body(&mut self) {
        let open = self.expanded();
        self.children[1].set_composition_active(open);
    }
    pub fn trigger_id(&self) -> ComponentId {
        self.children[0].id()
    }
    pub fn expanded(&self) -> bool {
        self.trigger().model.open
    }
    pub fn disabled(&self) -> bool {
        self.trigger().model.disabled
    }
    /// A valid rejection settles the request without changing the confirmed
    /// value. Accepting a collapse cannot hide marked text, just like Tabs.
    /// Stale, reordered or already settled requests return false without effect.
    pub fn confirm(&mut self, intent: &DisclosureIntent, accepted: bool) -> bool {
        if self.trigger().pending.as_ref() != Some(intent)
            || self.trigger().revision != intent.revision
        {
            return false;
        }
        if accepted && !intent.expanded && subtree_composing(&self.children[1]) {
            return false;
        }
        let trigger = self.trigger_mut();
        if accepted {
            trigger.model.open = intent.expanded;
        }
        trigger.revoke();
        if accepted {
            self.arranged_children = None;
        }
        self.sync_body();
        true
    }
    /// Apply an authoritative external update and retire outstanding intents.
    /// False means the body is composing; it and its owner remain untouched.
    pub fn set_expanded(&mut self, expanded: bool) -> bool {
        if !expanded && subtree_composing(&self.children[1]) {
            return false;
        }
        self.arranged_children = None;
        self.trigger_mut().model.open = expanded;
        self.trigger_mut().revoke();
        self.sync_body();
        true
    }
    pub fn set_disabled(&mut self, disabled: bool) {
        if self.disabled() != disabled {
            self.arranged_children = None;
        }
        let t = self.trigger_mut();
        if t.model.disabled != disabled {
            t.model.disabled = disabled;
            t.revoke();
            if disabled {
                t.view.cancel();
            }
        }
    }
    pub fn set_rtl(&mut self, rtl: bool) {
        self.arranged_children = None;
        self.trigger_mut().rtl = rtl;
    }
    pub fn set_accessible_name(&mut self, name: impl Into<String>) -> Result<(), CompositionError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(CompositionError::EmptyAccessibleName);
        }
        self.arranged_children = None;
        self.trigger_mut().name = name;
        Ok(())
    }
    pub fn set_window_active(&mut self, active: bool) {
        self.arranged_children = None;
        self.trigger_mut().window_active_changed(active);
    }
    /// Original reveal block, including header-focus clearance except for an
    /// explicitly nonfocusable plain section heading. That mode's actual body
    /// frame starts at the header bottom; other modes retain the original inset.
    /// The reveal clip retains the actual ancestor's horizontal paint room; its
    /// vertical extent never exceeds
    /// the allocated reveal portion. A fully closed block occupies zero height.
    pub fn body_layout(&self) -> crate::layout_view::DisclosureBodyLayout {
        self.body_layout
    }
    fn focus_clearance(&self, _header: Rect, _backing: f32) -> f32 {
        if self.trigger().header_style != DisclosureHeaderStyle::Default
            && !self.trigger().trigger_focusable
        {
            return 0.;
        }
        proposal::metric("spacing", "space-snug").expect("Disclosure body clearance")
    }
    fn reveal(
        &mut self,
        text: &mut dyn ButtonTextRenderer,
        block: Rect,
        clip: Rect,
        allocated: f32,
    ) {
        let allocated = allocated.max(0.);
        let ancestor_clip = clip;
        let viewport = Rect::new(block.min_x(), block.min_y(), block.size.width, allocated);
        let clip = viewport.intersection(&clip).unwrap_or_default();
        let t = self.trigger_mut();
        let model = t.model;
        self.body_layout = t
            .view
            .layout_body(&mut TextAdapter(text), &model, block, Some(clip));
        // Reveal limits the vertical axis. Preserve the actual ancestor's
        // horizontal paint room for original descendant focus decoration;
        // child frames, hit targets and accessibility geometry stay unchanged.
        self.body_layout.visible_clip = self.body_layout.visible_clip.map(|visible| {
            Rect::new(
                ancestor_clip.min_x(),
                visible.min_y(),
                ancestor_clip.size.width,
                visible.size.height,
            )
        });
        self.body_layout.occupied_height = self.body_layout.occupied_height.min(allocated);
        self.sync_body();
        let retained = !self.expanded() && self.body_layout.visible_clip.is_some();
        self.children[1].retain_body_paint(retained);
    }
}
impl Component for DisclosureContent {
    fn lifecycle(&mut self, _event: Lifecycle) {
        self.arranged_children = None;
    }
    fn host_reveal_passthrough(&self) -> bool {
        self.arranged_children.is_some_and(|arranged| {
            self.children.len() == 2
                && self
                    .children
                    .iter()
                    .zip(arranged)
                    .all(|(child, identity)| (child.id(), child.mount_identity()) == identity)
                && self.body_layout.progress == if self.expanded() { 1. } else { 0. }
        })
    }
    fn host_reveal_child_vertical_clip(
        &self,
        child: ComponentId,
    ) -> Option<HostRevealVerticalClip> {
        (self.host_reveal_passthrough() && child == self.children[1].id())
            .then_some(self.arranged_body_clip)
    }
    fn validate(&self) -> Result<(), CompositionError> {
        if self.children.len() == 2 && self.children[0].component::<Trigger>().is_some() {
            Ok(())
        } else {
            Err(CompositionError::InvalidSlotCount)
        }
    }
    fn children(&self) -> &[Content] {
        &self.children
    }
    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.children)
    }
    fn fixed_slots(&self) -> bool {
        true
    }
    fn paints_children(&self) -> bool {
        true
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.arranged_children = None;
        self.header_height = self.children[0].measure(text, available).size.height;
        let header = Rect::new(0., 0., available.width, self.header_height);
        let clearance = self.focus_clearance(header, text.backing_scale());
        let allocated = (available.height - self.header_height).max(0.);
        self.body_height = self.children[1]
            .measure(
                text,
                Size::new(available.width, (allocated - clearance).max(0.)),
            )
            .size
            .height;
        let block_height = if self.body_height > 0. {
            clearance + self.body_height
        } else {
            0.
        };
        self.reveal(
            text,
            Rect::new(0., self.header_height, available.width, block_height),
            Rect::new(0., 0., available.width, available.height),
            allocated,
        );
        MeasuredChild::new(Size::new(
            available.width,
            self.header_height + self.body_layout.occupied_height,
        ))
    }
    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.arranged_children = None;
        let header = Rect::new(
            frame.min_x(),
            frame.min_y(),
            frame.size.width,
            self.header_height.min(frame.size.height),
        );
        self.children[0].arrange(text, header, clip);
        let clearance = if self.body_height > 0. {
            self.focus_clearance(header, text.backing_scale())
        } else {
            0.
        };
        let block = Rect::new(
            frame.min_x(),
            header.max_y(),
            frame.size.width,
            clearance + self.body_height,
        );
        self.reveal(text, block, clip, (frame.max_y() - header.max_y()).max(0.));
        let child = Rect::new(
            block.min_x(),
            block.min_y() + clearance,
            block.size.width,
            self.body_height,
        );
        // The clip remains the actual allocated ancestor reveal viewport. The
        // child's own frame controls hit/AX geometry, while its original focus
        // ring may use the already allocated clearance above that frame.
        let child_clip = self.body_layout.visible_clip.unwrap_or_default();
        self.children[1].arrange(text, child, child_clip);
        // A fully offscreen ancestor has no actual visible reveal and the view
        // reports occupied_height=0. Translation planning still needs the raw
        // allocated strip, before that ancestor intersection, not an empty clip.
        let allocated = (frame.max_y() - header.max_y()).max(0.);
        let revealed = (block.size.height * self.body_layout.progress).min(allocated);
        self.arranged_body_clip = HostRevealVerticalClip {
            top: block.min_y(),
            bottom: block.min_y() + revealed,
        };
        self.arranged_children = Some([
            (self.children[0].id(), self.children[0].mount_identity()),
            (self.children[1].id(), self.children[1].mount_identity()),
        ]);
    }
    fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        _frame: Rect,
        _clip: Rect,
        theme: ContentTheme,
    ) {
        // Same original Core predicate/order, including focused descendants in
        // the body. This custom container never swaps slots or replays paint.
        for raised in [false, true] {
            for child in self
                .children
                .iter_mut()
                .filter(|child| child.has_raised_focus_decoration() == raised)
            {
                child.paint(scene, text, theme);
            }
        }
    }
    fn paint_overlay(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        _frame: Rect,
        _clip: Rect,
        theme: ContentTheme,
    ) {
        // Composition-inactive closing bodies never traverse this overlay path.
        self.children[1].paint_overlays(scene, text, theme);
    }
    fn overlay_presented(&self) -> bool {
        self.children[1].active()
    }
}

fn subtree_composing(content: &Content) -> bool {
    content.component.composing()
        || content
            .component
            .text_surface()
            .is_some_and(|s| s.input.marked.is_some())
        || content.component.children().iter().any(subtree_composing)
}
fn validate_title(content: &Content) -> Result<(), CompositionError> {
    if let Some(child) = content.interactive_id() {
        return Err(CompositionError::NestedInteractive {
            action: content.id(),
            child,
        });
    }
    fn owns_overlay(content: &Content) -> bool {
        content.component.overlay_scope().is_some()
            || content.component.overlay_open()
            || content.component.overlay_presented()
            || content.component.children().iter().any(owns_overlay)
    }
    if owns_overlay(content) {
        Err(CompositionError::InvalidSlotCount)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod header_style_tests {
    use super::*;

    struct TestText;
    impl ButtonTextRenderer for TestText {
        fn measure(&mut self, t: &str, _: proposal::TextRole, _: f32) -> Size {
            Size::new(t.len() as f32 * 7., 16.)
        }
        fn draw(
            &mut self,
            _: &mut Scene,
            _: &str,
            _: proposal::TextRole,
            _: Rect,
            _: ButtonTextAlign,
            _: Rgba,
        ) {
        }
    }

    #[test]
    fn section_header_and_group_row_styles_align_with_list_insets_and_transparent_rest() {
        let nav_inset = proposal::metric("spacing", "space-nav-row-inset").unwrap();
        let row_h = proposal::metric("size", "size-nav-row-height").unwrap();
        let bounds = Rect::new(0., 0., 240., 120.);

        // SectionHeader: no resting or hover fill slab, nav inset, secondary -> primary ink on hover.
        let sec = DisclosureContent::new(
            ComponentId(2),
            Content::new(ComponentId(3), TextContent::caption("Pinned")),
            Content::new(ComponentId(4), StackContent::vertical(0., Vec::new())),
            true,
        )
        .with_section_header_layout()
        .with_trigger_focusable(false);
        let mut h = ContentHost::new(
            Content::new(ComponentId(1), sec)
                .with_surface("sidebar")
                .unwrap(),
        )
        .unwrap();
        let mut scene_rest = Scene::new();
        h.render(
            &mut scene_rest,
            &mut TestText,
            bounds,
            bounds,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        assert_eq!(
            scene_rest
                .primitives()
                .iter()
                .filter(|p| matches!(p, tekes_ui_scene::Primitive::Quad(_)))
                .count(),
            0,
            "section header must paint zero quads at rest"
        );
        assert!((h.get(ComponentId(3)).unwrap().frame().min_x() - nav_inset).abs() < 0.01);
        let sec_trigger = h
            .get(ComponentId(2))
            .unwrap()
            .component::<Trigger>()
            .unwrap();
        let (rest_ink, _) = sec_trigger.view.content_inks_for_style(
            tekes_ui_tokens::Theme::LIGHT.into(),
            "sidebar",
            DisclosureHeaderStyle::SectionHeader,
        );
        let _ = h.event(&ContentEvent::PointerMove(Point::new(40., 10.)));
        let mut scene_hov = Scene::new();
        h.render(
            &mut scene_hov,
            &mut TestText,
            bounds,
            bounds,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        assert_eq!(
            scene_hov
                .primitives()
                .iter()
                .filter(|p| matches!(p, tekes_ui_scene::Primitive::Quad(_)))
                .count(),
            0,
            "section header must paint zero hover slab quads"
        );
        let sec_trigger = h
            .get(ComponentId(2))
            .unwrap()
            .component::<Trigger>()
            .unwrap();
        let (hov_ink, _) = sec_trigger.view.content_inks_for_style(
            tekes_ui_tokens::Theme::LIGHT.into(),
            "sidebar",
            DisclosureHeaderStyle::SectionHeader,
        );
        assert_ne!(rest_ink, hov_ink, "section header ink must shift on hover");

        // Settings titles have a different chevron placement, but never paint a hover slab.
        let settings = DisclosureContent::new(
            ComponentId(42),
            Content::new(ComponentId(43), TextContent::section_label("Connection")),
            Content::new(ComponentId(44), StackContent::vertical(0., Vec::new())),
            false,
        )
        .with_settings_section_header_layout();
        let mut settings_host = ContentHost::new(Content::new(ComponentId(41), settings)).unwrap();
        for theme in [tekes_ui_tokens::Theme::LIGHT, tekes_ui_tokens::Theme::DARK] {
            let mut inks = vec![];
            for x in [300., 40., 300.] {
                let _ = settings_host.event(&ContentEvent::PointerMove(Point::new(x, 12.)));
                let mut scene = Scene::new();
                settings_host
                    .render(&mut scene, &mut TestText, bounds, bounds, theme.into())
                    .unwrap();
                assert!(
                    !scene
                        .primitives()
                        .iter()
                        .any(|p| matches!(p, tekes_ui_scene::Primitive::Quad(_)))
                );
                let trigger = settings_host
                    .get(ComponentId(42))
                    .unwrap()
                    .component::<Trigger>()
                    .unwrap();
                inks.push(
                    trigger
                        .view
                        .content_inks_for_style(
                            theme.into(),
                            "canvas",
                            DisclosureHeaderStyle::SettingsSectionHeader,
                        )
                        .0,
                );
            }
            assert_ne!(inks[0], inks[1]);
            assert_eq!(inks[0], inks[2]);
        }

        // GroupRow: nav row height & inset, transparent at rest, hover wash on pointer enter.
        let grp = DisclosureContent::new(
            ComponentId(12),
            Content::new(ComponentId(13), TextContent::new("Tekes")),
            Content::new(ComponentId(14), StackContent::vertical(0., Vec::new())),
            true,
        )
        .with_group_row_layout()
        .with_trigger_focusable(false);
        let mut gh = ContentHost::new(
            Content::new(ComponentId(11), grp)
                .with_surface("sidebar")
                .unwrap(),
        )
        .unwrap();
        let mut g_rest = Scene::new();
        gh.render(
            &mut g_rest,
            &mut TestText,
            bounds,
            bounds,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        assert_eq!(
            g_rest
                .primitives()
                .iter()
                .filter(|p| matches!(p, tekes_ui_scene::Primitive::Quad(_)))
                .count(),
            0,
            "group row must stay transparent at rest"
        );
        assert!((gh.get(ComponentId(12)).unwrap().frame().size.height - row_h).abs() < 0.01);
        assert!((gh.get(ComponentId(13)).unwrap().frame().min_x() - nav_inset).abs() < 0.01);
        let _ = gh.event(&ContentEvent::PointerMove(Point::new(40., 16.)));
        let mut g_hov = Scene::new();
        gh.render(
            &mut g_hov,
            &mut TestText,
            bounds,
            bounds,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        assert!(
            g_hov
                .primitives()
                .iter()
                .any(|p| matches!(p, tekes_ui_scene::Primitive::Quad(_))),
            "group row must paint hover fill wash"
        );

        // NavigationGroupHeader: exact nav row height & inset, zero quads at rest AND hover.
        let nav_grp = DisclosureContent::new(
            ComponentId(22),
            Content::new(ComponentId(23), TextContent::new("Tekes")),
            Content::new(ComponentId(24), StackContent::vertical(0., Vec::new())),
            true,
        )
        .with_navigation_group_header_layout()
        .with_trigger_focusable(false);
        let mut ngh = ContentHost::new(
            Content::new(ComponentId(21), nav_grp)
                .with_surface("sidebar")
                .unwrap(),
        )
        .unwrap();
        let mut ng_rest = Scene::new();
        ngh.render(
            &mut ng_rest,
            &mut TestText,
            bounds,
            bounds,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        assert_eq!(
            ng_rest
                .primitives()
                .iter()
                .filter(|p| matches!(p, tekes_ui_scene::Primitive::Quad(_)))
                .count(),
            0,
            "navigation group header must stay transparent at rest"
        );
        assert!((ngh.get(ComponentId(22)).unwrap().frame().size.height - row_h).abs() < 0.01);
        assert!((ngh.get(ComponentId(23)).unwrap().frame().min_x() - nav_inset).abs() < 0.01);
        let _ = ngh.event(&ContentEvent::PointerMove(Point::new(40., 14.)));
        let mut ng_hov = Scene::new();
        ngh.render(
            &mut ng_hov,
            &mut TestText,
            bounds,
            bounds,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        assert_eq!(
            ng_hov
                .primitives()
                .iter()
                .filter(|p| matches!(p, tekes_ui_scene::Primitive::Quad(_)))
                .count(),
            0,
            "navigation group header must not paint a hover fill slab"
        );
    }

    #[test]
    fn preserve_activation_focus_keeps_keyboard_ax_focus_and_protects_editor_on_click() {
        let editor_id = ComponentId(50);
        let disc_id = ComponentId(51);
        let trig_id = ComponentId(52);
        let root = Content::new(
            ComponentId(49),
            StackContent::vertical(
                4.,
                vec![
                    Content::new(editor_id, Button::new("Editor")),
                    Content::new(
                        disc_id,
                        DisclosureContent::new(
                            trig_id,
                            Content::new(ComponentId(53), TextContent::new("Group")),
                            Content::new(ComponentId(54), TextContent::new("Body")),
                            true,
                        )
                        .with_group_row_layout()
                        .with_preserve_activation_focus(true),
                    ),
                ],
            ),
        );
        let mut host = ContentHost::with_actions(root).unwrap();
        let bounds = Rect::new(0., 0., 240., 200.);
        host.render(
            &mut Scene::new(),
            &mut TestText,
            bounds,
            bounds,
            tekes_ui_tokens::Theme::LIGHT.into(),
        )
        .unwrap();
        assert!(host.get(trig_id).unwrap().component.focusable());
        assert!(host.focus(Some(editor_id), true));
        let trig_center = host.get(trig_id).unwrap().frame().center();
        let _ = host.event(&ContentEvent::PointerDown(trig_center));
        let _ = host.event(&ContentEvent::PointerUp(trig_center));
        assert_eq!(host.focused(), Some(editor_id));
        let _ = host.drain_action_records();
        let _ = host.accessibility_action(trig_id, None, AccessibilityAction::Press);
        assert_eq!(host.focused(), Some(editor_id));
        let _ = host.accessibility_action(trig_id, None, AccessibilityAction::Focus);
        assert_eq!(host.focused(), Some(trig_id));
    }
}
