//! Fade: draws its content at an opacity, shifted down by `dy` px, laid out where it would be
//! without the shift. While not fully shown it takes no input, so a part fading out (or not yet
//! in) can't be touched: the lock screen's keypad never takes a tap on the glance page.

use iced::advanced::layout;
use iced::advanced::mouse;
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{self, tree::Tree};
use iced::advanced::{Layout, Shell, Widget};
use iced::{Element, Event, Length, Rectangle, Size, Vector};

pub struct Fade<'a, Message, Theme, Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
    alpha: f32,
    dy: f32,
}

/// `alpha` 0 = invisible (and not drawn), 1 = shown and interactive; `dy` moves the drawing only
pub fn fade<'a, Message, Theme, Renderer>(
    content: impl Into<Element<'a, Message, Theme, Renderer>>,
    alpha: f32,
    dy: f32,
) -> Fade<'a, Message, Theme, Renderer> {
    Fade { content: content.into(), alpha: alpha.clamp(0.0, 1.0), dy }
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer> for Fade<'_, Message, Theme, Renderer>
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
        self.content.as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits);
        tree.children[0].translation = Vector::ZERO;
        tree.size = tree.children[0].size;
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
        if self.alpha < 1.0 || self.dy != 0.0 {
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
        if self.alpha < 1.0 {
            return mouse::Interaction::None;
        }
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
        if self.alpha <= 0.0 {
            return;
        }
        let (child_layout, child_tree) = layout.iter(&tree.children).next().unwrap();
        if self.alpha >= 1.0 && self.dy == 0.0 {
            self.content.as_widget().draw(child_tree, renderer, theme, style, child_layout, cursor, viewport);
            return;
        }
        let shift = Vector::new(0.0, self.dy);
        let Some(clip) = (layout.bounds() + shift).intersection(viewport) else { return };
        renderer.with_layer_alpha(clip, self.alpha, |r| {
            r.with_translation(shift, |r| {
                let view = *viewport - shift;
                self.content.as_widget().draw(child_tree, r, theme, style, child_layout, mouse::Cursor::Unavailable, &view);
            });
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
        if self.alpha < 1.0 {
            return Vec::new();
        }
        let (layout, tree) = layout.iter_mut(&mut tree.children).next().unwrap();
        self.content.as_widget_mut().overlay(tree, layout, renderer, viewport, translation, window)
    }
}

impl<'a, Message, Theme, Renderer> From<Fade<'a, Message, Theme, Renderer>> for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: renderer::Renderer + 'a,
{
    fn from(f: Fade<'a, Message, Theme, Renderer>) -> Self {
        Element::new(f)
    }
}
