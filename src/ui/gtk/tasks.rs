//! The page with all scheduled tasks. Every text is set as plain text, never as
//! markup, because it comes from the definitions of tasks.

use std::cell::RefCell;

use gtk4::{self as gtk, gio, glib, pango, prelude::*};
use tokio::sync::mpsc;

use crate::{
    app::events::AppCommand,
    scheduler::models::TaskId,
    ui::tasks::{TaskListViewModel, TaskRow},
};

/// The title of a column, its width, and what it shows.
type Column = (&'static str, i32, fn(&TaskRow) -> &str);

const COLUMNS: [Column; 8] = [
    ("Status", 110, |row| row.status),
    ("Name", 240, |row| &row.name),
    ("Schedule", 220, |row| &row.schedule),
    ("Last run", 180, |row| &row.last_run),
    ("Last result", 260, |row| &row.last_result),
    ("Next run", 180, |row| &row.next_run),
    ("Account", 140, |row| &row.owner),
    ("Folder", 260, |row| &row.source),
];

pub(super) struct TasksPage {
    root: gtk::Widget,
    summary: gtk::Label,
    notices: gtk::Label,
    table: gtk::ColumnView,
    rows: gio::ListStore,
    selection: gtk::SingleSelection,
    shown: RefCell<Option<TaskListViewModel>>,
}

impl TasksPage {
    pub(super) fn new(commands: mpsc::Sender<AppCommand>) -> Self {
        let summary = line();
        summary.add_css_class("title-4");
        let notices = line();
        notices.add_css_class("dim-label");
        // Can be copied, but is not where the keyboard starts.
        notices.set_selectable(true);
        notices.set_focusable(false);

        let rows = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::SingleSelection::builder()
            .model(&rows)
            .autoselect(false)
            .can_unselect(true)
            .build();
        let table = gtk::ColumnView::new(Some(selection.clone()));
        table.set_show_row_separators(true);
        for column in COLUMNS {
            table.append_column(&table_column(column));
        }
        let scroller = gtk::ScrolledWindow::builder()
            .child(&table)
            .vexpand(true)
            .build();

        let seen = gtk::Button::with_label("Mark failure as seen");
        seen.set_halign(gtk::Align::End);
        seen.set_sensitive(false);
        selection.connect_selected_item_notify({
            let seen = seen.clone();
            move |selection| seen.set_sensitive(selected_failure(selection).is_some())
        });
        seen.connect_clicked({
            let selection = selection.clone();
            move |_| {
                if let Some(failure) = selected_failure(&selection) {
                    // The user can press it again if the queue is full.
                    let _ = commands.try_send(failure);
                }
            }
        });

        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        root.append(&summary);
        root.append(&notices);
        root.append(&scroller);
        root.append(&seen);

        Self {
            root: root.upcast(),
            summary,
            notices,
            table,
            rows,
            selection,
            shown: RefCell::new(None),
        }
    }

    pub(super) fn widget(&self) -> &gtk::Widget {
        &self.root
    }

    /// Leaves the table alone when nothing in it has changed, so that it keeps
    /// its place.
    pub(super) fn show(&self, page: TaskListViewModel) {
        let mut shown = self.shown.borrow_mut();
        self.summary.set_text(&page.summary);
        self.notices.set_text(&page.notices.join("\n"));
        self.notices.set_visible(!page.notices.is_empty());

        if shown.as_ref().is_none_or(|old| old.rows != page.rows) {
            let selected = selected_row(&self.selection).map(|row| row.id);
            let rows: Vec<_> = page
                .rows
                .iter()
                .map(|row| glib::BoxedAnyObject::new(row.clone()))
                .collect();
            self.rows.splice(0, self.rows.n_items(), &rows);

            let again = selected.and_then(|id| position(&page, &id));
            self.selection
                .set_selected(again.unwrap_or(gtk::INVALID_LIST_POSITION));
        }
        *shown = Some(page);
    }

    /// Selects the task and brings it into view. Nothing when it is gone.
    pub(super) fn select(&self, task: &TaskId) {
        let shown = self.shown.borrow();
        let Some(index) = shown.as_ref().and_then(|page| position(page, task)) else {
            return;
        };
        // Not during the call, which may make the list ask for its rows.
        drop(shown);
        let flags = gtk::ListScrollFlags::SELECT | gtk::ListScrollFlags::FOCUS;
        self.table.scroll_to(index, None, flags, None);
    }
}

fn position(page: &TaskListViewModel, task: &TaskId) -> Option<u32> {
    let index = page.rows.iter().position(|row| row.id == *task)?;

    u32::try_from(index).ok()
}

fn line() -> gtk::Label {
    gtk::Label::builder().xalign(0.0).wrap(true).build()
}

fn table_column((title, width, text): Column) -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        if let Some(cell) = item.downcast_ref::<gtk::ListItem>() {
            let label = gtk::Label::builder()
                .xalign(0.0)
                .ellipsize(pango::EllipsizeMode::End)
                .build();
            cell.set_child(Some(&label));
        }
    });
    factory.connect_bind(move |_, item| {
        let Some(cell) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let label = cell.child().and_downcast::<gtk::Label>();
        let row = cell.item().and_downcast::<glib::BoxedAnyObject>();
        if let (Some(label), Some(row)) = (label, row) {
            let row = row.borrow::<TaskRow>();
            label.set_text(text(&row));
            // The whole text, for when it does not fit.
            label.set_tooltip_text(Some(text(&row)));
        }
    });

    gtk::ColumnViewColumn::builder()
        .title(title)
        .factory(&factory)
        .fixed_width(width)
        .resizable(true)
        .build()
}

fn selected_row(selection: &gtk::SingleSelection) -> Option<TaskRow> {
    let item = selection
        .selected_item()
        .and_downcast::<glib::BoxedAnyObject>()?;
    let row = item.borrow::<TaskRow>().clone();

    Some(row)
}

fn selected_failure(selection: &gtk::SingleSelection) -> Option<AppCommand> {
    selected_row(selection)?
        .failure
        .map(AppCommand::Acknowledge)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        core::ids::{IdGenerator, SequentialIdGenerator},
        scheduler::models::tests::task,
    };

    fn page(rows: Vec<TaskRow>) -> TaskListViewModel {
        TaskListViewModel {
            summary: String::new(),
            notices: Vec::new(),
            rows,
        }
    }

    /// Also what an update of the list does to the selection.
    #[test]
    #[ignore = "starts the window toolkit"]
    fn a_selected_failure_can_be_marked_as_seen() {
        gtk::init().unwrap();
        let (sender, mut commands) = mpsc::channel(1);
        let tasks = TasksPage::new(sender);
        let button = tasks.root.last_child().and_downcast::<gtk::Button>();
        let button = button.unwrap();
        let failure = SequentialIdGenerator::default().new_execution_id().into();
        let row = |name: &str, failure| TaskRow {
            id: task(name).id,
            name: name.into(),
            source: String::new(),
            scheduler: "Mock",
            owner: String::new(),
            schedule: String::new(),
            next_run: String::new(),
            last_run: String::new(),
            status: "Failed",
            last_result: String::new(),
            failure,
        };
        let failed = row("backup", Some(failure));

        tasks.show(page(vec![failed.clone(), row("update", None)]));
        assert!(!button.is_sensitive());
        tasks.selection.set_selected(0);
        assert!(button.is_sensitive());
        tasks.show(page(vec![row("a new one", None), failed]));
        assert_eq!(tasks.selection.selected(), 1);
        button.emit_clicked();

        assert_eq!(commands.try_recv(), Ok(AppCommand::Acknowledge(failure)));
        tasks.show(page(vec![row("a new one", None), row("backup", None)]));
        assert!(!button.is_sensitive());

        tasks.select(&task("a new one").id);
        assert_eq!(tasks.selection.selected(), 0);
        tasks.select(&task("gone").id);
        assert_eq!(tasks.selection.selected(), 0);
    }
}
