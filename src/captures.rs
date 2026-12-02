//! Screenshots and web downloads

use super::*;

impl PhoneShell {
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
                    Task::batch([close, self.launch_by_id("io.github.enzui.Photos.desktop")])
                }
                Message::ScreenshotSaved(result) => {
                    let preview = if result.is_ok() { self.show_screenshot_preview() } else { Task::none() };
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
                        actions: vec![("default".into(), "Open".into())],
                        desktop_entry: None,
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
                        body: format!("{name} · {}", human_size(bytes)),
                        timestamp_secs: std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_secs())
                            .unwrap_or(0),
                        actions: Vec::new(),
                        desktop_entry: None,
                    };
                    self.linux_notifications.retain(|x| x.id != id);
                    self.linux_notifications.insert(0, n);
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
                        desktop_entry: None,
                    };
                    self.update(Message::LinuxNotif(notifications::LinuxNotifEvent::Posted(n)))
                }
            _ => Task::none(),
        }
    }
}
