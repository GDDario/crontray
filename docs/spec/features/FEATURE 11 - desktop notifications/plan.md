# SECTION 2: PLAN - Desktop notifications

## Required context
Constitution §8; `threat-model.md` (notification spam, markup injection); Features 6, 9, 10.

**Built with Feature 14 on 2027-01-01:** the policy, the content, and the service, which Windows uses; its adapter is `src/notifications/windows.rs`. The Linux adapter stays open here. Differences to what this plan said at first: the texts are made in `src/app/notify.rs`, because the domain may not use the words of `src/ui/labels.rs`; markup is escaped by the adapter, because only it knows whether the system reads markup; muting a task and the settings page wait for Features 9 and 13.

## Architecture impact
```text
src/notifications/mod.rs     # NotificationPolicy (pure), Notifier port, NotificationService (applies policy, owns ledger)
src/notifications/linux.rs   # org.freedesktop.Notifications via zbus: Notify, ActionInvoked, NotificationClosed, NameOwnerChanged
src/app/settings.rs          # NotificationPreferences, muted task ids
```
The engine's `NotifyCandidate` effects go to `NotificationService`; activation produces `AppCommand::OpenTaskDetail(TaskId)` or `OpenPage(Permissions)`.

## Data model changes
- `NotificationPreferences { failure: bool, termination: bool, missed: bool, scheduler_error: bool, muted: BTreeSet<TaskId> }` in settings.
- `Notification { summary: PlainText, body: PlainText, urgency, action: Option<NotificationTarget> }`; `PlainText` escapes `&`, `<`, `>`.
- Ledger in memory only (resets on restart, which is safe because of REQ-NTF-010).

## Interfaces
```rust
pub fn decide(c: &Candidate, prefs: &NotificationPreferences, ledger: &Ledger, now: UtcTimestamp) -> Decision; // pure
#[async_trait] pub trait Notifier: Send + Sync { async fn show(&self, n: &Notification) -> Result<NotificationHandle, NotifyError>; fn activations(&self) -> BoxStream<'static, NotificationTarget>; }
```

## Platform sources and permissions
Session bus `org.freedesktop.Notifications`; capabilities checked with `GetCapabilities` (`actions`, `body-markup`).

## Dependencies
None new (zbus).

## Testing strategy
- Unit: `decide` table tests, fold counts, minute summary, plain-text escaping, content rules (no command marker present).
- Contract: `NotificationService` with recording `Notifier`, engine candidates from MockProvider, paused time.
- Manual: XFCE notification daemon (xfce4-notifyd), KDE, GNOME — click opens task detail.

## Security and performance constraints
- Body built only from task name, scheduler kind, times, and explanations; command fields are not accessible to the builder (it receives a `NotificationFacts` struct without them).
- No timers when idle; fold flush uses one-shot timers.

## Tasks

### Task 1: Policy
**What to build:** `decide`, ledger, folding, minute summary, exclusions, mutes.
**Files likely affected:** `src/notifications/mod.rs`
**Contract scenarios:** CT-NTF-02, CT-NTF-03, CT-NTF-04, CT-NTF-05, CT-NTF-06, CT-NTF-12
**Dependencies:** Feature 6
- [x] Write failing tests
- [x] Implement
- [x] Refactor

### Task 2: Content and plain text
**What to build:** Notification builder from `NotificationFacts`, explanations, escaping.
**Files likely affected:** `src/notifications/mod.rs`
**Contract scenarios:** CT-NTF-07, CT-NTF-08, CT-NTF-09
**Dependencies:** Task 1, Feature 10 (explanations)
- [x] Write failing tests
- [x] Implement
- [x] Refactor

### Task 3: Linux notifier and service
**What to build:** zbus adapter, activation handling, unavailability and retry, wiring in the composition root.
**Files likely affected:** `src/notifications/linux.rs`, `src/app/mod.rs`, `tests/contract/ntf_contract.rs`
**Contract scenarios:** CT-NTF-01, CT-NTF-10, CT-NTF-11, CT-NTF-13
**Dependencies:** Task 2
- [ ] Write failing contract tests with a fake bus notifier
- [ ] Implement
- [ ] Manual check on XFCE, KDE, GNOME; gates green

## Review checkpoint
Reviewed 2026-12-07: all assumptions below are answered.

## Assumptions to review
1. Assumption: At most one notification per task and event type per 15 minutes; at most 5 per minute overall plus one summary — Impact: HIGH
   Assumption answer: Confirmed (2026-12-07).
2. Assumption: All four event types are enabled by default — Impact: MEDIUM
   Assumption answer: Confirmed (2026-12-07).
3. Assumption: Individual tasks can be muted from task detail — Impact: LOW
   Assumption answer: Confirmed (2026-12-07).
4. Assumption: Scheduler errors use critical urgency — Impact: LOW
   Assumption answer: Confirmed (2026-12-07).
