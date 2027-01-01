# Menu

Use MenuContent for a trigger and menu. For business commands, declare explicit MenuEntry values rather than relying on display text.

## Creating the content

```rust
use tekes_ui_controls::composition::{MenuContent, MenuEntry};
let mut menu = MenuContent::new("Actions", vec![]);
menu.set_entries(vec![MenuEntry::item("save", "Save")]).unwrap();
```

## State and events

MenuEntry supports items and arbitrary N-level recursive submenus. set_entries validates a declaration; set_values, set_item_checked, set_item_disabled and set_item_separator update it. model_revision reads the declaration version and set_popup_viewport bounds the overlay.

Keyboard navigation uses `Right` / `Enter` / `Space` to open a submenu, `Left` to close only the deepest open submenu and return focus to its parent row, and `Escape` to dismiss the menu. Hover expansion uses the safe-triangle corridor and dwell timer before switching siblings. Submenu placement aligns to the parent popup's outer bounds and inherits the parent cascade direction (defaulting to leading-to-trailing, or leftward in RTL), flipping to the opposite side only when the preferred side lacks viewport space so deep cascades never fold back over open ancestors when room remains on that side.

For inspection-only menus (distinct from disabled controls), use `read_only` / `with_read_only` / `set_read_only` / `is_read_only` on `MenuContent`, `LocalToolbarMenu::read_only`, or `set_submenu_read_only` / `clear_read_only_submenus` to mark declared submenus by value path. In read-only mode the trigger stays expandable with unchanged chrome and geometry, tooltip, outside-click, Escape dismissal, and scrolling; the popup displays a non-interactive top header with the `tekes-lock-fill` icon (or geometric fallback without an icon renderer) and localized `Read Only` / `只读` hint derived from `ButtonTextRenderer::ui_locale()` (defaulting to English when unset; never guessed from menu content). Hosts supply that locale at the host/platform boundary — `tekes-ui-app-host` caches it once from `--locale` / `-AppleLanguages` (via `args_os`), `LC_ALL` / `LC_MESSAGES` / `LANG`, or macOS `NSLocale::preferredLanguages()`. That header is not a `MenuEntry` and preserves option indices, separators, shortcuts, accessibility order, custom `render_with_header` headers, and API/event contracts. Checked entries keep primary text ink with their checkmark, unchecked entries use secondary popover text ink for readable contrast separation without becoming disabled, explicitly disabled entries keep disabled semantics, and hover/focus/selection highlight and command dispatch remain blocked.

## Composition and limitations

MenuSelection captures index, label, model_revision and optional value_path. Use that captured identity after the menu closes. Context menus additionally use the host binding/request contract and context_request. Host and View own submenu input and dismissal. The application owns command execution, permissions and global shortcuts.

## Related APIs

[Command Palette](command-palette.md)
