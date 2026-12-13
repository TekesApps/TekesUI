//! Explicit consumer-owned factories. Worker factories remain compiled into the app.
use crate::{
    ComponentDefinition, Container, ContainerOptions, LocalContainer, ModuleDefinition,
    ProcessContainer,
};
use anyhow::Result;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerMultiplicity {
    Single,
    Multiple,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContainerOpenRequest {
    OpenExisting {
        container_id: String,
    },
    OpenOrCreate {
        factory_id: String,
        dedup_key: Option<String>,
        title: Option<String>,
    },
}

type LocalFactory = Rc<dyn Fn(&str) -> Result<LocalContainer>>;
#[derive(Clone)]
enum Factory {
    Local(LocalFactory),
    Process(ModuleDefinition, ContainerOptions),
    Component(ComponentDefinition, ContainerOptions),
}
/// A registered creatable type, separate from every stable instance identity.
#[derive(Clone)]
pub struct ContainerFactory {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) icon: String,
    pub(crate) multiplicity: ContainerMultiplicity,
    availability: Option<Rc<dyn Fn() -> bool>>,
    factory: Factory,
}
impl std::fmt::Debug for ContainerFactory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContainerFactory")
            .field("id", &self.id)
            .field("title", &self.title)
            .field("icon", &self.icon)
            .field("multiplicity", &self.multiplicity)
            .finish_non_exhaustive()
    }
}
impl ContainerFactory {
    pub fn local(
        id: impl Into<String>,
        title: impl Into<String>,
        multiplicity: ContainerMultiplicity,
        create: impl Fn(&str) -> Result<LocalContainer> + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon: "tekes-file-generic".into(),
            multiplicity,
            availability: None,
            factory: Factory::Local(Rc::new(create)),
        }
    }
    pub fn process(
        id: impl Into<String>,
        title: impl Into<String>,
        multiplicity: ContainerMultiplicity,
        definition: ModuleDefinition,
        options: ContainerOptions,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon: options
                .switcher_icon
                .clone()
                .unwrap_or_else(|| "tekes-file-generic".into()),
            multiplicity,
            availability: None,
            factory: Factory::Process(definition, options),
        }
    }
    pub fn process_component(
        id: impl Into<String>,
        title: impl Into<String>,
        multiplicity: ContainerMultiplicity,
        definition: ComponentDefinition,
        options: ContainerOptions,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon: options
                .switcher_icon
                .clone()
                .unwrap_or_else(|| "tekes-file-generic".into()),
            multiplicity,
            availability: None,
            factory: Factory::Component(definition, options),
        }
    }
    /// Offer creation only while the current window can supply the required
    /// context, e.g. a selected parent session. The check runs during layout
    /// and again before opening, so it must not block or mutate the UI.
    pub fn available_when(mut self, check: impl Fn() -> bool + 'static) -> Self {
        self.availability = Some(Rc::new(check));
        self
    }

    pub(crate) fn available(&self) -> bool {
        self.availability.as_ref().is_none_or(|check| check())
    }

    pub fn switcher_icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = icon.into();
        self
    }
    pub(crate) fn definition(&self) -> Option<ModuleDefinition> {
        match self.factory {
            Factory::Process(definition, _) => Some(definition),
            _ => None,
        }
    }
    pub(crate) fn component_definition(&self) -> Option<ComponentDefinition> {
        match self.factory {
            Factory::Component(definition, _) => Some(definition),
            _ => None,
        }
    }
    pub(crate) fn create_with_title(
        &self,
        id: &str,
        ordinal: u64,
        title_override: Option<String>,
    ) -> Result<Container> {
        let mut container = match &self.factory {
            Factory::Local(create) => Container::Local(create(id)?),
            Factory::Process(definition, options) => ProcessContainer::new(*definition)
                .instance_id(id)
                .options(options.clone())
                .into(),
            Factory::Component(definition, options) => {
                ProcessContainer::from_component(*definition)
                    .instance_id(id)
                    .options(options.clone())
                    .into()
            }
        };
        anyhow::ensure!(
            container.id() == id,
            "factory {} returned a different instance ID",
            self.id
        );
        let options = match &mut container {
            Container::Local(c) => &mut c.options,
            Container::Process(c) => &mut c.options,
        };
        if let Some(title) = title_override.filter(|t| !t.trim().is_empty()) {
            options.title = Some(title);
        } else if options.title.is_none() {
            options.title = Some(if self.multiplicity == ContainerMultiplicity::Multiple {
                format!("{} {ordinal}", self.title)
            } else {
                self.title.clone()
            });
        }
        if options.switcher_icon.is_none() {
            options.switcher_icon = Some(self.icon.clone());
        }
        Ok(container)
    }
}
pub(crate) fn validate_with_icons(
    factories: &[ContainerFactory],
    extension_icons: &[tekes_ui_icons::Glyph],
) -> Result<()> {
    let mut ids = std::collections::HashSet::new();
    for factory in factories {
        if let Some(definition) = factory.definition() {
            crate::validate(&crate::AppProfile {
                modules: vec![definition],
            })?;
        }
        if let Some(component) = factory.component_definition() {
            anyhow::ensure!(
                !component.id.is_empty()
                    && component
                        .id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)),
                "invalid component ID"
            );
            anyhow::ensure!(
                component.capabilities.view,
                "V2 process component factory requires view capability: {}",
                component.id
            );
        }
        anyhow::ensure!(
            !factory.id.is_empty()
                && factory
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)),
            "invalid container factory ID"
        );
        anyhow::ensure!(
            ids.insert(&factory.id),
            "duplicate container factory ID: {}",
            factory.id
        );
        anyhow::ensure!(
            !factory.title.trim().is_empty(),
            "empty container factory title"
        );
        anyhow::ensure!(
            tekes_ui_icons::Glyph::resolve_with_extensions(&factory.icon, extension_icons)
                .is_some(),
            "unknown container factory icon"
        );
    }
    Ok(())
}

pub(crate) struct RegisteredFactory {
    pub(crate) definition: ContainerFactory,
    pub(crate) next_instance: u64,
    pub(crate) single: Option<String>,
    pub(crate) by_dedup_key: std::collections::HashMap<String, String>,
}
