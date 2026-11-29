//! Sizing by the widest of several: `widest` draws one element at the width
//! of the widest of some others that are measured but never drawn. A
//! dropdown field is as wide as its longest option whichever is picked, and
//! a popover's rows as wide as its longest label.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Size, Theme, Vector};

pub struct Widest<'a, M> {
    shown: Element<'a, M>,
    measured: Vec<Element<'a, M>>,
    fill: bool,
}

/// `shown`, laid out at the width of the widest of `measured` (or of the
/// space it must at least fill).
pub fn widest<'a, M: 'a>(shown: impl Into<Element<'a, M>>, measured: Vec<Element<'a, M>>) -> Widest<'a, M> {
    Widest {
        shown: shown.into(),
        measured,
        fill: false,
    }
}

impl<M> Widest<'_, M> {
    /// Take all the width there is instead (a field under its label).
    pub fn fill(mut self, fill: bool) -> Self {
        self.fill = fill;
        self
    }
}

impl<M> Widget<M, Theme, iced::Renderer> for Widest<'_, M> {
    fn children(&self) -> Vec<Tree> {
        std::iter::once(&self.shown)
            .chain(&self.measured)
            .map(Tree::new)
            .collect()
    }

    fn diff(&self, tree: &mut Tree) {
        let all: Vec<&Element<'_, M>> = std::iter::once(&self.shown).chain(&self.measured).collect();
        tree.diff_children(&all);
    }

    fn size(&self) -> Size<Length> {
        let width = if self.fill { Length::Fill } else { Length::Shrink };
        Size::new(width, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        let (first, rest) = tree.children.split_at_mut(1);
        let loose = layout::Limits::new(Size::ZERO, limits.max());
        let least = if self.fill {
            limits.max().width
        } else {
            limits.min().width
        };
        let width = self
            .measured
            .iter_mut()
            .zip(rest)
            .map(|(m, t)| m.as_widget_mut().layout(t, renderer, &loose).size().width)
            .fold(least, f32::max)
            .min(limits.max().width);
        let exact = layout::Limits::new(Size::new(width, 0.0), Size::new(width, limits.max().height));
        self.shown.as_widget_mut().layout(&mut first[0], renderer, &exact)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.shown
            .as_widget()
            .draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        self.shown.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.shown
            .as_widget()
            .mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.shown
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, iced::Renderer>> {
        self.shown
            .as_widget_mut()
            .overlay(&mut tree.children[0], layout, renderer, viewport, translation)
    }
}

impl<'a, M: 'a> From<Widest<'a, M>> for Element<'a, M> {
    fn from(widest: Widest<'a, M>) -> Self {
        Element::new(widest)
    }
}
