//! The question before a page's unsaved input is dropped: the toolkit's confirmation as the phone's lower card.
use super::*;
use enzui_core::{confirm::ConfirmState, modal::DismissCause};
use enzui_widgets::confirm_dialog::{confirm_dialog_host, enz_confirm_dialog, ConfirmDialogEvent};

/// `page` with "Discard …?" over it while `ask`; anything but Discard goes back to the page.
/// (Hosted while not shown too, so the page keeps its scroll position.)
pub(crate) fn discard_card<'a>(
    page: Element<'a, Message>,
    ask: bool,
    title: &str,
    message: &str,
    discard: Message,
) -> Element<'a, Message> {
    static STATE: std::sync::LazyLock<ConfirmState> = std::sync::LazyLock::new(|| ConfirmState::new(None));
    let answer = move |event| match event {
        ConfirmDialogEvent::Resolved(DismissCause::DefaultAction) => discard.clone(),
        _ => Message::SettingsKeyBack,
    };
    let dialog = ask.then(|| {
        enz_confirm_dialog(title, message, &STATE, answer.clone())
            .phone_card(true)
            .destructive(true)
            .confirm_label("Discard")
            .cancel_label("Keep editing")
    });
    confirm_dialog_host(page, dialog, answer)
}
