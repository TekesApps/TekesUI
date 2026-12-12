# Progress

Use ProgressContent to display a known fraction or an explicitly indeterminate operation.

## Creating the content

```rust
use tekes_ui_controls::composition::ProgressContent;
let progress = ProgressContent::new("Transfer", 0.45)
    .with_description("Downloading document")
    .with_indeterminate(false);
```

## State and events

For known progress use a value from 0 to 1. `value()` reads it and `set_value` updates it. `is_indeterminate()` / `set_indeterminate()` represent unknown progress; do not interpret the retained scalar as zero percent. `layout()` reads prepared geometry.

## Composition and limitations

The parent supplies a finite bar region; add labels and result text as siblings. Progress has no focus, adjustment action or completion event. Indeterminate presentation is currently a static segment. The application determines success independently from the numeric fraction.

## Related APIs

[Status Badge](status-badge.md)
