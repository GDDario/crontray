//! Reads Task Scheduler through its COM interface. Everything runs on one thread
//! of its own, as the interface belongs to the thread that made it. Only reads:
//! nothing here can run or change a task.
#![allow(unsafe_code)]

use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError, mpsc},
    thread,
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{
            E_ACCESSDENIED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, HLOCAL, LocalFree,
            RPC_E_CHANGED_MODE, VARIANT_BOOL,
        },
        Security::{Authorization::ConvertStringSidToSidW, LookupAccountSidW, PSID, SID_NAME_USE},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            TaskScheduler::{
                IActionCollection, IDailyTrigger, IExecAction, IMonthlyTrigger, IRegisteredTask,
                ITaskDefinition, ITaskFolder, ITaskService, ITrigger, IWeeklyTrigger,
                TASK_ACTION_COM_HANDLER, TASK_ACTION_EXEC, TASK_ACTION_SEND_EMAIL,
                TASK_ACTION_SHOW_MESSAGE, TASK_ACTION_TYPE, TASK_ENUM_HIDDEN, TASK_STATE_RUNNING,
                TASK_TRIGGER_BOOT, TASK_TRIGGER_DAILY, TASK_TRIGGER_EVENT, TASK_TRIGGER_IDLE,
                TASK_TRIGGER_LOGON, TASK_TRIGGER_MONTHLY, TASK_TRIGGER_MONTHLYDOW,
                TASK_TRIGGER_REGISTRATION, TASK_TRIGGER_SESSION_STATE_CHANGE, TASK_TRIGGER_TIME,
                TASK_TRIGGER_TYPE2, TASK_TRIGGER_WEEKLY, TaskScheduler,
            },
            Variant::VARIANT,
        },
    },
    core::{BSTR, Error, HSTRING, Interface, PWSTR, Result},
};

use super::{
    task_map::{ActionFacts, DefinitionFacts, TaskFacts, TriggerFacts, TriggerKind},
    task_scheduler::{ApiError, TaskSchedulerApi, TaskTree, UnreadablePlace},
};
use crate::scheduler::models::{DefinitionFingerprint, SensitiveText};

/// For reading everything. It normally takes well under a second.
const TIMEOUT: Duration = Duration::from_secs(60);
/// Folders inside folders, so that a damaged tree cannot go on for ever.
const MAX_DEPTH: usize = 64;

type Reply = mpsc::SyncSender<std::result::Result<TaskTree, ApiError>>;

/// The Task Scheduler of this computer.
#[derive(Default)]
pub struct ComTaskScheduler {
    /// The thread that reads, once there is one that has not failed.
    reader: Mutex<Option<mpsc::Sender<Reply>>>,
}

impl TaskSchedulerApi for ComTaskScheduler {
    fn list(&self) -> std::result::Result<TaskTree, ApiError> {
        let mut reader = self.reader.lock().unwrap_or_else(PoisonError::into_inner);
        let requests = match reader.take() {
            Some(requests) => requests,
            None => start_reader()?,
        };
        let (reply, answer) = mpsc::sync_channel(1);
        requests.send(reply).map_err(|_| ApiError::Timeout)?;
        let tree = answer
            .recv_timeout(TIMEOUT)
            .map_err(|_| ApiError::Timeout)?;

        // One that failed or is stuck is left behind: it ends when it finds
        // that nothing more is asked of it.
        if tree.is_ok() {
            *reader = Some(requests);
        }
        tree
    }
}

fn start_reader() -> std::result::Result<mpsc::Sender<Reply>, ApiError> {
    let (requests, received) = mpsc::channel::<Reply>();
    thread::Builder::new()
        .name("task-scheduler".into())
        .spawn(move || {
            let service = Service::connect();
            for reply in received {
                let tree = match &service {
                    Ok(service) => service.read_all(),
                    Err(error) => Err(error.clone()),
                };
                // Nobody waits any more after a timeout.
                let _ = reply.send(tree.map_err(|error| api_error(&error)));
            }
        })
        .map_err(|_| ApiError::Failed(0))?;

    Ok(requests)
}

fn api_error(error: &Error) -> ApiError {
    match error.code() {
        E_ACCESSDENIED => ApiError::AccessDenied,
        code => ApiError::Failed(code.0 as u32),
    }
}

/// Leaves COM on the thread that entered it.
struct Apartment;

impl Apartment {
    fn enter() -> Result<Self> {
        // SAFETY: called once on a thread that is not used for anything else.
        let entered = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        debug_assert_ne!(entered, RPC_E_CHANGED_MODE);
        entered.ok()?;

        Ok(Self)
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: balances the successful call in `enter`, on the same thread.
        unsafe { CoUninitialize() };
    }
}

struct Service {
    // Dropped before the apartment it lives in.
    tasks: ITaskService,
    _apartment: Apartment,
}

impl Service {
    fn connect() -> Result<Self> {
        let apartment = Apartment::enter()?;
        let none = VARIANT::default();
        // SAFETY: COM is initialized on this thread, and the empty variants
        // ask for this computer and the current user.
        let tasks: ITaskService = unsafe {
            let tasks: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            tasks.Connect(&none, &none, &none, &none)?;
            tasks
        };

        Ok(Self {
            tasks,
            _apartment: apartment,
        })
    }

    fn read_all(&self) -> Result<TaskTree> {
        // SAFETY: a call on a live interface, on its own thread.
        let root = unsafe { self.tasks.GetFolder(&BSTR::from("\\")) }?;
        let mut walk = Walk::default();
        walk.folder(&root, 0)?;

        Ok(walk.tree)
    }
}

/// One pass over all folders.
#[derive(Default)]
struct Walk {
    tree: TaskTree,
    /// Account names by security identifier.
    accounts: HashMap<String, String>,
}

impl Walk {
    /// Reads a folder and those inside it. Fails only if the folder itself
    /// cannot be named.
    fn folder(&mut self, folder: &ITaskFolder, depth: usize) -> Result<()> {
        // SAFETY: a call on a live interface, on its own thread.
        let path = string(unsafe { folder.Path() }?);
        if let Err(error) = self.tasks(folder) {
            self.unreadable(path.clone(), &error);
        }
        if depth < MAX_DEPTH
            && let Err(error) = self.subfolders(folder, depth)
        {
            self.unreadable(path, &error);
        }

        Ok(())
    }

    fn unreadable(&mut self, path: String, error: &Error) {
        let gone = [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND].map(|gone| gone.to_hresult());
        // Deleted since it was listed.
        if gone.contains(&error.code()) {
            return;
        }
        let place = UnreadablePlace {
            path,
            error: api_error(error),
        };
        if !self.tree.unreadable.contains(&place) {
            self.tree.unreadable.push(place);
        }
    }

    fn tasks(&mut self, folder: &ITaskFolder) -> Result<()> {
        // SAFETY: calls on live interfaces, on their own thread. Indexes start
        // at 1 and end at the count.
        unsafe {
            let tasks = folder.GetTasks(TASK_ENUM_HIDDEN.0)?;
            for index in 1..=tasks.Count()? {
                let task = tasks.get_Item(&VARIANT::from(index))?;
                let path = string(task.Path()?);
                match self.task(&task, path.clone()) {
                    Ok(facts) => self.tree.tasks.push(facts),
                    Err(error) => self.unreadable(path, &error),
                }
            }
        }

        Ok(())
    }

    fn subfolders(&mut self, folder: &ITaskFolder, depth: usize) -> Result<()> {
        // SAFETY: as in `tasks`.
        unsafe {
            let folders = folder.GetFolders(0)?;
            for index in 1..=folders.Count()? {
                self.folder(&folders.get_Item(&VARIANT::from(index))?, depth + 1)?;
            }
        }

        Ok(())
    }

    fn task(&mut self, task: &IRegisteredTask, path: String) -> Result<TaskFacts> {
        // SAFETY: calls on a live interface, on its own thread.
        unsafe {
            Ok(TaskFacts {
                path,
                name: string(task.Name()?),
                enabled: task.Enabled()?.as_bool(),
                running: task.State()? == TASK_STATE_RUNNING,
                last_run: task.LastRunTime()?,
                next_run: task.NextRunTime()?,
                last_result: task.LastTaskResult()? as u32,
                missed_runs: task.NumberOfMissedRuns()?.try_into().unwrap_or(0),
                definition: match self.definition(task) {
                    Ok(definition) => Some(definition),
                    Err(error) if error.code() == E_ACCESSDENIED => None,
                    Err(error) => return Err(error),
                },
            })
        }
    }

    fn definition(&mut self, task: &IRegisteredTask) -> Result<DefinitionFacts> {
        // SAFETY: calls on live interfaces, on their own thread. Each getter is
        // given a place for the value it returns.
        unsafe {
            let definition = task.Definition()?;
            let registration = definition.RegistrationInfo()?;
            let principal = definition.Principal()?;
            let mut account = text(|out| principal.UserId(out))?;
            if account.is_empty() {
                account = text(|out| principal.GroupId(out))?;
            }
            let mut hidden = VARIANT_BOOL::default();
            definition.Settings()?.Hidden(&mut hidden)?;

            Ok(DefinitionFacts {
                description: text(|out| registration.Description(out))?,
                author: text(|out| registration.Author(out))?,
                account: self.account_name(account),
                hidden: hidden.as_bool(),
                triggers: triggers(&definition)?,
                actions: actions(&definition.Actions()?)?,
                // The text is dropped here: it may hold secrets.
                fingerprint: DefinitionFingerprint::of([string(task.Xml()?).as_str()]),
            })
        }
    }

    /// The name of an account given as a security identifier. Anything else,
    /// and one that Windows does not know, stays as it is.
    fn account_name(&mut self, account: String) -> String {
        if !account.starts_with("S-1-") {
            return account;
        }
        let known = self.accounts.entry(account);
        let sid = known.key().clone();
        known
            .or_insert_with(|| look_up_account(&sid).unwrap_or(sid))
            .clone()
    }
}

/// The value of a getter that writes it to a place it is given.
fn text(get: impl FnOnce(*mut BSTR) -> Result<()>) -> Result<String> {
    let mut value = BSTR::new();
    get(&mut value)?;

    Ok(string(value))
}

fn string(value: BSTR) -> String {
    String::from_utf16_lossy(&value)
}

fn triggers(definition: &ITaskDefinition) -> Result<Vec<TriggerFacts>> {
    // SAFETY: calls on live interfaces, on their own thread. Indexes start at 1
    // and end at the count.
    unsafe {
        let triggers = definition.Triggers()?;
        let mut count = 0;
        triggers.Count(&mut count)?;
        (1..=count)
            .map(|index| trigger(&triggers.get_Item(index)?))
            .collect()
    }
}

fn trigger(trigger: &ITrigger) -> Result<TriggerFacts> {
    let mut kind = TASK_TRIGGER_TYPE2::default();
    let mut enabled = VARIANT_BOOL::default();
    // SAFETY: calls on a live interface, on its own thread, each given a place
    // for its value.
    unsafe {
        trigger.Type(&mut kind)?;
        trigger.Enabled(&mut enabled)?;
        let repetition = trigger.Repetition()?;

        Ok(TriggerFacts {
            kind: trigger_kind(trigger, kind)?,
            start: text(|out| trigger.StartBoundary(out))?,
            enabled: enabled.as_bool(),
            repeat_every: text(|out| repetition.Interval(out))?,
        })
    }
}

fn trigger_kind(trigger: &ITrigger, kind: TASK_TRIGGER_TYPE2) -> Result<TriggerKind> {
    let (mut every, mut days, mut months, mut month_days) = (0, 0, 0, 0);
    // SAFETY: as in `trigger`. The cast fails if the interface is another.
    unsafe {
        Ok(match kind {
            TASK_TRIGGER_TIME => TriggerKind::Once,
            TASK_TRIGGER_DAILY => {
                trigger.cast::<IDailyTrigger>()?.DaysInterval(&mut every)?;
                TriggerKind::Daily { every }
            }
            TASK_TRIGGER_WEEKLY => {
                let weekly: IWeeklyTrigger = trigger.cast()?;
                weekly.WeeksInterval(&mut every)?;
                weekly.DaysOfWeek(&mut days)?;
                TriggerKind::Weekly { every, days }
            }
            TASK_TRIGGER_MONTHLY => {
                let monthly: IMonthlyTrigger = trigger.cast()?;
                monthly.DaysOfMonth(&mut month_days)?;
                monthly.MonthsOfYear(&mut months)?;
                TriggerKind::Monthly {
                    days: month_days,
                    months,
                }
            }
            TASK_TRIGGER_MONTHLYDOW => TriggerKind::MonthlyByWeekday,
            TASK_TRIGGER_BOOT => TriggerKind::Boot,
            TASK_TRIGGER_LOGON => TriggerKind::Logon,
            TASK_TRIGGER_IDLE => TriggerKind::Idle,
            TASK_TRIGGER_EVENT => TriggerKind::Event,
            TASK_TRIGGER_REGISTRATION => TriggerKind::Registration,
            TASK_TRIGGER_SESSION_STATE_CHANGE => TriggerKind::SessionChange,
            _ => TriggerKind::Other,
        })
    }
}

fn actions(actions: &IActionCollection) -> Result<Vec<ActionFacts>> {
    // SAFETY: as in `triggers`.
    unsafe {
        let mut count = 0;
        actions.Count(&mut count)?;
        (1..=count)
            .map(|index| {
                let action = actions.get_Item(index)?;
                let mut kind = TASK_ACTION_TYPE::default();
                action.Type(&mut kind)?;
                Ok(match kind {
                    TASK_ACTION_EXEC => {
                        let program: IExecAction = action.cast()?;
                        ActionFacts::Program {
                            path: SensitiveText::new(text(|out| program.Path(out))?),
                            arguments: SensitiveText::new(text(|out| program.Arguments(out))?),
                        }
                    }
                    TASK_ACTION_COM_HANDLER => ActionFacts::Other("custom handler"),
                    TASK_ACTION_SEND_EMAIL => ActionFacts::Other("e-mail"),
                    TASK_ACTION_SHOW_MESSAGE => ActionFacts::Other("message"),
                    _ => ActionFacts::Other("other"),
                })
            })
            .collect()
    }
}

fn look_up_account(sid: &str) -> Option<String> {
    struct Sid(PSID);
    impl Drop for Sid {
        fn drop(&mut self) {
            // SAFETY: allocated by `ConvertStringSidToSidW` and freed once.
            unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
        }
    }

    let mut parsed = PSID::default();
    // SAFETY: the text is terminated, and `parsed` receives the result.
    unsafe { ConvertStringSidToSidW(&HSTRING::from(sid), &mut parsed) }.ok()?;
    let parsed = Sid(parsed);

    // Longer than any account or domain name can be.
    let (mut name, mut domain) = ([0_u16; 257], [0_u16; 257]);
    let (mut name_length, mut domain_length) = (name.len() as u32, domain.len() as u32);
    let mut kind = SID_NAME_USE::default();
    // SAFETY: the identifier is valid until `parsed` is dropped, and the
    // lengths are those of the buffers.
    unsafe {
        LookupAccountSidW(
            None,
            parsed.0,
            Some(PWSTR(name.as_mut_ptr())),
            &mut name_length,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut domain_length,
            &mut kind,
        )
    }
    .ok()?;

    String::from_utf16(name.get(..name_length as usize)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "reads the Task Scheduler of this computer"]
    fn the_tasks_of_a_real_system_are_read() {
        let scheduler = ComTaskScheduler::default();

        let first = scheduler.list().unwrap();
        let second = scheduler.list().unwrap();

        assert!(first.tasks.len() > 10, "{}", first.tasks.len());
        assert_eq!(first.tasks.len(), second.tasks.len());
        assert!(first.tasks.iter().all(|task| task.path.starts_with('\\')));
        assert!(first.tasks.iter().any(|task| task.definition.is_some()));
    }

    #[test]
    fn well_known_accounts_have_names() {
        let mut walk = Walk::default();

        let system = walk.account_name("S-1-5-18".into());

        assert!(!system.starts_with("S-1-"), "{system}");
        assert_eq!(walk.account_name("LOCAL SERVICE".into()), "LOCAL SERVICE");
        assert_eq!(walk.account_name("S-1-0-99-1".into()), "S-1-0-99-1");
    }
}
