//! The page about Crontray itself.

use gtk4::{self as gtk, prelude::*};

use crate::ui::about::AboutViewModel;

pub(super) struct AboutPage {
    root: gtk::Widget,
    text: gtk::Label,
}

impl AboutPage {
    pub(super) fn new() -> Self {
        let text = gtk::Label::builder()
            .selectable(true)
            // Can be copied, but is not where the keyboard starts.
            .focusable(false)
            .xalign(0.0)
            .yalign(0.0)
            .wrap(true)
            .margin_top(18)
            .margin_bottom(18)
            .margin_start(18)
            .margin_end(18)
            .build();

        Self {
            root: text.clone().upcast(),
            text,
        }
    }

    pub(super) fn widget(&self) -> &gtk::Widget {
        &self.root
    }

    pub(super) fn show(&self, about: &AboutViewModel) {
        let mut lines = vec![
            format!("{} {}", about.name, about.version),
            format!("License: {}", about.license),
            format!("Built for: {}", about.target),
            String::new(),
        ];
        lines.extend(
            about
                .integrations
                .iter()
                .map(|(name, health)| format!("{name}: {health}")),
        );

        self.text.set_text(&lines.join("\n"));
    }
}
