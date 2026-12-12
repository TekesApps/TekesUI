# Field

Use Field metadata for an input label, required marker, help and error. TextFieldContent combines that metadata with an editor.

## Creating the content

```rust
use tekes_ui_controls::composition::TextFieldContent;
let mut field = TextFieldContent::new("Project name", "")
    .with_required(true)
    .with_help("Use a recognizable name.");
field.set_error(Some("A name is required.".into()));
```

## State and events

`field()` reads `Field` metadata (`label`, `help`, `error`, `required`), while `set_label`, `set_help`, `set_error` and `set_required` update it. `input()` and `surface()` read text, disabled/read-only state, composition and selection. Required does not automatically validate or prevent saving. `Field` itself emits no save action; use the input component action contract.

## Composition and limitations

Metadata takes layout height, including in Fill and Grow viewports. Keep errors outside the editable text area. The application owns cross-field validation and asynchronous errors. Visible field help and transient hover help serve different purposes.

## Related APIs

[Text Field](text-field.md)
