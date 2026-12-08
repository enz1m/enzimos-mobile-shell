//! Thick pill slider (Pixel QS brightness / Android volume panel / iOS Control Center): one
//! rounded track with the fill growing from the start end; at 0 the track is empty (an icon at
//! the start then sits on the track: the caller picks its colour, `covers`).
//!
//! Touch: dragging moves the value *relative* to where the finger started (no jump on touch-down,
//! like iOS); a tap without a drag sets the value at the tapped spot.

use iced::advanced::layout;
use iced::advanced::mouse;
use iced::advanced::renderer;
use iced::advanced::widget::tree::{self, Tree};
use iced::advanced::{Layout, Shell, Widget};
use iced::border::Radius;
use iced::{touch, Border, Color, Element, Event, Length, Point, Rectangle, Size};

/// Drag distance before a press counts as a drag (not a tap)
const SLOP: f32 = 6.0;

pub struct PillSlider<'a, Message> {
    value: f32,
    on_change: Box<dyn Fn(f32) -> Message + 'a>,
    vertical: bool,
    width: Length,
    height: Length,
    track: Color,
    fill: Color,
    /// Inside a scrolling page: the slider only takes the finger once it moves sideways, a
    /// vertical drag stays a scroll (Android / iOS Settings)
    scroll_aware: bool,
}

pub fn pill_slider<'a, Message>(
    value: f32,
    on_change: impl Fn(f32) -> Message + 'a,
) -> PillSlider<'a, Message> {
    PillSlider {
        value: value.clamp(0.0, 1.0),
        on_change: Box::new(on_change),
        vertical: false,
        width: Length::Fill,
        height: Length::Fixed(52.0),
        track: Color::from_rgba(1.0, 1.0, 1.0, 0.12),
        fill: Color::WHITE,
        scroll_aware: false,
    }
}

impl<'a, Message> PillSlider<'a, Message> {
    /// Fill grows bottom → top
    pub fn vertical(mut self) -> Self {
        self.vertical = true;
        self
    }
    pub fn width(mut self, w: impl Into<Length>) -> Self {
        self.width = w.into();
        self
    }
    pub fn height(mut self, h: impl Into<Length>) -> Self {
        self.height = h.into();
        self
    }
    pub fn scroll_aware(mut self) -> Self {
        self.scroll_aware = true;
        self
    }
    pub fn colors(mut self, track: Color, fill: Color) -> Self {
        self.track = track;
        self.fill = fill;
        self
    }
}

#[derive(Default)]
struct State {
    /// (start position, value at the start, dragging past the slop)
    press: Option<(Point, f32, bool)>,
}

impl<'a, Message> PillSlider<'a, Message> {
    /// Track length and thickness
    fn span(&self, b: Rectangle) -> (f32, f32) {
        if self.vertical { (b.height, b.width) } else { (b.width, b.height) }
    }

    fn value_at(&self, b: Rectangle, p: Point) -> f32 {
        let (len, thick) = self.span(b);
        let _ = thick;
        let along = if self.vertical { b.y + b.height - p.y } else { p.x - b.x };
        (along / len.max(1.0)).clamp(0.0, 1.0)
    }
}

impl<'a, Message, Theme, Renderer> Widget<Message, Theme, Renderer> for PillSlider<'a, Message>
where
    Renderer: renderer::Renderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, self.height)
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) {
        tree.size = layout::atomic(limits, self.width, self.height);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        _renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        let b = layout.bounds();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                if let Some(p) = cursor.position_over(b) {
                    state.press = Some((p, self.value, false));
                    if !self.scroll_aware {
                        shell.capture_event();
                    }
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) | Event::Touch(touch::Event::FingerMoved { .. }) => {
                if let (Some((start, v0, dragging)), Some(p)) = (state.press.as_mut(), cursor.observe().position()) {
                    let d = if self.vertical { start.y - p.y } else { p.x - start.x };
                    let across = if self.vertical { p.x - start.x } else { p.y - start.y };
                    if self.scroll_aware && !*dragging && across.abs() >= SLOP && across.abs() > d.abs() {
                        // The page is being scrolled: let it have the finger
                        state.press = None;
                        return;
                    }
                    if !*dragging && d.abs() >= SLOP {
                        *dragging = true;
                    }
                    if self.scroll_aware && !*dragging {
                        return;
                    }
                    if *dragging {
                        let (len, _) = self.span(b);
                        let v = (*v0 + d / len.max(1.0)).clamp(0.0, 1.0);
                        if (v - self.value).abs() > f32::EPSILON {
                            self.value = v;
                            shell.publish((self.on_change)(v));
                        }
                    }
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. }) => {
                if let Some((start, _, dragging)) = state.press.take() {
                    if !dragging {
                        let v = self.value_at(b, start);
                        self.value = v;
                        shell.publish((self.on_change)(v));
                    }
                    shell.capture_event();
                }
            }
            Event::Touch(touch::Event::FingerLost { .. }) => {
                state.press = None;
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let b = layout.bounds();
        let (len, thick) = self.span(b);
        let r = thick / 2.0;
        renderer.fill_quad(
            renderer::Quad {
                bounds: b,
                border: Border { radius: r.into(), ..Default::default() },
                ..renderer::Quad::default()
            },
            self.track,
        );
        let fill_len = len * self.value;
        if fill_len < 0.5 {
            return;
        }
        // The moving end is nearly square, rounding into the track's end as it gets there; a short
        // fill keeps to the track's rounded start
        let end_r = (r - (len - fill_len)).clamp(6.0_f32.min(r), r).min(fill_len / 2.0);
        let r = r.min(fill_len / 2.0).max(end_r);
        let (rect, radius) = if self.vertical {
            (
                Rectangle { x: b.x, y: b.y + b.height - fill_len, width: b.width, height: fill_len },
                Radius { top_left: end_r, top_right: end_r, bottom_right: r, bottom_left: r },
            )
        } else {
            (
                Rectangle { x: b.x, y: b.y, width: fill_len, height: b.height },
                Radius { top_left: r, top_right: end_r, bottom_right: end_r, bottom_left: r },
            )
        };
        renderer.fill_quad(
            renderer::Quad {
                bounds: rect,
                border: Border { radius, ..Default::default() },
                ..renderer::Quad::default()
            },
            self.fill,
        );
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) { mouse::Interaction::Grab } else { mouse::Interaction::None }
    }
}

impl<'a, Message: 'a, Theme: 'a, Renderer> From<PillSlider<'a, Message>> for Element<'a, Message, Theme, Renderer>
where
    Renderer: renderer::Renderer + 'a,
{
    fn from(s: PillSlider<'a, Message>) -> Self {
        Element::new(s)
    }
}

/// Whether the fill reaches over an icon of the track's thickness at the start
pub fn covers(value: f32, len: f32, thick: f32) -> bool {
    len * value >= thick * 0.7
}
