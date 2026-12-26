//! Dragging icons and widgets on Home: picking up, displacing, dropping, page flips, resizing

use super::*;

impl PhoneShell {
    /// Pick up a Home Screen or dock item under the finger
    pub(crate) fn begin_home_drag(&mut self, key: String, finger: Point, from_long_press: bool) {
        // every item pinned to the cell it shows in (a layout from before cells existed)
        self.normalize_home();
        let g = self.home_grid();
        let mut pages = self.config.home_pages.clone();
        let mut cells = self.config.home_cells.clone();
        let mut dock = self.config.dock_ids.clone();
        let mut folders = self.config.home_folders.clone();
        let mut folder = None;
        let found = pages.iter().enumerate().find_map(|(pi, items)| {
            let pl = home::layout_page(items, &cells, g.cols, g.rows)
                .0
                .into_iter()
                .find(|pl| items[pl.index].key() == key)?;
            Some((pi, pl, items[pl.index].clone()))
        });
        let (item, origin, grab) = if let Some((pi, pl, item)) = found {
            let r = g.rect(&pl);
            pages[pi].retain(|it| it.key() != key);
            cells.remove(&key);
            (
                item,
                DropAt::Cell { page: pi, col: pl.col, row: pl.row },
                Vector::new((finger.x - r.x).clamp(0.0, r.width), (finger.y - r.y).clamp(0.0, r.height)),
            )
        } else if let Some(i) = dock.iter().position(|d| *d == key) {
            dock.remove(i);
            (HomeItem::App { id: key.clone() }, DropAt::Dock(i), Vector::new(g.cell_w / 2.0, g.cell_h * 0.4))
        } else if let Some(id) = self.folder_of(&key).map(str::to_owned)
            && let Some(f) = folders.get_mut(&id)
            && let Some(i) = f.apps.iter().position(|a| *a == key)
        {
            f.apps.remove(i);
            folder = Some(id);
            (HomeItem::App { id: key.clone() }, DropAt::Folder(i), Vector::new(g.cell_w / 2.0, g.cell_h * 0.4))
        } else {
            return;
        };
        let span = item.span(g.cols);
        self.drag_session = Some(DragSession {
            lifted: Instant::now(),
            original: self.home_layout(),
            key: key.clone(),
            item,
            span,
            grab,
            pages,
            cells,
            dock,
            folders,
            folder,
            origin,
            applied: origin,
            hover: None,
            start: finger,
            moved: false,
            from_long_press,
        });
        self.dragging_home_icon = Some(key);
        self.drag_pos = Some(finger);
        self.widget_drag_candidate = None;
        self.drag_over_remove = false;
        self.edge_hover = None;
        self.jiggle_phase = 0.0;
        self.sync_home_gestures();
    }

    /// Pick up an app from the App Library: one already on Home / the dock is moved (one icon
    /// per app), else a new icon follows the finger and lands where it is let go
    pub(crate) fn begin_new_drag(&mut self, id: String, finger: Point) {
        self.normalize_home();
        let on_home = self.folder_of(&id).is_some()
            || self.config.dock_ids.iter().any(|d| *d == id)
            || self.config.home_pages.iter().flatten().any(|it| matches!(it, HomeItem::App { id: x } if *x == id));
        let g = self.home_grid();
        if on_home {
            self.begin_home_drag(id, finger, false);
        } else {
            self.drag_session = Some(DragSession {
                lifted: Instant::now(),
                original: self.home_layout(),
                key: id.clone(),
                item: HomeItem::App { id: id.clone() },
                span: (1, 1),
                grab: Vector::new(g.cell_w / 2.0, g.cell_h * 0.4),
                pages: self.config.home_pages.clone(),
                cells: self.config.home_cells.clone(),
                dock: self.config.dock_ids.clone(),
                folders: self.config.home_folders.clone(),
                folder: None,
                origin: DropAt::Nowhere,
                applied: DropAt::Nowhere,
                hover: None,
                start: finger,
                moved: true,
                from_long_press: false,
            });
            self.dragging_home_icon = Some(id);
            self.drag_pos = Some(finger);
            self.widget_drag_candidate = None;
            self.drag_over_remove = false;
            self.edge_hover = None;
            self.jiggle_phase = 0.0;
        }
        if let Some(sess) = self.drag_session.as_mut() {
            sess.moved = true;
        }
        bridge::send_command(&BridgeCommand::Haptic { ms: 12 });
        self.sync_home_gestures();
    }

    /// Screen rect of a Home Screen item on the page shown, or of a dock icon (long-press menus
    /// pop up next to it)
    pub(crate) fn icon_anchor(&self, key: &str) -> Option<iced::Rectangle> {
        if let Some((pi, r)) = self.shown_cells().get(key)
            && *pi == self.page_target
        {
            if key.starts_with("widget:") {
                return Some(*r);
            }
            // the icon inside its cell (as `home_app_tile` lays it out)
            let icon = self.config.icon_size.clamp(40.0, 76.0).min(r.width - 6.0);
            let label = if self.config.show_labels { 19.0 } else { 0.0 };
            let top = r.y + ((r.height - icon - label) / 2.0).max(0.0);
            return Some(iced::Rectangle { x: r.x + (r.width - icon) / 2.0, y: top, width: icon, height: icon + label });
        }
        if let Some(r) = self.folder_app_rect(key) {
            return Some(r);
        }
        let i = self.config.dock_ids.iter().position(|d| d == key)?;
        let (top, left, w) = self.dock_strip();
        let n = self.config.dock_ids.len().max(1) as f32;
        let icon = self.dock_icon();
        let cx = left + (i as f32 + 0.5) * w / n;
        Some(iced::Rectangle { x: cx - icon / 2.0, y: top + 6.0, width: icon, height: icon })
    }

    /// Show the dragged item at `at`. Taken cells are only cleared with `displace`. False when
    /// it can't go there.
    pub(crate) fn apply_drop(&mut self, at: DropAt, displace: bool) -> bool {
        let g = self.home_grid();
        let Some(sess) = self.drag_session.as_mut() else { return false };
        let mut pages = sess.pages.clone();
        let mut cells = sess.cells.clone();
        let mut dock = sess.dock.clone();
        let mut folders = sess.folders.clone();
        match at {
            DropAt::Cell { page, col, row } => {
                while pages.len() <= page {
                    pages.push(Vec::new());
                }
                let mut items = pages[page].clone();
                items.push(sess.item.clone());
                if home::block_free(&items, &cells, &sess.key, sess.span, (col, row), g.cols, g.rows) {
                    cells.insert(sess.key.clone(), (col, row));
                } else if displace {
                    let prefer = match sess.origin {
                        DropAt::Cell { page: op, col, row } if op == page => Some((col, row)),
                        _ => None,
                    };
                    match home::place_displacing(&items, &cells, &sess.key, sess.span, (col, row), prefer, g.cols, g.rows) {
                        Some(out) => cells.extend(out),
                        // no room to make there: the free cell nearest to it
                        None => {
                            let rest: Vec<HomeItem> = items.iter().filter(|it| it.key() != sess.key).cloned().collect();
                            let Some(free) = home::nearest_free(&rest, &cells, sess.span, (col, row), g.cols, g.rows) else {
                                return false;
                            };
                            cells.insert(sess.key.clone(), free);
                        }
                    }
                } else {
                    return false;
                }
                pages[page] = items;
            }
            DropAt::Dock(i) => {
                if !matches!(sess.item, HomeItem::App { .. }) {
                    return false;
                }
                dock.insert(i.min(dock.len()), sess.key.clone());
            }
            // shown on the item it would go into; it goes in at the drop
            DropAt::Into { .. } => {
                if !displace {
                    return false;
                }
            }
            DropAt::Folder(i) => {
                let Some(f) = sess.folder.as_ref().and_then(|id| folders.get_mut(id)) else { return false };
                f.apps.insert(i.min(f.apps.len()), sess.key.clone());
            }
            DropAt::Nowhere => {}
        }
        sess.applied = at;
        // what moves slides there from where it is shown now
        let before = self.shown_cells();
        self.config.home_pages = pages;
        self.config.home_cells = cells;
        self.config.dock_ids = dock;
        self.config.home_folders = folders;
        let after = self.shown_cells();
        let now = Instant::now();
        let key = self.dragging_home_icon.clone().unwrap_or_default();
        for (k, (pi, r)) in &after {
            if *k == key {
                continue;
            }
            if let Some((pb, rb)) = before.get(k)
                && pb == pi
                && (rb.x != r.x || rb.y != r.y)
            {
                self.start_slide(k, Point::new(rb.x, rb.y), now);
            }
        }
        true
    }

    /// Every Home Screen item's page and rectangle as laid out now
    pub(crate) fn shown_cells(&self) -> HashMap<String, (usize, iced::Rectangle)> {
        let g = self.home_grid();
        let mut out = HashMap::new();
        for (pi, items) in self.config.home_pages.iter().enumerate() {
            for pl in home::layout_page(items, &self.config.home_cells, g.cols, g.rows).0 {
                out.insert(items[pl.index].key(), (pi, g.rect(&pl)));
            }
        }
        out
    }

    /// Where an item that is making room is drawn (it slides from its old cell to `target`)
    pub(crate) fn slide_pos(&self, key: &str, target: Point) -> Point {
        self.slide_state(key, target).0
    }

    fn start_slide(&mut self, key: &str, old: Point, now: Instant) {
        if self.config.reduce_motion { return; }
        let (from, velocity) = self.slide_state(key, old);
        self.home_slide.insert(key.to_owned(), (from, velocity, now));
    }

    // Carry the current derivative into a reversal before the old cell settles.
    fn slide_state(&self, key: &str, target: Point) -> (Point, Vector) {
        let Some(&(from, velocity, start)) = self.home_slide.get(key) else {
            return (target, Vector::ZERO);
        };
        let duration = SLIDE_MS / 1000.;
        let t = (start.elapsed().as_secs_f32() / duration).min(1.);
        let delta = target - from;
        let pos = from + delta * (t * t * (3. - 2. * t)) + velocity * (duration * t * (1. - t).powi(2));
        let speed = delta * (6. * t * (1. - t) / duration) + velocity * ((1. - t) * (1. - 3. * t));
        (pos, speed)
    }

    /// Frame tick while items slide
    pub(crate) fn home_slide_tick(&mut self) {
        let done = Duration::from_millis(SLIDE_MS as u64 + 20);
        self.home_slide.retain(|_, (_, _, t0)| t0.elapsed() < done);
    }

    /// Where the finger points the dragged item
    pub(crate) fn drop_target(&self, pos: Point) -> Option<DropAt> {
        let sess = self.drag_session.as_ref()?;
        if let Some(at) = self.folder_target(pos) {
            return Some(at);
        }
        let g = self.home_grid();
        let (dock_top, dock_left, dock_w) = self.dock_strip();
        if pos.y >= dock_top {
            if !matches!(sess.item, HomeItem::App { .. }) || sess.dock.len() >= self.dock_capacity() {
                return None;
            }
            // after every dock icon whose centre is left of the finger (as the dock is laid out
            // without the dragged icon, so the answer doesn't flip as the icons make room)
            let n = sess.dock.len().max(1) as f32;
            let i = (0..sess.dock.len())
                .filter(|&k| dock_left + (k as f32 + 0.5) * dock_w / n < pos.x)
                .count();
            return Some(DropAt::Dock(i));
        }
        let page = self.page_target;
        let (w, h) = sess.span;
        let fx = (pos.x - sess.grab.x - g.left) / g.cell_w;
        let fy = (pos.y - sess.grab.y - g.top) / g.cell_h;
        // stay on the current cell until the item is clearly over another one (no flicker
        // on a cell border)
        if let Some((DropAt::Cell { page: p, col, row }, _)) = sess.hover
            && p == page
            && (fx - col as f32).abs() < 0.68
            && (fy - row as f32).abs() < 0.68
        {
            return Some(DropAt::Cell { page, col, row });
        }
        let col = fx.round().clamp(0.0, g.cols.saturating_sub(w) as f32) as usize;
        let row = fy.round().clamp(0.0, g.rows.saturating_sub(h) as f32) as usize;
        Some(DropAt::Cell { page, col, row })
    }

    pub(crate) fn home_drag_move(&mut self, pos: Point) -> Task<Message> {
        if self.drag_session.is_none() {
            return Task::none();
        }
        self.drag_pos = Some(pos);
        if let Some(sess) = self.drag_session.as_mut()
            && !sess.moved
            && pos.distance(sess.start) > 12.0
        {
            sess.moved = true;
            // a long press that turns into a drag: the menu it would open stays shut
            self.context_menu = None;
        }
        // in the open folder it changes places; past its edge the folder makes way for Home
        if self.open_folder.is_some() {
            if !self.drag_session.as_ref().is_some_and(|s| s.moved) {
                return Task::none();
            }
            if let Some(i) = self.folder_slot_at(pos) {
                let last = self.drag_session.as_ref().and_then(|s| s.folders.get(s.folder.as_ref()?)).map_or(0, |f| f.apps.len());
                let at = DropAt::Folder(i.min(last));
                if self.drag_session.as_ref().is_some_and(|s| s.applied != at) && self.apply_drop(at, true) {
                    bridge::send_command(&BridgeCommand::Haptic { ms: 6 });
                }
                return Task::none();
            }
            self.open_folder = None;
        }
        // Remove target pill at the top: only the strip it sits on, so the first row of
        // icons under it stays easy to drop onto
        let top = self.status_bar_h();
        if pos.y <= top + 30.0 {
            if !self.drag_over_remove {
                self.drag_over_remove = true;
                bridge::send_command(&BridgeCommand::Haptic { ms: 10 });
            }
            return Task::none();
        }
        self.drag_over_remove = false;

        // Hover near a side edge flips pages (handled in JiggleTick)
        let (dock_top, _, _) = self.dock_strip();
        let dir = if pos.y >= dock_top {
            0
        } else if pos.x < 24.0 {
            -1
        } else if pos.x > crate::screen::w() - 24.0 {
            1
        } else {
            0
        };
        if dir == 0 {
            self.edge_hover = None;
        } else if self.edge_hover.map(|(d, _)| d != dir).unwrap_or(true) {
            self.edge_hover = Some((dir, Instant::now()));
        }

        let target = self.drop_target(pos);
        let Some(sess) = self.drag_session.as_mut() else { return Task::none() };
        let prev = sess.hover.map(|(t, _)| t);
        if target == prev {
            return Task::none();
        }
        sess.hover = target.map(|t| (t, Instant::now()));
        let applied = sess.applied;
        let origin = sess.origin;
        if let Some(t) = target
            && t != applied
            && self.apply_drop(t, false)
        {
            bridge::send_command(&BridgeCommand::Haptic { ms: 6 });
        } else if matches!(applied, DropAt::Into { .. }) && target != Some(applied) {
            // off the app it was over: no folder after all
            self.apply_drop(origin, true);
        }
        Task::none()
    }

    /// Called from JiggleTick while dragging: flip pages when hovering a side edge, and make
    /// room once the finger has rested over taken cells
    pub(crate) fn drag_edge_flip(&mut self) -> Task<Message> {
        if let Some(sess) = &self.drag_session
            && let Some((t, since)) = sess.hover
            && t != sess.applied
            && since.elapsed() >= if matches!(t, DropAt::Into { .. }) { FOLDER_DWELL } else { DISPLACE_DWELL }
        {
            if self.apply_drop(t, true) {
                bridge::send_command(&BridgeCommand::Haptic { ms: 10 });
            }
            // once per spot: tried again only when the finger moves on
            if let Some(sess) = self.drag_session.as_mut() {
                sess.hover = Some((t, Instant::now() + Duration::from_secs(3600)));
            }
        }
        let Some((dir, since)) = self.edge_hover else { return Task::none() };
        if since.elapsed() < Duration::from_millis(450) {
            return Task::none();
        }
        let page = self.page_target;
        let dest = page as i32 + dir;
        let Some(sess) = self.drag_session.as_mut() else { return Task::none() };
        // one empty page past the last one to drop onto (Android)
        let last_used = sess.pages.iter().rposition(|p| !p.is_empty()).unwrap_or(0);
        if dest < 0 || dest as usize > last_used + 1 {
            self.edge_hover = None;
            return Task::none();
        }
        let dest = dest as usize;
        while sess.pages.len() <= dest {
            sess.pages.push(Vec::new());
        }
        while self.config.home_pages.len() <= dest {
            self.config.home_pages.push(Vec::new());
        }
        sess.hover = None;
        self.edge_hover = Some((dir, Instant::now()));
        bridge::send_command(&BridgeCommand::Haptic { ms: 12 });
        let t = self.go_to_page(dest);
        if let Some(pos) = self.drag_pos {
            let _ = self.home_drag_move(pos);
        }
        t
    }

    pub(crate) fn home_drag_end(&mut self) -> Task<Message> {
        let Some(sess) = self.drag_session.as_ref() else {
            self.dragging_home_icon = None;
            self.drag_pos = None;
            return Task::none();
        };
        let (hover, applied, origin, moved, menu) =
            (sess.hover.map(|(t, _)| t), sess.applied, sess.origin, sess.moved, sess.from_long_press);
        let key = sess.key.clone();
        let mut open_menu = false;
        if self.drag_over_remove {
            // the snapshot is the layout without it
            let sess = self.drag_session.as_ref().unwrap();
            self.config.home_pages = sess.pages.clone();
            self.config.home_cells = sess.cells.clone();
            self.config.dock_ids = sess.dock.clone();
            self.config.home_folders = sess.folders.clone();
            bridge::send_command(&BridgeCommand::Haptic { ms: 20 });
        } else if !moved {
            if applied != origin {
                self.apply_drop(origin, true);
            }
            open_menu = menu;
        } else if let Some(DropAt::Into { page, index }) = hover.filter(|t| *t != applied)
            && !self.config_item_at(page, index).is_some_and(home::is_folder)
        {
            // let go over an app before the folder showed: back where it was, never a silent
            // change (one new to Home still lands, next to it)
            let near = match (origin, page) {
                (DropAt::Nowhere, Some(p)) => self
                    .config_item_at(page, index)
                    .and_then(|id| self.config.home_cells.get(id))
                    .map(|&(col, row)| DropAt::Cell { page: p, col, row }),
                _ => None,
            };
            self.apply_drop(near.unwrap_or(origin), true);
        } else {
            // let go over taken cells before they made room: make room now
            if let Some(t) = hover
                && t != applied
                && self.apply_drop(t, true)
            {
                bridge::send_command(&BridgeCommand::Haptic { ms: 10 });
            }
        }
        let session = self.drag_session.take();
        let mut new_folder = None;
        let mut undo = "Undo removal";
        let removed = session.filter(|s| match s.applied {
            _ if self.drag_over_remove => s.origin != DropAt::Nowhere,
            DropAt::Into { page, index } => {
                new_folder = self.commit_into(s.key.clone(), page, index);
                undo = "Undo folder";
                new_folder.is_some()
            }
            _ => false,
        });
        self.tidy_folders();
        self.dragging_home_icon = None;
        self.drag_pos = None;
        self.drag_over_remove = false;
        self.edge_hover = None;
        self.normalize_home();
        if open_menu {
            if key.starts_with("widget:") {
                // the widget's menu is already open
            } else {
                self.menu_anchor = self.icon_anchor(&key);
                self.context_menu = Some(ContextMenu::AppInfo(key));
            }
        }
        self.sync_home_gestures();
        // (a new folder opens, its name asked for)
        if let Some(id) = &new_folder {
            self.show_folder(id);
        }
        removed.map_or_else(Task::none, |s| self.offer_undo(s.original, undo))
    }

    /// The app or folder at a place of a page (none: of the dock) of the layout without the
    /// dragged item
    fn config_item_at(&self, page: Option<usize>, index: usize) -> Option<&str> {
        let sess = self.drag_session.as_ref()?;
        match page {
            Some(p) => match sess.pages.get(p)?.get(index)? {
                HomeItem::App { id } => Some(id),
                HomeItem::Widget(_) => None,
            },
            None => sess.dock.get(index).map(String::as_str),
        }
    }

    /// Put the app picked in the App Library on `page`, in the free cell nearest `near` (or on
    /// a new page when this one is full)
    pub(crate) fn place_grabbed(&mut self, page: usize, near: (usize, usize)) -> Task<Message> {
        let Some(id) = self.grabbed_app.take() else { return Task::none() };
        self.normalize_home();
        let g = self.home_grid();
        for pg in self.config.home_pages.iter_mut() {
            pg.retain(|it| !matches!(it, HomeItem::App { id: x } if *x == id));
        }
        self.config.home_cells.remove(&id);
        for f in self.config.home_folders.values_mut() {
            f.apps.retain(|a| *a != id);
        }
        self.tidy_folders();
        while self.config.home_pages.len() <= page {
            self.config.home_pages.push(Vec::new());
        }
        let spot = home::nearest_free(&self.config.home_pages[page], &self.config.home_cells, (1, 1), near, g.cols, g.rows);
        match spot {
            Some(at) => {
                self.config.home_cells.insert(id.clone(), at);
                self.config.home_pages[page].push(HomeItem::App { id });
            }
            None => {
                let next = self.config.home_pages.iter().skip(page + 1).position(|pg| {
                    home::nearest_free(pg, &self.config.home_cells, (1, 1), (0, 0), g.cols, g.rows).is_some()
                });
                let dest = next.map_or(self.config.home_pages.len(), |i| page + 1 + i);
                if dest >= self.config.home_pages.len() {
                    self.config.home_pages.push(Vec::new());
                }
                self.config.home_pages[dest].push(HomeItem::App { id });
            }
        }
        self.normalize_home();
        bridge::send_command(&BridgeCommand::Haptic { ms: 14 });
        self.sync_home_gestures();
        Task::none()
    }

    /// Drop a drag that was interrupted (lock, Home, Back, an app opening): the item goes
    /// back where it was
    pub(crate) fn abort_home_drag(&mut self) {
        self.widget_drag_candidate = None;
        self.widget_resize = None;
        let Some(session) = self.drag_session.take() else { return };
        self.press_hold = None;
        self.page_drag = None;
        self.dragging_home_icon = None;
        self.drag_pos = None;
        self.drag_over_remove = false;
        self.edge_hover = None;
        self.restore_home_layout(session.original);
    }

    /// A widget's new size, where it is: what is now under it moves to the nearest free cells
    /// (or on to the next page when the page is full)
    pub(crate) fn resize_widget_in_place(&mut self, uid: u32, size: WidgetSize) {
        self.normalize_home();
        let g = self.home_grid();
        let key = format!("widget:{uid}");
        let Some(pi) = self.config.home_pages.iter().position(|pg| pg.iter().any(|it| it.key() == key)) else { return };
        let at = self.config.home_cells.get(&key).copied().unwrap_or((0, 0));
        if let Some(w) = self.find_widget_mut(uid) {
            w.size = size;
        }
        let (w, h) = size.span(g.cols);
        let at = (at.0.min(g.cols.saturating_sub(w)), at.1.min(g.rows.saturating_sub(h)));
        let items = self.config.home_pages[pi].clone();
        let before = self.shown_cells();
        match home::place_displacing(&items, &self.config.home_cells, &key, (w, h), at, None, g.cols, g.rows) {
            Some(out) => self.config.home_cells.extend(out),
            // no room on the page: it keeps its cell and what doesn't fit moves on a page
            None => {
                self.config.home_cells.insert(key.clone(), at);
                let first = self.config.home_pages[pi].iter().position(|it| it.key() == key).unwrap_or(0);
                let mut order = vec![first];
                order.extend((0..items.len()).filter(|i| *i != first));
                self.config.home_pages[pi] = order.into_iter().map(|i| items[i].clone()).collect();
            }
        }
        self.normalize_home();
        let after = self.shown_cells();
        let now = Instant::now();
        for (k, (p, r)) in &after {
            if let Some((pb, rb)) = before.get(k)
                && pb == p
                && *k != key
                && (rb.x != r.x || rb.y != r.y)
            {
                self.start_slide(k, Point::new(rb.x, rb.y), now);
            }
        }
    }

    /// iOS-style "−" badge shown on icons and widgets in edit mode
    /// Page rect a widget of `size` would take with its top-left at `at` (kept on screen)
    pub(crate) fn resize_rect(&self, at: iced::Rectangle, size: WidgetSize) -> iced::Rectangle {
        let g = self.home_grid();
        let (c, r) = size.span(g.cols);
        let (w, h) = (c as f32 * g.cell_w, r as f32 * g.cell_h);
        let x = at.x.min(g.left + g.cols as f32 * g.cell_w - w).max(g.left);
        iced::Rectangle { x, y: at.y, width: w, height: h }
    }

    /// Size whose bottom-right corner is nearest to the dragged corner
    pub(crate) fn resize_target(&self, rect: iced::Rectangle, origin: Option<Point>, cur: Point) -> WidgetSize {
        let d = origin.map(|o| Vector::new(cur.x - o.x, cur.y - o.y)).unwrap_or(Vector::new(0.0, 0.0));
        let corner = Point::new(rect.x + rect.width + d.x, rect.y + rect.height + d.y);
        WidgetSize::ALL
            .into_iter()
            .min_by(|a, b| {
                let ra = self.resize_rect(rect, *a);
                let rb = self.resize_rect(rect, *b);
                let da = Point::new(ra.x + ra.width, ra.y + ra.height).distance(corner);
                let db = Point::new(rb.x + rb.width, rb.y + rb.height).distance(corner);
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap_or(WidgetSize::Small)
    }

    /// Edit mode: the corner handle that resizes a widget by dragging (Pixel)
    pub(crate) fn resize_handle<'a>(&self, uid: u32, rect: iced::Rectangle) -> Element<'a, Message> {
        let p = self.palette();
        let active = self.widget_resize.map(|r| r.0 == uid).unwrap_or(false);
        let bg = if active { p.accent } else { Color::from_rgba(0.93, 0.93, 0.95, 0.95) };
        let ink = if active { Color::WHITE } else { Color::BLACK };
        mouse_area(
            container(enz_icon("move-diagonal-2").size(13.0).tint(ink).into_element())
                .width(Length::Fixed(26.0))
                .height(Length::Fixed(26.0))
                .center_x(Length::Fixed(26.0))
                .center_y(Length::Fixed(26.0))
                .style(move |_| container::Style {
                    background: Some(Background::Color(bg)),
                    border: Border { radius: 13.0.into(), ..Default::default() },
                    shadow: Shadow {
                        color: Color::from_rgba(0.0, 0.0, 0.0, 0.25),
                        offset: Vector::new(0.0, 1.0),
                        blur_radius: 4.0,
                    },
                    ..Default::default()
                }),
        )
        .on_press(Message::WidgetResizeStart(uid, rect))
        .into()
    }
}
