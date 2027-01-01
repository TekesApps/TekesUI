# Toolbar

Use ToolbarContent and ToolbarGroup to organize controls in the Content tree. In AppHost, the toolbar belongs to its Container.

## Creating the content

```rust
use tekes_ui_controls::composition::*;
let bar = ToolbarContent::new(vec![Content::new(
    ComponentId(2),
    ToolbarGroup::new(ToolbarPlacement::PrimaryAction, vec![
        Content::new(ComponentId(3), Button::new("Save")),
    ]),
)]);
```

## State and events

ToolbarPlacement identifies roles such as Navigation, Status and PrimaryAction. set_radio and set_selected_id configure exclusive groups using real child IDs. Child actions use the normal host action queue. Keep status text as TextContent.

For compact read-only progress in a local container toolbar, use `LocalToolbarItem::progress_ring(id, fraction, tooltip)`. The item clamps finite fractions to `0..=1` (non-finite inputs normalize to `0`), draws a circular ring with tabular percentage text using `progress-track` and secondary label surface tokens, omits any button background fill, remains non-clickable and non-focusable, preserves hover tooltip and `ContentRole::ProgressIndicator` (`0..=100`) accessibility semantics, collapses to the ring alone when narrow, and degrades inside the overflow menu to a disabled read-only status entry.

Icon-only `LocalToolbarMenu` triggers (`title == ""` with an icon) preserve their tooltip, accessibility label, and readable overflow submenu title, trimming whitespace-only tooltips and falling back to `"Menu"`.

## Spacing and button insets

Plain toolbar text buttons and menu triggers (both editable menus and expandable read-only menus, as well as text actions in `ToolbarControl`) use `space-snug` (`6pt` at 1×, scaled by resolved `UiBody` typography) on the left and right edges, rather than the general non-toolbar button `space-relaxed` (`12pt`) inset. Inside `ToolbarGroupChrome::Plain`, adjacent control click frames remain separated by `space-tight` (`4pt` scaled), yielding a nominal `16pt` text-to-text gap (`6 + 4 + 6`) while keeping `28pt` scaled hit height.

Inter-group and cross-section gaps remain `space-regular` (`8pt` scaled), outer toolbar padding keeps toolbar metrics `inset` (or an explicit region inset), pure-icon toolbar slots retain square `box_size` (`28pt` scaled), `ToolbarGroupChrome::Capsule` keeps its dedicated segment insets (`8pt` inner / `10pt` outer) and `0pt` internal gap, toolbar tabs retain `TabStripContent` geometry, and explicit horizontal inset overrides and non-toolbar buttons retain their own insets.

## Composition and limitations

A group with visible = false retains its instance but contributes no measurement, spacing or width budget. Restoring visibility uses the normal layout. Toolbar does not register commands or permissions. The host owns window input and compact layout.

## Related APIs

[Button](button.md)
