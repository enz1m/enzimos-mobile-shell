//! Screenshots and web downloads

use super::*;

impl PhoneShell {
    /// The last screenshot in Photos (that picture, not just the library)
    pub(crate) fn open_screenshot(&mut self) -> Task<Message> {
        let photos = "io.github.enzui.Photos.desktop".to_owned();
        match self.last_screenshot.clone().filter(|p| p.exists()) {
            Some(p) => self.update(Message::OpenFromAndroid(crate::paths::for_apps(&p).to_string_lossy().into_owned(), Some(photos))),
            None => self.launch_by_id(&photos),
        }
    }

    /// One of the shell's own notifications (screenshots, recordings): posted like an app's
    pub(crate) fn post_shell_notification(
        &mut self,
        id: u32,
        app: &str,
        icon: &str,
        summary: String,
        body: String,
        actions: &[(&str, &str)],
    ) -> Task<Message> {
        let n = notifications::LinuxNotification {
            id,
            app_name: app.into(),
            app_icon: icon.into(),
            summary,
            body,
            timestamp_secs: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            actions: actions.iter().map(|(k, l)| ((*k).to_owned(), (*l).to_owned())).collect(),
            transient: id == screen_record::RECORDING_NOTIF
                || (matches!(id, crate::quickshare::QS_NOTIF | crate::link::NEARBY_NOTIF) && !actions.is_empty()),
            ..Default::default()
        };
        self.update(Message::LinuxNotif(notifications::LinuxNotifEvent::Posted(n)))
    }

    /// Screen recording (screen_record.rs)
    pub(crate) fn update_screen_record(&mut self, message: Message) -> Task<Message> {
        use screen_record::State;
        match message {
            Message::ScreenRecordTile => match self.rec_state {
                State::Recording(_) | State::Starting => self.update(Message::ScreenRecordStop),
                State::Idle => {
                    self.rec_sheet = !self.rec_sheet;
                    Task::none()
                }
                // (a tap in the countdown calls it off)
                State::Countdown(_) => {
                    self.rec_state = State::Idle;
                    Task::none()
                }
                State::Stopping => Task::none(),
            },
            Message::ScreenRecordSound(sound) => {
                self.rec_sound = sound;
                Task::none()
            }
            Message::ScreenRecordCancel => {
                self.rec_sheet = false;
                Task::none()
            }
            Message::ScreenRecordStart => {
                self.rec_sheet = false;
                if self.rec_state.busy() {
                    return Task::none();
                }
                // the Control Center goes; the status bar counts 3, 2, 1
                self.rec_state = State::Countdown(3);
                self.close_shade_window()
            }
            Message::ScreenRecordTick => match self.rec_state {
                State::Countdown(n) if n > 1 => {
                    self.rec_state = State::Countdown(n - 1);
                    Task::none()
                }
                State::Countdown(_) => {
                    self.rec_state = State::Starting;
                    let sound = self.rec_sound;
                    Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || screen_record::start(sound))
                                .await
                                .unwrap_or_else(|e| Err(e.to_string()))
                        },
                        Message::ScreenRecordStarted,
                    )
                }
                // (now and then: still recording? Android can end it: the encoder, a restart)
                State::Recording(since) if since.elapsed().as_secs() % 15 == 14 => Task::perform(
                    async { tokio::task::spawn_blocking(screen_record::recording).await.unwrap_or(true) },
                    |on| if on { Message::ScreenRecordTick } else { Message::ScreenRecordStop },
                ),
                _ => Task::none(),
            },
            Message::ScreenRecordStarted(Ok(())) => {
                if !matches!(self.rec_state, State::Starting) {
                    // called off meanwhile: stop what started
                    return self.update(Message::ScreenRecordStop);
                }
                self.rec_state = State::Recording(Instant::now());
                let sound = self.rec_sound;
                self.post_shell_notification(
                    screen_record::RECORDING_NOTIF,
                    "Screen recorder",
                    "circle-dot",
                    "Recording the screen".into(),
                    format!("{} · Tap to stop", sound.label()),
                    &[("default", "Stop"), ("stop", "Stop")],
                )
            }
            Message::ScreenRecordStarted(Err(e)) => {
                log::warn!("screen recording: {e}");
                self.rec_state = State::Idle;
                self.post_shell_notification(
                    screen_record::SAVED_NOTIF,
                    "Screen recorder",
                    "circle-dot",
                    "Screen recording didn't start".into(),
                    e,
                    &[],
                )
            }
            Message::ScreenRecordStop => {
                if !matches!(self.rec_state, State::Recording(_) | State::Starting) {
                    return Task::none();
                }
                self.rec_state = State::Stopping;
                self.linux_notifications.retain(|n| n.id != screen_record::RECORDING_NOTIF);
                Task::perform(
                    async {
                        tokio::task::spawn_blocking(screen_record::stop)
                            .await
                            .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    Message::ScreenRecordStopped,
                )
            }
            Message::ScreenRecordStopped(result) => {
                self.rec_state = State::Idle;
                self.linux_notifications.retain(|n| n.id != screen_record::RECORDING_NOTIF);
                match result {
                    Ok(path) => {
                        let name = screen_record::shown_name(&path);
                        self.last_recording = Some(path);
                        self.post_shell_notification(
                            screen_record::SAVED_NOTIF,
                            "Screen recorder",
                            "video",
                            "Screen recording saved".into(),
                            format!("Videos › Screen recordings › {name}"),
                            &[("default", "Open"), ("share", "Share"), ("delete", "Delete")],
                        )
                    }
                    Err(e) => {
                        log::warn!("screen recording: {e}");
                        self.post_shell_notification(
                            screen_record::SAVED_NOTIF,
                            "Screen recorder",
                            "video",
                            "Screen recording not saved".into(),
                            e,
                            &[],
                        )
                    }
                }
            }
            _ => Task::none(),
        }
    }

    /// Screenshots and finished web downloads
    pub(crate) fn update_captures(&mut self, message: Message) -> Task<Message> {
        match message {
                Message::ScreenshotNow => {
                    bridge::send_command(&BridgeCommand::Screenshot);
                    Task::none()
                }
                Message::ScreenshotPreviewTap => {
                    let close = self.close_screenshot_preview();
                    self.linux_notifications.retain(|n| n.id != screenshot::SCREENSHOT_NOTIF);
                    Task::batch([close, self.open_screenshot()])
                }
                Message::ScreenshotPreviewShare => {
                    let close = self.close_screenshot_preview();
                    // (its banner goes too, if it's still up)
                    let close = if self.heads_up.as_ref().is_some_and(|h| h.0 == "Screenshots") {
                        Task::batch([close, self.update(Message::DismissHeadsUp)])
                    } else {
                        close
                    };
                    self.linux_notifications.retain(|n| n.id != screenshot::SCREENSHOT_NOTIF);
                    match self.last_screenshot.clone() {
                        Some(path) => Task::batch([close, self.update(Message::ShareFiles(vec![path]))]),
                        None => close,
                    }
                }
                Message::ScreenshotPreviewDelete => {
                    let close = self.close_screenshot_preview();
                    // (its banner goes too, if it's still up)
                    let close = if self.heads_up.as_ref().is_some_and(|h| h.0 == "Screenshots") {
                        Task::batch([close, self.update(Message::DismissHeadsUp)])
                    } else {
                        close
                    };
                    self.linux_notifications.retain(|n| n.id != screenshot::SCREENSHOT_NOTIF);
                    if let Some(path) = self.last_screenshot.take()
                        && let Err(e) = std::fs::remove_file(&path)
                    {
                        log::warn!("delete {}: {e}", path.display());
                    }
                    self.status_toast = Some("Screenshot deleted".into());
                    close
                }
                Message::ScreenshotSaved(result) => {
                    let preview = if result.is_ok() { self.show_screenshot_preview() } else { Task::none() };
                    if let Ok(name) = &result {
                        self.last_screenshot = Some(screenshot::folder().join(name));
                        // the picture in the corner says it was taken (with Share / Delete): no
                        // notification too, unless the picture couldn't show
                        if self.preview_window.is_some() {
                            return preview;
                        }
                    }
                    let (summary, body) = match &result {
                        Ok(name) => ("Screenshot saved".to_owned(), format!("Pictures › Screenshots › {name}")),
                        Err(e) => {
                            log::warn!("screenshot: {e}");
                            ("Screenshot not saved".to_owned(), e.clone())
                        }
                    };
                    let n = notifications::LinuxNotification {
                        id: screenshot::SCREENSHOT_NOTIF,
                        app_name: "Screenshots".into(),
                        app_icon: "image".into(),
                        summary,
                        body,
                        timestamp_secs: std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_secs())
                            .unwrap_or(0),
                        actions: if result.is_ok() {
                            [("default", "Open"), ("share", "Share"), ("delete", "Delete")]
                                .map(|(k, l)| (k.to_owned(), l.to_owned()))
                                .to_vec()
                        } else {
                            Vec::new()
                        },
                        ..Default::default()
                    };
                    let posted = self.update(Message::LinuxNotif(notifications::LinuxNotifEvent::Posted(n)));
                    Task::batch([preview, posted])
                }
                Message::WebDownloaded(web_downloads::Event::Progress(name, bytes)) => {
                    // Android's "Downloading …" notification: updated in place, never a banner
                    let next = screenshot::SHELL_NOTIF_BASE + 0x2_0000 + (self.web_download_count % 0xFF00);
                    let id = *self.web_download_progress.entry(name.clone()).or_insert(next);
                    if id == next {
                        self.web_download_count = self.web_download_count.wrapping_add(1);
                    }
                    let n = notifications::LinuxNotification {
                        id,
                        app_name: "Browser".into(),
                        app_icon: "download".into(),
                        summary: "Downloading".to_owned(),
                        transient: true,
                        body: format!("{name} · {}", human_size(bytes)),
                        timestamp_secs: std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_secs())
                            .unwrap_or(0),
                        actions: Vec::new(),
                        ..Default::default()
                    };
                    self.linux_notifications.post(n);
                    Task::none()
                }
                Message::WebDownloaded(web_downloads::Event::Stopped(name)) => {
                    if let Some(id) = self.web_download_progress.remove(&name) {
                        self.linux_notifications.retain(|x| x.id != id);
                    }
                    Task::none()
                }
                Message::WebDownloaded(web_downloads::Event::Done(source, result)) => {
                    if let Some(id) = self.web_download_progress.remove(&source) {
                        self.linux_notifications.retain(|x| x.id != id);
                    }
                    let (summary, body, path) = match result {
                        Ok(path) => {
                            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            ("Download complete".to_owned(), format!("{name} · Downloads"), Some(path))
                        }
                        Err(e) => ("Download not saved to Downloads".to_owned(), e, None),
                    };
                    // its own id per download (Android stacks one per file); ids cycle in their range
                    let id = screenshot::SHELL_NOTIF_BASE + 0x100 + (self.web_download_count % 0xFF00);
                    self.web_download_count = self.web_download_count.wrapping_add(1);
                    if let Some(path) = path {
                        self.web_download_notifs.insert(id, path);
                    }
                    let n = notifications::LinuxNotification {
                        id,
                        app_name: "Browser".into(),
                        app_icon: "download".into(),
                        summary,
                        body,
                        timestamp_secs: std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_secs())
                            .unwrap_or(0),
                        actions: vec![("default".into(), "Open".into())],
                        ..Default::default()
                    };
                    self.update(Message::LinuxNotif(notifications::LinuxNotifEvent::Posted(n)))
                }
            _ => Task::none(),
        }
    }
}
