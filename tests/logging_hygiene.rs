//! Static guard for REQ-FND-006: log messages are fixed literals and fields
//! come from an allow-list (`conventions.md` §13).

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use std::{fs, path::Path};
use syn::{
    punctuated::Punctuated,
    visit::{self, Visit},
};

const EVENT_MACROS: &[&str] = &["trace", "debug", "info", "warn", "error"];
const SPAN_MACROS: &[&str] = &[
    "trace_span",
    "debug_span",
    "info_span",
    "warn_span",
    "error_span",
];
const LEVELS: &[&str] = &["TRACE", "DEBUG", "INFO", "WARN", "ERROR"];
const ALLOWED_FIELDS: &[&str] = &["scheduler", "task_id", "source", "error.kind"];
/// Fields whose value must be a string literal, or come from one of
/// `VALUE_METHODS`, outside test modules.
const CHECKED_VALUES: &[&str] = &["source", "error.kind"];
/// Methods without arguments that return a fixed name.
const VALUE_METHODS: &[&str] = &["name", "kind"];
/// Records every function argument as a field.
const INSTRUMENT_ATTRIBUTE: &str = "instrument";

/// How the arguments of a logging macro are laid out.
struct Call {
    takes_level: bool,
    literal: Literal,
}

/// Where the fixed literal goes: an event's message is last, a span's name is
/// first.
enum Literal {
    First,
    Last,
}

fn logging_call(name: &str) -> Option<Call> {
    let (takes_level, literal) = match name {
        "event" => (true, Literal::Last),
        "span" => (true, Literal::First),
        name if EVENT_MACROS.contains(&name) => (false, Literal::Last),
        name if SPAN_MACROS.contains(&name) => (false, Literal::First),
        _ => return None,
    };
    Some(Call {
        takes_level,
        literal,
    })
}

fn is_punct(token: &TokenTree, expected: char) -> bool {
    matches!(token, TokenTree::Punct(punct) if punct.as_char() == expected)
}

/// Splits macro tokens at commas, ignoring a trailing one.
fn arguments(tokens: TokenStream) -> Vec<Vec<TokenTree>> {
    let mut arguments = vec![Vec::new()];
    for token in tokens {
        if is_punct(&token, ',') {
            arguments.push(Vec::new());
        } else {
            arguments.last_mut().unwrap().push(token);
        }
    }
    if arguments.last().is_some_and(Vec::is_empty) {
        arguments.pop();
    }
    arguments
}

/// A constant level path, such as `Level::INFO` or `tracing::Level::INFO`.
fn is_level(argument: &[TokenTree]) -> bool {
    let is_path = argument
        .iter()
        .all(|token| matches!(token, TokenTree::Ident(_)) || is_punct(token, ':'));
    let level = argument.last().map(ToString::to_string);
    is_path && level.is_some_and(|level| LEVELS.contains(&level.as_str()))
}

/// A string literal with nothing to interpolate.
fn is_fixed_literal(argument: &[TokenTree]) -> bool {
    match argument {
        [TokenTree::Literal(literal)] => syn::parse_str::<syn::LitStr>(&literal.to_string())
            .is_ok_and(|text| !text.value().contains(['{', '}'])),
        _ => false,
    }
}

/// The text of a string literal.
fn string_literal(argument: &[TokenTree]) -> Option<String> {
    match argument {
        [TokenTree::Literal(literal)] => syn::parse_str::<syn::LitStr>(&literal.to_string())
            .ok()
            .map(|text| text.value()),
        _ => None,
    }
}

/// A string literal, or an expression ending in `.name()` or `.kind()`, with
/// any leading `&`, `%` or `?`.
fn is_fixed_value(mut value: &[TokenTree]) -> bool {
    while let [first, rest @ ..] = value
        && ['&', '%', '?'].iter().any(|sigil| is_punct(first, *sigil))
    {
        value = rest;
    }
    match value {
        [
            _,
            ..,
            dot,
            TokenTree::Ident(method),
            TokenTree::Group(empty),
        ] => {
            is_punct(dot, '.')
                && VALUE_METHODS.iter().any(|allowed| method == allowed)
                && empty.delimiter() == Delimiter::Parenthesis
                && empty.stream().is_empty()
        }
        _ => string_literal(value).is_some(),
    }
}

/// [`is_fixed_value`] for an expression that `syn` has parsed.
fn is_fixed_expression(value: &syn::Expr) -> bool {
    match value {
        syn::Expr::Reference(reference) => is_fixed_expression(&reference.expr),
        syn::Expr::Lit(literal) => matches!(literal.lit, syn::Lit::Str(_)),
        syn::Expr::MethodCall(call) => {
            call.args.is_empty() && VALUE_METHODS.iter().any(|method| call.method == method)
        }
        _ => false,
    }
}

/// `name = value` with an allowed name and, outside tests, an allowed value.
fn is_allowed_field(argument: &[TokenTree], in_tests: bool) -> bool {
    let Some(equals) = argument.iter().position(|token| is_punct(token, '=')) else {
        return false;
    };
    let name: String = argument[..equals].iter().map(ToString::to_string).collect();
    let value = &argument[equals + 1..];
    ALLOWED_FIELDS.contains(&name.as_str())
        && !value.is_empty()
        && (in_tests || !CHECKED_VALUES.contains(&name.as_str()) || is_fixed_value(value))
}

fn is_valid(call: &Call, mut arguments: &[Vec<TokenTree>], in_tests: bool) -> bool {
    if call.takes_level {
        match arguments.split_first() {
            Some((level, rest)) if is_level(level) => arguments = rest,
            _ => return false,
        }
    }
    let split = match call.literal {
        Literal::First => arguments.split_first(),
        Literal::Last => arguments.split_last(),
    };
    split.is_some_and(|(literal, fields)| {
        is_fixed_literal(literal) && fields.iter().all(|field| is_allowed_field(field, in_tests))
    })
}

/// Whether a `cfg` predicate holds only in test builds.
fn requires_test(predicate: &syn::Meta) -> bool {
    match predicate {
        syn::Meta::Path(path) => path.is_ident("test"),
        syn::Meta::List(list) if list.path.is_ident("all") => list
            .parse_args_with(Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated)
            .is_ok_and(|all| all.iter().any(requires_test)),
        _ => false,
    }
}

fn is_test_only(attribute: &syn::Attribute) -> bool {
    attribute.path().is_ident("cfg")
        && attribute
            .parse_args::<syn::Meta>()
            .is_ok_and(|predicate| requires_test(&predicate))
}

#[derive(Default)]
struct Guard {
    errors: Vec<String>,
    /// Inside a `#[cfg(test)]` module, where field values are free.
    in_tests: bool,
}

impl Guard {
    fn report(&mut self, span: proc_macro2::Span, problem: &str) {
        self.errors
            .push(format!("line {}: {problem}", span.start().line));
    }

    /// Checks one macro invocation, then those in its body: `syn` leaves macro
    /// bodies unparsed, so each invocation is seen exactly once.
    fn check_macro(&mut self, name: &str, span: proc_macro2::Span, body: TokenStream) {
        if let Some(call) = logging_call(name)
            && !is_valid(&call, &arguments(body.clone()), self.in_tests)
        {
            self.report(span, "invalid logging call");
        }
        self.check_body(body);
    }

    /// Checks `.record(field, value)` on a span. Only a literal field name tells
    /// it apart from other methods called `record`.
    fn check_record(&mut self, span: proc_macro2::Span, field: &str, fixed_value: bool) {
        let unsafe_value = !self.in_tests && CHECKED_VALUES.contains(&field) && !fixed_value;
        if !ALLOWED_FIELDS.contains(&field) || unsafe_value {
            self.report(span, "invalid recorded field");
        }
    }

    /// Rejects `use tracing::info as other`, which would hide later calls.
    fn check_import(&mut self, tree: &syn::UseTree) {
        match tree {
            syn::UseTree::Path(path) => self.check_import(&path.tree),
            syn::UseTree::Group(group) => {
                for item in &group.items {
                    self.check_import(item);
                }
            }
            syn::UseTree::Rename(rename) => {
                let name = rename.ident.to_string();
                if logging_call(&name).is_some() || name == INSTRUMENT_ATTRIBUTE {
                    self.report(rename.ident.span(), "renamed logging macro");
                }
            }
            syn::UseTree::Name(_) | syn::UseTree::Glob(_) => {}
        }
    }

    /// Finds `name!(...)` and `.record(...)` among the tokens, at any depth.
    fn check_body(&mut self, body: TokenStream) {
        let tokens: Vec<_> = body.into_iter().collect();
        let mut next = 0;
        while next < tokens.len() {
            match &tokens[next..] {
                [TokenTree::Ident(name), bang, TokenTree::Group(group), ..]
                    if is_punct(bang, '!') =>
                {
                    self.check_macro(&name.to_string(), name.span(), group.stream());
                    next += 3;
                }
                [dot, TokenTree::Ident(method), TokenTree::Group(group), ..]
                    if is_punct(dot, '.') && method == "record" =>
                {
                    if let [field, value] = arguments(group.stream()).as_slice()
                        && let Some(field) = string_literal(field)
                    {
                        self.check_record(method.span(), &field, is_fixed_value(value));
                    }
                    // The group is visited next.
                    next += 2;
                }
                [TokenTree::Group(group), ..] => {
                    self.check_body(group.stream());
                    next += 1;
                }
                _ => next += 1,
            }
        }
    }
}

impl<'ast> Visit<'ast> for Guard {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        let outer = self.in_tests;
        self.in_tests = outer || item.attrs.iter().any(is_test_only);
        visit::visit_item_mod(self, item);
        self.in_tests = outer;
    }

    fn visit_item_use(&mut self, item: &'ast syn::ItemUse) {
        if let syn::UseTree::Path(root) = &item.tree
            && root.ident == "tracing"
        {
            self.check_import(&root.tree);
        }
        visit::visit_item_use(self, item);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if call.method == "record"
            && let [field, value] = call.args.iter().collect::<Vec<_>>().as_slice()
            && let syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(field),
                ..
            }) = field
        {
            let fixed = is_fixed_expression(value);
            self.check_record(call.method.span(), &field.value(), fixed);
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if let Some(name) = mac.path.segments.last() {
            let span = mac.path.segments[0].ident.span();
            self.check_macro(&name.ident.to_string(), span, mac.tokens.clone());
        }
    }

    fn visit_attribute(&mut self, attribute: &'ast syn::Attribute) {
        let name = attribute.path().segments.last();
        if name.is_some_and(|name| name.ident == INSTRUMENT_ATTRIBUTE) {
            self.report(
                attribute.pound_token.span,
                "instrument records all arguments",
            );
        }
        visit::visit_attribute(self, attribute);
    }
}

fn violations(source: &str) -> Vec<String> {
    let mut guard = Guard::default();
    guard.visit_file(&syn::parse_file(source).expect("invalid Rust source"));
    guard.errors
}

/// Violations of every source file below `dir`, each naming its file.
fn scan(root: &Path, dir: &Path, errors: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            scan(root, &path, errors);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let file = path.strip_prefix(root).unwrap().display();
            errors.extend(
                violations(&fs::read_to_string(&path).unwrap())
                    .into_iter()
                    .map(|error| format!("{file}: {error}")),
            );
        }
    }
}

fn rejected(source: &str) -> bool {
    violations(source).iter().any(|e| e.contains("line 1"))
}

#[test]
fn ct_fnd_09_logging_hygiene_detects_interpolation() {
    assert!(
        violations("fn f() { tracing::error!(error.kind = \"runtime\", \"failed\"); }").is_empty()
    );
    for src in [
        include_str!("fixtures/guards/logging_bad.rs"),
        "fn f() { tracing::warn!(command = %cmd, \"failure\"); }",
        "fn f() { tracing::info!(\"{command}\"); }",
    ] {
        assert!(violations(src).iter().any(|e| e.contains("line 1")));
    }
    assert!(violations(include_str!("fixtures/guards/logging_good.rs")).is_empty());

    // The failure names the file as well as the line.
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/guards");
    let mut errors = Vec::new();
    scan(&fixtures, &fixtures, &mut errors);
    assert!(
        errors
            .iter()
            .any(|e| e.starts_with("logging_bad.rs: line 1:")),
        "{errors:?}"
    );
}

#[test]
fn ct_fnd_09_instrument_attribute_rejected() {
    for src in [
        "#[instrument] fn f(command: &str) {}",
        "#[tracing::instrument(skip_all)] async fn f(command: &str) {}",
        "impl S { #[tracing::instrument] fn f(&self) {} }",
    ] {
        assert!(rejected(src), "{src}");
    }
}

#[test]
fn ct_fnd_09_span_macros_checked() {
    for name in [
        "trace_span",
        "debug_span",
        "info_span",
        "warn_span",
        "error_span",
    ] {
        for args in [
            "\"discover\", command = %cmd",
            "\"discover {command}\"",
            "name, source = \"x\"",
            "\"discover\", command",
        ] {
            let src = format!("fn f() {{ tracing::{name}!({args}); }}");
            assert!(rejected(&src), "{src}");
        }
        let src = format!("fn f() {{ {name}!(\"discover\", source = \"x\"); {name}!(\"idle\"); }}");
        assert!(violations(&src).is_empty(), "{src}");
    }
    assert!(rejected(
        "fn f() { span!(Level::INFO, \"discover\", command = %cmd); }"
    ));
    assert!(rejected("fn f() { tracing::span!(Level::INFO, name); }"));
    assert!(
        violations("fn f() { span!(tracing::Level::INFO, \"discover\", source = \"x\"); }")
            .is_empty()
    );
}

#[test]
fn ct_fnd_09_event_level_argument_accepted() {
    for level in ["Level::INFO", "tracing::Level::ERROR"] {
        let src = format!("fn f() {{ tracing::event!({level}, source = \"x\", \"message\"); }}");
        assert!(violations(&src).is_empty(), "{src}");
    }
    assert!(rejected(
        "fn f() { event!(Level::INFO, command = %cmd, \"message\"); }"
    ));
    assert!(rejected("fn f() { event!(Level::INFO, \"{command}\"); }"));
    assert!(rejected("fn f() { event!(command, \"message\"); }"));
}

#[test]
fn ct_fnd_09_calls_inside_macro_bodies_checked() {
    for src in [
        "fn f() {\n tokio::select! { _ = g() => {\n tracing::info!(\"{command}\"); } } }",
        "fn f() {\n wrap!(a, [b, {\n info_span!(\"x\", command = %cmd) }]); }",
        "fn f() {\n vec![\n event!(Level::INFO, \"{command}\")]; }",
    ] {
        assert_eq!(violations(src), ["line 3: invalid logging call"], "{src}");
    }
    let nested = "fn f() { info!(task_id = debug!(\"{command}\"), \"message\"); }";
    assert_eq!(violations(nested), ["line 1: invalid logging call"]);
    let legitimate = "fn f() {
        tokio::select! {
            _ = token.cancelled() => tracing::info!(source = \"x\", \"cancelled\"),
            r = run() => if r != (Ok(())) { warn!(\"failed\") },
        }
        assert!(!(info != (error)), \"info!({command})\");
    }";
    assert!(
        violations(legitimate).is_empty(),
        "{:?}",
        violations(legitimate)
    );
}

#[test]
fn ct_fnd_09_field_values_checked() {
    for src in [
        "fn f() { info!(source = command, \"m\"); }",
        "fn f() { info!(source = format!(\"{command}\"), \"m\"); }",
        "fn f() { error!(error.kind = %error, \"m\"); }",
        "fn f() { error!(error.kind = error.name(command), \"m\"); }",
        "fn f() { info_span!(\"s\", source = path.display()); }",
        "#[cfg(not(test))] mod m { fn f() { info!(source = command, \"m\"); } }",
        "#[cfg(any(test, unix))] mod m { fn f() { info!(source = command, \"m\"); } }",
    ] {
        assert!(rejected(src), "{src}");
    }
    let legitimate = "fn f() {
        info!(source = \"session bus\", error.kind = error.kind(), \"m\");
        warn!(error.kind = warning.kind.name(), source = %warning.subject.name(), \"m\");
    }";
    assert!(
        violations(legitimate).is_empty(),
        "{:?}",
        violations(legitimate)
    );
    for cfg in ["test", "all(test, target_os = \"linux\")"] {
        let tests = format!(
            "#[cfg({cfg})] mod tests {{ fn f() {{ info!(source = padding.as_str(), \"m\"); }} }}"
        );
        assert!(violations(&tests).is_empty(), "{tests}");
        for call in ["info!(command = 1, \"m\")", "info!(\"{{x}}\")"] {
            let bad = format!("#[cfg({cfg})] mod tests {{ fn f() {{ {call}; }} }}");
            assert!(rejected(&bad), "{bad}");
        }
    }
    // The value rule applies again after a test module.
    assert!(rejected(
        "#[cfg(test)] mod tests {} fn f() { info!(source = command, \"m\"); }"
    ));
}

#[test]
fn ct_fnd_09_recorded_fields_checked() {
    for src in [
        "fn f() { span.record(\"command\", command); }",
        "fn f() { Span::current().record(\"source\", command); }",
        "fn f() { select! { _ = g() => { span.record(\"command\", 1); } } }",
        "fn f() { select! { _ = g() => { span.record(\"source\", &command); } } }",
    ] {
        assert!(rejected(src), "{src}");
    }
    let legitimate = "fn f() {
        span.record(\"source\", \"session bus\");
        span.record(\"error.kind\", &error.kind());
        span.record(\"task_id\", id);
        store.record(execution);
        history.record(task, execution);
        assert!(span.record(\"source\", subject.name()).is_none());
    }";
    assert!(
        violations(legitimate).is_empty(),
        "{:?}",
        violations(legitimate)
    );
}

#[test]
fn ct_fnd_09_renamed_tracing_macros_rejected() {
    for src in [
        "use tracing::info as log_it;",
        "use tracing::{Level, warn as w};",
        "use tracing::instrument as traced;",
        "fn f() { use tracing::event as emit; }",
    ] {
        assert!(rejected(src), "{src}");
    }
    let legitimate = "use tracing::{self as t, info, Level as L}; use std::io::Error as error;
        use thiserror::Error as ThisError;";
    assert!(violations(legitimate).is_empty());
}

#[test]
fn real_logging_hygiene() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut errors = Vec::new();
    scan(&root, &root, &mut errors);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
