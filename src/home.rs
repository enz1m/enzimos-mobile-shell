//! enzUI mobile Home Screen model: pages of apps + resizable widgets on a flow grid.
//!
//! Model (inspired by iOS 17–26 and Pixel/Android 16, done the enzUI way):
//! * A page is a list of [`HomeItem`]s, each pinned to a grid cell ([`Cells`], Android /
//!   Pixel): an item stays where it was put, holes are allowed, and nothing reflows when
//!   something else moves or goes. Items without a cell (new apps) take the first free
//!   block (row-major). Dropping onto taken cells moves the items there to the nearest
//!   free cells ([`place_displacing`]).
//! * Widgets come in three sizes on the grid: Small (2×2 cells), Medium (full width × 2)
//!   and Large (full width × 4). Every widget instance has its own options (Edit Widget).
//! * Data for live widgets (weather, system stats) lives here too.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use iced::widget::canvas::{self, Path, Stroke};
use iced::{Color, Point, Radians, Rectangle, Renderer, Size, Theme, mouse};
use serde::{Deserialize, Serialize};

mod drawing;
mod stats;
mod weather;
pub use drawing::*;
pub use stats::*;
pub use shell_time::*;
pub use weather::*;

// ───────────────────────────── Model ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetKind {
    Clock,
    Weather,
    Calendar,
    Battery,
    System,
    Note,
    Toggles,
    Music,
    Contacts,
    /// iOS Smart Stack: several widgets in one slot, swipe vertically to flip
    Stack,
}

impl WidgetOptions {
    /// Members a stack can show (never itself), falling back to the defaults if emptied
    pub fn stack_members(&self) -> Vec<WidgetKind> {
        let v: Vec<WidgetKind> = self.stack.iter().copied().filter(|k| *k != WidgetKind::Stack).collect();
        if v.is_empty() { WidgetOptions::default().stack } else { v }
    }

    pub fn stack_current(&self) -> WidgetKind {
        let m = self.stack_members();
        m[self.stack_index % m.len()]
    }
}

impl WidgetKind {
    pub const ALL: [WidgetKind; 10] = [
        WidgetKind::Stack,
        WidgetKind::Music,
        WidgetKind::Contacts,
        WidgetKind::Clock,
        WidgetKind::Weather,
        WidgetKind::Calendar,
        WidgetKind::Battery,
        WidgetKind::System,
        WidgetKind::Note,
        WidgetKind::Toggles,
    ];

    pub fn title(self) -> &'static str {
        match self {
            WidgetKind::Clock => "Clock",
            WidgetKind::Weather => "Weather",
            WidgetKind::Calendar => "Calendar",
            WidgetKind::Battery => "Batteries",
            WidgetKind::System => "System",
            WidgetKind::Note => "Note",
            WidgetKind::Toggles => "Quick Toggles",
            WidgetKind::Music => "Now Playing",
            WidgetKind::Contacts => "Favourites",
            WidgetKind::Stack => "Smart Stack",
        }
    }

    pub fn blurb(self) -> &'static str {
        match self {
            WidgetKind::Clock => "Analog or digital time, world clock",
            WidgetKind::Weather => "Current conditions and forecast",
            WidgetKind::Calendar => "Today, this week or the month",
            WidgetKind::Battery => "Charge level and connectivity",
            WidgetKind::System => "CPU, memory and suspended apps",
            WidgetKind::Note => "A note pinned to your Home Screen",
            WidgetKind::Toggles => "Wi-Fi, Bluetooth, torch & more",
            WidgetKind::Music => "Control music from any player",
            WidgetKind::Contacts => "Call or text the people you talk to most",
            WidgetKind::Stack => "Several widgets in one spot; swipe to flip",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            WidgetKind::Clock => "clock",
            WidgetKind::Weather => "cloud-sun",
            WidgetKind::Calendar => "calendar",
            WidgetKind::Battery => "battery-charging",
            WidgetKind::System => "cpu",
            WidgetKind::Note => "sticky-note",
            WidgetKind::Toggles => "layout-grid",
            WidgetKind::Music => "music",
            WidgetKind::Contacts => "users",
            WidgetKind::Stack => "layers",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetSize {
    Small,
    Medium,
    Large,
}

impl WidgetSize {
    pub const ALL: [WidgetSize; 3] = [WidgetSize::Small, WidgetSize::Medium, WidgetSize::Large];

    /// Cell span (cols, rows) on a grid with `cols` columns
    pub fn span(self, cols: usize) -> (usize, usize) {
        match self {
            WidgetSize::Small => (2.min(cols), 2),
            WidgetSize::Medium => (cols, 2),
            WidgetSize::Large => (cols, 4),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            WidgetSize::Small => "Small",
            WidgetSize::Medium => "Medium",
            WidgetSize::Large => "Large",
        }
    }
}

/// Per-widget settings ("Edit Widget"). One flat struct keeps the JSON stable and simple.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetOptions {
    /// Clock: analog face instead of digital
    pub analog: bool,
    /// Clock/Calendar: 24-hour time
    pub h24: bool,
    /// Clock: second city (index into CITIES, None = off)
    pub world_city: Option<usize>,
    /// Weather: city index into CITIES (older widgets; `place` wins when set)
    pub city: usize,
    /// Weather: the place it shows (searched)
    pub place: Option<Place>,
    pub fahrenheit: bool,
    /// Calendar: week starts Monday
    pub week_monday: bool,
    /// Note text
    pub note: String,
    /// Tinted: filled with the accent instead of the glass material
    pub tinted: bool,
    /// Weather: the card takes the colours of the sky (off: the glass material)
    pub sky: bool,
    /// Favourites: tapping a person opens a message instead of calling
    pub contact_message: bool,
    /// Smart Stack members (in order) and the one showing
    pub stack: Vec<WidgetKind>,
    pub stack_index: usize,
}

impl Default for WidgetOptions {
    fn default() -> Self {
        Self {
            analog: false,
            h24: true,
            world_city: None,
            city: 0,
            place: None,
            fahrenheit: false,
            week_monday: true,
            note: "Tap and hold, then Edit Widget to write a note.".to_owned(),
            tinted: false,
            sky: true,
            contact_message: false,
            stack: vec![WidgetKind::Weather, WidgetKind::Calendar, WidgetKind::Battery, WidgetKind::Music],
            stack_index: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WidgetInstance {
    pub uid: u32,
    pub kind: WidgetKind,
    pub size: WidgetSize,
    #[serde(default)]
    pub opts: WidgetOptions,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HomeItem {
    App { id: String },
    Widget(WidgetInstance),
}

impl HomeItem {
    /// Stable key used for drag & drop (app id, or `widget:<uid>`)
    pub fn key(&self) -> String {
        match self {
            HomeItem::App { id } => id.clone(),
            HomeItem::Widget(w) => format!("widget:{}", w.uid),
        }
    }

    pub fn span(&self, cols: usize) -> (usize, usize) {
        match self {
            HomeItem::App { .. } => (1, 1),
            HomeItem::Widget(w) => w.size.span(cols),
        }
    }
}

/// A placed item: (index in page, col, row, col span, row span)
#[derive(Debug, Clone, Copy)]
pub struct Placement {
    pub index: usize,
    pub col: usize,
    pub row: usize,
    pub w: usize,
    pub h: usize,
}

/// Where each item sits on its page: item key → (column, row) of its top-left cell
pub type Cells = HashMap<String, (usize, usize)>;

fn fits(occ: &[Vec<bool>], c: usize, r: usize, w: usize, h: usize) -> bool {
    r + h <= occ.len()
        && c + w <= occ.first().map_or(0, |row| row.len())
        && (r..r + h).all(|rr| (c..c + w).all(|cc| !occ[rr][cc]))
}

fn mark(occ: &mut [Vec<bool>], c: usize, r: usize, w: usize, h: usize, v: bool) {
    for row in occ.iter_mut().skip(r).take(h) {
        for cell in row.iter_mut().skip(c).take(w) {
            *cell = v;
        }
    }
}

/// Lay a page out: items keep their pinned cell when it is on the grid and free; the rest
/// take the first free block. Items that do not fit are returned in `overflow`.
pub fn layout_page(items: &[HomeItem], cells: &Cells, cols: usize, rows: usize) -> (Vec<Placement>, Vec<usize>) {
    let mut occ = vec![vec![false; cols]; rows];
    let mut out = Vec::new();
    let mut rest = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let (w, h) = item.span(cols);
        match cells.get(&item.key()) {
            Some(&(c, r)) if fits(&occ, c, r, w, h) => {
                mark(&mut occ, c, r, w, h, true);
                out.push(Placement { index, col: c, row: r, w, h });
            }
            _ => rest.push(index),
        }
    }
    let mut overflow = Vec::new();
    for index in rest {
        let (w, h) = items[index].span(cols);
        let spot = (0..rows).flat_map(|r| (0..cols).map(move |c| (c, r))).find(|&(c, r)| fits(&occ, c, r, w, h));
        match spot {
            Some((c, r)) => {
                mark(&mut occ, c, r, w, h, true);
                out.push(Placement { index, col: c, row: r, w, h });
            }
            None => overflow.push(index),
        }
    }
    out.sort_by_key(|p| p.index);
    (out, overflow)
}

/// Move overflowing items of every page onto the next page (creating pages as needed), pin
/// every item to the cell it is shown in, forget cells of items that are gone, and drop
/// empty trailing pages (always keep one).
pub fn normalize_pages(pages: &mut Vec<Vec<HomeItem>>, cells: &mut Cells, cols: usize, rows: usize) {
    let mut i = 0;
    while i < pages.len() {
        let (_, overflow) = layout_page(&pages[i], cells, cols, rows);
        if !overflow.is_empty() {
            let mut moved = Vec::new();
            for idx in overflow.iter().rev() {
                let it = pages[i].remove(*idx);
                cells.remove(&it.key());
                moved.push(it);
            }
            moved.reverse();
            if i + 1 >= pages.len() {
                pages.push(Vec::new());
            }
            pages[i + 1].extend(moved);
        }
        i += 1;
    }
    while pages.len() > 1 && pages.last().map(|p| p.is_empty()).unwrap_or(false) {
        pages.pop();
    }
    if pages.is_empty() {
        pages.push(Vec::new());
    }
    let mut pinned = Cells::new();
    for page in pages.iter() {
        for pl in layout_page(page, cells, cols, rows).0 {
            pinned.insert(page[pl.index].key(), (pl.col, pl.row));
        }
    }
    *cells = pinned;
}

/// Put `key` (spanning `span`) at `at` on a page; items in the way move to the nearest free
/// blocks (nearest to where they were; `prefer`, the cell the dragged item left, counts a cell
/// nearer, so dropping onto a neighbour swaps the two). `None` when they don't all fit.
/// Returns the cells of every item on the page (the page's other items keep theirs).
#[allow(clippy::too_many_arguments)]
pub fn place_displacing(
    items: &[HomeItem],
    cells: &Cells,
    key: &str,
    span: (usize, usize),
    at: (usize, usize),
    prefer: Option<(usize, usize)>,
    cols: usize,
    rows: usize,
) -> Option<Cells> {
    let (w, h) = span;
    if at.0 + w > cols || at.1 + h > rows {
        return None;
    }
    let others: Vec<HomeItem> = items.iter().filter(|it| it.key() != key).cloned().collect();
    let (placed, overflow) = layout_page(&others, cells, cols, rows);
    if !overflow.is_empty() {
        return None;
    }
    let hits = |p: &Placement| p.col < at.0 + w && at.0 < p.col + p.w && p.row < at.1 + h && at.1 < p.row + p.h;
    let mut occ = vec![vec![false; cols]; rows];
    let mut out = Cells::new();
    let mut displaced = Vec::new();
    for p in &placed {
        if hits(p) {
            displaced.push(*p);
        } else {
            mark(&mut occ, p.col, p.row, p.w, p.h, true);
            out.insert(others[p.index].key(), (p.col, p.row));
        }
    }
    // a small item never shoves a bigger one aside (an icon dropped on a widget)
    if displaced.iter().any(|p| p.w * p.h > w * h) {
        return None;
    }
    mark(&mut occ, at.0, at.1, w, h, true);
    out.insert(key.to_owned(), at);
    // bigger items first (they have the fewest places to go), then by list order
    displaced.sort_by_key(|p| (std::cmp::Reverse(p.w * p.h), p.index));
    for p in displaced {
        let mut best: Option<((usize, usize), f32)> = None;
        for r in 0..rows {
            for c in 0..cols {
                if !fits(&occ, c, r, p.w, p.h) {
                    continue;
                }
                // distance in cells, rows a little dearer (an icon stays on its row if it can)
                let mut d = ((c as f32 - p.col as f32).powi(2) + 1.3 * (r as f32 - p.row as f32).powi(2)).sqrt();
                if prefer == Some((c, r)) {
                    d -= 1.0;
                }
                if best.is_none_or(|(_, bd)| d < bd) {
                    best = Some(((c, r), d));
                }
            }
        }
        let ((c, r), _) = best?;
        mark(&mut occ, c, r, p.w, p.h, true);
        out.insert(others[p.index].key(), (c, r));
    }
    Some(out)
}

/// Is the block at `at` free of every item but `key`?
pub fn block_free(items: &[HomeItem], cells: &Cells, key: &str, span: (usize, usize), at: (usize, usize), cols: usize, rows: usize) -> bool {
    let (w, h) = span;
    if at.0 + w > cols || at.1 + h > rows {
        return false;
    }
    let others: Vec<HomeItem> = items.iter().filter(|it| it.key() != key).cloned().collect();
    layout_page(&others, cells, cols, rows)
        .0
        .iter()
        .all(|p| !(p.col < at.0 + w && at.0 < p.col + p.w && p.row < at.1 + h && at.1 < p.row + p.h))
}

/// The free block nearest to `near` for something spanning `span`, if the page has one
pub fn nearest_free(items: &[HomeItem], cells: &Cells, span: (usize, usize), near: (usize, usize), cols: usize, rows: usize) -> Option<(usize, usize)> {
    let mut occ = vec![vec![false; cols]; rows];
    for p in layout_page(items, cells, cols, rows).0 {
        mark(&mut occ, p.col, p.row, p.w, p.h, true);
    }
    let mut best: Option<((usize, usize), f32)> = None;
    for r in 0..rows {
        for c in 0..cols {
            if fits(&occ, c, r, span.0, span.1) {
                let d = ((c as f32 - near.0 as f32).powi(2) + 1.3 * (r as f32 - near.1 as f32).powi(2)).sqrt();
                if best.map_or(true, |(_, bd)| d < bd) {
                    best = Some(((c, r), d));
                }
            }
        }
    }
    best.map(|(at, _)| at)
}

/// A Home folder. On Home and in the dock it's an app item named [`FOLDER_PREFIX`]`<n>`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Folder {
    /// What the user called it (empty: nothing under the icon)
    pub name: String,
    pub apps: Vec<String>,
}

pub type Folders = HashMap<String, Folder>;

pub const FOLDER_PREFIX: &str = "folder:";

pub fn is_folder(id: &str) -> bool {
    id.starts_with(FOLDER_PREFIX)
}

/// The item `old` becomes `new`, in its place on Home or in the dock
pub fn rename_item(pages: &mut [Vec<HomeItem>], cells: &mut Cells, dock: &mut [String], old: &str, new: &str) {
    for item in pages.iter_mut().flatten() {
        if let HomeItem::App { id } = item
            && id == old
        {
            *id = new.to_owned();
        }
    }
    for id in dock.iter_mut().filter(|d| *d == old) {
        *id = new.to_owned();
    }
    if let Some(at) = cells.remove(old) {
        cells.insert(new.to_owned(), at);
    }
}

/// A folder left with one app becomes that app, an empty one goes, and so does one that is
/// neither on Home nor in the dock. True when something changed.
pub fn tidy_folders(folders: &mut Folders, pages: &mut [Vec<HomeItem>], cells: &mut Cells, dock: &mut Vec<String>) -> bool {
    let mut changed = false;
    let mut ids: Vec<String> = folders.keys().cloned().collect();
    ids.sort();
    for id in ids {
        let placed = dock.contains(&id) || pages.iter().flatten().any(|it| matches!(it, HomeItem::App { id: x } if *x == id));
        let apps = &folders[&id].apps;
        if placed && apps.len() > 1 {
            continue;
        }
        let last = apps.first().cloned().filter(|_| placed);
        folders.remove(&id);
        changed = true;
        if let Some(app) = last {
            rename_item(pages, cells, dock, &id, &app);
        }
    }
    let lost = |id: &str| is_folder(id) && !folders.contains_key(id);
    for page in pages.iter_mut() {
        let n = page.len();
        page.retain(|it| !matches!(it, HomeItem::App { id } if lost(id)));
        changed |= page.len() != n;
    }
    let n = dock.len();
    dock.retain(|id| !lost(id));
    changed | (dock.len() != n)
}

/// Default first-run Home Screen: a medium clock + weather & calendar widgets, then apps
pub fn default_pages(home_ids: &[String], next_uid: &mut u32) -> Vec<Vec<HomeItem>> {
    let mut mk = |kind, size| {
        *next_uid += 1;
        HomeItem::Widget(WidgetInstance {
            uid: *next_uid,
            kind,
            size,
            opts: WidgetOptions::default(),
        })
    };
    let mut page = vec![
        mk(WidgetKind::Clock, WidgetSize::Medium),
        mk(WidgetKind::Weather, WidgetSize::Small),
        mk(WidgetKind::Calendar, WidgetSize::Small),
    ];
    page.extend(home_ids.iter().map(|id| HomeItem::App { id: id.clone() }));
    vec![page]
}

/// Geometry of the home grid in dp
#[derive(Debug, Clone, Copy)]
pub struct GridGeom {
    pub left: f32,
    pub top: f32,
    pub cell_w: f32,
    pub cell_h: f32,
    pub cols: usize,
    pub rows: usize,
}

impl GridGeom {
    pub fn new(screen_w: f32, top: f32, bottom: f32, cols: usize) -> Self {
        let margin = if cols >= 5 { 10.0 } else { 16.0 };
        let cell_w = (screen_w - margin * 2.0) / cols as f32;
        let cell_h = (cell_w + 8.0).max(84.0);
        let rows = (((bottom - top) / cell_h).floor() as usize).max(3);
        Self { left: margin, top, cell_w, cell_h, cols, rows }
    }

    /// The grid inside a window starting at `x`, `width` wide (a shell style's frame)
    pub fn new_in(x: f32, width: f32, top: f32, bottom: f32, cols: usize) -> Self {
        let margin = if cols >= 5 { 6.0 } else { 12.0 };
        let cell_w = (width - margin * 2.0) / cols as f32;
        let cell_h = (cell_w + 8.0).max(80.0);
        let rows = (((bottom - top) / cell_h).floor() as usize).max(3);
        Self { left: x + margin, top, cell_w, cell_h, cols, rows }
    }

    pub fn rect(&self, pl: &Placement) -> Rectangle {
        Rectangle {
            x: self.left + pl.col as f32 * self.cell_w,
            y: self.top + pl.row as f32 * self.cell_h,
            width: pl.w as f32 * self.cell_w,
            height: pl.h as f32 * self.cell_h,
        }
    }
}

// ───────────────────────────── Cities & weather ─────────────────────────────

pub fn size_of(rect: Rectangle) -> Size {
    Size::new(rect.width, rect.height)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str) -> HomeItem {
        HomeItem::App { id: id.to_owned() }
    }

    #[test]
    fn pinned_cells_keep_holes() {
        let items = vec![app("a"), app("b")];
        let mut cells = Cells::new();
        cells.insert("a".into(), (3, 2));
        let (pl, of) = layout_page(&items, &cells, 4, 5);
        assert!(of.is_empty());
        assert_eq!((pl[0].col, pl[0].row), (3, 2));
        assert_eq!((pl[1].col, pl[1].row), (0, 0));
    }

    #[test]
    fn drop_on_icon_moves_it_to_nearest_free() {
        let items = vec![app("a"), app("b"), app("c")];
        let mut cells = Cells::new();
        cells.insert("a".into(), (0, 0));
        cells.insert("b".into(), (1, 0));
        cells.insert("c".into(), (2, 0));
        // c dropped onto a: a takes the nearest free cell, c's old one on the same row
        let out = place_displacing(&items, &cells, "c", (1, 1), (0, 0), Some((2, 0)), 4, 5).unwrap();
        assert_eq!(out["c"], (0, 0));
        assert_eq!(out["b"], (1, 0));
        assert_eq!(out["a"], (2, 0));
    }

    #[test]
    fn folder_with_one_app_left_becomes_that_app_in_place() {
        let mut pages = vec![vec![app("a"), app("folder:1")]];
        let mut cells: Cells = [("a".to_owned(), (0, 0)), ("folder:1".to_owned(), (2, 1))].into();
        let mut dock = vec!["folder:2".to_owned(), "d".to_owned(), "folder:3".to_owned()];
        let folder = |apps: &[&str]| Folder { name: "x".into(), apps: apps.iter().map(|a| (*a).to_owned()).collect() };
        let mut folders: Folders = [
            ("folder:1".to_owned(), folder(&["b"])),
            ("folder:2".to_owned(), folder(&["c", "e"])),
            ("folder:3".to_owned(), folder(&[])),
            ("folder:4".to_owned(), folder(&["y", "z"])),
        ]
        .into();
        assert!(tidy_folders(&mut folders, &mut pages, &mut cells, &mut dock));
        assert_eq!(pages[0], [app("a"), app("b")]);
        assert_eq!(cells["b"], (2, 1));
        assert_eq!(dock, ["folder:2", "d"]);
        assert_eq!(folders.keys().collect::<Vec<_>>(), ["folder:2"]);
        assert!(!tidy_folders(&mut folders, &mut pages, &mut cells, &mut dock));
    }

    #[test]
    fn budapest_sun_late_november() {
        // 2026-11-24, UTC+1: sunrise ≈ 07:12, sunset ≈ 16:00
        let day = days_from_civil(2026, 11, 24);
        let (rise, set) = sun_times(47.50, 19.04, day, 3600).expect("not polar");
        assert!((7 * 60..7 * 60 + 25).contains(&rise), "sunrise {rise}");
        assert!((15 * 60 + 50..16 * 60 + 10).contains(&set), "sunset {set}");
    }

    #[test]
    fn no_negative_zero_temperature() {
        assert_eq!(fmt_temp(-0.3, false), "0°");
        assert_eq!(fmt_temp(-0.6, false), "-1°");
        assert_eq!(fmt_temp(2.4, false), "2°");
    }

    #[test]
    fn full_page_refuses() {
        let items: Vec<HomeItem> = (0..4).map(|i| app(&i.to_string())).collect();
        let cells: Cells = (0..4).map(|i| (i.to_string(), (i % 2, i / 2))).collect();
        let extra = app("x");
        let mut all = items.clone();
        all.push(extra);
        assert!(place_displacing(&all, &cells, "x", (1, 1), (0, 0), None, 2, 2).is_none());
    }
}
