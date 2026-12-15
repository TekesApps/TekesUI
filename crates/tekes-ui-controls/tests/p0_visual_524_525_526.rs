//! Acceptance-criteria tests for TekesUI P0 visual design system, buttons, and focus (#524, #525, #526).
use std::rc::Rc;
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ButtonVariant, TextSurface, TextSurfaceHost,
    TextSurfaceTextRenderer,
    composition::{
        Button, Component, ComponentId, Content, ContentHost, ContentTheme, GroupedFormRowContent,
        IconImage, IconRenderError, PanelContent, StackContent, TextContent, TextFieldContent,
        WithIconRenderer,
    },
    layout_view::IconRenderer,
    ux_primitives::{ChoiceDescriptor, ChoiceSymmetryIssue, audit_choice_symmetry},
};
use tekes_ui_scene::{ImageId, Point, Primitive, Rect, Scene, Size};
use tekes_ui_text::{FontInfo, Line, Paragraph, ShapedGlyph, ShapedRun};
use tekes_ui_tokens::{
    Contrast, CornerRadius, Palette, Rgba, Theme,
    proposal::{self, layout::MainAxisDistribution},
    surface_palette::{
        SurfaceOptions, resolve_surface, resolve_surface_with_options, surface_names,
    },
};

fn relative_luminance(rgba: Rgba) -> f32 {
    let linear = rgba.to_linear();
    0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
}

fn contrast_ratio(a: Rgba, b: Rgba) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[derive(Default)]
struct RecordingText {
    drawn: Vec<(String, Rect, ButtonTextAlign, Rgba)>,
}

impl ButtonTextRenderer for RecordingText {
    fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
        Some(self)
    }
    fn measure(&mut self, text: &str, role: proposal::TextRole, max_width: f32) -> Size {
        let char_w = 8.0_f32;
        let line_h = role.style().line_height;
        if text.is_empty() {
            return Size::new(0.0, line_h);
        }
        let natural = text.chars().count() as f32 * char_w;
        if max_width.is_finite() && max_width > 0.0 && natural > max_width {
            let per_line = (max_width / char_w).floor().max(1.0);
            let lines = (text.chars().count() as f32 / per_line).ceil().max(1.0);
            Size::new(max_width, lines * line_h)
        } else {
            Size::new(natural, line_h)
        }
    }
    fn draw(
        &mut self,
        _: &mut Scene,
        text: &str,
        _: proposal::TextRole,
        rect: Rect,
        align: ButtonTextAlign,
        ink: Rgba,
    ) {
        self.drawn.push((text.to_string(), rect, align, ink));
    }
}

impl TextSurfaceHost for RecordingText {
    fn shape_surface(
        &mut self,
        text: &str,
        role: proposal::TextRole,
        _width: Option<f32>,
    ) -> Rc<Paragraph> {
        let line_h = f64::from(role.style().line_height);
        let ascent = line_h * 0.78;
        let descent = line_h - ascent;
        let len_u16 = text.encode_utf16().count();
        let mut glyphs = Vec::new();
        let mut carets = Vec::new();
        let mut x = 0.0;
        let mut cur = 0;
        for ch in text.chars() {
            carets.push((cur, x));
            glyphs.push(ShapedGlyph {
                id: ch as u16,
                x,
                y: 0.0,
                utf16_index: cur,
                cluster_utf16: cur..cur + ch.len_utf16(),
            });
            x += 8.0;
            cur += ch.len_utf16();
        }
        carets.push((len_u16, x));
        Rc::new(Paragraph {
            lines: vec![Line {
                index: 0,
                utf16: 0..len_u16,
                bytes: 0..text.len(),
                ascent,
                descent,
                leading: 0.0,
                height: line_h,
                top: 0.0,
                baseline_y: ascent,
                width: x,
                width_trimmed: x,
                runs: if glyphs.is_empty() {
                    vec![]
                } else {
                    vec![ShapedRun {
                        font: tekes_ui_scene::FontKey(1),
                        utf16: 0..len_u16,
                        glyphs,
                    }]
                },
                carets,
                graphemes: vec![],
                has_newline: false,
            }],
            height: line_h,
            width: x,
            default_line_height: line_h,
            fonts: vec![FontInfo {
                key: tekes_ui_scene::FontKey(1),
                post_script_name: "Mock".into(),
                size: f64::from(role.style().size),
                is_color: false,
            }],
            utf16_len: len_u16,
        })
    }
}

impl TextSurfaceTextRenderer for RecordingText {
    fn push_visible(&mut self, _: &mut Scene, _: &Paragraph, _: Point, _: Rgba, _: Rect) {}
}

struct StubIcons;
impl IconRenderer for StubIcons {
    fn draw_icon(&mut self, _: &mut Scene, _: &str, _: Rect, _: Rgba) {}
    fn prepare_icon(
        &mut self,
        _: &str,
        _: f32,
        _: f32,
        _: Rgba,
    ) -> Result<IconImage, IconRenderError> {
        Ok(IconImage::new(ImageId(7), Rc::new(())))
    }
}

#[test]
fn issue_524_surface_ladder_typography_selection_and_segmented_tokens() {
    // 4-tier light and dark surface ladders are strictly monotonic.
    for theme in Theme::ALL {
        let palette = Palette::from(theme);
        let s0 = palette.color("surface-0").unwrap();
        let s1 = palette.color("surface-1").unwrap();
        let s2 = palette.color("surface-2").unwrap();
        let s3 = palette.color("surface-3").unwrap();
        let pop = palette.color("surface-popover").unwrap();
        let canvas = palette.color("document-canvas").unwrap();
        let panel = palette.color("surface-panel").unwrap();
        assert_eq!(canvas, s1, "document-canvas aliases surface-1 ({theme:?})");
        assert_eq!(panel, s2, "surface-panel aliases surface-2 ({theme:?})");

        let l0 = relative_luminance(s0);
        let l1 = relative_luminance(s1);
        let l2 = relative_luminance(s2);
        let l3 = relative_luminance(s3);
        let lp = relative_luminance(pop);
        if theme == Theme::LIGHT_INCREASED {
            // Light Increased Contrast intentionally keeps canvas/panel/input/popover at pure white for max contrast.
            assert!(
                l0 < l1 && l1 <= l2 && l2 <= l3 && l3 <= lp,
                "light-ic surface ladder must remain non-decreasing: {l0:.4} < {l1:.4} <= {l2:.4} <= {l3:.4} <= {lp:.4}"
            );
        } else {
            assert!(
                l0 < l1 && l1 < l2 && l2 < l3 && l3 <= lp,
                "surface ladder must ascend monotonically in {theme:?}: {l0:.4} < {l1:.4} < {l2:.4} < {l3:.4} <= {lp:.4}"
            );
        }

        // Segmented track and thumb remain clearly distinguishable on canvas/panel.
        let track = palette.color("c-segmented-track").unwrap();
        let thumb = palette.color("c-segmented-thumb").unwrap();
        assert_ne!(
            track, s1,
            "segmented track distinct from canvas in {theme:?}"
        );
        assert_ne!(
            track, s2,
            "segmented track distinct from panel in {theme:?}"
        );
        assert!(
            contrast_ratio(thumb, track) >= 1.25,
            "segmented thumb stands out cleanly from track in {theme:?}: {:.3}",
            contrast_ratio(thumb, track)
        );
    }

    // Light sidebar row selection meets >= 1.30:1 over surface-0.
    for light in [Theme::LIGHT, Theme::LIGHT_INCREASED] {
        let palette = Palette::from(light);
        let ratio = contrast_ratio(
            palette.color("row-selection").unwrap(),
            palette.color("surface-0").unwrap(),
        );
        assert!(
            ratio >= 1.30,
            "light sidebar row-selection contrast {ratio:.3} < 1.30 in {light:?}"
        );
    }

    // Dark primary-text legibility lifted over dark document-canvas and panel surfaces.
    for dark in [Theme::DARK, Theme::DARK_INCREASED] {
        let palette = Palette::from(dark);
        let ink = palette.color("primary-text").unwrap();
        for surface in ["surface-0", "surface-1", "surface-2"] {
            let ratio = contrast_ratio(ink, palette.color(surface).unwrap());
            assert!(
                ratio >= 10.0,
                "dark primary-text contrast over {surface} is {ratio:.2} < 10.0 in {dark:?}"
            );
        }
    }
}

#[test]
fn issue_524_panel_and_grouped_form_row_perimeter_and_light_ambient_elevation() {
    let mut text = RecordingText::default();
    let frame = Rect::new(12.0, 12.0, 360.0, 140.0);

    // PanelContent: perimeter hairline in all themes + gentle ambient shadows in Light only.
    for theme in Theme::ALL {
        let palette = Palette::from(theme);
        let panel = PanelContent::new(Content::new(ComponentId(2), TextContent::new("Card")))
            .expect("panel");
        let mut host = ContentHost::new(Content::new(ComponentId(1), panel)).expect("host");
        let mut scene = Scene::new();
        host.render(&mut scene, &mut text, frame, frame, palette)
            .expect("render");
        let shadows = scene
            .primitives()
            .iter()
            .filter(|p| matches!(p, Primitive::Shadow(_)))
            .count();
        let expected_shadows = proposal::elevation("panel", theme).len();
        assert_eq!(shadows, expected_shadows, "panel elevation in {theme:?}");
        if theme == Theme::LIGHT {
            assert!(
                shadows > 0,
                "light panels emit subtle ambient card elevation"
            );
        } else {
            assert_eq!(
                shadows, 0,
                "dark and IC panels stay crisp without drop shadows ({theme:?})"
            );
        }
        let has_perimeter = scene.primitives().iter().any(|p| {
            matches!(
                p,
                Primitive::Quad(q)
                    if q.rect == frame
                        && q.border_width > 0.0
                        && q.border_color == palette.color("separator").unwrap()
            )
        });
        assert!(
            has_perimeter,
            "PanelContent paints perimeter stroke in {theme:?}"
        );
    }

    // GroupedFormRowContent: continuous outer perimeter on first/middle/last rows + light shadows.
    for theme in Theme::ALL {
        let palette = Palette::from(theme);
        let row1 = GroupedFormRowContent::new(
            "Row 1",
            Content::new(ComponentId(11), TextContent::new("Label 1")),
            Content::new(ComponentId(12), TextContent::new("Value 1")),
        )
        .in_group(true, false);
        let row2 = GroupedFormRowContent::new(
            "Row 2",
            Content::new(ComponentId(21), TextContent::new("Label 2")),
            Content::new(ComponentId(22), TextContent::new("Value 2")),
        )
        .in_group(false, true);
        let stack = StackContent::vertical(
            0.0,
            vec![
                Content::new(ComponentId(10), row1),
                Content::new(ComponentId(20), row2),
            ],
        );
        let mut host = ContentHost::new(Content::new(ComponentId(1), stack)).expect("host");
        let mut scene = Scene::new();
        host.render(&mut scene, &mut text, frame, frame, palette)
            .expect("render");
        let shadows = scene
            .primitives()
            .iter()
            .filter(|p| matches!(p, Primitive::Shadow(_)))
            .count();
        if theme == Theme::LIGHT {
            assert!(shadows > 0, "light grouped rows emit ambient elevation");
        } else {
            assert_eq!(
                shadows, 0,
                "dark and IC grouped rows emit no shadows ({theme:?})"
            );
        }
        let stroke_quads = scene
            .primitives()
            .iter()
            .filter(|p| {
                matches!(
                    p,
                    Primitive::Quad(q)
                        if q.fill.a == 0.0
                            && q.border_width > 0.0
                            && q.border_color == palette.color("separator").unwrap()
                )
            })
            .count();
        assert_eq!(
            stroke_quads, 2,
            "each grouped row paints its clipped outer perimeter edge in {theme:?}"
        );
    }
}

#[test]
fn issue_525_secondary_destructive_quiet_and_disabled_primary_contracts() {
    for theme in Theme::ALL {
        let palette = Palette::from(theme);
        for surface in surface_names() {
            for state in ["rest", "hover", "pressed", "disabled"] {
                // Secondary: visible ground + hairline boundary + primary ink (disabled-text when disabled).
                let sec = resolve_surface(palette, surface, "action-secondary", state).unwrap();
                assert!(
                    sec.boundary.is_some(),
                    "Secondary keeps hairline boundary ({theme:?}/{surface}/{state})"
                );
                assert_eq!(
                    sec.text,
                    palette
                        .color(if state == "disabled" {
                            "disabled-text"
                        } else {
                            "primary-text"
                        })
                        .unwrap()
                );
                if state == "rest" {
                    assert_eq!(
                        sec.background,
                        palette.color("button-secondary-ground").unwrap()
                    );
                    assert_eq!(sec.boundary, palette.color("button-secondary-border"));
                }

                // Destructive subtle: tinted ground + hairline border + status-failed ink.
                let dest = resolve_surface(palette, surface, "action-destructive", state).unwrap();
                assert!(dest.boundary.is_some(), "Destructive keeps subtle boundary");
                assert_eq!(
                    dest.text,
                    palette
                        .color(if state == "disabled" {
                            "disabled-text"
                        } else {
                            "status-failed"
                        })
                        .unwrap()
                );

                // DestructiveSolid: solid fill + crisp destructive-solid-foreground ink.
                let solid =
                    resolve_surface(palette, surface, "action-destructive-solid", state).unwrap();
                assert_eq!(
                    solid.text,
                    palette
                        .color(if state == "disabled" {
                            "disabled-text"
                        } else {
                            "destructive-solid-foreground"
                        })
                        .unwrap()
                );
                if state != "disabled" {
                    assert!(
                        contrast_ratio(solid.text, solid.background) >= 4.5,
                        "DestructiveSolid foreground contrast >= 4.5 in {theme:?}/{surface}/{state}"
                    );
                }

                // Error variants also resolve cleanly for all new usages (active states carry status-failed boundary).
                for usage in [
                    "action-secondary",
                    "action-destructive",
                    "action-destructive-solid",
                ] {
                    let err = resolve_surface_with_options(
                        palette,
                        surface,
                        usage,
                        state,
                        SurfaceOptions {
                            error: true,
                            read_only: false,
                        },
                    )
                    .unwrap();
                    if state == "disabled" {
                        assert_eq!(err.boundary, palette.color("separator"));
                    } else {
                        assert_eq!(err.boundary, palette.color("status-failed"));
                    }
                }
            }

            // Quiet enabled vs disabled distinction.
            let quiet_rest = resolve_surface(palette, surface, "action-quiet", "rest").unwrap();
            let quiet_disabled =
                resolve_surface(palette, surface, "action-quiet", "disabled").unwrap();
            assert_eq!(quiet_rest.text, palette.color("primary-text").unwrap());
            assert_eq!(quiet_disabled.text, palette.color("tertiary-text").unwrap());
            assert_ne!(quiet_rest.text, quiet_disabled.text);

            // Disabled Primary keeps visible muted pill container rather than vanishing.
            let prim_disabled =
                resolve_surface(palette, surface, "action-primary", "disabled").unwrap();
            assert_eq!(
                prim_disabled.background,
                palette.color("button-disabled-ground").unwrap()
            );
            assert_eq!(prim_disabled.boundary, palette.color("separator"));
        }
    }

    // Safe-default guard for DestructiveSolid in ux_primitives.
    let unsafe_dialog = [ChoiceDescriptor::from_button_variant(
        "Delete Everything",
        ButtonVariant::DestructiveSolid,
        false,
        true,
    )];
    let issues = audit_choice_symmetry(&unsafe_dialog);
    assert!(issues.contains(&ChoiceSymmetryIssue::MissingCancelPath));
    assert!(issues.contains(&ChoiceSymmetryIssue::DestructivePrimaryWithoutSafeDefault));

    let safe_dialog = [
        ChoiceDescriptor::from_button_variant("Cancel", ButtonVariant::Secondary, true, true),
        ChoiceDescriptor::from_button_variant(
            "Delete",
            ButtonVariant::DestructiveSolid,
            false,
            true,
        ),
    ];
    assert!(audit_choice_symmetry(&safe_dialog).is_empty());
}

#[test]
fn issue_525_borderless_quiet_leading_inset_and_button_alignment_across_all_branches() {
    let frame = Rect::new(20.0, 10.0, 220.0, 36.0);
    let palette = Palette::from(Theme::LIGHT);
    let theme = ContentTheme::from(palette);

    // 1. Borderless Quiet Start aligns flush at frame.min_x() (no +12pt wasted inset),
    // while explicit leading_content_inset (e.g. Settings sidebar) is preserved.
    let mut text = RecordingText::default();
    let mut quiet_start = Button::new("Edit")
        .with_variant(ButtonVariant::Quiet)
        .with_content_alignment(MainAxisDistribution::Start);
    quiet_start.arrange(&mut text, frame, frame);
    quiet_start.paint(&mut Scene::new(), &mut text, frame, frame, theme);
    let (_, flush_rect, flush_align, _) = text.drawn.last().unwrap().clone();
    assert_eq!(flush_align, ButtonTextAlign::Leading);
    assert_eq!(
        flush_rect.min_x(),
        frame.min_x(),
        "borderless Quiet Start aligns flush with frame.min_x()"
    );

    let mut text = RecordingText::default();
    let mut explicit_inset = Button::new("Back")
        .with_variant(ButtonVariant::Quiet)
        .with_content_alignment(MainAxisDistribution::Start)
        .with_leading_content_inset(Some(12.0));
    explicit_inset.arrange(&mut text, frame, frame);
    explicit_inset.paint(&mut Scene::new(), &mut text, frame, frame, theme);
    let (_, inset_rect, _, _) = text.drawn.last().unwrap().clone();
    assert_eq!(
        inset_rect.min_x(),
        frame.min_x() + 12.0,
        "explicit leading_content_inset is preserved"
    );

    // Non-borderless Secondary Start still keeps standard horizontal padding.
    let mut text = RecordingText::default();
    let mut sec_start = Button::new("Edit")
        .with_variant(ButtonVariant::Secondary)
        .with_content_alignment(MainAxisDistribution::Start);
    sec_start.arrange(&mut text, frame, frame);
    sec_start.paint(&mut Scene::new(), &mut text, frame, frame, theme);
    let (_, sec_rect, _, _) = text.drawn.last().unwrap().clone();
    assert!(
        sec_rect.min_x() > frame.min_x(),
        "Secondary Start keeps its internal horizontal padding"
    );

    // 2. Plain label, transparent_chrome, icon+label, leading_content_inset, and wrapped labels
    // all strictly order Start.min_x() < Center.min_x() < End.min_x().
    let alignments = [
        MainAxisDistribution::Start,
        MainAxisDistribution::Center,
        MainAxisDistribution::End,
    ];

    // Branch A: plain label (Secondary so all 3 have equal chrome).
    let visual_min_x = |s: &str, rect: Rect, align: ButtonTextAlign| {
        let w = (s.chars().count() as f32 * 8.0).min(rect.size.width);
        match align {
            ButtonTextAlign::Leading => rect.min_x(),
            ButtonTextAlign::Center => rect.min_x() + (rect.size.width - w) * 0.5,
        }
    };
    let plain_x: Vec<f32> = alignments
        .iter()
        .map(|&align| {
            let mut t = RecordingText::default();
            let mut b = Button::new("Save")
                .with_variant(ButtonVariant::Secondary)
                .with_content_alignment(align);
            b.arrange(&mut t, frame, frame);
            b.paint(&mut Scene::new(), &mut t, frame, frame, theme);
            let (s, rect, text_align, _) = t.drawn.last().unwrap();
            visual_min_x(s, *rect, *text_align)
        })
        .collect();
    assert!(
        plain_x[0] < plain_x[1] && plain_x[1] < plain_x[2],
        "plain label alignment ordering failed: {plain_x:?}"
    );

    // Branch B: transparent_chrome.
    let chromeless_x: Vec<f32> = alignments
        .iter()
        .map(|&align| {
            let mut t = RecordingText::default();
            let mut b = Button::new("Step")
                .with_variant(ButtonVariant::Quiet)
                .with_content_alignment(align);
            b.set_transparent_chrome(true);
            b.arrange(&mut t, frame, frame);
            b.paint(&mut Scene::new(), &mut t, frame, frame, theme);
            t.drawn.last().unwrap().1.min_x()
        })
        .collect();
    assert!(
        chromeless_x[0] < chromeless_x[1] && chromeless_x[1] < chromeless_x[2],
        "transparent_chrome alignment ordering failed: {chromeless_x:?}"
    );

    // Branch C: icon + label.
    let icon_x: Vec<(f32, f32)> = alignments
        .iter()
        .map(|&align| {
            let mut t = RecordingText::default();
            let mut icons = StubIcons;
            let mut with_icons = WithIconRenderer::new(&mut t, &mut icons);
            let mut b = Button::icon_label("tekes-search", "Find")
                .unwrap()
                .with_variant(ButtonVariant::Secondary)
                .with_content_alignment(align);
            b.arrange(&mut with_icons, frame, frame);
            b.paint(&mut Scene::new(), &mut with_icons, frame, frame, theme);
            let icon_min_x = b.icon().unwrap().layout().frame.min_x();
            let label_min_x = t.drawn.last().unwrap().1.min_x();
            (icon_min_x, label_min_x)
        })
        .collect();
    assert!(
        icon_x[0].0 < icon_x[1].0 && icon_x[1].0 < icon_x[2].0,
        "icon alignment ordering failed: {icon_x:?}"
    );
    assert!(
        icon_x[0].1 < icon_x[1].1 && icon_x[1].1 < icon_x[2].1,
        "icon+label text alignment ordering failed: {icon_x:?}"
    );

    // Branch D: leading_content_inset.
    let inset_x: Vec<f32> = alignments
        .iter()
        .map(|&align| {
            let mut t = RecordingText::default();
            let mut b = Button::new("Item")
                .with_variant(ButtonVariant::Secondary)
                .with_leading_content_inset(Some(16.0))
                .with_content_alignment(align);
            b.arrange(&mut t, frame, frame);
            b.paint(&mut Scene::new(), &mut t, frame, frame, theme);
            t.drawn.last().unwrap().1.min_x()
        })
        .collect();
    assert!(
        inset_x[0] < inset_x[1] && inset_x[1] < inset_x[2],
        "leading_content_inset alignment ordering failed: {inset_x:?}"
    );

    // Branch E: wrapped multiline label keeps Start/Center/End horizontal alignment cleanly.
    let narrow = Rect::new(20.0, 10.0, 120.0, 72.0);
    let wrapped_aligns: Vec<(f32, ButtonTextAlign)> = alignments
        .iter()
        .map(|&align| {
            let mut t = RecordingText::default();
            let mut b = Button::new("Long wrapped action label")
                .with_variant(ButtonVariant::Secondary)
                .with_content_alignment(align);
            b.arrange(&mut t, narrow, narrow);
            b.paint(&mut Scene::new(), &mut t, narrow, narrow, theme);
            let (_, rect, text_align, _) = t.drawn.last().unwrap().clone();
            (rect.min_x(), text_align)
        })
        .collect();
    assert_eq!(wrapped_aligns[0].1, ButtonTextAlign::Leading);
    assert_eq!(wrapped_aligns[1].1, ButtonTextAlign::Center);
    assert!(
        wrapped_aligns[0].0 <= wrapped_aligns[1].0 && wrapped_aligns[1].0 <= wrapped_aligns[2].0
    );
}

#[test]
fn issue_526_embedded_content_delegated_focus_and_standalone_concentric_focus() {
    let mut text = RecordingText::default();
    let frame = Rect::new(24.0, 24.0, 260.0, 96.0);

    // 1. Embedded Content with delegate_focus_ring(true) inside PanelContent:
    // suppresses inner box and delegates focus ring to outer rounded PanelContent.
    for theme in Theme::ALL {
        let palette = Palette::from(theme);
        let field = TextFieldContent::read_only_content(
            "Notes",
            "Embedded content text",
            proposal::TextRole::UiBody,
        )
        .with_delegate_focus_ring(true);
        let panel = PanelContent::new(Content::new(ComponentId(2), field)).expect("panel");
        let mut host = ContentHost::new(Content::new(ComponentId(1), panel)).expect("host");
        host.set_window_active(true);
        // Initial render establishes layout/visibility before focusing.
        host.render(&mut Scene::new(), &mut text, frame, frame, palette)
            .expect("initial render");

        // Keyboard focus (focus_visible = true) -> outer PanelContent focus ring, NO inner ring.
        assert!(host.focus(Some(ComponentId(2)), true));
        let mut scene = Scene::new();
        host.render(&mut scene, &mut text, frame, frame, palette)
            .expect("render");
        let panel_radius = proposal::metric("radius", "radius-panel").unwrap();
        let focus_ink = if theme.contrast == Contrast::Increased {
            palette.color("border-focused").unwrap()
        } else {
            palette.color("accent-outline").unwrap()
        };
        let expected_outset = if theme.contrast == Contrast::Increased {
            4.0
        } else {
            1.0
        };
        let focus_quads: Vec<_> = scene
            .primitives()
            .iter()
            .filter_map(|p| match p {
                Primitive::Quad(q) if q.fill.a == 0.0 && q.border_color == focus_ink => Some(q),
                _ => None,
            })
            .collect();
        assert_eq!(
            focus_quads.len(),
            1,
            "delegated Content paints exactly one outer Panel focus ring in {theme:?}"
        );
        assert_eq!(focus_quads[0].rect, frame.inset(-expected_outset));
        assert_eq!(
            focus_quads[0].corner_radii.top_left,
            panel_radius + expected_outset,
            "delegated focus ring follows PanelContent's rounded radius"
        );

        // Pointer focus (focus_visible = false) on read-only Content -> zero focus rings.
        let _ = host.focus(None, false);
        assert!(host.focus(Some(ComponentId(2)), false));
        let mut pointer_scene = Scene::new();
        host.render(&mut pointer_scene, &mut text, frame, frame, palette)
            .expect("render");
        let pointer_focus_quads = pointer_scene
            .primitives()
            .iter()
            .filter(|p| matches!(p, Primitive::Quad(q) if q.fill.a == 0.0 && q.border_color == focus_ink))
            .count();
        assert_eq!(pointer_focus_quads, 0);
    }

    // 2. Standalone Content uses non-zero rounded/concentric radius + glyph clearance.
    let content_rect = Rect::new(40.0, 40.0, 180.0, 44.0);
    let standalone = TextFieldContent::read_only_content(
        "Standalone",
        "Standalone content",
        proposal::TextRole::UiBody,
    )
    .with_concentric_content_focus(10.0, 6.0)
    .with_content_focus_clearance(3.0);
    let mut standalone_host =
        ContentHost::new(Content::new(ComponentId(3), standalone)).expect("host");
    standalone_host.set_window_active(true);
    standalone_host
        .render(
            &mut Scene::new(),
            &mut text,
            content_rect,
            content_rect,
            Palette::from(Theme::LIGHT),
        )
        .expect("initial render");
    assert!(standalone_host.focus(Some(ComponentId(3)), true));
    let expected_radius = CornerRadius::concentric(10.0, 6.0);
    assert!(expected_radius > 0.0);

    for theme in Theme::ALL {
        let palette = Palette::from(theme);
        let mut scene = Scene::new();
        standalone_host
            .render(&mut scene, &mut text, content_rect, content_rect, palette)
            .expect("render");
        let focus_ink = if theme.contrast == Contrast::Increased {
            palette.color("border-focused").unwrap()
        } else {
            palette.color("accent-outline").unwrap()
        };
        let expected_outset = if theme.contrast == Contrast::Increased {
            4.0
        } else {
            1.0
        };
        let ring = scene
            .primitives()
            .iter()
            .find_map(|p| match p {
                Primitive::Quad(q) if q.fill.a == 0.0 && q.border_color == focus_ink => Some(q),
                _ => None,
            })
            .unwrap_or_else(|| panic!("standalone Content focus ring missing in {theme:?}"));
        let arranged = standalone_host
            .get(ComponentId(3))
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .surface()
            .visible_frame()
            .unwrap();
        assert_eq!(
            ring.rect,
            arranged.inset(-3.0).inset(-expected_outset),
            "standalone Content focus includes glyph clearance in {theme:?}"
        );
        assert_eq!(
            ring.corner_radii.top_left,
            expected_radius + expected_outset,
            "standalone Content focus uses concentric radius in {theme:?}"
        );
    }
}

#[test]
fn issue_526_input_resting_border_rebalance_and_accent_focus_halo_vs_ic() {
    let mut text = RecordingText::default();
    let frame = Rect::new(20.0, 20.0, 220.0, 34.0);

    for theme in Theme::ALL {
        let palette = Palette::from(theme);
        let input_bg = palette.color("input-surface").unwrap();
        let boundary_role = proposal::control_boundary("required-input", theme).unwrap();
        let boundary_ink = palette.color(boundary_role).unwrap();
        let ratio = contrast_ratio(boundary_ink, input_bg);

        if theme.contrast == Contrast::Increased {
            assert_eq!(boundary_role, "border");
            assert!(
                ratio >= 3.0,
                "IC unfocused input border contrast {ratio:.2} < 3.0 in {theme:?}"
            );
        } else {
            assert_eq!(boundary_role, "input-border");
            assert!(
                (1.45..=1.90).contains(&ratio),
                "Normal unfocused input border contrast {ratio:.2} outside refined 1.45..=1.90 in {theme:?}"
            );
        }

        let mut field = TextSurface::new("Hello", false, false);
        field.layout_with(frame, None, 2.0, 1.0, |s, _| {
            text.shape_surface(s, proposal::TextRole::UiBody, Some(frame.size.width))
        });
        let mut focused_scene = Scene::new();
        field.draw(&mut text, &mut focused_scene, palette, true, false);
        let quads: Vec<_> = focused_scene
            .primitives()
            .iter()
            .filter_map(|p| match p {
                Primitive::Quad(q) => Some(q),
                _ => None,
            })
            .collect();

        if theme.contrast == Contrast::Increased {
            assert_eq!(quads.len(), 1, "IC focused field stays crisp single quad");
            assert_eq!(quads[0].border_width, 2.0);
            assert_eq!(
                quads[0].border_color,
                palette.color("border-focused").unwrap()
            );
        } else {
            assert_eq!(
                quads.len(),
                2,
                "Normal focused field paints outer accent halo + 1pt crisp border"
            );
            let accent = palette.color("accent-outline").unwrap();
            let halo = quads[0];
            let border = quads[1];
            assert_eq!(halo.fill.a, 0.0);
            assert_eq!(halo.rect, frame.inset(-3.0));
            assert_eq!(halo.border_width, 3.0);
            assert!((halo.border_color.r - accent.r).abs() < 1e-5);
            assert!((halo.border_color.g - accent.g).abs() < 1e-5);
            assert!((halo.border_color.b - accent.b).abs() < 1e-5);
            assert!(
                (0.35..=0.45).contains(&halo.border_color.a),
                "Normal focus halo alpha {:.2} outside 0.35..=0.45",
                halo.border_color.a
            );
            assert_eq!(border.rect, frame);
            assert_eq!(border.border_width, 1.0);
            assert_eq!(border.border_color, accent);
        }
    }
}
