# Stack

Use StackContent to arrange actual Content children along one axis. It measures their natural sizes before allocation.

## Creating the content

```rust
use tekes_ui_controls::{composition::*, extended::{Axis, Stack}};
let stack = StackContent::new(
    Stack { axis: Axis::Vertical, gap: 8. },
    vec![Content::new(ComponentId(2), TextContent::new("Title"))],
);
```

## State and events

`axis()`/`set_axis()` and `gap()`/`set_gap()` choose direction and spacing (`StackContent::vertical` and `StackContent::horizontal` provide shorthand constructors). `flexible_child()`/`set_flexible_child()` assign remaining main-axis space to one child. `into_content_with_distribution` selects an explicit distribution. The lower-level `Stack::layout` uses a different equal-allocation policy.

## Composition and limitations

Child components retain their input, focus and actions. Stack has no business actions, general flex/shrink algorithm or implicit viewport. Use ScrollContent when content can exceed the available space.

## Related APIs

[Scroll Area](scroll-area.md)
