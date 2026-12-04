//! Universal search in the App Library (iOS Spotlight / Pixel launcher search): below the
//! matching apps, show an inline calculator result, matching Settings and people, and what's
//! inside the phone: texts, files (names, and the words in notes and other small text files) and
//! call transcripts. The index is built in the background when the App Library opens.

use super::*;
use iced::widget::{Space, button, column, container, row, text};
use std::path::PathBuf;

/// What search looks inside, built off the UI thread
#[derive(Debug, Default)]
pub struct Index {
    /// texts: (address, body, lowercase body)
    pub texts: Vec<(String, String, String)>,
    /// files: (path, lowercase name, lowercase text for small text files)
    pub files: Vec<(PathBuf, String, Option<String>)>,
    pub built: Option<Instant>,
}

/// Folders searched (the shared ones under the home folder), how deep, and how much
const FOLDERS: [&str; 5] = ["Documents", "Downloads", "Pictures", "Music", "Videos"];
const MAX_FILES: usize = 6000;
const TEXT_EXT: [&str; 6] = ["txt", "md", "csv", "json", "log", "org"];
/// Text read per file and in all (the index stays small)
const TEXT_PER_FILE: u64 = 128 * 1024;
const TEXT_TOTAL: usize = 8 * 1024 * 1024;

fn walk(dir: &std::path::Path, depth: u32, files: &mut Vec<(PathBuf, String, Option<String>)>, text_used: &mut usize) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if files.len() >= MAX_FILES {
            return;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            if depth < 5 {
                walk(&path, depth + 1, files, text_used);
            }
            continue;
        }
        let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
        let mut content = None;
        if TEXT_EXT.contains(&ext.as_str())
            && *text_used < TEXT_TOTAL
            && let Ok(m) = e.metadata()
            && m.len() <= TEXT_PER_FILE
            && let Ok(t) = std::fs::read_to_string(&path)
        {
            *text_used += t.len();
            content = Some(t.to_lowercase());
        }
        files.push((path, name.to_lowercase(), content));
    }
}

/// Build the index (blocking: a thread)
pub fn build(texts: Vec<bridge::SmsEntry>) -> Index {
    let mut files = Vec::new();
    let mut used = 0;
    for f in FOLDERS {
        walk(&crate::paths::in_home(f), 0, &mut files, &mut used);
    }
    Index {
        texts: texts.into_iter().map(|t| { let l = t.body.to_lowercase(); (t.address, t.body, l) }).collect(),
        files,
        built: Some(Instant::now()),
    }
}

/// A short piece of `text` around the first match of `q` (lowercase `lower` of the same text)
fn snippet(text: &str, lower: &str, q: &str) -> String {
    let Some(at) = lower.find(q) else { return text.chars().take(70).collect() };
    // (char boundaries: lowercase may change byte lengths, so count characters)
    let start_chars = lower[..at].chars().count().saturating_sub(24);
    let piece: String = text.chars().skip(start_chars).take(80).collect::<String>().replace('\n', " ");
    if start_chars > 0 { format!("…{}", piece.trim()) } else { piece.trim().to_owned() }
}

/// Evaluate a simple arithmetic expression: + - * / % ^, parentheses, decimals, ×÷ glyphs.
/// Returns None unless the query actually contains an operator (so "42" isn't a "result").
pub fn calc(q: &str) -> Option<f64> {
    let s: String = q
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '×' | 'x' | 'X' => '*',
            '÷' => '/',
            ',' => '.',
            c => c,
        })
        .collect();
    if s.is_empty() || !s.chars().any(|c| "+-*/%^".contains(c)) || !s.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    if !s.chars().all(|c| c.is_ascii_digit() || "+-*/%^().".contains(c)) {
        return None;
    }
    struct P<'a> {
        b: &'a [u8],
        i: usize,
    }
    impl P<'_> {
        fn peek(&self) -> Option<u8> {
            self.b.get(self.i).copied()
        }
        fn expr(&mut self) -> Option<f64> {
            let mut v = self.term()?;
            while let Some(op) = self.peek() {
                match op {
                    b'+' => {
                        self.i += 1;
                        v += self.term()?
                    }
                    b'-' => {
                        self.i += 1;
                        v -= self.term()?
                    }
                    _ => break,
                }
            }
            Some(v)
        }
        fn term(&mut self) -> Option<f64> {
            let mut v = self.power()?;
            while let Some(op) = self.peek() {
                match op {
                    b'*' => {
                        self.i += 1;
                        v *= self.power()?
                    }
                    b'/' => {
                        self.i += 1;
                        v /= self.power()?
                    }
                    b'%' => {
                        self.i += 1;
                        // "50%" alone = 0.5; "7 % 3" = remainder
                        match self.peek() {
                            Some(c) if c.is_ascii_digit() || c == b'(' => v %= self.power()?,
                            _ => v /= 100.0,
                        }
                    }
                    _ => break,
                }
            }
            Some(v)
        }
        fn power(&mut self) -> Option<f64> {
            let base = self.unary()?;
            if self.peek() == Some(b'^') {
                self.i += 1;
                return Some(base.powf(self.power()?));
            }
            Some(base)
        }
        fn unary(&mut self) -> Option<f64> {
            match self.peek()? {
                b'-' => {
                    self.i += 1;
                    Some(-self.unary()?)
                }
                b'+' => {
                    self.i += 1;
                    self.unary()
                }
                b'(' => {
                    self.i += 1;
                    let v = self.expr()?;
                    if self.peek() != Some(b')') {
                        return None;
                    }
                    self.i += 1;
                    Some(v)
                }
                _ => {
                    let start = self.i;
                    while matches!(self.peek(), Some(c) if c.is_ascii_digit() || c == b'.') {
                        self.i += 1;
                    }
                    std::str::from_utf8(&self.b[start..self.i]).ok()?.parse().ok()
                }
            }
        }
    }
    let mut p = P { b: s.as_bytes(), i: 0 };
    let v = p.expr()?;
    (p.i == s.len() && v.is_finite()).then_some(v)
}

pub fn fmt_number(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 && v.abs() < 1e15 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{:.8}", v);
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

impl PhoneShell {
    fn search_section_title<'a>(&self, t: &'a str) -> Element<'a, Message> {
        text(t).size(12.5).color(self.palette().text_muted).into()
    }

    fn search_row<'a>(
        &self,
        lead: Element<'a, Message>,
        title: String,
        sub: String,
        msg: Message,
        trailing: Option<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let p = self.palette();
        let pressed = p.overlay_pressed();
        let mut r = row![
            lead,
            column![text(title).size(14.5).color(p.text), text(sub).size(12.0).color(p.text_muted)]
                .spacing(1)
                .width(Length::Fill),
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        if let Some(t) = trailing {
            r = r.push(t);
        }
        button(r)
            .on_press(msg)
            .padding([8, 6])
            .width(Length::Fill)
            .style(move |_, st| button::Style {
                background: match st {
                    button::Status::Pressed => Some(Background::Color(pressed)),
                    _ => None,
                },
                border: Border { radius: 12.0.into(), ..Default::default() },
                ..Default::default()
            })
            .into()
    }

    fn round_action<'a>(&self, icon: &'static str, msg: Message) -> Element<'a, Message> {
        let p = self.palette();
        let bg = p.accent_soft;
        let fg = p.accent;
        button(
            container(enz_icon(icon).size(16.0).tint(fg).into_element())
                .width(Length::Fixed(34.0))
                .height(Length::Fixed(34.0))
                .center_x(Length::Fixed(34.0))
                .center_y(Length::Fixed(34.0)),
        )
        .on_press(msg)
        .padding(0)
        .style(move |_, _| button::Style {
            background: Some(Background::Color(bg)),
            border: Border { radius: 17.0.into(), ..Default::default() },
            ..Default::default()
        })
        .into()
    }

    /// Calculator / Settings / People sections for a non-empty App Library query
    pub(crate) fn view_search_extras(&self, query: &str) -> Option<Element<'_, Message>> {
        let q = query.trim();
        if q.is_empty() {
            return None;
        }
        let mut col = column![].spacing(6).width(Length::Fill);
        let mut any = false;

        // ── Ask (the language model, when set up) ──
        if let Some(ask) = self.view_search_ask(q) {
            any = true;
            col = col.push(ask);
        }

        // ── Calculator ──
        if let Some(v) = calc(q) {
            any = true;
            let p = self.palette();
            col = col.push(self.search_section_title("Calculator"));
            col = col.push(
                container(
                    column![
                        text(format!("{q} =")).size(13.0).color(p.text_muted),
                        text(fmt_number(v)).size(30.0).color(p.text),
                    ]
                    .spacing(2),
                )
                .padding([10, 14])
                .width(Length::Fill)
                .style(move |_| container::Style {
                    background: Some(Background::Color(Color { a: 0.08, ..p.text })),
                    border: Border { radius: 14.0.into(), ..Default::default() },
                    ..Default::default()
                }),
            );
        }

        // ── Settings ──
        let words: Vec<String> = q.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let hits: Vec<_> = settings_apps::SETTINGS_INDEX
            .iter()
            .filter(|(t, s, _, _, kw)| {
                let hay = format!("{t} {s} {kw}").to_lowercase();
                words.iter().all(|w| hay.contains(w.as_str()))
            })
            .take(4)
            .collect();
        if !hits.is_empty() {
            any = true;
            col = col.push(self.search_section_title("Settings"));
            for (title, sub, icon, page, _) in hits {
                col = col.push(self.search_row(
                    self.hub_tile(icon, settings_apps::hub_color(*page), 30.0),
                    (*title).to_owned(),
                    (*sub).to_owned(),
                    Message::OpenBuiltin(BuiltinView::Settings(*page)),
                    None,
                ));
            }
        }

        // ── People ──
        let ql = q.to_lowercase();
        let qd: String = q.chars().filter(|c| c.is_ascii_digit()).collect();
        let people: Vec<&bridge::ContactEntry> = self
            .contacts
            .iter()
            .filter(|c| {
                c.name.to_lowercase().split_whitespace().any(|w| w.starts_with(&ql))
                    || c.name.to_lowercase().starts_with(&ql)
                    || (qd.len() >= 3 && c.number.chars().filter(|c| c.is_ascii_digit()).collect::<String>().contains(&qd))
            })
            .take(4)
            .collect();
        if !people.is_empty() {
            any = true;
            col = col.push(self.search_section_title("People"));
            for c in people {
                let initial = c.name.chars().find(|ch| ch.is_alphanumeric()).map(|ch| ch.to_uppercase().to_string()).unwrap_or_default();
                let p = self.palette();
                let (a, b) = (p.accent, p.accent_pressed);
                let avatar = container(text(initial).size(14.0).color(Color::WHITE))
                    .width(Length::Fixed(30.0))
                    .height(Length::Fixed(30.0))
                    .center_x(Length::Fixed(30.0))
                    .center_y(Length::Fixed(30.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Gradient(Gradient::Linear(
                            Linear::new(Radians(2.4)).add_stop(0.0, a).add_stop(1.0, b),
                        ))),
                        border: Border { radius: 15.0.into(), ..Default::default() },
                        ..Default::default()
                    });
                let actions = row![
                    self.round_action("message-circle", Message::ContactTap(c.number.clone(), true)),
                    self.round_action("phone", Message::ContactTap(c.number.clone(), false)),
                ]
                .spacing(8);
                col = col.push(self.search_row(
                    avatar.into(),
                    c.name.clone(),
                    c.number.clone(),
                    Message::ContactTap(c.number.clone(), true),
                    Some(actions.into()),
                ));
            }
        }

        // ── Texts, call transcripts, files ──
        if ql.chars().count() >= 3 {
            let p = self.palette();
            let icon = |name: &'static str| -> Element<'_, Message> {
                container(enz_icon(name).size(16.0).tint(p.accent).into_element())
                    .width(Length::Fixed(30.0))
                    .height(Length::Fixed(30.0))
                    .center_x(Length::Fixed(30.0))
                    .center_y(Length::Fixed(30.0))
                    .style(move |_| container::Style {
                        background: Some(Background::Color(Color { a: 0.14, ..p.accent })),
                        border: Border { radius: 15.0.into(), ..Default::default() },
                        ..Default::default()
                    })
                    .into()
            };
            if let Some(ix) = self.search_index.as_ref() {
                let name_of = |addr: &str| {
                    self.contacts
                        .iter()
                        .find(|c| crate::messages_view::same_number(&c.number, addr))
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| addr.to_owned())
                };
                let texts: Vec<_> = ix.texts.iter().filter(|t| t.2.contains(&ql)).take(4).collect();
                if !texts.is_empty() {
                    any = true;
                    col = col.push(self.search_section_title("Messages"));
                    for (addr, body, lower) in texts {
                        col = col.push(self.search_row(icon("message-circle"), name_of(addr), snippet(body, lower, &ql), Message::ContactTap(addr.clone(), true), None));
                    }
                }
                let calls: Vec<_> = self
                    .screened
                    .iter()
                    .filter_map(|s| s.lines.iter().find(|l| l.to_lowercase().contains(&ql)).map(|l| (s, l)))
                    .take(3)
                    .collect();
                if !calls.is_empty() {
                    any = true;
                    col = col.push(self.search_section_title("Calls"));
                    for (s, line) in calls {
                        let who = if s.name.trim().is_empty() { name_of(&s.number) } else { s.name.clone() };
                        col = col.push(self.search_row(
                            icon("phone"),
                            who,
                            snippet(line, &line.to_lowercase(), &ql),
                            Message::OpenBuiltin(BuiltinView::Phone(PhoneTab::Recents)),
                            None,
                        ));
                    }
                }
                let files: Vec<_> = ix
                    .files
                    .iter()
                    .filter(|f| f.1.contains(&ql) || f.2.as_deref().is_some_and(|c| c.contains(&ql)))
                    .take(5)
                    .collect();
                if !files.is_empty() {
                    any = true;
                    col = col.push(self.search_section_title("Files"));
                    for (path, lname, content) in files {
                        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_owned();
                        let folder = path
                            .parent()
                            .and_then(|d| d.strip_prefix(crate::paths::home()).ok())
                            .map(|d| d.to_string_lossy().replace('/', " › "))
                            .unwrap_or_default();
                        // (a match inside the file: the words around it)
                        let sub = match content {
                            Some(c) if !lname.contains(&ql) => snippet(c, c, &ql),
                            _ => folder,
                        };
                        let target = crate::paths::for_apps(path).to_string_lossy().into_owned();
                        col = col.push(self.search_row(icon("file-text"), name, sub, Message::OpenFromAndroid(target, None), None));
                    }
                }
            }
        }

        any.then(|| col.push(Space::new().height(Length::Fixed(4.0))).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calc_works() {
        assert_eq!(calc("12*7"), Some(84.0));
        assert_eq!(calc("2+3*4"), Some(14.0));
        assert_eq!(calc("(2+3)*4"), Some(20.0));
        assert_eq!(calc("2^10"), Some(1024.0));
        assert_eq!(calc("50%"), Some(0.5));
        assert_eq!(calc("7 % 3"), Some(1.0));
        assert_eq!(calc("1,5 × 4"), Some(6.0));
        assert_eq!(calc("-3+5"), Some(2.0));
        assert_eq!(calc("42"), None);
        assert_eq!(calc("firefox"), None);
        assert_eq!(calc("2+"), None);
        assert_eq!(fmt_number(0.1 + 0.2), "0.3");
        assert_eq!(fmt_number(84.0), "84");
    }
}
