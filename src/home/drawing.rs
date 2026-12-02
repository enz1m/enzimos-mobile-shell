//! Canvas drawings for Home's widgets: the analog clock and progress rings

use super::*;

/// Analog clock face (enzUI: clean ticks, accent second hand)
pub struct AnalogClock {
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub face: Color,
    pub ink: Color,
    pub muted: Color,
    pub accent: Color,
    pub show_seconds: bool,
}

impl<Message> canvas::Program<Message> for AnalogClock {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let c = frame.center();
        let r = bounds.width.min(bounds.height) * 0.5 - 1.0;
        frame.fill(&Path::circle(c, r), self.face);
        for i in 0..60 {
            let a = i as f32 / 60.0 * std::f32::consts::TAU;
            let major = i % 5 == 0;
            let (r0, r1) = if major { (r * 0.80, r * 0.92) } else { (r * 0.87, r * 0.92) };
            let p0 = Point::new(c.x + a.sin() * r0, c.y - a.cos() * r0);
            let p1 = Point::new(c.x + a.sin() * r1, c.y - a.cos() * r1);
            frame.stroke(
                &Path::line(p0, p1),
                Stroke::default()
                    .with_width(if major { 2.2 } else { 1.0 })
                    .with_color(if major { self.ink } else { self.muted })
                    .with_line_cap(canvas::LineCap::Round),
            );
        }
        let hand = |frame: &mut canvas::Frame, frac: f32, len: f32, width: f32, color: Color| {
            let a = frac * std::f32::consts::TAU;
            let tail = Point::new(c.x - a.sin() * r * 0.10, c.y + a.cos() * r * 0.10);
            let tip = Point::new(c.x + a.sin() * len, c.y - a.cos() * len);
            frame.stroke(
                &Path::line(tail, tip),
                Stroke::default()
                    .with_width(width)
                    .with_color(color)
                    .with_line_cap(canvas::LineCap::Round),
            );
        };
        let m = self.minute as f32 + if self.show_seconds { self.second as f32 / 60.0 } else { 0.0 };
        let h = (self.hour % 12) as f32 + m / 60.0;
        hand(&mut frame, h / 12.0, r * 0.50, 4.2, self.ink);
        hand(&mut frame, m / 60.0, r * 0.74, 3.0, self.ink);
        if self.show_seconds {
            hand(&mut frame, self.second as f32 / 60.0, r * 0.82, 1.4, self.accent);
        }
        frame.fill(&Path::circle(c, 3.6), self.accent);
        vec![frame.into_geometry()]
    }
}

/// Circular progress ring (battery / CPU / RAM gauges)
pub struct Ring {
    pub value: f32,
    pub track: Color,
    pub fill: Color,
    pub width: f32,
}

impl<Message> canvas::Program<Message> for Ring {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let c = frame.center();
        let r = bounds.width.min(bounds.height) * 0.5 - self.width * 0.5 - 1.0;
        frame.stroke(
            &Path::circle(c, r),
            Stroke::default().with_width(self.width).with_color(self.track),
        );
        let v = self.value.clamp(0.0, 1.0);
        if v > 0.001 {
            let start = -std::f32::consts::FRAC_PI_2;
            let arc = Path::new(|b| {
                b.arc(canvas::path::Arc {
                    center: c,
                    radius: r,
                    start_angle: Radians(start),
                    end_angle: Radians(start + v * std::f32::consts::TAU),
                });
            });
            frame.stroke(
                &arc,
                Stroke::default()
                    .with_width(self.width)
                    .with_color(self.fill)
                    .with_line_cap(canvas::LineCap::Round),
            );
        }
        vec![frame.into_geometry()]
    }
}
