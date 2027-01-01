//! A local pane can contribute its first child to unoccupied window chrome.
//! Both children stay under the same ContentHost for focus, IME and accessibility.
use tekes_ui_controls::{
    ButtonTextRenderer,
    composition::{
        Component, ComponentId, CompositionError, Content, ContentTheme, CurveSubtreeCapability,
        HostRevealVerticalClip,
    },
    layout::MeasuredChild,
};
use tekes_ui_scene::{Rect, Scene, Size};

/// A two-slot layout for [`crate::LocalContainer::window_header`]. Place this at
/// the root or directly inside a transparent, full-size container shell.
/// The first child fills the available title band, the second the usual padded
/// content frame. Outside the focus pane they stack in ordinary content.
#[derive(Debug)]
pub struct WindowHeaderContent {
    children: Vec<Content>,
    pub(crate) frames: Option<[Rect; 2]>,
    inline_height: f32,
}

impl WindowHeaderContent {
    pub(crate) fn trailing_padding(&self) -> f32 {
        self.children[0]
            .component::<tekes_ui_controls::composition::SurfaceContent>()
            .map_or(0., |surface| surface.padding().right)
    }

    pub fn new(header: Content, body: Content) -> Self {
        Self {
            children: vec![header, body],
            frames: None,
            inline_height: 0.,
        }
    }
}

impl Component for WindowHeaderContent {
    fn curve_subtree_capability(&self) -> CurveSubtreeCapability {
        CurveSubtreeCapability::Recursive
    }
    fn has_stable_hooks(&self) -> bool {
        true
    }
    fn supports_prepared_lifecycle(&self) -> bool {
        true
    }
    fn fixed_slots(&self) -> bool {
        true
    }
    fn ignores_pointer_actions(&self) -> bool {
        true
    }
    fn host_reveal_passthrough(&self) -> bool {
        true
    }
    fn host_reveal_child_vertical_clip(
        &self,
        child: ComponentId,
    ) -> Option<HostRevealVerticalClip> {
        // Each slot clips its children at the header/body seam in arrange.
        // Publish that same edge so reveal can project a scrolled descendant
        // without treating the whole title-to-body root as its viewport.
        let slot = self
            .children
            .iter()
            .find(|slot| slot.id() == child)?
            .frame();
        Some(HostRevealVerticalClip {
            top: slot.min_y(),
            bottom: slot.max_y(),
        })
    }
    fn children(&self) -> &[Content] {
        &self.children
    }
    fn children_mut(&mut self) -> Option<&mut Vec<Content>> {
        Some(&mut self.children)
    }
    fn validate(&self) -> Result<(), CompositionError> {
        if self.children.len() != 2 {
            return Err(CompositionError::InvalidSlotCount);
        }
        Ok(())
    }
    fn measure(&mut self, text: &mut dyn ButtonTextRenderer, available: Size) -> MeasuredChild {
        if let Some([header, body]) = self.frames {
            self.children[0].measure(text, header.size);
            self.children[1].measure(text, body.size);
            return MeasuredChild::new(available);
        }
        let header = self.children[0].measure(text, available).size;
        self.inline_height = header.height.min(available.height);
        let body = self.children[1]
            .measure(
                text,
                Size::new(available.width, available.height - self.inline_height),
            )
            .size;
        MeasuredChild::new(Size::new(
            header.width.max(body.width),
            self.inline_height + body.height,
        ))
    }
    fn arrange(&mut self, text: &mut dyn ButtonTextRenderer, frame: Rect, clip: Rect) {
        let frames = self.frames.unwrap_or_else(|| {
            let h = self.inline_height.min(frame.size.height);
            [
                Rect::new(frame.min_x(), frame.min_y(), frame.size.width, h),
                Rect::new(
                    frame.min_x(),
                    frame.min_y() + h,
                    frame.size.width,
                    frame.size.height - h,
                ),
            ]
        });
        for (child, slot) in self.children.iter_mut().zip(frames) {
            child.arrange(text, slot, slot.intersection(&clip).unwrap_or_default());
        }
    }
    fn paint(
        &mut self,
        _: &mut Scene,
        _: &mut dyn ButtonTextRenderer,
        _: Rect,
        _: Rect,
        _: ContentTheme,
    ) {
    }
}
