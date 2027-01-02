//! Notifications of Windows. Crontray has no package, so Windows knows it by a
//! name that it registers for the current user.
#![allow(unsafe_code)]

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
};

use windows::{
    Data::Xml::Dom::XmlDocument,
    Foundation::TypedEventHandler,
    UI::Notifications::{ToastNotification, ToastNotificationManager},
    Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW},
    core::{Error, HSTRING, h},
};

use super::{Notification, Notifier, NotifyError, Target};

/// The name by which Windows knows Crontray, also in the setup program.
const APP_ID: &str = "io.github.gddario.Crontray";
/// Windows tells of a click only while the notification is held here.
const HELD: usize = 20;

/// Takes the place that the user chose by clicking. Must not block.
type Choose = Arc<dyn Fn(Target) + Send + Sync>;

pub struct ToastNotifier {
    choose: Choose,
    shown: Mutex<VecDeque<ToastNotification>>,
}

impl ToastNotifier {
    pub fn new(choose: impl Fn(Target) + Send + Sync + 'static) -> Self {
        Self {
            choose: Arc::new(choose),
            shown: Mutex::default(),
        }
    }

    fn toast(&self, notification: &Notification) -> Result<ToastNotification, Error> {
        let toast = ToastNotification::CreateToastNotification(&document(notification)?)?;
        let (choose, target) = (self.choose.clone(), notification.target.clone());
        toast.Activated(&TypedEventHandler::new(move |_, _| {
            choose(target.clone());
            Ok(())
        }))?;

        Ok(toast)
    }
}

impl Notifier for ToastNotifier {
    fn show(&self, notification: &Notification) -> Result<(), NotifyError> {
        let show = || {
            // Each time, as another program may have cleaned it up.
            register()?;
            let toast = self.toast(notification)?;
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?
                .Show(&toast)?;
            Ok::<_, Error>(toast)
        };
        let toast = show().map_err(|_| NotifyError)?;

        let mut shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        if shown.len() == HELD {
            shown.pop_front();
        }
        shown.push_back(toast);

        Ok(())
    }
}

/// The names of tasks are set as text and never read as markup.
fn document(notification: &Notification) -> Result<XmlDocument, Error> {
    let document = XmlDocument::new()?;
    document.LoadXml(h!(
        "<toast><visual><binding template=\"ToastGeneric\"><text/><text/></binding></visual></toast>"
    ))?;
    let lines = document.GetElementsByTagName(h!("text"))?;
    for (index, text) in [&notification.title, &notification.body]
        .into_iter()
        .enumerate()
    {
        let text = document.CreateTextNode(&HSTRING::from(printable(text)))?;
        lines.Item(index as u32)?.AppendChild(&text)?;
    }

    Ok(document)
}

/// Without the characters that a document cannot contain.
fn printable(text: &str) -> String {
    text.chars()
        .filter(|character| *character == '\n' || !character.is_control())
        .collect()
}

/// Gives the name that is shown above the notifications.
fn register() -> Result<(), Error> {
    let key = HSTRING::from(format!(r"Software\Classes\AppUserModelId\{APP_ID}"));
    let name = h!("Crontray");
    // With the zero at its end.
    let size = (name.len() + 1) * 2;
    // SAFETY: the texts are terminated, and the name has `size` bytes.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &key,
            h!("DisplayName"),
            REG_SZ.0,
            Some(name.as_ptr().cast()),
            size as u32,
        )
    }
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ct_ntf_09_markup_escaped() {
        let document = document(&Notification {
            title: "R&D <nightly>\u{1} failed".into(),
            body: "</text><image src=\"x\"/>\nline 2".into(),
            target: Target::Tasks,
        })
        .unwrap();

        let sent = document.GetXml().unwrap().to_string_lossy();

        assert!(
            sent.contains("<text>R&amp;D &lt;nightly&gt; failed</text>"),
            "{sent}"
        );
        assert!(!sent.contains("<image"), "{sent}");
        let lines = document.GetElementsByTagName(h!("text")).unwrap();
        assert_eq!(lines.Length().unwrap(), 2);
        let title = lines.Item(0).unwrap().InnerText().unwrap();
        assert_eq!(title, "R&D <nightly> failed");
    }

    #[test]
    #[ignore = "shows a notification"]
    fn a_notification_is_taken_by_windows() {
        let notifier = ToastNotifier::new(|_| {});

        let shown = notifier.show(&Notification {
            title: "backup failed".into(),
            body: "A test of Crontray".into(),
            target: Target::Tasks,
        });

        assert_eq!(shown, Ok(()));
    }
}
