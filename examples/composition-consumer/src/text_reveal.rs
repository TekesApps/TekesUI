//! Public consumer fixture for TekesUI #583 arrival-based text reveal.
//! Demonstrates both per-batch `RichContent` rebuilds (keeping one cloned
//! `TextRevealState`) and in-place `RichContent::update` alongside plain text.
use tekes_ui_controls::{TextRevealState, composition::*};
use tekes_ui_tokens::proposal;

pub const ROOT: ComponentId = ComponentId(26000);
pub const PLAIN: ComponentId = ComponentId(26001);
pub const READONLY: ComponentId = ComponentId(26002);
pub const RICH: ComponentId = ComponentId(26003);

pub fn build(
    plain_state: TextRevealState,
    readonly_state: TextRevealState,
    rich_state: TextRevealState,
    initial_markdown: &str,
) -> Result<ContentHost, CompositionError> {
    let doc = RichDocument::from_markdown(initial_markdown);
    ContentHost::new(Content::new(
        ROOT,
        StackContent::vertical(
            8.0,
            vec![
                Content::new(PLAIN, TextContent::new("").with_text_reveal(plain_state)),
                Content::new(
                    READONLY,
                    TextFieldContent::read_only_content("Summary", "", proposal::TextRole::UiBody)
                        .with_text_reveal(readonly_state),
                ),
                Content::new(
                    RICH,
                    RichContent::new("stream-message", 1, doc)
                        .unwrap()
                        .with_text_reveal(rich_state),
                ),
            ],
        ),
    ))
}

pub fn append_plain(host: &mut ContentHost, next_text: &str) {
    if let Some(node) = host
        .get_mut(PLAIN)
        .and_then(Content::component_mut::<TextContent>)
    {
        node.set_text(next_text);
    }
}

pub fn append_markdown(host: &mut ContentHost, markdown: &str) -> RichContentVersion {
    let rich = host
        .get_mut(RICH)
        .unwrap()
        .component_mut::<RichContent>()
        .unwrap();
    let expected = rich.version();
    rich.update(
        &expected,
        expected.revision() + 1,
        RichDocument::from_markdown(markdown),
    )
    .unwrap()
}

pub fn rebuild_markdown(
    rich_state: &TextRevealState,
    revision: u64,
    markdown: &str,
) -> RichContent {
    RichContent::new(
        "stream-message",
        revision,
        RichDocument::from_markdown(markdown),
    )
    .unwrap()
    .with_text_reveal(rich_state.clone())
}
