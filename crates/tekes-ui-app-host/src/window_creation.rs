//! Creation appends original mounted Container records; closed records are never recycled.
use super::*;
impl Host {
    pub(crate) fn with_container_factories(
        mut self,
        factories: Vec<crate::ContainerFactory>,
    ) -> Self {
        self.panel_mgr.container_factories = factories
            .into_iter()
            .map(|definition| crate::container_factory::RegisteredFactory {
                definition,
                next_instance: 1,
                single: None,
                by_dedup_key: std::collections::HashMap::new(),
            })
            .collect();
        self
    }
    pub(super) fn creation_choices(&self) -> Vec<(String, String, String, bool)> {
        let mut choices = Vec::new();
        if let Some(state) = &self.layout.presentation {
            for panel in &self.panel_mgr.panels {
                if panel.dispose_when_closed
                    || panel.retired
                    || state.nav_bar_id() == Some(panel.module_id.as_str())
                    || state.focus_id() == panel.module_id
                    || self
                        .panel_mgr
                        .container_factories
                        .iter()
                        .any(|factory| factory.single.as_ref() == Some(&panel.module_id))
                {
                    continue;
                }
                let title = panel.options.title.as_deref().unwrap_or(&panel.module_id);
                choices.push((
                    format!("open:{}", panel.module_id),
                    format!("Open {title}"),
                    panel
                        .options
                        .switcher_icon
                        .clone()
                        .unwrap_or_else(|| "tekes-file-generic".into()),
                    false,
                ));
            }
        }
        choices.extend(
            self.panel_mgr
                .container_factories
                .iter()
                .filter(|factory| factory.definition.available())
                .map(|factory| {
                    (
                        format!("create:{}", factory.definition.id),
                        factory.definition.title.clone(),
                        factory.definition.icon.clone(),
                        factory.single.as_ref().is_some_and(|id| {
                            self.layout
                                .presentation
                                .as_ref()
                                .is_some_and(|s| s.focus_id() == id)
                        }),
                    )
                }),
        );
        choices
    }
    pub(super) fn creation_entries(&self) -> Vec<tekes_ui_controls::composition::MenuEntry> {
        self.creation_choices()
            .into_iter()
            .map(
                |(value, label, _, disabled)| tekes_ui_controls::composition::MenuEntry::Item {
                    value,
                    label,
                    checked: None,
                    disabled,
                },
            )
            .collect()
    }
    pub(super) fn open_creation_choice(&mut self, value: &str) -> Result<()> {
        ensure!(
            self.creation_choices()
                .iter()
                .any(|(id, _, _, disabled)| id == value && !disabled),
            "creation choice is no longer available"
        );
        if let Some(id) = value.strip_prefix("open:") {
            let state = self.layout.presentation.as_mut().unwrap();
            state.open(id)?;
            if !state.others_visible() {
                state.toggle_others()?;
            }
        } else if let Some(id) = value.strip_prefix("create:") {
            self.create_container(id)?;
        }
        Ok(())
    }
    pub(super) fn close_container(&mut self, id: &str) -> Result<()> {
        self.layout
            .presentation
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("container close requires presentation"))?
            .close(id)?;
        let Some(index) = self
            .panel_mgr
            .panels
            .iter()
            .position(|panel| panel.module_id == id && panel.dispose_when_closed)
        else {
            return Ok(());
        };
        let renderer = &mut self.renderer;
        self.panel_mgr.panels[index].retire(|image| {
            if let Some(renderer) = renderer {
                renderer.unregister_image(image);
            }
        });
        self.layout
            .presentation
            .as_mut()
            .unwrap()
            .retire_created(id);
        for factory in &mut self.panel_mgr.container_factories {
            factory.by_dedup_key.retain(|_, cid| cid != id);
        }
        Ok(())
    }
    pub(crate) fn create_container(&mut self, factory_id: &str) -> Result<String> {
        self.create_container_with_options(factory_id, None, None)
    }
    pub(crate) fn create_container_with_options(
        &mut self,
        factory_id: &str,
        dedup_key: Option<String>,
        title_override: Option<String>,
    ) -> Result<String> {
        self.mount_initial_containers();
        let index = self
            .panel_mgr
            .container_factories
            .iter()
            .position(|f| f.definition.id == factory_id)
            .ok_or_else(|| anyhow::anyhow!("unknown container factory: {factory_id}"))?;
        ensure!(
            self.panel_mgr.container_factories[index]
                .definition
                .available(),
            "container factory currently unavailable: {factory_id}"
        );
        ensure!(
            self.layout
                .presentation
                .as_ref()
                .is_some_and(|s| s.others().is_some()),
            "creation requires Others"
        );
        if let Some(ref key) = dedup_key
            && let Some(existing_id) = self.panel_mgr.container_factories[index]
                .by_dedup_key
                .get(key)
                .cloned()
            && let Some(panel_idx) = self
                .panel_mgr
                .panels
                .iter()
                .position(|p| p.module_id == existing_id && !p.retired)
        {
            if let Some(local) = &mut self.panel_mgr.panels[panel_idx].local {
                local.on_container_key(key);
            }
            if let Some(ref title) = title_override
                && !title.trim().is_empty()
            {
                self.panel_mgr.panels[panel_idx].options.title = Some(title.clone());
            }
            let state = self.layout.presentation.as_mut().unwrap();
            if state.focus_id() != existing_id {
                state.open(&existing_id)?;
                if !state.others_visible() {
                    state.toggle_others()?;
                }
            }
            return Ok(existing_id);
        }
        if let Some(id) = self.panel_mgr.container_factories[index].single.clone() {
            if let Some(ref key) = dedup_key
                && let Some(panel_idx) = self
                    .panel_mgr
                    .panels
                    .iter()
                    .position(|p| p.module_id == id && !p.retired)
                && let Some(local) = &mut self.panel_mgr.panels[panel_idx].local
            {
                local.on_container_key(key);
            }
            if let Some(ref title) = title_override
                && !title.trim().is_empty()
                && let Some(panel_idx) = self
                    .panel_mgr
                    .panels
                    .iter()
                    .position(|p| p.module_id == id && !p.retired)
            {
                self.panel_mgr.panels[panel_idx].options.title = Some(title.clone());
            }
            let state = self.layout.presentation.as_mut().unwrap();
            if dedup_key.is_none() {
                ensure!(state.focus_id() != id, "single instance is already Focus");
            }
            if state.focus_id() != id {
                state.open(&id)?;
                if !state.others_visible() {
                    state.toggle_others()?;
                }
            }
            return Ok(id);
        }
        let factory = self.panel_mgr.container_factories[index].definition.clone();
        let (id, ordinal) = loop {
            let serial = self.panel_mgr.container_factories[index].next_instance;
            self.panel_mgr.container_factories[index].next_instance += 1;
            let id = format!("{}-instance-{serial}", factory.id);
            if !self.panel_mgr.panels.iter().any(|p| p.module_id == id) {
                break (id, serial);
            }
        };
        let mut container = factory.create_with_title(&id, ordinal, title_override)?;
        if let Some(ref key) = dedup_key
            && let crate::Container::Local(ref mut local) = container
        {
            local.on_container_key(key);
        }
        crate::columns::validate_ids_with_icons(
            self.panel_mgr
                .panels
                .iter()
                .map(|p| (p.module_id.as_str(), &p.options))
                .chain(std::iter::once((
                    container.id(),
                    container.container_options(),
                ))),
            &self.extension_icons,
        )?;
        let state = self.layout.presentation.as_mut().unwrap();
        state.register_created(&container, &factory);
        state.open(&id)?;
        if !state.others_visible() {
            state.toggle_others()?;
        }
        let mut panel = self.mount_column(self.panel_mgr.panels.len(), container.into());
        panel.dispose_when_closed = factory.multiplicity == crate::ContainerMultiplicity::Multiple;
        self.panel_mgr.module_ids.push(id.clone());
        self.layout.order.push(self.panel_mgr.panels.len());
        self.panel_mgr.panels.push(panel);
        if let Some(key) = dedup_key {
            self.panel_mgr.container_factories[index]
                .by_dedup_key
                .insert(key, id.clone());
        }
        if factory.multiplicity == crate::ContainerMultiplicity::Single {
            self.panel_mgr.container_factories[index].single = Some(id.clone());
        }
        Ok(id)
    }
    pub(crate) fn open_container_request(
        &mut self,
        request: crate::ContainerOpenRequest,
    ) -> Result<Option<String>> {
        self.mount_initial_containers();
        if self
            .layout
            .presentation
            .as_ref()
            .is_none_or(|s| s.others().is_none())
        {
            return Ok(None);
        }
        match request {
            crate::ContainerOpenRequest::OpenExisting { container_id } => {
                let exists = self
                    .panel_mgr
                    .panels
                    .iter()
                    .any(|p| p.module_id == container_id && !p.retired);
                if !exists {
                    return Ok(None);
                }
                let state = self.layout.presentation.as_mut().unwrap();
                if state.focus_id() != container_id
                    && state.nav_bar_id() != Some(container_id.as_str())
                {
                    state.open(&container_id)?;
                    if !state.others_visible() {
                        state.toggle_others()?;
                    }
                }
                Ok(Some(container_id))
            }
            crate::ContainerOpenRequest::OpenOrCreate {
                factory_id,
                dedup_key,
                title,
            } => self
                .create_container_with_options(&factory_id, dedup_key, title)
                .map(Some),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ContainerFactory, ContainerMultiplicity, LocalContainer, OthersOptions, PresentationOptions,
    };
    use std::{cell::Cell, rc::Rc};
    use tekes_ui_controls::composition::{Content, TextContent};
    fn local(id: &str) -> LocalContainer {
        LocalContainer::new(id, Content::new(ComponentId(1), TextContent::new(id))).unwrap()
    }
    fn host(factories: Vec<ContainerFactory>) -> Host {
        crate::AppWindow::from_containers(
            vec![local("focus").into()],
            PresentationOptions::new("focus").others(OthersOptions::new(Vec::new())),
        )
        .unwrap()
        .container_factories(factories)
        .unwrap()
        .into_host(false)
    }
    #[test]
    fn unavailable_parent_prevents_creation_even_after_opening_the_menu() {
        let available = Rc::new(Cell::new(true));
        let selected = available.clone();
        let mut host = host(vec![
            ContainerFactory::local("child", "Child", ContainerMultiplicity::Multiple, |id| {
                Ok(local(id))
            })
            .available_when(move || selected.get()),
        ]);
        let choice = host.creation_choices().pop().unwrap().0;
        available.set(false);
        assert!(host.creation_choices().is_empty());
        assert!(host.open_creation_choice(&choice).is_err());
        assert!(host.create_container("child").is_err());
        assert_eq!(host.panel_mgr.panels.len(), 1);
        available.set(true);
        host.open_creation_choice(&choice).unwrap();
        assert_eq!(host.panel_mgr.panels.len(), 2);
    }

    #[test]
    fn registered_single_reopens_original_panel_while_multiple_creates_independent_instances() {
        let constructed = Rc::new(Cell::new(0));
        let calls = constructed.clone();
        let mut host = host(vec![
            ContainerFactory::local(
                "inspector",
                "Inspector",
                ContainerMultiplicity::Single,
                move |id| {
                    calls.set(calls.get() + 1);
                    Ok(local(id))
                },
            ),
            ContainerFactory::local("notes", "Notes", ContainerMultiplicity::Multiple, |id| {
                Ok(local(id))
            }),
        ]);
        let single = host.create_container("inspector").unwrap();
        let original_instance = host.panel_mgr.panels[1].instance;
        host.panel_mgr.panels[1].seq = 27;
        host.close_container(&single).unwrap();
        let mut window = crate::HostedWindow(host);
        assert!(window.open_factory("unknown").is_err());
        assert!(window.open_factory("inspector").unwrap());
        assert!(
            window
                .presentation()
                .unwrap()
                .others_ids()
                .contains(&single)
        );
        let mut host = window.0;
        assert_eq!(constructed.get(), 1);
        assert_eq!(host.panel_mgr.panels[1].instance, original_instance);
        assert_eq!(host.panel_mgr.panels[1].seq, 27);
        let first = host.create_container("notes").unwrap();
        let second = host.create_container("notes").unwrap();
        assert_ne!(first, second);
        assert_ne!(
            host.panel_mgr.panels[2].instance,
            host.panel_mgr.panels[3].instance
        );
        host.close_container(&first).unwrap();
        assert!(host.panel_mgr.panels[2].local.is_none());
        assert!(host.panel_mgr.panels[2].process.is_cancelled());
        assert!(
            host.layout
                .presentation
                .as_mut()
                .unwrap()
                .open(&first)
                .is_err()
        );
        let third = host.create_container("notes").unwrap();
        assert_ne!(third, first);
        assert!(
            host.layout
                .presentation
                .as_ref()
                .unwrap()
                .others_ids()
                .contains(&second)
        );
        assert!(
            !host
                .layout
                .presentation
                .as_ref()
                .unwrap()
                .others_ids()
                .contains(&first)
        );
        assert_eq!(host.panel_mgr.panels[2].module_id, first);
    }
    #[test]
    fn registered_process_instances_keep_worker_factory_separate_from_container_identity() {
        fn worker() -> Box<dyn tekes_ui_module_runtime::PanelModule> {
            panic!("identity test must not launch a worker")
        }
        let definition = crate::ModuleDefinition {
            id: "registered-worker",
            create: worker,
        };
        let mut host = host(vec![ContainerFactory::process(
            "documents",
            "Document",
            ContainerMultiplicity::Multiple,
            definition,
            crate::ContainerOptions::default(),
        )]);
        let a = host.create_container("documents").unwrap();
        let b = host.create_container("documents").unwrap();
        assert_ne!(a, b);
        assert_eq!(host.panel_mgr.panels[1].worker_id, definition.id);
        assert_eq!(host.panel_mgr.panels[2].worker_id, definition.id);
        assert_eq!(host.panel_mgr.panels[1].module_id, a);
        assert_eq!(host.panel_mgr.panels[2].module_id, b);
        assert_ne!(
            host.panel_mgr.panels[1].instance,
            host.panel_mgr.panels[2].instance
        );
        host.close_container(&a).unwrap();
        assert!(host.panel_mgr.panels[1].process.is_cancelled());
        assert!(!host.panel_mgr.panels[2].process.is_cancelled());
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().others_ids(),
            &[b]
        );
    }
    #[test]
    fn retired_multiple_releases_pending_images_and_rejects_late_input_at_original_boundaries() {
        let mut panel = Panel::new(0, "retired".into());
        panel.mark_started_inert_for_test();
        panel.image = Some(ImageId(73));
        panel.request(InputKind::Cancel, 0., 0.).unwrap();
        assert_eq!(panel.queued_requests().len(), 1);
        let mut removed = Vec::new();
        panel.retire(|image| removed.push(image));
        assert_eq!(removed, vec![ImageId(73)]);
        assert!(panel.image.is_none());
        assert!(panel.poll_status_and_frames().is_empty());
        assert!(panel.queued_requests().is_empty());
        assert!(panel.process.is_cancelled());
        for _ in 0..300 {
            panel.request(InputKind::Cancel, 0., 0.).unwrap();
        }
        panel.enqueue(InputKind::Command, 0., 0., Some(1)).unwrap();
        assert!(panel.queued_requests().is_empty());
        assert!(panel.retired);
    }
    fn refresh(host: &mut Host) -> Scene {
        host.mount_initial_containers();
        let whole = Rect::new(0., 0., 1200., 700.);
        let layout = host
            .layout
            .presentation
            .as_ref()
            .unwrap()
            .layout_with_toolbar(whole, 48.);
        host.apply_presentation_layout(layout).unwrap();
        host.sync_container_toolbars_with_icons(
            true,
            whole,
            super::super::window_toolbar_mount::ToolbarBand {
                y: 0.,
                height: 48.,
                native_leading: 0.,
            },
            40.,
            true,
        )
        .unwrap();
        for panel in &mut host.panel_mgr.panels {
            super::super::window_presentation::render_test_tabs(
                &mut panel.mounted_toolbar.host,
                &mut Scene::new(),
                &mut host.text,
                Theme::LIGHT.into(),
            )
            .unwrap();
        }
        host.reconcile_toolbar_focus(true);
        let mut scene = Scene::new();
        host.paint_presentation(&mut scene, whole, Theme::LIGHT.into())
            .unwrap();
        scene
    }
    fn node(
        host: &Host,
        name: &str,
        grid: bool,
    ) -> (
        tekes_ui_controls::composition::ToolbarAccessibilityTarget,
        Rect,
    ) {
        let nodes = if grid {
            host.layout.presentation_tabs.as_ref().unwrap().semantics()
        } else {
            host.panel_mgr
                .panels
                .iter()
                .flat_map(|p| p.mounted_toolbar.host.semantics())
                .collect()
        };
        nodes
            .into_iter()
            .find_map(|node| {
                if node.node.semantics.name == name {
                    Some((node.target, node.node.frame))
                } else {
                    node.parts
                        .into_iter()
                        .find(|(_, part)| part.semantics.name == name)
                        .map(|(target, part)| (target, part.frame))
                }
            })
            .unwrap_or_else(|| panic!("missing original control {name}"))
    }
    fn grid_tile(host: &Host, name: &str) -> (ComponentId, u64, Rect) {
        assert!(
            !host
                .layout
                .presentation_tabs
                .as_ref()
                .unwrap()
                .semantics()
                .iter()
                .any(|node| node.node.semantics.name == name),
            "creation grid tile {name} must not be mounted inside ToolbarHost"
        );
        let grid = &host
            .layout
            .presentation_creation_grid
            .as_ref()
            .expect("mounted creation grid ContentHost")
            .host;
        let id = grid
            .semantics()
            .into_iter()
            .find(|node| node.semantics.name == name)
            .unwrap_or_else(|| panic!("missing creation grid tile {name}"))
            .id;
        (
            id,
            grid.semantic_mount(id).unwrap(),
            grid.get(id).unwrap().frame(),
        )
    }
    fn click_grid(host: &mut Host, point: Point) {
        assert!(
            host.presentation_creation_grid_input(&ContentEvent::PointerDown(point))
                .unwrap()
        );
        refresh(host);
        assert!(
            host.presentation_creation_grid_input(&ContentEvent::PointerUp(point))
                .unwrap()
        );
        refresh(host);
    }
    fn click(host: &mut Host, point: Point, grid: bool) {
        let target = if grid {
            None
        } else {
            Some(
                host.open_toolbar()
                    .unwrap_or_else(|| host.toolbar_target_at(point).unwrap()),
            )
        };
        if let Some(target) = target {
            host.dispatch_toolbar(target, &ContentEvent::PointerDown(point))
                .unwrap();
        } else {
            assert!(
                host.presentation_tab_input(&ContentEvent::PointerDown(point))
                    .unwrap()
            );
        }
        refresh(host);
        if let Some(target) = target {
            host.dispatch_toolbar(target, &ContentEvent::PointerUp(point))
                .unwrap();
        } else {
            assert!(
                host.presentation_tab_input(&ContentEvent::PointerUp(point))
                    .unwrap()
            );
        }
        refresh(host);
    }
    fn local_factories() -> Vec<ContainerFactory> {
        vec![
            ContainerFactory::local(
                "scratch",
                "Scratchpad",
                ContainerMultiplicity::Single,
                |id| Ok(local(id)),
            ),
            ContainerFactory::local(
                "notes",
                "Working Notes",
                ContainerMultiplicity::Multiple,
                |id| Ok(local(id)),
            ),
        ]
    }
    #[test]
    fn registered_empty_grid_first_press_survives_paint_and_retired_ax_cannot_create_new_instance()
    {
        use tekes_ui_macos_bridge::content_accessibility::{
            ContentAccessibilityOwner, WindowAccessibilityPublication,
        };
        use tekes_ui_platform_macos::{AccessibilityAction, AccessibilityKey};
        let mut host = host(local_factories());
        let scene = refresh(&mut host);
        assert!(
            !scene.primitives().is_empty(),
            "real grid paints original controls"
        );
        let (_old_id, old_mount, bounds) = grid_tile(&host, "Create Working Notes");
        assert!(bounds.min_y() >= 48.);
        click_grid(&mut host, bounds.center());
        assert_eq!(host.panel_mgr.panels.len(), 2);
        let first = host.layout.presentation.as_ref().unwrap().others_ids()[0].clone();
        assert_eq!(host.layout.order, vec![0, 1]);
        host.layout
            .presentation
            .as_mut()
            .unwrap()
            .toggle_others()
            .unwrap();
        refresh(&mut host);
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().others_ids(),
            std::slice::from_ref(&first)
        );
        host.layout
            .presentation
            .as_mut()
            .unwrap()
            .toggle_others()
            .unwrap();
        host.close_container(&first).unwrap();
        refresh(&mut host);
        let pub_fragment = host.presentation_creation_grid_publication().unwrap();
        let publication = WindowAccessibilityPublication::prepare(vec![pub_fragment]).unwrap();
        assert!(
            !publication
                .dispatch(
                    ContentAccessibilityOwner(super::super::window_switcher::CREATION_GRID_OWNER),
                    &mut host
                        .layout
                        .presentation_creation_grid
                        .as_mut()
                        .unwrap()
                        .host,
                    AccessibilityKey {
                        component: old_mount,
                        part: None,
                    },
                    AccessibilityAction::Press,
                )
                .consumed
        );
        assert!(
            host.layout
                .presentation
                .as_ref()
                .unwrap()
                .others_ids()
                .is_empty()
        );
        let fresh = grid_tile(&host, "Create Working Notes").2.center();
        click_grid(&mut host, fresh);
        assert_eq!(host.panel_mgr.panels.len(), 3);
        assert_ne!(
            host.layout.presentation.as_ref().unwrap().others_ids()[0],
            first
        );
        assert!(host.panel_mgr.panels[1].retired);
    }
    #[test]
    fn registered_creation_chevron_menu_cancel_preserves_selection_and_choice_creates_once() {
        let mut host = host(local_factories());
        let first = host.create_container("notes").unwrap();
        refresh(&mut host);
        let menu = node(&host, "Create Container", true).1.center();
        click(&mut host, menu, true);
        assert!(
            host.layout
                .presentation_tabs
                .as_ref()
                .unwrap()
                .content_host()
                .input_overlay_owner()
                .is_some()
        );
        host.presentation_tab_input(&ContentEvent::Key {
            key: ControlKey::Escape,
            down: true,
        })
        .unwrap();
        refresh(&mut host);
        assert_eq!(host.panel_mgr.panels.len(), 2);
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().selected_tab(),
            Some(&crate::OthersTab::Container(first.clone()))
        );
        click(&mut host, menu, true);
        let row = node(&host, "Working Notes", true).1;
        assert!(
            row.min_y() >= 48.,
            "popup rows escape the tab strip viewport"
        );
        click(&mut host, row.center(), true);
        assert_eq!(host.panel_mgr.panels.len(), 3);
        let second = host.layout.presentation.as_ref().unwrap().others_ids()[1].clone();
        assert_ne!(first, second);
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().selected_tab(),
            Some(&crate::OthersTab::Container(second.clone()))
        );
        let old = node(&host, "Working Notes 1", true).0;
        host.close_container(&first).unwrap();
        let third = host.create_container("notes").unwrap();
        refresh(&mut host);
        assert!(
            !host
                .layout
                .presentation_tabs
                .as_mut()
                .unwrap()
                .accessibility_action(
                    old,
                    tekes_ui_controls::composition::AccessibilityAction::Press
                )
                .consumed
        );
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().selected_tab(),
            Some(&crate::OthersTab::Container(third))
        );
        assert!(
            host.layout
                .presentation
                .as_ref()
                .unwrap()
                .others_ids()
                .contains(&second)
        );
    }
    #[test]
    fn registered_fixed_container_close_then_grid_open_keeps_original_instance_and_edited_content()
    {
        use tekes_ui_controls::composition::TextFieldContent;
        let mut host = crate::AppWindow::from_containers(
            vec![
                local("focus").into(),
                LocalContainer::new(
                    "inspector",
                    Content::new(ComponentId(1), TextFieldContent::new("Title", "")),
                )
                .unwrap()
                .title("Inspector")
                .into(),
            ],
            PresentationOptions::new("focus").others(OthersOptions::new(vec!["inspector".into()])),
        )
        .unwrap()
        .into_host(false);
        refresh(&mut host);
        let instance = host.panel_mgr.panels[1].instance;
        let text = &mut host.text;
        let local = host.panel_mgr.panels[1].local.as_mut().unwrap();
        let frame = Rect::new(0., 0., 300., 200.);
        local
            .render(&mut Scene::new(), text, frame, frame, Theme::LIGHT.into())
            .unwrap();
        local.with_host(&mut |host| {
            host.focus(Some(ComponentId(1)), false);
        });
        local
            .event(
                &ContentEvent::Commit {
                    text: "Retained edit".into(),
                    replacement: None,
                },
                text,
            )
            .unwrap();
        host.close_container("inspector").unwrap();
        refresh(&mut host);
        assert!(host.creation_entries().iter().any(|entry| matches!(entry, tekes_ui_controls::composition::MenuEntry::Item { value, .. } if value == "open:inspector")));
        let point = grid_tile(&host, "Open Inspector").2.center();
        click_grid(&mut host, point);
        assert_eq!(host.panel_mgr.panels.len(), 2);
        assert_eq!(host.panel_mgr.panels[1].instance, instance);
        host.panel_mgr.panels[1]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |host| {
                assert_eq!(
                    host.get(ComponentId(1))
                        .unwrap()
                        .component::<TextFieldContent>()
                        .unwrap()
                        .text(),
                    "Retained edit"
                );
            });
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().selected_tab(),
            Some(&crate::OthersTab::Container("inspector".into()))
        );
    }
    #[test]
    fn registered_multiple_instances_dispatch_same_command_only_to_current_original_owner() {
        let calls = Rc::new(std::cell::RefCell::new(Vec::new()));
        let output = calls.clone();
        let mut host = host(vec![ContainerFactory::local(
            "notes",
            "Notes",
            ContainerMultiplicity::Multiple,
            move |id| {
                let instance = id.to_owned();
                let output = output.clone();
                Ok(local(id)
                    .toolbar(vec![ToolbarItem {
                        id: 7,
                        title: "Touch".into(),
                        enabled: true,
                        geometry_dependent: false,
                    }])
                    .on_command(move |_, _| {
                        output.borrow_mut().push(instance.clone());
                        Ok(())
                    }))
            },
        )]);
        let first = host.create_container("notes").unwrap();
        let second = host.create_container("notes").unwrap();
        refresh(&mut host);
        let point = node(&host, "Touch", false).1.center();
        click(&mut host, point, false);
        assert_eq!(*calls.borrow(), vec![second.clone()]);
        host.layout
            .presentation
            .as_mut()
            .unwrap()
            .select_tab(crate::OthersTab::Container(first.clone()))
            .unwrap();
        refresh(&mut host);
        let (old, frame) = node(&host, "Touch", false);
        click(&mut host, frame.center(), false);
        assert_eq!(*calls.borrow(), vec![second, first.clone()]);
        host.close_container(&first).unwrap();
        host.create_container("notes").unwrap();
        refresh(&mut host);
        assert!(
            !host.panel_mgr.panels[0]
                .mounted_toolbar
                .host
                .accessibility_action(
                    old,
                    tekes_ui_controls::composition::AccessibilityAction::Press
                )
                .consumed
        );
        assert_eq!(calls.borrow().len(), 2);
    }
    #[test]
    fn registered_creation_preserves_declared_list_eligibility_and_real_list_layout() {
        let mut host = host(vec![
            ContainerFactory::local(
                "scratch",
                "Scratchpad",
                ContainerMultiplicity::Single,
                |id| Ok(local(id)),
            ),
            ContainerFactory::local(
                "reading",
                "Reading",
                ContainerMultiplicity::Multiple,
                |id| Ok(local(id).list_height(240.)),
            ),
        ]);
        let scratch = host.create_container("scratch").unwrap();
        let state = host.layout.presentation.as_mut().unwrap();
        assert!(
            !state.tabs().contains(&crate::OthersTab::List),
            "creation without list_height must not invent aggregate eligibility"
        );
        assert!(state.list_ids().is_empty());
        assert!(state.select_tab(crate::OthersTab::List).is_err());
        let whole = Rect::new(0., 0., 1200., 700.);
        let layout = state.layout_with_toolbar(whole, 48.);
        assert!(
            layout
                .frames
                .iter()
                .any(|(id, frame)| id == &scratch && frame.size.height > 0.)
        );
        host.apply_presentation_layout(layout).unwrap();

        let reading = host.create_container("reading").unwrap();
        let state = host.layout.presentation.as_mut().unwrap();
        assert!(state.tabs().contains(&crate::OthersTab::List));
        assert!(
            !state
                .tabs()
                .contains(&crate::OthersTab::Container(reading.clone()))
        );
        assert_eq!(state.selected_tab(), Some(&crate::OthersTab::List));
        assert_eq!(state.list_ids(), vec![reading.as_str()]);
        state.select_tab(crate::OthersTab::List).unwrap();
        let layout = state.layout_with_toolbar(whole, 48.);
        assert_eq!(
            layout
                .frames
                .iter()
                .find(|(id, _)| id == &reading)
                .unwrap()
                .1
                .size
                .height,
            240.
        );
        assert!(!layout.frames.iter().any(|(id, _)| id == &scratch));
        let frames = host.apply_presentation_layout(layout).unwrap();
        assert_eq!(frames[1], Rect::default());
        assert_eq!(frames[2].size.height, 240.);
        host.close_container(&reading).unwrap();
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().tabs(),
            vec![crate::OthersTab::Container(scratch)]
        );
    }
    #[test]
    fn container_modes_are_exclusive_and_last_list_close_preserves_original_tab_identity() {
        use crate::{ContainerPresentation, OthersGroup, OthersTab};
        let members = vec![
            local("focus").into(),
            local("inspector")
                .title("Inspector")
                .presentation(ContainerPresentation::Tab)
                .into(),
            local("reading")
                .title("Reading")
                .presentation(ContainerPresentation::List { height: 160. })
                .into(),
            local("reference")
                .title("Reference")
                .presentation(ContainerPresentation::List { height: 220. })
                .into(),
        ];
        let options = PresentationOptions::new("focus").others(
            OthersOptions::new(vec![
                "inspector".into(),
                "reading".into(),
                "reference".into(),
            ])
            .groups(vec![OthersGroup::new(
                "mixed",
                "Documents",
                "tekes-files",
                vec!["inspector".into(), "reading".into(), "reference".into()],
            )]),
        );
        let mut host = crate::AppWindow::from_containers(members, options)
            .unwrap()
            .into_host(false);
        refresh(&mut host);
        let instance = host.panel_mgr.panels[1].instance;
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().tabs(),
            vec![OthersTab::Container("inspector".into()), OthersTab::List]
        );
        assert!(
            host.layout
                .presentation
                .as_mut()
                .unwrap()
                .select_tab(OthersTab::Container("reading".into()))
                .is_err()
        );
        // Per-instance tabs never expose List members as separate destinations.
        let parts = host.layout.presentation_tabs.as_ref().unwrap().semantics();
        assert!(
            parts
                .iter()
                .flat_map(|node| &node.parts)
                .any(|(_, part)| part.semantics.name == "Inspector")
        );
        assert!(
            !parts
                .iter()
                .flat_map(|node| &node.parts)
                .any(|(_, part)| part.semantics.name == "Reading"
                    || part.semantics.name == "Reference")
        );
        host.presentation_tab_input(&ContentEvent::Key {
            key: ControlKey::Escape,
            down: true,
        })
        .unwrap();
        host.open_creation_choice("open:reading").unwrap();
        refresh(&mut host);
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().selected_tab(),
            Some(&OthersTab::List)
        );
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().list_ids(),
            vec!["reading", "reference"]
        );
        host.close_container("reading").unwrap();
        refresh(&mut host);
        assert!(
            host.layout
                .presentation
                .as_ref()
                .unwrap()
                .tabs()
                .contains(&OthersTab::List)
        );
        host.close_container("reference").unwrap();
        refresh(&mut host);
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().tabs(),
            vec![OthersTab::Container("inspector".into())]
        );
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().selected_tab(),
            Some(&OthersTab::Container("inspector".into()))
        );
        assert_eq!(host.panel_mgr.panels[1].instance, instance);
        assert!(
            !host
                .layout
                .presentation_tabs
                .as_ref()
                .unwrap()
                .semantics()
                .iter()
                .any(|node| node.node.semantics.name == "List")
        );
    }
    #[test]
    fn creation_popup_layers_preserve_tabs_and_original_merged_render_compatibility() {
        use super::super::window_presentation::{render_test_tabs, render_test_tabs_layers};
        let mut host = host(local_factories());
        let scratch = host.create_container("scratch").unwrap();
        refresh(&mut host);
        let before = node(&host, "Scratchpad", true).0;
        let trigger = node(&host, "Create Container", true).1.center();
        click(&mut host, trigger, true);
        assert!(
            host.layout
                .presentation_tabs
                .as_ref()
                .unwrap()
                .content_host()
                .input_overlay_owner()
                .is_some()
        );
        let mut legacy = Scene::new();
        render_test_tabs(
            host.layout.presentation_tabs.as_mut().unwrap(),
            &mut legacy,
            &mut host.text,
            Theme::LIGHT.into(),
        )
        .unwrap();
        let mut base = Scene::new();
        let mut overlays = Scene::new();
        render_test_tabs_layers(
            host.layout.presentation_tabs.as_mut().unwrap(),
            &mut base,
            &mut overlays,
            &mut host.text,
            Theme::LIGHT.into(),
        )
        .unwrap();
        let mut merged = Scene::new();
        for primitive in base.primitives().iter().chain(overlays.primitives()) {
            merged.push(primitive.clone());
        }
        assert_eq!(
            format!("{:?}", merged.primitives()),
            format!("{:?}", legacy.primitives())
        );
        assert!(!overlays.primitives().is_empty());
        assert_eq!(node(&host, "Scratchpad", true).0, before);
        host.presentation_tab_input(&ContentEvent::Key {
            key: ControlKey::Escape,
            down: true,
        })
        .unwrap();
        refresh(&mut host);
        assert!(
            host.layout
                .presentation_tabs
                .as_ref()
                .unwrap()
                .content_host()
                .input_overlay_owner()
                .is_none()
        );
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().selected_tab(),
            Some(&crate::OthersTab::Container(scratch))
        );
        assert_eq!(node(&host, "Scratchpad", true).0, before);
    }
    #[test]
    fn open_container_request_deduplicates_retargets_and_cleans_up_on_close() {
        let mut h = host(vec![ContainerFactory::local(
            "notes",
            "Notes",
            ContainerMultiplicity::Multiple,
            |id| {
                LocalContainer::new(
                    id,
                    Content::new(
                        ComponentId(91),
                        tekes_ui_controls::composition::TextContent::new(id),
                    ),
                )
            },
        )]);
        let first = h
            .open_container_request(crate::ContainerOpenRequest::OpenOrCreate {
                factory_id: "notes".into(),
                dedup_key: Some("artifact:alpha".into()),
                title: Some("shared.txt".into()),
            })
            .unwrap()
            .expect("created first");
        assert_eq!(
            h.panel_mgr
                .panels
                .iter()
                .find(|p| p.module_id == first)
                .and_then(|p| p.options.title.as_deref()),
            Some("shared.txt")
        );
        let deduped = h
            .open_container_request(crate::ContainerOpenRequest::OpenOrCreate {
                factory_id: "notes".into(),
                dedup_key: Some("artifact:alpha".into()),
                title: Some("shared.txt (v2)".into()),
            })
            .unwrap()
            .expect("deduped");
        assert_eq!(deduped, first);
        assert_eq!(
            h.panel_mgr
                .panels
                .iter()
                .find(|p| p.module_id == first)
                .and_then(|p| p.options.title.as_deref()),
            Some("shared.txt (v2)")
        );
        let second = h
            .open_container_request(crate::ContainerOpenRequest::OpenOrCreate {
                factory_id: "notes".into(),
                dedup_key: Some("artifact:beta".into()),
                title: Some("notes.md".into()),
            })
            .unwrap()
            .expect("created second");
        assert_ne!(second, first);

        // Close first, then re-opening the same dedup_key creates a fresh instance rather than a retired id.
        h.close_container(&first).unwrap();
        let recreated = h
            .open_container_request(crate::ContainerOpenRequest::OpenOrCreate {
                factory_id: "notes".into(),
                dedup_key: Some("artifact:alpha".into()),
                title: Some("shared.txt".into()),
            })
            .unwrap()
            .expect("recreated");
        assert_ne!(recreated, first);
        assert_ne!(recreated, second);
    }

    struct StubCommandWindow;

    impl tekes_ui_module_runtime::ContentClipboard for StubCommandWindow {
        fn clipboard_text(&self) -> Option<String> {
            None
        }
        fn set_clipboard_text(&self, _: &str) {}
    }

    impl super::super::HostEventWindow for StubCommandWindow {
        fn is_active(&self) -> bool {
            true
        }
        fn is_key_window(&self) -> bool {
            true
        }
        fn request_redraw(&self) {}
        fn set_text_input_state(&self, _: Option<tekes_ui_platform_macos::TextInputState>) {}
        fn accessibility_publication(
            &self,
        ) -> Option<tekes_ui_macos_bridge::content_accessibility::WindowAccessibilityPublication>
        {
            None
        }
        fn try_titlebar_double_click(&self) -> bool {
            false
        }
        fn try_begin_titlebar_drag(&self) -> bool {
            false
        }
        fn titlebar_safe_area(&self) -> (f64, f64) {
            (48., 0.)
        }
        fn draw_host(&self, _: &mut Host) -> Result<()> {
            Ok(())
        }
        fn open_settings_on_host(&self, _: &mut Host) -> Result<()> {
            Ok(())
        }
        fn set_title(&self, _: &str) {}
        fn open_app_window(
            &self,
            _: crate::AppWindow,
            _: tekes_ui_platform_macos::WindowConfig,
        ) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    fn hiding_empty_others_retires_creation_grid_paint_input_focus_and_ax() {
        let mut host_instance = host(local_factories());
        let initial_scene = refresh(&mut host_instance);
        assert!(host_instance.layout.presentation_creation_grid.is_some());
        assert!(
            host_instance
                .presentation_creation_grid_publication()
                .is_some()
        );
        assert!(!initial_scene.primitives().is_empty());

        let (old_id, old_mount, tile_rect) = grid_tile(&host_instance, "Create Working Notes");
        {
            let grid = host_instance
                .layout
                .presentation_creation_grid
                .as_mut()
                .unwrap();
            assert!(grid.host.focus(Some(old_id), true));
            assert_eq!(grid.host.focused(), Some(old_id));
        }

        host_instance.toggle_visibility(1).unwrap();
        assert!(
            !host_instance
                .layout
                .presentation
                .as_ref()
                .unwrap()
                .others_visible()
        );
        assert!(host_instance.layout.presentation_creation_grid.is_none());
        assert!(host_instance.layout.presentation_switcher.grid.is_empty());
        assert!(
            host_instance
                .presentation_creation_grid_publication()
                .is_none()
        );
        assert!(
            !host_instance
                .presentation_creation_grid_input(&ContentEvent::PointerDown(tile_rect.center()))
                .unwrap()
        );

        let hidden_scene = refresh(&mut host_instance);
        assert!(host_instance.layout.presentation_creation_grid.is_none());
        assert!(
            host_instance
                .presentation_creation_grid_publication()
                .is_none()
        );
        assert!(hidden_scene.primitives().is_empty());

        host_instance.toggle_visibility(1).unwrap();
        let reopened_scene = refresh(&mut host_instance);
        assert!(host_instance.layout.presentation_creation_grid.is_some());
        assert!(
            host_instance
                .presentation_creation_grid_publication()
                .is_some()
        );
        assert!(!reopened_scene.primitives().is_empty());
        let (_, new_mount, fresh_rect) = grid_tile(&host_instance, "Create Working Notes");
        assert_ne!(new_mount, old_mount);
        click_grid(&mut host_instance, fresh_rect.center());
        assert_eq!(host_instance.panel_mgr.panels.len(), 2);

        // Also verify direct state.toggle_others() + refresh() retires CreationGrid.
        let mut state_host = host(local_factories());
        refresh(&mut state_host);
        assert!(state_host.layout.presentation_creation_grid.is_some());
        state_host
            .layout
            .presentation
            .as_mut()
            .unwrap()
            .toggle_others()
            .unwrap();
        let state_hidden_scene = refresh(&mut state_host);
        assert!(state_host.layout.presentation_creation_grid.is_none());
        assert!(
            state_host
                .presentation_creation_grid_publication()
                .is_none()
        );
        assert!(state_hidden_scene.primitives().is_empty());

        // Also verify Event::Command(CommandId(COMMAND_BASE)) retires CreationGrid immediately.
        let mut cmd_host = host(local_factories());
        refresh(&mut cmd_host);
        assert!(cmd_host.layout.presentation_creation_grid.is_some());
        let outcome = cmd_host
            .presentation_event(
                &Event::Command(tekes_ui_platform_macos::CommandId(
                    super::super::window_presentation::COMMAND_BASE,
                )),
                &StubCommandWindow,
            )
            .unwrap();
        assert_eq!(
            outcome,
            super::super::window_presentation::PresentationEventResult::Handled
        );
        assert!(
            !cmd_host
                .layout
                .presentation
                .as_ref()
                .unwrap()
                .others_visible()
        );
        assert!(cmd_host.layout.presentation_creation_grid.is_none());
        let cmd_hidden_scene = refresh(&mut cmd_host);
        assert!(cmd_host.layout.presentation_creation_grid.is_none());
        assert!(cmd_hidden_scene.primitives().is_empty());
    }

    #[test]
    fn hiding_others_closes_open_switcher_popup_menu() {
        let mut host = host(local_factories());
        refresh(&mut host);
        let menu = node(&host, "Create Container", true).1.center();
        click(&mut host, menu, true);
        assert!(
            host.layout
                .presentation_tabs
                .as_ref()
                .unwrap()
                .content_host()
                .input_overlay_owner()
                .is_some()
        );
        assert!(host.switcher_overlay_active());

        host.toggle_visibility(1).unwrap();
        refresh(&mut host);

        assert!(!host.switcher_overlay_active());
        assert!(
            host.layout
                .presentation_tabs
                .as_ref()
                .unwrap()
                .content_host()
                .input_overlay_owner()
                .is_none()
        );
        assert!(host.presentation_tabs_publication().is_none());
    }
}
