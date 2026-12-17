//! Caller-owned outcome composition. Progress is measurement, never proof of success.
//! Reuses existing passive controls; this is a consumer fixture, not a Kit protocol.
use std::{cell::Cell, rc::Rc};
use tekes_ui_controls::{
    ButtonTextRenderer, composition::*, extended::StatusBadge, layout::MeasuredChild,
};
use tekes_ui_scene::{Rect, Scene, Size};
use tekes_ui_tokens::Spacing;
pub const STATUS: ComponentId = ComponentId(9821);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ready,
    Loading,
    Failed,
    Succeeded,
    Unverified,
    Cancelled,
}
impl Outcome {
    pub const ALL: [Self; 6] = [
        Self::Ready,
        Self::Loading,
        Self::Failed,
        Self::Succeeded,
        Self::Unverified,
        Self::Cancelled,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Ready => "就绪 · Ready",
            Self::Loading => "处理中 · Loading",
            Self::Failed => "失败 · Failed",
            Self::Succeeded => "已验证成功 · Succeeded",
            Self::Unverified => "尚未验证 · Unverified",
            Self::Cancelled => "已取消 · Cancelled",
        }
    }
    pub fn badge(self) -> StatusBadge {
        match self {
            Self::Ready | Self::Unverified | Self::Cancelled => StatusBadge::Info,
            Self::Loading => StatusBadge::Running,
            Self::Failed => StatusBadge::Failed,
            Self::Succeeded => StatusBadge::Succeeded,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct State {
    outcome: Outcome,
    value: Option<f32>,
}
impl State {
    fn progress_label(self) -> String {
        self.value.map_or_else(
            || "进度未知 · Progress unknown".into(),
            |v| format!("进度 · Progress {:.0}%", v * 100.),
        )
    }
}
#[derive(Debug)]
struct Feedback {
    state: Rc<Cell<State>>,
    badge: StatusBadgeContent,
    progress_label: TextContent,
    progress: ProgressContent,
    skeleton: SkeletonContent,
}
impl Feedback {
    fn new(state: Rc<Cell<State>>) -> Result<Self, CompositionError> {
        let initial = state.get();
        let badge = StatusBadgeContent::new(initial.outcome.badge(), initial.outcome.label())?
            .with_presentation(StatusBadgePresentation::Capsule);
        let progress_label = TextContent::caption(initial.progress_label());
        let progress = ProgressContent::new("Progress", initial.value.unwrap_or(0.));
        let skeleton = SkeletonContent::default();
        Ok(Self {
            state,
            badge,
            progress_label,
            progress,
            skeleton,
        })
    }
    fn sync(&mut self) {
        let state = self.state.get();
        self.badge
            .update(
                state.outcome.badge(),
                state.outcome.label(),
                None,
                None,
                false,
            )
            .expect("valid Feedback outcome badge");
        self.progress_label.set_text(state.progress_label());
        self.progress.set_value(state.value.unwrap_or(0.));
        self.progress.set_indeterminate(state.value.is_none());
    }
}
impl Component for Feedback {
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        self.sync();
        let state = self.state.get();
        let gap = Spacing::Regular.value();
        let badge = self.badge.measure(text, available).size;
        let label = self.progress_label.measure(text, available).size;
        let bar = self.progress.measure(text, available).size;
        let skeleton_h = if state.outcome == Outcome::Loading && state.value.is_none() {
            let skel = self
                .skeleton
                .measure(text, Size::new(available.width * 0.65, available.height))
                .size;
            gap + skel.height
        } else {
            0.
        };
        MeasuredChild::new(Size::new(
            available.width,
            badge.height + gap + label.height + gap + bar.height + skeleton_h,
        ))
    }
    fn paint(
        &mut self,
        scene: &mut Scene,
        text: &mut dyn ButtonTextRenderer,
        frame: Rect,
        clip: Rect,
        theme: ContentTheme,
    ) {
        self.sync();
        let state = self.state.get();
        let gap = Spacing::Regular.value();
        let width = frame.size.width.max(0.);
        let badge_size = self.badge.measure(text, frame.size).size;
        let badge = Rect::new(
            frame.min_x(),
            frame.min_y(),
            badge_size.width.min(width),
            badge_size.height,
        );
        self.badge.paint(scene, text, badge, clip, theme);

        let label_size = self.progress_label.measure(text, frame.size).size;
        let label_frame = Rect::new(frame.min_x(), badge.max_y() + gap, width, label_size.height);
        if let Some(visible) = label_frame.intersection(&clip).filter(|r| !r.is_empty()) {
            scene.push_clip(visible);
            self.progress_label
                .paint(scene, text, label_frame, clip, theme);
            scene.pop_clip();
        }

        let bar_size = self
            .progress
            .measure(text, Size::new(width, frame.size.height))
            .size;
        let bar = Rect::new(
            frame.min_x(),
            label_frame.max_y() + gap,
            width,
            bar_size.height,
        );
        self.progress.paint(scene, text, bar, clip, theme);
        if state.outcome == Outcome::Loading && state.value.is_none() {
            // A separate caller-owned loading placeholder; its presence is not a progress value.
            let skel_size = self
                .skeleton
                .measure(text, Size::new(width * 0.65, frame.size.height))
                .size;
            self.skeleton.paint(
                scene,
                text,
                Rect::new(
                    bar.min_x(),
                    bar.max_y() + gap,
                    skel_size.width,
                    skel_size.height,
                ),
                clip,
                theme,
            );
        }
    }
    fn semantics(&self) -> ContentSemantics {
        let state = self.state.get();
        let mut s = ContentSemantics::new(ContentRole::Group, "结果与进度 · Outcome and progress");
        s.value = Some(format!(
            "{}；{}",
            state.outcome.label(),
            state.progress_label()
        ));
        s.invalid = state.outcome == Outcome::Failed;
        s.description = Some("进度与验证结果独立；未知进度不显示百分比".into());
        s
    }
}
#[derive(Debug)]
pub struct Scenario {
    pub host: ContentHost,
    state: Rc<Cell<State>>,
}
impl Scenario {
    pub fn new() -> Result<Self, CompositionError> {
        let state = Rc::new(Cell::new(State {
            outcome: Outcome::Unverified,
            value: None,
        }));
        let host = ContentHost::new(Content::new(STATUS, Feedback::new(state.clone())?))?;
        Ok(Self { host, state })
    }
    /// Caller publishes measured progress and independently determined outcome.
    /// Invalid measurements are rejected atomically; no result is derived from a percentage.
    pub fn set(&mut self, outcome: Outcome, value: Option<f32>) -> bool {
        if value.is_some_and(|v| !v.is_finite() || !(0.0..=1.0).contains(&v)) {
            return false;
        }
        let next = State { outcome, value };
        if self.state.get() == next {
            return false;
        }
        self.state.set(next);
        self.host.get_mut(STATUS);
        true
    }
    pub fn outcome(&self) -> Outcome {
        self.state.get().outcome
    }
    pub fn progress(&self) -> Option<f32> {
        self.state.get().value
    }
}
