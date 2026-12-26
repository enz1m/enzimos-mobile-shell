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
    spring: Option<(Instant, Vector, Vector, bool)>,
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
            self.banner.offset.y = -18.;
            self.settle_banner(Vector::ZERO, false);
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
        self.banner.spring = Some((Instant::now(), self.banner.offset, to, exit));
    }

    pub(crate) fn banner_moving(&self) -> bool {
        self.banner.spring.is_some()
    }

    pub(super) fn banner_input(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::BannerHeight(h) => {
                self.banner.height = (h + 10.)
                    .ceil()
                    .min(screen::h() - self.status_bar_h() - NAV_BAR_H)
                    as i32;
            }
            Message::BannerFrame => {
                let Some((start, from, to, exit)) = self.banner.spring else {
                    return Task::none();
                };
                let t = (start.elapsed().as_secs_f32() / 0.16).min(1.);
                let f = if exit { t * t } else { 1. - (1. - t).powi(3) };
                self.banner.offset = from + (to - from) * f;
                if t >= 1. {
                    self.banner.spring = None;
                    if exit {
                        return self.update(Message::DismissHeadsUp);
                    }
                }
            }
            Message::BannerDown(pos) => {
                self.banner.spring = None;
                self.banner.origin = self.banner.offset;
                self.banner.axis = None;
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
                self.banner.offset = self.banner.origin
                    + if horizontal {
                        Vector::new(delta.x, 0.)
                    } else {
                        Vector::new(0., delta.y)
                    };
            }
            Message::BannerCancel | Message::BannerUp => {
                let Some((_, tap)) = self.banner_drag.take() else {
                    return Task::none();
                };
                let v = self.banner.offset;
                if matches!(message, Message::BannerCancel) {
                    self.settle_banner(Vector::ZERO, false);
                } else if tap.is_some() {
                    let open = self
                        .banner_key()
                        .and_then(|key| self.notif_open_message(&key));
                    let close = self.update(Message::DismissHeadsUp);
                    return Task::batch([close, open.map_or_else(Task::none, |m| self.update(m))]);
                } else if v.x.abs() > screen::w() * 0.32 || v.y < -36. {
                    if self.config.reduce_motion {
                        return self.update(Message::DismissHeadsUp);
                    }
                    let to = if v.y < -36. {
                        Vector::new(0., -(self.banner.height as f32))
                    } else {
                        Vector::new(v.x.signum() * screen::w(), 0.)
                    };
                    self.settle_banner(to, true);
                } else {
                    if v.y >= 44. {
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
