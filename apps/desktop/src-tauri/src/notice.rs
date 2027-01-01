//! System notifications.
//!
//! The notification plugin names the sender by the bundle's identifier, which
//! Windows knows from an installer's Start menu shortcut. The Store's package
//! has an identity of its own instead, and no such shortcut: there the
//! notification goes through that identity (#541), or Windows drops it and the
//! plugin says nothing.

use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

/// Shows a notification. `Ok` means the system took it, not that it was seen:
/// outside the Store's package, the plugin shows it in the background and drops
/// its failure.
pub(crate) fn show(app: &AppHandle, title: &str, body: &str) -> Result<(), String> {
    #[cfg(windows)]
    if crate::msix::packaged() {
        return packaged::show(title, body).map_err(|e| e.to_string());
    }
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|e| e.to_string())
}

#[cfg(windows)]
mod packaged {
    use windows::core::HSTRING;
    use windows::UI::Notifications::{
        ToastNotification, ToastNotificationManager, ToastTemplateType,
    };

    /// Without an identifier, the notifier is the package's.
    pub(super) fn show(title: &str, body: &str) -> windows::core::Result<()> {
        let toast = ToastNotificationManager::GetTemplateContent(ToastTemplateType::ToastText02)?;
        let lines = toast.GetElementsByTagName(&HSTRING::from("text"))?;
        for (i, text) in [title, body].into_iter().enumerate() {
            let text = toast.CreateTextNode(&HSTRING::from(text))?;
            lines.Item(i as u32)?.AppendChild(&text)?;
        }
        ToastNotificationManager::CreateToastNotifier()?
            .Show(&ToastNotification::CreateToastNotification(&toast)?)
    }
}
