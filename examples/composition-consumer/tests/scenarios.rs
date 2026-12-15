use std::rc::Rc;
use std::time::Duration;
use tekes_ui_composition_consumer::scenarios::{self, ids};
use tekes_ui_controls::{
    ButtonTextAlign, ButtonTextRenderer, ControlKey, TextSurfaceHost, TextSurfaceTextRenderer,
    composition::*,
};
use tekes_ui_scene::{Point, Rect, Scene, Size};
use tekes_ui_text::{
    coretext::{CoreTextFonts, CoreTextShaper},
    model::{Paragraph, ShapeOptions},
    style::TextStyle,
    traits::Shaper,
};
use tekes_ui_tokens::{Palette, Rgba, Theme, proposal};

struct HostText {
    shaper: CoreTextShaper,
    clocked: bool,
    now: Duration,
    reduced_motion: bool,
    frames: usize,
    visible_surfaces: usize,
    label_draws: Vec<(String, Rect, ButtonTextAlign)>,
    rich_draws: Vec<(String, Rect, ButtonTextAlign, proposal::TextRole, Rgba)>,
    type_scale: f32,
}

#[test]
fn public_select_validation_uses_shared_boundary_and_empty_choices_have_no_menu() {
    use tekes_ui_controls::{Select, layout_view::SelectView};
    for theme in Theme::ALL {
        for brand in 0..3 {
            let mut text = HostText::default();
            let palette = Palette::new(theme, brand).unwrap();
            let mut view = SelectView::default();
            view.set_reduced_motion(true);
            let mut model = Select::new(3);
            model.choose(1);
            let frame = Rect::new(20., 20., 240., 44.);
            let mut paint = |view: &mut SelectView, model: &mut Select, labels: &[&str]| {
                let mut scene = Scene::new();
                view.render(
                    &mut scene,
                    &mut text,
                    model,
                    labels,
                    frame,
                    Rect::new(0., 0., 400., 500.),
                    None,
                    palette,
                    proposal::TextRole::UiBody,
                    false,
                );
                scene
            };
            let labels = ["Automatic", "Compact", "Comfortable"];
            view.set_error(true);
            view.focus(true);
            let scene = paint(&mut view, &mut model, &labels);
            let role = proposal::control_boundary("error", theme).unwrap();
            assert!(scene.primitives().iter().any(|p| matches!(p,tekes_ui_scene::Primitive::Quad(q) if q.rect==frame && q.border_color==palette.color(role).unwrap())));
            let focus_ink = palette
                .color(if theme.is_increased() {
                    "border-focused"
                } else {
                    "accent-outline"
                })
                .unwrap();
            assert!(scene.primitives().iter().any(|p| matches!(p,tekes_ui_scene::Primitive::Quad(q) if q.fill.a==0. && q.border_color==focus_ink)),"validation and keyboard focus remain independent");
            view.key(ControlKey::Enter, true, &mut model);
            paint(&mut view, &mut model, &labels);
            view.key(ControlKey::Down, true, &mut model);
            view.key(ControlKey::Enter, true, &mut model);
            assert_eq!(
                model.selected, 2,
                "validation does not disable repair selection"
            );
            view.set_error(false);
            paint(&mut view, &mut model, &labels);
            assert_eq!(model.selected, 2);
            paint(&mut view, &mut model, &[]);
            view.focus(true);
            view.key(ControlKey::Enter, true, &mut model);
            assert!(!model.menu.open);
            assert!(!view.pointer_down(frame.center(), &mut model));
            assert!(!model.choose(0));
            assert!(view.layout().popup.is_none());
            assert_eq!(
                model.selected, 2,
                "empty data does not invent a selected option"
            );
            paint(&mut view, &mut model, &labels);
            view.focus(true);
            view.key(ControlKey::Enter, true, &mut model);
            assert!(model.menu.open, "fresh input works after choices return");
            assert_eq!(model.selected, 2);
        }
    }
}

#[test]
fn repeated_choice_confirmation_reaches_an_independent_consumer_and_empty_stays_open() {
    use tekes_ui_controls::{
        TextSurface,
        extended::{ComboBox, CommandPalette},
        layout_view::{ComboBoxView, CommandPaletteView},
    };
    let mut text = HostText::default();
    let palette = Palette::new(Theme::LIGHT, 0).unwrap();
    let input = Rect::new(20., 80., 280., 44.);
    let viewport = Rect::new(0., 0., 400., 500.);
    let mut combo = ComboBox {
        items: vec!["Open recent".into(), "Open settings".into()],
        ..Default::default()
    };
    let mut combo_view = ComboBoxView::default();
    let mut command = CommandPalette {
        combo: combo.clone(),
    };
    let mut command_view = CommandPaletteView::default();
    let mut callbacks = Vec::new();
    for _ in 0..2 {
        combo.set_query("settings");
        callbacks.push(("combo", combo_view.key(ControlKey::Enter, true, &mut combo)));
        command_view.open(&mut command);
        command_view.key(ControlKey::Down, true, &mut command);
        callbacks.push((
            "command",
            command_view.key(ControlKey::Enter, true, &mut command),
        ));
        assert_eq!(
            command_view.key(ControlKey::Enter, false, &mut command),
            None
        );
        assert_eq!(combo_view.key(ControlKey::Enter, false, &mut combo), None);
        assert!(!combo.open && !command.combo.open);
    }
    assert_eq!(
        callbacks,
        vec![
            ("combo", Some(1)),
            ("command", Some(1)),
            ("combo", Some(1)),
            ("command", Some(1))
        ]
    );
    command_view.open(&mut command);
    command.combo.set_query("no commands");
    let mut surface = TextSurface::new(&command.combo.query, false, false);
    surface.layout_with(input, None, 1., 1., |s, w| {
        text.shape_surface(s, proposal::TextRole::UiBody, w)
    });
    let mut scene = Scene::new();
    surface.draw(&mut text, &mut scene, palette, true, false);
    assert!(
        command_view
            .render(
                &mut scene,
                &mut text,
                &mut command,
                input,
                viewport,
                None,
                palette,
                proposal::TextRole::UiBody,
                false
            )
            .is_none()
    );
    assert_eq!(
        command_view.key(ControlKey::Enter, true, &mut command),
        None
    );
    assert!(command.combo.open);
    assert_eq!(surface.text(), "no commands");
    assert_eq!(command.combo.query, surface.text());
    assert_eq!(
        command.combo.selected,
        Some(1),
        "no match never replays the previous command"
    );
}

#[test]
fn public_select_trigger_dismissal_does_not_require_a_host_blur_workaround() {
    use tekes_ui_controls::{Select, layout_view::SelectView};
    let mut text = HostText::default();
    let mut model = Select::new(3);
    let mut view = SelectView::default();
    view.set_reduced_motion(true);
    let frame = Rect::new(20., 20., 240., 44.);
    let mut render = |view: &mut SelectView, model: &mut Select| {
        let mut scene = Scene::new();
        view.render(
            &mut scene,
            &mut text,
            model,
            &["自动 Automatic", "紧凑 Compact", "舒适 Comfortable"],
            frame,
            Rect::new(0., 0., 400., 500.),
            None,
            Palette::new(Theme::LIGHT, 0).unwrap(),
            proposal::TextRole::UiBody,
            false,
        );
        scene
    };
    render(&mut view, &mut model);
    for open in [true, false, true] {
        assert!(view.pointer_down(frame.center(), &mut model));
        view.pointer_up(frame.center(), &mut model);
        assert_eq!(model.menu.open, open);
        assert_eq!(model.selected, 0);
        render(&mut view, &mut model);
    }
    view.key(ControlKey::Down, true, &mut model);
    view.key(ControlKey::Enter, true, &mut model);
    assert_eq!(model.selected, 1);
    assert!(!model.menu.open);
    let scene = render(&mut view, &mut model);
    assert!(scene.primitives().iter().any(|p| matches!(p, tekes_ui_scene::Primitive::Quad(q) if q.fill.a == 0. && q.border_color == proposal::render_color("accent-outline", Theme::LIGHT).unwrap())), "public View restores keyboard focus without a host workaround");
}

#[test]
fn public_command_trigger_hover_drag_and_focus_transfer_reuse_original_view() {
    use tekes_ui_controls::{extended::CommandPalette, layout_view::CommandPaletteView};
    let mut text = HostText::default();
    let mut view = CommandPaletteView::default();
    let mut model = CommandPalette::default();
    let frame = Rect::new(20., 20., 220., 44.);
    let mut paint = |view: &mut CommandPaletteView, model: &mut CommandPalette| {
        let mut scene = Scene::new();
        view.render_trigger(
            &mut scene,
            &mut text,
            model,
            "打开命令 Commands",
            frame,
            None,
            Palette::new(Theme::LIGHT, 0).unwrap(),
            proposal::TextRole::UiBody,
        );
        scene
    };
    let rest = paint(&mut view, &mut model);
    view.pointer_move(frame.center(), &mut model);
    let hover = paint(&mut view, &mut model);
    assert_ne!(rest, hover);
    assert!(view.pointer_down_trigger(frame.center()));
    view.pointer_move(Point::new(300., 100.), &mut model);
    assert_eq!(rest, paint(&mut view, &mut model));
    assert!(!view.pointer_up_trigger(Point::new(300., 100.), &mut model));
    model.combo.open = true;
    model.combo.query = "existing query".into();
    view.focus_trigger(true);
    let focus = paint(&mut view, &mut model);
    view.blur_trigger();
    assert_ne!(focus, paint(&mut view, &mut model));
    assert!(model.combo.open);
    assert_eq!(model.combo.query, "existing query");
}
impl Default for HostText {
    fn default() -> Self {
        Self {
            shaper: CoreTextShaper::new(CoreTextFonts::new()),
            clocked: false,
            now: Duration::ZERO,
            reduced_motion: false,
            frames: 0,
            visible_surfaces: 0,
            label_draws: Vec::new(),
            rich_draws: Vec::new(),
            type_scale: 1.,
        }
    }
}
impl HostText {
    fn enable_clock(&mut self, reduced_motion: bool) {
        self.clocked = true;
        self.reduced_motion = reduced_motion;
    }
    fn advance_to(&mut self, now: Duration) {
        self.now = now;
    }
}
impl TextSurfaceHost for HostText {
    fn shape_surface(&mut self, s: &str, r: proposal::TextRole, w: Option<f32>) -> Rc<Paragraph> {
        let style =
            TextStyle::system(r.style().size * self.type_scale).with_weight(r.style().weight);
        Rc::new(self.shaper.shape(
            s,
            &style,
            &ShapeOptions {
                width: w.map(f64::from),
                line_spacing: 0.,
            },
        ))
    }
    fn type_scale(&self) -> f32 {
        self.type_scale
    }
}
impl TextSurfaceTextRenderer for HostText {
    fn push_visible(&mut self, _: &mut Scene, _: &Paragraph, _: Point, _: Rgba, _: Rect) {
        self.visible_surfaces += 1;
    }
}
impl ButtonTextRenderer for HostText {
    fn measure(&mut self, s: &str, r: proposal::TextRole, w: f32) -> Size {
        let p = self.shape_surface(s, r, Some(w));
        Size::new(p.width as f32, p.height as f32)
    }
    fn draw(
        &mut self,
        _: &mut Scene,
        label: &str,
        role: proposal::TextRole,
        frame: Rect,
        align: ButtonTextAlign,
        ink: Rgba,
    ) {
        self.label_draws.push((label.into(), frame, align));
        self.rich_draws
            .push((label.into(), frame, align, role, ink));
    }
    fn text_surface_host(&mut self) -> Option<&mut dyn TextSurfaceHost> {
        Some(self)
    }
    fn motion_context(&self) -> Option<tekes_ui_controls::ControlMotionContext> {
        self.clocked
            .then_some(tekes_ui_controls::ControlMotionContext {
                now: self.now,
                reduced_motion: self.reduced_motion,
            })
    }
    fn request_animation_frame(&mut self) {
        self.frames += 1;
    }
}
fn render(host: &mut ContentHost, text: &mut HostText) {
    host.render(
        &mut Scene::new(),
        text,
        Rect::new(0., 0., 640., 520.),
        Rect::new(0., 0., 640., 520.),
        Palette::from(Theme::LIGHT),
    )
    .unwrap();
}

#[test]
fn real_coretext_button_consumer_uses_shared_default_without_changing_action_policy() {
    for theme in Theme::ALL {
        for brand in 0..3 {
            for width in [180., 420.] {
                for unavailable in [None, Some(false), Some(true)] {
                    let mut button = Button::new("Apply · 确认 A😀B");
                    button.set_disabled(unavailable == Some(false));
                    button.set_loading(unavailable == Some(true));
                    let mut host =
                        ContentHost::new(Content::new(ComponentId(9701), button)).unwrap();
                    let mut text = HostText::default();
                    let frame = Rect::new(16., 16., width, 96.);
                    host.render(
                        &mut Scene::new(),
                        &mut text,
                        frame,
                        frame,
                        Palette::new(theme, brand).expect("registered Gallery brand"),
                    )
                    .unwrap();
                    assert_eq!(text.label_draws.len(), 1);
                    let (_, slot, alignment) = text.label_draws[0];
                    assert_eq!(alignment, ButtonTextAlign::default());
                    assert_eq!(slot.center().x, frame.center().x);
                    assert_eq!(
                        host.focus(Some(ComponentId(9701)), true),
                        unavailable.is_none()
                    );
                    host.event(&ContentEvent::Key {
                        key: ControlKey::Space,
                        down: true,
                    });
                    host.event(&ContentEvent::Key {
                        key: ControlKey::Space,
                        down: false,
                    });
                    assert_eq!(
                        host.get(ComponentId(9701))
                            .unwrap()
                            .component::<Button>()
                            .unwrap()
                            .activations(),
                        usize::from(unavailable.is_none())
                    );
                    let semantics = host
                        .get(ComponentId(9701))
                        .unwrap()
                        .component::<Button>()
                        .unwrap()
                        .semantics();
                    assert_eq!(semantics.name, "Apply · 确认 A😀B");
                    assert_eq!(semantics.disabled, unavailable.is_some());
                }
            }
        }
    }
}

#[test]
fn direct_link_and_real_view_share_disabled_observation_without_render_boundaries() {
    use tekes_ui_controls::{extended::Link, layout_view::LinkView};
    for theme in Theme::ALL {
        for brand in 0..3 {
            for width in [180., 420.] {
                for key in [
                    ControlKey::Space,
                    ControlKey::Escape,
                    ControlKey::Tab { reverse: false },
                    ControlKey::Tab { reverse: true },
                    ControlKey::Left,
                    ControlKey::Right,
                    ControlKey::Home,
                    ControlKey::End,
                ] {
                    for down in [false, true] {
                        let mut text = HostText::default();
                        let mut direct = Link::default();
                        let mut model = Link::default();
                        let mut view = LinkView::default();
                        let palette = Palette::new(theme, brand).expect("registered Gallery brand");
                        let label = "Read · 阅读 A😀B";
                        let measured = text.measure(label, proposal::TextRole::UiBody, width);
                        assert!(measured.width > 0. && measured.height > 0.);
                        let frame = Rect::new(12., 12., width, measured.height + 16.);
                        let mut scene = Scene::new();
                        let ink = tekes_ui_controls::extended::link_underline(
                            &mut scene,
                            frame,
                            palette,
                            direct.button.state,
                        );
                        text.draw(
                            &mut scene,
                            label,
                            proposal::TextRole::UiBody,
                            frame,
                            ButtonTextAlign::Leading,
                            ink,
                        );
                        view.render(
                            &mut scene,
                            &mut text,
                            &mut model,
                            label,
                            frame,
                            Some(frame),
                            palette,
                            proposal::TextRole::UiBody,
                        );
                        direct.pointer_down();
                        assert!(view.pointer_down(frame.center()));
                        direct.button.state.disabled = true;
                        model.button.state.disabled = true;
                        assert!(!direct.key(key, down));
                        assert!(!view.key(key, down, &mut model).consumed);
                        direct.button.state.disabled = false;
                        model.button.state.disabled = false;
                        assert!(!direct.pointer_up(true));
                        assert!(!view.pointer_up(frame.center(), &mut model));
                        direct.pointer_down();
                        assert!(view.pointer_down(frame.center()));
                        assert!(direct.pointer_up(true));
                        assert!(view.pointer_up(frame.center(), &mut model));
                        assert!(
                            text.label_draws
                                .iter()
                                .all(|(_, _, align)| *align == ButtonTextAlign::Leading)
                        );
                    }
                }
            }
        }
    }
}
fn key(host: &mut ContentHost, k: ControlKey, down: bool) {
    host.event(&ContentEvent::Key { key: k, down });
}

#[test]
fn independent_heterogeneous_list_preserves_mixed_children_and_isolates_row_action() {
    let mut fixture = scenarios::heterogeneous_list().unwrap();
    let mut text = HostText::default();
    render(&mut fixture.host, &mut text);
    let list = fixture.host.get(ids::LIST).unwrap().frame();
    let switch = fixture
        .host
        .get(ids::LIST_ROW_SWITCH)
        .unwrap()
        .component::<SwitchContent>()
        .unwrap()
        .view()
        .layout()
        .frame()
        .center();
    let old_height = fixture
        .host
        .get(ids::LIST_FIELD)
        .unwrap()
        .frame()
        .size
        .height;
    fixture.host.event(&ContentEvent::PointerDown(switch));
    fixture.host.event(&ContentEvent::PointerUp(switch));
    assert!(
        fixture
            .host
            .get(ids::LIST_ROW_SWITCH)
            .unwrap()
            .component::<SwitchContent>()
            .unwrap()
            .model()
            .checked
    );
    assert_eq!(
        fixture.row_activations.get(),
        0,
        "child Switch owns the event; parent row must not activate"
    );
    let row = fixture.host.get(ids::LIST_ROW).unwrap().frame();
    let row_background = Point::new(row.max_x() - 4., row.min_y() + row.size.height * 0.5);
    fixture.host.event(&ContentEvent::PointerUp(row_background));
    assert_eq!(
        fixture.row_activations.get(),
        0,
        "an unarmed release does not activate the row"
    );
    fixture
        .host
        .event(&ContentEvent::PointerDown(row_background));
    fixture.host.event(&ContentEvent::PointerUp(Point::new(
        row.max_x() + 12.,
        row_background.y,
    )));
    assert_eq!(
        fixture.row_activations.get(),
        0,
        "release outside the row cancels activation"
    );
    fixture
        .host
        .event(&ContentEvent::PointerDown(row_background));
    fixture.host.event(&ContentEvent::Cancel);
    fixture.host.event(&ContentEvent::PointerUp(row_background));
    assert_eq!(
        fixture.row_activations.get(),
        0,
        "cancellation clears the shared press state"
    );
    fixture
        .host
        .event(&ContentEvent::PointerDown(row_background));
    fixture.host.event(&ContentEvent::PointerUp(row_background));
    assert_eq!(
        fixture.row_activations.get(),
        1,
        "the row remains independently actionable outside the child hit target"
    );
    let field = fixture
        .host
        .get_mut(ids::LIST_FIELD)
        .unwrap()
        .component_mut::<TextFieldContent>()
        .unwrap();
    field.select(1, false);
    field.set_composition_preview("你", 1..1, None, vec![]);
    assert!(field.surface().marked().is_some());
    fixture
        .host
        .reorder(
            ids::LIST,
            &[
                ids::LIST_ROW,
                ids::LIST_MENU,
                ids::LIST_FIELD,
                ids::LIST_SWITCH,
                ids::LIST_BADGE,
                ids::LIST_TEXT,
            ],
        )
        .unwrap();
    render(&mut fixture.host, &mut text);
    let field = fixture
        .host
        .get(ids::LIST_FIELD)
        .unwrap()
        .component::<TextFieldContent>()
        .unwrap();
    assert!(field.surface().marked().is_some());
    assert!(field.surface().text().contains('你'));
    assert!(fixture.host.get(ids::LIST_FIELD).unwrap().frame().max_y() <= list.max_y() + 0.1);
    assert_ne!(
        fixture
            .host
            .get(ids::LIST_FIELD)
            .unwrap()
            .frame()
            .size
            .height,
        0.
    );
    assert_ne!(old_height, 0.);
    assert!(
        fixture
            .host
            .semantics()
            .iter()
            .any(|s| s.id == ids::LIST && s.semantics.role == ContentRole::List)
    );
}

#[test]
fn menu_keeps_its_semantic_keyboard_model_inside_heterogeneous_list() {
    let mut fixture = scenarios::heterogeneous_list().unwrap();
    let mut text = HostText::default();
    render(&mut fixture.host, &mut text);
    assert!(fixture.host.focus(Some(ids::LIST_MENU), true));
    key(&mut fixture.host, ControlKey::Enter, true);
    key(&mut fixture.host, ControlKey::Enter, false);
    render(&mut fixture.host, &mut text);
    assert!(
        fixture
            .host
            .get(ids::LIST_MENU)
            .unwrap()
            .component::<MenuContent>()
            .unwrap()
            .is_open()
    );
    key(&mut fixture.host, ControlKey::Down, true);
    key(&mut fixture.host, ControlKey::Enter, true);
    let menu = fixture
        .host
        .get(ids::LIST_MENU)
        .unwrap()
        .component::<MenuContent>()
        .unwrap();
    assert_eq!(menu.selected(), Some(1));
    assert!(!menu.is_open());
}

#[test]
fn consumer_defined_popover_owns_one_real_tree_with_layout_edit_focus_and_exit() {
    use tekes_ui_composition_consumer::popover_content as p;
    for theme in Theme::ALL {
        for brand in 0..3 {
            for width in [360., 720.] {
                let mut fixture = p::Scenario::new().unwrap();
                let mut text = HostText::default();
                text.enable_clock(false);
                let frame = Rect::new(0., 0., width, 640.);
                let palette = Palette::new(theme, brand).expect("registered Gallery brand");
                fixture
                    .host
                    .render(&mut Scene::new(), &mut text, frame, frame, palette)
                    .unwrap();
                assert!(!fixture.is_open());
                assert!(fixture.host.text_surface(p::EDITOR).is_none());
                fixture
                    .host
                    .accessibility_action(p::CALLER, None, AccessibilityAction::Press);
                fixture.process();
                fixture
                    .host
                    .render(&mut Scene::new(), &mut text, frame, frame, palette)
                    .unwrap();
                assert!(fixture.is_open());
                assert_eq!(fixture.host.focused(), Some(p::EDITOR));
                assert!(fixture.host.focused_text().is_some());
                text.advance_to(Duration::from_millis(200));
                fixture
                    .host
                    .render(&mut Scene::new(), &mut text, frame, frame, palette)
                    .unwrap();
                let point = fixture
                    .host
                    .get(p::SWITCH)
                    .unwrap()
                    .component::<SwitchContent>()
                    .unwrap()
                    .view()
                    .layout()
                    .frame()
                    .center();
                fixture.host.event(&ContentEvent::PointerDown(point));
                assert!(fixture.host.event(&ContentEvent::PointerUp(point)).changed);
                assert!(
                    fixture
                        .host
                        .get(p::SWITCH)
                        .unwrap()
                        .component::<SwitchContent>()
                        .unwrap()
                        .model()
                        .checked
                );
                assert_eq!(
                    fixture
                        .host
                        .get(p::OTHER)
                        .unwrap()
                        .component::<Button>()
                        .unwrap()
                        .activations(),
                    0
                );
                fixture.host.focus(Some(p::SWITCH), true);
                let mut focus_scene = Scene::new();
                fixture
                    .host
                    .render(&mut focus_scene, &mut text, frame, frame, palette)
                    .unwrap();
                let ring_width = if theme.is_increased() {
                    proposal::metric("stroke", "c-focus-width").unwrap()
                } else {
                    1.0
                };
                let ring_outset = if theme.is_increased() {
                    ring_width + proposal::metric("spacing", "c-focus-offset").unwrap()
                } else {
                    1.0
                };
                let focus_ink = palette
                    .color(if theme.is_increased() {
                        "border-focused"
                    } else {
                        "accent-outline"
                    })
                    .unwrap();
                let ring_frame = fixture
                    .host
                    .get(p::SWITCH)
                    .unwrap()
                    .component::<SwitchContent>()
                    .unwrap()
                    .view()
                    .layout()
                    .frame()
                    .inset(-ring_outset);
                let mut clips = vec![frame];
                let mut rings = 0;
                for primitive in focus_scene.primitives() {
                    match primitive {
                        tekes_ui_scene::Primitive::PushClip(rect) => {
                            clips.push(clips.last().unwrap().intersection(rect).unwrap_or_default())
                        }
                        tekes_ui_scene::Primitive::PopClip => {
                            clips.pop();
                        }
                        tekes_ui_scene::Primitive::Quad(q)
                            if q.rect == ring_frame
                                && q.border_width == ring_width
                                && q.border_color == focus_ink =>
                        {
                            assert_eq!(
                                q.rect.intersection(clips.last().unwrap()),
                                Some(q.rect),
                                "actual inherited clip must contain the entire focused Switch ring"
                            );
                            rings += 1;
                        }
                        _ => {}
                    }
                }
                assert_eq!(rings, 1);
                fixture.host.accessibility_action(
                    p::EDITOR,
                    None,
                    AccessibilityAction::SetValue("Edited owned draft · 你 A😀B".into()),
                );
                fixture.host.focus(Some(p::EDITOR), true);
                fixture.host.event(&ContentEvent::Preedit {
                    text: "ni".into(),
                    selection: 2..2,
                    replacement: None,
                    clauses: Vec::new(),
                });
                assert!(fixture.host.focused_text().unwrap().marked().is_some());
                fixture.escape();
                assert!(fixture.is_open(), "composing editor owns first Escape");
                fixture.escape();
                assert!(!fixture.is_open());
                assert_eq!(fixture.host.focused(), Some(p::CALLER));
                fixture
                    .host
                    .render(&mut Scene::new(), &mut text, frame, frame, palette)
                    .unwrap();
                assert!(
                    fixture.is_presented(),
                    "existing Popover presence keeps exit paint"
                );
                assert!(fixture.host.text_surface(p::EDITOR).is_none());
                assert!(
                    !fixture
                        .host
                        .semantics()
                        .iter()
                        .any(|n| n.id == p::EDITOR || n.id == p::SWITCH)
                );
                assert!(
                    !fixture
                        .host
                        .accessibility_action(p::SWITCH, None, AccessibilityAction::Press)
                        .activated
                );
                text.advance_to(Duration::from_millis(600));
                fixture
                    .host
                    .render(&mut Scene::new(), &mut text, frame, frame, palette)
                    .unwrap();
                assert!(!fixture.is_presented());
                fixture
                    .host
                    .accessibility_action(p::CALLER, None, AccessibilityAction::Press);
                fixture.process();
                fixture
                    .host
                    .render(&mut Scene::new(), &mut text, frame, frame, palette)
                    .unwrap();
                assert!(fixture.is_open());
                assert!(
                    fixture
                        .host
                        .get(p::EDITOR)
                        .unwrap()
                        .component::<TextFieldContent>()
                        .unwrap()
                        .surface()
                        .input()
                        .text()
                        .starts_with("Edited owned draft")
                );
                fixture.host.focus(Some(p::OTHER), true);
                fixture.escape();
                assert_eq!(
                    fixture.host.focused(),
                    Some(p::OTHER),
                    "nonmodal close must not steal newer outside focus"
                );
                fixture
                    .host
                    .accessibility_action(p::CALLER, None, AccessibilityAction::Press);
                fixture.process();
                fixture.host.remove(p::CALLER).unwrap();
                fixture
                    .host
                    .insert(
                        p::ROOT,
                        Content::new(p::CALLER, Button::new("Replacement caller")),
                    )
                    .unwrap();
                fixture.escape();
                assert_eq!(
                    fixture.host.focused(),
                    None,
                    "replacement caller cannot inherit return intent"
                );
                fixture
                    .host
                    .render(&mut Scene::new(), &mut text, frame, frame, palette)
                    .unwrap();
                fixture
                    .host
                    .accessibility_action(p::CALLER, None, AccessibilityAction::Press);
                fixture.process();
                assert!(fixture.is_open());
                fixture.deactivate();
                fixture.process();
                assert!(!fixture.is_open() && !fixture.is_presented());
                assert_eq!(
                    fixture.host.focused(),
                    None,
                    "deactivation cannot restore window focus"
                );
            }
        }
    }
}

#[test]
fn heterogeneous_menu_reconciles_trigger_availability_and_retained_unmount() {
    for theme in Theme::ALL {
        for brand in 0..3 {
            for width in [360., 720.] {
                for loading in [false, true] {
                    let mut fixture = scenarios::heterogeneous_list().unwrap();
                    let host = &mut fixture.host;
                    let mut text = HostText::default();
                    text.enable_clock(false);
                    let frame = Rect::new(0., 0., width, 640.);
                    let palette = Palette::new(theme, brand).expect("registered Gallery brand");
                    host.render(&mut Scene::new(), &mut text, frame, frame, palette)
                        .unwrap();
                    host.accessibility_action(
                        ids::LIST_FIELD,
                        None,
                        AccessibilityAction::SetValue("Retained draft · 草稿 A😀B".into()),
                    );
                    assert!(
                        host.accessibility_action(ids::LIST_MENU, None, AccessibilityAction::Press)
                            .consumed
                    );
                    host.render(&mut Scene::new(), &mut text, frame, frame, palette)
                        .unwrap();
                    text.advance_to(Duration::from_millis(200));
                    host.render(&mut Scene::new(), &mut text, frame, frame, palette)
                        .unwrap();
                    let point = host
                        .get(ids::LIST_MENU)
                        .unwrap()
                        .component::<MenuContent>()
                        .unwrap()
                        .popup_layout()
                        .unwrap()
                        .items[1]
                        .frame
                        .center();
                    host.event(&ContentEvent::PointerDown(point));
                    let menu = host
                        .get_mut(ids::LIST_MENU)
                        .unwrap()
                        .component_mut::<MenuContent>()
                        .unwrap();
                    menu.set_disabled(!loading);
                    menu.set_loading(loading);
                    let node = host
                        .semantics()
                        .into_iter()
                        .find(|n| n.id == ids::LIST_MENU)
                        .unwrap();
                    assert!(node.semantics.disabled && node.parts.is_empty());
                    assert_eq!(node.semantics.expanded, Some(false));
                    assert!(
                        !host
                            .accessibility_action(
                                ids::LIST_MENU,
                                Some(1),
                                AccessibilityAction::Press
                            )
                            .activated
                    );
                    assert!(!host.event(&ContentEvent::PointerUp(point)).activated);
                    host.render(&mut Scene::new(), &mut text, frame, frame, palette)
                        .unwrap();
                    assert_eq!(host.focused(), None);
                    let menu = host
                        .get_mut(ids::LIST_MENU)
                        .unwrap()
                        .component_mut::<MenuContent>()
                        .unwrap();
                    assert_eq!(menu.selected(), None);
                    assert!(!menu.is_open());
                    menu.set_disabled(false);
                    menu.set_loading(false);
                    assert!(!host.event(&ContentEvent::PointerUp(point)).activated);
                    assert!(
                        host.accessibility_action(ids::LIST_MENU, None, AccessibilityAction::Press)
                            .consumed
                    );
                    host.render(&mut Scene::new(), &mut text, frame, frame, palette)
                        .unwrap();
                    assert!(
                        host.accessibility_action(
                            ids::LIST_MENU,
                            Some(1),
                            AccessibilityAction::Press
                        )
                        .activated
                    );
                    assert_eq!(
                        host.get(ids::LIST_MENU)
                            .unwrap()
                            .component::<MenuContent>()
                            .unwrap()
                            .selected(),
                        Some(1)
                    );
                    let detached = host.remove(ids::LIST_MENU).unwrap();
                    assert!(
                        !detached
                            .component::<MenuContent>()
                            .unwrap()
                            .overlay_presented()
                    );
                    host.insert(ids::LIST, detached).unwrap();
                    host.render(&mut Scene::new(), &mut text, frame, frame, palette)
                        .unwrap();
                    let menu = host
                        .get(ids::LIST_MENU)
                        .unwrap()
                        .component::<MenuContent>()
                        .unwrap();
                    assert_eq!(
                        menu.selected(),
                        Some(1),
                        "unmount discards paint, not caller-owned selection"
                    );
                    assert!(!menu.overlay_presented() && menu.semantic_parts().is_empty());
                    assert_eq!(
                        host.get(ids::LIST_FIELD)
                            .unwrap()
                            .component::<TextFieldContent>()
                            .unwrap()
                            .surface()
                            .input()
                            .text(),
                        "Retained draft · 草稿 A😀B"
                    );
                    assert_eq!(
                        fixture.row_activations.get(),
                        0,
                        "menu must not activate its unrelated row"
                    );
                }
            }
        }
    }
}

#[test]
fn rich_dialog_uses_modal_focus_escape_restore_and_owned_form_state() {
    let mut host = scenarios::rich_dialog().unwrap();
    let mut text = HostText::default();
    render(&mut host, &mut text);
    assert!(host.focus(Some(ids::DIALOG_INVOKER), true));
    host.show_dialog(ids::DIALOG).unwrap();
    render(&mut host, &mut text);
    assert!(host.focused().is_some_and(|id| id != ids::DIALOG_INVOKER));
    assert!(
        host.plan_host_reveal(
            ids::DIALOG_FIELD,
            tekes_ui_controls::ScrollRevealOptions {
                placement: tekes_ui_controls::ScrollRevealPlacement::Centered,
                ..Default::default()
            },
            &[],
            HostRevealBudget::default()
        )
        .is_ok(),
        "the original Dialog and screen qualify the real Scroll body path and modal clip"
    );
    let field = host.focused_text().unwrap();
    assert!(!field.text().is_empty());
    let dialog = host
        .get(ids::DIALOG)
        .unwrap()
        .component::<DialogContent>()
        .unwrap()
        .modal_frame();
    assert!(dialog.size.width <= 460. && dialog.size.height <= 520.);
    key(&mut host, ControlKey::Escape, true);
    assert_eq!(host.focused(), Some(ids::DIALOG_INVOKER));
    render(&mut host, &mut text);
    assert_eq!(host.focused(), Some(ids::DIALOG_INVOKER));
    host.show_dialog(ids::DIALOG).unwrap();
    render(&mut host, &mut text);
    assert!(host.focused().is_some_and(|id| id != ids::DIALOG_INVOKER));
    let field = host
        .get_mut(ids::DIALOG_FIELD)
        .unwrap()
        .component_mut::<TextFieldContent>()
        .unwrap();
    field.select_all();
    field.set_composition_preview("新工作区", 4..4, None, vec![]);
    let preserved = field.surface().text().to_owned();
    host.close_dialog();
    render(&mut host, &mut text);
    host.show_dialog(ids::DIALOG).unwrap();
    render(&mut host, &mut text);
    assert_eq!(
        host.get(ids::DIALOG_FIELD)
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .surface()
            .input()
            .text(),
        preserved
    );
    assert!(host.focused_text().is_some());
}

#[test]
fn rich_dialog_validation_uses_field_error_and_preserves_marked_selection() {
    let mut host = scenarios::rich_dialog().unwrap();
    let mut text = HostText::default();
    host.show_dialog(ids::DIALOG).unwrap();
    render(&mut host, &mut text);
    let field = host
        .get_mut(ids::DIALOG_FIELD)
        .unwrap()
        .component_mut::<TextFieldContent>()
        .unwrap();
    field.select_all();
    field.insert_text("", None);
    field.set_composition_preview("", 0..0, None, vec![]);
    let marked = field.surface().marked();
    let selection = field.surface().input().selection();
    assert!(!scenarios::validate_dialog(&mut host));
    assert!(host.semantics().iter().any(|s| s.id == ids::DIALOG));
    let field = host
        .get(ids::DIALOG_FIELD)
        .unwrap()
        .component::<TextFieldContent>()
        .unwrap();
    assert_eq!(
        field.field().error.as_deref(),
        Some("Enter a workspace name.")
    );
    assert_eq!(field.surface().marked(), marked);
    assert_eq!(field.surface().input().selection(), selection);
    assert_eq!(host.focused(), Some(ids::DIALOG_FIELD));
    render(&mut host, &mut text);
    host.event(&ContentEvent::Commit {
        text: "新工作区".into(),
        replacement: None,
    });
    assert!(scenarios::validate_dialog(&mut host));
    assert_eq!(
        host.get(ids::DIALOG_FIELD)
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .field()
            .error,
        None
    );
    let value = host
        .get(ids::DIALOG_FIELD)
        .unwrap()
        .component::<TextFieldContent>()
        .unwrap()
        .surface()
        .input()
        .text()
        .to_owned();
    assert!(host.close_dialog());
    host.show_dialog(ids::DIALOG).unwrap();
    render(&mut host, &mut text);
    let field = host
        .get(ids::DIALOG_FIELD)
        .unwrap()
        .component::<TextFieldContent>()
        .unwrap();
    assert_eq!(field.surface().text(), value);
    assert_eq!(field.field().error, None);
}

#[test]
fn editable_fields_require_the_host_text_service_instead_of_a_fake_editor() {
    struct NoSurface;
    impl ButtonTextRenderer for NoSurface {
        fn measure(&mut self, _: &str, _: proposal::TextRole, _: f32) -> Size {
            Size::new(30., 20.)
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
    let mut host = scenarios::rich_dialog().unwrap();
    host.show_dialog(ids::DIALOG).unwrap();
    let result = host.render(
        &mut Scene::new(),
        &mut NoSurface,
        Rect::new(0., 0., 640., 520.),
        Rect::new(0., 0., 640., 520.),
        Palette::from(Theme::LIGHT),
    );
    assert_eq!(
        result,
        Err(CompositionError::MissingTextServices(ids::DIALOG_FIELD))
    );
}

#[test]
fn dialog_presence_exits_independently_of_semantics_and_honors_reduced_motion() {
    let mut host = scenarios::rich_dialog().unwrap();
    let mut text = HostText::default();
    text.enable_clock(false);
    render(&mut host, &mut text);
    assert!(host.focus(Some(ids::DIALOG_INVOKER), true));

    host.show_dialog(ids::DIALOG).unwrap();
    render(&mut host, &mut text);
    assert!(
        host.get(ids::DIALOG)
            .unwrap()
            .component::<DialogContent>()
            .unwrap()
            .is_open()
    );
    assert!(
        host.get(ids::DIALOG)
            .unwrap()
            .component::<DialogContent>()
            .unwrap()
            .is_presented()
    );
    assert!(text.frames > 0, "opening presence requests host frames");

    // Finish the entrance, then begin a clocked exit transition.
    text.advance_to(Duration::from_secs(1));
    render(&mut host, &mut text);
    assert!(host.close_dialog());
    assert_eq!(host.focused(), Some(ids::DIALOG_INVOKER));
    assert!(host.focused_text().is_none());
    assert!(
        !host
            .get(ids::DIALOG)
            .unwrap()
            .component::<DialogContent>()
            .unwrap()
            .is_open()
    );
    assert!(
        host.get(ids::DIALOG)
            .unwrap()
            .component::<DialogContent>()
            .unwrap()
            .is_presented()
    );
    assert!(host.semantics().iter().all(|node| node.id != ids::DIALOG));
    assert!(!host.focus(Some(ids::DIALOG_FIELD), true));
    assert_eq!(host.focused(), Some(ids::DIALOG_INVOKER));
    assert!(host.focused_text().is_none());

    let surfaces_before = text.visible_surfaces;
    text.advance_to(Duration::from_millis(1_010));
    render(&mut host, &mut text);
    assert!(
        text.visible_surfaces > surfaces_before,
        "exit frame rebuilds current TextSurface glyphs"
    );
    assert!(
        host.get(ids::DIALOG)
            .unwrap()
            .component::<DialogContent>()
            .unwrap()
            .is_presented()
    );
    assert!(host.needs_render());

    text.reduced_motion = true;
    text.advance_to(Duration::from_millis(1_020));
    render(&mut host, &mut text);
    let dialog = host
        .get(ids::DIALOG)
        .unwrap()
        .component::<DialogContent>()
        .unwrap();
    assert!(!dialog.is_open());
    assert!(
        !dialog.is_presented(),
        "reduced motion completes the exit immediately"
    );
    assert!(!dialog.needs_animation());
    assert!(!host.needs_render());
    assert_eq!(host.focused(), Some(ids::DIALOG_INVOKER));
}

#[test]
fn marked_cjk_preedit_escape_cancels_composition_before_modal_dismissal() {
    let mut host = scenarios::rich_dialog().unwrap();
    let mut text = HostText::default();
    host.focus(Some(ids::DIALOG_INVOKER), true);
    host.show_dialog(ids::DIALOG).unwrap();
    render(&mut host, &mut text);
    host.focus(Some(ids::DIALOG_FIELD), true);
    host.event(&ContentEvent::Preedit {
        text: "新しい".into(),
        selection: 3..3,
        clauses: std::iter::once(0..3).collect(),
        replacement: None,
    });
    assert!(host.focused_text().unwrap().marked().is_some());

    key(&mut host, ControlKey::Escape, true);
    assert!(
        host.get(ids::DIALOG)
            .unwrap()
            .component::<DialogContent>()
            .unwrap()
            .is_open()
    );
    assert_eq!(host.focused(), Some(ids::DIALOG_FIELD));
    assert!(host.focused_text().unwrap().marked().is_none());
    assert!(host.semantics().iter().any(|node| node.id == ids::DIALOG));

    key(&mut host, ControlKey::Escape, true);
    assert!(
        !host
            .get(ids::DIALOG)
            .unwrap()
            .component::<DialogContent>()
            .unwrap()
            .is_open()
    );
    assert_eq!(host.focused(), Some(ids::DIALOG_INVOKER));
}

#[test]
fn public_accessibility_actions_use_live_component_and_menu_part_state() {
    let mut fixture = scenarios::heterogeneous_list().unwrap();
    let host = &mut fixture.host;
    let mut text = HostText::default();
    render(host, &mut text);

    let set_value = host.accessibility_action(
        ids::LIST_FIELD,
        None,
        AccessibilityAction::SetValue("AX workspace".into()),
    );
    assert!(set_value.consumed && set_value.changed);
    assert!(
        host.focused_text().is_none(),
        "SetValue does not fabricate focus"
    );
    assert_eq!(
        host.get(ids::LIST_FIELD)
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .surface()
            .input()
            .text(),
        "AX workspace"
    );

    let toggle = host.accessibility_action(ids::LIST_SWITCH, None, AccessibilityAction::Press);
    assert!(toggle.consumed && toggle.activated);
    assert!(
        !host
            .get(ids::LIST_SWITCH)
            .unwrap()
            .component::<SwitchContent>()
            .unwrap()
            .model()
            .checked
    );

    let opened = host.accessibility_action(ids::LIST_MENU, None, AccessibilityAction::Press);
    assert!(opened.consumed && opened.changed);
    render(host, &mut text);
    let parts = host
        .semantics()
        .into_iter()
        .find(|node| node.id == ids::LIST_MENU)
        .unwrap()
        .parts;
    assert_eq!(parts.len(), 3);
    assert_eq!(
        parts
            .iter()
            .map(|part| part.semantics.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Personal", "Team", "Custom"]
    );
    assert!(
        parts
            .iter()
            .all(|part| part.frame.size.width > 0. && part.frame.size.height > 0.)
    );

    let selected = host.accessibility_action(ids::LIST_MENU, Some(1), AccessibilityAction::Press);
    assert!(selected.consumed && selected.activated);
    let menu = host
        .get(ids::LIST_MENU)
        .unwrap()
        .component::<MenuContent>()
        .unwrap();
    assert_eq!(menu.selected(), Some(1));
    assert_eq!(menu.semantics().value.as_deref(), Some("Team"));
    assert!(!menu.is_open());
    assert!(
        !host
            .accessibility_action(ids::LIST_MENU, Some(1), AccessibilityAction::Press)
            .consumed,
        "a stale menu part is rejected after close"
    );

    host.get_mut(ids::LIST_SWITCH)
        .unwrap()
        .component_mut::<SwitchContent>()
        .unwrap()
        .set_disabled(true);
    let disabled = host.accessibility_action(ids::LIST_SWITCH, None, AccessibilityAction::Press);
    assert!(!disabled.consumed);
    assert!(
        !host
            .get(ids::LIST_SWITCH)
            .unwrap()
            .component::<SwitchContent>()
            .unwrap()
            .model()
            .checked
    );
}

#[test]
fn accessibility_actions_respect_modal_scope_and_reject_closed_dialog_targets() {
    let mut host = scenarios::rich_dialog().unwrap();
    let mut text = HostText::default();
    render(&mut host, &mut text);
    host.focus(Some(ids::DIALOG_INVOKER), true);
    host.show_dialog(ids::DIALOG).unwrap();
    render(&mut host, &mut text);

    let background =
        host.accessibility_action(ids::DIALOG_INVOKER, None, AccessibilityAction::Press);
    assert!(
        !background.consumed,
        "modal scope rejects background invoker actions"
    );
    let set_value = host.accessibility_action(
        ids::DIALOG_FIELD,
        None,
        AccessibilityAction::SetValue("Saved through AX".into()),
    );
    assert!(set_value.consumed && set_value.changed);
    let value = host
        .get(ids::DIALOG_FIELD)
        .unwrap()
        .component::<TextFieldContent>()
        .unwrap()
        .surface()
        .input()
        .text()
        .to_owned();

    assert!(host.close_dialog());
    assert_eq!(host.focused(), Some(ids::DIALOG_INVOKER));
    assert!(
        !host
            .accessibility_action(
                ids::DIALOG_FIELD,
                None,
                AccessibilityAction::SetValue("stale".into()),
            )
            .consumed
    );
    assert_eq!(
        host.get(ids::DIALOG_FIELD)
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .surface()
            .input()
            .text(),
        value,
        "a closed dialog target cannot receive stale actions"
    );
}

#[test]
fn accessibility_text_selection_reuses_editor_graphemes_undo_and_composition_priority() {
    let mut host = scenarios::rich_dialog().unwrap();
    let mut text = HostText::default();
    host.show_dialog(ids::DIALOG).unwrap();
    render(&mut host, &mut text);
    let act =
        |host: &mut ContentHost, action| host.accessibility_action(ids::DIALOG_FIELD, None, action);
    assert!(
        act(
            &mut host,
            AccessibilityAction::SetValue("A😀e\u{301}中".into())
        )
        .consumed
    );
    assert!(act(&mut host, AccessibilityAction::SetSelection(2..4)).consumed);
    let input = host.text_surface(ids::DIALOG_FIELD).unwrap().input();
    assert_eq!(input.selection(), 1..5);
    assert_eq!(input.selected_text(), "😀e\u{301}");
    assert_eq!(host.focused(), Some(ids::DIALOG_FIELD));
    assert!(
        act(
            &mut host,
            AccessibilityAction::ReplaceSelectedText("你".into())
        )
        .consumed
    );
    assert_eq!(host.focused_text().unwrap().text(), "A你中");
    host.event(&ContentEvent::TextCommand(
        tekes_ui_controls::TextEditCommand::Undo,
    ));
    assert_eq!(host.focused_text().unwrap().text(), "A😀e\u{301}中");
    assert_eq!(host.focused_text().unwrap().input().selection(), 1..5);
    assert!(!act(&mut host, AccessibilityAction::SetSelection(0..999)).consumed);
    host.get_mut(ids::DIALOG_FIELD)
        .unwrap()
        .component_mut::<TextFieldContent>()
        .unwrap()
        .set_read_only(true);
    assert!(act(&mut host, AccessibilityAction::SetSelection(5..6)).consumed);
    assert!(
        !act(
            &mut host,
            AccessibilityAction::ReplaceSelectedText("x".into())
        )
        .consumed
    );
    host.get_mut(ids::DIALOG_FIELD)
        .unwrap()
        .component_mut::<TextFieldContent>()
        .unwrap()
        .set_read_only(false);
    host.event(&ContentEvent::Preedit {
        text: "pin".into(),
        selection: 3..3,
        clauses: Vec::new(),
        replacement: None,
    });
    let before = host.focused_text().unwrap().text().to_owned();
    for action in [
        AccessibilityAction::SetSelection(0..0),
        AccessibilityAction::SetValue("x".into()),
        AccessibilityAction::ReplaceSelectedText("x".into()),
    ] {
        assert!(!act(&mut host, action).consumed);
    }
    assert_eq!(host.focused_text().unwrap().text(), before);
    assert!(host.focused_text().unwrap().marked().is_some());
    host.event(&ContentEvent::TextCommand(
        tekes_ui_controls::TextEditCommand::Undo,
    ));
    assert_eq!(host.focused_text().unwrap().text(), "A😀e\u{301}中");
    assert_eq!(host.focused_text().unwrap().input().selection(), 5..6);
    assert!(host.focused_text().unwrap().marked().is_none());
    host.close_dialog();
    assert!(host.text_surface(ids::DIALOG_FIELD).is_none());
    assert!(!act(&mut host, AccessibilityAction::SetSelection(0..0)).consumed);
}

#[test]
fn input_blur_finalizes_the_draft_and_dialog_reopen_has_no_stale_composition() {
    let mut host = scenarios::rich_dialog().unwrap();
    let mut text = HostText::default();
    host.show_dialog(ids::DIALOG).unwrap();
    render(&mut host, &mut text);
    host.accessibility_action(
        ids::DIALOG_FIELD,
        None,
        AccessibilityAction::SetValue("draft".into()),
    );
    host.focus(Some(ids::DIALOG_FIELD), true);
    host.event(&ContentEvent::Preedit {
        text: "pin".into(),
        selection: 3..3,
        clauses: std::iter::once(0..3).collect(),
        replacement: None,
    });
    let visible = host.focused_text().unwrap().text().to_owned();
    host.close_dialog();
    assert!(host.focused_text().is_none());
    let input = host
        .get(ids::DIALOG_FIELD)
        .unwrap()
        .component::<TextFieldContent>()
        .unwrap()
        .surface()
        .input();
    assert_eq!(input.text(), visible);
    assert!(input.marked().is_none());
    host.show_dialog(ids::DIALOG).unwrap();
    render(&mut host, &mut text);
    assert!(host.focused_text().unwrap().marked().is_none());
    host.event(&ContentEvent::TextCommand(
        tekes_ui_controls::TextEditCommand::Undo,
    ));
    assert_eq!(host.focused_text().unwrap().text(), "draft");
}

#[test]
fn native_empty_preedit_restores_draft_and_releases_modal_tab_scope() {
    let mut host = scenarios::rich_dialog().unwrap();
    let mut text = HostText::default();
    host.show_dialog(ids::DIALOG).unwrap();
    render(&mut host, &mut text);
    host.accessibility_action(
        ids::DIALOG_FIELD,
        None,
        AccessibilityAction::SetValue("A😀B".into()),
    );
    host.accessibility_action(
        ids::DIALOG_FIELD,
        None,
        AccessibilityAction::SetSelection(1..3),
    );
    host.event(&ContentEvent::Preedit {
        text: "ni".into(),
        selection: 2..2,
        clauses: Vec::new(),
        replacement: None,
    });
    host.event(&ContentEvent::Preedit {
        text: "".into(),
        selection: 0..0,
        clauses: Vec::new(),
        replacement: None,
    });
    assert_eq!(host.focused_text().unwrap().text(), "A😀B");
    assert_eq!(host.focused_text().unwrap().input().selection(), 1..3);
    assert!(host.focused_text().unwrap().marked().is_none());
    key(&mut host, ControlKey::Tab { reverse: false }, true);
    assert_ne!(host.focused(), Some(ids::DIALOG_FIELD));
    assert!(
        host.accessibility_action(
            ids::DIALOG_FIELD,
            None,
            AccessibilityAction::SetValue("recovered".into())
        )
        .consumed
    );
}

#[test]
fn selection_validation_reaches_live_composition_semantics_without_disabling_the_value() {
    let (mut host, id) = scenarios::build_list();
    let mut text = HostText::default();
    host.get_mut(id)
        .unwrap()
        .component_mut::<SwitchContent>()
        .unwrap()
        .set_error(true);
    render(&mut host, &mut text);
    let checked = host
        .get(id)
        .unwrap()
        .component::<SwitchContent>()
        .unwrap()
        .model()
        .checked;
    assert!(
        host.semantics()
            .iter()
            .find(|node| node.id == id)
            .unwrap()
            .semantics
            .invalid
    );
    assert!(host.focus(Some(id), true));
    host.event(&ContentEvent::Key {
        key: ControlKey::Space,
        down: true,
    });
    host.event(&ContentEvent::Key {
        key: ControlKey::Space,
        down: false,
    });
    render(&mut host, &mut text);
    assert_ne!(
        host.get(id)
            .unwrap()
            .component::<SwitchContent>()
            .unwrap()
            .model()
            .checked,
        checked
    );
    let control = host
        .get_mut(id)
        .unwrap()
        .component_mut::<SwitchContent>()
        .unwrap();
    control.set_disabled(true);
    let value = control.is_checked();
    render(&mut host, &mut text);
    let semantic = host
        .semantics()
        .into_iter()
        .find(|node| node.id == id)
        .unwrap();
    assert!(semantic.semantics.invalid && semantic.semantics.disabled);
    host.event(&ContentEvent::Key {
        key: ControlKey::Space,
        down: true,
    });
    host.event(&ContentEvent::Key {
        key: ControlKey::Space,
        down: false,
    });
    let control = host
        .get_mut(id)
        .unwrap()
        .component_mut::<SwitchContent>()
        .unwrap();
    assert_eq!(control.is_checked(), value);
    control.set_error(false);
    render(&mut host, &mut text);
    assert!(
        !host
            .semantics()
            .iter()
            .find(|node| node.id == id)
            .unwrap()
            .semantics
            .invalid
    );
}

#[test]
fn input_family_reuses_composed_text_services_for_multiline_read_only_and_ime() {
    for multiline in [false, true] {
        let mut host = scenarios::rich_dialog().unwrap();
        let mut text = HostText::default();
        let field = host
            .get_mut(ids::DIALOG_FIELD)
            .unwrap()
            .component_mut::<TextFieldContent>()
            .unwrap();
        field.set_multiline(multiline);
        field.replace_value(
            "A😀e\u{301}中",
            tekes_ui_controls::ExternalSelection::Reset,
            tekes_ui_controls::ExternalUndo::Reset,
        );
        host.show_dialog(ids::DIALOG).unwrap();
        render(&mut host, &mut text);
        assert!(text.visible_surfaces > 0);
        assert_eq!(host.focused(), Some(ids::DIALOG_FIELD));
        assert!(
            host.accessibility_action(
                ids::DIALOG_FIELD,
                None,
                AccessibilityAction::SetSelection(2..4)
            )
            .consumed
        );
        assert_eq!(host.focused_text().unwrap().input().selection(), 1..5);
        assert!(
            host.event(&ContentEvent::Preedit {
                text: "输入".into(),
                selection: 2..2,
                clauses: vec![0..1, 1..2],
                replacement: None
            })
            .consumed
        );
        render(&mut host, &mut text);
        assert_eq!(host.focused_text().unwrap().marked(), Some(1..3));
        assert_eq!(host.focused_text().unwrap().clauses(), [0..1, 1..2]);
        assert!(
            host.event(&ContentEvent::Preedit {
                text: String::new(),
                selection: 0..0,
                clauses: vec![],
                replacement: None
            })
            .consumed
        );
        assert_eq!(host.focused_text().unwrap().text(), "A😀e\u{301}中");
        host.get_mut(ids::DIALOG_FIELD)
            .unwrap()
            .component_mut::<TextFieldContent>()
            .unwrap()
            .set_read_only(true);
        assert!(
            host.accessibility_action(
                ids::DIALOG_FIELD,
                None,
                AccessibilityAction::SetSelection(5..6)
            )
            .consumed
        );
        host.event(&ContentEvent::Commit {
            text: "x".into(),
            replacement: None,
        });
        host.event(&ContentEvent::Preedit {
            text: "pin".into(),
            selection: 3..3,
            clauses: vec![],
            replacement: None,
        });
        render(&mut host, &mut text);
        let input = host.focused_text().unwrap().input();
        assert_eq!(input.text(), "A😀e\u{301}中");
        assert_eq!(input.selection(), 5..6);
        assert!(input.marked().is_none());
        host.get_mut(ids::DIALOG_FIELD)
            .unwrap()
            .component_mut::<TextFieldContent>()
            .unwrap()
            .set_disabled(true);
        host.event(&ContentEvent::Commit {
            text: "y".into(),
            replacement: None,
        });
        render(&mut host, &mut text);
        assert_eq!(
            host.text_surface(ids::DIALOG_FIELD).unwrap().text(),
            "A😀e\u{301}中"
        );
    }
}

#[test]
fn input_pointer_contract_reuses_live_field_capture_in_a_modal_consumer() {
    for multiline in [false, true] {
        for read_only in [false, true] {
            let mut host = scenarios::rich_dialog().unwrap();
            let mut text = HostText::default();
            let field = host
                .get_mut(ids::DIALOG_FIELD)
                .unwrap()
                .component_mut::<TextFieldContent>()
                .unwrap();
            field.set_multiline(multiline);
            field.replace_value(
                "A😀 e\u{301} 中文 sample",
                tekes_ui_controls::ExternalSelection::Reset,
                tekes_ui_controls::ExternalUndo::Reset,
            );
            field.set_read_only(read_only);
            host.show_dialog(ids::DIALOG).unwrap();
            render(&mut host, &mut text);
            let point = host
                .text_surface(ids::DIALOG_FIELD)
                .unwrap()
                .inner()
                .center();
            let before = host
                .text_surface(ids::DIALOG_FIELD)
                .unwrap()
                .input()
                .text()
                .to_owned();
            host.event(&ContentEvent::PointerMove(point));
            let state = host
                .text_surface(ids::DIALOG_FIELD)
                .unwrap()
                .pointer_state(Some(point));
            assert!(state.hovered && !state.pressed);
            assert!(host.event(&ContentEvent::PointerDown(point)).consumed);
            assert!(
                host.text_surface(ids::DIALOG_FIELD)
                    .unwrap()
                    .pointer_state(None)
                    .pressed
            );
            let outside = Point::new(1500., 1500.);
            host.event(&ContentEvent::PointerMove(outside));
            let surface = host.text_surface(ids::DIALOG_FIELD).unwrap();
            let state = surface.pointer_state(Some(outside));
            assert!(!state.hovered && state.pressed);
            let selection = surface.input().selection();
            host.event(&ContentEvent::PointerUp(outside));
            let surface = host.text_surface(ids::DIALOG_FIELD).unwrap();
            assert!(!surface.pointer_state(Some(point)).pressed);
            assert_eq!(surface.input().selection(), selection);
            assert_eq!(surface.text(), before);
            assert_eq!(host.focused(), Some(ids::DIALOG_FIELD));
            host.event(&ContentEvent::PointerDown(point));
            host.event(&ContentEvent::Cancel);
            assert!(
                !host
                    .text_surface(ids::DIALOG_FIELD)
                    .unwrap()
                    .pointer_state(None)
                    .pressed
            );
            render(&mut host, &mut text);
        }
    }
}

#[test]
fn composed_reading_policy_keeps_history_and_keyboard_latest_does_not_steal_focus() {
    let mut host = scenarios::rich_dialog().unwrap();
    let mut text = HostText::default();
    let document: String = (0..100)
        .map(|i| format!("Paragraph {i}. 中文 reading remains anchored across streamed updates.\n"))
        .collect();
    let field = host
        .get_mut(ids::DIALOG_FIELD)
        .unwrap()
        .component_mut::<TextFieldContent>()
        .unwrap();
    assert!(field.reading.is_none());
    field.set_multiline(true);
    field.set_scroll_policy(
        tekes_ui_controls::ScrollPolicy::Disabled,
        tekes_ui_controls::ScrollPolicy::Auto,
    );
    field.replace_value(
        &document,
        tekes_ui_controls::ExternalSelection::Reset,
        tekes_ui_controls::ExternalUndo::Reset,
    );
    field.set_read_only(true);
    field.reading = Some(tekes_ui_controls::ReadingController::default());
    host.get_mut(ids::DIALOG_SAVE)
        .unwrap()
        .component_mut::<Button>()
        .unwrap()
        .set_label("Return to latest");
    host.show_dialog(ids::DIALOG).unwrap();
    render(&mut host, &mut text);
    let field = host
        .get_mut(ids::DIALOG_FIELD)
        .unwrap()
        .component_mut::<TextFieldContent>()
        .unwrap();
    field.follow_latest();
    field.append_text("\nFirst streamed update.");
    render(&mut host, &mut text);
    let surface = host.text_surface(ids::DIALOG_FIELD).unwrap();
    assert_eq!(surface.scroll().offset.y, surface.scroll().limit().y);
    let point = surface.inner().center();
    let scroll = host.event(&ContentEvent::Scroll {
        position: point,
        delta: Point::new(0., -80.),
        precise: true,
        begin: true,
        end: false,
        momentum: false,
        time: 1.,
    });
    assert!(scroll.consumed);
    let field = host
        .get_mut(ids::DIALOG_FIELD)
        .unwrap()
        .component_mut::<TextFieldContent>()
        .unwrap();
    assert!(!field.reading.as_ref().unwrap().is_following_latest());
    let offset = field.surface().scroll().offset.y;
    assert!(offset > 0. && offset < field.surface().scroll().limit().y);
    field.append_text("\nSecond streamed update while reading.");
    render(&mut host, &mut text);
    assert!(
        (host
            .text_surface(ids::DIALOG_FIELD)
            .unwrap()
            .scroll()
            .offset
            .y
            - offset)
            .abs()
            < 0.01
    );
    assert!(host.focus(Some(ids::DIALOG_SAVE), true));
    let latest = host.event(&ContentEvent::TextCommand(
        tekes_ui_controls::TextEditCommand::InsertNewline,
    ));
    assert!(latest.activated);
    let field = host
        .get_mut(ids::DIALOG_FIELD)
        .unwrap()
        .component_mut::<TextFieldContent>()
        .unwrap();
    field.follow_latest();
    render(&mut host, &mut text);
    assert_eq!(host.focused(), Some(ids::DIALOG_SAVE));
    let surface = host.text_surface(ids::DIALOG_FIELD).unwrap();
    assert_eq!(surface.scroll().offset.y, surface.scroll().limit().y);
    assert!(host.focus(Some(ids::DIALOG_FIELD), true));
    let field = host
        .get_mut(ids::DIALOG_FIELD)
        .unwrap()
        .component_mut::<TextFieldContent>()
        .unwrap();
    field.follow_latest();
    assert_eq!(host.focused(), Some(ids::DIALOG_FIELD));
    assert!(
        host.semantics()
            .iter()
            .any(|node| node.id == ids::DIALOG_SAVE
                && node.semantics.name == "Return to latest"
                && node.semantics.role == ContentRole::Button)
    );
    assert!(
        host.accessibility_action(ids::DIALOG_SAVE, None, AccessibilityAction::Press)
            .activated
    );
    let field = host
        .get_mut(ids::DIALOG_FIELD)
        .unwrap()
        .component_mut::<TextFieldContent>()
        .unwrap();
    field.follow_latest();
    assert_eq!(host.focused(), Some(ids::DIALOG_SAVE));
}

#[test]
fn ordinary_text_field_wheel_does_not_reveal_old_caret_or_enable_following() {
    let mut host = scenarios::rich_dialog().unwrap();
    let mut text = HostText::default();
    let field = host
        .get_mut(ids::DIALOG_FIELD)
        .unwrap()
        .component_mut::<TextFieldContent>()
        .unwrap();
    field.set_multiline(true);
    field.set_scroll_policy(
        tekes_ui_controls::ScrollPolicy::Disabled,
        tekes_ui_controls::ScrollPolicy::Auto,
    );
    field.replace_value(
        "Long document line.\n".repeat(100),
        tekes_ui_controls::ExternalSelection::Reset,
        tekes_ui_controls::ExternalUndo::Reset,
    );
    field.set_read_only(true);
    host.show_dialog(ids::DIALOG).unwrap();
    render(&mut host, &mut text);
    let point = host
        .text_surface(ids::DIALOG_FIELD)
        .unwrap()
        .inner()
        .center();
    assert!(
        host.event(&ContentEvent::Scroll {
            position: point,
            delta: Point::new(0., 90.),
            precise: true,
            begin: true,
            end: true,
            momentum: false,
            time: 1.
        })
        .consumed
    );
    let field = host
        .get(ids::DIALOG_FIELD)
        .unwrap()
        .component::<TextFieldContent>()
        .unwrap();
    assert!(field.surface().scroll().offset.y > 0.);
    assert!(field.reading.is_none());
    assert_eq!(field.surface().input().caret(), 0);
}

#[test]
fn real_editor_keeps_unsaved_input_and_retries_the_frozen_public_draft() {
    use tekes_ui_controls::DraftJournal;
    let mut host = scenarios::rich_dialog().unwrap();
    let mut text = HostText::default();
    host.show_dialog(ids::DIALOG).unwrap();
    render(&mut host, &mut text);
    let mut journal = DraftJournal::new(
        "consumer/account-A/settings",
        host.focused_text().unwrap().text().to_owned(),
    )
    .unwrap();
    let mut saved = None;
    let first = journal
        .begin_submission("request-1", |next| {
            saved = Some(next.clone());
            Ok(())
        })
        .unwrap();
    host.event(&ContentEvent::TextCommand(
        tekes_ui_controls::TextEditCommand::SelectAll,
    ));
    host.event(&ContentEvent::Commit {
        text: "new typing".into(),
        replacement: None,
    });
    let edit = host.focused_text().unwrap().text().to_owned();
    assert!(
        journal
            .edit(&edit, |_| Err(std::io::Error::other("storage unavailable")))
            .is_err()
    );
    assert_eq!(host.focused_text().unwrap().text(), "new typing");
    assert_eq!(journal.current().payload, first.draft.payload);
    journal
        .edit(&edit, |next| {
            saved = Some(next.clone());
            Ok(())
        })
        .unwrap();
    let disk = saved.unwrap();
    drop(journal);
    let mut journal = DraftJournal::restore(
        "consumer/account-A/settings",
        disk.current().clone(),
        disk.pending().to_vec(),
        disk.acknowledged(),
    )
    .unwrap();
    let retry = journal.retry_pending(|_| Ok(())).unwrap();
    assert_eq!(retry.draft, first.draft);
    assert_eq!(retry.idempotency_key, first.idempotency_key);
    assert!(
        journal
            .acknowledge(
                &first.draft.identity,
                first.draft.version,
                &first.request_id,
                |_| Ok(())
            )
            .unwrap()
    );
    assert!(!journal.is_acknowledged());
    assert_eq!(journal.current().payload, "new typing");
    assert!(
        !journal
            .acknowledge(
                &first.draft.identity,
                first.draft.version,
                &first.request_id,
                |_| Ok(())
            )
            .unwrap()
    );
    assert_eq!(host.focused_text().unwrap().text(), "new typing");
    render(&mut host, &mut text);
}

#[test]
fn rejected_root_removal_keeps_rich_dialog_real_input_preedit_and_focus() {
    let mut host = scenarios::rich_dialog().unwrap();
    let mut text = HostText::default();
    render(&mut host, &mut text);
    host.focus(Some(ids::DIALOG_INVOKER), true);
    host.show_dialog(ids::DIALOG).unwrap();
    render(&mut host, &mut text);
    host.focus(Some(ids::DIALOG_FIELD), true);
    host.event(&ContentEvent::Preedit {
        text: "候補".into(),
        selection: 1..1,
        replacement: Some(0..0),
        clauses: std::iter::once(0..2).collect(),
    });
    let input = host.focused_text().unwrap().input();
    let before = (input.text().to_owned(), input.selection(), input.marked());
    let semantics = host.semantics();
    let legacy_draw: fn(
        &tekes_ui_controls::TextSurface,
        &mut HostText,
        &mut Scene,
        Theme,
        bool,
        bool,
    ) = tekes_ui_controls::TextSurface::draw::<HostText>;
    legacy_draw(
        host.focused_text().unwrap(),
        &mut text,
        &mut Scene::new(),
        Theme::LIGHT,
        true,
        true,
    );
    assert!(matches!(
        host.remove(ids::DIALOG_SCREEN),
        Err(CompositionError::MissingId(_))
    ));
    assert!(
        host.get(ids::DIALOG)
            .unwrap()
            .component::<DialogContent>()
            .unwrap()
            .is_open()
    );
    assert_eq!(host.focused(), Some(ids::DIALOG_FIELD));
    let after = host.focused_text().unwrap().input();
    assert_eq!(after.text(), before.0);
    assert_eq!(after.selection(), before.1);
    assert_eq!(after.marked(), before.2);
    assert_eq!(host.semantics(), semantics);
    // A valid removal still dismisses and restores the stable invoker once.
    assert!(host.remove(ids::DIALOG).is_ok());
    assert_eq!(host.focused(), Some(ids::DIALOG_INVOKER));
    assert!(host.semantics().iter().all(|n| n.id != ids::DIALOG));
}

#[test]
fn native_text_backend_action_views_honor_model_changes_between_host_events() {
    use tekes_ui_controls::{
        Button,
        extended::{Link, SegmentedControl},
        layout_view::{LinkView, SegmentedControlView},
    };
    let mut text = HostText::default();
    let palette = Palette::from(Theme::LIGHT);
    let mut icon = Button::new(tekes_ui_scene::ImageId(1)).with_accessible_name("Create item");
    let icon_frame = Rect::new(0., 0., 40., 40.);
    icon.arrange(&mut text, icon_frame, icon_frame);
    icon.paint(
        &mut Scene::new(),
        &mut text,
        icon_frame,
        icon_frame,
        palette.into(),
    );
    assert!(
        icon.event(&ContentEvent::PointerDown(icon_frame.center()))
            .consumed
    );
    // Controlled application state arrives between pointer down and release.
    icon.set_loading(true);
    assert!(
        !icon
            .event(&ContentEvent::PointerUp(icon_frame.center()))
            .activated
    );
    assert!(icon.is_loading());
    icon.set_loading(false);
    icon.paint(
        &mut Scene::new(),
        &mut text,
        icon_frame,
        icon_frame,
        palette.into(),
    );
    assert!(
        !icon
            .event(&ContentEvent::PointerUp(icon_frame.center()))
            .activated
    );
    assert!(
        icon.event(&ContentEvent::PointerDown(icon_frame.center()))
            .consumed
    );
    assert!(
        icon.event(&ContentEvent::PointerUp(icon_frame.center()))
            .activated
    );
    let mut link = Link::default();
    let mut link_view = LinkView::default();
    let link_frame = Rect::new(60., 0., 240., 40.);
    link_view.render(
        &mut Scene::new(),
        &mut text,
        &mut link,
        "Read documentation",
        link_frame,
        None,
        palette,
        proposal::TextRole::UiBody,
    );
    assert!(link_view.pointer_down(link_frame.center()));
    link.button.state.disabled = true;
    assert!(!link_view.pointer_up(link_frame.center(), &mut link));
    assert!(link.button.state.disabled);
    assert!(
        !link_view
            .key(tekes_ui_controls::ControlKey::Enter, true, &mut link)
            .changed
    );
    link.button.state.disabled = false;
    link_view.render(
        &mut Scene::new(),
        &mut text,
        &mut link,
        "Read documentation",
        link_frame,
        None,
        palette,
        proposal::TextRole::UiBody,
    );
    assert!(!link_view.pointer_up(link_frame.center(), &mut link));
    let mut model = SegmentedControl::new(3);
    let mut view = SegmentedControlView::new(3);
    let frame = Rect::new(0., 60., 360., 40.);
    view.render(
        &mut Scene::new(),
        &mut text,
        &mut model,
        &["General", "Advanced", "Security"],
        frame,
        None,
        palette,
        proposal::TextRole::UiBody,
        false,
    );
    view.focus(1);
    assert!(
        view.key_event(tekes_ui_controls::ControlKey::Space, true, &mut model)
            .consumed
    );
    model.set_enabled(1, false);
    assert!(
        !view
            .key_event(tekes_ui_controls::ControlKey::Space, false, &mut model)
            .changed
    );
    model.set_enabled(1, true);
    view.focus(1);
    assert!(
        !view
            .key_event(tekes_ui_controls::ControlKey::Space, false, &mut model)
            .changed
    );
    assert_eq!(model.selected, 0);
}

#[test]
fn native_text_segment_group_availability_preserves_caller_choices() {
    use tekes_ui_controls::{extended::SegmentedControl, layout_view::SegmentedControlView};
    let mut text = HostText::default();
    let mut model = SegmentedControl::new(3);
    model.set_enabled(2, false);
    let mut view = SegmentedControlView::new(3);
    let frame = Rect::new(0., 0., 360., 40.);
    view.render(
        &mut Scene::new(),
        &mut text,
        &mut model,
        &["General", "Advanced", "Security"],
        frame,
        None,
        Theme::LIGHT.into(),
        proposal::TextRole::UiBody,
        false,
    );
    let point = view.layout().items[1].frame.center();
    assert_eq!(view.pointer_down(point), Some(1));
    view.set_disabled(true);
    view.render(
        &mut Scene::new(),
        &mut text,
        &mut model,
        &["General", "Advanced", "Security"],
        frame,
        None,
        Theme::LIGHT.into(),
        proposal::TextRole::UiBody,
        false,
    );
    assert_eq!(model.selected, 0);
    assert!(!model.is_enabled(2));
    assert!(view.pointer_up(point, &mut model).is_none());
    view.set_disabled(false);
    view.render(
        &mut Scene::new(),
        &mut text,
        &mut model,
        &["General", "Advanced", "Security"],
        frame,
        None,
        Theme::LIGHT.into(),
        proposal::TextRole::UiBody,
        false,
    );
    assert!(view.pointer_up(point, &mut model).is_none());
    assert_eq!(model.selected, 0);
    assert!(!model.is_enabled(2));
    assert_eq!(view.pointer_down(point), Some(1));
    assert_eq!(view.pointer_up(point, &mut model), Some(1));
}

#[test]
fn native_text_icon_defaults_resolve_shared_tokens_and_preserve_explicit_layout() {
    use tekes_ui_controls::Button;
    // The approved shared DS rule replaces compact/default presets and a
    // caller-supplied20px artwork size; explicit allocation remains supported.
    for scale in [1., 1.5] {
        let mut text = HostText {
            type_scale: scale,
            ..HostText::default()
        };
        let mut model = Button::new(tekes_ui_scene::ImageId(1)).with_accessible_name("Create item");
        let natural = model.measure(&mut text, Size::new(f32::MAX, f32::MAX)).size;
        let side = proposal::metric("size", "size-icon-standard").unwrap() * scale;
        let inset = proposal::metric("spacing", "space-relaxed").unwrap() * scale;
        let minimum = proposal::metric("size", "size-action-button").unwrap() * scale;
        assert_eq!(natural, Size::new(side + inset * 2., minimum));
        for frame in [
            Rect::new(4., 6., natural.width, natural.height),
            Rect::new(0., 0., 56. * scale, 48. * scale),
        ] {
            model.arrange(&mut text, frame, frame);
            let mut scene = Scene::new();
            model.paint(
                &mut scene,
                &mut text,
                frame,
                frame,
                Palette::from(Theme::LIGHT).into(),
            );
            assert_eq!(model.model().layout().unwrap().frame, frame);
            let icon = scene
                .primitives()
                .iter()
                .find_map(|p| match p {
                    tekes_ui_scene::Primitive::Image(image)
                        if image.image == tekes_ui_scene::ImageId(1) =>
                    {
                        Some(image.rect)
                    }
                    _ => None,
                })
                .expect("real image Button must retain its artwork");
            assert_eq!(icon.size, Size::new(side, side));
            assert_eq!(icon.center(), frame.center());
            assert!(
                model
                    .event(&ContentEvent::PointerDown(frame.center()))
                    .consumed
            );
            assert!(
                model
                    .event(&ContentEvent::PointerUp(frame.center()))
                    .activated
            );
        }
    }
}

#[test]
fn native_text_navigation_views_observe_availability_without_a_repaint() {
    use tekes_ui_controls::{
        extended::{Breadcrumb, Disclosure},
        layout_view::{BreadcrumbView, DisclosureView},
    };
    let mut text = HostText::default();
    let mut model = Disclosure::default();
    let mut view = DisclosureView::default();
    view.render(
        &mut Scene::new(),
        &mut text,
        &model,
        "Details",
        Rect::new(0., 0., 240., 40.),
        None,
        Theme::LIGHT.into(),
        proposal::TextRole::UiBody,
    );
    view.focus(true);
    model.disabled = true;
    assert!(!view.key_event(ControlKey::Space, true, &mut model).consumed);
    model.disabled = false;
    assert!(!view.key_event(ControlKey::Space, false, &mut model).changed);
    assert!(!model.open);
    assert!(view.key_event(ControlKey::Space, true, &mut model).consumed);
    assert!(view.key_event(ControlKey::Space, false, &mut model).changed);
    assert!(model.open);
    let model = Breadcrumb {
        items: vec!["Home".into(), "Docs".into(), "Current".into()],
    };
    let mut view = BreadcrumbView::default();
    view.render(
        &mut Scene::new(),
        &mut text,
        &model,
        &["Home", "Docs", "Current"],
        Rect::new(0., 50., 480., 40.),
        None,
        Theme::LIGHT.into(),
        proposal::TextRole::UiBody,
    );
    let point = view.layout().items[0].frame().center();
    assert_eq!(view.pointer_down(point), Some(0));
    view.set_disabled(true);
    assert!(view.pointer_up(point, &model).is_none());
    assert!(view.activate(0, &model).is_none());
    view.set_disabled(false);
    view.focus(0);
    assert_eq!(
        view.key_event(ControlKey::Space, true, &model),
        (false, None)
    );
    assert_eq!(view.activate(usize::MAX, &model), None);
    assert_eq!(model.items.len(), 3);
}

#[test]
fn retained_content_status_changes_cancel_hidden_ime_input_without_losing_the_draft() {
    use tekes_ui_composition_consumer::content_status::{self as c, Kind, Scenario, Status};
    for kind in [Kind::Tabs, Kind::Disclosure] {
        let mut scenario = Scenario::new(kind).unwrap();
        let mut text = HostText::default();
        if kind == Kind::Disclosure {
            scenario.set_open(true);
        }
        // Public Component callbacks can pass a borrowed dyn renderer into the
        // same existing View APIs; native text and motion capabilities survive.
        {
            let mut borrowed: &mut dyn ButtonTextRenderer = &mut text;
            scenario
                .host
                .render(
                    &mut Scene::new(),
                    &mut borrowed,
                    Rect::new(0., 0., 640., 520.),
                    Rect::new(0., 0., 640., 520.),
                    Theme::LIGHT.into(),
                )
                .unwrap();
        }
        assert!(scenario.host.focus(Some(c::EDITOR), true));
        assert!(
            scenario
                .host
                .accessibility_action(c::EDITOR, None, AccessibilityAction::SetSelection(2..5))
                .changed
        );
        let before = scenario
            .host
            .get(c::EDITOR)
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .surface()
            .input()
            .text()
            .to_owned();
        assert!(
            scenario
                .host
                .event(&ContentEvent::Preedit {
                    text: "未提交".into(),
                    selection: 0..3,
                    clauses: std::iter::once(0..3).collect(),
                    replacement: None
                })
                .consumed
        );
        let visible_draft = scenario
            .host
            .get(c::EDITOR)
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap()
            .surface()
            .input()
            .text()
            .to_owned();
        scenario.set_status(Status::Loading);
        assert!(
            !scenario
                .host
                .event(&ContentEvent::Commit {
                    text: "must not leak".into(),
                    replacement: None
                })
                .consumed
        );
        assert_eq!(scenario.host.focused(), None);
        assert!(scenario.host.focused_text().is_none());
        assert!(!scenario.host.semantics().iter().any(|n| n.id == c::EDITOR));
        scenario.set_status(Status::Ready);
        render(&mut scenario.host, &mut text);
        let field = scenario
            .host
            .get(c::EDITOR)
            .unwrap()
            .component::<TextFieldContent>()
            .unwrap();
        assert_eq!(field.surface().text(), visible_draft);
        assert_eq!(field.surface().input().selection(), 2..5);
        assert!(field.surface().marked().is_none());
        assert!(scenario.host.focus(Some(c::EDITOR), true));
        if kind == Kind::Tabs {
            scenario.select(1);
        } else {
            scenario.set_open(false);
        }
        assert!(
            !scenario
                .host
                .event(&ContentEvent::Commit {
                    text: "hidden panel".into(),
                    replacement: None
                })
                .consumed
        );
        assert_eq!(scenario.host.focused(), None);
        assert!(!scenario.visible());
        scenario.set_status(Status::Error);
        scenario.set_status(Status::Empty);
        assert!(
            !scenario.visible(),
            "content status never forces a panel open or changes tab selection"
        );
        if kind == Kind::Tabs {
            assert_eq!(scenario.selected(), 1);
            scenario.select(0);
        } else {
            scenario.set_open(true);
        }
        scenario.set_status(Status::Ready);
        render(&mut scenario.host, &mut text);
        assert_eq!(
            scenario
                .host
                .get(c::EDITOR)
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap()
                .surface()
                .input()
                .text(),
            visible_draft
        );
        assert!(scenario.host.focus(Some(c::EDITOR), true));
        assert!(
            scenario
                .host
                .event(&ContentEvent::TextCommand(
                    tekes_ui_controls::TextEditCommand::Undo
                ))
                .consumed
        );
        assert_eq!(
            scenario
                .host
                .get(c::EDITOR)
                .unwrap()
                .component::<TextFieldContent>()
                .unwrap()
                .surface()
                .input()
                .text(),
            before
        );
    }
}

#[test]
fn content_statuses_and_header_focus_are_independent_public_consumer_cases() {
    use tekes_ui_composition_consumer::content_status::{self as c, Kind, Scenario, Status};
    let mut cases = Vec::new();
    for kind in [Kind::Tabs, Kind::Disclosure] {
        for state in ["loading", "error", "empty", "loading+focus", "error+focus"] {
            for theme in Theme::ALL {
                for brand in 0..3 {
                    let palette = Palette::new(theme, brand).unwrap();
                    let mut scenario = Scenario::new(kind).unwrap();
                    let mut text = HostText::default();
                    text.enable_clock(true);
                    if kind == Kind::Disclosure {
                        scenario.set_open(true);
                    }
                    let status = match state.split('+').next().unwrap() {
                        "loading" => Status::Loading,
                        "error" => Status::Error,
                        _ => Status::Empty,
                    };
                    scenario.set_status(status);
                    let mut scene = Scene::new();
                    let run = || {
                        scenario
                            .host
                            .render(
                                &mut scene,
                                &mut text,
                                Rect::new(0., 0., 640., 520.),
                                Rect::new(0., 0., 640., 520.),
                                palette,
                            )
                            .unwrap();
                        if state.contains("focus") {
                            assert!(scenario.host.focus(Some(c::HEADER), true));
                        }
                        scenario
                            .host
                            .render(
                                &mut scene,
                                &mut text,
                                Rect::new(0., 0., 640., 520.),
                                Rect::new(0., 0., 640., 520.),
                                palette,
                            )
                            .unwrap();
                        let nodes = scenario.host.semantics();
                        let feedback = nodes.iter().find(|n| n.id == c::FEEDBACK).unwrap();
                        assert_eq!(feedback.semantics.name, status.label());
                        assert_eq!(feedback.semantics.invalid, status == Status::Error);
                        assert!(!nodes.iter().any(|n| n.id == c::EDITOR));
                        assert!(scenario.visible());
                        assert_eq!(scenario.selected(), 0);
                        assert_eq!(
                            scenario.host.focused(),
                            state.contains("focus").then_some(c::HEADER)
                        );
                        assert!(!scene.is_empty());
                    };
                    #[cfg(feature = "token-audit")]
                    let (_, reads) = tekes_ui_tokens::audit::capture(run);
                    #[cfg(not(feature = "token-audit"))]
                    let reads: Vec<(String, String)> = {
                        let mut run = run;
                        run();
                        Vec::new()
                    };
                    cases.push(serde_json::json!({"component":if kind==Kind::Tabs{"tui.tabs"}else{"tui.disclosure"},"content_state":state,"state_asserted":true,"theme":format!("{theme:?}"),"brand":brand,"lookups":reads}));
                }
            }
        }
    }
    assert_eq!(cases.len(), 120);
    if let Ok(path) = std::env::var("TEKESUI_CONTENT_STATUS_AUDIT_OUT") {
        std::fs::write(path,serde_json::to_vec_pretty(&serde_json::json!({"format":"tekesui-runtime-token-observation/1","complete":false,"scope":"Independent consumer using existing public TabsView/DisclosureView, Component::active, ContentHost and real Progress/Banner/EmptyState.6 required content states+4 combinations, four themes/three brands; no new builtin content adapter or status protocol.","excluded":["native input/AX","builtin Tabs/Disclosure Component adapter","compiled aliases","unexecuted paths"],"cases":cases})).unwrap()).unwrap();
    }
}

#[test]
fn public_choice_views_reject_old_pointer_mapping_with_real_text_services() {
    use tekes_ui_controls::{
        extended::{ComboBox, CommandPalette},
        layout_view::{ComboBoxView, CommandPaletteView},
    };
    let mut text = HostText::default();
    for palette in [false, true] {
        let mut combo = ComboBoxView::default();
        let mut commands = CommandPaletteView::default();
        let mut model = CommandPalette {
            combo: ComboBox {
                items: vec!["First choice".into(), "Second choice".into()],
                open: true,
                active: Some(0),
                ..Default::default()
            },
        };
        let mut scene = Scene::new();
        let anchor = Rect::new(16., 16., 240., 40.);
        let viewport = Rect::new(0., 0., 360., 320.);
        let layout = if palette {
            commands.render(
                &mut scene,
                &mut text,
                &mut model,
                anchor,
                viewport,
                None,
                Theme::LIGHT.into(),
                proposal::TextRole::UiBody,
                false,
            )
        } else {
            combo.render(
                &mut scene,
                &mut text,
                &mut model.combo,
                anchor,
                viewport,
                None,
                Theme::LIGHT.into(),
                proposal::TextRole::UiBody,
                false,
            )
        }
        .unwrap();
        // HostText supplies CoreText measurement but deliberately omits glyph
        // rasterization. Actual pixels are checked by the Gallery GPU receipt.
        assert!(layout.items[0].label_size.width > 0.);
        assert!(!scene.primitives().is_empty());
        let point = layout.items[0].frame.center();
        if palette {
            commands.pointer_down(point);
        } else {
            combo.pointer_down(point);
        }
        model.combo.items.clear();
        let selected = if palette {
            commands.pointer_up(point, &mut model)
        } else {
            combo.pointer_up(point, &mut model.combo)
        };
        assert_eq!(selected, None);
        assert_eq!(model.combo.selected, None);
        assert!(model.combo.query.is_empty());
    }
}

#[test]
fn public_menu_measurement_reserves_real_text_rows_without_a_paint_probe() {
    use tekes_ui_controls::{Menu, feedback_view::MenuView};
    let mut text = HostText::default();
    let labels = [
        "Open a recent project 项目計画",
        "Review changes in the workspace",
        "A final choice",
    ];
    let margin = proposal::metric("spacing", "space-regular").unwrap();
    for width in [180., 320.] {
        let size = MenuView::measure(
            &mut text,
            &labels,
            (width - margin * 2.).max(0.),
            proposal::TextRole::UiBody,
            false,
        );
        let mut menu = Menu::new(labels.len());
        menu.open = true;
        let mut view = MenuView::new_external();
        let layout = view
            .render_with_model(
                &mut menu,
                &mut Scene::new(),
                &mut text,
                &labels,
                Rect::new(16., 16., width - 32., 72.),
                Rect::new(0., 0., width, 1000.),
                None,
                Theme::LIGHT.into(),
                proposal::TextRole::UiBody,
                false,
            )
            .unwrap();
        assert_eq!(layout.popup.size, size);
        assert!(size.height > 0.);
        assert!(layout.popup.min_x() >= margin && layout.popup.max_x() <= width - margin);
        assert!(layout.popup.min_y() >= 88.);
        assert!(layout.items.iter().all(|item| item.visible.is_some()));
    }
}

#[test]
fn required_metadata_reaches_real_form_slots_and_preserves_editor_state() {
    use tekes_ui_composition_consumer::field_metadata::*;
    for theme in Theme::ALL {
        for width in [140., 344.] {
            let mut host = build().unwrap();
            let frame = Rect::new(8., 8., width, 1000.);
            let mut text = HostText::default();
            host.render(&mut Scene::new(), &mut text, frame, frame, theme.into())
                .unwrap();
            assert_eq!(
                host.focus_targets()
                    .into_iter()
                    .map(|(id, _)| id)
                    .collect::<Vec<_>>(),
                vec![NORMAL, ERROR]
            );
            for (id, value) in [
                (NORMAL, "Workspace"),
                (ERROR, "Existing"),
                (DISABLED, "Preserved"),
            ] {
                let field = host
                    .get(id)
                    .unwrap()
                    .component::<TextFieldContent>()
                    .unwrap();
                let layout = field.view().layout();
                let mark = layout.required_mark.unwrap();
                assert!(mark.size.width > 0.);
                let shaped_label = text.measure(
                    &field.field().label,
                    proposal::TextRole::UiBody,
                    layout.label.size.width,
                );
                assert!(
                    mark.min_x()
                        >= layout.label.min_x() + shaped_label.width.min(layout.label.size.width)
                            - 0.01
                );
                assert!(mark.max_x() <= frame.max_x() + 0.01);
                assert!(layout.slot.min_y() >= layout.label.max_y());
                assert!(layout.message.min_y() >= layout.slot.max_y());
                assert_eq!(field.surface().outer(), layout.slot);
                assert_eq!(field.surface().text(), value);
                assert_eq!(layout.has_error, id == ERROR);
                let semantics = field.semantics();
                assert_eq!(semantics.disabled, id == DISABLED);
                assert!(semantics.required);
                assert_eq!(semantics.invalid, id == ERROR);
                assert!(semantics.description.is_some());
            }
            assert!(!host.focus(Some(DISABLED), true));
            assert!(host.focus(Some(NORMAL), true));
        }
    }
}

#[test]
fn real_selection_views_observe_disabled_between_frames_before_parent_keys() {
    use tekes_ui_controls::{
        CheckState, Checkbox,
        extended::Switch,
        layout_view::{SelectionEvent, SwitchView},
    };
    for theme in Theme::ALL {
        for brand in 0..3 {
            for pointer in [false, true] {
                let palette = Palette::new(theme, brand).unwrap();
                let mut text = HostText::default();
                let mut checkbox = Checkbox::default();
                let mut switch = Switch::default();
                let mut switch_view = SwitchView::new();
                let mut scene = Scene::new();
                let check_frame = Rect::new(20., 20., 220., 48.);
                let switch_frame = Rect::new(20., 100., 220., 48.);
                let check = checkbox.render(
                    &mut scene,
                    &mut text,
                    "Keep draft",
                    check_frame,
                    None,
                    palette,
                    proposal::TextRole::UiBody,
                );
                switch_view.render_labeled(
                    &mut scene,
                    &mut text,
                    switch,
                    switch_frame,
                    None,
                    palette,
                    "Enable sync",
                );
                checkbox.button.state.focused = true;
                switch_view.focus(true);
                if pointer {
                    assert!(checkbox.pointer_down_at(check.frame.center()));
                    assert!(
                        switch_view.pointer_down(switch_view.layout().frame().center(), &switch)
                    );
                } else {
                    checkbox.key(ControlKey::Space, true);
                    switch_view.key(ControlKey::Space, true, &mut switch);
                }
                checkbox.button.state.disabled = true;
                switch.disabled = true;
                assert!(!checkbox.key(ControlKey::Tab { reverse: false }, true));
                assert_eq!(
                    switch_view.key(ControlKey::Tab { reverse: false }, true, &mut switch),
                    SelectionEvent::Ignored
                );
                checkbox.button.state.disabled = false;
                switch.disabled = false;
                assert!(!checkbox.pointer_up_at(check.frame.center()));
                assert!(!checkbox.key(ControlKey::Space, false));
                assert_ne!(
                    switch_view.pointer_up(switch_view.layout().frame().center(), &mut switch),
                    SelectionEvent::Changed
                );
                assert_ne!(
                    switch_view.key(ControlKey::Space, false, &mut switch),
                    SelectionEvent::Changed
                );
                assert_eq!(checkbox.checked, CheckState::Unchecked);
                assert!(!switch.checked);
                checkbox.key(ControlKey::Space, true);
                assert!(checkbox.key(ControlKey::Space, false));
                switch_view.key(ControlKey::Space, true, &mut switch);
                assert_eq!(
                    switch_view.key(ControlKey::Space, false, &mut switch),
                    SelectionEvent::Changed
                );
                assert_eq!(checkbox.checked, CheckState::Checked);
                assert!(switch.checked);
            }
        }
    }
}

#[test]
fn real_segmented_consumer_skips_disabled_boundaries_and_keeps_navigation_owned() {
    use tekes_ui_controls::{extended::SegmentedControl, layout_view::SegmentedControlView};
    for theme in Theme::ALL {
        for brand in 0..3 {
            for compact in [false, true] {
                for enabled in [
                    [true, true, false, false],
                    [false, true, true, false],
                    [true, false, true, false],
                    [false, true, false, true],
                ] {
                    let first = enabled.iter().position(|v| *v).unwrap();
                    let last = enabled.iter().rposition(|v| *v).unwrap();
                    let mut model = SegmentedControl::new(4);
                    for (i, value) in enabled.into_iter().enumerate() {
                        model.set_enabled(i, value);
                    }
                    model.selected = first;
                    let mut view = SegmentedControlView::new(4);
                    let mut text = HostText::default();
                    let labels = [
                        "General · 常规",
                        "Advanced · 高级",
                        "Privacy · 隐私",
                        "Disabled · 禁用",
                    ];
                    view.render(
                        &mut Scene::new(),
                        &mut text,
                        &mut model,
                        &labels,
                        Rect::new(8., 12., 600., 48.),
                        None,
                        Palette::new(theme, brand).expect("registered Gallery brand"),
                        proposal::TextRole::UiBody,
                        compact,
                    );
                    view.focus(first);
                    for (key, expected) in [(ControlKey::End, last), (ControlKey::Home, first)] {
                        let event = view.key_event(key, true, &mut model);
                        assert!(event.consumed);
                        assert!(event.changed);
                        assert_eq!(model.selected, expected);
                        let repeat = view.key_event(key, true, &mut model);
                        assert!(
                            repeat.consumed && !repeat.changed,
                            "unchanged boundary still owns navigation"
                        );
                        view.render(
                            &mut Scene::new(),
                            &mut text,
                            &mut model,
                            &labels,
                            Rect::new(8., 12., 600., 48.),
                            None,
                            Palette::new(theme, brand).expect("registered Gallery brand"),
                            proposal::TextRole::UiBody,
                            compact,
                        );
                        assert!(
                            text.label_draws
                                .iter()
                                .any(|(label, _, _)| label == labels[expected])
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn rich_dialog_inactive_host_motion_context_settles_without_replay_or_closing() {
    for closing in [false, true] {
        let mut host = scenarios::rich_dialog().unwrap();
        let mut text = HostText::default();
        text.enable_clock(false);
        render(&mut host, &mut text);
        host.show_dialog(ids::DIALOG).unwrap();
        render(&mut host, &mut text);
        text.advance_to(Duration::from_millis(40));
        render(&mut host, &mut text);
        if closing {
            host.close_dialog();
            render(&mut host, &mut text);
        }
        assert!(
            host.get(ids::DIALOG)
                .unwrap()
                .component::<DialogContent>()
                .unwrap()
                .needs_animation()
        );
        host.event(&ContentEvent::Cancel);
        // Same existing motion-context input as the native Window host. Cancel
        // itself cannot mean window inactivity: show_dialog also cancels input.
        text.reduced_motion = true;
        render(&mut host, &mut text);
        let dialog = host
            .get(ids::DIALOG)
            .unwrap()
            .component::<DialogContent>()
            .unwrap();
        assert!(!dialog.needs_animation());
        assert_eq!(dialog.is_open(), !closing);
        assert_eq!(host.focused(), None);
        text.reduced_motion = false;
        text.advance_to(Duration::from_millis(60));
        render(&mut host, &mut text);
        assert!(
            !host
                .get(ids::DIALOG)
                .unwrap()
                .component::<DialogContent>()
                .unwrap()
                .needs_animation()
        );
    }
}

#[test]
fn rich_dialog_restores_only_the_original_mounted_invoker() {
    for mutation in 0..6 {
        for escape in [false, true] {
            let mut host = scenarios::rich_dialog().unwrap();
            let mut text = HostText::default();
            render(&mut host, &mut text);
            host.focus(Some(ids::DIALOG_INVOKER), true);
            host.show_dialog(ids::DIALOG).unwrap();
            render(&mut host, &mut text);
            match mutation {
                1 => host
                    .reorder(ids::DIALOG_SCREEN, &[ids::DIALOG, ids::DIALOG_INVOKER])
                    .unwrap(),
                2 => host
                    .get_mut(ids::DIALOG_INVOKER)
                    .unwrap()
                    .component_mut::<Button>()
                    .unwrap()
                    .set_disabled(true),
                3 => {
                    host.remove(ids::DIALOG_INVOKER).unwrap();
                }
                4 => {
                    host.remove(ids::DIALOG_INVOKER).unwrap();
                    host.insert(
                        ids::DIALOG_SCREEN,
                        Content::new(ids::DIALOG_INVOKER, Button::new("Replacement invoker")),
                    )
                    .unwrap();
                }
                5 => {
                    let original = host.remove(ids::DIALOG_INVOKER).unwrap();
                    host.insert(ids::DIALOG_SCREEN, original).unwrap();
                }
                _ => {}
            }
            if escape {
                host.event(&ContentEvent::Key {
                    key: ControlKey::Escape,
                    down: true,
                });
            } else {
                assert!(host.close_dialog());
            }
            let expected = (mutation < 2).then_some(ids::DIALOG_INVOKER);
            assert_eq!(
                host.focused(),
                expected,
                "mutation={mutation}, escape={escape}"
            );
            render(&mut host, &mut text);
            assert_eq!(host.focused(), expected);
            assert!(host.focused_text().is_none());
            assert!(!host.close_dialog());
            assert_eq!(
                host.get(ids::DIALOG_FIELD)
                    .unwrap()
                    .component::<TextFieldContent>()
                    .unwrap()
                    .surface()
                    .input()
                    .text(),
                "Workspace"
            );
        }
    }
}

#[test]
fn consumer_popover_dismiss_owns_space_down_without_activating_another_control() {
    use tekes_ui_composition_consumer::popover_content as p;
    let mut fixture = p::Scenario::new().unwrap();
    let mut text = HostText::default();
    text.enable_clock(false);
    render(&mut fixture.host, &mut text);
    fixture
        .host
        .accessibility_action(p::CALLER, None, AccessibilityAction::Press);
    fixture.process();
    render(&mut fixture.host, &mut text);
    text.advance_to(Duration::from_millis(200));
    render(&mut fixture.host, &mut text);
    fixture.host.focus(Some(p::POPOVER), true);
    let down = fixture.host.event(&ContentEvent::Key {
        key: ControlKey::Space,
        down: true,
    });
    assert!(
        down.consumed,
        "focused dismiss owns Space down, not only its later activation"
    );
    assert!(fixture.is_open());
    let up = fixture.host.event(&ContentEvent::Key {
        key: ControlKey::Space,
        down: false,
    });
    fixture.process();
    assert!(up.consumed);
    assert!(!fixture.is_open());
    render(&mut fixture.host, &mut text);
    assert!(
        fixture.is_presented(),
        "ordinary Cancel on the closed focus owner must retain exit paint"
    );
    assert_eq!(fixture.host.focused(), Some(p::CALLER));
    assert_eq!(
        fixture
            .host
            .get(p::OTHER)
            .unwrap()
            .component::<Button>()
            .unwrap()
            .activations(),
        0
    );
}

#[test]
fn filtered_consumers_publish_original_keys_and_reject_old_filtered_slots() {
    use tekes_ui_composition_consumer::{combo_status as cb, command_status as cp};
    macro_rules! check {
        ($fixture:expr,$id:expr) => {{
            let mut fixture = $fixture;
            let mut text = HostText::default();
            render(&mut fixture.host, &mut text);
            fixture.host.focus(Some($id), true);
            key(&mut fixture.host, ControlKey::Enter, true);
            key(&mut fixture.host, ControlKey::Enter, false);
            render(&mut fixture.host, &mut text);
            fixture.host.accessibility_action(
                $id,
                None,
                AccessibilityAction::SetValue("Open".into()),
            );
            render(&mut fixture.host, &mut text);
            let original_keys = fixture
                .host
                .semantics()
                .into_iter()
                .find(|n| n.id == $id)
                .unwrap()
                .parts
                .iter()
                .map(|p| p.index)
                .collect::<Vec<_>>();
            fixture.host.accessibility_action(
                $id,
                None,
                AccessibilityAction::SetValue("Open settings".into()),
            );
            render(&mut fixture.host, &mut text);
            assert!(
                !fixture
                    .host
                    .accessibility_action($id, Some(0), AccessibilityAction::Press)
                    .activated,
                "an obsolete filtered-position key must not activate a different source row"
            );
            assert_eq!(original_keys, vec![1, 3]);
            assert_eq!(
                fixture
                    .host
                    .semantics()
                    .into_iter()
                    .find(|n| n.id == $id)
                    .unwrap()
                    .parts
                    .iter()
                    .map(|p| p.index)
                    .collect::<Vec<_>>(),
                vec![3]
            );
            assert!(
                !fixture
                    .host
                    .accessibility_action($id, Some(1), AccessibilityAction::Press)
                    .activated
            );
            assert!(
                fixture
                    .host
                    .accessibility_action($id, Some(3), AccessibilityAction::Press)
                    .activated
            );
            assert_eq!(fixture.query(), "Open settings");
        }};
    }
    let items = || {
        vec![
            "Close".into(),
            "Open file".into(),
            "Other".into(),
            "Open settings".into(),
        ]
    };
    check!(cb::Scenario::new(items()).unwrap(), cb::QUERY);
    check!(cp::Scenario::new(items()).unwrap(), cp::COMMAND);
}
#[test]
fn choice_family_consumers_draw_pending_exit_before_animation_has_started() {
    use tekes_ui_composition_consumer::{
        choice_status as cs, combo_status as cb, command_status as cp,
    };
    macro_rules! check {
        ($fixture:expr,$id:expr) => {{
            let mut fixture=$fixture;let mut text=HostText::default();text.enable_clock(false);render(&mut fixture.host,&mut text);fixture.host.focus(Some($id),true);key(&mut fixture.host,ControlKey::Enter,true);key(&mut fixture.host,ControlKey::Enter,false);render(&mut fixture.host,&mut text);text.advance_to(Duration::from_millis(200));
            let f=Rect::new(0.,0.,640.,520.);let mut open=Scene::new();fixture.host.render(&mut open,&mut text,f,f,Theme::LIGHT.into()).unwrap();
            let point=fixture.host.semantics().into_iter().find(|n|n.id==$id).unwrap().parts.first().unwrap().frame.center();
            let popup=open.primitives().iter().find_map(|p|match p {tekes_ui_scene::Primitive::Quad(q) if q.fill==Palette::from(Theme::LIGHT).color("surface-popover").unwrap() && q.rect.contains(point)=>Some(q.rect),_=>None}).expect("production menu surface");
            assert!(fixture.host.event(&ContentEvent::Key { key:ControlKey::Enter,down:true }).activated);
            assert!(fixture.host.semantics().into_iter().find(|n|n.id==$id).unwrap().parts.is_empty());
            assert!(fixture.is_presented(), "public presentation state includes pending exit");
            let mut exit=Scene::new();fixture.host.render(&mut exit,&mut text,f,f,Theme::LIGHT.into()).unwrap();
            assert!(exit.primitives().iter().any(|p|matches!(p,tekes_ui_scene::Primitive::Quad(q) if q.rect==popup)),"retained popup must paint once to start its exit");
        }};
    }
    let items = || vec!["Close".into(), "Open file".into(), "Other".into()];
    check!(cs::Scenario::new(items()).unwrap(), cs::CHOICE);
    check!(cb::Scenario::new(items()).unwrap(), cb::QUERY);
    check!(cp::Scenario::new(items()).unwrap(), cp::COMMAND);
}
#[test]
fn background_failure_stays_outside_candidate_content_in_all_choice_consumers() {
    use tekes_ui_composition_consumer::{
        choice_status as cs, combo_status as cb, command_status as cp, content_status::Status,
    };
    macro_rules! check {
        ($fixture:expr,$id:expr,$feedback:expr) => {{
            let mut fixture = $fixture;
            let mut text = HostText::default();
            render(&mut fixture.host, &mut text);
            fixture.host.focus(Some($id), true);
            key(&mut fixture.host, ControlKey::Enter, true);
            key(&mut fixture.host, ControlKey::Enter, false);
            fixture.set_status(Status::Error);
            render(&mut fixture.host, &mut text);
            let nodes = fixture.host.semantics();
            let feedback = nodes.iter().find(|n| n.id == $feedback).unwrap().frame;
            for part in &nodes.iter().find(|n| n.id == $id).unwrap().parts {
                assert!(
                    part.frame.intersection(&feedback).is_none(),
                    "background failure must remain readable while cached options stay open"
                );
            }
        }};
    }
    let items = || vec!["Close".into(), "Open file".into(), "Other".into()];
    check!(
        cs::Scenario::new(items()).unwrap(),
        cs::CHOICE,
        cs::FEEDBACK
    );
    check!(cb::Scenario::new(items()).unwrap(), cb::QUERY, cb::FEEDBACK);
    check!(
        cp::Scenario::new(items()).unwrap(),
        cp::COMMAND,
        cp::FEEDBACK
    );
}

#[test]
fn mixed_content_reflow_keeps_native_input_and_independent_composition() {
    use tekes_ui_composition_consumer::scroll_updates as s;
    let mut fixture = s::Scenario::new().unwrap();
    let mut text = HostText::default();
    text.enable_clock(false);
    render(&mut fixture.host, &mut text);
    fixture.host.focus(Some(s::COMPOSER), true);
    fixture.host.event(&ContentEvent::Preedit {
        text: "ni".into(),
        selection: 2..2,
        clauses: std::iter::once(0..2).collect(),
        replacement: None,
    });
    let before = {
        let input = fixture.host.focused_text().unwrap().input();
        (input.text().to_owned(), input.marked(), input.selection())
    };
    let scroll_frame = fixture.host.get(s::SCROLLER).unwrap().frame();
    let position = scroll_frame.center();
    let scroll = fixture
        .host
        .get_mut(s::SCROLLER)
        .unwrap()
        .component_mut::<ScrollContent>()
        .unwrap();
    scroll.scroll_by(0., 100.);
    fixture.host.event(&ContentEvent::Scroll {
        position,
        delta: Point::new(0., 20.),
        precise: true,
        begin: true,
        end: false,
        momentum: false,
        time: 1.,
    });
    let offset = fixture
        .host
        .get(s::SCROLLER)
        .unwrap()
        .component::<ScrollContent>()
        .unwrap()
        .scroll()
        .offset
        .y;
    fixture.toggle_top();
    fixture.append().unwrap();
    let f = Rect::new(0., 0., 360., 460.);
    fixture
        .host
        .render(&mut Scene::new(), &mut text, f, f, Theme::LIGHT.into())
        .unwrap();
    let scroll = &fixture
        .host
        .get(s::SCROLLER)
        .unwrap()
        .component::<ScrollContent>()
        .unwrap()
        .scroll();
    assert!(
        scroll.needs_animation(),
        "real composed ScrollContent retains gesture through text reflow"
    );
    assert_eq!(scroll.offset.y, offset);
    fixture.host.event(&ContentEvent::Scroll {
        position: fixture.host.get(s::SCROLLER).unwrap().frame().center(),
        delta: Point::new(0., 12.),
        precise: true,
        begin: false,
        end: false,
        momentum: true,
        time: 1.01,
    });
    let scroll = &fixture
        .host
        .get(s::SCROLLER)
        .unwrap()
        .component::<ScrollContent>()
        .unwrap()
        .scroll();
    assert_eq!(scroll.offset.y, offset + 12.);
    assert_eq!(fixture.host.focused(), Some(s::COMPOSER));
    let after = fixture.host.focused_text().unwrap().input();
    assert_eq!(after.text(), before.0);
    assert_eq!(after.marked(), before.1);
    assert_eq!(after.selection(), before.2);
    fixture.host.cancel();
    assert!(
        !fixture
            .host
            .get(s::SCROLLER)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .scroll()
            .needs_animation()
    );
}

#[test]
fn mixed_content_return_survives_append_but_unmount_ends_input_ownership() {
    use tekes_ui_composition_consumer::scroll_updates as s;
    let mut fixture = s::Scenario::new().unwrap();
    let mut text = HostText::default();
    render(&mut fixture.host, &mut text);
    let position = fixture.host.get(s::SCROLLER).unwrap().frame().center();
    fixture.host.event(&ContentEvent::Scroll {
        position,
        delta: Point::new(0., -60.),
        precise: true,
        begin: true,
        end: true,
        momentum: false,
        time: 1.,
    });
    let before = fixture
        .host
        .get(s::SCROLLER)
        .unwrap()
        .component::<ScrollContent>()
        .unwrap()
        .scroll()
        .overscroll;
    assert!(before.y < 0.);
    fixture.append().unwrap();
    render(&mut fixture.host, &mut text);
    assert_eq!(
        fixture
            .host
            .get(s::SCROLLER)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .scroll()
            .overscroll,
        before
    );
    let retained = fixture.host.remove(s::SCROLLER).unwrap();
    let scroll = &retained.component::<ScrollContent>().unwrap().scroll();
    assert_eq!(scroll.overscroll, Point::default());
    assert!(!scroll.needs_animation());
    assert!(fixture.host.get(s::COMPOSER).is_some());
}

#[test]
fn structured_content_prepend_and_reflow_keep_real_composer_and_stable_item() {
    use tekes_ui_composition_consumer::scroll_updates as s;
    let mut fixture = s::Scenario::reading_document().unwrap();
    let mut version = fixture.attach_reading("A", 1).unwrap();
    let mut text = HostText::default();
    let f = Rect::new(0., 0., 520., 360.);
    fixture
        .host
        .render(&mut Scene::new(), &mut text, f, f, Theme::LIGHT.into())
        .unwrap();
    fixture.host.focus(Some(s::COMPOSER), true);
    fixture.event(&ContentEvent::Preedit {
        text: "ni".into(),
        selection: 2..2,
        clauses: std::iter::once(0..2).collect(),
        replacement: None,
    });
    let input = fixture.host.focused_text().unwrap().input();
    let before = (input.text().to_owned(), input.marked(), input.selection());
    let target = ComponentId(9730);
    let delta = fixture.host.get(target).unwrap().frame().min_y()
        - fixture.host.get(s::SCROLLER).unwrap().frame().min_y()
        + 8.;
    fixture
        .host
        .get_mut(s::SCROLLER)
        .unwrap()
        .component_mut::<ScrollContent>()
        .unwrap()
        .scroll_by(0., delta);
    fixture
        .host
        .render(&mut Scene::new(), &mut text, f, f, Theme::LIGHT.into())
        .unwrap();
    let anchored = fixture
        .host
        .get(s::SCROLLER)
        .unwrap()
        .component::<ScrollContent>()
        .unwrap()
        .reading_result()
        .unwrap()
        .anchor
        .clone();
    assert_eq!(anchored, ContentReadingAnchorUpdate::Preserved(target));
    let old_y = fixture.host.get(target).unwrap().frame().min_y();
    let stale = version.clone();
    version = fixture.insert_versioned(&version, true).unwrap();
    version = fixture.insert_versioned(&version, true).unwrap();
    fixture
        .host
        .render(&mut Scene::new(), &mut text, f, f, Theme::LIGHT.into())
        .unwrap();
    assert!((fixture.host.get(target).unwrap().frame().min_y() - old_y).abs() <= 1.);
    version = fixture.toggle_top_versioned(&version).unwrap();
    version = fixture.insert_versioned(&version, false).unwrap();
    let next_revision = version.revision() + 1;
    let items = fixture.item_keys();
    let (v, ()) = fixture
        .host
        .update_scroll_reading_document(s::SCROLLER, &version, next_revision, items, |h| {
            h.get_mut(s::PANEL_TEXT)
                .unwrap()
                .component_mut::<TextContent>()
                .unwrap()
                .set_text("Expanded nested panel · 新内容\n".repeat(6));
        })
        .unwrap();
    version = v;
    text.type_scale = 1.5;
    let narrow = Rect::new(0., 0., 360., 420.);
    fixture
        .host
        .render(
            &mut Scene::new(),
            &mut text,
            narrow,
            narrow,
            Theme::DARK.into(),
        )
        .unwrap();
    let scroll = fixture
        .host
        .get(s::SCROLLER)
        .unwrap()
        .component::<ScrollContent>()
        .unwrap();
    assert_eq!(
        scroll.reading_result().unwrap().anchor,
        ContentReadingAnchorUpdate::Preserved(target)
    );
    assert_eq!(scroll.reading_document_version(), Some(&version));
    assert!(!scroll.is_following_latest());
    assert_eq!(fixture.host.focused(), Some(s::COMPOSER));
    let input = fixture.host.focused_text().unwrap().input();
    assert_eq!(
        (input.text().to_owned(), input.marked(), input.selection()),
        before
    );
    let keys = fixture.item_keys();
    assert_eq!(
        fixture.insert_versioned(&stale, false),
        Err(tekes_ui_controls::ReadingUpdateError::StaleRevision)
    );
    assert_eq!(fixture.item_keys(), keys);
}

#[test]
fn return_latest_pointer_and_ax_preserve_editor_ime_but_explicit_keyboard_focus_remains() {
    use tekes_ui_composition_consumer::scroll_updates as s;
    for ax in [false, true] {
        let mut fixture = s::Scenario::reading_document().unwrap();
        fixture.attach_reading("A", 1).unwrap();
        let mut text = HostText::default();
        render(&mut fixture.host, &mut text);
        fixture.host.focus(Some(s::COMPOSER), true);
        fixture.event(&ContentEvent::Preedit {
            text: "ni".into(),
            selection: 2..2,
            clauses: std::iter::once(0..2).collect(),
            replacement: None,
        });
        let input = fixture.host.focused_text().unwrap().input();
        let before = (input.text().to_owned(), input.marked(), input.selection());
        if ax {
            assert!(
                fixture
                    .accessibility_action(s::LATEST, AccessibilityAction::Press)
                    .activated
            );
        } else {
            let point = fixture.host.get(s::LATEST).unwrap().frame().center();
            fixture.event(&ContentEvent::PointerDown(point));
            assert!(fixture.event(&ContentEvent::PointerUp(point)).activated);
        }
        render(&mut fixture.host, &mut text);
        assert_eq!(
            fixture.host.focused(),
            Some(s::COMPOSER),
            "auxiliary action must not blur the IME owner"
        );
        let input = fixture.host.focused_text().unwrap().input();
        assert_eq!(
            (input.text().to_owned(), input.marked(), input.selection()),
            before
        );
        assert!(
            fixture
                .host
                .get(s::SCROLLER)
                .unwrap()
                .component::<ScrollContent>()
                .unwrap()
                .is_following_latest()
        );
        assert!(
            fixture
                .host
                .focus_targets()
                .iter()
                .any(|(id, _)| *id == s::LATEST)
        );
        assert!(
            !fixture
                .accessibility_action(s::LATEST, AccessibilityAction::Focus)
                .consumed,
            "active IME preedit rejects cross-owner accessibility focus"
        );
        assert_eq!(fixture.host.focused(), Some(s::COMPOSER));
        let input = fixture.host.focused_text().unwrap().input();
        assert_eq!(
            (input.text().to_owned(), input.marked(), input.selection()),
            before
        );
        assert!(fixture.event(&ContentEvent::Unmark).consumed);
        assert!(fixture.host.focused_text().unwrap().marked().is_none());
        fixture.accessibility_action(s::LATEST, AccessibilityAction::Focus);
        assert_eq!(fixture.host.focused(), Some(s::LATEST));
    }
}

#[test]
fn structured_reorder_preserves_a_real_inline_editor_and_its_active_composition() {
    use tekes_ui_composition_consumer::scroll_updates as s;
    let mut fixture = s::Scenario::reading_document().unwrap();
    let version = fixture.attach_reading("A", 1).unwrap();
    let mut text = HostText::default();
    let f = Rect::new(0., 0., 520., 360.);
    fixture
        .host
        .render(&mut Scene::new(), &mut text, f, f, Theme::LIGHT.into())
        .unwrap();
    fixture.host.focus(Some(s::INLINE_EDITOR), true);
    fixture.event(&ContentEvent::Preedit {
        text: "ni".into(),
        selection: 2..2,
        clauses: std::iter::once(0..2).collect(),
        replacement: None,
    });
    fixture
        .host
        .render(&mut Scene::new(), &mut text, f, f, Theme::LIGHT.into())
        .unwrap();
    let anchor = fixture
        .host
        .get(s::SCROLLER)
        .unwrap()
        .component::<ScrollContent>()
        .unwrap()
        .reading_result()
        .unwrap()
        .anchor
        .clone();
    let anchored = match anchor {
        ContentReadingAnchorUpdate::Preserved(id) => id,
        other => panic!("{other:?}"),
    };
    let y = fixture.host.get(anchored).unwrap().frame().min_y();
    let input = fixture.host.focused_text().unwrap().input();
    let before = (input.text().to_owned(), input.marked(), input.selection());
    let version = fixture.insert_versioned(&version, true).unwrap();
    let mut order = fixture.item_keys();
    order.retain(|id| *id != s::PANEL);
    order.insert(12, s::PANEL);
    fixture
        .host
        .update_scroll_reading_document(
            s::SCROLLER,
            &version,
            version.revision() + 1,
            order.clone(),
            |h| h.reorder(s::ITEMS, &order).unwrap(),
        )
        .unwrap();
    fixture
        .host
        .render(&mut Scene::new(), &mut text, f, f, Theme::LIGHT.into())
        .unwrap();
    assert_eq!(fixture.host.focused(), Some(s::INLINE_EDITOR));
    let input = fixture.host.focused_text().unwrap().input();
    assert_eq!(
        (input.text().to_owned(), input.marked(), input.selection()),
        before
    );
    assert!((fixture.host.get(anchored).unwrap().frame().min_y() - y).abs() <= 1.);
}

#[test]
fn existing_single_surface_latest_actions_share_the_focus_preservation_contract() {
    use tekes_ui_composition_consumer::{reading_prepend as p, reading_stream as s};
    fn check(host: &mut ContentHost, editor: ComponentId, latest: ComponentId) {
        let mut text = HostText::default();
        render(host, &mut text);
        host.focus(Some(editor), true);
        host.event(&ContentEvent::Preedit {
            text: "ni".into(),
            selection: 2..2,
            clauses: std::iter::once(0..2).collect(),
            replacement: None,
        });
        let input = host.focused_text().unwrap().input();
        let before = (input.text().to_owned(), input.marked(), input.selection());
        assert!(
            host.accessibility_action(latest, None, AccessibilityAction::Press)
                .activated
        );
        assert_eq!(host.focused(), Some(editor));
        let input = host.focused_text().unwrap().input();
        assert_eq!(
            (input.text().to_owned(), input.marked(), input.selection()),
            before
        );
        assert!(host.focus_targets().iter().any(|(id, _)| *id == latest));
    }
    let (mut stream, _) = s::build().unwrap();
    check(&mut stream, s::COMPOSER, s::LATEST);
    let mut prepend = p::ReadingFixture::new();
    check(&mut prepend.controls, p::EDITOR, p::LATEST);
}

#[test]
fn real_mixed_documents_restore_a_b_a_intent_and_reject_old_callbacks_without_blurring_composer() {
    use tekes_ui_composition_consumer::scroll_updates as s;
    let mut fixture = s::Scenario::reading_document().unwrap();
    let a = fixture.attach_reading("A", 1).unwrap();
    let a_keys = fixture.item_keys();
    let mut text = HostText::default();
    let f = Rect::new(0., 0., 520., 360.);
    fixture
        .host
        .render(&mut Scene::new(), &mut text, f, f, Theme::LIGHT.into())
        .unwrap();
    fixture.host.focus(Some(s::COMPOSER), true);
    fixture.event(&ContentEvent::Preedit {
        text: "ni".into(),
        selection: 2..2,
        clauses: std::iter::once(0..2).collect(),
        replacement: None,
    });
    let scroll = fixture
        .host
        .get_mut(s::SCROLLER)
        .unwrap()
        .component_mut::<ScrollContent>()
        .unwrap();
    let dy = scroll.scroll().limit().y * 0.5;
    scroll.scroll_by(0., dy);
    fixture
        .host
        .render(&mut Scene::new(), &mut text, f, f, Theme::LIGHT.into())
        .unwrap();
    let item = match fixture
        .host
        .get(s::SCROLLER)
        .unwrap()
        .component::<ScrollContent>()
        .unwrap()
        .reading_result()
        .unwrap()
        .anchor
    {
        ContentReadingAnchorUpdate::Preserved(id) => id,
        ref other => panic!("{other:?}"),
    };
    let y = fixture.host.get(item).unwrap().frame().min_y();
    let input = fixture.host.focused_text().unwrap().input();
    let before = (input.text().to_owned(), input.marked(), input.selection());
    let mut b_content = vec![Content::new(
        ComponentId(12000),
        StackContent::vertical(
            8.,
            vec![
                Content::new(ComponentId(12001), TextContent::new("Document B panel")),
                Content::new(ComponentId(12002), Button::new("Open details")),
                Content::new(ComponentId(12003), SwitchContent::new("Keep details", true)),
            ],
        ),
    )];
    for i in 0..24 {
        b_content.push(Content::new(
            ComponentId(12100 + i),
            TextContent::new(format!(
                "B {i:02} · independent mixed document 中文 text and controls"
            )),
        ));
    }
    let b_keys: Vec<_> = b_content.iter().map(Content::id).collect();
    let (b, a_content) = fixture
        .host
        .set_scroll_reading_document(s::SCROLLER, "B", 1, b_keys.clone(), |h| {
            let retained: Vec<_> = a_keys.iter().map(|id| h.remove(*id).unwrap()).collect();
            for content in b_content {
                h.insert(s::ITEMS, content).unwrap();
            }
            retained
        })
        .unwrap();
    fixture
        .host
        .render(&mut Scene::new(), &mut text, f, f, Theme::LIGHT.into())
        .unwrap();
    fixture
        .host
        .get_mut(s::SCROLLER)
        .unwrap()
        .component_mut::<ScrollContent>()
        .unwrap()
        .follow_latest();
    fixture
        .host
        .render(&mut Scene::new(), &mut text, f, f, Theme::LIGHT.into())
        .unwrap();
    let (a_return, b_content) = fixture
        .host
        .set_scroll_reading_document(s::SCROLLER, "A", 1, a_keys.clone(), |h| {
            let retained: Vec<_> = b_keys.iter().map(|id| h.remove(*id).unwrap()).collect();
            for content in a_content {
                h.insert(s::ITEMS, content).unwrap();
            }
            retained
        })
        .unwrap();
    fixture
        .host
        .render(&mut Scene::new(), &mut text, f, f, Theme::LIGHT.into())
        .unwrap();
    assert_ne!(a, a_return);
    assert!((fixture.host.get(item).unwrap().frame().min_y() - y).abs() <= 1.);
    assert!(
        !fixture
            .host
            .get(s::SCROLLER)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap()
            .is_following_latest()
    );
    let keys = fixture.item_keys();
    assert_eq!(
        fixture.insert_versioned(&a, false),
        Err(tekes_ui_controls::ReadingUpdateError::WrongDocument)
    );
    assert_eq!(fixture.item_keys(), keys);
    assert_eq!(
        fixture.host.update_scroll_reading_document(
            s::SCROLLER,
            &b,
            2,
            b_keys.clone(),
            |_| panic!("other document callback")
        ),
        Err(tekes_ui_controls::ReadingUpdateError::WrongDocument)
    );
    fixture
        .host
        .set_scroll_reading_document(s::SCROLLER, "B", 1, b_keys, |h| {
            for id in a_keys {
                h.remove(id).unwrap();
            }
            for content in b_content {
                h.insert(s::ITEMS, content).unwrap();
            }
        })
        .unwrap();
    text.type_scale = 1.5;
    let narrow = Rect::new(0., 0., 360., 420.);
    fixture
        .host
        .render(
            &mut Scene::new(),
            &mut text,
            narrow,
            narrow,
            Theme::DARK.into(),
        )
        .unwrap();
    let scroll = fixture
        .host
        .get(s::SCROLLER)
        .unwrap()
        .component::<ScrollContent>()
        .unwrap();
    assert!(scroll.is_following_latest());
    assert_eq!(scroll.scroll().offset.y, scroll.scroll().limit().y);
    assert_eq!(fixture.host.focused(), Some(s::COMPOSER));
    let input = fixture.host.focused_text().unwrap().input();
    assert_eq!(
        (input.text().to_owned(), input.marked(), input.selection()),
        before
    );
}

#[test]
fn feedback_outcome_consumer_keeps_measurement_independent_from_result_and_semantics() {
    use tekes_ui_composition_consumer::feedback_status::{Outcome, STATUS, Scenario};
    use tekes_ui_scene::Primitive;
    for theme in Theme::ALL {
        for brand in 0..3 {
            for width in [180., 480.] {
                for type_scale in [1., 1.5] {
                    let palette = Palette::new(theme, brand).expect("registered Gallery brand");
                    let mut scenario = Scenario::new().unwrap();
                    let mut text = HostText {
                        type_scale,
                        ..Default::default()
                    };
                    for outcome in Outcome::ALL {
                        for value in [None, Some(0.45), Some(1.)] {
                            scenario.set(outcome, value);
                            text.label_draws.clear();
                            text.rich_draws.clear();
                            let mut scene = Scene::new();
                            let bounds = Rect::new(20., 20., width, 400.);
                            scenario
                                .host
                                .render(&mut scene, &mut text, bounds, bounds, palette)
                                .unwrap();
                            assert_eq!(scenario.outcome(), outcome);
                            assert_eq!(scenario.progress(), value);
                            assert!(!scenario.host.focus(Some(STATUS), true));
                            let nodes = scenario.host.semantics();
                            let node = nodes.iter().find(|n| n.id == STATUS).unwrap();
                            let spoken = node.semantics.value.as_ref().unwrap();
                            assert!(spoken.contains(outcome.label()));
                            assert_eq!(node.semantics.invalid, outcome == Outcome::Failed);
                            assert_eq!(node.semantics.role, ContentRole::Group);
                            assert_eq!(spoken.contains('%'), value.is_some());
                            if value.is_none() {
                                assert!(spoken.contains("进度未知"));
                            }
                            let (badge_role, badge_usage) = match outcome {
                                Outcome::Loading => ("status-running", "status-badge-running"),
                                Outcome::Failed => ("status-failed", "status-badge-failed"),
                                Outcome::Succeeded => {
                                    ("status-succeeded", "status-badge-succeeded")
                                }
                                _ => ("status-info", "status-badge-info"),
                            };
                            let badge_packet = tekes_ui_tokens::surface_palette::resolve_surface(
                                palette,
                                "canvas",
                                badge_usage,
                                "rest",
                            )
                            .unwrap();
                            let description_packet =
                                tekes_ui_tokens::surface_palette::resolve_surface(
                                    palette,
                                    "canvas",
                                    "data-category-label",
                                    "rest",
                                )
                                .unwrap();
                            let quads = scene
                                .primitives()
                                .iter()
                                .filter_map(|p| match p {
                                    Primitive::Quad(q) => Some(q),
                                    _ => None,
                                })
                                .collect::<Vec<_>>();
                            assert_eq!(quads[0].fill, palette.color(badge_role).unwrap());
                            let bar = quads
                                .iter()
                                .find(|q| q.fill == palette.color("c-progress-active").unwrap())
                                .unwrap();
                            assert!(
                                (bar.rect.size.width - width * value.unwrap_or(0.3)).abs() < 0.001
                            );
                            assert_eq!(text.label_draws.len(), 2);
                            assert_eq!(text.rich_draws.len(), 2);
                            assert_eq!(text.rich_draws[0].0, outcome.label());
                            assert_eq!(text.rich_draws[0].2, ButtonTextAlign::Center);
                            assert_eq!(text.rich_draws[0].3, proposal::TextRole::UiCaption);
                            assert_eq!(text.rich_draws[0].4, badge_packet.text);
                            assert_eq!(text.rich_draws[1].2, ButtonTextAlign::Leading);
                            assert_eq!(text.rich_draws[1].3, proposal::TextRole::UiCaption);
                            assert_eq!(text.rich_draws[1].4, description_packet.text);
                            let text_frame = text.label_draws[0].1;
                            assert!(
                                (text_frame.center().x - quads[0].rect.center().x).abs() < 0.001
                            );
                            assert!(
                                (text_frame.center().y - quads[0].rect.center().y).abs() < 0.001
                            );
                            assert!(
                                text.label_draws
                                    .iter()
                                    .all(|(_, r, _)| r.min_x() >= bounds.min_x()
                                        && r.max_x() <= bounds.max_x() + 0.001)
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn feedback_outcome_consumer_rejects_invalid_measurements_atomically_and_does_not_activate() {
    use tekes_ui_composition_consumer::feedback_status::{Outcome, STATUS, Scenario};
    let mut scenario = Scenario::new().unwrap();
    assert!(scenario.set(Outcome::Unverified, Some(1.)));
    for value in [f32::NAN, f32::INFINITY, -0.01, 1.01] {
        assert!(!scenario.set(Outcome::Succeeded, Some(value)));
        assert_eq!(scenario.outcome(), Outcome::Unverified);
        assert_eq!(scenario.progress(), Some(1.));
    }
    let mut text = HostText::default();
    let bounds = Rect::new(20., 20., 180., 400.);
    scenario
        .host
        .render(
            &mut Scene::new(),
            &mut text,
            bounds,
            bounds,
            Theme::LIGHT.into(),
        )
        .unwrap();
    for event in [
        ContentEvent::PointerDown(Point::new(30., 30.)),
        ContentEvent::PointerUp(Point::new(30., 30.)),
        ContentEvent::Key {
            key: ControlKey::Enter,
            down: true,
        },
    ] {
        let r = scenario.host.event(&event);
        assert!(!r.activated && !r.changed);
    }
    assert!(
        !scenario
            .host
            .accessibility_action(STATUS, None, AccessibilityAction::Press)
            .activated
    );
    assert_eq!(scenario.outcome(), Outcome::Unverified);
}
