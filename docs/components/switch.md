# Switch

Use SwitchContent for an on/off setting. The application decides whether changes are saved immediately.

## Creating the content

```rust
use tekes_ui_controls::composition::SwitchContent;
let toggle = SwitchContent::new("Notifications", false);
```

## State and events

`is_checked()` and `set_checked()` read and update the value. `is_disabled()`, `set_disabled()` and `with_disabled` control availability. `label()` and `set_label()` provide a name.

With action collection enabled, a successful pointer, Space or accessibility toggle emits one `Activate`. Read `is_checked()` on the original switch in the action handler. A setter emits no activation. The action carries no captured value.

Use `with_mini(accent, thumb)` for a 36 × 16 pt track in a compact form. Supply the active tint and thumb color in encoded sRGB. The hit area retains a minimum height of 32 pt and includes any visible label. For a separate row label, give the switch an explicit accessible name. Regular switches keep their existing track size.

## Composition and limitations

The View owns focus, press and animation state. Do not add a second click handler that toggles again. Disabled does not mean off. Switch has no Mixed state; pending saves, failures and rollback belong to the application.

## Related APIs

[Checkbox](checkbox.md)
