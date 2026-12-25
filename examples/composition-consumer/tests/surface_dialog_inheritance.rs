#[path = "support/coretext.rs"]
mod coretext;

use std::{cell::RefCell, rc::Rc};
use tekes_ui_controls::{
    ButtonTextRenderer, ScrollArea,
    composition::{
        Button, Component, ComponentId, Content, ContentHost, ContentTheme, DialogContent,
        GridContent, ScrollContent, SplitViewConfig, SplitViewConstruction, SplitViewContent,
        SplitViewSlotIds, StackContent, TextContent,
    },
    layout::MeasuredChild,
};
use tekes_ui_scene::{Rect, Scene, Size};
use tekes_ui_tokens::{Theme, surface_palette::canonical_surface};

type Surfaces = Rc<RefCell<Vec<&'static str>>>;

#[derive(Debug)]
struct SurfaceProbe(Surfaces);

impl Component for SurfaceProbe {
    // The probe has no child, focus, activity or lifecycle mutations.
    // Its only observable effect is recording the Surface during paint.
    fn has_stable_hooks(&self) -> bool {
        true
    }

    fn supports_prepared_lifecycle(&self) -> bool {
        true
    }

    fn measure(&mut self, _: &mut dyn ButtonTextRenderer, _: Size) -> MeasuredChild {
        MeasuredChild::new(Size::new(90., 24.))
    }

    fn paint(
        &mut self,
        _: &mut Scene,
        _: &mut dyn ButtonTextRenderer,
        _: Rect,
        _: Rect,
        theme: ContentTheme,
    ) {
        self.0.borrow_mut().push(theme.surface());
    }
}

fn render(host: &mut ContentHost, text: &mut coretext::Text) {
    let frame = Rect::new(0., 0., 400., 360.);
    host.render(&mut Scene::new(), text, frame, frame, Theme::LIGHT.into())
        .unwrap();
}

fn assert_inherited_surface(
    host: &mut ContentHost,
    text: &mut coretext::Text,
    seen: &Surfaces,
    expected: &str,
) {
    seen.borrow_mut().clear();
    render(host, text);
    let actual = seen.borrow();
    assert!(!actual.is_empty(), "the child probe must paint");
    assert!(
        actual.iter().all(|surface| *surface == expected),
        "subtree should inherit {expected:?}, observed {actual:?}"
    );
}

#[test]
fn retained_dialog_inherits_ancestor_surface_and_respects_override_clear() {
    const ROOT: ComponentId = ComponentId(91001);
    const DIALOG: ComponentId = ComponentId(91002);
    let seen = Surfaces::default();
    let dialog = Content::new(
        DIALOG,
        DialogContent::new(
            "Surface dialog",
            Content::new(ComponentId(91003), TextContent::new("Header")),
            Content::new(ComponentId(91004), SurfaceProbe(seen.clone())),
            Content::new(ComponentId(91005), Button::new("Close")),
        ),
    );
    let root = Content::new(ROOT, StackContent::vertical(0., vec![dialog]))
        .with_surface("sidebar")
        .unwrap();
    let mut host = ContentHost::new(root).unwrap();
    let mut text = coretext::Text::new(1.);
    text.services = true;
    render(&mut host, &mut text);
    host.show_dialog(DIALOG).unwrap();

    assert_inherited_surface(&mut host, &mut text, &seen, "sidebar");
    host.get_mut(ROOT)
        .unwrap()
        .set_surface(Some("code"))
        .unwrap();
    assert_inherited_surface(&mut host, &mut text, &seen, "code");

    host.get_mut(DIALOG)
        .unwrap()
        .set_surface(Some("hint"))
        .unwrap();
    assert_inherited_surface(&mut host, &mut text, &seen, "hint");
    host.get_mut(DIALOG).unwrap().set_surface(None).unwrap();
    assert_inherited_surface(&mut host, &mut text, &seen, "code");

    host.get_mut(ROOT).unwrap().set_surface(None).unwrap();
    host.set_inherited_surface("toolbar").unwrap();
    assert_inherited_surface(&mut host, &mut text, &seen, "toolbar");
}

#[test]
fn default_component_surface_is_resolved_and_unknown_names_fail_at_mount() {
    #[derive(Debug)]
    struct DeclaredSurface {
        name: &'static str,
        observed: Surfaces,
    }
    impl Component for DeclaredSurface {
        fn measure(&mut self, _: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
            MeasuredChild::new(available)
        }
        fn paint(
            &mut self,
            _: &mut Scene,
            _: &mut dyn ButtonTextRenderer,
            _: Rect,
            _: Rect,
            theme: ContentTheme,
        ) {
            self.observed.borrow_mut().push(theme.surface());
        }
        fn default_surface(&self) -> Option<&'static str> {
            Some(self.name)
        }
    }

    let expected = canonical_surface("sidebar").unwrap();
    let observed = Surfaces::default();
    let root = Content::new(
        ComponentId(91010),
        StackContent::vertical(
            0.,
            vec![Content::new(
                ComponentId(91011),
                DeclaredSurface {
                    name: "sidebar",
                    observed: observed.clone(),
                },
            )],
        ),
    );
    let mut host = ContentHost::new(root).unwrap();
    let mut text = coretext::Text::new(1.);
    text.services = true;
    // A valid declaration is canonicalized by the same vocabulary used by explicit surfaces.
    render(&mut host, &mut text);
    assert_eq!(&*observed.borrow(), &[expected]);

    let invalid = Content::new(
        ComponentId(91012),
        DeclaredSurface {
            name: "Sidebar",
            observed,
        },
    );
    assert!(ContentHost::new(invalid).is_err());
}

#[test]
fn retained_layout_containers_forward_declared_and_inherited_surfaces() {
    const ROOT: ComponentId = ComponentId(92000);
    const CHILD: ComponentId = ComponentId(92001);
    const OTHER: ComponentId = ComponentId(92002);
    const BUDGET: usize = 64 * 1024 * 1024;
    for kind in ["grid", "stack", "scroll", "split"] {
        let seen = Surfaces::default();
        let child = Content::new(CHILD, SurfaceProbe(seen.clone()));
        let root = match kind {
            "grid" => Content::new(ROOT, GridContent::with_columns(1, 8., vec![child])),
            "stack" => Content::new(ROOT, StackContent::vertical(8., vec![child])),
            "scroll" => Content::new(ROOT, ScrollContent::new(ScrollArea::default(), child)),
            "split" => Content::new(
                ROOT,
                SplitViewContent::try_new(SplitViewConstruction {
                    config: SplitViewConfig::default(),
                    slots: SplitViewSlotIds {
                        leading: ComponentId(92003),
                        trailing: ComponentId(92004),
                        divider: ComponentId(92005),
                    },
                    leading: child,
                    trailing: Content::new(OTHER, SurfaceProbe(seen.clone())),
                    budget: BUDGET,
                })
                .unwrap(),
            ),
            _ => unreachable!(),
        }
        .with_surface("panel")
        .unwrap();
        let mut host = if kind == "split" {
            ContentHost::try_new_prepared(root, BUDGET).unwrap()
        } else {
            ContentHost::new(root).unwrap()
        };
        host.set_inherited_surface("sidebar").unwrap();
        let mount = host.semantic_mount(CHILD).unwrap();
        let mut text = coretext::Text::new(1.);
        text.services = true;
        assert_inherited_surface(&mut host, &mut text, &seen, "panel");
        assert_eq!(seen.borrow().len(), if kind == "split" { 2 } else { 1 });
        host.get_mut(ROOT).unwrap().set_surface(None).unwrap();
        assert_inherited_surface(&mut host, &mut text, &seen, "sidebar");
        assert_eq!(seen.borrow().len(), if kind == "split" { 2 } else { 1 });
        host.get_mut(ROOT)
            .unwrap()
            .set_surface(Some("panel"))
            .unwrap();
        assert_inherited_surface(&mut host, &mut text, &seen, "panel");
        assert_eq!(seen.borrow().len(), if kind == "split" { 2 } else { 1 });
        assert_eq!(host.semantic_mount(CHILD), Some(mount), "{kind}");
    }
}
