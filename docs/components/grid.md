# Grid

Use GridContent for an ordered collection arranged in a fixed number of columns.

## Creating the content

```rust
use tekes_ui_controls::{composition::*, extended::Grid};
let grid = GridContent::new(
    Grid::new(2),
    vec![Content::new(ComponentId(2), TextContent::new("Cell"))],
);
```

## State and events

`Grid::new(columns)` or `set_columns` sets the column count; `set_gaps(gap_x, gap_y)` sets spacing (`GridContent::with_columns` constructs both in one call). Children retain their own state and events, and layout follows declaration order.

## Composition and limitations

Provide a parent viewport when rows exceed the available height. Grid does not supply cell selection, sorting or editing. Use DataTable for keyed rows and columns.

## Related APIs

[Data Table](data-table.md)
