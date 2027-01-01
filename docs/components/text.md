# Text

Use TextContent for a static label, TextFieldContent::read_only_content for selectable prose, and RichContent for structured documents.

## Creating the content

```rust
use tekes_ui_controls::composition::*;
use tekes_ui_tokens::proposal::TextRole;
let label = TextContent::new("Status");
let paragraph = TextFieldContent::read_only_content("Article", "Selectable text", TextRole::UiBody);
```

## State and events

TextContent exposes text and role without adding editing selection. read_only_content uses a borderless content presentation with selection and copy. External text updates use the versioned TextSurface contract so selection and composition remain consistent.

## Composition and limitations

The host supplies text shaping and reading focus; a parent supplies document scrolling. Static labels normally do not take an editing focus stop. Generic multiline inputs default to `TextRole::MultilineBody` (`"multiline-body"`) in `v0.4.13`, distinct from explicit `TextRole::ComposerBody` (`"composer-body"`). Animated integer displays use TickingNumber.

## Arrival-based reveal (opt-in)

Static text disables arrival reveal by default. Streaming prose can opt in with a cloneable `tekes_ui_controls::TextRevealState` (`with_text_reveal` / `set_text_reveal` / `text_reveal`) on `TextContent` (including `with_label_layout` / `with_semantic_label`) and `TextFieldContent::read_only_content`. Call `state.set_baseline(existing_display_text)` when restoring history or remounting so existing text paints at 100% immediately. Normal arrivals fade `16% -> 100%` over `230ms` with a bounded intra-batch stagger (`10ms`/cluster, capped at `85ms`); Reduced Motion uses `60% -> 100%` over `80ms` with `0ms` stagger. See [Text Reveal Design](../design/text-reveal.md).

## Related APIs

[Ticking Number](ticking-number.md) · [Text Reveal Design](../design/text-reveal.md)
