//! `enzimos-file-chooser`: the phone's file chooser, one window per request.
//!
//! The shell's FileChooser portal backend (`portal.rs` in enzimos-mobile) starts it through
//! `enzimos-app-launch`, so it runs as the apps' user and sees only what apps see. The request comes
//! as one JSON object on stdin; the answer is one JSON object on stdout:
//!
//! ```text
//! in:  {"op": "open" | "open_multiple" | "open_directory" | "save", "title": "…",
//!       "filters": [{"name": "Images", "patterns": [[0, "*.png"], [1, "image/jpeg"]]}],
//!       "current_filter": 0, "current_folder": "/home/enzimos/Pictures", "current_name": "a.txt"}
//! out: {"uris": ["file:///…"], "filter": 0}   or   {"cancelled": true}
//! ```
//!
//! The dialog is enzUI's own file chooser (`FallbackChooser`), full-window.

use std::io::{Read, Write};
use std::path::PathBuf;

use enzui_core::theme_file::integration::{ThemeEvent, ThemeIntegration};
use enzui_widgets::file_chooser::{
    ChooserOptions, FallbackChooser, FallbackEvent, FileFilter, PortalOperation, PortalOutcome,
    PortalWake,
};
use iced::{Element, Subscription, Task};
use serde::Deserialize;

#[derive(Deserialize, Default)]
struct Request {
    op: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    filters: Vec<Filter>,
    #[serde(default)]
    current_filter: Option<usize>,
    #[serde(default)]
    current_folder: Option<PathBuf>,
    #[serde(default)]
    current_name: Option<String>,
}

#[derive(Deserialize, Clone)]
struct Filter {
    name: String,
    /// (0 glob | 1 MIME type, pattern), as the portal sends them
    patterns: Vec<(u32, String)>,
}

impl Filter {
    fn file_filter(&self) -> FileFilter {
        self.patterns.iter().fold(FileFilter::new(self.name.clone()), |f, (kind, pattern)| {
            if *kind == 1 { f.mime(pattern.clone()) } else { f.glob(pattern.clone()) }
        })
    }
}

fn operation(op: &str) -> PortalOperation {
    match op {
        "open_multiple" => PortalOperation::OpenMultiple,
        "open_directory" => PortalOperation::OpenDirectory,
        "save" => PortalOperation::SaveFile,
        _ => PortalOperation::OpenFile,
    }
}

fn options(r: &Request) -> ChooserOptions {
    let mut o = ChooserOptions::new();
    if let Some(t) = &r.title {
        o = o.title(t.clone());
    }
    let filters: Vec<FileFilter> = r.filters.iter().map(Filter::file_filter).collect();
    for f in &filters {
        o = o.filter(f.clone());
    }
    if let Some(f) = r.current_filter.and_then(|i| filters.get(i)) {
        o = o.current_filter(f.clone());
    }
    if let Some(d) = r.current_folder.as_ref().filter(|d| d.is_dir()) {
        o = o.current_folder(d.clone());
    }
    if let Some(n) = &r.current_name {
        o = o.current_name(n.clone());
    }
    o
}

struct Chooser {
    chooser: FallbackChooser,
    /// The filter in use (an index into the request's), followed from the dialog's events
    filter: Option<usize>,
    themes: ThemeIntegration,
}

#[derive(Debug, Clone)]
enum Message {
    Chooser(FallbackEvent),
    Wake,
    Theme(Box<ThemeEvent>),
    CloseRequested,
}

/// The answer, printed once; the process then ends
fn answer(outcome: Option<PortalOutcome<enzui_widgets::file_chooser::FileResult>>, filter: Option<usize>) -> ! {
    let out = match outcome {
        Some(PortalOutcome::Completed(result)) => serde_json::json!({
            "uris": result.uris.iter().map(|u| u.as_str().to_owned()).collect::<Vec<_>>(),
            "filter": filter,
        }),
        _ => serde_json::json!({ "cancelled": true }),
    };
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{out}");
    let _ = stdout.flush();
    std::process::exit(0)
}

impl Chooser {
    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Chooser(event) => {
                if let FallbackEvent::FilterChanged(i) = event {
                    self.filter = Some(i);
                }
                // a touch screen: a tap on a folder opens it (a mouse needs a double click)
                let event = match event {
                    FallbackEvent::Select(path) if path.is_dir() => FallbackEvent::Activate(path),
                    other => other,
                };
                let focus = enzui_widgets::file_chooser::fallback::focus_task(&event);
                if let Some(outcome) = self.chooser.update(event) {
                    answer(Some(outcome), self.filter);
                }
                focus
            }
            Message::Wake => {
                self.chooser.absorb();
                Task::none()
            }
            Message::Theme(event) => self.themes.update(*event).map(|e| Message::Theme(Box::new(e))),
            Message::CloseRequested => answer(None, None),
        }
    }

    fn view(&self) -> Element<'_, Message> {
        self.chooser.view().map(Message::Chooser)
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            enzui_widgets::file_chooser::completion_signal_subscription(0, self.chooser.signal().clone())
                .map(|_: PortalWake| Message::Wake),
            self.themes.subscription().map(|e| Message::Theme(Box::new(e))),
            iced::event::listen_with(|event, _, _| match event {
                iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. })
                    if enzui_widgets::phone::is_back_key(&key, modifiers) =>
                {
                    Some(Message::CloseRequested)
                }
                _ => None,
            }),
            iced::window::close_requests().map(|_| Message::CloseRequested),
        ])
    }
}

fn main() -> iced::Result {
    let mut input = String::new();
    let _ = std::io::stdin().take(1 << 20).read_to_string(&mut input);
    let request: Request = serde_json::from_str(&input).unwrap_or_else(|_| answer(None, None));
    let op = operation(&request.op);
    let opts = options(&request);
    let filter = (!request.filters.is_empty()).then(|| request.current_filter.unwrap_or(0));
    let title = request.title.clone().unwrap_or_else(|| "Choose a file".to_owned());
    iced::application(
        move || {
            let (themes, task) = ThemeIntegration::boot();
            let app = Chooser { chooser: FallbackChooser::new(op, &opts), filter, themes };
            (app, task.map(|e| Message::Theme(Box::new(e))))
        },
        Chooser::update,
        Chooser::view,
    )
    .title(move |_: &Chooser| title.clone())
    .theme(|c: &Chooser| c.themes.iced_theme())
    .subscription(Chooser::subscription)
    .window(iced::window::Settings {
        exit_on_close_request: false,
        platform_specific: iced::window::settings::PlatformSpecific {
            application_id: "dev.enzim.FileChooser".to_owned(),
            ..Default::default()
        },
        ..Default::default()
    })
    .run()
}
