//! Home folders: the closed folder's icon, the open folder's card, renaming, and dropping apps
//! into and out of them. A folder sits on Home (or in the dock) as an item named `folder:<n>`;
//! its name and apps are in the settings' `home_folders`.

use super::*;
use iced::widget::column;

/// The folder shown open
#[derive(Debug, Clone)]
pub(crate) struct OpenFolder {
    pub(crate) id: String,
    /// The name being typed
    draft: Option<String>,
    opened: Instant,
    /// How far its apps are scrolled
    offset: f32,
}

#[derive(Debug, Clone)]
pub(crate) enum FolderMsg {
    Open(String),
    Close,
    Rename(String),
    Name(String),
    Done,
    Scrolled(f32),
}

const OPEN_MS: f32 = 250.0;
/// Space around the card, and inside it
const GUTTER: f32 = 12.0;
const CARD_PAD: f32 = 12.0;
const HEADER_H: f32 = 48.0;
const NAME_FIELD: &str = "folder-name";

impl PhoneShell {
    /// A folder's installed apps, in its order
    fn folder_apps(&self, id: &str) -> Vec<&DesktopApp> {
        self.config.home_folders.get(id).map(|f| f.apps.iter().filter_map(|a| self.find_app(a)).collect()).unwrap_or_default()
    }

    /// The folder an app is in
    pub(crate) fn folder_of(&self, app: &str) -> Option<&str> {
        self.config.home_folders.iter().find(|(_, f)| f.apps.iter().any(|a| a == app)).map(|(id, _)| id.as_str())
    }

    /// A closed folder: a rounded square with up to four of its apps, with their notifications
    /// counted together
    pub(crate) fn folder_icon<'a>(&self, id: &str, size: f32) -> Option<Element<'a, Message>> {
        let apps = self.folder_apps(id);
        if apps.is_empty() {
            return None;
        }
        let count: usize = apps.iter().filter_map(|a| self.badge_counts.get(a.id.as_str())).map(|n| *n as usize).sum();
        let plate = self.folder_plate(&apps, size, false);
        Some(self.with_count_badge(plate, count, size))
    }

    /// The folder an app would make with the dragged one, drawn a little larger, with a ring
    pub(crate) fn folder_preview<'a>(&self, target: &str, dragged: &str, size: f32) -> Element<'a, Message> {
        let mut apps = if home::is_folder(target) { self.folder_apps(target) } else { self.find_app(target).into_iter().collect() };
        // (a full folder keeps showing its first four)
        apps.extend(self.find_app(dragged));
        self.folder_plate(&apps, size, true)
    }

    fn folder_plate<'a>(&self, apps: &[&DesktopApp], size: f32, ring: bool) -> Element<'a, Message> {
        let p = self.palette();
        // (the apps' art keeps a margin in its square: the folder's plate the same)
        let cell = size;
        let size = if ring { size } else { (size * 0.9).round() };
        let mini = (size * 0.43).round();
        let gap = (size * 0.03).round();
        let line = |pair: &[&DesktopApp]| {
            pair.iter().fold(row![].spacing(gap), |r, a| {
                r.push(container(self.render_app_badge(a, mini, false)).center_x(Length::Fixed(mini)).center_y(Length::Fixed(mini)))
            })
        };
        let grid = apps.chunks(2).take(2).fold(column![].spacing(gap), |c, pair| c.push(line(pair)));
        let radius = match self.config.icon_shape {
            0 => (size * 0.28).into(),
            shape => Self::icon_shape_radius(shape, size),
        };
        let (fill, accent) = (p.surface_elevated, p.accent);
        // (the first app keeps its corner as more come: the minis start top left)
        let inset = ((size - 2.0 * mini - gap) / 2.0).max(0.0);
        let plate = container(grid)
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .padding(inset)
            .style(move |_| container::Style {
                background: Some(Background::Color(fill)),
                border: Border { radius, color: if ring { accent } else { Color::TRANSPARENT }, width: if ring { 2.0 } else { 0.0 } },
                shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.18), offset: Vector::new(0.0, 1.0), blur_radius: 4.0 },
                ..Default::default()
            });
        container(plate).center_x(Length::Fixed(cell)).center_y(Length::Fixed(cell)).into()
    }

    // ── The open folder ──

    fn folder_columns() -> usize {
        if enzui_theme::text_scale::ui_px(1.0) >= 1.25 { 3 } else { 4 }
    }

    fn folder_cell_h(&self) -> f32 {
        self.config.icon_size.clamp(40.0, 60.0) + enzui_theme::text_scale::ui_px(16.0) + 24.0
    }

    /// The open folder's card on screen, low above the dock (over the keyboard while it's named)
    fn folder_card_rect(&self) -> Option<iced::Rectangle> {
        let open = self.open_folder.as_ref()?;
        // (its size stays while one of its apps is moved)
        let n = self.folder_apps(&open.id).len().max(1);
        let rows = n.div_ceil(Self::folder_columns());
        let bottom = if self.osk_window.is_some() {
            crate::screen::h() - OSK_H - NAV_BAR_H - GUTTER
        } else {
            self.dock_strip().0 - GUTTER
        };
        let top = self.status_bar_h() + GUTTER;
        let h = (HEADER_H + rows.min(5) as f32 * self.folder_cell_h() + 2.0 * CARD_PAD).min(bottom - top);
        Some(iced::Rectangle { x: GUTTER, y: bottom - h, width: crate::screen::w() - 2.0 * GUTTER, height: h })
    }

    pub(super) fn folder_card_top(&self) -> Option<f32> {
        self.folder_card_rect().map(|r| r.y)
    }

    /// Where one of the open folder's apps is on screen
    pub(crate) fn folder_app_rect(&self, app: &str) -> Option<iced::Rectangle> {
        let open = self.open_folder.as_ref()?;
        let card = self.folder_card_rect()?;
        let i = self.folder_apps(&open.id).iter().position(|a| a.id == app)?;
        let cols = Self::folder_columns();
        let (w, h) = ((card.width - 2.0 * CARD_PAD) / cols as f32, self.folder_cell_h());
        Some(iced::Rectangle {
            x: card.x + CARD_PAD + (i % cols) as f32 * w,
            y: card.y + CARD_PAD + HEADER_H + (i / cols) as f32 * h - open.offset,
            width: w,
            height: h,
        })
    }

    /// The place among the open folder's apps under the finger; none outside its card
    pub(crate) fn folder_slot_at(&self, pos: Point) -> Option<usize> {
        let open = self.open_folder.as_ref()?;
        let card = self.folder_card_rect()?;
        // (a little outside still counts: the card doesn't go at the first slip over its edge)
        if !card.expand(12.0).contains(pos) {
            return None;
        }
        let cols = Self::folder_columns();
        let w = (card.width - 2.0 * CARD_PAD) / cols as f32;
        let col = (((pos.x - card.x - CARD_PAD) / w).max(0.0) as usize).min(cols - 1);
        let row = ((pos.y - card.y - CARD_PAD - HEADER_H + open.offset) / self.folder_cell_h()).max(0.0) as usize;
        Some(row * cols + col)
    }

    pub(crate) fn view_open_folder<'a>(&'a self, open: &'a OpenFolder) -> Element<'a, Message> {
        let p = self.palette();
        let t = if self.config.reduce_motion { 1.0 } else { (open.opened.elapsed().as_secs_f32() * 1000.0 / OPEN_MS).min(1.0) };
        let shown = 1.0 - (1.0 - t).powi(3);
        let Some(card) = self.folder_card_rect() else { return Space::new().into() };
        let cols = Self::folder_columns();
        let (cell_w, cell_h) = ((card.width - 2.0 * CARD_PAD) / cols as f32, self.folder_cell_h());
        let icon = self.config.icon_size.clamp(40.0, 60.0);
        let scale = enzui_theme::text_scale::ui_px;
        let name = self.config.home_folders.get(&open.id).map_or("", |f| f.name.as_str());

        let header: Element<'a, Message> = if let Some(draft) = &open.draft {
            row![
                text_input("Folder name", draft)
                    .id(iced::widget::Id::new(NAME_FIELD))
                    .on_input(|s| Message::Folder(FolderMsg::Name(s)))
                    .on_submit(Message::Folder(FolderMsg::Done))
                    // (a name: never autocorrected)
                    .purpose(iced::advanced::input_method::Purpose::Name)
                    .padding([8, 12])
                    .size(scale(16.0))
                    .width(Length::Fill)
                    .style(move |_: &iced::Theme, _| text_input::Style {
                        background: Background::Color(p.surface_alt),
                        border: Border { color: p.accent, width: 1.0, radius: 12.0.into() },
                        icon: p.text_muted,
                        placeholder: p.text_subtle,
                        value: p.text,
                        selection: p.accent_soft,
                    }),
                button(container(text("Done").size(scale(15.0)).color(p.accent)).center_y(Length::Fixed(HEADER_H)))
                    .on_press(Message::Folder(FolderMsg::Done))
                    .padding([0, 12])
                    .style(|_, _| button::Style { background: None, ..Default::default() }),
            ]
            .align_y(Alignment::Center)
            .into()
        } else {
            let (label, ink) = if name.is_empty() { ("Folder name", p.text_muted) } else { (name, p.text) };
            let weight = if name.is_empty() { Weight::Normal } else { Weight::Semibold };
            let title = one_line(label, scale(20.0), ink).font(iced::Font { weight, ..iced::Font::DEFAULT });
            button(
                row![title, enz_icon("pencil").size(16.0).tint(p.text_muted).into_element()]
                    .spacing(12)
                    .height(Length::Fixed(HEADER_H))
                    .align_y(Alignment::Center),
            )
            .on_press(Message::Folder(FolderMsg::Rename(open.id.clone())))
            .padding([0, 12])
            .width(Length::Fill)
            .style(|_, _| button::Style { background: None, ..Default::default() })
            .into()
        };

        let mut grid = column![].width(Length::Fill);
        for line in self.folder_apps(&open.id).chunks(cols) {
            let mut r = row![];
            for app in line {
                let held = self.dragging_home_icon.as_deref() == Some(app.id.as_str()) && self.drag_pos.is_some();
                let art = if held {
                    self.drop_outline_on(Size::new(icon, icon), icon * 0.3, p.text)
                } else {
                    self.with_notif_badge(self.home_icon(app, icon), &app.id, icon)
                };
                let face = column![
                    art,
                    container(one_line(app.name.as_str(), scale(12.0), p.text).center()).width(Length::Fixed(cell_w - 4.0)).clip(true)
                ]
                .spacing(6)
                .align_x(Alignment::Center);
                let target = PressTarget::FolderIcon(app.id.clone());
                r = r.push(
                    mouse_area(
                        container(face)
                            .width(Length::Fixed(cell_w))
                            .height(Length::Fixed(cell_h))
                            .center_x(Length::Fixed(cell_w))
                            .padding(Padding { top: 6.0, ..Default::default() }),
                    )
                    .on_press(Message::PressStart(target.clone()))
                    .on_release(Message::PressRelease(target)),
                );
            }
            grid = grid.push(r);
        }
        let apps = mobile_scroll(grid)
            .on_scroll(|v| Message::Folder(FolderMsg::Scrolled(v.viewport.absolute_offset().y)))
            .width(Length::Fill)
            .height(Length::Fill);
        let radius = 24.0;
        let face = container(column![header, apps])
            .padding(CARD_PAD)
            .width(Length::Fixed(card.width))
            .height(Length::Fixed(card.height))
            .style(move |_| container::Style {
                background: Some(Background::Color(p.surface_elevated)),
                border: Border { color: p.border, width: 1.0, radius: radius.into() },
                shadow: Shadow { color: Color::from_rgba(0.0, 0.0, 0.0, 0.30), offset: Vector::new(0.0, 8.0), blur_radius: 28.0 },
                ..Default::default()
            });
        let scrim = button(Space::new().width(Length::Fill).height(Length::Fill))
            .on_press(Message::Folder(FolderMsg::Close))
            .padding(0)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_, _| button::Style {
                background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.33 * shown))),
                ..Default::default()
            });
        stack![scrim, pin(iced::widget::opaque(face)).x(card.x).y(card.y + (1.0 - shown) * 48.0)].into()
    }

    /// The card is still coming up
    pub(crate) fn folder_opening(&self) -> bool {
        !self.config.reduce_motion && self.open_folder.as_ref().is_some_and(|o| (o.opened.elapsed().as_millis() as f32) < OPEN_MS + 20.0)
    }

    pub(crate) fn show_folder(&mut self, id: &str) {
        if self.config.home_folders.contains_key(id) {
            self.open_folder = Some(OpenFolder { id: id.to_owned(), draft: None, opened: Instant::now(), offset: 0.0 });
            self.context_menu = None;
            self.press_hold = None;
            self.page_drag = None;
            self.sync_home_gestures();
        }
    }

    /// The open folder away (a name being typed is kept)
    pub(crate) fn close_folder(&mut self) {
        if let Some(open) = self.open_folder.take() {
            self.keep_folder_name(&open);
            self.sync_home_gestures();
        }
    }

    fn keep_folder_name(&mut self, open: &OpenFolder) {
        if let Some(draft) = &open.draft
            && let Some(f) = self.config.home_folders.get_mut(&open.id)
        {
            f.name = draft.trim().to_owned();
            desktop_apps::save_config(&self.config);
        }
    }

    /// Back with a folder open: the name being typed goes first, then the folder
    pub(crate) fn folder_back(&mut self) -> bool {
        match self.open_folder.as_mut() {
            Some(open) if open.draft.is_some() => open.draft = None,
            Some(_) => self.close_folder(),
            None => return false,
        }
        true
    }

    pub(crate) fn update_folder(&mut self, msg: FolderMsg) -> Task<Message> {
        match msg {
            FolderMsg::Open(id) => self.show_folder(&id),
            FolderMsg::Close => {
                let naming = self.open_folder.as_ref().is_some_and(|o| o.draft.is_some());
                self.close_folder();
                if naming {
                    return self.close_osk_window();
                }
            }
            FolderMsg::Rename(id) => {
                if self.open_folder.as_ref().is_none_or(|o| o.id != id) {
                    self.show_folder(&id);
                }
                let name = self.config.home_folders.get(&id).map(|f| f.name.clone()).unwrap_or_default();
                if let Some(open) = self.open_folder.as_mut() {
                    open.draft = Some(name);
                }
                let field = iced::widget::Id::new(NAME_FIELD);
                return Task::batch([
                    iced::widget::operation::focus(field.clone()),
                    iced::widget::operation::move_cursor_to_end(field),
                    self.open_osk_window(),
                ]);
            }
            FolderMsg::Name(s) => {
                if let Some(d) = self.open_folder.as_mut().and_then(|o| o.draft.as_mut()) {
                    *d = s.chars().take(40).collect();
                }
            }
            FolderMsg::Done => {
                if let Some(open) = self.open_folder.clone() {
                    self.keep_folder_name(&open);
                }
                if let Some(open) = self.open_folder.as_mut() {
                    open.draft = None;
                }
                return self.close_osk_window();
            }
            FolderMsg::Scrolled(y) => {
                if let Some(open) = self.open_folder.as_mut() {
                    open.offset = y;
                }
            }
        }
        Task::none()
    }

    // ── Dropping into a folder ──

    /// The app or folder the dragged app's icon is centred on (near an icon's edge it moves
    /// aside instead). Worked out from the layout without the dragged app.
    pub(crate) fn folder_target(&self, pos: Point) -> Option<DropAt> {
        let sess = self.drag_session.as_ref()?;
        if home::is_folder(&sess.key) || !matches!(sess.item, HomeItem::App { .. }) {
            return None;
        }
        let g = self.home_grid();
        let current = sess.hover.map(|(t, _)| t);
        let holds = |id: &str| id != sess.key && (home::is_folder(id) || self.find_app(id).is_some());
        let (dock_top, dock_left, dock_w) = self.dock_strip();
        if pos.y >= dock_top {
            let cx = pos.x - sess.grab.x + g.cell_w / 2.0;
            let n = sess.dock.len();
            // the dock as it shows: with a gap where the app would go
            let gap = match sess.applied {
                DropAt::Dock(j) => Some(j),
                _ => None,
            };
            return (0..n).find_map(|k| {
                let at = DropAt::Into { page: None, index: k };
                let near = if current == Some(at) {
                    let slot = dock_w / n as f32;
                    (dock_left + (k as f32 + 0.5) * slot - cx).abs() < slot * 0.5
                } else {
                    let slot = dock_w / (n + usize::from(gap.is_some())) as f32;
                    let shown = k + usize::from(gap.is_some_and(|j| k >= j));
                    (dock_left + (shown as f32 + 0.5) * slot - cx).abs() < slot * 0.24
                };
                (near && holds(&sess.dock[k])).then_some(at)
            });
        }
        let page = self.page_target;
        let items = sess.pages.get(page)?;
        home::layout_page(items, &sess.cells, g.cols, g.rows).0.into_iter().find_map(|pl| {
            let HomeItem::App { id } = &items[pl.index] else { return None };
            // already moved aside for it: this is its own cell now
            if sess.applied == (DropAt::Cell { page, col: pl.col, row: pl.row }) || !holds(id) {
                return None;
            }
            let r = g.rect(&pl);
            let off = Point::new(pos.x - sess.grab.x, pos.y - sess.grab.y).distance(Point::new(r.x, r.y));
            let at = DropAt::Into { page: Some(page), index: pl.index };
            (off < g.cell_w * if current == Some(at) { 0.45 } else { 0.28 }).then_some(at)
        })
    }

    /// The dragged app would go into this item now
    pub(crate) fn folder_previewed(&self, page: Option<usize>, index: usize) -> Option<&str> {
        self.drag_session.as_ref().filter(|s| s.applied == DropAt::Into { page, index }).map(|s| s.key.as_str())
    }

    /// The drop: into the folder at `page` / `index`, or into a new one with the app there.
    /// Returns a new folder's id.
    pub(super) fn commit_into(&mut self, app: String, page: Option<usize>, index: usize) -> Option<String> {
        let target = match page {
            Some(p) => self.config.home_pages.get(p)?.get(index)?.key(),
            None => self.config.dock_ids.get(index)?.clone(),
        };
        if let Some(f) = self.config.home_folders.get_mut(&target) {
            f.apps.push(app);
            return None;
        }
        self.config.next_widget_uid += 1;
        let id = format!("{}{}", home::FOLDER_PREFIX, self.config.next_widget_uid);
        self.config.home_folders.insert(id.clone(), home::Folder { name: String::new(), apps: vec![target.clone(), app] });
        home::rename_item(&mut self.config.home_pages, &mut self.config.home_cells, &mut self.config.dock_ids, &target, &id);
        Some(id)
    }
}
