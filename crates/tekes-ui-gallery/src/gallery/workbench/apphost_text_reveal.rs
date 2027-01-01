//! Real streaming `TextRevealState` demo mounted at the top of Gallery's Markdown playground.
//! Shows one primary live surface at a time (defaulting to `RichContent`) with a natural
//! 5–8s mixed Chinese/English answer, irregular batches, calm static chrome, and Replay.
use std::time::Duration;
use tekes_ui_controls::{
    ButtonTextRenderer, ButtonVariant, ExternalSelection, ExternalUndo, TextRevealState,
    composition::*, layout::MeasuredChild,
};
use tekes_ui_scene::{Rect, Size};
use tekes_ui_tokens::{Spacing, proposal};

pub(super) const PANEL: ComponentId = ComponentId(96060);
pub(super) const DEMO: ComponentId = ComponentId(96061);
const HEADING: ComponentId = ComponentId(96062);
const CAPTION: ComponentId = ComponentId(96063);
const ACTIONS_ROW: ComponentId = ComponentId(96064);
const REPLAY: ComponentId = ComponentId(96065);
const STEP: ComponentId = ComponentId(96066);
const MODES_ROW: ComponentId = ComponentId(96067);
const MODE_RICH: ComponentId = ComponentId(96068);
const MODE_READONLY: ComponentId = ComponentId(96069);
const MODE_PLAIN: ComponentId = ComponentId(96070);
const BODY: ComponentId = ComponentId(96071);

const IDX_MODES: usize = 3;
const IDX_BODY: usize = 4;

/// Reserves calm vertical space so Replay and streaming lines never bounce lower sections.
const MIN_BODY_HEIGHT: f32 = 320.0;
const RICH_IDENTITY: &str = "gallery-text-reveal-rich";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SurfaceMode {
    Rich,
    ReadOnly,
    Plain,
}

struct StreamBatch {
    markdown: &'static str,
    plain: &'static str,
    delay_ms: u64,
}

/// Natural ~5.5s streaming response (+ ~0.3s trailing fade) with irregular 5/10/20-char bursts,
/// closing `**bold**` + suffix across batch boundaries, inline code, Emoji, and a Rust snippet.
const BATCHES: &[StreamBatch] = &[
    StreamBatch {
        markdown: "**关于流式文本渐显**\n\n",
        plain: "关于流式文本渐显\n\n",
        delay_ms: 0,
    },
    StreamBatch {
        markdown: "我们把新到",
        plain: "我们把新到",
        delay_ms: 260,
    },
    StreamBatch {
        markdown: "达的字符立",
        plain: "达的字符立",
        delay_ms: 210,
    },
    StreamBatch {
        markdown: "刻放进完整排版里，再",
        plain: "刻放进完整排版里，再",
        delay_ms: 240,
    },
    StreamBatch {
        markdown: "用短暂的批内错峰把整批文字柔和地亮起来：\n",
        plain: "用短暂的批内错峰把整批文字柔和地亮起来：\n",
        delay_ms: 190,
    },
    StreamBatch {
        markdown: "\n- **首帧立刻",
        plain: "\n• 首帧立刻",
        delay_ms: 320,
    },
    StreamBatch {
        markdown: "可见**：不排队逐字",
        plain: "可见：不排队逐字",
        delay_ms: 220,
    },
    StreamBatch {
        markdown: "吐字，也不抖动行高和",
        plain: "吐字，也不抖动行高和",
        delay_ms: 230,
    },
    StreamBatch {
        markdown: "选区。\n",
        plain: "选区。\n",
        delay_ms: 180,
    },
    StreamBatch {
        markdown: "- **批内轻度错峰",
        plain: "• 批内轻度错峰",
        delay_ms: 300,
    },
    StreamBatch {
        markdown: "**：单簇 `230ms`，整批错峰封顶",
        plain: "：单簇 230ms，整批错峰封顶",
        delay_ms: 200,
    },
    StreamBatch {
        markdown: " `85ms`，所以 5、",
        plain: " 85ms，所以 5、",
        delay_ms: 250,
    },
    StreamBatch {
        markdown: "10、20 字的 `ba",
        plain: "10、20 字的 ba",
        delay_ms: 200,
    },
    StreamBatch {
        markdown: "tch` 都不会整块跳变",
        plain: "tch 都不会整块跳变",
        delay_ms: 210,
    },
    StreamBatch {
        markdown: "或积压。\n",
        plain: "或积压。\n",
        delay_ms: 190,
    },
    StreamBatch {
        markdown: "- **保留语义与排版",
        plain: "• 保留语义与排版",
        delay_ms: 310,
    },
    StreamBatch {
        markdown: "**：中英文、粗体、行内代码与表情 👩🏽‍💻 ",
        plain: "：中英文、粗体、行内代码与表情 👩🏽‍💻 ",
        delay_ms: 220,
    },
    StreamBatch {
        markdown: "都会保持原色和原坐标。\n",
        plain: "都会保持原色和原坐标。\n",
        delay_ms: 240,
    },
    StreamBatch {
        markdown: "\n```rust\nlet",
        plain: "\nlet",
        delay_ms: 340,
    },
    StreamBatch {
        markdown: " cfg = TextRevealState::config();\n",
        plain: " cfg = TextRevealState::config();\n",
        delay_ms: 180,
    },
    StreamBatch {
        markdown: "// 230ms fade, <=85ms stagger\n```\n",
        plain: "// 230ms fade, <=85ms stagger\n",
        delay_ms: 240,
    },
    StreamBatch {
        markdown: "\n全部送达并渐显收尾",
        plain: "\n全部送达并渐显收尾",
        delay_ms: 300,
    },
    StreamBatch {
        markdown: "后会自动",
        plain: "后会自动",
        delay_ms: 210,
    },
    StreamBatch {
        markdown: "停帧，零后台空转。",
        plain: "停帧，零后台空转。",
        delay_ms: 230,
    },
];

pub(super) fn section() -> Content {
    Content::new(
        PANEL,
        PanelContent::new(Content::new(DEMO, TextRevealDemo::new()))
            .expect("finite Gallery text reveal panel"),
    )
}

pub(super) fn handle_action(host: &mut ContentHost, target: ComponentId) -> bool {
    if !matches!(
        target,
        REPLAY | STEP | MODE_RICH | MODE_READONLY | MODE_PLAIN
    ) {
        return false;
    }
    if matches!(target, MODE_RICH | MODE_READONLY | MODE_PLAIN) {
        host.focus(None, false);
    }
    let Some(demo) = host
        .get_mut(DEMO)
        .and_then(|node| node.component_mut::<TextRevealDemo>())
    else {
        return false;
    };
    match target {
        REPLAY => demo.replay(),
        STEP => demo.step_once(),
        MODE_RICH => demo.set_mode(SurfaceMode::Rich),
        MODE_READONLY => demo.set_mode(SurfaceMode::ReadOnly),
        MODE_PLAIN => demo.set_mode(SurfaceMode::Plain),
        _ => unreachable!(),
    }
    true
}

fn static_caption() -> String {
    let cfg = TextRevealState::config();
    format!(
        "常规 {}ms · 批内错峰 ≤{}ms · 初显 {:.0}%（减弱动效 {}ms / {:.0}%）",
        cfg.duration.as_millis(),
        cfg.stagger_cap.as_millis(),
        cfg.initial_opacity * 100.0,
        cfg.reduced_duration.as_millis(),
        cfg.reduced_initial_opacity * 100.0,
    )
}

#[derive(Debug)]
struct TextRevealDemo {
    children: Vec<Content>,
    mode: SurfaceMode,
    reveal_state: TextRevealState,
    md_buf: String,
    plain_buf: String,
    rich_revision: u64,
    cursor: usize,
    playing: bool,
    elapsed: f32,
    last_time: Option<Duration>,
    active: bool,
    runnable: bool,
    arranged: bool,
}

impl TextRevealDemo {
    fn new() -> Self {
        let reveal_state = TextRevealState::new();
        let first = &BATCHES[0];
        let md_buf = first.markdown.to_owned();
        let plain_buf = first.plain.to_owned();
        let rich_revision = 1;
        let body = build_body(
            SurfaceMode::Rich,
            &reveal_state,
            &md_buf,
            &plain_buf,
            rich_revision,
        );

        let actions = Content::new(
            ACTIONS_ROW,
            StackContent::horizontal(
                Spacing::Regular.value(),
                vec![
                    Content::new(
                        REPLAY,
                        Button::new("重播").with_variant(ButtonVariant::Primary),
                    ),
                    Content::new(
                        STEP,
                        Button::new("下一批").with_variant(ButtonVariant::Secondary),
                    ),
                ],
            ),
        );
        let modes = Content::new(
            MODES_ROW,
            StackContent::horizontal(
                Spacing::Tight.value(),
                vec![
                    Content::new(
                        MODE_RICH,
                        Button::new("Markdown")
                            .with_variant(ButtonVariant::Quiet)
                            .with_selected(true),
                    ),
                    Content::new(
                        MODE_READONLY,
                        Button::new("只读正文").with_variant(ButtonVariant::Quiet),
                    ),
                    Content::new(
                        MODE_PLAIN,
                        Button::new("纯文本").with_variant(ButtonVariant::Quiet),
                    ),
                ],
            ),
        );

        let children = vec![
            Content::new(HEADING, TextContent::heading("流式文本渐显")),
            Content::new(CAPTION, TextContent::caption(static_caption())),
            actions,
            modes,
            body,
        ];
        Self {
            children,
            mode: SurfaceMode::Rich,
            reveal_state,
            md_buf,
            plain_buf,
            rich_revision,
            cursor: 1,
            playing: true,
            elapsed: 0.0,
            last_time: None,
            active: true,
            runnable: true,
            arranged: false,
        }
    }

    fn sync_mode_buttons(&mut self) {
        if let Some(modes) = self.children[IDX_MODES].component_mut::<StackContent>() {
            let children = modes.children_mut();
            for (btn, mode) in [
                (MODE_RICH, SurfaceMode::Rich),
                (MODE_READONLY, SurfaceMode::ReadOnly),
                (MODE_PLAIN, SurfaceMode::Plain),
            ] {
                if let Some(node) = children.iter_mut().find(|child| child.id() == btn)
                    && let Some(button) = node.component_mut::<Button>()
                {
                    button.set_selected(self.mode == mode);
                }
            }
        }
    }

    fn sync_body_in_place(&mut self) {
        match self.mode {
            SurfaceMode::Rich => {
                self.rich_revision += 1;
                let doc = RichDocument::from_styled_markdown(&self.md_buf);
                let rich = self.children[IDX_BODY]
                    .component_mut::<RichContent>()
                    .expect("rich body");
                let expected = rich.version();
                rich.update(&expected, self.rich_revision, doc)
                    .expect("monotonic gallery rich reveal update");
            }
            SurfaceMode::ReadOnly => {
                let _ = self.children[IDX_BODY]
                    .component_mut::<TextFieldContent>()
                    .expect("readonly body")
                    .replace_value(
                        self.plain_buf.clone(),
                        ExternalSelection::Preserve,
                        ExternalUndo::Reset,
                    );
            }
            SurfaceMode::Plain => {
                self.children[IDX_BODY]
                    .component_mut::<TextContent>()
                    .expect("plain body")
                    .set_text(self.plain_buf.clone());
            }
        }
    }

    fn reset_and_seed_first(&mut self) {
        self.reveal_state.reset();
        self.md_buf.clear();
        self.plain_buf.clear();
        self.cursor = 0;
        self.elapsed = 0.0;
        self.last_time = None;
        self.push_next_batch();
    }

    fn replay(&mut self) {
        self.playing = true;
        self.reset_and_seed_first();
    }

    fn step_once(&mut self) {
        self.playing = false;
        self.elapsed = 0.0;
        self.last_time = None;
        if self.cursor >= BATCHES.len() {
            self.reset_and_seed_first();
        } else {
            self.push_next_batch();
        }
    }

    fn set_mode(&mut self, mode: SurfaceMode) {
        if self.mode == mode {
            return;
        }
        self.mode = mode;
        self.sync_mode_buttons();
        self.reveal_state.reset();
        self.md_buf.clear();
        self.plain_buf.clear();
        self.md_buf.push_str(BATCHES[0].markdown);
        self.plain_buf.push_str(BATCHES[0].plain);
        self.cursor = 1;
        self.playing = true;
        self.elapsed = 0.0;
        self.last_time = None;
        self.rich_revision += 1;
        self.children[IDX_BODY] = build_body(
            self.mode,
            &self.reveal_state,
            &self.md_buf,
            &self.plain_buf,
            self.rich_revision,
        );
    }

    fn push_next_batch(&mut self) -> bool {
        let Some(batch) = BATCHES.get(self.cursor) else {
            self.playing = false;
            return false;
        };
        self.md_buf.push_str(batch.markdown);
        self.plain_buf.push_str(batch.plain);
        self.cursor += 1;
        if self.cursor >= BATCHES.len() {
            self.playing = false;
        }
        self.sync_body_in_place();
        true
    }

    fn advance(&mut self, text: &dyn ButtonTextRenderer) {
        if !self.playing || self.cursor >= BATCHES.len() || !self.active || !self.runnable {
            self.last_time = None;
            return;
        }
        let Some(clock) = text.motion_context() else {
            self.last_time = None;
            return;
        };
        let previous = self.last_time.replace(clock.now);
        if let Some(previous) = previous {
            self.elapsed += clock.now.saturating_sub(previous).as_secs_f32();
            while self.cursor < BATCHES.len() {
                let wait = BATCHES[self.cursor].delay_ms as f32 / 1000.0;
                if self.elapsed + 1e-4 < wait {
                    break;
                }
                self.elapsed = (self.elapsed - wait).max(0.0);
                self.push_next_batch();
            }
        }
    }

    fn gap_after(index: usize) -> f32 {
        match index {
            0 => Spacing::Tight.value(),
            IDX_MODES => Spacing::Loose.value(),
            IDX_BODY => 0.0,
            _ => Spacing::Regular.value(),
        }
    }
}

fn build_body(
    mode: SurfaceMode,
    reveal_state: &TextRevealState,
    md_buf: &str,
    plain_buf: &str,
    rich_revision: u64,
) -> Content {
    match mode {
        SurfaceMode::Rich => Content::new(
            BODY,
            RichContent::new(
                RICH_IDENTITY,
                rich_revision,
                RichDocument::from_styled_markdown(md_buf),
            )
            .expect("valid gallery text reveal rich doc")
            .with_text_reveal(reveal_state.clone()),
        ),
        SurfaceMode::ReadOnly => Content::new(
            BODY,
            TextFieldContent::read_only_content(
                "Streaming reveal read-only prose",
                plain_buf,
                proposal::TextRole::UiBody,
            )
            .with_text_reveal(reveal_state.clone()),
        ),
        SurfaceMode::Plain => Content::new(
            BODY,
            TextContent::new(plain_buf.to_owned()).with_text_reveal(reveal_state.clone()),
        ),
    }
}

impl Component for TextRevealDemo {
    fn has_stable_hooks(&self) -> bool {
        true
    }
    fn supports_prepared_lifecycle(&self) -> bool {
        true
    }
    fn host_reveal_passthrough(&self) -> bool {
        self.arranged
    }
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Recursive
    }
    fn rectangular_input_geometry(&self) -> bool {
        true
    }
    fn requires_text_services(&self) -> bool {
        true
    }
    fn children(&self) -> &[Content] {
        &self.children
    }
    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.children)
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.arranged = false;
        self.advance(text);
        let width = available.width.max(0.0);
        let child_limit = Size::new(width, f32::MAX);
        let mut y = 0.0_f32;
        for (i, child) in self.children.iter_mut().enumerate() {
            let h = child.measure(text, child_limit).size.height;
            let reserved = if i == IDX_BODY {
                h.max(MIN_BODY_HEIGHT)
            } else {
                h
            };
            y += reserved + Self::gap_after(i);
        }
        MeasuredChild::new(Size::new(width, y))
    }
    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        self.arranged = true;
        // The first measure precedes publication of presentation_runnable.
        // Bootstrap from the actual viewport on arrange, including after a
        // scroll back on screen. Once input ends only paint needs to animate.
        if self.playing
            && self.active
            && frame.intersection(&clip).is_some_and(|r| !r.is_empty())
            && text.motion_context().is_some()
            && text.animation_frames_allowed()
        {
            text.request_animation_frame();
        }
        let width = frame.size.width.max(0.0);
        let child_limit = Size::new(width, f32::MAX);
        let mut y = frame.min_y();
        for (i, child) in self.children.iter_mut().enumerate() {
            let height = child.measure(text, child_limit).size.height;
            let child_frame = Rect::new(frame.min_x(), y, width, height);
            child.arrange(text, child_frame, clip);
            let reserved = if i == IDX_BODY {
                height.max(MIN_BODY_HEIGHT)
            } else {
                height
            };
            y += reserved + Self::gap_after(i);
        }
    }
    fn window_active_changed(&mut self, active: bool) {
        self.active = active;
        if !active {
            self.last_time = None;
        }
    }
    fn presentation_runnable_changed(&mut self, runnable: bool) {
        self.runnable = runnable;
        if !runnable {
            self.last_time = None;
        }
    }
    fn lifecycle(&mut self, _: Lifecycle) {
        self.last_time = None;
        self.arranged = false;
    }
    fn semantics(&self) -> ContentSemantics {
        ContentSemantics::new(ContentRole::Group, "Streaming Text Reveal demo")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gallery::text::TextEngine;
    use tekes_ui_scene::Scene;
    use tekes_ui_tokens::Theme;

    fn render_layers(host: &mut ContentHost, text: &mut TextEngine, width: f32) {
        let frame = Rect::new(0.0, 0.0, width, 1200.0);
        host.render_layers(
            &mut Scene::new(),
            &mut Scene::new(),
            text,
            frame,
            frame,
            Theme::LIGHT.into(),
        )
        .unwrap();
    }

    #[test]
    fn gallery_text_reveal_streams_via_render_layers_replays_switches_and_stops() {
        let mut host = ContentHost::new(section()).unwrap();
        let mut text = TextEngine::new();
        text.set_motion_enabled(true);
        host.set_window_active(true);

        text.begin_frame();
        text.set_motion_context(Duration::ZERO, false);
        render_layers(&mut host, &mut text, 320.0);
        assert!(text.motion_frame_requested());
        let demo_frame = host.get(DEMO).unwrap().frame();
        assert!(demo_frame.size.height >= MIN_BODY_HEIGHT && demo_frame.size.width <= 320.0);

        let mut ms = 0u64;
        let mut settled_at = None;
        for _ in 0..600 {
            ms += 16;
            text.begin_frame();
            text.set_motion_context(Duration::from_millis(ms), false);
            render_layers(&mut host, &mut text, 320.0);
            if !text.motion_frame_requested() {
                settled_at = Some(ms);
                break;
            }
        }
        let settled_ms = settled_at.expect("streaming demo failed to settle and stop frames");
        assert!(
            (5_000..=8_500).contains(&settled_ms),
            "expected 5-8s natural reading stream, settled at {settled_ms}ms"
        );
        let demo = host
            .get(DEMO)
            .unwrap()
            .component::<TextRevealDemo>()
            .unwrap();
        assert_eq!(demo.cursor, BATCHES.len());
        assert!(!demo.reveal_state.is_animating());

        // Step restarts cleanly at batch 1 in paused mode; Replay advances past batch 0 via render_layers.
        assert!(handle_action(&mut host, STEP));
        text.begin_frame();
        text.set_motion_context(Duration::from_millis(ms + 16), false);
        render_layers(&mut host, &mut text, 320.0);
        assert_eq!(
            host.get(DEMO)
                .unwrap()
                .component::<TextRevealDemo>()
                .unwrap()
                .cursor,
            1
        );

        assert!(handle_action(&mut host, REPLAY));
        let replay_start = ms + 32;
        for step in 0..30 {
            text.begin_frame();
            text.set_motion_context(Duration::from_millis(replay_start + step * 16), false);
            render_layers(&mut host, &mut text, 320.0);
        }
        assert!(
            host.get(DEMO)
                .unwrap()
                .component::<TextRevealDemo>()
                .unwrap()
                .cursor
                > 1,
            "Replay stalled on batch 0 under render_layers"
        );

        // Switching surfaces replaces the single visible hero control cleanly.
        assert!(handle_action(&mut host, MODE_READONLY));
        text.begin_frame();
        text.set_motion_context(Duration::from_millis(replay_start + 500), false);
        render_layers(&mut host, &mut text, 320.0);
        assert!(
            host.get(DEMO)
                .unwrap()
                .component::<TextRevealDemo>()
                .unwrap()
                .mode
                == SurfaceMode::ReadOnly
        );
        assert!(handle_action(&mut host, MODE_PLAIN));
        text.begin_frame();
        text.set_motion_context(Duration::from_millis(replay_start + 516), false);
        render_layers(&mut host, &mut text, 320.0);
        assert!(
            host.get(DEMO)
                .unwrap()
                .component::<TextRevealDemo>()
                .unwrap()
                .mode
                == SurfaceMode::Plain
        );
    }
}
