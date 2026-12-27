//! Positions are relative to the resting card. The host keeps the touch origin
//! fixed at finger down even as it moves the Wayland surface.
use super::*;

#[derive(Default)]
pub(crate) struct BannerMotion {
    pub expanded: bool,
    pub height: i32,
    pub offset: Vector,
    origin: Vector,
    axis: Option<bool>,
    samples: std::collections::VecDeque<(Instant, Vector)>,
    reveal: Option<(Instant, i32, i32)>,
    spring: Option<(Instant, Vector, Vector, Vector, bool)>,
    /// Out of sight until its window has laid the card out, then sliding in
    arriving: Option<Arrival>,
}

#[derive(Clone, Copy, PartialEq)]
enum Arrival {
    Waiting,
    /// The clock starts with the first frame, so none of the motion is spent before it
    Ready,
    Since(Instant),
}

const ARRIVE_SECS: f32 = 0.28;

/// A drag or flick up puts the banner away; one turned downward again keeps it.
fn leaves_upward(offset_y: f32, speed_y: f32) -> bool {
    speed_y <= -750. || (offset_y < -36. && speed_y < 150.)
}

impl PhoneShell {
    pub(crate) fn begin_banner(&mut self) {
        self.banner_drag = None;
        let height = if self.banner.height > 0 {
            self.banner.height
        } else {
            BANNER_H as i32
        };
        self.banner = BannerMotion {
            height,
            ..Default::default()
        };
        if !self.config.reduce_motion {
            self.banner.offset.y = -height as f32;
            self.banner.arriving = Some(if self.banner_window.is_some() { Arrival::Ready } else { Arrival::Waiting });
        }
        self.place_banner();
    }

    fn place_banner(&self) {
        let b = &self.banner;
        bridge::send_command(&BridgeCommand::BannerGeometry {
            x: b.offset.x.round() as i32,
            y: b.offset.y.round() as i32,
            height: b.height,
        });
    }

    fn settle_banner(&mut self, to: Vector, exit: bool) {
        let b = &mut self.banner;
        let velocity = velocity(&b.samples);
        b.samples.clear();
        if self.config.reduce_motion {
            b.offset = to;
            b.spring = None;
        } else {
            b.spring = Some((Instant::now(), b.offset, to, velocity, exit));
        }
    }

    pub(crate) fn banner_moving(&self) -> bool {
        self.banner.spring.is_some() || self.banner.reveal.is_some() || self.banner.arriving.is_some_and(|a| a != Arrival::Waiting)
    }

    pub(super) fn banner_input(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::BannerHeight(h) => {
                let height = (h + 10.)
                    .ceil()
                    .min(screen::h() - self.status_bar_h() - NAV_BAR_H)
                    as i32;
                let b = &mut self.banner;
                if b.arriving == Some(Arrival::Waiting) {
                    b.arriving = Some(Arrival::Ready);
                    b.offset.y = -height as f32;
                }
                if b.expanded && height > b.height && !self.config.reduce_motion {
                    b.reveal = Some((Instant::now(), b.height, height));
                } else {
                    b.reveal = None;
                    b.height = height;
                }
            }
            Message::BannerFrame => {
                if let Some((start, from, to)) = self.banner.reveal {
                    let t = (start.elapsed().as_secs_f32() / 0.19).min(1.);
                    self.banner.height =
                        to - ((to - from) as f32 * (1. - t).powi(3)).round() as i32;
                    if t >= 1. {
                        self.banner.reveal = None;
                    }
                }
                match self.banner.arriving {
                    Some(Arrival::Ready) => self.banner.arriving = Some(Arrival::Since(Instant::now())),
                    Some(Arrival::Since(start)) => {
                        let t = (start.elapsed().as_secs_f32() / ARRIVE_SECS).min(1.);
                        self.banner.offset.y = -(self.banner.height as f32) * (1. - t).powi(3);
                        if t >= 1. {
                            self.banner.offset.y = 0.;
                            self.banner.arriving = None;
                        }
                    }
                    _ => {}
                }
                let Some((start, from, to, velocity, exit)) = self.banner.spring else {
                    self.place_banner();
                    return Task::none();
                };
                let t = (start.elapsed().as_secs_f32() / 0.17).min(1.);
                // Hermite interpolation starts at the release velocity and stops at rest.
                let f = t * t * (3. - 2. * t);
                self.banner.offset =
                    from + (to - from) * f + velocity * (0.17 * t * (1. - t).powi(2));
                if t >= 1. {
                    self.banner.spring = None;
                    if exit {
                        return self.update(Message::DismissHeadsUp);
                    }
                }
            }
            Message::BannerDown(pos) => {
                self.banner.spring = None;
                self.banner.arriving = None;
                self.banner.origin = self.banner.offset;
                self.banner.axis = None;
                self.banner.samples.clear();
                self.banner
                    .samples
                    .push_back((Instant::now(), self.banner.offset));
                self.banner_drag = Some((pos, Some(Instant::now())));
            }
            Message::BannerDrag(pos) => {
                let Some((from, press)) = &mut self.banner_drag else {
                    return Task::none();
                };
                let delta = pos - *from;
                if self.banner.axis.is_none() && pos.distance(*from) < 8. {
                    return Task::none();
                }
                *press = None;
                let horizontal = *self
                    .banner
                    .axis
                    .get_or_insert(delta.x.abs() > delta.y.abs());
                // A very tall expanded message owns its vertical scroll.
                if !horizontal
                    && self.banner.expanded
                    && self.banner.height as f32
                        >= screen::h() - self.status_bar_h() - NAV_BAR_H - 1.
                {
                    return Task::none();
                }
                let b = &mut self.banner;
                b.offset = b.origin + delta;
                b.samples.push_back((Instant::now(), b.offset));
                while b.samples.len() > 2 && b.samples[0].0.elapsed().as_millis() > 90 {
                    b.samples.pop_front();
                }
            }
            Message::BannerCancel | Message::BannerUp => {
                let Some((_, tap)) = self.banner_drag.take() else {
                    return Task::none();
                };
                let v = self.banner.offset;
                let speed = velocity(&self.banner.samples);
                let sideways = self.banner.axis == Some(true);
                if matches!(message, Message::BannerCancel) {
                    self.settle_banner(Vector::ZERO, false);
                } else if tap.is_some() {
                    let open = self
                        .banner_key()
                        .and_then(|key| self.notif_open_message(&key));
                    let close = self.update(Message::DismissHeadsUp);
                    return Task::batch([close, open.map_or_else(Task::none, |m| self.update(m))]);
                } else if (sideways && (v.x.abs() >= screen::w() * 0.35 || speed.x.abs() >= 750.))
                    || (!sideways && leaves_upward(v.y, speed.y))
                {
                    if self.config.reduce_motion {
                        return self.update(Message::DismissHeadsUp);
                    }
                    let to = if !sideways {
                        Vector::new(v.x, -(self.banner.height as f32))
                    } else {
                        let dir = if speed.x.abs() >= 750. { speed.x } else { v.x };
                        Vector::new(dir.signum() * screen::w(), v.y)
                    };
                    self.settle_banner(to, true);
                } else {
                    if !sideways && v.y >= 44. {
                        self.banner.expanded = true;
                    }
                    self.settle_banner(Vector::ZERO, false);
                }
            }
            _ => return Task::none(),
        }
        self.place_banner();
        Task::none()
    }
}

fn velocity(samples: &std::collections::VecDeque<(Instant, Vector)>) -> Vector {
    let (Some((start, a)), Some((end, b))) = (samples.front(), samples.back()) else {
        return Vector::ZERO;
    };
    let dt = end.duration_since(*start).as_secs_f32();
    if dt < 0.008 || end.elapsed().as_millis() > 65 {
        return Vector::ZERO;
    }
    (*b - *a) * dt.recip()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_banner_leaves_only_with_an_upward_finger() {
        assert!(leaves_upward(-4., -900.)); // a short flick
        assert!(leaves_upward(-60., 0.)); // dragged up and let go
        assert!(!leaves_upward(-60., 400.)); // grabbed while arriving, pulled down
        assert!(!leaves_upward(-10., -100.));
    }
}
