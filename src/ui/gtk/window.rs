//! The main window with its pages.

use std::{cell::Cell, rc::Rc};

use gtk4::{self as gtk, glib, prelude::*};
use jiff::tz::TimeZone;
use tokio::sync::mpsc;

use super::{about::AboutPage, tasks::TasksPage};
use crate::{
    app::{
        events::{AppCommand, DELIVERED_PAGES, Page},
        state::AppState,
    },
    ui::{View, about::AboutViewModel, labels, tasks::TaskListViewModel},
};

pub(super) struct MainWindow {
    window: gtk::Window,
    pages: gtk::Stack,
    refresh: gtk::Button,
    tasks: TasksPage,
    about: AboutPage,
    open: Rc<Cell<bool>>,
}

impl MainWindow {
    pub(super) fn new(commands: mpsc::Sender<AppCommand>) -> Self {
        let tasks = TasksPage::new(commands.clone());
        let about = AboutPage::new();
        let pages = gtk::Stack::new();
        for page in DELIVERED_PAGES {
            let content: &gtk::Widget = match page {
                Page::AllTasks => tasks.widget(),
                Page::About => about.widget(),
                // Not delivered yet.
                _ => continue,
            };
            pages.add_titled(content, Some(labels::page(*page)), labels::page(*page));
        }

        let refresh = gtk::Button::with_label("Refresh");
        refresh.connect_clicked(move |_| {
            // The user can press it again if the queue is full.
            let _ = commands.try_send(AppCommand::Refresh);
        });
        let header = gtk::HeaderBar::new();
        header.set_title_widget(Some(&gtk::StackSwitcher::builder().stack(&pages).build()));
        header.pack_start(&refresh);

        let window = gtk::Window::builder()
            .title("Crontray")
            .default_width(1100)
            .default_height(640)
            .titlebar(&header)
            .child(&pages)
            .build();
        let open = Rc::new(Cell::new(true));
        window.connect_close_request({
            let open = open.clone();
            move |_| {
                open.set(false);
                // Goes on to destroy the window, which frees what it shows.
                glib::Propagation::Proceed
            }
        });

        Self {
            window,
            pages,
            refresh,
            tasks,
            about,
            open,
        }
    }

    /// Whether the user has not closed it.
    pub(super) fn is_open(&self) -> bool {
        self.open.get()
    }

    /// Brings it in front of the other windows.
    pub(super) fn present(&self, view: &View) {
        let page = match view {
            View::Last => None,
            View::Page(page) => Some(*page),
            View::Task(_) => Some(Page::AllTasks),
        };
        if let Some(page) = page {
            self.pages.set_visible_child_name(labels::page(page));
        }
        self.window.present();
        if let View::Task(task) = view {
            self.tasks.select(task);
        }
    }

    pub(super) fn show(&self, state: &AppState) {
        let monitor = &state.monitor;
        self.refresh.set_sensitive(!monitor.refreshing);
        self.tasks
            .show(TaskListViewModel::new(state, &TimeZone::system()));
        self.about.show(&AboutViewModel::new(monitor));
    }
}
