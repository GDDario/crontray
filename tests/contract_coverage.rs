//! Static guard for REQ-FND-011: every scenario of a finished plan task has a
//! test named after it, and every such test names a declared scenario.

use proc_macro2::{TokenStream, TokenTree};
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
use syn::visit::{self, Visit};

const SCENARIO_TAG: &str = r"@CT-[A-Z]+-[0-9]+";
const SCENARIO_ID: &str = r"CT-[A-Z]+-[0-9]+";
const TEST_NAME: &str = r"^ct_([a-z]+)_([0-9]+)(?:_|$)";
const TASK_HEADING: &str = r"(?m)^### Task\s+[^\n]*";
const SECTION_HEADING: &str = r"(?m)^## [^\n]*";
const SCENARIO_LINE: &str = r"(?m)^\*\*Contract scenarios:\*\*[^\n]*";
const OPEN_ITEM: &str = r"(?m)^\s*[-*] \[ \]";
/// Scenarios with this tag are verified by hand and need no test.
const MANUAL_TAG: &str = "@manual";
/// Directory with guard samples, which are not part of the tests.
const FIXTURES_DIR: &str = "fixtures";

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap()
}

fn files(path: &Path, extension: &str, out: &mut Vec<PathBuf>) {
    if !path.exists() {
        return;
    }
    for entry in fs::read_dir(path).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if path.file_name().unwrap() != FIXTURES_DIR {
                files(&path, extension, out);
            }
        } else if path.extension().is_some_and(|found| found == extension) {
            out.push(path);
        }
    }
}

/// `#[test]`, and async forms such as `#[tokio::test]`.
fn is_test_attribute(path: &syn::Path) -> bool {
    path.segments
        .last()
        .is_some_and(|segment| segment.ident == "test")
}

/// Names of the test functions in a source file.
struct Tests(Vec<String>);

impl Tests {
    /// Finds `#[test] ... fn name` among the tokens of a macro body, such as
    /// `proptest!`, at any depth. Comments and strings are not tokens here.
    fn visit_body(&mut self, body: TokenStream) {
        let mut tokens = body.into_iter().peekable();
        let mut is_test = false;
        while let Some(token) = tokens.next() {
            match token {
                TokenTree::Punct(punct) if punct.as_char() == '#' => {
                    if let Some(TokenTree::Group(group)) = tokens.peek() {
                        is_test |= syn::parse2::<syn::Meta>(group.stream())
                            .is_ok_and(|meta| is_test_attribute(meta.path()));
                        // An attribute holds no functions.
                        tokens.next();
                    }
                }
                TokenTree::Ident(keyword) if keyword == "fn" => {
                    if let (true, Some(TokenTree::Ident(name))) = (is_test, tokens.peek()) {
                        self.0.push(name.to_string());
                    }
                    is_test = false;
                }
                TokenTree::Group(group) => self.visit_body(group.stream()),
                _ => {}
            }
        }
    }
}

impl<'ast> Visit<'ast> for Tests {
    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if item.attrs.iter().any(|a| is_test_attribute(a.path())) {
            self.0.push(item.sig.ident.to_string());
        }
        visit::visit_item_fn(self, item);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        self.visit_body(mac.tokens.clone());
    }
}

/// Scenario ids that the tests of a source file are bound to.
fn test_ids(source: &str) -> BTreeSet<String> {
    let mut tests = Tests(Vec::new());
    tests.visit_file(&syn::parse_file(source).expect("invalid Rust test source"));
    let name_pattern = regex(TEST_NAME);
    tests
        .0
        .iter()
        .filter_map(|name| name_pattern.captures(name))
        .map(|found| format!("CT-{}-{}", found[1].to_uppercase(), &found[2]))
        .collect()
}

/// Declared scenario ids, each with whether it is manual.
fn scenarios(contract: &str) -> BTreeMap<String, bool> {
    let tag = regex(SCENARIO_TAG);
    let mut scenarios = BTreeMap::new();
    for line in contract.lines() {
        for found in tag.find_iter(line) {
            let id = found.as_str()[1..].to_owned();
            scenarios.insert(id, line.contains(MANUAL_TAG));
        }
    }
    scenarios
}

/// The text of each `### Task` section of a plan.
fn task_sections(plan: &str) -> Vec<&str> {
    let section_heading = regex(SECTION_HEADING);
    let starts: Vec<_> = regex(TASK_HEADING)
        .find_iter(plan)
        .map(|found| found.start())
        .collect();
    let ends = starts.iter().skip(1).copied().chain([plan.len()]);
    starts
        .iter()
        .zip(ends)
        .map(|(&start, end)| {
            let section = &plan[start..end];
            section_heading
                .find(section)
                .map_or(section, |heading| &section[..heading.start()])
        })
        .collect()
}

/// For each scenario listed by a task, whether each such task is finished.
fn task_status(plan: &str) -> BTreeMap<String, Vec<bool>> {
    let (line, id, open) = (regex(SCENARIO_LINE), regex(SCENARIO_ID), regex(OPEN_ITEM));
    let mut tasks: BTreeMap<String, Vec<bool>> = BTreeMap::new();
    for section in task_sections(plan) {
        let finished = !open.is_match(section);
        for list in line.find_iter(section) {
            for found in id.find_iter(list.as_str()) {
                tasks
                    .entry(found.as_str().into())
                    .or_default()
                    .push(finished);
            }
        }
    }
    tasks
}

fn check(contract: &str, plan: &str, tests: &str) -> Vec<String> {
    check_bound(contract, plan, &test_ids(tests))
}

fn check_bound(contract: &str, plan: &str, bound: &BTreeSet<String>) -> Vec<String> {
    let scenarios = scenarios(contract);
    let tasks = task_status(plan);
    let mut errors = Vec::new();
    for (id, _) in scenarios.iter().filter(|(_, manual)| !**manual) {
        match tasks.get(id) {
            None => errors.push(format!("{id}: no task")),
            Some(status) if status.iter().all(|done| *done) && !bound.contains(id) => {
                errors.push(format!("{id}: missing test"))
            }
            Some(_) => {}
        }
    }
    for id in bound.iter().filter(|id| !scenarios.contains_key(*id)) {
        errors.push(format!("{id}: unknown scenario"));
    }
    errors
}

#[test]
fn ct_fnd_16_unbound_scenario_detected() {
    assert!(
        check(
            "@CT-XYZ-01",
            "### Task 1\n**Contract scenarios:** CT-XYZ-01\n- [x] done\n## Other\n- [ ] outside",
            "// #[test] fn ct_xyz_01_comment() {}\nfn ct_xyz_01_example() {}"
        )
        .iter()
        .any(|e| e.contains("CT-XYZ-01"))
    );
    assert!(
        check(
            "@CT-XYZ-01",
            "### Task 1\n**Contract scenarios:** CT-XYZ-01\n- [x] done",
            "fn ct_xyz_01_fake() {}"
        )
        .iter()
        .any(|e| e.contains("CT-XYZ-01"))
    );
}

#[test]
fn ct_fnd_29_unfinished_task_not_due() {
    assert!(check("@CT-XYZ-02", "### Task 1\n**Contract scenarios:** CT-XYZ-02\n- [x] done\n### Task 2\n**Contract scenarios:** CT-XYZ-02\n- [ ] pending", "").is_empty());
}

#[test]
fn ct_fnd_30_scenario_without_task_detected() {
    assert!(
        check("@CT-XYZ-03", "", "")
            .iter()
            .any(|e| e.contains("CT-XYZ-03"))
    );
    assert!(check("@CT-XYZ-03 @manual", "", "").is_empty());
}

#[test]
fn ct_fnd_31_unknown_scenario_detected() {
    assert!(
        check("", "", "#[test] fn ct_xyz_99_unknown() {} ")
            .iter()
            .any(|e| e.contains("CT-XYZ-99"))
    );
}

#[test]
fn ct_fnd_16_async_tests_count_as_bound() {
    for attribute in [
        "#[tokio::test]",
        "#[tokio::test(flavor = \"multi_thread\")]",
    ] {
        let tests = format!("{attribute} async fn ct_xyz_01_async() {{}}");
        assert!(
            check(
                "@CT-XYZ-01",
                "### Task 1\n**Contract scenarios:** CT-XYZ-01\n- [x] done",
                &tests
            )
            .is_empty(),
            "{attribute}"
        );
    }
}

#[test]
fn ct_fnd_31_unknown_async_scenario_detected() {
    assert!(
        check("", "", "#[tokio::test] async fn ct_xyz_99_unknown() {}")
            .iter()
            .any(|e| e.contains("CT-XYZ-99"))
    );
}

#[test]
fn ct_fnd_16_tests_inside_macros_count_as_bound() {
    for tests in [
        "proptest! { #[test] fn ct_xyz_01_a(x in 0..3u8) {} }",
        "proptest! { #![proptest_config(c())] #[test] #[ignore] fn ct_xyz_01_a(x in 0..3u8) {} }",
        "wrap! { mod m { #[tokio::test] async fn ct_xyz_01_a() {} } }",
    ] {
        assert_eq!(
            test_ids(tests),
            BTreeSet::from(["CT-XYZ-01".to_owned()]),
            "{tests}"
        );
    }
    for tests in [
        "proptest! { fn ct_xyz_01_a(x in 0..3u8) {} }",
        "proptest! { #[cfg(test)] fn ct_xyz_01_a(x in 0..3u8) {} }",
        "proptest! { // #[test] fn ct_xyz_01_a()\n }",
        "f!(\"#[test] fn ct_xyz_01_a() {}\");",
    ] {
        assert!(test_ids(tests).is_empty(), "{tests}");
    }
}

#[test]
fn real_contract_coverage() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut contracts = Vec::new();
    files(&root.join("docs/spec/features"), "md", &mut contracts);
    let mut contract = String::new();
    let mut plan = String::new();
    for path in contracts {
        let name = path.file_name().unwrap();
        if name == "contract.md" {
            contract.push_str(&fs::read_to_string(path).unwrap());
            contract.push('\n');
        } else if name == "plan.md" {
            plan.push_str(&fs::read_to_string(path).unwrap());
            plan.push_str("\n## End of plan\n");
        }
    }
    let mut rust = Vec::new();
    files(&root.join("src"), "rs", &mut rust);
    files(&root.join("tests"), "rs", &mut rust);
    let mut tests = BTreeSet::new();
    for path in rust {
        tests.extend(test_ids(&fs::read_to_string(path).unwrap()));
    }
    let errors = check_bound(&contract, &plan, &tests);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
