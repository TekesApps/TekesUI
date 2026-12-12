use tekes_ui_controls::{composition::*, extended::Axis, *};
use tekes_ui_scene::{Rect, Scene, Size};
use tekes_ui_tokens::{Rgba, Theme, proposal};

struct Text;

impl ButtonTextRenderer for Text {
    fn measure(&mut self, s: &str, _: proposal::TextRole, _: f32) -> Size {
        Size::new(s.len() as f32 * 8., 16.)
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

fn render(host: &mut ContentHost) {
    let frame = Rect::new(0., 0., 800., 600.);
    host.render(
        &mut Scene::new(),
        &mut Text,
        frame,
        frame,
        Theme::LIGHT.into(),
    )
    .unwrap();
}

fn send_key(host: &mut ContentHost, key: ControlKey, modifiers: InputModifiers) -> ContentResponse {
    host.event(&ContentEvent::KeyInput(ContentKeyEvent {
        key: Some(key),
        down: true,
        repeat: false,
        modifiers,
        native_code: 0,
        characters: String::new(),
        characters_ignoring_modifiers: String::new(),
    }))
}

fn press_key(host: &mut ContentHost, key: ControlKey) -> ContentResponse {
    send_key(host, key, InputModifiers::default())
}

#[test]
fn default_toolbar_keeps_all_focus_targets_supports_arrow_navigation_and_preserves_toolbar_control()
{
    let toolbar = ToolbarContent::new(vec![
        Content::new(ComponentId(2), Button::new("One")),
        Content::new(ComponentId(3), Button::new("Two")),
        Content::new(ComponentId(4), Button::new("Three")),
    ]);
    assert!(!toolbar.roving_focus());
    assert_eq!(toolbar.axis(), Axis::Horizontal);
    assert_eq!(toolbar.active_focus(), None);

    let root = Content::new(
        ComponentId(100),
        StackContent::vertical(
            8.,
            vec![
                Content::new(ComponentId(1), toolbar),
                Content::new(ComponentId(5), Button::new("Outside")),
            ],
        ),
    );
    let mut host = ContentHost::new(root).unwrap();
    render(&mut host);

    let target_ids: Vec<_> = host.focus_targets().into_iter().map(|(id, _)| id).collect();
    assert_eq!(
        target_ids,
        vec![
            ComponentId(2),
            ComponentId(3),
            ComponentId(4),
            ComponentId(5),
        ]
    );

    assert!(press_key(&mut host, ControlKey::Tab { reverse: false }).consumed);
    assert_eq!(host.focused(), Some(ComponentId(2)));

    assert!(press_key(&mut host, ControlKey::Right).consumed);
    assert_eq!(host.focused(), Some(ComponentId(3)));
    assert!(press_key(&mut host, ControlKey::Right).consumed);
    assert_eq!(host.focused(), Some(ComponentId(4)));
    assert!(press_key(&mut host, ControlKey::Right).consumed);
    assert_eq!(host.focused(), Some(ComponentId(2)));
    assert!(press_key(&mut host, ControlKey::Left).consumed);
    assert_eq!(host.focused(), Some(ComponentId(4)));
    assert!(press_key(&mut host, ControlKey::Home).consumed);
    assert_eq!(host.focused(), Some(ComponentId(2)));
    assert!(press_key(&mut host, ControlKey::End).consumed);
    assert_eq!(host.focused(), Some(ComponentId(4)));

    // Vertical arrows do not move focus in a horizontal toolbar.
    assert!(!press_key(&mut host, ControlKey::Down).consumed);
    assert_eq!(host.focused(), Some(ComponentId(4)));
    assert!(!press_key(&mut host, ControlKey::Up).consumed);
    assert_eq!(host.focused(), Some(ComponentId(4)));

    // Modified arrows are ignored, while function/caps flags remain plain.
    for modifiers in [
        InputModifiers {
            shift: true,
            ..Default::default()
        },
        InputModifiers {
            command: true,
            ..Default::default()
        },
        InputModifiers {
            alt: true,
            ..Default::default()
        },
        InputModifiers {
            control: true,
            ..Default::default()
        },
    ] {
        assert!(!send_key(&mut host, ControlKey::Right, modifiers).consumed);
        assert_eq!(host.focused(), Some(ComponentId(4)));
    }
    assert!(
        send_key(
            &mut host,
            ControlKey::Right,
            InputModifiers {
                function: true,
                caps_lock: true,
                ..Default::default()
            }
        )
        .consumed
    );
    assert_eq!(host.focused(), Some(ComponentId(2)));

    // ToolbarControl inside ToolbarContent retains its own internal arrow navigation.
    let mut control = ToolbarControl::default();
    control.set_viewport(Rect::new(0., 0., 600., 400.));
    control.set_actions(vec![
        ToolbarAction {
            id: 1,
            title: "First".into(),
            enabled: true,
        },
        ToolbarAction {
            id: 2,
            title: "Second".into(),
            enabled: true,
        },
    ]);
    let mut control_host = ContentHost::new(Content::new(
        ComponentId(20),
        ToolbarContent::new(vec![
            Content::new(ComponentId(21), control),
            Content::new(ComponentId(22), Button::new("After")),
        ]),
    ))
    .unwrap();
    render(&mut control_host);

    assert!(press_key(&mut control_host, ControlKey::Tab { reverse: false }).consumed);
    assert_eq!(control_host.focused(), Some(ComponentId(21)));
    assert!(press_key(&mut control_host, ControlKey::Right).consumed);
    assert_eq!(control_host.focused(), Some(ComponentId(21)));
    assert!(press_key(&mut control_host, ControlKey::Enter).consumed);
    assert_eq!(
        control_host
            .get_mut(ComponentId(21))
            .unwrap()
            .component_mut::<ToolbarControl>()
            .unwrap()
            .take_action(),
        Some(2)
    );
}

#[test]
fn roving_toolbar_collapses_tab_stops_and_remembers_last_focused_item() {
    let toolbar = ToolbarContent::new(vec![
        Content::new(ComponentId(2), Button::new("Button 1")),
        Content::new(ComponentId(3), Button::new("Button 2")),
        Content::new(ComponentId(4), Button::new("Button 3")),
    ])
    .with_roving_focus(true);
    assert!(toolbar.roving_focus());

    let root = Content::new(
        ComponentId(100),
        StackContent::vertical(
            8.,
            vec![
                Content::new(ComponentId(1), toolbar),
                Content::new(ComponentId(5), Button::new("Outside")),
            ],
        ),
    );
    let mut host = ContentHost::new(root).unwrap();
    render(&mut host);

    let initial_targets: Vec<_> = host.focus_targets().into_iter().map(|(id, _)| id).collect();
    assert_eq!(initial_targets, vec![ComponentId(2), ComponentId(5)]);

    assert!(press_key(&mut host, ControlKey::Tab { reverse: false }).consumed);
    assert_eq!(host.focused(), Some(ComponentId(2)));

    assert!(press_key(&mut host, ControlKey::Right).consumed);
    assert_eq!(host.focused(), Some(ComponentId(3)));
    assert_eq!(
        host.get(ComponentId(1))
            .unwrap()
            .component::<ToolbarContent>()
            .unwrap()
            .active_focus(),
        Some(ComponentId(3))
    );
    let updated_targets: Vec<_> = host.focus_targets().into_iter().map(|(id, _)| id).collect();
    assert_eq!(updated_targets, vec![ComponentId(3), ComponentId(5)]);

    // Tab leaves the toolbar directly to Outside, and Shift-Tab returns to Button 2.
    assert!(press_key(&mut host, ControlKey::Tab { reverse: false }).consumed);
    assert_eq!(host.focused(), Some(ComponentId(5)));
    assert!(press_key(&mut host, ControlKey::Tab { reverse: true }).consumed);
    assert_eq!(host.focused(), Some(ComponentId(3)));

    // Pointer click updates remembered stop across Tab round-trips too.
    let btn3_center = host.get(ComponentId(4)).unwrap().frame().center();
    assert!(host.event(&ContentEvent::PointerDown(btn3_center)).consumed);
    assert!(host.event(&ContentEvent::PointerUp(btn3_center)).consumed);
    assert_eq!(host.focused(), Some(ComponentId(4)));
    assert!(press_key(&mut host, ControlKey::Tab { reverse: false }).consumed);
    assert_eq!(host.focused(), Some(ComponentId(5)));
    assert!(press_key(&mut host, ControlKey::Tab { reverse: true }).consumed);
    assert_eq!(host.focused(), Some(ComponentId(4)));
}

#[test]
fn vertical_roving_toolbar_navigates_with_up_and_down() {
    let toolbar = ToolbarContent::new(vec![
        Content::new(ComponentId(2), Button::new("Top")),
        Content::new(ComponentId(3), Button::new("Middle")),
        Content::new(ComponentId(4), Button::new("Bottom")),
    ])
    .with_roving_focus(true)
    .with_axis(Axis::Vertical);
    assert_eq!(toolbar.axis(), Axis::Vertical);

    let root = Content::new(
        ComponentId(100),
        StackContent::vertical(
            8.,
            vec![
                Content::new(ComponentId(1), toolbar),
                Content::new(ComponentId(5), Button::new("Outside")),
            ],
        ),
    );
    let mut host = ContentHost::new(root).unwrap();
    render(&mut host);

    let targets: Vec<_> = host.focus_targets().into_iter().map(|(id, _)| id).collect();
    assert_eq!(targets, vec![ComponentId(2), ComponentId(5)]);

    assert!(press_key(&mut host, ControlKey::Tab { reverse: false }).consumed);
    assert_eq!(host.focused(), Some(ComponentId(2)));

    // Horizontal arrows do not navigate a vertical toolbar.
    assert!(!press_key(&mut host, ControlKey::Left).consumed);
    assert!(!press_key(&mut host, ControlKey::Right).consumed);
    assert_eq!(host.focused(), Some(ComponentId(2)));

    assert!(press_key(&mut host, ControlKey::Down).consumed);
    assert_eq!(host.focused(), Some(ComponentId(3)));
    assert!(press_key(&mut host, ControlKey::Down).consumed);
    assert_eq!(host.focused(), Some(ComponentId(4)));
    assert!(press_key(&mut host, ControlKey::Down).consumed);
    assert_eq!(host.focused(), Some(ComponentId(2)));
    assert!(press_key(&mut host, ControlKey::Up).consumed);
    assert_eq!(host.focused(), Some(ComponentId(4)));
    assert!(press_key(&mut host, ControlKey::Home).consumed);
    assert_eq!(host.focused(), Some(ComponentId(2)));
    assert!(press_key(&mut host, ControlKey::End).consumed);
    assert_eq!(host.focused(), Some(ComponentId(4)));

    assert!(press_key(&mut host, ControlKey::Tab { reverse: false }).consumed);
    assert_eq!(host.focused(), Some(ComponentId(5)));
    assert!(press_key(&mut host, ControlKey::Tab { reverse: true }).consumed);
    assert_eq!(host.focused(), Some(ComponentId(4)));
}
