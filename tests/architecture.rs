//! Static guard for the dependency rules of `architecture.md` §5 and the domain
//! purity rules of §4.1.

use proc_macro2::{Spacing, TokenTree};
use std::{collections::HashMap, fs, path::Path};
use syn::visit::{self, Visit};

/// Domain modules (§4.1).
const DOMAIN_FILES: &[&str] = &[
    "scheduler/models.rs",
    "scheduler/capabilities.rs",
    "monitor/events.rs",
    "monitor/reducer.rs",
    "monitor/status.rs",
    "notifications/mod.rs",
];

/// Crate-level modules that the domain must not depend on.
const DOMAIN_FORBIDDEN_LAYERS: &[&str] = &["history", "ui", "tray", "app"];

/// Async runtimes and platform crates that the domain must not name.
const DOMAIN_FORBIDDEN_CRATES: &[&str] = &[
    "tokio",
    "tokio_util",
    "zbus",
    "gtk",
    "gtk4",
    "gio",
    "glib",
    "libc",
    "nix",
];

/// Crates that give direct access to the operating system.
const IO_CRATES: &[&str] = &["windows", "windows_sys"];

/// Parts of `std` that reach the operating system.
const IO_STD_MODULES: &[&str] = &["env", "fs", "net", "process", "thread"];

/// Functions of `std::io` that open a standard stream. Its other items, such as
/// `io::Error` and `io::ErrorKind`, are plain values and stay allowed.
const STD_STREAMS: &[&str] = &["stdin", "stdout", "stderr"];

/// Names for the root of this crate.
const CRATE_ROOTS: &[&str] = &["crate", "crontray"];

/// Calls that read the system clock, as the last two path segments.
const CLOCK_CALLS: &[[&str; 2]] = &[
    ["SystemTime", "now"],
    ["Instant", "now"],
    ["Timestamp", "now"],
    ["Zoned", "now"],
    ["Uuid", "now_v7"],
];

/// Modules whose `linux` and `windows` children are adapters.
const PLATFORM_PARENTS: &[&str] = &["scheduler", "notifications", "admin"];
const PLATFORMS: &[&str] = &["linux", "windows"];

/// A path that a source file refers to.
struct Reference {
    /// The path with imported names expanded.
    path: Vec<String>,
    /// The path from the crate root, when it leads into this crate.
    target: Option<Vec<String>>,
}

impl Reference {
    /// The crate-level module referred to: `history` in `crate::history::X`,
    /// but not in `crate::ui::history::X`.
    fn layer(&self) -> Option<&str> {
        self.target.as_ref()?.first().map(String::as_str)
    }

    fn layer_is_any(&self, list: &[&str]) -> bool {
        self.layer().is_some_and(|layer| list.contains(&layer))
    }
}

/// The module that a source file, relative to `src/`, defines.
fn module_of(file: &str) -> Vec<String> {
    let mut module: Vec<String> = file
        .trim_end_matches(".rs")
        .split('/')
        .map(String::from)
        .collect();
    if matches!(module.last().map(String::as_str), Some("mod")) || file == "lib.rs" {
        module.pop();
    } else if file == "main.rs" {
        module.clear();
    }
    module
}

/// Follows `crate`, `self` and `super` from `module`. `None` for a path that
/// starts at an external crate, a child module or a local name, except for the
/// platform children of `PLATFORM_PARENTS`.
fn resolve(module: &[String], path: &[String]) -> Option<Vec<String>> {
    let first = path.first()?.as_str();
    if CRATE_ROOTS.contains(&first) {
        return Some(path[1..].to_vec());
    }
    let platform_child = PLATFORMS.contains(&first)
        && matches!(module, [parent] if PLATFORM_PARENTS.contains(&parent.as_str()));
    if first != "self" && first != "super" && !platform_child {
        return None;
    }
    let mut target = module.to_vec();
    let mut rest = path;
    while let Some((part, tail)) = rest.split_first() {
        match part.as_str() {
            "self" => {}
            "super" => {
                target.pop();
            }
            _ => break,
        }
        rest = tail;
    }
    target.extend_from_slice(rest);
    Some(target)
}

/// One check for each dependency rule. Each takes the source file, relative to
/// `src/`, and a path it refers to.
const RULES: &[fn(&str, &Reference) -> bool] = &[
    core_stays_shared,
    domain_does_no_io,
    domain_reads_no_clock,
    domain_stays_pure,
    domain_avoids_adapters,
    presentation_avoids_adapters_and_history,
    adapters_avoid_upper_layers,
    only_composition_root_names_adapters,
    history_avoids_adapters_and_presentation,
    linux_avoids_windows,
    windows_avoids_linux,
];

/// A domain file, or a file of the folder it was split into.
fn is_domain(file: &str) -> bool {
    DOMAIN_FILES.iter().any(|domain| {
        let folder = domain.trim_end_matches(".rs");
        file == *domain
            || file
                .strip_prefix(folder)
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

fn is_presentation(file: &str) -> bool {
    file.starts_with("ui/") || file.starts_with("tray/")
}

fn is_adapter(file: &str) -> bool {
    file.starts_with("adapters/")
        || file.contains("/adapters/")
        || file.starts_with("scheduler/linux/")
        || file.starts_with("scheduler/windows/")
        || file == "notifications/linux.rs"
        || file == "notifications/windows.rs"
        || file == "admin/windows.rs"
}

fn is_history(file: &str) -> bool {
    file.starts_with("history/")
}

/// Code that works with adapters through their ports only.
fn is_application(file: &str) -> bool {
    (file.starts_with("app/") && file != "app/mod.rs") || file.starts_with("monitor/")
}

/// Whether the file belongs to the code of one operating system.
fn is_platform_file(file: &str, platform: &str) -> bool {
    let module_file = format!("{platform}.rs");
    file.split('/')
        .any(|part| part == platform || part == module_file)
}

fn names(path: &[String], name: &str) -> bool {
    path.iter().any(|part| part == name)
}

fn names_any(path: &[String], list: &[&str]) -> bool {
    list.iter().any(|name| names(path, name))
}

fn starts_with_any(path: &[String], list: &[&str]) -> bool {
    path.first()
        .is_some_and(|first| list.contains(&first.as_str()))
}

fn names_platform_adapter(path: &[String]) -> bool {
    path.windows(2).any(|pair| {
        PLATFORM_PARENTS.contains(&pair[0].as_str()) && PLATFORMS.contains(&pair[1].as_str())
    })
}

fn targets_adapter(reference: &Reference) -> bool {
    names(&reference.path, "adapters")
        || names_platform_adapter(&reference.path)
        || reference
            .target
            .as_deref()
            .is_some_and(names_platform_adapter)
}

/// §3: core is the shared kernel, it uses only itself and external crates.
fn core_stays_shared(file: &str, reference: &Reference) -> bool {
    file.starts_with("core/") && reference.target.is_some() && reference.layer() != Some("core")
}

/// §4.1: the domain performs no I/O.
fn domain_does_no_io(file: &str, reference: &Reference) -> bool {
    let path = &reference.path;
    let std = starts_with_any(path, &["std"]);
    let std_io = std && names_any(path, IO_STD_MODULES);
    let std_stream = std && names(path, "io") && names_any(path, STD_STREAMS);
    is_domain(file) && (starts_with_any(path, IO_CRATES) || std_io || std_stream)
}

/// §4.1: the domain is given the time, it never reads the clock.
fn domain_reads_no_clock(file: &str, reference: &Reference) -> bool {
    is_domain(file)
        && CLOCK_CALLS
            .iter()
            .any(|call| reference.path.ends_with(&call.map(String::from)))
}

/// §4.1 and §5: domain -> history, ui, tray, app, runtime or platform crate.
fn domain_stays_pure(file: &str, reference: &Reference) -> bool {
    is_domain(file)
        && (reference.layer_is_any(DOMAIN_FORBIDDEN_LAYERS)
            || names_any(&reference.path, DOMAIN_FORBIDDEN_CRATES))
}

/// §5: domain -> any adapter.
fn domain_avoids_adapters(file: &str, reference: &Reference) -> bool {
    is_domain(file) && targets_adapter(reference)
}

/// §5: ui, tray -> adapters, history.
fn presentation_avoids_adapters_and_history(file: &str, reference: &Reference) -> bool {
    is_presentation(file) && (targets_adapter(reference) || reference.layer() == Some("history"))
}

/// §5: adapters -> ui, tray, app, monitor/engine, history.
fn adapters_avoid_upper_layers(file: &str, reference: &Reference) -> bool {
    let engine = reference
        .target
        .as_ref()
        .is_some_and(|target| target.starts_with(&["monitor".to_owned(), "engine".to_owned()]));
    is_adapter(file) && (reference.layer_is_any(&["ui", "tray", "app", "history"]) || engine)
}

/// §4.3: `app/mod.rs` is the only place that names concrete adapters.
fn only_composition_root_names_adapters(file: &str, reference: &Reference) -> bool {
    is_application(file) && targets_adapter(reference)
}

/// §5: history -> ui, tray, adapters.
fn history_avoids_adapters_and_presentation(file: &str, reference: &Reference) -> bool {
    is_history(file) && (targets_adapter(reference) || reference.layer_is_any(&["ui", "tray"]))
}

/// §5: any module -> platform modules of another OS.
fn linux_avoids_windows(file: &str, reference: &Reference) -> bool {
    is_platform_file(file, "linux") && names(&reference.path, "windows")
}

/// §5: any module -> platform modules of another OS.
fn windows_avoids_linux(file: &str, reference: &Reference) -> bool {
    is_platform_file(file, "windows") && names(&reference.path, "linux")
}

fn is_path_separator(tokens: &[TokenTree]) -> bool {
    matches!(tokens, [TokenTree::Punct(first), TokenTree::Punct(second), ..]
        if first.as_char() == ':' && first.spacing() == Spacing::Joint && second.as_char() == ':')
}

struct Guard<'a> {
    file: &'a str,
    /// The module being visited, which `self` and `super` start from.
    module: Vec<String>,
    errors: Vec<String>,
    /// Names brought into scope by `use`, with the full path of each.
    aliases: HashMap<String, Vec<String>>,
}

impl Guard<'_> {
    fn expand(&self, path: &[String]) -> Vec<String> {
        match path.first().and_then(|first| self.aliases.get(first)) {
            Some(prefix) => prefix.iter().chain(&path[1..]).cloned().collect(),
            None => path.to_vec(),
        }
    }

    fn check(&mut self, path: &[String]) {
        let path = self.expand(path);
        let target = resolve(&self.module, &path);
        let reference = Reference { path, target };
        if RULES.iter().any(|forbids| forbids(self.file, &reference)) {
            self.errors.push(format!(
                "{}: forbidden dependency {}",
                self.file,
                reference.path.join("::")
            ));
        }
    }

    /// Checks one imported item and remembers the name it is known by.
    /// `self` in a group stands for the parent module.
    fn import(&mut self, mut path: Vec<String>, ident: String, rename: Option<String>) {
        if ident != "self" {
            path.push(ident);
        }
        self.check(&path);
        let Some(name) = rename.or_else(|| path.last().cloned()) else {
            return;
        };
        if ["crate", "self", "super"].contains(&name.as_str()) {
            return;
        }
        // Kept from the crate root, so it means the same in a nested module.
        if let Some(target) = resolve(&self.module, &path) {
            path = std::iter::once("crate".to_owned()).chain(target).collect();
        }
        self.aliases.insert(name, path);
    }

    /// `syn` leaves macro bodies unparsed, so this finds the paths of two or
    /// more segments among their tokens, at any depth.
    fn check_tokens(&mut self, tokens: proc_macro2::TokenStream) {
        let tokens: Vec<_> = tokens.into_iter().collect();
        let mut next = 0;
        while next < tokens.len() {
            match &tokens[next] {
                TokenTree::Group(group) => self.check_tokens(group.stream()),
                TokenTree::Ident(first) => {
                    let mut segments = vec![first.to_string()];
                    while is_path_separator(&tokens[next + 1..])
                        && let Some(TokenTree::Ident(segment)) = tokens.get(next + 3)
                    {
                        segments.push(segment.to_string());
                        next += 3;
                    }
                    if segments.len() > 1 {
                        self.check(&segments);
                    }
                }
                _ => {}
            }
            next += 1;
        }
    }

    fn use_tree(&mut self, tree: &syn::UseTree, mut prefix: Vec<String>) {
        match tree {
            syn::UseTree::Path(path) => {
                prefix.push(path.ident.to_string());
                self.use_tree(&path.tree, prefix);
            }
            syn::UseTree::Name(name) => self.import(prefix, name.ident.to_string(), None),
            syn::UseTree::Rename(name) => self.import(
                prefix,
                name.ident.to_string(),
                Some(name.rename.to_string()),
            ),
            syn::UseTree::Glob(_) => self.check(&prefix),
            syn::UseTree::Group(group) => {
                for item in &group.items {
                    self.use_tree(item, prefix.clone());
                }
            }
        }
    }
}

impl<'ast> Visit<'ast> for Guard<'_> {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        let inline = item.content.is_some();
        if inline {
            self.module.push(item.ident.to_string());
        }
        visit::visit_item_mod(self, item);
        if inline {
            self.module.pop();
        }
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        self.use_tree(&item.tree, Vec::new());
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        // A single segment is a local name, or an import already checked at its
        // `use`: a variable called `history` is not a dependency.
        if path.segments.len() > 1 {
            let segments: Vec<_> = path
                .segments
                .iter()
                .map(|segment| segment.ident.to_string())
                .collect();
            self.check(&segments);
        }
        visit::visit_path(self, path);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        self.check_tokens(mac.tokens.clone());
        visit::visit_macro(self, mac);
    }
}

fn violations(file: &str, source: &str) -> Vec<String> {
    let mut guard = Guard {
        file,
        module: module_of(file),
        errors: Vec::new(),
        aliases: HashMap::new(),
    };
    guard.visit_file(&syn::parse_file(source).expect("invalid Rust source"));
    guard.errors
}

fn scan(root: &Path, dir: &Path, errors: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            scan(root, &path, errors);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            // The rules are written with `/`, which Windows does not use.
            let file = path.strip_prefix(root).unwrap().to_string_lossy();
            let file = file.replace('\\', "/");
            errors.extend(violations(&file, &fs::read_to_string(&path).unwrap()));
        }
    }
}

#[test]
fn ct_fnd_15_architecture_violation_detected() {
    assert!(!violations("scheduler/models.rs", "use std::fs::File;").is_empty());
    assert!(!violations("scheduler/models.rs", "use super::linux::X;").is_empty());
    assert!(!violations("monitor/events.rs", "use gtk4::Widget;").is_empty());
    for src in [
        include_str!("fixtures/guards/architecture_bad.rs"),
        "fn f() { crate::history::load(); }",
        "use crate::{scheduler::models, history as h};",
    ] {
        assert!(
            violations("scheduler/models.rs", src)
                .iter()
                .any(|e| e.contains("history"))
        );
    }
    assert!(
        violations(
            "scheduler/models.rs",
            include_str!("fixtures/guards/architecture_good.rs")
        )
        .is_empty()
    );
    assert!(!violations("ui/view.rs", "use crate::scheduler::linux::X;").is_empty());
    assert!(!violations("scheduler/linux/cron.rs", "use crate::app::X;").is_empty());
    assert!(
        !violations(
            "ui/view.rs",
            "use crate::scheduler as s; fn f() { s::linux::go(); }"
        )
        .is_empty()
    );
    assert!(
        !violations(
            "adapters/linux/mod.rs",
            "use crate::monitor::engine::Engine;"
        )
        .is_empty()
    );
    assert!(!violations("history/mod.rs", "use crate::ui::View;").is_empty());
    assert!(!violations("adapters/linux/mod.rs", "use crate::adapters::windows::X;").is_empty());
}

#[test]
fn ct_fnd_15_notification_adapters_are_adapters() {
    for (file, src) in [
        ("ui/view.rs", "use crate::notifications::linux::X;"),
        (
            "scheduler/models.rs",
            "use crate::notifications::windows::X;",
        ),
        ("history/mod.rs", "use crate::notifications::linux::X;"),
        ("notifications/linux.rs", "use crate::ui::View;"),
        ("notifications/windows.rs", "use crate::app::X;"),
        ("notifications/mod.rs", "use self::linux::X;"),
        ("notifications/mod.rs", "use linux::X;"),
    ] {
        assert!(!violations(file, src).is_empty(), "{file}: {src}");
    }
    assert!(violations("ui/view.rs", "use crate::notifications::Policy;").is_empty());
    assert!(violations("notifications/linux.rs", "use zbus::Connection;").is_empty());
}

#[test]
fn ct_fnd_15_domain_platform_crates_and_clock_calls_detected() {
    for src in [
        "use nix::unistd::User;",
        "use tokio_util::sync::CancellationToken;",
        "fn f() { std::time::Instant::now(); }",
        "use jiff::Timestamp; fn f() { Timestamp::now(); }",
        "fn f() { jiff::Zoned::now(); }",
        "fn f() { uuid::Uuid::now_v7(); }",
        "use std::time::{self}; fn f() { time::SystemTime::now(); }",
    ] {
        assert!(!violations("monitor/reducer.rs", src).is_empty(), "{src}");
    }
    assert!(
        violations(
            "monitor/reducer.rs",
            "fn f(clock: &C) { Clock::now(clock); }"
        )
        .is_empty()
    );
    assert!(violations("core/clock.rs", "fn f() { jiff::Timestamp::now(); }").is_empty());
}

#[test]
fn ct_fnd_15_local_names_are_not_dependencies() {
    for (file, src) in [
        ("ui/history.rs", "fn f(history: u8) -> u8 { history }"),
        (
            "monitor/reducer.rs",
            "fn f(history: u8, ui: u8, windows: u8) -> u8 { history + ui + windows }",
        ),
        ("adapters/linux/mod.rs", "fn f(app: u8) -> u8 { app }"),
    ] {
        assert!(
            violations(file, src).is_empty(),
            "{file}: {:?}",
            violations(file, src)
        );
    }
}

#[test]
fn ct_fnd_15_self_imports_resolved() {
    let renamed = "use crate::scheduler::{self as s}; fn f() { s::linux::go(); }";
    assert!(!violations("ui/view.rs", renamed).is_empty());
}

#[test]
fn ct_fnd_15_paths_inside_macro_bodies_checked() {
    for src in [
        "fn f() { select! { x = crate::history::load() => {} } }",
        "fn f() { vec![crate::history::X]; }",
        "fn f() { assert!(matches!(a, [b, { crate::history::X }])); }",
        "use crate::history as h; fn f() { vec![h::X]; }",
    ] {
        assert!(
            violations("scheduler/models.rs", src)
                .iter()
                .any(|e| e.contains("history")),
            "{src}"
        );
    }
    let legitimate = "fn f(history: u8) {
        select! { history = next() => {} }
        assert!(history > 0, \"crate::history::X\");
        assert_eq!(Vec::<u8>::new(), Vec::new(), \"{}\", history);
    }";
    let errors = violations("scheduler/models.rs", legitimate);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn ct_fnd_15_core_uses_only_core_and_external_crates() {
    for (file, src) in [
        ("core/clock.rs", "use crate::app::state::AppState;"),
        ("core/clock.rs", "fn f() { crate::scheduler::models::g(); }"),
        ("core/mod.rs", "use super::app::X;"),
        ("core/ids.rs", "use crate::*;"),
        ("core/ids.rs", "use super::super::monitor::X;"),
        (
            "core/ids.rs",
            "mod tests { use super::super::super::app::X; }",
        ),
    ] {
        assert!(!violations(file, src).is_empty(), "{file}: {src}");
    }
    let legitimate = "use crate::core::ids::X; use super::clock::Clock; use jiff::Timestamp;
        fn f() { core::fmt::write(); }
        mod tests { use super::*; use crate::core::ids::Y; }";
    let errors = violations("core/ids.rs", legitimate);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn ct_fnd_15_domain_avoids_app_environment_and_standard_streams() {
    for src in [
        "use crate::app::state::AppState;",
        "use std::env;",
        "fn f() { std::env::var(\"HOME\"); }",
        "fn f() { std::io::stdin(); }",
        "use std::io::{self}; fn f() { io::stdout(); }",
        "use std::io::stderr;",
    ] {
        assert!(!violations("monitor/status.rs", src).is_empty(), "{src}");
    }
    let legitimate =
        "use std::io; use std::io::ErrorKind; fn f(e: io::Error) -> ErrorKind { e.kind() }";
    assert!(violations("monitor/status.rs", legitimate).is_empty());
}

#[test]
fn ct_fnd_15_split_domain_modules_stay_domain() {
    for file in [
        "scheduler/models/task.rs",
        "scheduler/models/mod.rs",
        "scheduler/capabilities/health.rs",
        "monitor/events/x.rs",
        "monitor/reducer/x.rs",
        "monitor/status/deep/x.rs",
    ] {
        assert!(!violations(file, "use std::fs::File;").is_empty(), "{file}");
    }
    assert!(violations("scheduler/traits.rs", "use std::fs::File;").is_empty());
    assert!(violations("notifications/linux.rs", "use std::fs::File;").is_empty());
}

#[test]
fn ct_fnd_15_concrete_adapters_only_in_composition_root() {
    for (file, src) in [
        ("monitor/engine.rs", "use crate::scheduler::linux::Cron;"),
        (
            "monitor/mod.rs",
            "use crate::notifications::windows::Toast;",
        ),
        (
            "app/state.rs",
            "fn f() { crate::scheduler::windows::new(); }",
        ),
        (
            "app/use_cases/refresh.rs",
            "use crate::notifications::linux::X;",
        ),
        ("app/paths/linux.rs", "use crate::scheduler::linux::X;"),
        ("app/state.rs", "use super::super::scheduler::linux::X;"),
    ] {
        assert!(!violations(file, src).is_empty(), "{file}: {src}");
    }
    for (file, src) in [
        ("app/mod.rs", "use crate::scheduler::linux::Cron;"),
        ("scheduler/mod.rs", "mod linux; pub use linux::Cron;"),
        ("scheduler/mod.rs", "pub use self::windows::TaskScheduler;"),
        (
            "monitor/engine.rs",
            "use crate::scheduler::traits::SchedulerProvider;",
        ),
    ] {
        assert!(violations(file, src).is_empty(), "{file}: {src}");
    }
}

#[test]
fn ct_fnd_15_layer_names_match_the_crate_level_module() {
    for (file, src) in [
        ("ui/mod.rs", "use crate::ui::history::HistoryViewModel;"),
        (
            "ui/mod.rs",
            "mod history; pub use history::HistoryViewModel;",
        ),
        ("ui/tasks.rs", "use super::history::HistoryViewModel;"),
        ("ui/mod.rs", "use self::history::HistoryViewModel;"),
        (
            "ui/gtk/history.rs",
            "use crate::ui::history as h; fn f() { h::g(); }",
        ),
        ("adapters/linux/mod.rs", "use zbus::fdo::app::X;"),
        ("history/mod.rs", "use self::tray::X;"),
        (
            "app/paths/linux.rs",
            "use super::{AppFile, OpenError}; use crate::{app::state::AppWarning, core::logging::LogFiles};",
        ),
        (
            "app/instance/linux.rs",
            "use crate::app::{events::AppCommand, lifecycle::StopSignal};",
        ),
        (
            "app/lifecycle/linux.rs",
            "use super::StopSignal; mod tests { use super::*; }",
        ),
        (
            "app/paths/unsupported.rs",
            "use super::AppFile; use crate::app::state::AppWarning;",
        ),
    ] {
        let errors = violations(file, src);
        assert!(errors.is_empty(), "{file}: {errors:?}");
    }
    for (file, src) in [
        ("ui/mod.rs", "use super::history::Store;"),
        ("ui/tasks.rs", "use super::super::history::Store;"),
        (
            "ui/mod.rs",
            "mod tests { use super::super::history::Store; }",
        ),
        ("adapters/linux/mod.rs", "use super::super::app::X;"),
    ] {
        assert!(!violations(file, src).is_empty(), "{file}: {src}");
    }
}

#[test]
fn real_architecture() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut errors = Vec::new();
    scan(&root, &root, &mut errors);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// Ways to get more rights, in lower case.
const ELEVATION: &[&str] = &[
    "runas",
    "shellexecute",
    "requireadministrator",
    "highestavailable",
    "sudo",
    "pkexec",
    "seteuid",
    "setuid",
    "polkit",
];

/// The only place that may ask for an administrator (ADR 0008).
const ADMIN: &str = "admin/";

/// The lines of `source` that name a way to get more rights, outside comments.
fn elevations(file: &str, source: &str) -> Vec<String> {
    if file.starts_with(ADMIN) {
        return Vec::new();
    }
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
        .filter(|(_, line)| {
            let line = line.to_lowercase();
            ELEVATION.iter().any(|way| line.contains(way))
        })
        .map(|(number, _)| format!("{file}:{}: asks for more rights", number + 1))
        .collect()
}

fn each_source(dir: &Path, root: &Path, visit: &mut dyn FnMut(&str, &str)) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            each_source(&path, root, visit);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let file = path.strip_prefix(root).unwrap().to_str().unwrap();
            visit(
                &file.replace('\\', "/"),
                &fs::read_to_string(&path).unwrap(),
            );
        }
    }
}

#[test]
fn ct_prm_04_no_elevation_guard() {
    let source = "fn f() {\n    Command::new(\"pkexec\");\n}";
    let found = elevations("scheduler/linux/cron.rs", source);
    assert_eq!(found, ["scheduler/linux/cron.rs:2: asks for more rights"]);
    let elsewhere = elevations("app/options.rs", "ShellExecuteExW(&mut request)");
    assert_eq!(elsewhere.len(), 1);

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut errors = Vec::new();
    each_source(&root, &root, &mut |file, source| {
        errors.extend(elevations(file, source));
        // Only Windows' own tool, with arguments that cannot be changed.
        if file == "admin/windows.rs" {
            assert_eq!(source.matches("ShellExecuteExW(").count(), 1);
            assert_eq!(source.matches("runas").count(), 1);
        }
    });
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
