//! Hit testing for the four typing rows. Project gap touches into the nearest
//! actual key before dispatch, so press, glide, lift and modifiers all agree.
use iced::advanced::layout;
use iced::advanced::mouse;
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::widget::{self, tree::Tree};
use iced::advanced::{Layout, Shell, Widget};
use iced::{Element, Event, Length, Rectangle, Size, Vector};
use iced::{Point, touch};

pub struct KeyGrid<'a, Message, Theme, Renderer> {
    content: Element<'a, Message, Theme, Renderer>,
}

pub fn grid<'a, Message, Theme, Renderer>(
    content: impl Into<Element<'a, Message, Theme, Renderer>>,
) -> KeyGrid<'a, Message, Theme, Renderer> {
    KeyGrid {
        content: content.into(),
    }
}

fn nearest(p: Point, keys: impl Iterator<Item = Rectangle>) -> Point {
    keys.filter(|b| b.width > 1. && b.height > 1.)
        .map(|b| {
            Point::new(
                p.x.clamp(b.x + 0.1, b.x + b.width - 0.1),
                p.y.clamp(b.y + 0.1, b.y + b.height - 0.1),
            )
        })
        .min_by(|a, b| p.distance(*a).total_cmp(&p.distance(*b)))
        .unwrap_or(p)
}

fn project(layout: Layout, tree: &Tree, p: Point) -> Point {
    let b = layout.bounds();
    if p.y < b.y - 3. || p.y >= b.y + b.height + 4. {
        return p;
    }
    let keys = layout.iter(&tree.children).flat_map(|(row, t)| {
        // A shorter second row sits inside an inset container.
        let (row, t) = if t.children.len() == 1 {
            row.iter(&t.children).next().unwrap()
        } else {
            (row, t)
        };
        row.children(&t.children).map(|key| key.bounds())
    });
    nearest(p, keys)
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for KeyGrid<'_, Message, Theme, Renderer>
where
    Renderer: renderer::Renderer,
{
    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn frame_interest(&self, tree: &Tree) -> bool {
        tree.children
            .first()
            .is_some_and(|c| c.has_frame_interest())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        layout::pass_through(tree, 0);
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
        self.content
            .as_widget_mut()
            .operate(tree, layout, viewport, renderer, operation);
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
        let (layout, tree) = layout.iter_mut(&mut tree.children).next().unwrap();
        let mut mapped = event.clone();
        let mut cursor = cursor;
        if let Event::Touch(
            touch::Event::FingerPressed { position, .. }
            | touch::Event::FingerMoved { position, .. }
            | touch::Event::FingerLifted { position, .. },
        ) = &mut mapped
            && cursor.position().is_some()
        {
            *position = project(layout, tree, *position);
            cursor = mouse::Cursor::Available(*position);
        }
        self.content
            .as_widget_mut()
            .update(tree, &mapped, layout, cursor, renderer, shell, viewport);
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
        self.content
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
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
        let (layout, tree) = layout.iter(&tree.children).next().unwrap();
        self.content
            .as_widget()
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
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
        self.content
            .as_widget_mut()
            .overlay(tree, layout, renderer, viewport, translation, window)
    }
}

impl<'a, Message, Theme, Renderer> From<KeyGrid<'a, Message, Theme, Renderer>>
    for Element<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: renderer::Renderer + 'a,
{
    fn from(r: KeyGrid<'a, Message, Theme, Renderer>) -> Self {
        Element::new(r)
    }
}

#[test]
fn gutters_edges_and_staggered_rows_have_a_key() {
    let keys = [
        Rectangle {
            x: 6.,
            y: 0.,
            width: 30.,
            height: 38.,
        },
        Rectangle {
            x: 40.,
            y: 0.,
            width: 30.,
            height: 38.,
        },
        Rectangle {
            x: 20.,
            y: 44.,
            width: 34.,
            height: 38.,
        },
    ];
    for x in 0..76 {
        for y in 0..83 {
            let p = nearest(Point::new(x as f32, y as f32), keys.into_iter());
            assert_eq!(keys.iter().filter(|k| k.contains(p)).count(), 1);
        }
    }
    for (x, y, i) in [(37., 20., 0), (39., 20., 1), (30., 42., 2)] {
        assert!(keys[i].contains(nearest(Point::new(x, y), keys.into_iter())));
    }
}
