//! A popover: content floating under an anchor, drawn over the rest of the
//! panel instead of pushing it down. It opens above the anchor when there is
//! no room below, and scrolls when taller than the window allows.
//!
//! Two kinds: `popover` is opened and closed by the app (the checkbox
//! dropdown, ui::check_select, whose options stay open while ticked): a press
//! outside it or Escape sends `on_close`. `menu` keeps its own open state (the
//! dropdown, ui::select): a click on the anchor opens it, a pick, a press
//! outside or Escape closes it.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, mouse, overlay, renderer};
use iced::keyboard::{self, key};
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, Vector};

/// Room between the anchor and the popup.
const GAP: f32 = 4.0;

pub struct Popover<'a, M> {
    anchor: Element<'a, M>,
    popup: Option<Element<'a, M>>,
    /// Sent to close it; None when it keeps its own open state (`menu`).
    on_close: Option<M>,
}

/// Whether a `menu` is open.
#[derive(Default)]
struct State {
    open: bool,
}

/// `anchor` with `popup` floating under it while it is Some.
pub fn popover<'a, M: Clone + 'a>(
    anchor: impl Into<Element<'a, M>>,
    popup: Option<Element<'a, M>>,
    on_close: M,
) -> Popover<'a, M> {
    Popover {
        anchor: anchor.into(),
        popup,
        on_close: Some(on_close),
    }
}

/// `anchor` that opens `popup` under it when clicked; a pick closes it.
pub fn menu<'a, M: Clone + 'a>(anchor: impl Into<Element<'a, M>>, popup: Element<'a, M>) -> Popover<'a, M> {
    Popover {
        anchor: anchor.into(),
        popup: Some(popup),
        on_close: None,
    }
}

impl<M> Popover<'_, M> {
    fn shown(&self, tree: &Tree) -> bool {
        match self.on_close {
            Some(_) => self.popup.is_some(),
            None => tree.state.downcast_ref::<State>().open,
        }
    }
}

impl<M: Clone> Widget<M, Theme, iced::Renderer> for Popover<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        let mut children = vec![Tree::new(&self.anchor)];
        children.extend(self.popup.as_ref().map(Tree::new));
        children
    }

    fn diff(&self, tree: &mut Tree) {
        match &self.popup {
            Some(popup) => tree.diff_children(&[&self.anchor, popup]),
            None => tree.diff_children(&[&self.anchor]),
        }
    }

    fn size(&self) -> Size<Length> {
        self.anchor.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        self.anchor
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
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
        self.anchor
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
        // A menu opens and closes itself on a click on the anchor, which
        // then never sees the press.
        if self.on_close.is_none()
            && let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event
            && cursor.is_over(layout.bounds())
        {
            let state = tree.state.downcast_mut::<State>();
            state.open = !state.open;
            shell.invalidate_layout();
            shell.request_redraw();
            shell.capture_event();
            return;
        }
        self.anchor.as_widget_mut().update(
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
        self.anchor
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
        self.anchor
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
        let shown = self.shown(tree);
        let Tree { state, children, .. } = tree;
        let mut children = children.iter_mut();
        let anchor_tree = children.next()?;
        let inner = self
            .anchor
            .as_widget_mut()
            .overlay(anchor_tree, layout, renderer, viewport, translation);
        let close = match &self.on_close {
            Some(message) => Close::Send(message.clone()),
            None => Close::Flag(&mut state.downcast_mut::<State>().open),
        };
        let popup = match (shown, self.popup.as_mut(), children.next()) {
            (true, Some(content), Some(tree)) => Some(overlay::Element::new(Box::new(Popup {
                content,
                tree,
                anchor: layout.bounds() + translation,
                close,
            }))),
            _ => None,
        };
        let all: Vec<_> = inner.into_iter().chain(popup).collect();
        (!all.is_empty()).then(|| overlay::Group::with_children(all).overlay())
    }
}

impl<'a, M: Clone + 'a> From<Popover<'a, M>> for Element<'a, M> {
    fn from(popover: Popover<'a, M>) -> Self {
        Element::new(popover)
    }
}

/// How the popup closes: a message to the app, or its own flag.
enum Close<'b, M> {
    Send(M),
    Flag(&'b mut bool),
}

/// The floating part, laid out in window coordinates.
struct Popup<'a, 'b, M> {
    content: &'b mut Element<'a, M>,
    tree: &'b mut Tree,
    /// Where the anchor is on screen.
    anchor: Rectangle,
    close: Close<'b, M>,
}

impl<M: Clone> Popup<'_, '_, M> {
    fn close(&mut self, shell: &mut Shell<'_, M>) {
        match &mut self.close {
            Close::Send(message) => shell.publish(message.clone()),
            Close::Flag(open) => {
                **open = false;
                shell.invalidate_layout();
                shell.request_redraw();
            }
        }
    }
}

impl<M: Clone> overlay::Overlay<M, Theme, iced::Renderer> for Popup<'_, '_, M> {
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        // At least as wide as the anchor, wider when its rows need it.
        let limits = layout::Limits::new(
            Size::new(self.anchor.width, 0.0),
            Size::new(self.anchor.width.max(bounds.width - self.anchor.x - GAP), bounds.height),
        );
        let node = self.content.as_widget_mut().layout(self.tree, renderer, &limits);
        let Size { width, height } = node.size();
        let below = self.anchor.y + self.anchor.height + GAP;
        // Below the anchor, or above it when it would leave the window.
        let y = if below + height <= bounds.height {
            below
        } else {
            (self.anchor.y - GAP - height).max(0.0)
        };
        let x = self.anchor.x.min(bounds.width - width).max(0.0);
        node.move_to(Point::new(x, y))
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.content
            .as_widget()
            .draw(self.tree, renderer, theme, style, layout, cursor, &layout.bounds());
    }

    fn operate(&mut self, layout: Layout<'_>, renderer: &iced::Renderer, operation: &mut dyn Operation) {
        self.content
            .as_widget_mut()
            .operate(self.tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
    ) {
        match event {
            // Outside both the popup and its anchor (which toggles it).
            Event::Mouse(mouse::Event::ButtonPressed(_))
                if !cursor.is_over(layout.bounds()) && !cursor.is_over(self.anchor) =>
            {
                self.close(shell);
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(key::Named::Escape),
                ..
            }) => {
                self.close(shell);
                shell.capture_event();
                return;
            }
            _ => {}
        }
        let quiet = shell.is_empty();
        self.content.as_widget_mut().update(
            self.tree,
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            &layout.bounds(),
        );
        // A menu closes once an option is picked.
        if matches!(self.close, Close::Flag(_)) && quiet && !shell.is_empty() {
            self.close(shell);
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content
            .as_widget()
            .mouse_interaction(self.tree, layout, cursor, &layout.bounds(), renderer)
    }
}
