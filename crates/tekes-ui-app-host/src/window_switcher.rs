//! Header-only original Tabs; PresentationState owns every destination.
use super::*;
use crate::OthersTab;
use tekes_ui_controls::{
    ScrollArea,
    composition::{
        Button, ButtonImagePosition, Content, ContentHost, GridContent, IconContent, MenuContent,
        MenuEntry, ScrollContent, StackContent, TabStripContent, TabStripItem, TextContent,
        ToolbarCommandBinding, ToolbarGroup, ToolbarHost, ToolbarPlacement, ToolbarRegion,
        ToolbarRegistration,
    },
};
const OWNER: u64 = u64::MAX - 1;
pub(super) const CREATION_GRID_OWNER: u64 = u64::MAX - 2;
const GROUP: ComponentId = ComponentId(999_999);
pub(super) const SCROLL: ComponentId = ComponentId(999_996);
pub(super) const STRIP: ComponentId = ComponentId(999_995);
const ROW: ComponentId = ComponentId(999_994);
pub(super) const CREATE: ComponentId = ComponentId(999_992);
pub(super) const OVERFLOW: ComponentId = ComponentId(999_986);
const CREATION_GRID_ROOT: ComponentId = ComponentId(1_100_000);
#[derive(Clone, Debug)]
pub(super) enum SwitcherAction {
    Tabs,
    Menu,
    Overflow,
}
pub(super) struct CreationGrid {
    pub(super) host: ContentHost,
    pub(super) choices: Vec<(ComponentId, String)>,
    pub(super) frame: Rect,
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Item {
    pub(super) key: ComponentId,
    title: String,
    pub(super) tab: OthersTab,
    selected: bool,
    closable: bool,
}
#[derive(Default)]
pub(super) struct SwitcherState {
    pub(super) items: Vec<Item>,
    pub(super) grid: Vec<MenuEntry>,
    creation: Vec<MenuEntry>,
    width: f32,
    viewport: Rect,
    overflowing: bool,
}
fn switcher_horizontal_inset() -> f32 {
    tekes_ui_tokens::Spacing::Regular.value()
}
fn switcher_tab_padding(text: &mut Text) -> f32 {
    TabStripContent::toolbar_tab_insets(text).0
}
fn switcher_tab_leading_padding(text: &mut Text) -> f32 {
    TabStripContent::toolbar_tab_leading_inset(text)
}
fn switcher_icon_slot_width(text: &mut Text) -> f32 {
    let mut button = Button::new("");
    button.set_variant(tekes_ui_controls::ButtonVariant::Toolbar);
    button.set_toolbar_icon_slot(true);
    tekes_ui_controls::composition::Component::measure(
        &mut button,
        text,
        tekes_ui_scene::Size::new(1000., 64.),
    )
    .size
    .width
}
fn overflow_entries(items: &[Item]) -> Vec<MenuEntry> {
    items
        .iter()
        .enumerate()
        .map(|(index, item)| MenuEntry::Item {
            value: item.key.0.to_string(),
            label: if item.title.trim().is_empty() {
                format!("Tab {}", index + 1)
            } else {
                item.title.clone()
            },
            checked: Some(item.selected),
            disabled: false,
        })
        .collect()
}
fn icon(id: ComponentId, name: &str, extensions: &[tekes_ui_icons::Glyph]) -> Result<Content> {
    Ok(Content::new(
        id,
        IconContent::new_with_extensions(name, extensions)
            .map_err(|e| anyhow::anyhow!("switcher icon: {e:?}"))?,
    ))
}
impl Host {
    /// Opt-in evidence for the native header scroll path; never logs labels or text.
    pub(super) fn trace_presentation_scroll(&self, stage: &str) {
        if std::env::var_os("TEKESUI_OTHERS_SCROLL_TRACE").is_none() {
            return;
        }
        let Some(host) = &self.layout.presentation_tabs else {
            eprintln!("OTHERS_SCROLL_STATE stage={stage} mounted=false");
            return;
        };
        let Some(node) = host.content_host().get(SCROLL) else {
            return;
        };
        let Some(scroll) = node.component::<ScrollContent>() else {
            return;
        };
        let selected = host
            .content_host()
            .get(STRIP)
            .and_then(|node| node.component::<TabStripContent>())
            .map(TabStripContent::selected);
        eprintln!(
            "OTHERS_SCROLL_STATE stage={stage} offset={:?} visual={:?} viewport={:?} document={:?} frame={:?} selected={selected:?} capture={} overlay={}",
            scroll.offset(),
            scroll.scroll().visual_offset(),
            scroll.scroll().viewport_size(),
            scroll.scroll().document_size(),
            node.frame(),
            host.content_host().pointer_capture().is_some(),
            host.content_host().input_overlay_owner().is_some()
        );
    }
    fn switcher_items(&self) -> Vec<Item> {
        let state = self.layout.presentation.as_ref().unwrap();
        state
            .tabs()
            .into_iter()
            .map(|tab| {
                let (key, title) = match &tab {
                    OthersTab::Container(id) => {
                        let panel = self
                            .panel_mgr
                            .panels
                            .iter()
                            .find(|panel| panel.module_id == *id)
                            .unwrap();
                        (
                            ComponentId(2_000_000 + panel.instance),
                            panel.options.title.clone().unwrap_or_else(|| id.clone()),
                        )
                    }
                    OthersTab::List => (ComponentId(999_990), "List".into()),
                };
                Item {
                    key,
                    title,
                    selected: state.selected_tab() == Some(&tab),
                    closable: matches!(&tab, OthersTab::Container(id) if id != state.focus_id()),
                    tab,
                }
            })
            .collect()
    }
    pub(super) fn measure_switcher_widths(&mut self) -> (f32, f32) {
        if self
            .layout
            .presentation
            .as_ref()
            .is_none_or(|state| !state.others_visible())
        {
            return (0., 0.);
        }
        let visible = self.switcher_items();
        let has_create = !self.creation_entries().is_empty();
        if visible.is_empty() && !has_create {
            return (0., 0.);
        }
        let selected = visible.iter().position(|item| item.selected).unwrap_or(0);
        let items = visible
            .iter()
            .map(|item| TabStripItem {
                label: Content::new(item.key, TextContent::new(&item.title)),
                name: item.title.clone(),
                closable: item.closable,
            })
            .collect();
        let mut strip = TabStripContent::new(items, selected);
        strip.set_toolbar_presentation(true);
        let full_tabs_w = if visible.is_empty() {
            0.
        } else {
            tekes_ui_controls::composition::Component::measure(
                &mut strip,
                &mut self.text,
                tekes_ui_scene::Size::new(100_000., 64.),
            )
            .size
            .width
        };
        let selected_tab_w = if visible.is_empty() {
            0.
        } else {
            strip.selected_rect().size.width
        };
        let create_w = if has_create {
            switcher_icon_slot_width(&mut self.text)
        } else {
            0.
        };
        let inset_x = switcher_horizontal_inset()
            + switcher_tab_leading_padding(&mut self.text)
            + switcher_tab_padding(&mut self.text);
        (full_tabs_w + create_w + inset_x, selected_tab_w + create_w)
    }
    pub(super) fn presentation_creation_frame(&self) -> Option<Rect> {
        let state = self.layout.presentation.as_ref()?;
        if !state.others_visible()
            || state.others_expanded()
            || !state.others_ids().is_empty()
            || self.creation_choices().is_empty()
        {
            return None;
        }
        let tabs = self.layout.presentation_layout.tabs?;
        let height = self
            .layout
            .presentation_layout
            .frames
            .iter()
            .map(|(_, frame)| frame.max_y())
            .fold(tabs.max_y(), f32::max);
        Some(Rect::new(
            tabs.min_x(),
            self.layout
                .container_window_boundary
                .unwrap_or(tabs.max_y()),
            tabs.size.width,
            (height
                - self
                    .layout
                    .container_window_boundary
                    .unwrap_or(tabs.max_y()))
            .max(0.),
        ))
    }
    pub(super) fn presentation_creation_grid_rect(&self, whole: Rect) -> Option<Rect> {
        let mut frame = self.presentation_creation_frame()?;
        frame.size.height = (whole.max_y() - frame.min_y()).max(0.);
        let pad = tekes_ui_tokens::Spacing::Loose.value();
        Some(Rect::new(
            frame.min_x() + pad,
            frame.min_y() + pad,
            (frame.size.width - pad * 2.).max(0.),
            (frame.size.height - pad * 2.).max(0.),
        ))
    }
    pub(super) fn presentation_switcher_regions(
        &self,
        frame: Rect,
        _whole: Rect,
    ) -> Vec<ToolbarRegion> {
        let inset = switcher_horizontal_inset().min(frame.size.width);
        let content_frame = Rect::new(
            frame.min_x(),
            frame.min_y(),
            (frame.size.width - inset).max(0.),
            frame.size.height,
        );
        vec![ToolbarRegion::new(ComponentId(OWNER), content_frame)]
    }
    pub(super) fn retire_presentation_creation_grid(&mut self) {
        if let Some(mut grid) = self.layout.presentation_creation_grid.take() {
            grid.host.cancel();
            grid.host.focus(None, false);
        }
        self.layout.presentation_switcher.grid.clear();
    }
    pub(super) fn retire_hidden_others_chrome(&mut self) {
        if let Some(tabs) = &mut self.layout.presentation_tabs {
            tabs.blur();
        }
        self.retire_presentation_creation_grid();
    }
    pub(super) fn sync_presentation_switcher(&mut self, whole: Rect) -> Result<()> {
        let Some(frame) = self.presentation_switcher_frame() else {
            self.retire_hidden_others_chrome();
            return Ok(());
        };
        let visible = self.switcher_items();
        let grid = if self.presentation_creation_frame().is_some() {
            self.creation_entries()
        } else {
            Vec::new()
        };
        let creation = self.creation_entries();
        let regular = tekes_ui_tokens::Spacing::Regular.value();
        let inset = switcher_horizontal_inset();
        let leading_pad = switcher_tab_leading_padding(&mut self.text);
        let trailing_pad = switcher_tab_padding(&mut self.text);
        let selected = visible.iter().position(|item| item.selected).unwrap_or(0);
        let (overflowing, compression_budget) = {
            if visible.is_empty() {
                (false, None)
            } else {
                let effective_trailing = inset.min(frame.size.width);
                let inner_w = (frame.size.width - effective_trailing).max(0.);
                let create_w = if !creation.is_empty() {
                    switcher_icon_slot_width(&mut self.text)
                } else {
                    0.
                };
                let scroll_gutter_x = leading_pad + trailing_pad;
                let available_no_overflow = (inner_w - create_w).max(0.);
                let budget_no_overflow = (available_no_overflow - scroll_gutter_x).max(0.);
                let probe_items = visible
                    .iter()
                    .map(|item| TabStripItem {
                        label: Content::new(item.key, TextContent::new(&item.title)),
                        name: item.title.clone(),
                        closable: item.closable,
                    })
                    .collect();
                let mut probe = TabStripContent::new(probe_items, selected);
                probe.set_toolbar_presentation(true);
                probe.set_compression_budget(Some(budget_no_overflow));
                let measured_w = tekes_ui_controls::composition::Component::measure(
                    &mut probe,
                    &mut self.text,
                    frame.size,
                )
                .size
                .width;
                if measured_w + scroll_gutter_x > available_no_overflow + 0.5 {
                    let overflow_w = switcher_icon_slot_width(&mut self.text);
                    let available_with_overflow = (inner_w - create_w - overflow_w).max(0.);
                    (
                        true,
                        Some((available_with_overflow - scroll_gutter_x).max(0.)),
                    )
                } else {
                    (false, Some(budget_no_overflow))
                }
            }
        };
        let structural = self.layout.presentation_tabs.is_none()
            || self.layout.presentation_switcher.overflowing != overflowing
            || self
                .layout
                .presentation_switcher
                .items
                .iter()
                .map(|item| (&item.key, &item.title, item.closable))
                .ne(visible
                    .iter()
                    .map(|item| (&item.key, &item.title, item.closable)))
            || self.layout.presentation_switcher.creation != creation;
        let uncommitted_selection = self
            .layout
            .presentation_tabs
            .as_ref()
            .and_then(|host| host.content_host().get(STRIP))
            .and_then(|node| node.component::<TabStripContent>())
            .is_some_and(|strip| strip.selected() != selected);
        let selection_changed = uncommitted_selection
            || structural
            || self.layout.presentation_switcher.width != frame.size.width
            || self
                .layout
                .presentation_switcher
                .items
                .iter()
                .map(|item| item.selected)
                .ne(visible.iter().map(|item| item.selected));
        if self.layout.presentation_tabs.is_none() {
            self.layout.presentation_tabs = Some(
                ToolbarHost::new(ComponentId(999_998), OWNER, whole)
                    .map_err(|e| anyhow::anyhow!("switcher toolbar: {e:?}"))?,
            );
        }
        let choices = self.creation_choices();
        let regions = self.presentation_switcher_regions(frame, whole);
        let host = self.layout.presentation_tabs.as_mut().unwrap();
        host.set_focus_wrap(false);
        host.set_regions(OWNER, whole, regions)
            .map_err(|e| anyhow::anyhow!("switcher regions: {e:?}"))?;
        host.set_region_horizontal_inset(ComponentId(OWNER), Some(0.))
            .map_err(|e| anyhow::anyhow!("switcher inset: {e:?}"))?;
        if structural {
            let items = visible
                .iter()
                .map(|item| TabStripItem {
                    label: Content::new(item.key, TextContent::new(&item.title)),
                    name: item.title.clone(),
                    closable: item.closable,
                })
                .collect();
            let mut strip = TabStripContent::new(items, selected);
            strip.set_toolbar_presentation(true);
            strip.set_compression_budget(compression_budget);
            // Resolve the reveal range using the same shared natural-title layout.
            tekes_ui_controls::composition::Component::measure(
                &mut strip,
                &mut self.text,
                frame.size,
            );
            let selected_rect = strip.selected_rect();
            let mut scroll = ScrollContent::new(ScrollArea::default(), Content::new(STRIP, strip))
                .horizontal(true)
                .compact_toolbar_tabs_leading(true);
            scroll.reveal_horizontal(selected_rect);
            let mut children = vec![Content::new(SCROLL, scroll)];
            let mut bindings = vec![ToolbarCommandBinding {
                target: STRIP,
                action: None,
                command: 0,
                source: SwitcherAction::Tabs,
            }];
            if overflowing {
                let mut overflow_menu = MenuContent::new("All tabs", Vec::new())
                    .with_trigger_content(
                        "All tabs",
                        icon(
                            ComponentId(OVERFLOW.0 + 1),
                            "tekes-expand",
                            &self.extension_icons,
                        )?,
                    )
                    .map_err(|e| anyhow::anyhow!("overflow trigger: {e:?}"))?;
                overflow_menu.set_popup_viewport(Some(whole));
                overflow_menu.set_trigger_variant(tekes_ui_controls::ButtonVariant::Toolbar);
                overflow_menu.set_trigger_selection_fill_only(true);
                overflow_menu.set_trigger_toolbar_icon_slot(true);
                overflow_menu
                    .set_entries(overflow_entries(&visible))
                    .map_err(|e| anyhow::anyhow!("overflow menu: {e:?}"))?;
                children.push(Content::new(OVERFLOW, overflow_menu));
                bindings.push(ToolbarCommandBinding {
                    target: OVERFLOW,
                    action: None,
                    command: 0,
                    source: SwitcherAction::Overflow,
                });
            }
            if !creation.is_empty() {
                let mut menu = MenuContent::new("Create Container", Vec::new())
                    .with_trigger_content(
                        "Create Container",
                        icon(
                            ComponentId(CREATE.0 + 1),
                            "tekes-new",
                            &self.extension_icons,
                        )?,
                    )
                    .map_err(|e| anyhow::anyhow!("creation trigger: {e:?}"))?;
                menu.set_popup_viewport(Some(whole));
                menu.set_trigger_variant(tekes_ui_controls::ButtonVariant::Toolbar);
                menu.set_trigger_selection_fill_only(true);
                menu.set_trigger_toolbar_icon_slot(true);
                menu.set_entries(creation.clone())
                    .map_err(|e| anyhow::anyhow!("creation menu: {e:?}"))?;
                children.push(Content::new(CREATE, menu));
                bindings.push(ToolbarCommandBinding {
                    target: CREATE,
                    action: None,
                    command: 0,
                    source: SwitcherAction::Menu,
                });
            }
            let row = Content::new(
                ROW,
                StackContent::horizontal(0., children).with_flexible_child(SCROLL),
            );
            host.register(ToolbarRegistration {
                region: ComponentId(OWNER),
                order: 0,
                group: Content::new(
                    GROUP,
                    ToolbarGroup::new(ToolbarPlacement::Navigation, vec![row]),
                ),
                bindings,
            })
            .map_err(|e| anyhow::anyhow!("switcher strip: {e:?}"))?;
        } else if selection_changed {
            let mut rect = Rect::default();
            let text = &mut self.text;
            host.update_component::<TabStripContent>(GROUP, STRIP, |strip| {
                strip.select(selected);
                strip.set_compression_budget(compression_budget);
                tekes_ui_controls::composition::Component::measure(strip, text, frame.size);
                rect = strip.selected_rect();
            })
            .map_err(|e| anyhow::anyhow!("switcher selection: {e:?}"))?;
            host.update_component::<ScrollContent>(GROUP, SCROLL, |scroll| {
                scroll.reveal_horizontal(rect)
            })
            .map_err(|e| anyhow::anyhow!("switcher reveal: {e:?}"))?;
            if overflowing {
                let entries = overflow_entries(&visible);
                host.update_component::<MenuContent>(GROUP, OVERFLOW, |menu| {
                    let _ = menu.set_entries(entries);
                })
                .map_err(|e| anyhow::anyhow!("overflow entries: {e:?}"))?;
            }
        }
        if !structural && self.layout.presentation_switcher.viewport != whole {
            if !creation.is_empty() {
                host.update_component::<MenuContent>(GROUP, CREATE, |menu| {
                    menu.set_popup_viewport(Some(whole))
                })
                .map_err(|e| anyhow::anyhow!("creation popup viewport: {e:?}"))?;
            }
            if overflowing {
                host.update_component::<MenuContent>(GROUP, OVERFLOW, |menu| {
                    menu.set_popup_viewport(Some(whole))
                })
                .map_err(|e| anyhow::anyhow!("overflow popup viewport: {e:?}"))?;
            }
        }
        if grid.is_empty() {
            self.retire_presentation_creation_grid();
        } else if self.layout.presentation_switcher.grid != grid
            || self.layout.presentation_creation_grid.is_none()
        {
            let mut children = Vec::new();
            let mut bindings = Vec::new();
            for (index, entry) in grid.iter().enumerate() {
                let MenuEntry::Item {
                    value,
                    label,
                    disabled,
                    ..
                } = entry
                else {
                    unreachable!()
                };
                let (_, _, image, _) = choices.iter().find(|(id, _, _, _)| id == value).unwrap();
                let id = ComponentId(CREATION_GRID_ROOT.0 + 10 + index as u64 * 10);
                let mut button =
                    Button::icon_label_with_extensions(image, label.clone(), &self.extension_icons)
                        .map_err(|e| anyhow::anyhow!("creation tile icon: {e:?}"))?
                        .with_accessible_name(if value.starts_with("open:") {
                            label.clone()
                        } else {
                            format!("Create {label}")
                        });
                button.set_image_position(ButtonImagePosition::Above);
                button.set_disabled(*disabled);
                children.push(Content::new(id, button));
                bindings.push((id, value.clone()));
            }
            let mut model = tekes_ui_controls::extended::Grid::new(2);
            model.gap_x = regular;
            model.gap_y = regular;
            let root = Content::new(CREATION_GRID_ROOT, GridContent::new(model, children))
                .with_surface("panel")
                .map_err(|e| anyhow::anyhow!("creation grid surface: {e:?}"))?;
            let mut grid_host =
                ContentHost::new(root).map_err(|e| anyhow::anyhow!("creation grid host: {e:?}"))?;
            grid_host.set_action_events(true);
            grid_host.set_reduce_transparency(self.layout.reduce_transparency);
            let grid_frame = self
                .presentation_creation_grid_rect(whole)
                .unwrap_or_default();
            self.layout.presentation_creation_grid = Some(CreationGrid {
                host: grid_host,
                choices: bindings,
                frame: grid_frame,
            });
        } else if self.layout.presentation_creation_grid.is_some() {
            let grid_frame = self
                .presentation_creation_grid_rect(whole)
                .unwrap_or_default();
            if let Some(existing) = &mut self.layout.presentation_creation_grid {
                existing.frame = grid_frame;
            }
        }
        self.layout.presentation_switcher = SwitcherState {
            items: visible,
            grid,
            creation,
            width: frame.size.width,
            viewport: whole,
            overflowing,
        };
        Ok(())
    }

    /// Paint subtle chrome separators and overflow edge fades over the switcher
    /// base layer before open popup menus are composited.
    pub(super) fn paint_switcher_chrome_decorators(
        scene: &mut Scene,
        host: &ToolbarHost<SwitcherAction>,
        frame: Rect,
        whole: Rect,
        palette: Palette,
        backing_scale: f32,
    ) {
        if frame.size.width <= 0. || frame.size.height <= 0. {
            return;
        }
        let regular = tekes_ui_tokens::Spacing::Regular.value();
        let (sep_w, sep_ink) = tekes_ui_controls::feedback_view::SurfaceView::decorative_border(
            palette,
            backing_scale,
        );
        let sep_pad_y = regular.min(frame.size.height * 0.25);
        let sep_h = (frame.size.height - sep_pad_y * 2.).max(0.);
        if sep_w > 0. && sep_h > 0. {
            scene.push_clip(frame);
            if frame.min_x() > whole.min_x() + 0.5 {
                scene.push_quad(tekes_ui_scene::Quad::new(
                    Rect::new(frame.min_x(), frame.min_y() + sep_pad_y, sep_w, sep_h),
                    sep_ink,
                ));
            }
            if frame.max_x() + 0.5 < whole.max_x() {
                scene.push_quad(tekes_ui_scene::Quad::new(
                    Rect::new(
                        (frame.max_x() - sep_w).max(frame.min_x()),
                        frame.min_y() + sep_pad_y,
                        sep_w,
                        sep_h,
                    ),
                    sep_ink,
                ));
            }
            scene.pop_clip();
        }
        let Some(scroll_node) = host.content_host().get(SCROLL) else {
            return;
        };
        let Some(scroll_content) = scroll_node.component::<ScrollContent>() else {
            return;
        };
        let viewport = scroll_node.frame();
        if viewport.size.width <= 0. || viewport.size.height <= 0. {
            return;
        }
        let scroll = scroll_content.scroll();
        let real_doc_w = scroll.document_size().width;
        let vp_w = scroll.viewport_size().width;
        if real_doc_w <= vp_w + 0.5 {
            return;
        }
        let ground = palette
            .color("surface-0")
            .unwrap_or(tekes_ui_tokens::Rgba::new(0., 0., 0., 0.));
        let fade_w = tekes_ui_tokens::Spacing::Loose.value().min(vp_w * 0.25);
        if fade_w <= 0.5 {
            return;
        }
        let offset_x = scroll.visual_offset().x;
        let has_leading_clip = offset_x > 0.5;
        let has_trailing_clip = offset_x + vp_w < real_doc_w - 0.5;
        if !has_leading_clip && !has_trailing_clip {
            return;
        }
        const STEPS: [f32; 4] = [0.92, 0.64, 0.36, 0.14];
        let step_w = fade_w / STEPS.len() as f32;
        scene.push_clip(viewport);
        if has_leading_clip {
            for (index, alpha) in STEPS.iter().copied().enumerate() {
                let mut color = ground;
                color.a *= alpha;
                scene.push_quad(tekes_ui_scene::Quad::new(
                    Rect::new(
                        viewport.min_x() + index as f32 * step_w,
                        viewport.min_y(),
                        step_w,
                        viewport.size.height,
                    ),
                    color,
                ));
            }
        }
        if has_trailing_clip {
            for (index, alpha) in STEPS.iter().rev().copied().enumerate() {
                let mut color = ground;
                color.a *= alpha;
                scene.push_quad(tekes_ui_scene::Quad::new(
                    Rect::new(
                        viewport.max_x() - fade_w + index as f32 * step_w,
                        viewport.min_y(),
                        step_w,
                        viewport.size.height,
                    ),
                    color,
                ));
            }
        }
        scene.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Container, LocalContainer, OthersGroup, OthersOptions, PresentationOptions};
    use tekes_ui_controls::composition::{
        AccessibilityAction, TextContent, ToolbarAccessibilityTarget,
    };
    fn members() -> Vec<Container> {
        ["focus", "inspector", "first", "second"]
            .into_iter()
            .enumerate()
            .map(|(index, id)| {
                LocalContainer::new(
                    id,
                    Content::new(
                        ComponentId(1),
                        TextContent::new(format!("Original {index}")),
                    ),
                )
                .unwrap()
                .title(id)
                .switcher_icon("tekes-file-text")
                .into()
            })
            .collect()
    }
    fn options() -> PresentationOptions {
        PresentationOptions::new("focus").others(
            OthersOptions::new(vec!["inspector".into(), "first".into(), "second".into()]).groups(
                vec![OthersGroup::new(
                    "documents",
                    "Documents",
                    "tekes-files",
                    vec!["focus".into(), "first".into(), "second".into()],
                )],
            ),
        )
    }
    fn fixture() -> Host {
        let mut host = Host::from_containers(members(), false, None, Some(options()));
        assert!(host.mount_columns());
        host
    }
    fn paint(host: &mut Host, width: f32) {
        let whole = Rect::new(0., 0., 1200., 700.);
        let layout = host
            .layout
            .presentation
            .as_ref()
            .unwrap()
            .layout_with_toolbar(whole, 48.);
        let frames = host.apply_presentation_layout(layout).unwrap();
        for (panel, frame) in host.panel_mgr.panels.iter_mut().zip(frames) {
            panel.bounds = frame;
        }
        if let Some(frame) = &mut host.layout.presentation_layout.tabs {
            frame.size.width = width;
        }
        host.paint_presentation(&mut Scene::new(), whole, Theme::LIGHT.into())
            .unwrap();
    }
    fn paint_with_locals(host: &mut Host, width: f32) {
        struct NoopIcons;
        impl tekes_ui_controls::layout_view::IconRenderer for NoopIcons {
            fn draw_icon(&mut self, _: &mut Scene, _: &str, _: Rect, _: tekes_ui_tokens::Rgba) {}
            fn prepare_icon(
                &mut self,
                _: &str,
                _: f32,
                _: f32,
                _: tekes_ui_tokens::Rgba,
            ) -> std::result::Result<
                tekes_ui_controls::composition::IconImage,
                tekes_ui_controls::composition::IconRenderError,
            > {
                Ok(tekes_ui_controls::composition::IconImage::new(
                    tekes_ui_scene::ImageId(1),
                    std::rc::Rc::new(()),
                ))
            }
        }
        paint(host, width);
        for panel in &mut host.panel_mgr.panels {
            let frame = panel.bounds;
            if frame.size.width > 0.
                && let Some(local) = &mut panel.local
            {
                local.with_host(&mut |content| {
                    let mut icons = NoopIcons;
                    let mut renderer = tekes_ui_controls::composition::WithIconRenderer::new(
                        &mut host.text,
                        &mut icons,
                    );
                    content
                        .render(
                            &mut Scene::new(),
                            &mut renderer,
                            frame,
                            frame,
                            Theme::LIGHT.into(),
                        )
                        .unwrap();
                });
            }
        }
    }
    fn target(host: &Host, name: &str) -> (ToolbarAccessibilityTarget, Rect) {
        host.layout
            .presentation_tabs
            .as_ref()
            .unwrap()
            .semantics()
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
            .unwrap_or_else(|| panic!("missing switcher target {name}"))
    }
    fn native_pointer(host: &mut Host, point: Point, down: bool) {
        let native = Event::Mouse(MouseEvent {
            kind: if down {
                MouseEventKind::Down {
                    button: MouseButton::Left,
                    click_count: 1,
                }
            } else {
                MouseEventKind::Up {
                    button: MouseButton::Left,
                    click_count: 1,
                }
            },
            position: tekes_ui_platform_macos::Point {
                x: point.x as f64,
                y: point.y as f64,
            },
            modifiers: Default::default(),
        });
        let input = super::super::window_toolbar_mount::native_toolbar_event(&native).unwrap();
        assert!(
            host.presentation_tab_input(&input).unwrap(),
            "native header Pointer{} must be consumed at {point:?}",
            if down { "Down" } else { "Up" }
        );
    }
    fn click_with_paint(host: &mut Host, name: &str, width: f32) {
        let point = target(host, name).1.center();
        native_pointer(host, point, true);
        let capture = host
            .layout
            .presentation_tabs
            .as_ref()
            .unwrap()
            .content_host()
            .pointer_capture();
        let mount = host
            .layout
            .presentation_tabs
            .as_ref()
            .unwrap()
            .content_host()
            .get(GROUP)
            .unwrap()
            .mount_identity();
        paint(host, width);
        assert_eq!(
            host.layout
                .presentation_tabs
                .as_ref()
                .unwrap()
                .content_host()
                .get(GROUP)
                .unwrap()
                .mount_identity(),
            mount,
            "unchanged paint must not remount the original trigger"
        );
        assert_eq!(
            host.layout
                .presentation_tabs
                .as_ref()
                .unwrap()
                .content_host()
                .pointer_capture(),
            capture,
            "paint must preserve the original press"
        );
        native_pointer(host, point, false);
        paint(host, width);
    }
    #[test]
    fn expanded_focus_tab_click_preserves_content_identity_and_restore_target() {
        let mut host = fixture();
        let identities: Vec<_> = host.panel_mgr.panels.iter().map(|p| p.instance).collect();
        paint(&mut host, 600.);
        assert!(host.toggle_others_expansion("inspector", false).unwrap());
        paint(&mut host, 600.);
        assert_eq!(
            host.layout.presentation_switcher.items[0].tab,
            OthersTab::Container("focus".into())
        );
        assert_eq!(host.layout.presentation_switcher.items.len(), 4);
        click_with_paint(&mut host, "focus", 600.);
        assert!(host.panel_mgr.panels[0].logically_visible);
        assert_eq!(host.panel_mgr.panels[0].bounds.size.width, 1200.);
        assert!(!host.panel_mgr.panels[1].logically_visible);
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |content| {
                assert_eq!(
                    content
                        .get(ComponentId(1))
                        .unwrap()
                        .component::<TextContent>()
                        .unwrap()
                        .text(),
                    "Original 0"
                );
            });
        assert!(!host.layout.presentation_switcher.items[0].closable);
        assert!(
            host.layout
                .presentation_tabs
                .as_ref()
                .unwrap()
                .semantics()
                .iter()
                .flat_map(|node| &node.parts)
                .all(|(_, part)| part.semantics.name != "Close focus")
        );
        assert!(host.close_container("focus").is_err());
        click_with_paint(&mut host, "Close second", 600.);
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().selected_tab(),
            Some(&OthersTab::Container("focus".into()))
        );
        click_with_paint(&mut host, "first", 600.);
        assert!(host.panel_mgr.panels[2].logically_visible);
        click_with_paint(&mut host, "focus", 600.);
        assert!(
            !host.toggle_others_expansion("first", true).unwrap(),
            "old expansion command must be rejected"
        );
        assert!(host.toggle_others_expansion("focus", true).unwrap());
        paint(&mut host, 600.);
        assert!(
            host.panel_mgr.panels[0].logically_visible
                && host.panel_mgr.panels[2].logically_visible
        );
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().selected_tab(),
            Some(&OthersTab::Container("first".into()))
        );
        assert_eq!(
            host.panel_mgr
                .panels
                .iter()
                .map(|p| p.instance)
                .collect::<Vec<_>>(),
            identities
        );
        assert!(
            host.layout
                .presentation_switcher
                .items
                .iter()
                .all(|item| item.tab != OthersTab::Container("focus".into()))
        );
    }
    #[test]
    fn t64_native_horizontal_wheel_survives_header_repaint_in_both_directions() {
        use tekes_ui_platform_macos::{ScrollEvent, ScrollPhase, Vec2};
        let mut host = fixture();
        paint(&mut host, 180.);
        let scroll_offset = |host: &Host| {
            host.layout
                .presentation_tabs
                .as_ref()
                .unwrap()
                .content_host()
                .get(SCROLL)
                .unwrap()
                .component::<ScrollContent>()
                .unwrap()
                .offset()
                .x
        };
        let initial = scroll_offset(&host);
        let original_title = host
            .layout
            .presentation_tabs
            .as_ref()
            .unwrap()
            .content_host()
            .get(host.layout.presentation_switcher.items[0].key)
            .unwrap()
            .frame();
        let point = host
            .layout
            .presentation_tabs
            .as_ref()
            .unwrap()
            .content_host()
            .get(SCROLL)
            .unwrap()
            .frame()
            .center();
        for (delta, timestamp) in [(-0.1, 1.), (0.1, 2.)] {
            let event = Event::Scroll(ScrollEvent {
                timestamp,
                delta: Vec2 { x: delta, y: 0. },
                precise: false,
                phase: ScrollPhase::None,
                momentum_phase: ScrollPhase::None,
                inverted: false,
                position: tekes_ui_platform_macos::Point {
                    x: point.x as f64,
                    y: point.y as f64,
                },
                modifiers: Default::default(),
            });
            assert!(
                host.layout
                    .presentation_layout
                    .tabs
                    .unwrap()
                    .contains(point)
            );
            let input = super::super::window_toolbar_mount::native_toolbar_event(&event).unwrap();
            assert!(host.presentation_tab_input(&input).unwrap());
            let after_input = scroll_offset(&host);
            paint(&mut host, 180.);
            assert_eq!(
                scroll_offset(&host),
                after_input,
                "draw must not reveal the selected tab over a user wheel"
            );
            let title = host
                .layout
                .presentation_tabs
                .as_ref()
                .unwrap()
                .content_host()
                .get(host.layout.presentation_switcher.items[0].key)
                .unwrap()
                .frame();
            if delta < 0. {
                let step = tekes_ui_tokens::proposal::metric("size", "size-row-height").unwrap();
                assert!((after_input - initial - 0.1 * step).abs() < 0.0001);
                assert!(title.min_x() < original_title.min_x());
            } else {
                assert_eq!(after_input, initial);
                assert_eq!(title.min_x(), original_title.min_x());
            }
        }
    }
    #[test]
    fn t65_batched_precise_scroll_keeps_fixed_create_hit_and_natural_trailing_space() {
        let mut host = fixture();
        paint(&mut host, 600.);
        let wide_create = target(&host, "Create Container").1;
        assert!(wide_create.max_x() < host.presentation_switcher_frame().unwrap().max_x());
        paint(&mut host, 180.);
        let create = target(&host, "Create Container").1;
        let viewport = host
            .layout
            .presentation_tabs
            .as_ref()
            .unwrap()
            .content_host()
            .get(SCROLL)
            .unwrap()
            .frame();
        assert!(viewport.max_x() <= create.min_x());
        assert!(create.max_x() <= host.presentation_switcher_frame().unwrap().max_x());
        let offset = |host: &Host| {
            host.layout
                .presentation_tabs
                .as_ref()
                .unwrap()
                .content_host()
                .get(SCROLL)
                .unwrap()
                .component::<ScrollContent>()
                .unwrap()
                .offset()
                .x
        };
        let before = offset(&host);
        let title_id = host.layout.presentation_switcher.items[0].key;
        let before_title = host
            .layout
            .presentation_tabs
            .as_ref()
            .unwrap()
            .content_host()
            .get(title_id)
            .unwrap()
            .frame();
        // Native samples can arrive before the queued paint. Preserve point
        // deltas and native momentum, including a reversal, without dropping
        // samples or revealing the selected tab back into view.
        for (index, delta) in [1.25, 2.5, 3.75, -0.5].into_iter().enumerate() {
            assert!(
                host.presentation_tab_input(&ContentEvent::Scroll {
                    position: viewport.center(),
                    delta: Point::new(delta, 0.),
                    precise: true,
                    begin: index == 0,
                    end: index == 3,
                    momentum: index >= 2,
                    time: 1. + index as f64 * 0.008,
                })
                .unwrap()
            );
        }
        assert_eq!(offset(&host), before + 7.);
        paint(&mut host, 180.);
        assert_eq!(offset(&host), before + 7.);
        let after_title = host
            .layout
            .presentation_tabs
            .as_ref()
            .unwrap()
            .content_host()
            .get(title_id)
            .unwrap()
            .frame();
        assert_eq!(after_title.min_x(), before_title.min_x() - 7.);
        assert_eq!(target(&host, "Create Container").1, create);
        assert!(
            !host
                .presentation_tab_input(&ContentEvent::Scroll {
                    position: create.center(),
                    delta: Point::new(20., 0.),
                    precise: true,
                    begin: true,
                    end: true,
                    momentum: false,
                    time: 2.,
                })
                .unwrap()
        );
        assert_eq!(offset(&host), before + 7.);
        // A press spanning paint retains the fixed original menu owner.
        click_with_paint(&mut host, "Create Container", 180.);
        assert!(
            host.layout
                .presentation_tabs
                .as_ref()
                .unwrap()
                .content_host()
                .input_overlay_owner()
                .is_some()
        );
    }
    #[test]
    fn t65_visible_tab_press_survives_paint_when_selected_tab_is_scrolled_offscreen() {
        let mut host = fixture();
        host.layout
            .presentation
            .as_mut()
            .unwrap()
            .select_tab(OthersTab::Container("second".into()))
            .unwrap();
        paint(&mut host, 180.);
        let node = host
            .layout
            .presentation_tabs
            .as_ref()
            .unwrap()
            .content_host()
            .get(SCROLL)
            .unwrap();
        let viewport = node.frame();
        let offset = node.component::<ScrollContent>().unwrap().offset().x;
        assert!(offset > 0.);
        assert!(
            host.presentation_tab_input(&ContentEvent::Scroll {
                position: viewport.center(),
                delta: Point::new(-offset, 0.),
                precise: true,
                begin: true,
                end: true,
                momentum: false,
                time: 1.,
            })
            .unwrap()
        );
        paint(&mut host, 180.);
        let selected_key = host.layout.presentation_switcher.items.last().unwrap().key;
        let selected_frame = host
            .layout
            .presentation_tabs
            .as_ref()
            .unwrap()
            .content_host()
            .get(selected_key)
            .unwrap()
            .frame();
        assert!(
            selected_frame.min_x() >= viewport.max_x(),
            "selected tab must be offscreen"
        );
        let point = target(&host, "inspector").1.center();
        native_pointer(&mut host, point, true);
        let capture = host
            .layout
            .presentation_tabs
            .as_ref()
            .unwrap()
            .content_host()
            .pointer_capture()
            .expect("pressed tab must own pointer capture");
        assert_eq!(capture.0, STRIP);
        paint(&mut host, 180.);
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().selected_tab(),
            Some(&OthersTab::Container("second".into())),
            "down must not commit selection"
        );
        assert_eq!(
            host.layout
                .presentation_tabs
                .as_ref()
                .unwrap()
                .content_host()
                .pointer_capture(),
            Some(capture),
            "paint must retain the same captured owner and epoch"
        );
        native_pointer(&mut host, point, false);
        paint(&mut host, 180.);
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().selected_tab(),
            Some(&OthersTab::Container("inspector".into()))
        );
    }
    #[test]
    fn t64_each_instance_has_text_tab_and_close_does_not_select_sibling() {
        let mut host = fixture();
        let original: Vec<_> = host
            .panel_mgr
            .panels
            .iter()
            .map(|panel| panel.instance)
            .collect();
        paint(&mut host, 600.);
        assert_eq!(host.layout.presentation_switcher.items.len(), 3);
        let before = host
            .layout
            .presentation
            .as_ref()
            .unwrap()
            .selected_tab()
            .cloned();
        click_with_paint(&mut host, "Close second", 600.);
        assert_eq!(
            host.layout
                .presentation
                .as_ref()
                .unwrap()
                .selected_tab()
                .cloned(),
            before
        );
        assert!(
            !host
                .layout
                .presentation
                .as_ref()
                .unwrap()
                .others_ids()
                .contains(&"second".into())
        );
        assert_eq!(
            host.panel_mgr
                .panels
                .iter()
                .map(|panel| panel.instance)
                .collect::<Vec<_>>(),
            original
        );
        click_with_paint(&mut host, "first", 600.);
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().selected_tab(),
            Some(&OthersTab::Container("first".into()))
        );
    }
    #[test]
    fn t64_horizontal_scroll_reveals_selection_and_rejects_retired_ax_close() {
        let mut host = fixture();
        paint(&mut host, 600.);
        let old = target(&host, "Close first").0;
        host.layout
            .presentation
            .as_mut()
            .unwrap()
            .select_tab(OthersTab::Container("second".into()))
            .unwrap();
        paint(&mut host, 120.);
        let header = host.layout.presentation_tabs.as_ref().unwrap();
        let scroll = header
            .content_host()
            .get(SCROLL)
            .unwrap()
            .component::<ScrollContent>()
            .unwrap();
        assert!(scroll.scroll().document_size().width > scroll.scroll().viewport_size().width);
        assert!(scroll.offset().x > 0.);
        assert!(target(&host, "second").1.size.width > 0.);
        host.close_container("first").unwrap();
        paint(&mut host, 120.);
        assert!(
            !host
                .layout
                .presentation_tabs
                .as_mut()
                .unwrap()
                .accessibility_action(old, AccessibilityAction::Press)
                .consumed
        );
        assert!(
            host.layout
                .presentation
                .as_ref()
                .unwrap()
                .others_ids()
                .contains(&"second".into())
        );
    }
    #[test]
    fn hosted_restore_publishes_updated_title_and_rolls_back_invalid_batches() {
        let mut window = crate::HostedWindow(fixture());
        paint(&mut window.0, 600.);
        let before = window.presentation().unwrap().focus_fraction();
        assert!(
            window
                .update_presentation(|state| {
                    state.set_focus_fraction(0.75)?;
                    state.open("unknown")
                })
                .is_err()
        );
        assert_eq!(window.presentation().unwrap().focus_fraction(), before);
        assert!(
            window
                .set_container_title("first", "Thread details")
                .unwrap()
        );
        assert!(
            !window
                .set_container_title("first", "Thread details")
                .unwrap()
        );
        assert!(
            window
                .update_presentation(|state| {
                    state.set_focus_fraction(0.75)?;
                    state.select_tab(OthersTab::Container("first".into()))
                })
                .unwrap()
        );
        paint(&mut window.0, 600.);
        assert_eq!(window.presentation().unwrap().focus_fraction(), 0.75);
        assert!(!target(&window.0, "Thread details").1.is_empty());
        assert!(
            window
                .0
                .layout
                .presentation_switcher
                .items
                .iter()
                .any(|item| item.selected && item.title == "Thread details")
        );
    }
    #[test]
    fn t64_rejected_ime_selection_reprojects_authoritative_tab() {
        use tekes_ui_controls::composition::TextFieldContent;
        let mut members = members();
        members[0] = LocalContainer::new(
            "focus",
            Content::new(ComponentId(1), TextFieldContent::new("Editor", "")),
        )
        .unwrap()
        .into();
        let mut host = Host::from_containers(members, false, None, Some(options()));
        host.mount_columns();
        paint(&mut host, 600.);
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |content| {
                let frame = Rect::new(0., 50., 500., 300.);
                content
                    .render(
                        &mut Scene::new(),
                        &mut host.text,
                        frame,
                        frame,
                        Theme::LIGHT.into(),
                    )
                    .unwrap();
                assert!(content.focus(Some(ComponentId(1)), true));
                content.event(&ContentEvent::Preedit {
                    text: "かな".into(),
                    selection: 0..2,
                    clauses: std::iter::once(0..2).collect(),
                    replacement: None,
                });
            });
        assert!(host.composition_in_progress());
        let before = host
            .layout
            .presentation
            .as_ref()
            .unwrap()
            .selected_tab()
            .cloned();
        let other = target(&host, "first").0;
        assert!(
            host.layout
                .presentation_tabs
                .as_mut()
                .unwrap()
                .accessibility_action(other, AccessibilityAction::Press)
                .consumed
        );
        host.apply_tab_selection().unwrap();
        paint(&mut host, 600.);
        assert_eq!(
            host.layout
                .presentation
                .as_ref()
                .unwrap()
                .selected_tab()
                .cloned(),
            before
        );
        let strip = host
            .layout
            .presentation_tabs
            .as_ref()
            .unwrap()
            .content_host()
            .get(STRIP)
            .unwrap()
            .component::<TabStripContent>()
            .unwrap();
        assert_eq!(strip.selected(), 0);
        assert!(host.composition_in_progress());
        let mut window = crate::HostedWindow(host);
        assert!(
            !window
                .update_presentation(|_| panic!("cannot hide a composing editor"))
                .unwrap()
        );
        assert!(!window.open_factory("inspector").unwrap());
        assert!(window.0.composition_in_progress());
    }
    #[test]
    fn default_presentation_still_rejects_promote_while_composing() {
        use tekes_ui_controls::composition::TextFieldContent;
        let mut members = members();
        members[0] = LocalContainer::new(
            "focus",
            Content::new(ComponentId(1), TextFieldContent::new("Editor", "draft")),
        )
        .unwrap()
        .into();
        let mut host = Host::from_containers(members, false, None, Some(options()));
        assert!(
            !host
                .layout
                .presentation
                .as_ref()
                .unwrap()
                .carries_composition_across_visible_swap()
        );
        host.mount_columns();
        paint(&mut host, 800.);
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |content| {
                assert!(content.focus(Some(ComponentId(1)), true));
                content.event(&ContentEvent::Preedit {
                    text: "yubianji".into(),
                    selection: 8..8,
                    clauses: std::iter::once(0..8).collect(),
                    replacement: None,
                });
            });
        assert!(host.composition_in_progress());
        assert!(!host.switch_container_focus(1).unwrap());
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().focus_id(),
            "focus"
        );
    }
    #[test]
    fn opted_in_visible_swap_carries_marked_composition_across_focus_others_focus_and_rejects_hide()
    {
        use tekes_ui_controls::composition::TextFieldContent;
        let mut members = members();
        members[0] = LocalContainer::new(
            "focus",
            Content::new(ComponentId(1), TextFieldContent::new("Editor", "")),
        )
        .unwrap()
        .into();
        let mut host = Host::from_containers(
            members,
            false,
            None,
            Some(options().carry_composition_across_visible_swap(true)),
        );
        host.mount_columns();
        paint_with_locals(&mut host, 900.);
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |content| {
                assert!(content.focus(Some(ComponentId(1)), true));
                content.event(&ContentEvent::Commit {
                    text: "draft".into(),
                    replacement: None,
                });
                content.event(&ContentEvent::Preedit {
                    text: "yubianji".into(),
                    selection: 8..8,
                    clauses: std::iter::once(0..8).collect(),
                    replacement: None,
                });
            });
        paint_with_locals(&mut host, 900.);
        let before_state = host.local_text_state(true).expect("text state in focus");
        assert_eq!(before_state.text, "draftyubianji");
        assert_eq!(before_state.marked, Some(5..13));
        assert_eq!(before_state.selection, 13..13);

        // Promote `inspector` -> `focus` moves into visible `Others` carrying the SAME active composition.
        assert!(host.switch_container_focus(1).unwrap());
        paint_with_locals(&mut host, 900.);
        let pres = host.layout.presentation.as_ref().unwrap();
        assert_eq!(pres.focus_id(), "inspector");
        assert!(pres.others_visible());
        assert_eq!(
            pres.selected_tab(),
            Some(&OthersTab::Container("focus".into()))
        );
        let others_state = host
            .local_text_state(true)
            .expect("text state carried in others");
        assert_eq!(others_state.text, "draftyubianji");
        assert_eq!(others_state.marked, Some(5..13));
        assert_eq!(others_state.selection, 13..13);
        assert!(others_state.caret_origin.x > before_state.caret_origin.x);

        // Continue editing the SAME marked composition while in Others (without Unmark).
        host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |content| {
                content.event(&ContentEvent::Preedit {
                    text: "yubianji_ok".into(),
                    selection: 11..11,
                    clauses: std::iter::once(0..11).collect(),
                    replacement: None,
                });
            });
        paint_with_locals(&mut host, 900.);
        let edited_others = host
            .local_text_state(true)
            .expect("edited text state in others");
        assert_eq!(edited_others.text, "draftyubianji_ok");
        assert_eq!(edited_others.marked, Some(5..16));
        assert_eq!(edited_others.selection, 16..16);

        // Selecting a different Others tab (`second`) would hide composing `focus`: must still reject!
        let second_tab = target(&host, "second").0;
        assert!(
            host.layout
                .presentation_tabs
                .as_mut()
                .unwrap()
                .accessibility_action(second_tab, AccessibilityAction::Press)
                .consumed
        );
        host.apply_tab_selection().unwrap();
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().selected_tab(),
            Some(&OthersTab::Container("focus".into()))
        );

        // Swap BACK to `focus` while the SAME marked preedit is still active.
        assert!(host.switch_container_focus(0).unwrap());
        paint_with_locals(&mut host, 900.);
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().focus_id(),
            "focus"
        );
        let returned_state = host
            .local_text_state(true)
            .expect("text state returned to focus");
        assert_eq!(returned_state.text, "draftyubianji_ok");
        assert_eq!(returned_state.marked, Some(5..16));
        assert_eq!(returned_state.selection, 16..16);
        assert!(returned_state.caret_origin.x < edited_others.caret_origin.x);
    }
    #[test]
    fn t64_title_lanes_are_natural_and_bounded_without_more_menu() {
        let mut host = fixture();
        host.panel_mgr.panels[1].options.title = Some("I".into());
        host.panel_mgr.panels[2].options.title =
            Some("A deliberately very long title repeated beyond the title maximum".into());
        paint(&mut host, 600.);
        let short = target(&host, "I").1;
        let long = target(
            &host,
            host.panel_mgr.panels[2].options.title.as_deref().unwrap(),
        )
        .1;
        assert!(long.size.width > short.size.width);
        assert!(long.size.width < tekes_ui_controls::composition::TAB_TITLE_MAX_WIDTH + 80.);
        assert!(
            host.layout
                .presentation_tabs
                .as_ref()
                .unwrap()
                .semantics()
                .iter()
                .all(|node| node.node.semantics.name != "More containers")
        );
    }
    #[test]
    fn aggregate_list_has_no_close_all_or_internal_close_and_focus_is_not_closable() {
        let members = members()
            .into_iter()
            .map(|member| match member {
                Container::Local(container) if container.id() != "focus" => container
                    .presentation(crate::ContainerPresentation::List { height: 180. })
                    .into(),
                member => member,
            })
            .collect();
        let mut host = Host::from_containers(members, false, None, Some(options()));
        host.mount_columns();
        host.layout
            .presentation
            .as_mut()
            .unwrap()
            .select_tab(OthersTab::List)
            .unwrap();
        paint(&mut host, 600.);
        let whole = Rect::new(0., 0., 1200., 700.);
        host.sync_container_toolbars(
            true,
            whole,
            super::super::window_toolbar_mount::ToolbarBand {
                y: 0.,
                height: 48.,
                native_leading: 0.,
            },
            48.,
        )
        .unwrap();
        assert!(
            host.layout
                .presentation_tabs
                .as_ref()
                .unwrap()
                .semantics()
                .iter()
                .flat_map(|node| &node.parts)
                .all(|(_, part)| !part.semantics.name.starts_with("Close "))
        );
        for index in 1..host.panel_mgr.panels.len() {
            let panel = &mut host.panel_mgr.panels[index];
            super::super::window_presentation::render_test_tabs(
                &mut panel.mounted_toolbar.host,
                &mut Scene::new(),
                &mut host.text,
                Theme::LIGHT.into(),
            )
            .unwrap();
            assert!(
                panel
                    .mounted_toolbar
                    .host
                    .semantics()
                    .into_iter()
                    .all(|node| node.node.semantics.name != format!("Close {}", panel.module_id))
            );
            assert!(panel.geometry.close.is_none());
        }
    }
    #[test]
    fn group_declarations_reject_unknown_or_duplicate_members_before_mounting() {
        let mut unknown = options();
        unknown.others.as_mut().unwrap().groups[0]
            .containers
            .push("missing".into());
        assert!(crate::PresentationState::new(&members(), unknown).is_err());
        let mut duplicate = options();
        duplicate
            .others
            .as_mut()
            .unwrap()
            .groups
            .push(OthersGroup::new(
                "other",
                "Other",
                "tekes-note",
                vec!["first".into()],
            ));
        assert!(crate::PresentationState::new(&members(), duplicate).is_err());
        let mut invalid = options();
        invalid.others.as_mut().unwrap().groups[0].icon = "unknown".into();
        assert!(crate::PresentationState::new(&members(), invalid).is_err());
    }
    fn list_swap_host(carry: bool, extra_list_items: usize) -> Host {
        use tekes_ui_controls::composition::TextFieldContent;
        let mut members: Vec<Container> = vec![
            LocalContainer::new(
                "focus",
                Content::new(ComponentId(1), TextFieldContent::new("Focus Editor", "")),
            )
            .unwrap()
            .presentation(crate::ContainerPresentation::List { height: 180. })
            .into(),
            LocalContainer::new(
                "inspector",
                Content::new(ComponentId(2), TextFieldContent::new("Inspector", "")),
            )
            .unwrap()
            .into(),
        ];
        let mut others = vec!["inspector".into()];
        for i in 0..extra_list_items {
            let id = format!("pad_{i}");
            members.push(
                LocalContainer::new(
                    id.clone(),
                    Content::new(
                        ComponentId(100 + i as u64),
                        TextFieldContent::new("Pad", ""),
                    ),
                )
                .unwrap()
                .presentation(crate::ContainerPresentation::List { height: 220. })
                .into(),
            );
            others.push(id);
        }
        let opts = PresentationOptions::new("focus")
            .others(OthersOptions::new(others))
            .carry_composition_across_visible_swap(carry);
        let mut host = Host::from_containers(members, false, None, Some(opts));
        host.mount_columns();
        paint_with_locals(&mut host, 900.);
        host
    }
    fn start_preedit(host: &mut Host, panel_index: usize) {
        host.panel_mgr.panels[panel_index]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |content| {
                assert!(content.focus(Some(ComponentId(1)), true));
                content.event(&ContentEvent::Commit {
                    text: "draft".into(),
                    replacement: None,
                });
                content.event(&ContentEvent::Preedit {
                    text: "nihao".into(),
                    selection: 5..5,
                    clauses: std::iter::once(0..5).collect(),
                    replacement: None,
                });
            });
        paint_with_locals(host, 900.);
    }
    #[test]
    fn opted_in_visible_swap_carries_marked_composition_across_focus_and_visible_others_list() {
        let mut host = list_swap_host(true, 0);
        start_preedit(&mut host, 0);
        let before = host.local_text_state(true).expect("text state in focus");
        assert_eq!(before.text, "draftnihao");
        assert_eq!(before.marked, Some(5..10));
        assert_eq!(before.selection, 10..10);

        // Promoting `inspector` moves composing `focus` into visible `OthersTab::List`.
        assert!(host.switch_container_focus(1).unwrap());
        paint_with_locals(&mut host, 900.);
        let pres = host.layout.presentation.as_ref().unwrap();
        assert_eq!(pres.focus_id(), "inspector");
        assert!(pres.others_visible());
        assert_eq!(pres.selected_tab(), Some(&OthersTab::List));
        let in_list = host
            .local_text_state(true)
            .expect("text state carried into visible OthersList");
        assert_eq!(in_list.text, "draftnihao");
        assert_eq!(in_list.marked, Some(5..10));
        assert_eq!(in_list.selection, 10..10);
        assert!(in_list.caret_origin.x > before.caret_origin.x);

        // Hide and close must both remain rejected while List item owns composition.
        host.toggle_visibility(1).unwrap();
        assert!(host.layout.presentation.as_ref().unwrap().others_visible());
        assert!(!host.close_active_tab().unwrap());

        // Swap back from visible `OthersTab::List` to `focus` carrying the same composition.
        assert!(host.switch_container_focus(0).unwrap());
        paint_with_locals(&mut host, 900.);
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().focus_id(),
            "focus"
        );
        let returned = host
            .local_text_state(true)
            .expect("text state returned to focus");
        assert_eq!(returned.text, "draftnihao");
        assert_eq!(returned.marked, Some(5..10));
        assert_eq!(returned.selection, 10..10);
        assert!(returned.caret_origin.x < in_list.caret_origin.x);
    }
    #[test]
    fn visible_list_swap_rejects_default_false_scrolled_out_hide_close_toolbar_and_overlay() {
        // 1. Default `carry_composition_across_visible_swap = false` rejects Focus -> List.
        let mut default_host = list_swap_host(false, 0);
        start_preedit(&mut default_host, 0);
        assert!(!default_host.switch_container_focus(1).unwrap());
        assert_eq!(
            default_host
                .layout
                .presentation
                .as_ref()
                .unwrap()
                .focus_id(),
            "focus"
        );

        // 2. Opted-in swap rejects when target is scrolled completely out of OthersList viewport.
        let mut scrolled_host = list_swap_host(true, 4);
        let area = Rect::new(0., 40., 900., 600.);
        scrolled_host
            .layout
            .presentation
            .as_mut()
            .unwrap()
            .select_tab(OthersTab::List)
            .unwrap();
        let vp = scrolled_host
            .layout
            .presentation
            .as_ref()
            .unwrap()
            .layout_with_toolbar(area, 48.)
            .list_viewport
            .unwrap();
        scrolled_host
            .layout
            .presentation
            .as_mut()
            .unwrap()
            .scroll_list(10_000., vp.size.height);
        paint_with_locals(&mut scrolled_host, 900.);
        start_preedit(&mut scrolled_host, 0);
        assert!(
            !scrolled_host.switch_container_focus(1).unwrap(),
            "target scrolled out of OthersList viewport must be rejected"
        );
        assert_eq!(
            scrolled_host
                .layout
                .presentation
                .as_ref()
                .unwrap()
                .focus_id(),
            "focus"
        );

        // 3. Toolbar owning marked composition rejects swaps and hide.
        use tekes_ui_controls::composition::{
            TextFieldContent, ToolbarGroup, ToolbarPlacement, ToolbarRegion, ToolbarRegistration,
        };
        let mut toolbar_host = list_swap_host(true, 0);
        let tb_area = Rect::new(0., 0., 480., 48.);
        toolbar_host.panel_mgr.panels[0]
            .mounted_toolbar
            .sync(
                tb_area,
                vec![ToolbarRegion::new(ComponentId(10), tb_area)],
                vec![],
            )
            .unwrap();
        let search_id = ComponentId(77);
        toolbar_host.panel_mgr.panels[0]
            .mounted_toolbar
            .host
            .register(ToolbarRegistration {
                region: ComponentId(10),
                order: 0,
                group: Content::new(
                    ComponentId(76),
                    ToolbarGroup::new(
                        ToolbarPlacement::Principal,
                        vec![Content::new(
                            search_id,
                            TextFieldContent::new("Toolbar", ""),
                        )],
                    ),
                ),
                bindings: vec![],
            })
            .unwrap();
        super::super::window_presentation::render_test_tabs(
            &mut toolbar_host.panel_mgr.panels[0].mounted_toolbar.host,
            &mut Scene::new(),
            &mut toolbar_host.text,
            Theme::LIGHT.into(),
        )
        .unwrap();
        let search_target = toolbar_host.panel_mgr.panels[0]
            .mounted_toolbar
            .host
            .semantics()
            .into_iter()
            .find(|n| n.node.id == search_id)
            .expect("toolbar search field semantics")
            .target;
        assert!(
            toolbar_host.panel_mgr.panels[0]
                .mounted_toolbar
                .host
                .restore_focus(search_target, true)
        );
        toolbar_host.panel_mgr.panels[0]
            .mounted_toolbar
            .host
            .event(&ContentEvent::Preedit {
                text: "tb".into(),
                selection: 2..2,
                clauses: std::iter::once(0..2).collect(),
                replacement: None,
            });
        assert!(toolbar_host.composition_in_progress());
        assert!(!toolbar_host.switch_container_focus(1).unwrap());
        toolbar_host.toggle_visibility(1).unwrap();
        assert!(
            toolbar_host
                .layout
                .presentation
                .as_ref()
                .unwrap()
                .others_visible()
        );

        // 4. Local overlay owning composition blocks visible carry.
        use tekes_ui_controls::composition::{Button, PopoverContent, StackContent};
        let overlay_panel = LocalContainer::new(
            "focus",
            Content::new(
                ComponentId(9),
                StackContent::vertical(
                    4.,
                    vec![
                        Content::new(ComponentId(11), Button::new("Anchor")),
                        Content::new(
                            ComponentId(12),
                            PopoverContent::new(
                                "Overlay",
                                Content::new(ComponentId(1), TextFieldContent::new("Overlay", "")),
                            ),
                        ),
                    ],
                ),
            ),
        )
        .unwrap()
        .presentation(crate::ContainerPresentation::List { height: 180. })
        .into();
        let overlay_members = vec![
            overlay_panel,
            LocalContainer::new(
                "inspector",
                Content::new(ComponentId(2), TextFieldContent::new("Inspector", "")),
            )
            .unwrap()
            .into(),
        ];
        let mut overlay_host = Host::from_containers(
            overlay_members,
            false,
            None,
            Some(
                PresentationOptions::new("focus")
                    .others(OthersOptions::new(vec!["inspector".into()]))
                    .carry_composition_across_visible_swap(true),
            ),
        );
        overlay_host.mount_columns();
        paint_with_locals(&mut overlay_host, 900.);
        overlay_host.panel_mgr.panels[0]
            .local
            .as_mut()
            .unwrap()
            .with_host(&mut |content| {
                content
                    .show_popover(ComponentId(12), ComponentId(11))
                    .unwrap();
            });
        paint_with_locals(&mut overlay_host, 900.);
        start_preedit(&mut overlay_host, 0);
        assert!(overlay_host.local_overlay_panel().is_some());
        assert!(!overlay_host.switch_container_focus(1).unwrap());
    }

    #[test]
    fn pointer_and_axpress_swap_preserve_composition_in_list_and_standalone() {
        use super::super::window_presentation::render_test_tabs;
        use super::super::window_toolbar_mount::ToolbarBand;
        use crate::{LocalToolbarButton, LocalToolbarItem};
        use tekes_ui_controls::composition::{
            AccessibilityAction, IconImage, IconRenderError, TextFieldContent,
        };
        use tekes_ui_platform_macos::AccessibilityAction as NativeAx;

        struct NoopIcons;
        impl tekes_ui_controls::layout_view::IconRenderer for NoopIcons {
            fn draw_icon(&mut self, _: &mut Scene, _: &str, _: Rect, _: tekes_ui_tokens::Rgba) {}
            fn prepare_icon(
                &mut self,
                _: &str,
                _: f32,
                _: f32,
                _: tekes_ui_tokens::Rgba,
            ) -> std::result::Result<IconImage, IconRenderError> {
                Ok(IconImage::new(
                    tekes_ui_scene::ImageId(1),
                    std::rc::Rc::new(()),
                ))
            }
        }

        fn build_host(list_mode: bool, carry: bool) -> Host {
            let mut others = OthersOptions::new(vec!["inspector".into()]);
            others.visible = true;
            others.selected = Some(if list_mode {
                OthersTab::List
            } else {
                OthersTab::Container("inspector".into())
            });
            let pres_kind = if list_mode {
                crate::ContainerPresentation::List { height: 180.0 }
            } else {
                crate::ContainerPresentation::Tab
            };
            let members: Vec<Container> = ["focus", "inspector"]
                .into_iter()
                .enumerate()
                .map(|(idx, id)| {
                    LocalContainer::new(
                        id,
                        Content::new(ComponentId((idx + 1) as u64), TextFieldContent::new(id, "")),
                    )
                    .unwrap()
                    .title(id)
                    .presentation(pres_kind)
                    .focus_switch(1)
                    .toolbar_items(vec![LocalToolbarItem::Button(LocalToolbarButton::new(
                        1,
                        if id == "focus" {
                            "Switch to Others"
                        } else {
                            "Switch to Focus"
                        },
                    ))])
                    .into()
                })
                .collect();
            let opts = PresentationOptions::new("focus")
                .others(others)
                .carry_composition_across_visible_swap(carry);
            let mut host = Host::from_containers(members, false, None, Some(opts));
            host.mount_columns();
            host
        }

        fn render_all(host: &mut Host, area: Rect) {
            let band = ToolbarBand {
                y: 0.,
                height: 48.,
                native_leading: 0.,
            };
            let layout = host
                .layout
                .presentation
                .as_ref()
                .unwrap()
                .layout_with_toolbar(area, 48.);
            let frames = host.apply_presentation_layout(layout).unwrap();
            for (idx, bounds) in frames.iter().enumerate() {
                if bounds.size.width > 0. {
                    let geom = host
                        .container_geometry_with_icons(idx, *bounds, 48., false)
                        .unwrap();
                    host.panel_geometry_layout(idx, *bounds, 2.0, geom).unwrap();
                }
            }
            host.sync_container_toolbars(true, area, band, 40.).unwrap();
            for panel in &mut host.panel_mgr.panels {
                panel.mounted_toolbar.host.set_window_active(true);
                render_test_tabs(
                    &mut panel.mounted_toolbar.host,
                    &mut Scene::new(),
                    &mut host.text,
                    Theme::LIGHT.into(),
                )
                .unwrap();
            }
            host.paint_presentation(&mut Scene::new(), area, Theme::LIGHT.into())
                .unwrap();
            for panel in &mut host.panel_mgr.panels {
                let frame = panel.content_frame();
                let clip = frame.intersection(&panel.clip).unwrap_or_default();
                if frame.size.width > 0.
                    && let Some(local) = &mut panel.local
                {
                    local.with_host(&mut |content| {
                        let mut icons = NoopIcons;
                        let mut renderer = tekes_ui_controls::composition::WithIconRenderer::new(
                            &mut host.text,
                            &mut icons,
                        );
                        content
                            .render(
                                &mut Scene::new(),
                                &mut renderer,
                                frame,
                                clip,
                                Theme::LIGHT.into(),
                            )
                            .unwrap();
                    });
                }
            }
            host.reconcile_toolbar_focus(true);
            let _ = host.toolbar_accessibility_nodes(true);
        }

        fn find_toolbar_button(
            host: &Host,
            name: &str,
        ) -> (usize, Rect, tekes_ui_platform_macos::AccessibilityKey) {
            let mut seen = Vec::new();
            for (idx, panel) in host.panel_mgr.panels.iter().enumerate() {
                let sem = panel.mounted_toolbar.host.semantics();
                for n in &sem {
                    seen.push((
                        idx,
                        n.node.semantics.name.clone(),
                        n.parts
                            .iter()
                            .map(|(_, p)| p.semantics.name.clone())
                            .collect::<Vec<_>>(),
                    ));
                }
                if let Some((target, frame)) = sem
                    .into_iter()
                    .flat_map(|n| n.parts)
                    .find_map(|(t, p)| (p.semantics.name == name).then_some((t, p.frame)))
                {
                    let key = host
                        .toolbar_mgr
                        .toolbar_ax
                        .iter()
                        .find_map(|(k, p_idx, p_target)| {
                            (*p_idx == idx && *p_target == target).then_some(*k)
                        })
                        .expect("ax key for swap button");
                    return (idx, frame, key);
                }
            }
            panic!("toolbar swap button not found: {name}; seen={seen:?}");
        }

        fn trigger_pointer_button(host: &mut Host, area: Rect, name: &str) {
            let (panel_idx, frame, _) = find_toolbar_button(host, name);
            let pt = frame.center();
            let target = host.toolbar_target_at(pt).expect("pointer target");
            let before = host.panel_mgr.panels[panel_idx]
                .mounted_toolbar
                .host
                .content_host()
                .focused();
            let blocked = !host
                .dispatch_toolbar(target, &ContentEvent::PointerDown(pt))
                .unwrap();
            assert!(blocked);
            // Regression guard against window_toolbar_mount.rs:699-720: PointerDown must NOT focus toolbar.
            assert_eq!(
                host.panel_mgr.panels[panel_idx]
                    .mounted_toolbar
                    .host
                    .content_host()
                    .focused(),
                before,
                "preserves_focus toolbar button must not acquire focus on PointerDown"
            );
            render_all(host, area);
            let target = host
                .toolbar_target_at(pt)
                .expect("pointer target after down");
            host.dispatch_toolbar(target, &ContentEvent::PointerUp(pt))
                .unwrap();
            render_all(host, area);
        }

        fn trigger_ax_button(host: &mut Host, area: Rect, name: &str) {
            let (panel_idx, _, ax_key) = find_toolbar_button(host, name);
            let before = host.panel_mgr.panels[panel_idx]
                .mounted_toolbar
                .host
                .content_host()
                .focused();
            let consumed = host
                .toolbar_accessibility_action(true, ax_key, NativeAx::Press)
                .unwrap();
            assert!(consumed);
            assert_eq!(
                host.panel_mgr.panels[panel_idx]
                    .mounted_toolbar
                    .host
                    .content_host()
                    .focused(),
                before,
                "preserves_focus toolbar button must not acquire focus on AXPress"
            );
            render_all(host, area);
        }

        let area = Rect::new(0., 0., 1400., 640.);
        for list_mode in [true, false] {
            for ax_first in [true, false] {
                let mut host = build_host(list_mode, true);
                render_all(&mut host, area);
                let mut initial_mount = 0;
                host.panel_mgr.panels[0]
                    .local
                    .as_mut()
                    .unwrap()
                    .with_host(&mut |c| {
                        initial_mount = c.get(ComponentId(1)).unwrap().mount_identity();
                    });
                // Start composition in left pane (`focus`, panel 0).
                host.panel_mgr.panels[0]
                    .local
                    .as_mut()
                    .unwrap()
                    .with_host(&mut |c| {
                        assert!(c.focus(Some(ComponentId(1)), true));
                        c.event(&ContentEvent::Preedit {
                            text: "ni".into(),
                            selection: 2..2,
                            clauses: std::iter::once(0..2).collect(),
                            replacement: None,
                        });
                    });
                render_all(&mut host, area);
                let bounds_left_focus = host.panel_mgr.panels[0].bounds;
                let bounds_right_insp = host.panel_mgr.panels[1].bounds;
                assert!(bounds_left_focus.min_x() < bounds_right_insp.min_x());

                // Forward swap (`focus` left -> right).
                if ax_first {
                    trigger_ax_button(&mut host, area, "Switch to Focus");
                } else {
                    trigger_pointer_button(&mut host, area, "Switch to Focus");
                }
                assert_eq!(
                    host.layout.presentation.as_ref().unwrap().focus_id(),
                    "inspector"
                );
                assert!(host.panel_mgr.panels[0].bounds.min_x() > bounds_left_focus.min_x());
                assert!(host.panel_mgr.panels[1].bounds.min_x() < bounds_right_insp.min_x());

                // Continue typing `hao` in same editor while in right pane.
                host.panel_mgr.panels[0]
                    .local
                    .as_mut()
                    .unwrap()
                    .with_host(&mut |c| {
                        assert_eq!(c.focused(), Some(ComponentId(1)));
                        assert_eq!(
                            c.get(ComponentId(1)).unwrap().mount_identity(),
                            initial_mount
                        );
                        assert_eq!(c.focused_text().unwrap().marked(), Some(0..2));
                        c.event(&ContentEvent::Preedit {
                            text: "ni hao".into(),
                            selection: 6..6,
                            clauses: std::iter::once(0..6).collect(),
                            replacement: None,
                        });
                    });
                render_all(&mut host, area);
                let pre_back = host
                    .local_text_state(true)
                    .expect("state before return swap");
                assert_eq!(pre_back.text, "ni hao");
                assert_eq!(pre_back.marked, Some(0..6));

                // Return swap (`focus` right -> left) using the opposite input method.
                if ax_first {
                    trigger_pointer_button(&mut host, area, "Switch to Focus");
                } else {
                    trigger_ax_button(&mut host, area, "Switch to Focus");
                }
                assert_eq!(
                    host.layout.presentation.as_ref().unwrap().focus_id(),
                    "focus"
                );
                assert_eq!(host.panel_mgr.panels[0].bounds, bounds_left_focus);
                let returned = host
                    .local_text_state(true)
                    .expect("state after return swap");
                assert_eq!(returned.text, "ni hao");
                assert_eq!(returned.marked, Some(0..6));
                assert_eq!(returned.selection, 6..6);
                assert!(returned.caret_origin.x < pre_back.caret_origin.x);

                // Commit Chinese candidate once in original field.
                host.panel_mgr.panels[0]
                    .local
                    .as_mut()
                    .unwrap()
                    .with_host(&mut |c| {
                        assert_eq!(c.focused(), Some(ComponentId(1)));
                        assert_eq!(
                            c.get(ComponentId(1)).unwrap().mount_identity(),
                            initial_mount
                        );
                        c.event(&ContentEvent::Commit {
                            text: "你好".into(),
                            replacement: None,
                        });
                    });
                render_all(&mut host, area);
                let final_state = host.local_text_state(true).expect("committed state");
                assert_eq!(final_state.text, "你好");
                assert_eq!(final_state.marked, None);
            }

            // Default-false + Hide Others + Expand/Collapse preservation on Pointer & AXPress.
            let mut default_host = build_host(list_mode, false);
            render_all(&mut default_host, area);
            default_host.panel_mgr.panels[0]
                .local
                .as_mut()
                .unwrap()
                .with_host(&mut |c| {
                    assert!(c.focus(Some(ComponentId(1)), true));
                    c.event(&ContentEvent::Preedit {
                        text: "ni".into(),
                        selection: 2..2,
                        clauses: std::iter::once(0..2).collect(),
                        replacement: None,
                    });
                });
            render_all(&mut default_host, area);
            trigger_pointer_button(&mut default_host, area, "Switch to Focus");
            trigger_ax_button(&mut default_host, area, "Switch to Focus");
            trigger_pointer_button(&mut default_host, area, "Hide Others");
            assert_eq!(
                default_host
                    .layout
                    .presentation
                    .as_ref()
                    .unwrap()
                    .focus_id(),
                "focus"
            );
            assert!(
                default_host
                    .layout
                    .presentation
                    .as_ref()
                    .unwrap()
                    .others_visible()
            );
            default_host.panel_mgr.panels[0]
                .local
                .as_mut()
                .unwrap()
                .with_host(&mut |c| {
                    assert_eq!(c.focused(), Some(ComponentId(1)));
                    assert_eq!(c.focused_text().unwrap().marked(), Some(0..2));
                });
        }
        let _ = AccessibilityAction::Press;
    }

    #[test]
    fn ten_pt_clip_boundary_rejects_swap_when_editor_unintersected_and_preserves_composition() {
        use super::super::window_presentation::render_test_tabs;
        use super::super::window_toolbar_mount::ToolbarBand;
        use crate::{LocalToolbarButton, LocalToolbarItem};
        use tekes_ui_controls::composition::{IconImage, IconRenderError, TextFieldContent};
        use tekes_ui_platform_macos::AccessibilityAction as NativeAx;

        struct NoopIcons;
        impl tekes_ui_controls::layout_view::IconRenderer for NoopIcons {
            fn draw_icon(&mut self, _: &mut Scene, _: &str, _: Rect, _: tekes_ui_tokens::Rgba) {}
            fn prepare_icon(
                &mut self,
                _: &str,
                _: f32,
                _: f32,
                _: tekes_ui_tokens::Rgba,
            ) -> std::result::Result<IconImage, IconRenderError> {
                Ok(IconImage::new(
                    tekes_ui_scene::ImageId(1),
                    std::rc::Rc::new(()),
                ))
            }
        }

        let ids = ["focus", "inspector", "second", "third", "fourth", "fifth"];
        for zero_padding in [false, true] {
            let members: Vec<Container> = ids
                .iter()
                .enumerate()
                .map(|(index, id)| {
                    let mut c = LocalContainer::new(
                        *id,
                        Content::new(
                            ComponentId((index + 1) as u64),
                            TextFieldContent::new(*id, ""),
                        ),
                    )
                    .unwrap()
                    .list_height(180.0);
                    if index < 2 {
                        c = c
                            .focus_switch(1)
                            .toolbar_items(vec![LocalToolbarItem::Button(
                                LocalToolbarButton::new(
                                    1,
                                    if *id == "focus" {
                                        "Switch to Others"
                                    } else {
                                        "Switch to Focus"
                                    },
                                ),
                            )]);
                    }
                    if zero_padding {
                        c = c.content_padding(0.0);
                    }
                    c.into()
                })
                .collect();
            let mut others = OthersOptions::new(ids[1..].iter().map(|s| (*s).to_owned()).collect());
            others.selected = Some(OthersTab::List);
            others.visible = true;
            let opts = PresentationOptions::new("focus")
                .others(others)
                .carry_composition_across_visible_swap(true);
            let mut host = Host::from_containers(members, false, None, Some(opts));
            host.mount_columns();
            let area = Rect::new(0., 0., 1400., 640.);

            let render = |host: &mut Host| {
                let band = ToolbarBand {
                    y: 0.,
                    height: 36.,
                    native_leading: 0.,
                };
                let layout = host
                    .layout
                    .presentation
                    .as_ref()
                    .unwrap()
                    .layout_with_toolbar(area, 36.);
                let frames = host.apply_presentation_layout(layout).unwrap();
                for (idx, bounds) in frames.iter().enumerate() {
                    if bounds.size.width > 0. {
                        let geom = host
                            .container_geometry_with_icons(idx, *bounds, 36., false)
                            .unwrap();
                        host.panel_geometry_layout(idx, *bounds, 2.0, geom).unwrap();
                    }
                }
                host.sync_container_toolbars(true, area, band, 36.).unwrap();
                for panel in &mut host.panel_mgr.panels {
                    panel.mounted_toolbar.host.set_window_active(true);
                    render_test_tabs(
                        &mut panel.mounted_toolbar.host,
                        &mut Scene::new(),
                        &mut host.text,
                        Theme::LIGHT.into(),
                    )
                    .unwrap();
                }
                host.paint_presentation(&mut Scene::new(), area, Theme::LIGHT.into())
                    .unwrap();
                for panel in &mut host.panel_mgr.panels {
                    let frame = panel.content_frame();
                    let clip = frame.intersection(&panel.clip).unwrap_or_default();
                    if frame.size.width > 0.
                        && let Some(local) = &mut panel.local
                    {
                        local.with_host(&mut |content| {
                            let mut icons = NoopIcons;
                            let mut renderer =
                                tekes_ui_controls::composition::WithIconRenderer::new(
                                    &mut host.text,
                                    &mut icons,
                                );
                            content
                                .render(
                                    &mut Scene::new(),
                                    &mut renderer,
                                    frame,
                                    clip,
                                    Theme::LIGHT.into(),
                                )
                                .unwrap();
                        });
                    }
                }
                let _ = host.toolbar_accessibility_nodes(true);
            };

            render(&mut host);
            let viewport_h = host
                .layout
                .presentation_layout
                .list_viewport
                .unwrap()
                .size
                .height;
            // Scroll 170 pt so promoting "inspector" leaves only 10 pt of "focus" visible.
            host.layout
                .presentation
                .as_mut()
                .unwrap()
                .scroll_list(170.0, viewport_h);
            render(&mut host);

            host.panel_mgr.panels[0]
                .local
                .as_mut()
                .unwrap()
                .with_host(&mut |c| {
                    // Add a spacer offset when padding=0 too? Even with pad=0, TextFieldContent is 28..32pt
                    // tall wait — at scroll=170, clip height is 10pt starting at y=36..46, while
                    // proposed_frame starts at y=-134 -> editor at y=-134..(-102) has NO intersection!
                    assert!(c.focus(Some(ComponentId(1)), true));
                    c.event(&ContentEvent::Preedit {
                        text: "ni".into(),
                        selection: 2..2,
                        clauses: std::iter::once(0..2).collect(),
                        replacement: None,
                    });
                });
            render(&mut host);

            // Confirm the proposed 10pt clip geometry matches #443 review probe.
            let mut candidate = host.layout.presentation.as_ref().unwrap().clone();
            candidate.promote("inspector").unwrap();
            let proposed = candidate.layout_with_toolbar(area, 36.);
            let clip10 = proposed
                .clips
                .iter()
                .find(|(id, _)| id == "focus")
                .unwrap()
                .1;
            assert_eq!(clip10.size.height, 10.0);

            let before_state = host.local_text_state(true).expect("focus text state");
            assert_eq!(before_state.marked, Some(0..2));

            // Both direct switch, Pointer click, and AXPress on inspector's "Switch to Focus" must reject.
            assert!(!host.switch_container_focus(1).unwrap());
            let (presenter_idx, switch_target, switch_pt) = host
                .panel_mgr
                .panels
                .iter()
                .enumerate()
                .find_map(|(idx, panel)| {
                    panel
                        .mounted_toolbar
                        .host
                        .semantics()
                        .into_iter()
                        .flat_map(|n| n.parts)
                        .find_map(|(t, p)| {
                            (p.semantics.name == "Switch to Focus").then_some((
                                idx,
                                t,
                                p.frame.center(),
                            ))
                        })
                })
                .expect("Switch to Focus toolbar button");
            let target = host.toolbar_target_at(switch_pt).unwrap();
            host.dispatch_toolbar(target, &ContentEvent::PointerDown(switch_pt))
                .unwrap();
            assert_eq!(
                host.panel_mgr.panels[presenter_idx]
                    .mounted_toolbar
                    .host
                    .content_host()
                    .focused(),
                None
            );
            host.dispatch_toolbar(target, &ContentEvent::PointerUp(switch_pt))
                .unwrap();
            let ax_key = host
                .toolbar_mgr
                .toolbar_ax
                .iter()
                .find_map(|(k, idx, t)| {
                    (*idx == presenter_idx && *t == switch_target).then_some(*k)
                })
                .unwrap();
            host.toolbar_accessibility_action(true, ax_key, NativeAx::Press)
                .unwrap();

            assert_eq!(
                host.layout.presentation.as_ref().unwrap().focus_id(),
                "focus"
            );
            let preserved = host.local_text_state(true).expect("preserved state");
            assert_eq!(preserved.marked, Some(0..2));
            assert_eq!(preserved.selection, 2..2);
            assert_eq!(preserved.caret_origin, before_state.caret_origin);

            // Positive partial-clip case: scroll only 15pt (so editor intersects proposed clip) -> allowed!
            host.layout
                .presentation
                .as_mut()
                .unwrap()
                .scroll_list(-155.0, viewport_h);
            render(&mut host);
            assert!(host.switch_container_focus(1).unwrap());
            assert_eq!(
                host.layout.presentation.as_ref().unwrap().focus_id(),
                "inspector"
            );
        }
    }

    #[test]
    fn issue_529_others_tabs_overflow_has_nonzero_inset_separators_edge_fades_compression_and_menu()
    {
        use tekes_ui_scene::Primitive;

        let titles = [
            ("summary", "Summary Report"),
            ("browser", "Browser Preview"),
            ("terminal", "终端控制台"),
            ("files", "Files Explorer"),
            ("diagnostics", "Diagnostics"),
        ];
        let mut members: Vec<Container> = vec![
            LocalContainer::new(
                "focus",
                Content::new(ComponentId(1), TextContent::new("Focus")),
            )
            .unwrap()
            .title("Focus")
            .into(),
        ];
        for (id, title) in titles {
            members.push(
                LocalContainer::new(id, Content::new(ComponentId(1), TextContent::new(title)))
                    .unwrap()
                    .title(title)
                    .switcher_icon("tekes-file-text")
                    .into(),
            );
        }
        let others_ids: Vec<String> = titles.iter().map(|(id, _)| (*id).into()).collect();
        let opts = PresentationOptions::new("focus").others(OthersOptions::new(others_ids));
        let mut host = Host::from_containers(members, false, None, Some(opts));
        assert!(host.mount_columns());

        let paint_capture = |host: &mut Host, width: f32| -> Scene {
            let whole = Rect::new(0., 0., 1200., 700.);
            let layout = host
                .layout
                .presentation
                .as_ref()
                .unwrap()
                .layout_with_toolbar(whole, 48.);
            let frames = host.apply_presentation_layout(layout).unwrap();
            for (panel, frame) in host.panel_mgr.panels.iter_mut().zip(frames) {
                panel.bounds = frame;
            }
            if let Some(frame) = &mut host.layout.presentation_layout.tabs {
                frame.size.width = width;
            }
            let mut scene = Scene::new();
            host.paint_presentation(&mut scene, whole, Theme::LIGHT.into())
                .unwrap();
            scene
        };

        // 1. Wide width: all tabs fit naturally, non-zero inset, NO overflow trigger, NO fade quads.
        let wide_scene = paint_capture(&mut host, 950.);
        let wide_switcher = host.presentation_switcher_frame().unwrap();
        let wide_scroll = host
            .layout
            .presentation_tabs
            .as_ref()
            .unwrap()
            .content_host()
            .get(SCROLL)
            .unwrap()
            .frame();
        assert!(
            wide_scroll.min_x() >= wide_switcher.min_x() - 0.01,
            "Others scroll viewport must not start before switcher region"
        );
        let first_tab = target(&host, "Summary Report").1;
        let second_tab = target(&host, "Browser Preview").1;
        let strip_frame = host
            .layout
            .presentation_tabs
            .as_ref()
            .unwrap()
            .content_host()
            .get(STRIP)
            .unwrap()
            .frame();
        let tight = tekes_ui_tokens::proposal::metric("spacing", "space-tight").unwrap();
        let trailing_pad = switcher_tab_padding(&mut host.text);
        assert!(
            (first_tab.min_x() - wide_switcher.min_x() - tight).abs() < 0.05,
            "first Others tab must be 4pt (space-tight={tight}) from wide_switcher.min_x(), got {}",
            first_tab.min_x() - wide_switcher.min_x()
        );
        assert!(
            (wide_scroll.max_x() - strip_frame.max_x() - trailing_pad).abs() < 0.05,
            "trailing scroll padding must remain space-regular ({trailing_pad}), got {}",
            wide_scroll.max_x() - strip_frame.max_x()
        );
        assert!(
            (second_tab.min_x() - first_tab.max_x() - tight).abs() < 0.05,
            "adjacent Others tab gap must use space-tight ({tight}), got {}",
            second_tab.min_x() - first_tab.max_x()
        );
        assert!(
            (first_tab.size.height - 28.0).abs() < 0.05,
            "toolbar tab height must remain 28pt, got {}",
            first_tab.size.height
        );
        assert!(
            host.layout
                .presentation_tabs
                .as_ref()
                .unwrap()
                .semantics()
                .iter()
                .all(|node| node.node.semantics.name != "All tabs"),
            "overflow menu must stay hidden when all tabs fit"
        );
        let wide_ground = Theme::LIGHT.into();
        let wide_ground: Palette = wide_ground;
        let surface0 = wide_ground.color("surface-0").unwrap();
        let wide_fade_quads = wide_scene
            .primitives()
            .iter()
            .filter(|p| matches!(p, Primitive::Quad(q) if wide_scroll.contains(q.rect.center()) && q.fill.r == surface0.r && q.fill.g == surface0.g && q.fill.b == surface0.b && q.fill.a > 0. && q.fill.a < 1.))
            .count();
        assert_eq!(
            wide_fade_quads, 0,
            "no edge fade quads when not overflowing"
        );

        // 2. Narrow width: graceful inactive compression, non-zero inset, separators, edge fades, overflow menu.
        let narrow_scene = paint_capture(&mut host, 260.);
        let narrow_switcher = host.presentation_switcher_frame().unwrap();
        let scroll_node = host
            .layout
            .presentation_tabs
            .as_ref()
            .unwrap()
            .content_host()
            .get(SCROLL)
            .unwrap();
        let narrow_scroll = scroll_node.frame();
        let scroll_comp = scroll_node.component::<ScrollContent>().unwrap();
        assert!(
            scroll_comp.scroll().document_size().width > scroll_comp.scroll().viewport_size().width,
            "narrow width should overflow tab strip"
        );
        assert!(
            narrow_scroll.min_x() >= narrow_switcher.min_x() - 0.01,
            "narrow overflowing strip must align cleanly with switcher leading edge"
        );
        assert!(narrow_scroll.min_x() > 0.0, "no x = 0 hard clipping");
        assert!(
            (target(&host, "Summary Report").1.min_x() - narrow_switcher.min_x() - tight).abs()
                < 0.05,
            "narrow un-scrolled first tab must keep 4pt leading inset"
        );

        // Selected tab ("Summary Report") keeps full width while inactive equal-length tab compresses.
        let active_tab_w = target(&host, "Summary Report").1.size.width;
        let inactive_tab_w = host
            .layout
            .presentation_tabs
            .as_ref()
            .unwrap()
            .content_host()
            .get(host.layout.presentation_switcher.items[1].key)
            .unwrap()
            .frame()
            .size
            .width;
        assert!(
            active_tab_w > inactive_tab_w,
            "selected tab ({active_tab_w}) should stay wider than compressed inactive tab ({inactive_tab_w})"
        );
        assert!(
            inactive_tab_w >= tekes_ui_controls::composition::TAB_INACTIVE_MIN_TITLE_WIDTH,
            "compressed inactive tab ({inactive_tab_w}) must remain readable before scrolling"
        );

        // Subtle separator quad exists at switcher chrome edge.
        let sep_ink = wide_ground.color("separator").unwrap();
        let has_separator = narrow_scene.primitives().iter().any(|p| {
            matches!(
                p,
                Primitive::Quad(q)
                    if q.fill == sep_ink
                        && (q.rect.min_x() - narrow_switcher.min_x()).abs() <= 1.0
                        && q.rect.size.height > 0.
                        && q.rect.size.height < narrow_switcher.size.height
            )
        });
        assert!(has_separator, "subtle leading chrome separator must render");

        // At offset 0, trailing edge fade quads appear inside SCROLL viewport.
        let trailing_fades = narrow_scene
            .primitives()
            .iter()
            .filter(|p| {
                matches!(
                    p,
                    Primitive::Quad(q)
                        if q.fill.r == surface0.r
                            && q.fill.g == surface0.g
                            && q.fill.b == surface0.b
                            && q.fill.a > 0.
                            && q.fill.a < 1.
                            && q.rect.min_x() >= narrow_scroll.center().x
                            && q.rect.max_x() <= narrow_scroll.max_x() + 0.01
                )
            })
            .count();
        assert!(
            trailing_fades >= 4,
            "trailing edge fade bands must render when clipped on right"
        );

        // Scroll mid-way so BOTH leading and trailing edges clip -> both edge fades appear!
        assert!(
            host.presentation_tab_input(&ContentEvent::Scroll {
                position: narrow_scroll.center(),
                delta: Point::new(60., 0.),
                precise: true,
                begin: true,
                end: true,
                momentum: false,
                time: 1.,
            })
            .unwrap()
        );
        let mid_scene = paint_capture(&mut host, 260.);
        let leading_fades = mid_scene
            .primitives()
            .iter()
            .filter(|p| {
                matches!(
                    p,
                    Primitive::Quad(q)
                        if q.fill.r == surface0.r
                            && q.fill.g == surface0.g
                            && q.fill.b == surface0.b
                            && q.fill.a > 0.
                            && q.fill.a < 1.
                            && q.rect.min_x() >= narrow_scroll.min_x() - 0.01
                            && q.rect.max_x() <= narrow_scroll.center().x
                )
            })
            .count();
        assert!(
            leading_fades >= 4,
            "leading edge fade bands must render when scrolled past start"
        );

        // 3. Overflow dropdown trigger ("All tabs") opens a menu listing all tabs and selects offscreen CJK/English tabs.
        let (_, overflow_frame) = target(&host, "All tabs");
        assert!(overflow_frame.min_x() >= narrow_scroll.max_x() - 0.01);
        assert!(overflow_frame.max_x() <= narrow_switcher.max_x());

        click_with_paint(&mut host, "All tabs", 260.);
        assert!(
            host.layout
                .presentation_tabs
                .as_ref()
                .unwrap()
                .content_host()
                .input_overlay_owner()
                .is_some(),
            "clicking All tabs must open the overflow menu"
        );

        // Pick an offscreen tab ("Diagnostics") from the overflow menu.
        let diag_point = target(&host, "Diagnostics").1.center();
        native_pointer(&mut host, diag_point, true);
        native_pointer(&mut host, diag_point, false);
        paint_capture(&mut host, 260.);
        assert_eq!(
            host.layout.presentation.as_ref().unwrap().selected_tab(),
            Some(&OthersTab::Container("diagnostics".into())),
            "overflow dropdown must select clipped offscreen tabs"
        );

        // Also verify expanded Others starting at x = 0 keeps exact 4pt leading inset on its first visible tab.
        assert!(host.toggle_others_expansion("diagnostics", false).unwrap());
        host.layout
            .presentation
            .as_mut()
            .unwrap()
            .select_tab(OthersTab::Container("focus".into()))
            .unwrap();
        let _ = paint_capture(&mut host, 950.);
        let expanded_switcher = host.presentation_switcher_frame().unwrap();
        let expanded_scroll = host
            .layout
            .presentation_tabs
            .as_ref()
            .unwrap()
            .content_host()
            .get(SCROLL)
            .unwrap()
            .frame();
        let expanded_first = target(&host, "Focus").1;
        assert!(
            expanded_scroll.min_x() >= expanded_switcher.min_x() - 0.01,
            "expanded Others scroll must not precede expanded switcher (scroll={expanded_scroll:?})"
        );
        assert!(
            (expanded_first.min_x() - expanded_switcher.min_x() - tight).abs() < 0.05,
            "expanded Others first visible tab must keep 4pt leading inset from switcher origin, got {}",
            expanded_first.min_x() - expanded_switcher.min_x()
        );
    }

    #[test]
    fn issue_529_settled_tab_scroll_has_no_clipped_tail_or_orphan_close_across_locales_and_scales()
    {
        let locale_sets = [
            ("en", ["Summary", "Files", "Browser", "Terminal"]),
            ("zh", ["摘要", "文件", "浏览器", "终端"]),
        ];
        for (locale, names) in locale_sets {
            for scale in [1.0f32, 2.0f32] {
                let ids = ["summary", "files", "browser", "terminal"];
                let mut members: Vec<Container> = vec![
                    LocalContainer::new(
                        "focus",
                        Content::new(ComponentId(1), TextContent::new("Focus")),
                    )
                    .unwrap()
                    .title("Focus")
                    .into(),
                ];
                for (id, title) in ids.iter().zip(names.iter()) {
                    members.push(
                        LocalContainer::new(
                            *id,
                            Content::new(ComponentId(1), TextContent::new(*title)),
                        )
                        .unwrap()
                        .title(*title)
                        .switcher_icon("tekes-file-text")
                        .into(),
                    );
                }
                let others_ids: Vec<String> = ids.iter().map(|id| (*id).into()).collect();
                let opts = PresentationOptions::new("focus").others(OthersOptions::new(others_ids));
                let mut host = Host::from_containers(members, false, None, Some(opts));
                host.text.0.scale = scale;
                assert!(host.mount_columns());

                let paint_at = |host: &mut Host, win_w: f32, win_h: f32, tab_w: f32| {
                    let whole = Rect::new(0., 0., win_w, win_h);
                    let layout = host
                        .layout
                        .presentation
                        .as_ref()
                        .unwrap()
                        .layout_with_toolbar(whole, 48.);
                    let frames = host.apply_presentation_layout(layout).unwrap();
                    for (panel, frame) in host.panel_mgr.panels.iter_mut().zip(frames) {
                        panel.bounds = frame;
                    }
                    if let Some(frame) = &mut host.layout.presentation_layout.tabs {
                        frame.size.width = tab_w;
                    }
                    let mut scene = Scene::new();
                    host.paint_presentation(&mut scene, whole, Theme::LIGHT.into())
                        .unwrap();
                };

                let assert_no_orphan_close_or_partial_leading = |host: &Host, step: &str| {
                    use tekes_ui_controls::composition::Component as _;
                    let tabs = host.layout.presentation_tabs.as_ref().unwrap();
                    let scroll = tabs.content_host().get(SCROLL).unwrap();
                    let scroll_frame = scroll.frame();
                    let strip = tabs
                        .content_host()
                        .get(STRIP)
                        .unwrap()
                        .component::<TabStripContent>()
                        .unwrap();
                    let parts = strip.semantic_parts();
                    let tab_names: std::collections::HashSet<&str> = parts
                        .iter()
                        .filter(|p| {
                            p.semantics.role == tekes_ui_controls::composition::ContentRole::Tab
                        })
                        .map(|p| p.semantics.name.as_str())
                        .collect();
                    for p in &parts {
                        if let Some(closed_name) = p.semantics.name.strip_prefix("Close ") {
                            assert!(
                                tab_names.contains(closed_name),
                                "{locale}@{scale}x [{step}]: orphan close target '{closed_name}' without visible tab! parts={parts:?}"
                            );
                        }
                        if p.semantics.role == tekes_ui_controls::composition::ContentRole::Tab
                            && !p.semantics.selected
                        {
                            assert!(
                                p.frame.min_x() >= scroll_frame.min_x() - 0.5,
                                "{locale}@{scale}x [{step}]: non-selected tab '{}' clipped on left ({:?} vs scroll {:?})",
                                p.semantics.name,
                                p.frame,
                                scroll_frame
                            );
                        }
                    }
                };

                // Reproduce desktop22/en/{files,browser,terminal}.png: 1200x800 narrow Others lane (~260pt).
                let narrow_tab_w = 260.0;
                for (id, label) in ids.iter().zip(names.iter()) {
                    host.layout
                        .presentation
                        .as_mut()
                        .unwrap()
                        .select_tab(OthersTab::Container((*id).into()))
                        .unwrap();
                    paint_at(&mut host, 1200., 800., narrow_tab_w);
                    assert_no_orphan_close_or_partial_leading(&host, label);
                }

                // Overflow menu can switch back to offscreen Summary tab cleanly.
                let (_, overflow_frame) = target(&host, "All tabs");
                native_pointer(&mut host, overflow_frame.center(), true);
                paint_at(&mut host, 1200., 800., narrow_tab_w);
                native_pointer(&mut host, overflow_frame.center(), false);
                paint_at(&mut host, 1200., 800., narrow_tab_w);
                let first_point = target(&host, names[0]).1.center();
                native_pointer(&mut host, first_point, true);
                native_pointer(&mut host, first_point, false);
                paint_at(&mut host, 1200., 800., narrow_tab_w);
                assert_eq!(
                    host.layout.presentation.as_ref().unwrap().selected_tab(),
                    Some(&OthersTab::Container("summary".into())),
                    "{locale}@{scale}x: overflow menu must switch back to first tab"
                );
                assert_no_orphan_close_or_partial_leading(&host, "after-menu-back-to-first");

                // Manual scroll mid-way and end snaps cleanly to whole-tab boundary.
                let scroll_center = host
                    .layout
                    .presentation_tabs
                    .as_ref()
                    .unwrap()
                    .content_host()
                    .get(SCROLL)
                    .unwrap()
                    .frame()
                    .center();
                assert!(
                    host.presentation_tab_input(&ContentEvent::Scroll {
                        position: scroll_center,
                        delta: Point::new(40., 0.),
                        precise: true,
                        begin: true,
                        end: true,
                        momentum: false,
                        time: 1.,
                    })
                    .unwrap()
                );
                paint_at(&mut host, 1200., 800., narrow_tab_w);
                assert_no_orphan_close_or_partial_leading(&host, "after-manual-scroll");

                // Resize: wide -> narrow -> extreme narrow -> wide.
                host.layout
                    .presentation
                    .as_mut()
                    .unwrap()
                    .select_tab(OthersTab::Container("terminal".into()))
                    .unwrap();
                for tab_w in [600.0, 260.0, 110.0, 600.0] {
                    paint_at(&mut host, 1200., 800., tab_w);
                    assert_no_orphan_close_or_partial_leading(&host, &format!("resize-{tab_w}"));
                }

                // Close Terminal and ensure remaining tabs settle cleanly without orphan close.
                host.close_container("terminal").unwrap();
                paint_at(&mut host, 1200., 800., narrow_tab_w);
                assert_no_orphan_close_or_partial_leading(&host, "after-close-terminal");
            }
        }
    }
}
