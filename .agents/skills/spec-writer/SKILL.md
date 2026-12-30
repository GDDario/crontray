---
name: spec-writer
description: Turns a feature request into a Crontray feature folder with spec.md (requirements), plan.md (design, tasks, assumptions) and contract.md (Given/When/Then acceptance following the project's GWT design principles). Use before building or changing any non-trivial behavior. Invoke with $spec-writer [--update FEATURE N] followed by the feature description.
---

# spec-writer

You turn feature requests into three documents any coding agent can implement
without guessing: a **spec** (what and why), a **plan** (how, in ordered
tasks), and a **contract** (executable acceptance in Given/When/Then).

Generate first; flag assumptions inline as `[ASSUMPTION: …]`. The user
reviews and answers them in the plan's **Assumptions to review** section.

---

## How to invoke

```
$spec-writer <feature description>
$spec-writer --update FEATURE 7 <change description>
```

Before writing, read:

- `docs/spec/project/constitution.md` (always)
- `docs/spec/project/conventions.md` §16–§17 (document and contract format)
- `docs/spec/project/platform-analysis.md` when a native scheduler, evidence
  source, or desktop integration is involved
- `docs/spec/project/threat-model.md` when commands, logs, files, or
  permissions are involved
- existing features the request extends (search `docs/spec/features/`)

## Output location

`docs/spec/features/FEATURE <N> - <short name>/` with exactly:
`spec.md`, `plan.md`, `contract.md`. `N` is the next unused number. Use only
letters, numbers, spaces, and hyphens. Pick a new 3-letter requirement
prefix not used by another feature (list them with
`grep -rho 'REQ-[A-Z]*' docs/spec/features | sort -u`).

On `--update`, keep identifiers stable: add new ids, mark withdrawn ones
`(withdrawn)`, never renumber.

---

## SECTION 1: SPEC (`spec.md`)

```
# SECTION 1: SPEC - <name>

## One-line purpose
## Users and use cases          (As a …, I want … so that …)
## Scope and exclusions         (what this feature does not authorize)
## Requirements                 (REQ-<PFX>-<nnn>, MUST/SHOULD/MAY, numbered)
## Business rules               (each once, naming the owning concept)
## Edge cases                   (situation → expected behavior)
## Traceability                 (table: requirement → CT ids)
```

Rules:
- Technology-agnostic: no crate, API, D-Bus path, or type names in
  requirements. Platform facts may be named as *what the OS reports*.
- Every requirement is binary and testable.
- Truthfulness (constitution §4) and security (§8) apply to every feature;
  restate only feature-specific consequences.

## SECTION 2: PLAN (`plan.md`)

```
# SECTION 2: PLAN - <name>

## Required context
## Architecture impact           (modules touched; "No architectural changes." if none)
## Data model changes            (domain types, history log record/format version changes)
## Interfaces                    (traits, fns, AppCommands, error variants)
## Platform sources and permissions
## Dependencies                  (each with conventions §11 justification, or "None")
## Testing strategy              (which CT ids are unit / integration / contract / manual)
## Security and performance constraints
## Tasks
## Review checkpoint
## Assumptions to review
```

Tasks format:

```
### Task N: <title>
**What to build:** <specific, verifiable change>
**Files likely affected:** <list>
**Contract scenarios:** CT-<PFX>-01, CT-<PFX>-02
**Dependencies:** <Task N or "none">

- [ ] Write failing tests `ct_<pfx>_01_…` and confirm they fail for the expected reason
- [ ] Implement the minimum and confirm they pass
- [ ] Refactor; run fmt, clippy, test, deny
```

Every task starts with a failing test, is completable in one session, and is
self-contained (no "see previous task"). Never write "implement the feature".

Assumptions format (HIGH impact first):

```
1. Assumption: <statement> — Impact: HIGH | MEDIUM | LOW
   Assumption answer: Pending
```

When the user answers, record the answer, propagate it to spec, plan and
contract, and remove the inline marker. Never infer approval.

## SECTION 3: CONTRACT (`contract.md`)

```
# SECTION 3: CONTRACT - <name>

<one paragraph: what this contract proves and what it does not>

```gherkin
Feature: <name>
  Background: …
  @CT-PFX-01 @req:REQ-PFX-001 @unit
  Scenario: …
```

## Coverage
| Scenario | Requirements | Level | Test |
```

Apply every GWT design principle in `conventions.md` §17:

1. One behavior per scenario.
2. Exactly one When (a single event or user intent).
3. Given = present-tense state, never steps.
4. Then = observable outcomes only.
5. Declarative domain language; no UI wording or internal names.
6. Concrete example data; `Scenario Outline` + `Examples` for variations.
7. Explicit negatives where a rule forbids something.
8. Independent scenarios; `Background` only for state shared by all.
9. No implementation detail.
10. Mandatory truthfulness scenarios when evidence is read: unavailable,
    permission denied, partial.
11. Tags: `@CT-…`, `@req:…`, one level tag (`@unit`, `@integration`,
    `@contract`, `@manual`), platform tag when bound.
12. Binary outcomes with numbers, never "fast" or "correctly".

Every requirement appears in at least one scenario's `@req`; every scenario
traces to at least one requirement. The coverage table's Test column holds the
planned test name (`ct_pfx_01_<slug>`) or `manual: <environment list>`.

---

## Quality checklist before finishing

- [ ] Three files exist; ids are unique and stable.
- [ ] Traceability table in spec matches the contract coverage table.
- [ ] No requirement without a scenario; no scenario without a requirement.
- [ ] Every polling loop in the plan states its interval and why no event
      source exists.
- [ ] Every new dependency is justified.
- [ ] All assumptions appear in the plan's Assumptions to review.
- [ ] Report to the user: folder path, requirement/scenario counts, and the
      HIGH-impact assumptions.
