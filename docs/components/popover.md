# Popover

Use PopoverContent to present interactive content anchored within the same ContentHost.

## Creating the content

```rust
use tekes_ui_controls::composition::*;
let popover = PopoverContent::new("Preferences",
    Content::new(ComponentId(2), TextFieldContent::new("Name", "")));
// After mounting both the popover and its anchor:
// let session = host.show_popover(popover_id, anchor_id)?;
// host.close_popover(session);
```

## State and events

show_popover(owner, anchor) returns a PopoverSession; use that session to close the matching presentation. is_open reports logical state, while is_presented includes exit presentation. current_session and layout read state; take_closed consumes closure records. set_dismiss_visible and set_enabled configure interaction.

## Composition and limitations

Host owns anchor identity, focus scope, restoration and dismissal. The body retains its text services and actions. A popover is not another window or host. HoverPreviewContent has a separate passive-preview contract; clear_presentation is cleanup, not saving.

## Anchoring a non-modal surface

Use `FloatingSurface` for suggestions that leave text input and IME ownership with an editor. Arrange the main subtree first. Resolve `main.anchor_frame(id)` on each layout, then call `FloatingSurface::arrange_above(panel, text, anchor, viewport)` on the mounted surface. Pass the visible container bounds as the viewport. Hide the panel when the anchor is absent.

The surface follows the anchor's leading edge and width, subject to its maximum width and viewport margins. `space-popup-anchor-gap` is the shared menu and surface spacing (2 pt). An anchor flush with the top opens below. Put long results in a flexible [scroll viewport](scroll-area.md) so they can shrink independently of the search field.

## Related APIs

[Dialog](dialog.md)
