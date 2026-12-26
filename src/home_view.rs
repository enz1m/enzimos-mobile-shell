//! Home Screen rendering: paged flow grid of apps & widgets, dock, widget gallery and
//! widget editor sheets. Lives in its own module but extends `PhoneShell` directly.

use super::*;
use crate::shell_style::{FRAME_DOCK_PAD_TOP, HomeFrame};
use crate::home::{
    self, AnalogClock, GridGeom, HomeItem, Placement, Ring, WidgetInstance, WidgetKind,
    WidgetOptions, WidgetSize,
};
use iced::widget::{
    Space, button, canvas, column, container, mouse_area, pin, row, stack, text, text_input,
};
use iced::widget::text::{Ellipsis, Wrapping};
use iced::font::Weight;
mod widgets;
mod drag;
mod sheets;
mod update;
mod glass;
mod icons;
mod folders;
pub(crate) use folders::{FolderMsg, OpenFolder};

/// Gap between widget cards / icon cells
const CELL_GAP: f32 = 10.0;
/// Widget id of the horizontal pages scrollable
pub const HOME_PAGES_ID: &str = "home-pages";
/// Holding over taken cells this long moves what is there out of the way (Android)
const DISPLACE_DWELL: Duration = Duration::from_millis(280);
/// Holding an app centred on another this long shows the folder they would make
const FOLDER_DWELL: Duration = Duration::from_millis(350);
/// Items that make room slide to their new cell in this long
const SLIDE_MS: f32 = 160.0;

/// Where a dragged Home Screen item would land
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum DropAt {
    Cell { page: usize, col: usize, row: usize },
    Dock(usize),
    /// Into the folder, or onto the app, at this place of a page (none: of the dock)
    Into { page: Option<usize>, index: usize },
    /// Among the apps of the folder it was picked up in
    Folder(usize),
    /// Not on Home (yet): an icon brought from the App Library
    Nowhere,
}

/// A Home Screen drag in progress (Android / Pixel): everything is worked out from the layout
/// as it was when the item was picked up, so icons that made room go back when the finger
/// moves on, and nothing shuffles while the finger only passes over it
pub(crate) struct DragSession {
    pub(crate) lifted: Instant,
    original: HomeLayout,
    key: String,
    item: HomeItem,
    span: (usize, usize),
    /// Finger offset from the item's top-left when it was picked up
    grab: Vector,
    /// Layout without the dragged item
    pages: Vec<Vec<HomeItem>>,
    cells: home::Cells,
    dock: Vec<String>,
    folders: home::Folders,
    /// The folder it was picked up in
    folder: Option<String>,
    origin: DropAt,
    /// What the layout shows now
    applied: DropAt,
    /// Where the finger points, and since when
    hover: Option<(DropAt, Instant)>,
    start: Point,
    moved: bool,
    /// Picked up by a long press outside edit mode: let go without moving = the app's menu
    from_long_press: bool,
}

#[derive(Debug, Clone)]
pub enum HomeSheet {
    Gallery(WidgetSize),
    EditWidget(u32),
    /// iOS 26 "Customize": compact bottom panel over the live Home Screen
    Customize,
}

#[derive(Debug, Clone)]
pub enum WidgetOptMsg {
    Analog(bool),
    H24(bool),
    WorldCity(Option<usize>),
    City(usize),
    Place(home::Place),
    Fahrenheit(bool),
    WeekMonday(bool),
    Note(String),
    Tinted(bool),
    Sky(bool),
    ContactMessage(bool),
    StackToggle(WidgetKind),
    StackStep(i32),
}

impl WidgetOptMsg {
    pub fn apply(self, o: &mut WidgetOptions) {
        match self {
            WidgetOptMsg::Analog(v) => o.analog = v,
            WidgetOptMsg::H24(v) => o.h24 = v,
            WidgetOptMsg::WorldCity(v) => o.world_city = v,
            WidgetOptMsg::City(v) => {
                o.city = v;
                o.place = None;
            }
            WidgetOptMsg::Place(p) => o.place = Some(p),
            WidgetOptMsg::Fahrenheit(v) => o.fahrenheit = v,
            WidgetOptMsg::WeekMonday(v) => o.week_monday = v,
            WidgetOptMsg::Note(v) => o.note = v,
            WidgetOptMsg::Tinted(v) => o.tinted = v,
            WidgetOptMsg::Sky(v) => o.sky = v,
            WidgetOptMsg::ContactMessage(v) => o.contact_message = v,
            WidgetOptMsg::StackToggle(k) => {
                let mut m = o.stack_members();
                if let Some(i) = m.iter().position(|x| *x == k) {
                    if m.len() > 1 {
                        m.remove(i);
                    }
                } else {
                    // keep the canonical gallery order
                    m.push(k);
                    m.sort_by_key(|x| WidgetKind::ALL.iter().position(|a| a == x).unwrap_or(99));
                }
                o.stack = m;
                o.stack_index = 0;
            }
            WidgetOptMsg::StackStep(d) => {
                let n = o.stack_members().len() as i32;
                o.stack_index = ((o.stack_index as i32 + d).rem_euclid(n.max(1))) as usize;
            }
        }
    }
}

/// Colours for content drawn on a widget card
#[derive(Clone, Copy)]
pub(crate) struct Ink {
    text: Color,
    muted: Color,
    accent: Color,
    track: Color,
    /// on a coloured card (Tinted / Sky) rather than glass
    coloured: bool,
}

/// Inner padding of a widget card
const WIDGET_PAD: f32 = 14.0;
/// Notes' yellow (the Note widget's heading)
const NOTE_YELLOW: Color = Color { r: 0.96, g: 0.73, b: 0.16, a: 1.0 };

/// How a widget card is filled
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Look {
    /// the Home Screen glass material (Settings → panel material)
    Glass,
    /// the accent colour ("Tinted")
    Tinted,
    /// a top → bottom gradient of its own (Weather: the sky)
    Sky(Color, Color),
}

/// Big numerals (time, temperature, date, percentages): the rounded Lock Screen face
fn hero<'a>(s: impl text::IntoFragment<'a>, size: f32, color: Color) -> iced::widget::Text<'a> {
    text(s).size(size).font(crate::lock_fonts::font(Weight::Medium)).line_height(1.0).color(color)
}

/// Width of `s` in ems in the hero face (Fredoka Medium advances), to fit it to a card
fn hero_ems(s: &str) -> f32 {
    s.chars()
        .map(|c| match c {
            '1' => 0.39,
            ':' => 0.23,
            ' ' => 0.25,
            '°' => 0.35,
            _ => 0.58,
        })
        .sum::<f32>()
        .max(0.5)
}

/// A widget's small heading: optional icon + a label in the rounded face
fn eyebrow<'a>(icon: Option<&'static str>, label: impl text::IntoFragment<'a>, color: Color) -> Element<'a, Message> {
    let t = text(label)
        .size(13.0)
        .font(crate::lock_fonts::font(Weight::Semibold))
        .color(color)
        .wrapping(Wrapping::None);
    match icon {
        Some(i) => row![enz_icon(i).size(13.0).tint(color).into_element(), t]
            .spacing(5)
            .align_y(Alignment::Center)
            .into(),
        None => t.into(),
    }
}

/// One line of text that ends in "…" instead of wrapping
fn one_line<'a>(s: impl text::IntoFragment<'a>, size: f32, color: Color) -> iced::widget::Text<'a> {
    text(s)
        .size(size)
        .color(color)
        .wrapping(Wrapping::None)
        .ellipsis(Ellipsis::End)
        .width(Length::Fill)
}

/// A hairline across a widget
fn rule<'a>(color: Color) -> Element<'a, Message> {
    container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(1.0))
        .style(move |_| container::Style { background: Some(Background::Color(color)), ..Default::default() })
        .into()
}

/// A card filled with a two-stop gradient (`angle` as iced's Linear: PI = top → bottom)
fn filled<'a>(
    c: iced::widget::Container<'a, Message>,
    a: Color,
    b: Color,
    radius: f32,
    angle: f32,
) -> iced::widget::Container<'a, Message> {
    c.style(move |_| container::Style {
        background: Some(Background::Gradient(Gradient::Linear(
            Linear::new(Radians(angle)).add_stop(0.0, a).add_stop(1.0, b),
        ))),
        border: Border { radius: radius.into(), ..Default::default() },
        ..Default::default()
    })
}

impl PhoneShell {

    pub(crate) fn home_grid(&self) -> GridGeom {
        let cols = self.config.home_columns.clamp(3, 6) as usize;
        if let Some(f) = self.home_frame() {
            // inside the frame's window, above its page dots / search row
            let top = f.window.y + 8.0;
            let bottom = f.window.y + f.window.height - HOME_TOP_ROW_H - 12.0;
            return GridGeom::new_in(f.window.x, f.window.width, top, bottom, cols);
        }
        let top = self.status_bar_h() + 6.0;
        // above the dock sheet and the page dots / search row
        let bottom = crate::screen::h() - self.nav_inset() - DOCK_PAD_BOTTOM - DOCK_PAD_TOP - 62.0 - 10.0 - 30.0 - 8.0;
        GridGeom::new(crate::screen::w(), top, bottom, self.config.home_columns.clamp(3, 6) as usize)
    }

    pub(crate) fn widget_radius(&self) -> f32 {
        (self.mtheme.theme().radius.xxl + 4.0).clamp(8.0, 34.0)
    }

    /// The flow-layout placements of the given page
    pub(crate) fn page_placements(&self, page: usize) -> Vec<Placement> {
        let g = self.home_grid();
        self.config
            .home_pages
            .get(page)
            .map(|items| home::layout_page(items, &self.config.home_cells, g.cols, g.rows).0)
            .unwrap_or_default()
    }

    pub(crate) fn find_widget(&self, uid: u32) -> Option<&WidgetInstance> {
        self.config.home_pages.iter().flatten().find_map(|it| match it {
            HomeItem::Widget(w) if w.uid == uid => Some(w),
            _ => None,
        })
    }

    pub(crate) fn find_widget_mut(&mut self, uid: u32) -> Option<&mut WidgetInstance> {
        self.config.home_pages.iter_mut().flatten().find_map(|it| match it {
            HomeItem::Widget(w) if w.uid == uid => Some(w),
            _ => None,
        })
    }

    /// Launch screen growing out of the tapped icon until the app's first window shows up
    fn view_launch_splash<'a>(&'a self) -> Option<Element<'a, Message>> {
        let (id, o, t0) = self.launch_splash.as_ref()?;
        let app = self.find_app(id)?;
        let p = self.palette();
        // Reduce Motion: the launch screen appears in place (no growth out of the icon). The
        // compositor's card grows it otherwise: ours shows (full size) once that is done
        let age = t0.elapsed().as_secs_f32();
        let card_s = SPLASH_CARD_MS as f32 / 1000.0;
        if self.splash_card && age < card_s {
            return None;
        }
        let t: f32 = if self.config.reduce_motion || self.splash_card { 1.0 } else { (age / 0.32).clamp(0.0, 1.0) };
        let e: f32 = 1.0 - (1.0 - t).powi(3);
        // the label fades in after the card hand-over
        let label_in = if self.config.reduce_motion {
            if age >= 0.35 { 1.0 } else { 0.0 }
        } else {
            ((age - 0.35) / 0.10).clamp(0.0, 1.0)
        };
        let lerp = |a: f32, b: f32| a + (b - a) * e;
        let (x, y, w, h) = (lerp(o.x, 0.0), lerp(o.y, 0.0), lerp(o.width, crate::screen::w()), lerp(o.height, crate::screen::h()));
        let r = lerp(o.width * 0.26, 0.0);
        let bg = p.background;
        let icon_sz = lerp(o.width, 84.0);
        // Failed start: say so, then fade the whole launch screen away
        let fade = self
            .splash_failed
            .map(|f| 1.0 - ((f.elapsed().as_millis() as f32 - (SPLASH_FAIL_MS as f32 - 300.0)) / 300.0).clamp(0.0, 1.0))
            .unwrap_or(1.0);
        let label: Element<'a, Message> = if self.splash_failed.is_some() {
            column![
                text(format!("Couldn't open {}", app.name)).size(15.0).color(Color { a: fade, ..p.text }),
                text("The app quit while starting").size(12.5).color(Color { a: 0.8 * fade, ..p.text_muted }),
            ]
            .spacing(4)
            .align_x(Alignment::Center)
            .into()
        } else {
            text("Opening…").size(13.0).color(Color { a: (e * 0.8 * label_in).clamp(0.0, 0.8), ..p.text_muted }).into()
        };
        // (no opacity widget for the icon: it shrinks away with the fade instead)
        let badge: Element<'a, Message> = if fade > 0.15 {
            self.render_app_badge(app, icon_sz * (0.4 + 0.6 * fade), false)
        } else {
            Space::new().height(Length::Fixed(1.0)).into()
        };
        let content = column![badge, label]
        .spacing(14)
        .align_x(Alignment::Center);
        let card = container(content)
            .width(Length::Fixed(w))
            .height(Length::Fixed(h))
            .center_x(Length::Fixed(w))
            .center_y(Length::Fixed(h))
            .style(move |_| container::Style {
                background: Some(Background::Color(Color { a: (t * 3.0).min(1.0) * fade, ..bg })),
                border: Border { radius: r.into(), ..Default::default() },
                ..Default::default()
            });
        Some(pin(card).x(x).y(y).into())
    }

    /// One Home Screen page as an absolutely positioned layer (width = screen)
    fn view_home_page<'a>(&'a self, page: usize) -> Element<'a, Message> {
        let g = self.home_grid();
        let Some(items) = self.config.home_pages.get(page) else {
            return Space::new().width(Length::Fixed(crate::screen::w())).into();
        };
        let (mut placements, _) = home::layout_page(items, &self.config.home_cells, g.cols, g.rows);
        // glass widgets first, then the other widgets, then the icons (cells never overlap): the
        // first glass on the page has only the wallpaper beneath it (see `home_backdrop_key`)
        placements.sort_by_key(|pl| self.home_paint_rank(&items[pl.index]));
        let mut layer = stack![Space::new().width(Length::Fixed(crate::screen::w())).height(Length::Fill)];
        for pl in &placements {
            let rect = g.rect(pl);
            let item = &items[pl.index];
            let el: Element<'a, Message> = match item {
                HomeItem::App { id } if home::is_folder(id) || self.folder_previewed(Some(page), pl.index).is_some() => {
                    match self.home_folder_tile(id, page, pl.index, Size::new(rect.width, rect.height)) {
                        Some(tile) => tile,
                        None => continue,
                    }
                }
                HomeItem::App { id } => match self.find_app(id) {
                    Some(app) => self.home_app_tile(app, id, pl.index, Size::new(rect.width, rect.height)),
                    None => continue,
                },
                HomeItem::Widget(w) => {
                    let key = item.key();
                    let size = Size::new(rect.width - CELL_GAP, rect.height - CELL_GAP);
                    if self.dragging_home_icon.as_deref() == Some(key.as_str()) && self.drag_pos.is_some() {
                        if !self.drag_over_remove {
                            let outline = self.drop_outline(size, self.widget_radius());
                            layer = layer.push(pin(outline).x(rect.x + CELL_GAP / 2.0).y(rect.y + CELL_GAP / 2.0));
                        }
                        continue;
                    }
                    self.static_glass.set(self.home_backdrop_key());
                    let card = self.view_widget(w, size);
                    self.static_glass.set(0);
                    let card: Element<'a, Message> = if self.home_edit && self.dragging_home_icon.is_none() {
                        let phase = self.jiggle_phase + pl.index as f32 * 0.9;
                        let jx = phase.sin() * 0.9;
                        let moved = container(card).padding(Padding {
                            left: (1.0 + jx).max(0.0),
                            right: (1.0 - jx).max(0.0),
                            top: 1.0,
                            bottom: 1.0,
                        });
                        if self.home_edit && self.dragging_home_icon.is_none() {
                            stack![
                                moved,
                                pin(self.minus_badge(key.clone())).x(0.0).y(0.0),
                                pin(self.resize_handle(w.uid, rect))
                                    .x(size.width - 24.0)
                                    .y(size.height - 24.0),
                            ]
                            .into()
                        } else {
                            moved.into()
                        }
                    } else {
                        card
                    };
                    let target = PressTarget::Widget(w.uid);
                    let wrapped: Element<'a, Message> = if self.grabbed_app.is_some() {
                        button(card)
                            .on_press(Message::PlaceGrabbedAt(pl.index))
                            .padding(0)
                            .style(|_, _| button::Style { background: None, ..Default::default() })
                            .into()
                    } else {
                        mouse_area(card)
                            .on_press(Message::PressStart(target.clone()))
                            .on_release(Message::PressRelease(target))
                            .into()
                    };
                    container(wrapped)
                        .padding(CELL_GAP / 2.0)
                        .into()
                }
            };
            let at = self.slide_pos(&item.key(), Point::new(rect.x, rect.y));
            layer = layer.push(pin(el).x(at.x).y(at.y));
        }
        // Resize in progress on this page: outline of the size it will snap to
        if let Some((uid, rect, origin, cur)) = self.widget_resize {
            if items.iter().any(|it| matches!(it, HomeItem::Widget(w) if w.uid == uid)) {
                let p = self.palette();
                let target = self.resize_target(rect, origin, cur);
                let r = self.resize_rect(rect, target);
                let fill = Color { a: 0.16, ..p.accent };
                let edge = p.accent;
                let radius = self.widget_radius();
                let outline = container(
                    container(text(target.label()).size(13.0).color(Color::WHITE))
                        .padding([4, 10])
                        .style(move |_| container::Style {
                            background: Some(Background::Color(edge)),
                            border: Border { radius: 10.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                )
                .width(Length::Fixed(r.width - CELL_GAP))
                .height(Length::Fixed(r.height - CELL_GAP))
                .center_x(Length::Fixed(r.width - CELL_GAP))
                .center_y(Length::Fixed(r.height - CELL_GAP))
                .style(move |_| container::Style {
                    background: Some(Background::Color(fill)),
                    border: Border { color: edge, width: 2.0, radius: radius.into() },
                    ..Default::default()
                });
                layer = layer.push(pin(outline).x(r.x + CELL_GAP / 2.0).y(r.y + CELL_GAP / 2.0));
            }
        }
        container(layer)
            .width(Length::Fixed(crate::screen::w()))
            .height(Length::Fill)
            .into()
    }

    /// Dock + page dots / search pill
    /// Page dots and the Search pill (in edit mode: Edit / dots / Done), above the dock
    fn view_home_top_row<'a>(&'a self) -> Element<'a, Message> {
        let p = self.palette();
        let pages = self.config.home_pages.len();
        let mut dots = row![].spacing(7).align_y(Alignment::Center);
        if pages > 1 {
            for i in 0..pages {
                let active = (self.page_pos.round() as usize) == i;
                // on the wallpaper: white with a shadow, like the icon names
                let col = if active { Color::WHITE } else { Color { a: 0.45, ..Color::WHITE } };
                dots = dots.push(
                    container(Space::new())
                        .width(Length::Fixed(7.0))
                        .height(Length::Fixed(7.0))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(col)),
                            border: Border { radius: 3.5.into(), ..Default::default() },
                            shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.35), offset: Vector::new(0.0, 1.0), blur_radius: 3.0 },
                            ..Default::default()
                        }),
                );
            }
        }
        let fill = p.surface_elevated;
        let ink = chrome_style::legible(fill, p.text);
        let pill_inner = row![
            enz_icon("search").size(13.0).tint(ink).into_element(),
            text("Search").size(12.5).color(ink),
        ]
        .spacing(5)
        .align_y(Alignment::Center);
        let pill_glass = container(pill_inner).padding([6, 14]).style(move |_| container::Style {
            background: Some(Background::Color(fill)),
            border: Border { radius: 16.into(), ..Default::default() }, ..Default::default()
        });
        let pill: Element<'a, Message> = button(pill_glass)
        .on_press(Message::OpenSearch)
        .padding(0)
        .style(|_, _| button::Style { background: None, ..Default::default() })
        .into();
        if self.home_edit && self.dragging_home_icon.is_none() {
            row![
                self.edit_pill("Edit", Some(if self.edit_menu_open { "chevron-up" } else { "chevron-down" }), Message::ToggleEditMenu, false),
                Space::new().width(Length::Fill),
                dots,
                Space::new().width(Length::Fill),
                self.edit_pill("Done", None, Message::ExitHomeEdit, true),
            ]
            .padding([0, 16])
            .align_y(Alignment::Center)
            .into()
        } else {
            row![Space::new().width(Length::Fill), dots, if pages > 1 { Space::new().width(Length::Fixed(10.0)) } else { Space::new().width(Length::Fixed(0.0)) }, pill, Space::new().width(Length::Fill)]
                .align_y(Alignment::Center)
                .into()
        }
    }

    /// The dock's icons in a row. In the App Library (a Frame style's copy of the dock) they
    /// launch like its own icons (closing it)
    pub(crate) fn view_dock_row<'a>(&'a self, in_drawer: bool) -> Element<'a, Message> {
        let pressed_dock = self.palette().overlay_pressed();
        let icon = self.dock_icon();
        let mut dock_row = row![].align_y(Alignment::Center).width(Length::Fill);
        for (i, dock_id) in self.config.dock_ids.iter().enumerate() {
            let folder = if let Some(dragged) = self.folder_previewed(None, i) {
                Some(self.folder_preview(dock_id, dragged, icon))
            } else if home::is_folder(dock_id) {
                self.folder_icon(dock_id, icon)
            } else {
                None
            };
            if let Some(face) = folder {
                let el: Element<'a, Message> = if in_drawer {
                    let folder = Message::Folder(FolderMsg::Open(dock_id.clone()));
                    mouse_area(container(face).padding(2)).on_release(folder).into()
                } else if self.dragging_home_icon.as_deref() == Some(dock_id.as_str()) && self.drag_pos.is_some() {
                    container(self.drop_outline(Size::new(icon, icon), icon * 0.3)).padding(2).into()
                } else {
                    let target = PressTarget::DockIcon(dock_id.clone());
                    mouse_area(container(face).padding(2))
                        .on_press(Message::PressStart(target.clone()))
                        .on_release(Message::PressRelease(target))
                        .into()
                };
                dock_row = dock_row.push(container(el).width(Length::Fill).center_x(Length::Fill));
            } else if let Some(app) = self.find_app(dock_id) {
                let badge = self.with_notif_badge(self.home_icon(app, icon), &app.id, icon);
                let el: Element<'a, Message> = if in_drawer {
                    let target = PressTarget::DrawerIcon(app.id.clone());
                    mouse_area(container(badge).padding(2))
                        .on_press(Message::PressStart(target.clone()))
                        .on_release(Message::PressRelease(target))
                        .into()
                } else if self.dragging_home_icon.as_deref() == Some(dock_id.as_str()) && self.drag_pos.is_some() {
                    container(self.drop_outline(Size::new(icon, icon), icon * 0.3)).padding(2).into()
                } else {
                    // tap launches, a long press picks it up (Android: dock ⇄ Home)
                    let _ = pressed_dock;
                    let target = PressTarget::DockIcon(app.id.clone());
                    mouse_area(container(badge).padding(2))
                        .on_press(Message::PressStart(target.clone()))
                        .on_release(Message::PressRelease(target))
                        .into()
                };
                dock_row = dock_row.push(container(el).width(Length::Fill).center_x(Length::Fill));
            }
        }
        container(dock_row).height(Length::Fixed(icon + 4.0)).center_y(Length::Fixed(icon + 4.0)).into()
    }

    /// The Frame style's bottom band: the dock on the frame, the gesture strip under it
    pub(crate) fn view_frame_dock_band<'a>(&'a self, f: &HomeFrame, in_drawer: bool) -> Element<'a, Message> {
        container(self.view_dock_row(in_drawer))
            .padding(Padding { top: FRAME_DOCK_PAD_TOP, right: 10.0 + f.window.x, bottom: 0.0, left: 10.0 + f.window.x })
            .width(Length::Fill)
            .height(Length::Fixed(f.bottom))
            .into()
    }

    /// Classic: dots / Search row over the wallpaper, the glass dock sheet across the bottom
    fn view_home_bottom<'a>(&'a self) -> Element<'a, Message> {
        // A sheet across the whole bottom edge (rounded top corners), the icons low in it,
        // just above the gesture area
        let dock_inner = container(self.view_dock_row(false))
            .width(Length::Fill)
            .padding(Padding { top: DOCK_PAD_TOP, right: 10.0, bottom: DOCK_PAD_BOTTOM, left: 10.0 });
        let dock_radius = (self.widget_radius() + 8.0).clamp(18.0, 30.0);
        let dock: Element<'a, Message> = self.glass_unclipped(dock_inner, [dock_radius, dock_radius, 0.0, 0.0], Length::Fill);
        column![
            self.view_home_top_row(),
            Space::new().height(Length::Fixed(10.0)),
            dock,
            // Navigation buttons: their own strip under the dock
            Space::new().height(Length::Fixed(self.nav_inset())),
        ]
        .width(Length::Fill)
        .into()
    }

    pub(crate) fn view_homescreen(&self) -> Element<'_, Message> {
        let p = self.palette();
        let top_inset = self.status_bar_h();
        let pages = self.config.home_pages.len().max(1);

        // Pages side by side, slid by the (animated / finger-tracked) page position
        // Each visible page is pinned at its own offset (full-width layout → no squeezing)
        // (a style's frame: the pages sit in its window, laid out in Home's coordinates)
        let frame = self.home_frame();
        let (ox, oy) = frame.map_or((0.0, 0.0), |f| (f.window.x, f.window.y));
        let mut strip = stack![Space::new().width(Length::Fill).height(Length::Fill)];
        for i in 0..pages {
            let x = (i as f32 - self.page_pos) * crate::screen::w();
            if x.abs() < crate::screen::w() - 0.5 {
                strip = strip.push(pin(self.view_home_page(i)).x(x - ox).y(-oy));
            }
        }
        let pages_layer: Element<'_, Message> = mouse_area(
            container(strip)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .on_press(Message::PressStart(PressTarget::HomeEmpty))
        .on_release(Message::PressRelease(PressTarget::HomeEmpty))
        .into();

        // the drag follows the finger through a subscription (screen positions)
        let interactive = pages_layer;

        let mut layers = match frame {
            // Frame: the frame's colour, Home's rounded window (wallpaper, pages, dots / Search),
            // the dock on the bottom band
            Some(f) => {
                let window = container(stack![
                    wallpapers::wallpaper_view_rounded(self.config.wallpaper_id, f.radius),
                    interactive,
                    column![
                        Space::new().height(Length::Fill),
                        container(self.view_home_top_row()).height(Length::Fixed(HOME_TOP_ROW_H)).center_y(Length::Fixed(HOME_TOP_ROW_H)),
                        Space::new().height(Length::Fixed(10.0)),
                    ],
                ])
                .width(Length::Fixed(f.window.width))
                .height(Length::Fixed(f.window.height))
                .clip(true);
                let color = f.color;
                stack![
                    container(Space::new()).width(Length::Fill).height(Length::Fill).style(move |_| container::Style {
                        background: Some(Background::Color(color)),
                        ..Default::default()
                    }),
                    pin(window).x(f.window.x).y(f.window.y),
                    column![Space::new().height(Length::Fill), self.view_frame_dock_band(&f, false)],
                ]
            }
            None => stack![
                wallpapers::wallpaper_view(self.config.wallpaper_id),
                interactive,
                column![Space::new().height(Length::Fill), self.view_home_bottom()],
            ],
        };

        if self.home_edit && self.dragging_home_icon.is_none() && self.home_sheet.is_none() && self.edit_menu_open {
            layers = layers.push(self.view_edit_menu());
        }

        if let Some(open) = &self.open_folder {
            layers = layers.push(self.view_open_folder(open));
        }

        // Drag mode: a "Remove" target at the top + "Done"
        if let Some(ref key) = self.dragging_home_icon {
            let over = self.drag_over_remove;
            let is_widget = key.starts_with("widget:");
            // brought from the App Library: dropping it up here just doesn't add it
            let is_new = self.drag_session.as_ref().is_some_and(|s| s.origin == DropAt::Nowhere);
            let pill = container(
                row![
                    enz_icon("trash-2").size(13.0).tint(if over { Color::WHITE } else { p.danger }).into_element(),
                    text(if over && is_new {
                        "Release to cancel"
                    } else if over {
                        "Release to remove"
                    } else if is_new {
                        "Drag here to cancel"
                    } else if is_widget {
                        "Drag here to remove widget"
                    } else {
                        "Drag here to remove from Home"
                    })
                    .size(12.5)
                    .color(if over { Color::WHITE } else { p.text }),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([8, 16])
            .style(move |_| container::Style {
                background: Some(Background::Color(if over { p.danger } else { p.surface_elevated })),
                border: Border { color: p.danger, width: 1.0, radius: 20.0.into() },
                ..Default::default()
            });
            layers = layers.push(
                container(pill)
                    .padding(Padding { top: top_inset + 4.0, ..Default::default() })
                    .width(Length::Fill)
                    .center_x(Length::Fill),
            );
        }

        // Grabbed-from-drawer placement banner
        if let Some(ref grabbed_id) = self.grabbed_app {
            let app_name = self.find_app(grabbed_id).map(|a| a.name.as_str()).unwrap_or("App");
            let accent = p.accent;
            let banner = container(
                row![
                    enz_icon("plus").size(15.0).tint(Color::WHITE).into_element(),
                    text(format!("Place \"{app_name}\" — tap a spot")).size(12.5).color(Color::WHITE),
                    Space::new().width(Length::Fill),
                    button(text("Add").size(12.0).color(accent))
                        .on_press(Message::PlaceGrabbedEnd)
                        .padding([4, 12])
                        .style(|_, _| button::Style {
                            background: Some(Background::Color(Color::WHITE)),
                            border: Border { radius: 10.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                    button(enz_icon("x").size(13.0).tint(Color::WHITE).into_element())
                        .on_press(Message::CancelGrab)
                        .padding(4)
                        .style(|_, _| button::Style {
                            background: Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.18))),
                            border: Border { radius: 10.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([9, 14])
            .width(Length::Fill)
            .style(move |_| container::Style {
                background: Some(Background::Color(accent)),
                border: Border { radius: 18.0.into(), ..Default::default() },
                ..Default::default()
            });
            layers = layers.push(
                container(banner).padding(Padding { top: top_inset + 4.0, left: 12.0, right: 12.0, bottom: 0.0 }),
            );
        }

        // Floating dragged item follows the finger
        if let (Some(key), Some(pos)) = (&self.dragging_home_icon, self.drag_pos) {
            let g = self.home_grid();
            // the item stays under the finger exactly where it was picked up
            let grab = self.drag_session.as_ref().map_or(Vector::new(g.cell_w / 2.0, g.cell_h / 2.0), |s| s.grab);
            let (tl_x, tl_y) = (pos.x - grab.x, pos.y - grab.y);
            if let Some(uid) = key.strip_prefix("widget:").and_then(|u| u.parse::<u32>().ok()) {
                if let Some(w) = self.find_widget(uid) {
                    let (cw, ch) = w.size.span(g.cols);
                    let size = Size::new(cw as f32 * g.cell_w - CELL_GAP, ch as f32 * g.cell_h - CELL_GAP);
                    let left = (tl_x + CELL_GAP / 2.0).clamp(0.0, crate::screen::w() - size.width);
                    let top = (tl_y + CELL_GAP / 2.0).clamp(0.0, crate::screen::h() - size.height);
                    let lifted = container(self.view_widget(w, size)).style(|_| container::Style {
                        shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.35), offset: Vector::new(0.0, 8.0), blur_radius: 22.0 },
                        ..Default::default()
                    });
                    layers = layers.push(pin(lifted).x(left).y(top));
                }
            } else if self.find_app(key).is_some() || home::is_folder(key) {
                // a little larger while held (Android lifts the icon)
                let base = self.config.icon_size.clamp(40.0, 76.0).min(g.cell_w - 6.0);
                let t = self.drag_session.as_ref().map_or(1., |s| (s.lifted.elapsed().as_secs_f32() / 0.11).min(1.));
                let icon = if self.config.reduce_motion { base } else { base * (1. + 0.06 * (1. - (1. - t).powi(3))) };
                let pad_top = ((g.cell_h - base - if self.config.show_labels { 19.0 } else { 0.0 }) / 2.0).max(0.0);
                let cx = tl_x + g.cell_w / 2.0;
                let cy = tl_y + pad_top + base / 2.0;
                let left = (cx - icon / 2.0).clamp(0.0, crate::screen::w() - icon);
                let top = (cy - icon / 2.0).clamp(0.0, crate::screen::h() - icon);
                let face = match self.find_app(key) {
                    Some(app) => Some(self.home_icon(app, icon)),
                    None => self.folder_icon(key, icon),
                };
                if let Some(face) = face {
                    layers = layers.push(pin(face).x(left).y(top));
                }
            }
        }

        if let Some(undo) = self.home_undo.as_ref().filter(|u| u.available(self)) {
            let action = enz_button(undo.label, Message::UndoRemoval(undo.at))
                .kind(ButtonKind::Accent).into_element();
            // (over an open folder's card)
            let y = self.folder_card_top().map_or(crate::screen::h() - self.nav_inset() - 196., |top| top - 60.0);
            layers = layers.push(pin(container(action).center_x(Length::Fill)).y(y));
        }
        if let Some(splash) = self.view_launch_splash() {
            layers = layers.push(splash);
        }
        // (the banner window draws it over everything while it is open)
        if self.banner_window.is_none()
            && let Some(overlay) = self.view_heads_up_overlay(self.status_bar_h())
        {
            layers = layers.push(overlay);
        }

        if let Some(ref sheet) = self.home_sheet {
            layers = layers.push(self.view_home_sheet(sheet));
        }

        if let Some(ref menu) = self.context_menu {
            layers = layers.push(self.view_context_menu(menu));
        }

        layers.into()
    }

    // ───────────────────────── Sheets: gallery & editor ─────────────────────────

}

// ───────────────────────── Behaviour ─────────────────────────

impl PhoneShell {
    pub(crate) fn utc_offset_sec(&self) -> i64 {
        self.hw.utc_offset_sec as i64
    }

    /// The dock's icon strip on screen: (top, left, width)
    pub(crate) fn dock_strip(&self) -> (f32, f32, f32) {
        match self.home_frame() {
            Some(f) => {
                let side = 10.0 + f.window.x;
                (crate::screen::h() - f.bottom, side, crate::screen::w() - side * 2.0)
            }
            None => {
                let icon = self.dock_icon();
                (crate::screen::h() - self.nav_inset() - DOCK_PAD_BOTTOM - icon - 4.0 - DOCK_PAD_TOP, 10.0, crate::screen::w() - 20.0)
            }
        }
    }

    fn dock_capacity(&self) -> usize {
        (self.config.home_columns as usize).clamp(4, 6)
    }

}

// ───────────────────────── Per-app display size (Control Center) ─────────────────────────

/// UI size presets: (label, virtual-size factor). 0.0 = automatic.
const APP_SCALES: [(&str, f32); 6] = [
    ("Auto", 0.0),
    ("120%", 0.85),
    ("100%", 1.0),
    ("80%", 1.25),
    ("67%", 1.5),
    ("50%", 2.0),
];

impl PhoneShell {
}

/// Two-stop gradient for a contact monogram from a name hash
fn monogram_colors(h: u32) -> (Color, Color) {
    const HUES: [(u8, u8, u8); 8] = [
        (0x0a, 0x84, 0xff),
        (0x5e, 0x5c, 0xe6),
        (0xbf, 0x5a, 0xf2),
        (0xff, 0x37, 0x5f),
        (0xff, 0x9f, 0x0a),
        (0x30, 0xd1, 0x58),
        (0x40, 0xc8, 0xe0),
        (0x8e, 0x8e, 0x93),
    ];
    let (r, g, b) = HUES[(h % 8) as usize];
    let c = Color::from_rgb8(r, g, b);
    let top = Color { r: (c.r + 0.12).min(1.0), g: (c.g + 0.12).min(1.0), b: (c.b + 0.12).min(1.0), a: 1.0 };
    let bottom = Color { r: c.r * 0.82, g: c.g * 0.82, b: c.b * 0.82, a: 1.0 };
    (top, bottom)
}

/// Dock sheet: space above the icons / below them (the gesture area is under them)
const DOCK_PAD_TOP: f32 = 12.0;
/// The page dots / Search pill row
const HOME_TOP_ROW_H: f32 = 30.0;
const DOCK_PAD_BOTTOM: f32 = 20.0;

/// Text drawn straight on the wallpaper (Home icon names): always white with a soft dark
/// shadow, readable on any photo, light or dark, wherever it sits on the screen
pub(crate) fn wallpaper_label<'a, M: 'a>(s: String, size: f32) -> Element<'a, M> {
    let shade = |a: f32| Color::from_rgba(0.0, 0.0, 0.0, a);
    let layer = |c: Color, x: f32, y: f32| -> Element<'a, M> {
        container(text(s.clone()).size(size).color(c).wrapping(iced::widget::text::Wrapping::None))
            .padding(Padding { top: y, left: x, ..Default::default() })
            .into()
    };
    stack![
        layer(shade(0.30), 0.0, 1.6),
        layer(shade(0.30), 1.6, 1.6),
        layer(shade(0.45), 0.8, 1.0),
        layer(shade(0.18), 0.8, 0.0),
        layer(Color::WHITE, 0.8, 0.2),
    ]
    .into()
}

pub(crate) struct Removal {
    before: HomeLayout,
    after: HomeLayout,
    at: Instant,
    label: &'static str,
}

impl Removal {
    fn available(&self, shell: &PhoneShell) -> bool {
        self.at.elapsed() < Duration::from_secs(5)
            && shell.drag_session.is_none()
            && self.after.pages == shell.config.home_pages
            && self.after.cells == shell.config.home_cells
            && self.after.dock == shell.config.dock_ids
            && self.after.folders == shell.config.home_folders
    }
}

pub(crate) struct HomeLayout {
    pages: Vec<Vec<HomeItem>>,
    cells: home::Cells,
    dock: Vec<String>,
    folders: home::Folders,
    page: usize,
}

impl PhoneShell {
    pub(crate) fn home_layout(&self) -> HomeLayout {
        HomeLayout {
            pages: self.config.home_pages.clone(),
            cells: self.config.home_cells.clone(),
            dock: self.config.dock_ids.clone(),
            folders: self.config.home_folders.clone(),
            page: self.page_target,
        }
    }

    pub(crate) fn restore_home_layout(&mut self, layout: HomeLayout) {
        self.config.home_pages = layout.pages;
        self.config.home_cells = layout.cells;
        self.config.dock_ids = layout.dock;
        self.config.home_folders = layout.folders;
        if self.open_folder.as_ref().is_some_and(|o| !self.config.home_folders.contains_key(&o.id)) {
            self.open_folder = None;
        }
        self.home_slide.clear();
        self.page_target = layout.page;
        self.page_pos = layout.page as f32;
        self.page_vel = 0.0;
        desktop_apps::save_config(&self.config);
        self.sync_home_gestures();
    }
}
