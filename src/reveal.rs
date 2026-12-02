//! Reveal: shows the top `progress` share of its content's natural height, clipped and faded
//! in, so a list can grow open (notification stacks expanding, iOS / Pixel) without knowing
//! the content's height up front. Everything below it moves with the growing edge.

use iced::advanced::layout;
use iced::advanced::mouse;
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{self, tree::Tree};
use iced::advanced::{Layout, Shell, Widget};
use iced::{Element, Event, Length, Rectangle, Size, Vector};

pub struct Reveal<'a, Message, Theme, Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    progress: f32,
}

/// `progress` 0 = collapsed (no height), 1 = fully shown
pub fn reveal<'a, Message, Theme, Renderer>(
    content: impl Into<Element<'a, Message, Theme, Renderer>>,
    progress: f32,
) -> Reveal<'a, Message, Theme, Renderer> {
    Reveal { content: content.into(), progress: progress.clamp(0.0, 1.0) }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer> for Reveal<'_, Message, Theme, Renderer>
where
    Renderer: renderer::Renderer,
{
    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn frame_interest(&self, tree: &Tree) -> bool {
        tree.children.first().is_some_and(|c| c.has_frame_interest())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        let max = limits.max();
        // Natural height: the content may be as tall as it likes
        let inner = layout::Limits::new(Size::ZERO, Size::new(max.width, f32::INFINITY)).width(Length::Fill);
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, &inner);
        tree.children[0].translation = Vector::ZERO;
        let child = tree.children[0].size;
        tree.size = Size::new(child.width, (child.height * self.progress).round());
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        let (layout, tree) = layout.iter_mut(&mut tree.children).next().unwrap();
        self.content.as_widget_mut().operate(tree, layout, viewport, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        // Nothing to touch while it is still opening / closing
        if self.progress < 1.0 {
            return;
        }
        let (layout, tree) = layout.iter_mut(&mut tree.children).next().unwrap();
        self.content.as_widget_mut().update(tree, event, layout, cursor, renderer, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let (layout, tree) = layout.iter(&tree.children).next().unwrap();
        self.content.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else { return };
        let (child_layout, child_tree) = layout.iter(&tree.children).next().unwrap();
        if self.progress >= 1.0 {
            self.content.as_widget().draw(child_tree, renderer, theme, style, child_layout, cursor, viewport);
            return;
        }
        // Fade in faster than it grows, so cards are readable while they slide into place
        let alpha = (self.progress * 1.6).min(1.0);
        renderer.with_layer_alpha(clip, alpha, |r| {
            self.content.as_widget().draw(child_tree, r, theme, style, child_layout, cursor, &clip);
        });
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, Message, Theme, Renderer>> {
        let (layout, tree) = layout.iter_mut(&mut tree.children).next().unwrap();
        self.content.as_widget_mut().overlay(tree, layout, renderer, viewport, translation, window)
    }
}

impl<'a, Message, Theme, Renderer> From<Reveal<'a, Message, Theme, Renderer>> for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: renderer::Renderer + 'a,
{
    fn from(r: Reveal<'a, Message, Theme, Renderer>) -> Self {
        Element::new(r)
    }
}
