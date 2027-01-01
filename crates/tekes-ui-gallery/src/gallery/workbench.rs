//! Registry-driven AppHost workbench. Fixtures orchestrate production control models;
//! no duplicate component implementation lives in a story.
mod accessibility;
pub(crate) mod apphost_a2ui;
mod apphost_actions;
pub(super) mod apphost_basic;
pub(super) mod apphost_brand;
mod apphost_collections;
mod apphost_command;
mod apphost_display;
pub(super) mod apphost_documents;
pub(super) mod apphost_feedback;
mod apphost_field_meta;
pub(crate) mod apphost_foundations;
pub(crate) mod apphost_icons;
mod apphost_input_sections;
mod apphost_layout;
pub(crate) mod apphost_motion;
mod apphost_navigation;
pub(super) mod apphost_patterns;
pub(crate) mod apphost_quality;
pub(crate) mod apphost_scene3d;
mod apphost_selection;
mod apphost_split;
pub(super) mod apphost_story;
pub(crate) mod apphost_text_pages;
mod apphost_text_reveal;
mod basic_states;
mod brand_preview;
mod durable_draft;
mod extended;
mod master_host;
mod search_host;
mod search_input;
mod select_story;
mod story_copy;
mod story_state;

use super::Page;
use std::sync::OnceLock;

#[derive(Debug)]
pub struct Entry(serde_json::Value, OnceLock<String>);
impl Entry {
    fn get(&self, key: &str) -> &str {
        self.0[key].as_str().unwrap_or("")
    }
    pub fn title(&self) -> &str {
        self.get("title")
    }
    pub fn slug(&self) -> &str {
        self.get("slug")
    }
    pub fn section(&self) -> &str {
        self.get("section")
    }
    pub fn renderer(&self) -> &str {
        self.get("renderer")
    }
    pub fn planned(&self) -> bool {
        self.get("kind") == "planned"
    }
    pub fn component(&self) -> &str {
        self.get("component")
    }
    /// One capability contract for visible tabs, direct routes and Docs links.
    pub fn supports_story(&self, story: &str) -> bool {
        match story {
            "docs" | "playground" => true,
            "states" => {
                (!self.planned()
                    && [
                        "button",
                        "checkbox",
                        "tabs",
                        "menu",
                        "dialog",
                        "field",
                        "area",
                        "search",
                        "select",
                        "field-meta",
                    ]
                    .contains(&self.renderer()))
                    || (!self.planned() && basic_states::supports(self.renderer()))
                    || (!self.planned() && extended::supports_story(self.renderer(), story))
            }
            "variants" => {
                !self.planned()
                    && [
                        "button",
                        "field",
                        "area",
                        "search",
                        "surface",
                        "number-field",
                    ]
                    .contains(&self.renderer())
                    || (!self.planned() && extended::supports_story(self.renderer(), story))
            }
            "edge-cases" => {
                !self.planned()
                    && [
                        "button", "checkbox", "field", "area", "search", "form", "settings",
                        "async",
                    ]
                    .contains(&self.renderer())
            }
            "behaviors" => {
                if self.renderer() == "scene3d" {
                    false
                } else if extended::supports(self.renderer()) {
                    extended::supports_story(self.renderer(), story)
                } else {
                    !self.planned()
                        && ["component", "pattern", "example"].contains(&self.get("kind"))
                }
            }
            _ => false,
        }
    }
    pub fn matches(&self, query: &str) -> bool {
        if query
            .strip_prefix(self.slug())
            .is_some_and(|rest| rest.starts_with('/'))
        {
            return route(query).is_some();
        }
        let terms = self.1.get_or_init(|| {
            let stories = if self.planned() {
                "planned"
            } else {
                "docs playground states state matrix variants sizes behaviors keyboard edge-cases hover pressed focus disabled loading"
            };
            format!("{} {} {} {} {} {stories}", self.title(), self.slug(), self.section(),
                self.component(), self.get("keywords")).to_lowercase()
        });
        query.split_whitespace().all(|term| terms.contains(term))
    }
}
pub fn entries() -> &'static [Entry] {
    static ENTRIES: OnceLock<Vec<Entry>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        let mut v: serde_json::Value =
            serde_json::from_str(include_str!("../../../../design/gallery/workbench.json"))
                .expect("workbench registry");
        v["entries"]
            .as_array_mut()
            .expect("workbench entries")
            .drain(..)
            .map(|value| Entry(value, OnceLock::new()))
            .collect()
    })
}
pub fn entry(i: usize) -> &'static Entry {
    &entries()[i]
}
pub fn route(route: &str) -> Option<Page> {
    let (slug, story) = route.split_once('/').unwrap_or((route, "playground"));
    if ![
        "docs",
        "playground",
        "states",
        "behaviors",
        "edge-cases",
        "variants",
    ]
    .contains(&story)
    {
        return None;
    }
    entries()
        .iter()
        .position(|e| (e.slug() == slug || e.component() == slug) && e.supports_story(story))
        .map(Page::Workbench)
        .or_else(|| Page::ALL.into_iter().find(|p| p.slug() == route))
}

use search_input::StoryInput;
pub(crate) use story_copy::{
    api_reference, behavior_copy, contract_summary, overview_links, story_docs, story_heading,
};
pub use story_state::{Phase, StoryState};

#[test]
#[ignore = "manual search latency comparison, no timing threshold"]
fn registry_search_latency() {
    let queries = [
        "b",
        "but",
        "button",
        "focus disabled",
        "component-button/docs",
        "missing",
        "text",
        "text field",
        "select",
        "shape",
        "键盘",
    ];
    let timed = || {
        let mut count = 0;
        for query in queries {
            for entry in entries() {
                count += usize::from(entry.matches(std::hint::black_box(query)));
            }
        }
        count
    };
    let matches = timed();
    for _ in 0..5 {
        let start = std::time::Instant::now();
        for _ in 0..200 {
            assert_eq!(timed(), matches);
        }
        eprintln!(
            "2200 queries, {matches} results per sweep, {} us",
            start.elapsed().as_micros()
        );
    }
}
