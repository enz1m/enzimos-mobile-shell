//! A number that turns under the finger, like one row of a time picker's wheel: a vertical drag
//! turns it, a flick runs on and comes to rest on a value, a tap is the caller's. The caller keeps
//! the value: it gives the labels before, at and after it, and gets the steps to add.

use iced::advanced::{layout, mouse, renderer, widget::tree::{self, Tree}, Layout, Shell, Widget};
use iced::time::{Duration, Instant};
use iced::{touch, Element, Event, Length, Point, Rectangle, Size, Vector};
use std::collections::VecDeque;

/// Finger travel before a press is a drag
const SLOP: f32 = 8.0;
/// Finger travel for one step
const PITCH: f32 = 36.0;
/// How far a flick runs on, in seconds of its speed
const RUN_ON: f32 = 0.26;
const MAX_RUN: f32 = 24.0;

pub struct NumberWheel<'a, Message, Theme, Renderer> {
    /// Before, at and after the value
    labels: [Element<'a, Message, Theme, Renderer>; 3],
    on_step: Box<dyn Fn(i32) -> Message + 'a>,
    on_tap: Option<Message>,
    still: bool,
    /// There is a value before / after this one
    room: [bool; 2],
}

pub fn number_wheel<'a, Message, Theme, Renderer>(
    labels: [Element<'a, Message, Theme, Renderer>; 3],
    on_step: impl Fn(i32) -> Message + 'a,
) -> NumberWheel<'a, Message, Theme, Renderer> {
    NumberWheel { labels, on_step: Box::new(on_step), on_tap: None, still: false, room: [true; 2] }
}

impl<Message, Theme, Renderer> NumberWheel<'_, Message, Theme, Renderer> {
    pub fn on_tap(mut self, message: Message) -> Self {
        self.on_tap = Some(message);
        self
    }

    /// Whether there is a value before and after this one
    pub fn room(mut self, before: bool, after: bool) -> Self {
        self.room = [before, after];
        self
    }

    /// Reduced motion: no run-on, it rests at once
    pub fn still(mut self, still: bool) -> Self {
        self.still = still;
        self
    }
}

/// Where the wheel is between two values, in steps: `offset` from the shown value (within half a
/// step), so a full turn hands whole steps to the caller and keeps the rest.
#[derive(Default)]
struct Wheel {
    offset: f32,
    run: Option<Run>,
}

struct Run {
    start: Instant,
    length: Duration,
    /// Relative to the value shown when it began
    from: f32,
    to: f32,
    handed: i32,
}

impl Wheel {
    fn turn(&mut self, steps: f32) -> i32 {
        let at = self.offset + steps;
        let whole = at.round();
        self.offset = at - whole;
        whole as i32
    }

    fn release(&mut self, speed: f32, now: Instant) {
        let to = (self.offset + (speed * RUN_ON).clamp(-MAX_RUN, MAX_RUN)).round();
        let far = (to - self.offset).abs();
        if far < 0.001 {
            self.offset = 0.0;
            return;
        }
        let length = Duration::from_secs_f32(0.16 + 0.09 * far.min(12.0));
        self.run = Some(Run { start: now, length, from: self.offset, to, handed: 0 });
    }

    /// At the first or last value it stops instead of turning on
    fn hold_at_end(&mut self, steps: i32, room: [bool; 2]) -> i32 {
        let past = steps as f32 + self.offset;
        if (past < 0.0 && !room[0]) || (past > 0.0 && !room[1]) {
            self.offset = 0.0;
            self.run = None;
            return 0;
        }
        steps
    }

    /// Steps passed since the last frame
    fn frame(&mut self, now: Instant) -> i32 {
        let Some(run) = &mut self.run else { return 0 };
        let t = (now.saturating_duration_since(run.start).as_secs_f32() / run.length.as_secs_f32()).min(1.0);
        let at = run.from + (run.to - run.from) * (1.0 - (1.0 - t).powi(3));
        let whole = at.round() as i32;
        let steps = whole - run.handed;
        run.handed = whole;
        self.offset = at - whole as f32;
        if t >= 1.0 {
            self.run = None;
            self.offset = 0.0;
        }
        steps
    }
}

struct Press {
    from: Point,
    last: f32,
    dragging: bool,
    /// It stopped a turning wheel: no tap
    caught: bool,
    samples: VecDeque<(Instant, f32)>,
}

#[derive(Default)]
struct State {
    wheel: Wheel,
    press: Option<Press>,
}

fn speed(samples: &VecDeque<(Instant, f32)>, now: Instant) -> f32 {
    let (Some((t0, y0)), Some((t1, y1))) = (samples.front(), samples.back()) else { return 0.0 };
    let dt = t1.saturating_duration_since(*t0).as_secs_f32();
    // (a finger that rested before lifting leaves no speed)
    if dt < 0.008 || now.saturating_duration_since(*t1) > Duration::from_millis(60) { 0.0 } else { (y0 - y1) / dt / PITCH }
}

impl<Message: Clone, Theme, Renderer: renderer::Renderer> Widget<Message, Theme, Renderer>
    for NumberWheel<'_, Message, Theme, Renderer>
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(&mut self.labels);
    }

    fn size(&self) -> Size<Length> {
        self.labels[1].as_widget().size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        for (label, child) in self.labels.iter_mut().zip(&mut tree.children) {
            label.as_widget_mut().layout(child, renderer, limits);
            child.translation = Vector::ZERO;
        }
        tree.size = tree.children[1].size;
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
        let State { wheel, press } = tree.state.downcast_mut::<State>();
        let now = Instant::now();
        match event {
            Event::Window(iced::window::Event::RedrawRequested(at)) => {
                let steps = wheel.frame(*at);
                let steps = wheel.hold_at_end(steps, self.room);
                if steps != 0 {
                    shell.publish((self.on_step)(steps));
                }
                if wheel.run.is_some() {
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) | Event::Touch(touch::Event::FingerPressed { .. }) => {
                if let Some(at) = cursor.position_over(layout.bounds()) {
                    let caught = wheel.run.take().is_some();
                    *press = Some(Press { from: at, last: at.y, dragging: false, caught, samples: VecDeque::from([(now, at.y)]) });
                    shell.capture_event();
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) | Event::Touch(touch::Event::FingerMoved { .. }) => {
                let (Some(p), Some(at)) = (press.as_mut(), cursor.observe().position()) else { return };
                if !p.dragging {
                    let (dx, dy) = ((at.x - p.from.x).abs(), (at.y - p.from.y).abs());
                    if dx.max(dy) >= SLOP {
                        p.dragging = true;
                        p.last = at.y;
                    }
                }
                if p.dragging {
                    p.samples.push_back((now, at.y));
                    while p.samples.len() > 2 && now.saturating_duration_since(p.samples[0].0) > Duration::from_millis(80) {
                        p.samples.pop_front();
                    }
                    let steps = wheel.turn((p.last - at.y) / PITCH);
                    let steps = wheel.hold_at_end(steps, self.room);
                    p.last = at.y;
                    if steps != 0 {
                        shell.publish((self.on_step)(steps));
                    }
                    shell.request_redraw();
                }
                // the page doesn't scroll under a finger on the number
                shell.keep_touch();
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) | Event::Touch(touch::Event::FingerLifted { .. }) => {
                let Some(p) = press.take() else { return };
                if p.dragging || p.caught {
                    wheel.release(if p.dragging && !self.still { speed(&p.samples, now) } else { 0.0 }, now);
                    if self.still {
                        wheel.run = None;
                        wheel.offset = 0.0;
                    }
                    shell.request_redraw();
                } else if let Some(tap) = &self.on_tap {
                    shell.publish(tap.clone());
                }
                shell.capture_event();
            }
            Event::Touch(touch::Event::FingerLost { .. }) => {
                if press.take().is_some() {
                    wheel.release(0.0, now);
                    shell.request_redraw();
                }
            }
            _ => {}
        }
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
        let offset = tree.state.downcast_ref::<State>().wheel.offset;
        let children = layout.iter(&tree.children).zip(&self.labels).zip([-1.0_f32, 0.0, 1.0]);
        for (((child_layout, child), label), place) in children {
            let away = place - offset;
            if away.abs() >= 1.0 {
                continue;
            }
            renderer.with_layer_alpha(clip, 1.0 - 0.7 * away.abs(), |r| {
                r.with_translation(Vector::new(0.0, (away * bounds.height).round()), |r| {
                    label.as_widget().draw(child, r, theme, style, child_layout, cursor, &bounds.expand(bounds.height));
                });
            });
        }
    }

    fn mouse_interaction(&self, _tree: &Tree, layout: Layout, cursor: mouse::Cursor, _viewport: &Rectangle, _renderer: &Renderer) -> mouse::Interaction {
        if cursor.is_over(layout.bounds()) { mouse::Interaction::Grab } else { mouse::Interaction::None }
    }
}

impl<'a, Message, Theme, Renderer> From<NumberWheel<'a, Message, Theme, Renderer>> for Element<'a, Message, Theme, Renderer>
where
    Message: Clone + 'a,
    Theme: 'a,
    Renderer: renderer::Renderer + 'a,
{
    fn from(wheel: NumberWheel<'a, Message, Theme, Renderer>) -> Self {
        Element::new(wheel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_hands_out_whole_steps_and_comes_back() {
        let mut w = Wheel::default();
        let steps: i32 = (0..30).map(|_| w.turn(0.1)).sum();
        assert_eq!(steps, 3);
        let back: i32 = (0..30).map(|_| w.turn(-0.1)).sum();
        assert_eq!(back, -3);
        assert!(w.offset.abs() < 0.01);
    }

    #[test]
    fn a_flick_runs_on_and_rests_on_a_value() {
        let start = Instant::now();
        let mut w = Wheel { offset: 0.3, run: None };
        w.release(20.0, start);
        let mut steps = 0;
        for ms in (0..2000).step_by(8) {
            steps += w.frame(start + Duration::from_millis(ms));
        }
        assert_eq!(steps, 6); // 0.3 + 20 × 0.26, rounded
        assert!(w.run.is_none() && w.offset == 0.0);
        // let go without speed: back to the value nearest
        w.offset = -0.4;
        w.release(0.0, start);
        assert_eq!(w.frame(start + Duration::from_secs(1)), 0);
        assert_eq!(w.offset, 0.0);
    }

    #[test]
    fn a_finger_that_rests_leaves_no_speed() {
        let t = Instant::now();
        let s = VecDeque::from([(t, 100.0), (t + Duration::from_millis(40), 28.0)]);
        assert!(speed(&s, t + Duration::from_millis(45)) > 40.0);
        assert_eq!(speed(&s, t + Duration::from_millis(200)), 0.0);
    }
}
