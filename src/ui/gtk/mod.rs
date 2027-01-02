//! The GTK window. Nothing of the toolkit is started before the window is first
//! asked for, as most of the time only the tray is used.

mod about;
mod tasks;
mod window;

use std::{
    sync::{Mutex, PoisonError},
    thread,
};

use gtk4::glib;
use tokio::sync::mpsc;

use super::{View, WindowHost};
use crate::app::{
    events::{AppCommand, Page},
    lifecycle::StateReceiver,
};
use window::MainWindow;

/// The page of a window that is opened without naming one.
const FIRST_PAGE: Page = Page::AllTasks;

/// Shows the window on a thread that belongs to the toolkit.
pub struct GtkHost {
    state: StateReceiver,
    commands: mpsc::Sender<AppCommand>,
    /// To the thread of the toolkit, once there is one.
    requests: Mutex<Option<mpsc::UnboundedSender<View>>>,
}

impl GtkHost {
    pub fn new(state: StateReceiver, commands: mpsc::Sender<AppCommand>) -> Self {
        Self {
            state,
            commands,
            requests: Mutex::new(None),
        }
    }
}

impl WindowHost for GtkHost {
    fn open(&self, view: View) {
        let mut requests = self.requests.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(thread) = &*requests
            && thread.send(view.clone()).is_ok()
        {
            return;
        }

        let (sender, received) = mpsc::unbounded_channel();
        // The receiver is held here, so this cannot fail.
        let _ = sender.send(view);
        let (state, commands) = (self.state.clone(), self.commands.clone());
        let started = thread::Builder::new()
            .name("window".into())
            .spawn(move || run(received, state, commands));
        match started {
            Ok(_) => *requests = Some(sender),
            Err(_) => tracing::error!("the window cannot be shown"),
        }
    }
}

/// Runs the toolkit until the process ends. It cannot be started twice, so it
/// stays when the window is closed.
fn run(
    mut requests: mpsc::UnboundedReceiver<View>,
    mut state: StateReceiver,
    commands: mpsc::Sender<AppCommand>,
) {
    if gtk4::init().is_err() {
        tracing::error!("the window cannot be shown");
        return;
    }

    let main = glib::MainLoop::new(None, false);
    let ended = main.clone();
    glib::spawn_future_local(async move {
        let mut window: Option<MainWindow> = None;
        loop {
            tokio::select! {
                request = requests.recv() => {
                    let Some(view) = request else { break };
                    let open = match window.take().filter(MainWindow::is_open) {
                        Some(open) => {
                            open.present(&view);
                            open
                        }
                        None => {
                            let new = MainWindow::new(commands.clone());
                            new.show(&state.snapshot());
                            new.present(match &view {
                                View::Last => &View::Page(FIRST_PAGE),
                                other => other,
                            });
                            new
                        }
                    };
                    window = Some(open);
                }
                changed = state.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    window = window.filter(MainWindow::is_open);
                    if let Some(window) = &window {
                        window.show(&state.snapshot());
                    }
                }
            }
        }
        ended.quit();
    });
    main.run();
}
