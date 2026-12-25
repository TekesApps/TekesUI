//! Host-approved path literals. Wire input selects an immutable host glyph by
//! exact equality. No XML, external resources or dynamic path strings are parsed.
use std::collections::BTreeSet;

use serde_json::{Value, json};
use tekes_ui_dynamic::{DynamicValue, LocalCatalog};
use tekes_ui_icons::Glyph;

use crate::{A2UI_PROTOCOL_VERSION, A2uiConfig, A2uiError, A2uiErrorCode, CatalogMetadata};

pub const ICON_PATH_CATALOG_ID: &str =
    "https://tekes.app/a2ui/v1_0/catalogs/approved-icon-paths-v1/catalog.json";

const PREFIX: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path fill="currentColor" d=""#;
const SUFFIX: &str = r#""/></svg>"#;

// Closed filled paths. Commands and coordinates are separate tokens. Restrict
// every control point to the artboard and reject exponents and implicit repeats.
fn valid_path(path: &str) -> bool {
    if path.len() > 1024 || !path.bytes().all(|b| b == b' ' || b.is_ascii_graphic()) {
        return false;
    }
    let mut tokens = path.split_ascii_whitespace();
    let mut open = false;
    let mut drawn = false;
    let mut closed = false;
    while let Some(cmd) = tokens.next() {
        let count = match cmd {
            "M" if !open => {
                open = true;
                drawn = false;
                2
            }
            "L" if open => {
                drawn = true;
                2
            }
            "Q" if open => {
                drawn = true;
                4
            }
            "C" if open => {
                drawn = true;
                6
            }
            "Z" if open && drawn => {
                open = false;
                closed = true;
                0
            }
            _ => return false,
        };
        for _ in 0..count {
            let Some(n) = tokens.next() else {
                return false;
            };
            if !n.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                || !n.parse::<f64>().is_ok_and(|x| (0.0..=24.0).contains(&x))
            {
                return false;
            }
        }
    }
    closed && !open
}

/// A fixed set of trusted host glyphs. Register the returned definition and
/// local catalog together and append the extensions to the same window's icon cache.
/// This is independent of the Basic Core catalogs. Only explicitly approved static
/// paths are advertised. Each name must be unique and start with `host-`.
///
/// Each glyph must use this exact single-path format. Use absolute M, L, Q, C and Z
/// tokens separated by spaces, with all coordinates in the range 0 through 24.
/// ```xml
/// <svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path fill="currentColor" d="M 2 2 L 22 12 L 2 22 Z"/></svg>
/// ```
#[derive(Clone, Debug)]
pub struct IconPathCatalog {
    glyphs: Vec<Glyph>,
    paths: Vec<&'static str>,
}

impl IconPathCatalog {
    pub fn new(config: &A2uiConfig, glyphs: &[Glyph]) -> Result<Self, A2uiError> {
        let invalid = || {
            A2uiError::generic_surface(
                A2uiErrorCode::CatalogError,
                "",
                "invalid or duplicate approved icon path or glyph name",
            )
        };
        if !config.allow_svg_path {
            return Err(A2uiError::generic_surface(
                A2uiErrorCode::CatalogError,
                "",
                "approved icon paths require explicit host opt-in",
            ));
        }
        if glyphs.is_empty() {
            return Err(invalid());
        }
        let mut names = BTreeSet::new();
        let mut seen = BTreeSet::new();
        let mut paths = Vec::with_capacity(glyphs.len());
        for glyph in glyphs {
            let path = glyph
                .svg
                .strip_prefix(PREFIX)
                .and_then(|s| s.strip_suffix(SUFFIX))
                .ok_or_else(invalid)?;
            if !glyph.name.starts_with("host-")
                || glyph.name.len() == 5
                || Glyph::named(glyph.name).is_some()
                || !names.insert(glyph.name)
                || !valid_path(path)
                || !seen.insert(path)
            {
                return Err(invalid());
            }
            paths.push(path);
        }
        Ok(Self {
            glyphs: glyphs.to_vec(),
            paths,
        })
    }

    pub fn extensions(&self) -> &[Glyph] {
        &self.glyphs
    }

    pub fn definition(&self) -> Value {
        json!({
            "$schema":"https://json-schema.org/draft/2020-12/schema",
            "$id":ICON_PATH_CATALOG_ID, "catalogId":ICON_PATH_CATALOG_ID,
            "protocolVersion":A2UI_PROTOCOL_VERSION,
            "title":"TekesUI host-approved static icon paths",
            "metadata":{"extensions":{"org_tekes_icon_paths":self.paths}},
            "components":{"Icon":{"type":"object","properties":{
                "component":{"const":"Icon"},
                "name":{"type":"object","properties":{"svgPath":{"type":"string","enum":self.paths}},
                    "required":["svgPath"],"additionalProperties":false},
                "weight":{"type":"number","exclusiveMinimum":0}
            },"required":["component","name"]}}
        })
    }

    pub fn build(&self) -> LocalCatalog {
        crate::native_catalog::build_icon_path_catalog(self.clone())
    }

    pub(crate) fn resolve(&self, value: &DynamicValue) -> Option<Glyph> {
        let obj = value.as_object()?;
        let path = obj.get("svgPath")?.as_str()?;
        if obj.len() != 1 {
            return None;
        }
        self.paths
            .iter()
            .position(|p| *p == path)
            .map(|idx| self.glyphs[idx])
    }
}

// CatalogMetadata retains extension data while the generic schema extractor
// does not retain nested object enums. Recheck at the native boundary as well.
pub(crate) fn accepts_literal(meta: Option<&CatalogMetadata>, value: &Value) -> bool {
    let Some(obj) = value.as_object().filter(|obj| obj.len() == 1) else {
        return false;
    };
    let Some(path) = obj.get("svgPath").filter(|v| v.is_string()) else {
        return false;
    };
    meta.and_then(|m| m.extensions.get("org_tekes_icon_paths"))
        .and_then(Value::as_array)
        .is_some_and(|allowed| allowed.contains(path))
}
