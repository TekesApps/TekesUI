# Complete public icon distribution

The TekesUI icon catalog is owned and distributed by `crates/tekes-ui-icons` under the MIT license, with no external application directory required for Rust, Gallery, or Web consumers.

As of `v0.4.13`, the default build ships **133** canonical square core glyphs (`Glyph`) alongside **8** legacy `Icon` enum variants. An additional **46** domain/product-workflow glyphs (14 `tekes-cad-*`, 14 `tekes-drama-*`, and 18 agent/goal workflow icons) live in `crates/tekes-ui-icons/packs/product-extensions/` behind the opt-in Cargo feature `product-icons`, bringing the full enabled set to **179** canonical square glyphs.

The 8 previously approved defaults retain their bytes, SVG black paint is normalized to `currentColor` while preserving source geometry, and `catalog.json` / `packs/product-extensions/catalog.json` record canonical provenance hashes.

The root npm package `@tekesui/icons` (`package.json`, `crates/tekes-ui-icons/web/`) exports the 133 canonical square core assets (plus compatibility aliases `iconAliases` mapping legacy product names `tekes-side-chat` -> `tekes-chat`, `tekes-goal-completed` -> `tekes-check-circle`, `tekes-access-workspace` -> `tekes-folder-edit`) for web consumers. Native hosts can register domain/host extension glyphs end-to-end via `AppWindow::{from_columns_with_icons, from_containers_with_icons, extension_icons}` without adding them to the core catalog. Native application integrations and visual acceptance tracking remain separate from catalog packaging.

## Extension icon precedence and naming

When resolving icons through `Glyph::resolve_with_extensions` or host builders (`AppWindow::{from_columns_with_icons, from_containers_with_icons, extension_icons}`), TekesUI always checks canonical core names and legacy compatibility aliases (`tekes-side-chat` -> `tekes-chat`, `tekes-goal-completed` -> `tekes-check-circle`, `tekes-access-workspace` -> `tekes-folder-edit`) **before** caller-supplied extension icons. Existing legacy `Icon` enum variants, Rust/Web compatibility aliases, and resolution order are preserved unchanged.

- Use distinct, host-namespaced names such as `"host-unique-tool"` for custom extension glyphs.
- Registering a canonical core name (for example `"tekes-search"`) or a legacy alias (`"tekes-side-chat"`) as an extension icon succeeds without overriding the built-in canonical/aliased glyph during resolution or rendering:

```rust
use tekes_ui_app_host::{AppWindow, LocalContainer, PresentationOptions};
use tekes_ui_controls::composition::{ComponentId, Content, TextFieldContent};
use tekes_ui_icons::Glyph;

let host_tool = Glyph {
    name: "host-unique-tool",
    svg: r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24"><circle cx="12" cy="12" r="8" fill="none" stroke="currentColor" stroke-width="1.5"/></svg>"#,
};
let focus = LocalContainer::new(
    "focus",
    Content::new(ComponentId(1), TextFieldContent::new("Focus", "")),
)?;
let window = AppWindow::from_containers(
    vec![focus.into()],
    PresentationOptions::new("focus"),
)?
.extension_icons(vec![host_tool])?;
```
