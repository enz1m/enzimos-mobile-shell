//! Settings → AI, the keyboard's writing tools and Ask in search (the model itself: ai.rs)


use super::*;
use iced::widget::{column, text_input};

#[derive(Debug, Clone)]
pub enum AiMsg {
    Mode(u8),
    UrlDraft(String),
    ModelDraft(String),
    KeyDraft(String),
    SaveProvider,
    Test,
    Tested(Result<String, String>),
    Download,
    Downloaded(Result<(), String>),
    PhoneReady(bool),
    /// remove the phone's model (frees its space)
    RemoveModel,
    /// the download's progress, while it runs
    Progress,
    /// keyboard: a writing tool on the text before the cursor ("proofread", "translate:<language>"…)
    Tool(String),
    ToolDone(Result<String, String>),
    /// keyboard: the result replaces the text, or is dropped
    ToolApply,
    ToolDismiss,
    /// Control Center: the notifications in a few lines, and the result
    Summarize,
    Summary(Result<String, String>),
    /// search: ask the model, and its answer
    Ask(String),
    Answer(String, Result<String, String>),
}

impl PhoneShell {
    pub(crate) fn ai_where(&self) -> crate::ai::Where {
        crate::ai::Where { mode: self.config.ai_mode, url: self.config.ai_url.clone(), model: self.config.ai_model.clone() }
    }

    /// AI is on (a place to run is chosen)
    pub(crate) fn ai_on(&self) -> bool {
        self.config.ai_mode == 2 || (self.config.ai_mode == 1 && self.ai_phone_ready == Some(true))
    }

    pub(crate) fn ai_ready_task() -> Task<Message> {
        Task::perform(
            async { tokio::task::spawn_blocking(crate::ai::phone_model_ready).await.unwrap_or(false) },
            |r| Message::Ai(AiMsg::PhoneReady(r)),
        )
    }

    pub(crate) fn update_ai(&mut self, msg: AiMsg) -> Task<Message> {
        match msg {
            AiMsg::Mode(m) => {
                self.config.ai_mode = m;
                desktop_apps::save_config(&self.config);
                self.ai_test = None;
                Task::none()
            }
            AiMsg::UrlDraft(s) => {
                self.ai_url_draft = Some(s);
                Task::none()
            }
            AiMsg::ModelDraft(s) => {
                self.ai_model_draft = Some(s);
                Task::none()
            }
            AiMsg::KeyDraft(s) => {
                self.ai_key_draft = s;
                Task::none()
            }
            AiMsg::SaveProvider => {
                if let Some(u) = self.ai_url_draft.take() {
                    self.config.ai_url = u.trim().to_owned();
                }
                if let Some(m) = self.ai_model_draft.take() {
                    self.config.ai_model = m.trim().to_owned();
                }
                desktop_apps::save_config(&self.config);
                if !self.ai_key_draft.trim().is_empty() {
                    if let Err(e) = crate::ai::set_key(&self.ai_key_draft) {
                        self.ai_test = Some(Err(format!("The key wasn't saved: {e}")));
                    }
                    self.ai_key_draft.clear();
                }
                self.update_ai(AiMsg::Test)
            }
            AiMsg::Test => {
                self.ai_busy = true;
                self.ai_test = None;
                let at = self.ai_where();
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || crate::ai::chat(&at, "You are a helpful assistant. Answer briefly.", "Say hello in five words.", 40))
                            .await
                            .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |r| Message::Ai(AiMsg::Tested(r)),
                )
            }
            AiMsg::Tested(r) => {
                self.ai_busy = false;
                self.ai_test = Some(r);
                Task::none()
            }
            AiMsg::Download => {
                if self.ai_downloading {
                    return Task::none();
                }
                self.ai_downloading = true;
                self.ai_test = None;
                Task::perform(
                    async { tokio::task::spawn_blocking(crate::ai::download_phone_model).await.unwrap_or_else(|e| Err(e.to_string())) },
                    |r| Message::Ai(AiMsg::Downloaded(r)),
                )
            }
            AiMsg::Downloaded(r) => {
                self.ai_downloading = false;
                match r {
                    Ok(()) => {
                        self.ai_phone_ready = Some(true);
                        self.update_ai(AiMsg::Test)
                    }
                    Err(e) => {
                        self.ai_test = Some(Err(e));
                        Task::none()
                    }
                }
            }
            AiMsg::RemoveModel => Task::perform(
                async {
                    let _ = tokio::task::spawn_blocking(crate::ai::remove_phone_model).await;
                    false
                },
                |r| Message::Ai(AiMsg::PhoneReady(r)),
            ),
            AiMsg::PhoneReady(r) => {
                self.ai_phone_ready = Some(r);
                Task::none()
            }
            AiMsg::Progress => Task::none(),
            AiMsg::Tool(tool) => {
                let before = self.osk_ctx.before.clone();
                if before.trim().is_empty() || !self.osk_ctx.has_text || self.osk_ctx.sensitive() {
                    self.ai_tool = Some((tool, Err("Type something first: the tools rewrite the text before the cursor".into())));
                    return Task::none();
                }
                let (name, language) = match tool.split_once(':') {
                    Some((n, l)) => (n.to_owned(), l.to_owned()),
                    None => (tool.clone(), String::new()),
                };
                self.ai_tool = Some((tool, Err("Working…".into())));
                self.ai_tool_busy = true;
                let at = self.ai_where();
                let prompt = crate::ai::tool_prompt(&name, &language);
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || crate::ai::chat(&at, &prompt, &before, 400)).await.unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |r| Message::Ai(AiMsg::ToolDone(r)),
                )
            }
            AiMsg::ToolDone(r) => {
                self.ai_tool_busy = false;
                if let Some(t) = self.ai_tool.as_mut() {
                    t.1 = r;
                }
                Task::none()
            }
            AiMsg::ToolApply => {
                if let Some((_, Ok(text))) = self.ai_tool.take() {
                    // the text before the cursor, replaced (as autocorrect replaces a word)
                    let delete = self.osk_ctx.before.chars().count() as u32;
                    bridge::send_command(&BridgeCommand::InputReplace { delete, text });
                }
                Task::none()
            }
            AiMsg::ToolDismiss => {
                self.ai_tool = None;
                Task::none()
            }
            AiMsg::Summarize => {
                // the notifications as the person sees them (no app internals)
                let mut lines: Vec<String> = self
                    .hw
                    .notifications
                    .iter()
                    .filter(|n| n.clearable && !n.title.trim().is_empty())
                    .take(30)
                    .map(|n| format!("{}: {} — {}", if n.app_label.is_empty() { &n.app } else { &n.app_label }, n.title, n.text.chars().take(200).collect::<String>()))
                    .collect();
                lines.extend(self.linux_notifications.iter().take(10).map(|n| format!("{}: {} — {}", n.app_name, n.summary, n.body.chars().take(200).collect::<String>())));
                if lines.is_empty() {
                    return Task::none();
                }
                self.ai_summary = Some(Err("Summarizing…".into()));
                let at = self.ai_where();
                let text = lines.join("\n");
                Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            crate::ai::chat(
                                &at,
                                "Summarize these phone notifications for their owner in at most four short bullet points: what needs attention first. Use only what they say.",
                                &text,
                                200,
                            )
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    |r| Message::Ai(AiMsg::Summary(r)),
                )
            }
            AiMsg::Summary(r) => {
                self.ai_summary = Some(r);
                Task::none()
            }
            AiMsg::Ask(q) => {
                if q.trim().is_empty() || self.ai_answer.as_ref().is_some_and(|a| a.0 == q && a.1.is_none()) {
                    return Task::none();
                }
                self.ai_answer = Some((q.clone(), None));
                let at = self.ai_where();
                Task::perform(
                    async move {
                        let q2 = q.clone();
                        let r = tokio::task::spawn_blocking(move || {
                            crate::ai::chat(&at, "You are a helpful assistant on a phone. Answer in a few short sentences, in the language of the question.", &q2, 300)
                        })
                        .await
                        .unwrap_or_else(|e| Err(e.to_string()));
                        (q, r)
                    },
                    |(q, r)| Message::Ai(AiMsg::Answer(q, r)),
                )
            }
            AiMsg::Answer(q, r) => {
                if self.ai_answer.as_ref().is_some_and(|a| a.0 == q) {
                    self.ai_answer = Some((q, Some(r)));
                }
                Task::none()
            }
        }
    }

    /// Settings → AI
    pub(crate) fn view_ai_page(&self) -> Element<'_, Message> {
        let p = self.palette();
        let mode = self.config.ai_mode;
        let mut col = column![
            text("Writing tools in the keyboard, Ask in search, translation. Off until you choose where the language model runs.").size(12.5).color(p.text_muted),
            self.st_segmented(vec![
                (None, "Off".to_owned(), mode == 0, Message::Ai(AiMsg::Mode(0))),
                (None, "On this phone".to_owned(), mode == 1, Message::Ai(AiMsg::Mode(1))),
                (None, "A provider".to_owned(), mode == 2, Message::Ai(AiMsg::Mode(2))),
            ]),
        ]
        .spacing(10)
        .width(Length::Fill);
        let input = |placeholder: &'static str, value: &str, msg: fn(String) -> AiMsg, secure: bool| {
            text_input(placeholder, value).on_input(move |s| Message::Ai(msg(s))).secure(secure).padding([12, 14]).size(14.0).width(Length::Fill).style(self.st_input_style())
        };
        match mode {
            1 => {
                let card = match self.ai_phone_ready {
                    Some(true) => column![
                        text("Qwen2.5 1.5B is on this phone").size(14.5).color(p.text),
                        text("Private: nothing leaves the phone. Answers take several seconds on most phones.").size(12.5).color(p.text_muted),
                        self.st_button(Some("trash-2"), "Remove the model (frees 1.1 GB)", StTone::Destructive, Message::Ai(AiMsg::RemoveModel)),
                    ],
                    _ => {
                        let progress = if self.ai_downloading {
                            let got = std::fs::metadata(crate::ai::download_part()).map(|m| m.len()).unwrap_or(0);
                            format!("Downloading… {}%", got * 100 / crate::ai::PHONE_MODEL_BYTES)
                        } else {
                            "Download the model (1.1 GB)".to_owned()
                        };
                        column![
                            text("The phone needs a model: Qwen2.5 1.5B Instruct (Apache 2.0), checked after the download. Best on Wi-Fi.").size(12.5).color(p.text_muted),
                            self.st_button(Some("download"), progress, StTone::Accent, Message::Ai(AiMsg::Download)),
                        ]
                    }
                };
                col = col.push(self.st_card(card.spacing(8).padding(14)));
            }
            2 => {
                let url = self.ai_url_draft.clone().unwrap_or_else(|| self.config.ai_url.clone());
                let model = self.ai_model_draft.clone().unwrap_or_else(|| self.config.ai_model.clone());
                col = col.push(
                    self.st_card(
                        column![
                            text("Any OpenAI-compatible service: its address (ending in /v1), the model's name and your key. A model server on your computer works too.").size(12.5).color(p.text_muted),
                            input("https://api.example.com/v1", &url, AiMsg::UrlDraft, false),
                            input("Model", &model, AiMsg::ModelDraft, false),
                            input(if crate::ai::has_key() { "Key saved (type to replace)" } else { "API key" }, &self.ai_key_draft, AiMsg::KeyDraft, true),
                            self.st_button(None, "Save and test", StTone::Accent, Message::Ai(AiMsg::SaveProvider)),
                            text("What you send to the tools goes to this provider.").size(12.0).color(p.text_subtle),
                        ]
                        .spacing(8)
                        .padding(14),
                    ),
                );
            }
            _ => {}
        }
        if mode != 0 {
            col = col.push(self.st_button(Some("sparkles"), if self.ai_busy { "Testing…" } else { "Test" }, StTone::Normal, Message::Ai(AiMsg::Test)));
        }
        match &self.ai_test {
            Some(Ok(t)) => col = col.push(text(format!("The model says: {t}")).size(13.5).color(p.text)),
            Some(Err(e)) => col = col.push(text(e.clone()).size(13.0).color(p.danger)),
            None => {}
        }
        col.into()
    }

    /// The keyboard's writing tools panel (in place of the keys)
    pub(crate) fn view_writing_tools(&self) -> Element<'_, Message> {
        let p = self.palette();
        let chip = |label: String, tool: String| -> Element<'_, Message> {
            button(container(text(label).size(14.0).color(p.text)).padding([9, 14]))
                .on_press(Message::Ai(AiMsg::Tool(tool)))
                .padding(0)
                .style(move |_, _| button::Style {
                    background: Some(Background::Color(Color { a: 0.10, ..p.text })),
                    border: Border { radius: 18.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .into()
        };
        let mut tools = vec![
            chip("Proofread".into(), "proofread".into()),
            chip("Friendlier".into(), "friendly".into()),
            chip("Professional".into(), "professional".into()),
            chip("Shorter".into(), "shorter".into()),
        ];
        for lang in self.config.keyboard_languages.iter().take(4) {
            let name = crate::osk_layouts::lang(lang).english;
            tools.push(chip(format!("To {name}"), format!("translate:{name}")));
        }
        let mut col = column![].spacing(10).padding([8, 10]);
        // (a result shows on its own: the text and Replace / Cancel, without scrolling)
        if !matches!(self.ai_tool, Some((_, Ok(_)))) {
            col = col.push(row(tools).spacing(8).wrap().vertical_spacing(8.0));
        }
        if let Some((_, r)) = &self.ai_tool {
            match r {
                Ok(t) => {
                    col = col.push(container(text(t.clone()).size(14.0).color(p.text)).padding(10).width(Length::Fill).style(move |_| container::Style {
                        background: Some(Background::Color(Color { a: 0.08, ..p.text })),
                        border: Border { radius: 12.0.into(), ..Default::default() },
                        ..Default::default()
                    }));
                    col = col.push(
                        row![
                            enz_button("Replace", Message::Ai(AiMsg::ToolApply)).kind(ButtonKind::Accent).into_element(),
                            enz_button("Cancel", Message::Ai(AiMsg::ToolDismiss)).kind(ButtonKind::Secondary).into_element(),
                        ]
                        .spacing(8),
                    );
                }
                Err(e) => col = col.push(text(e.clone()).size(13.0).color(p.text_muted)),
            }
        }
        iced::widget::scrollable(col).height(Length::Fill).into()
    }

    /// Control Center: Summarize, or the summary
    pub(crate) fn view_notif_summary(&self) -> Option<Element<'_, Message>> {
        let count = self.hw.notifications.iter().filter(|n| n.clearable).count() + self.linux_notifications.len();
        if !self.ai_on() || count < 3 {
            return None;
        }
        let p = self.palette();
        let body: Element<'_, Message> = match &self.ai_summary {
            Some(Ok(t)) => column![text(t.clone()).size(14.0).color(p.text), enz_button("Again", Message::Ai(AiMsg::Summarize)).kind(ButtonKind::Quiet).into_element()].spacing(6).into(),
            Some(Err(e)) => text(e.clone()).size(13.0).color(p.text_muted).into(),
            None => enz_button(format!("Summarize {count} notifications"), Message::Ai(AiMsg::Summarize)).kind(ButtonKind::Secondary).icon("sparkles").into_element(),
        };
        let bg = p.surface_elevated;
        Some(container(body).padding([10, 14]).width(Length::Fill).style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            border: Border { radius: 18.0.into(), ..Default::default() },
            ..Default::default()
        }).into())
    }

    /// Search: "Ask" for the query, and the answer once it came
    pub(crate) fn view_search_ask(&self, q: &str) -> Option<Element<'_, Message>> {
        if !self.ai_on() || q.split_whitespace().count() < 2 {
            return None;
        }
        let p = self.palette();
        let body: Element<'_, Message> = match &self.ai_answer {
            Some((asked, None)) if asked == q => text("Thinking…").size(14.0).color(p.text_muted).into(),
            Some((asked, Some(Ok(a)))) if asked == q => text(a.clone()).size(14.5).color(p.text).into(),
            Some((asked, Some(Err(e)))) if asked == q => text(e.clone()).size(13.0).color(p.danger).into(),
            _ => enz_button(format!("Ask: {q}"), Message::Ai(AiMsg::Ask(q.to_owned()))).kind(ButtonKind::Secondary).icon("sparkles").into_element(),
        };
        Some(container(body).padding([10, 14]).width(Length::Fill).style(move |_| container::Style {
            background: Some(Background::Color(Color { a: 0.08, ..p.text })),
            border: Border { radius: 14.0.into(), ..Default::default() },
            ..Default::default()
        }).into())
    }
}
