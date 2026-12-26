//! Pointer and touch handling: presses, long-press, drags, Home page swipes

use super::*;

impl PhoneShell {
    /// Presses, holds, drags and their ticks on Home and in the panels
    pub(crate) fn update_pointer(&mut self, message: Message) -> Task<Message> {
        if let Message::PointerDown(p) | Message::PointerMotion(p) = &message {
            self.last_motion_pos = Some(*p);
        }
        // Lock Screen: a flick up that starts anywhere in the bottom band (up to the flashlight and
        // lock buttons) unlocks, not only one from the very edge (that one comes from the compositor)
        if let Message::PointerMotion(p) = &message
            && self.locked
            && !self.lock_pad
            && self.lock_emergency.is_none()
            && self.notif_menu.is_none()
            && let Some(a) = self.last_press_pos
            && a.y >= screen::h() - LOCK_SWIPE_BAND
            && a.y - p.y >= 56.0
            && a.y - p.y > (p.x - a.x).abs() * 1.3
        {
            return self.update(Message::ShowLockPad);
        }
        match message {
                Message::SliderSettleTick => {
                    let now = Instant::now();
                    if let Some((val, last_change)) = self.local_brightness {
                        if let Some(pending) = self.pending_brightness_flush
                            && now.duration_since(self.last_brightness_send) >= Duration::from_millis(65)
                        {
                            self.pending_brightness_flush = None;
                            self.last_brightness_send = now;
                            bridge::send_command(&BridgeCommand::SetBrightness { level: pending });
                        }
                        if now.duration_since(last_change) >= Duration::from_millis(550) {
                            // Send final settled brightness once and release local lock
                            bridge::send_command(&BridgeCommand::SetBrightness { level: val });
                            self.hw.brightness = val;
                            self.local_brightness = None;
                            self.pending_brightness_flush = None;
                        }
                    }
                    self.local_volumes.retain(|&stream, &mut (val, last_change)| {
                        if now.duration_since(last_change) >= Duration::from_millis(550) {
                            bridge::send_command(&BridgeCommand::SetVolume {
                                stream: stream.to_owned(),
                                level: val,
                            });
                            false
                        } else {
                            true
                        }
                    });
                    Task::none()
                }
                Message::HoldCheck => {
                    if let Some((ref target, started)) = self.press_hold
                        && !self.long_press_fired
                        && !self.press_slop_exceeded
                        && started.elapsed() >= Duration::from_millis(450)
                    {
                        self.long_press_fired = true;
                        bridge::send_command(&BridgeCommand::Haptic { ms: 18 });
                        match target.clone() {
                            PressTarget::DrawerIcon(id) => {
                                // Android: the menu pops up at the icon; keep moving the finger and it
                                // turns into a drag onto Home (the App Library makes way); let go
                                // without moving and the menu stays
                                let at = self.last_press_pos.or(self.press_origin).unwrap_or(Point::ORIGIN);
                                let sz = self.config.drawer_icon_size.clamp(40.0, 72.0);
                                let tile = iced::Rectangle { x: at.x - sz / 2.0 - 6.0, y: at.y - sz / 2.0 - 6.0, width: sz + 12.0, height: sz + 30.0 };
                                self.drawer_menu = Some((id.clone(), tile));
                                self.widget_drag_candidate = Some((format!("{DRAWER_DRAG}{id}"), Some(at)));
                            }
                            PressTarget::HomeIcon(id) | PressTarget::DockIcon(id) | PressTarget::FolderIcon(id) => {
                                // Android: the icon lifts under the finger; move to place it anywhere,
                                // let go without moving for its menu
                                let at = self.last_press_pos.or(self.press_origin).unwrap_or(Point::ORIGIN);
                                self.page_drag = None;
                                self.begin_home_drag(id, at, true);
                            }
                            PressTarget::HomeEmpty => {
                                // iOS 26: long-press the wallpaper → edit mode (Edit menu holds the rest)
                                self.home_edit = true;
                                self.edit_menu_open = false;
                                self.jiggle_phase = 0.0;
                                self.sync_home_gestures();
                            }
                            PressTarget::Widget(_) if self.home_edit => {}
                            PressTarget::Widget(uid) => {
                                // iOS: menu appears; keep moving the finger to drag the widget instead
                                self.context_menu = Some(ContextMenu::Widget(uid));
                                self.menu_anchor = self.icon_anchor(&format!("widget:{uid}"));
                                self.widget_drag_candidate = Some((format!("widget:{uid}"), self.press_origin));
                                self.sync_home_gestures();
                            }
                            // Arm the shortcut. A slip or cancellation before lift still wins.
                            PressTarget::QsTile(_) => {}
                        }
                    }
                    Task::none()
                }
                Message::PressStart(target) => {
                    self.stack_flipped = false;
                    let on_home = matches!(
                        target,
                        PressTarget::HomeEmpty | PressTarget::HomeIcon(_) | PressTarget::Widget(_)
                    ) && self.builtin_view == BuiltinView::None
                        && self.home_sheet.is_none()
                        && self.open_folder.is_none()
                        && self.context_menu.is_none()
                        && self.dragging_home_icon.is_none();
                    // Several mouse_areas (widget + page) report the same press: keep the innermost
                    if matches!(target, PressTarget::HomeEmpty)
                        && matches!(
                            self.press_hold,
                            Some((PressTarget::HomeIcon(_) | PressTarget::FolderIcon(_) | PressTarget::Widget(_), _))
                        )
                    {
                        return Task::none();
                    }
                    if self.home_edit && self.dragging_home_icon.is_none() {
                        match &target {
                            PressTarget::HomeIcon(id) | PressTarget::DockIcon(id) | PressTarget::FolderIcon(id) => {
                                self.widget_drag_candidate = Some((id.clone(), None));
                            }
                            PressTarget::Widget(uid) => {
                                self.widget_drag_candidate = Some((format!("widget:{uid}"), None));
                            }
                            _ => {}
                        }
                    }
                    if on_home && self.page_drag.is_none() && self.widget_drag_candidate.is_none() {
                        self.page_drag = Some((self.last_press_pos.unwrap_or(Point::new(-1.0, -1.0)), self.page_pos, false));
                        self.page_last = Some((Instant::now(), self.page_pos));
                    }
                    self.press_hold = Some((target, Instant::now()));
                    self.press_origin = None;
                    self.press_slop_exceeded = false;
                    self.long_press_fired = false;
                    Task::none()
                }
                Message::PointerDown(pos) => {
                    if self.drag_session.is_some() {
                        self.abort_home_drag();
                        return Task::none();
                    }
                    self.last_press_pos = Some(pos);
                    if let Some((origin, _, false)) = &mut self.page_drag {
                        *origin = pos;
                    }
                    if matches!(self.press_hold, Some((PressTarget::QsTile(_), _))) {
                        self.press_origin = Some(pos);
                    }
                    Task::none()
                }
                Message::PointerMotion(pos)
                    if !self.home_edit
                        && !self.stack_flipped
                        && matches!(&self.press_hold, Some((PressTarget::Widget(uid), _))
                            if self.find_widget(*uid).map(|w| w.kind == WidgetKind::Stack).unwrap_or(false)) =>
                {
                    // Smart Stack: a vertical swipe flips to the next / previous widget
                    let Some(origin) = self.press_origin.or(self.last_press_pos) else {
                        self.press_origin = Some(pos);
                        return Task::none();
                    };
                    let (dx, dy) = (pos.x - origin.x, pos.y - origin.y);
                    if dy.abs() > 26.0 && dy.abs() > dx.abs() * 1.2 {
                        if let Some((PressTarget::Widget(uid), _)) = self.press_hold.clone() {
                            self.stack_flipped = true;
                            self.press_slop_exceeded = true;
                            self.page_drag = None;
                            bridge::send_command(&BridgeCommand::Haptic { ms: 10 });
                            let dir = if dy < 0.0 { 1 } else { -1 };
                            if let Some(w) = self.find_widget(uid).filter(|_| !self.config.reduce_motion) {
                                let prev = w.opts.stack_index % w.opts.stack_members().len();
                                self.stack_anim = Some((uid, prev, dir, Instant::now()));
                            }
                            return self.update(Message::WidgetOpt(uid, WidgetOptMsg::StackStep(dir)));
                        }
                    }
                    if self.press_origin.is_none() {
                        self.press_origin = Some(origin);
                    }
                    Task::none()
                }
                Message::PointerMotion(pos) => {
                    // Resize handle drag: only the outline follows the finger
                    if let Some((_, _, origin, cur)) = &mut self.widget_resize {
                        if origin.is_none() {
                            *origin = Some(pos);
                        }
                        *cur = pos;
                        return Task::none();
                    }
                    // Long-pressed widget: moving the finger turns the menu into a drag (iOS)
                    if let Some((key, origin)) = self.widget_drag_candidate.clone() {
                        match origin {
                            None => self.widget_drag_candidate = Some((key, Some(pos))),
                            Some(o) if pos.distance(o) > 14.0 && key.starts_with(DRAWER_DRAG) => {
                                // from the App Library: it slides away, the icon stays under the finger
                                // (the drawer surface keeps the touch, in screen coordinates)
                                self.widget_drag_candidate = None;
                                self.drawer_menu = None;
                                self.page_drag = None;
                                self.builtin_view = BuiltinView::None;
                                self.home_sheet = None;
                                let id = key[DRAWER_DRAG.len()..].to_owned();
                                self.begin_new_drag(id, o);
                                let t = self.close_drawer();
                                return Task::batch([t, self.home_drag_move(pos)]);
                            }
                            Some(o) if pos.distance(o) > 14.0 => {
                                self.widget_drag_candidate = None;
                                self.context_menu = None;
                                self.page_drag = None;
                                // picked up where the finger went down, so it doesn't jump
                                self.begin_home_drag(key, o, false);
                                return self.home_drag_move(pos);
                            }
                            _ => {}
                        }
                        return Task::none();
                    }
                    // Horizontal swipe on the Home Screen pages: finger-tracked
                    if let Some((origin, start, locked)) = self.page_drag {
                        if origin.x < 0.0 {
                            self.page_drag = Some((pos, start, locked));
                        } else {
                            let dx = pos.x - origin.x;
                            if locked || (dx.abs() > 8.0 && dx.abs() > (pos.y - origin.y).abs() * 1.2) {
                                if !locked {
                                    self.page_drag = Some((origin, start, true));
                                    self.slide_gen = self.slide_gen.wrapping_add(1);
                                    self.press_hold = None;
                                    self.press_slop_exceeded = true;
                                }
                                let max = (self.config.home_pages.len().max(1) - 1) as f32;
                                let raw = start - dx / crate::screen::w();
                                // past the first / last page: a rubber band that stiffens the
                                // further it's pulled (Android's overscroll feel), never past ⅓ page
                                // (UIScrollView's: (1 − 1 / (x·0.55 / d + 1)) · d, d = 0.35 page)
                                let band = |over: f32| {
                                    const D: f32 = 0.35;
                                    over.signum() * (1.0 - 1.0 / (over.abs() * 0.55 / D + 1.0)) * D
                                };
                                let pos = if raw < 0.0 {
                                    band(raw)
                                } else if raw > max {
                                    max + band(raw - max)
                                } else {
                                    raw
                                };
                                // the finger's velocity (smoothed), carried into the snap
                                let now = Instant::now();
                                if let Some((t, p)) = self.page_last {
                                    let dt = now.duration_since(t).as_secs_f32();
                                    if dt > 0.002 {
                                        let v = ((pos - p) / dt).clamp(-6.0, 6.0);
                                        self.page_vel = self.page_vel * 0.4 + v * 0.6;
                                    }
                                }
                                self.page_last = Some((now, pos));
                                self.page_pos = pos;
                            } else if (pos.y - origin.y).abs() > 14.0 {
                                self.page_drag = None;
                            }
                        }
                    }
                    if self.press_hold.is_some() && (!self.long_press_fired || matches!(self.press_hold, Some((PressTarget::QsTile(_), _)))) {
                        if let Some(origin) = self.press_origin {
                            if pos.distance(origin) > 8.0 {
                                // Moved past Android 8dp touch slop: cancel pending tap & long-press!
                                self.press_hold = None;
                                self.press_origin = None;
                                self.press_slop_exceeded = true;
                            }
                        } else {
                            self.press_origin = Some(pos);
                        }
                    }
                    // a page swipe moves only Home
                    if matches!(self.page_drag, Some((_, _, true))) {
                        return self.home_only();
                    }
                    Task::none()
                }
                Message::PointerCancelled => {
                    self.abort_home_drag();
                    if self.page_drag.is_some() {
                        return self.update(Message::PageDragEnd);
                    }
                    self.press_hold = None;
                    self.press_origin = None;
                    self.press_slop_exceeded = false;
                    self.long_press_fired = false;
                    Task::none()
                }
                Message::PressRelease(target) => {
                    self.widget_drag_candidate = None;
                    if let Some((_, _, locked)) = self.page_drag {
                        let t = self.update(Message::PageDragEnd);
                        if locked {
                            self.press_hold = None;
                            return t;
                        }
                    }
                    let matched_press = self
                        .press_hold
                        .as_ref()
                        .map(|(held_target, _)| held_target == &target)
                        .unwrap_or(false);
                    let was_long = self.long_press_fired || self.press_hold.as_ref().is_some_and(|(t, start)|
                        matches!(t, PressTarget::QsTile(_)) && start.elapsed() >= Duration::from_millis(450));
                    let was_slop = self.press_slop_exceeded;
                    self.press_hold = None;
                    self.press_origin = None;
                    self.press_slop_exceeded = false;
                    self.long_press_fired = false;
                    if self.dragging_home_icon.is_some() {
                        return self.update(Message::HomeDragEnd);
                    }
                    // Only fire a click/launch if the finger BOTH started and ended on this exact target
                    // without moving past touch slop or being cancelled by a flick/gesture!
                    if let PressTarget::QsTile(tile) = target {
                        return if matched_press && !was_slop && self.shade_visible {
                            self.update(tile.action(was_long))
                        } else { Task::none() };
                    }
                    if !matched_press || was_long || was_slop {
                        return Task::none();
                    }
                    if let PressTarget::HomeIcon(id) | PressTarget::DockIcon(id) = &target
                        && home::is_folder(id)
                    {
                        let id = id.clone();
                        self.show_folder(&id);
                        return Task::none();
                    }
                    if self.home_edit {
                        return match target {
                            PressTarget::HomeEmpty => self.update(Message::ExitHomeEdit),
                            PressTarget::Widget(uid) => self.update(Message::EditWidget(uid)),
                            _ => Task::none(),
                        };
                    }
                    match target {
                        PressTarget::HomeIcon(id) | PressTarget::DockIcon(id) | PressTarget::DrawerIcon(id) | PressTarget::FolderIcon(id) => {
                            // iOS-style: the app zooms out of the tapped icon
                            if !id.starts_with("builtin:") {
                                if let Some(pt) = self.last_press_pos {
                                    let sz = self.config.icon_size;
                                    bridge::send_command(&bridge::BridgeCommand::LaunchOrigin {
                                        x: pt.x - sz / 2.0,
                                        y: pt.y - sz / 2.0,
                                        w: sz,
                                        h: sz,
                                    });
                                }
                            }
                            self.close_folder();
                            self.launch_by_id(&id)
                        }
                        PressTarget::HomeEmpty => {
                            if self.context_menu.is_some() {
                                self.context_menu = None;
                                self.sync_home_gestures();
                            }
                            Task::none()
                        }
                        PressTarget::QsTile(_) => Task::none(),
                        PressTarget::Widget(uid) => self.widget_tapped(uid),
                    }
                }
                Message::JiggleTick => {
                    if self.home_edit && self.dragging_home_icon.is_none() {
                        self.jiggle_phase = (self.jiggle_phase + 0.55) % std::f32::consts::TAU;
                    }
                    if self.dragging_home_icon.is_some() {
                        self.jiggle_phase = (self.jiggle_phase + 0.65) % std::f32::consts::TAU;
                        return self.drag_edge_flip();
                    }
                    // edit mode's jiggle: Home's icons (and its dock) only
                    self.home_only()
                }
                Message::HomeDragMove(pos) => self.home_drag_move(pos),
                Message::HomeDragEnd => self.home_drag_end(),
                Message::HomeSlideTick => {
                    self.home_slide_tick();
                    self.home_only()
                }
            _ => Task::none(),
        }
    }
}

/// The Lock Screen's bottom band a swipe up may start in (dp from the bottom: the flashlight and
/// lock buttons and the hint between them)
const LOCK_SWIPE_BAND: f32 = 170.0;
