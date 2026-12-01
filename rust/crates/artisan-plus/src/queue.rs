//! Upload outbox and retry rules, ported from `plus/queue.py`.
//!
//! The Python queue is a SQLite-backed `persistqueue` drained by a worker thread. Here
//! the outbox is a JSON file ([`OutboxQueue`]) and the worker's per-item logic is
//! [`process_next`]. That function makes one pass over the head item. It takes the
//! transport and the connection state through [`QueueHooks`], so the worker thread,
//! the sleeps and the connection can all be replaced in tests.
//!
//! Ordering is FIFO. An item leaves the queue only when it is sent, dropped or has
//! run out of attempts, as with `task_done()`. A transient offline error leaves it at
//! the head for the next pass.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json};

use crate::config;
use crate::connection::{Response, Verb};
use crate::error::PlusError;
use crate::storage::{read_json, write_json};
use crate::sync::{prepare_roast_upload, SyncRecordCache};
use crate::util::{extract_account_state, iso8601_to_epoch, AccountState};

/// One request waiting to be sent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueueItem {
    /// Target URL.
    pub url: String,
    /// JSON body.
    pub data: Map<String, Json>,
    /// HTTP verb.
    pub verb: Verb,
}

/// Whether a roast record is complete: it has a date, an amount and a roast ID.
/// Partial records are updates.
#[must_use]
pub fn is_full_roast_record(r: &Map<String, Json>) -> bool {
    r.get("date").is_some_and(crate::py::json_truthy) && r.contains_key("amount") && r.contains_key("roast_id")
}

/// Python `roast_subset_of`: every item of `a` other than `modified_at` is in `b` with an equal value.
fn roast_subset_of(a: &Map<String, Json>, b: &Map<String, Json>) -> bool {
    a.iter()
        .filter(|(k, _)| k.as_str() != "modified_at")
        .all(|(k, v)| b.get(k).is_some_and(|w| crate::py::json_eq(v, w)))
}

/// A persistent FIFO of [`QueueItem`]s, saved as a JSON file.
#[derive(Debug)]
pub struct OutboxQueue {
    path: PathBuf,
    items: VecDeque<QueueItem>,
    last_queued_roast: Option<Map<String, Json>>,
}

impl OutboxQueue {
    /// Opens the outbox in `dir`. A missing file is an empty queue.
    ///
    /// # Errors
    ///
    /// [`PlusError::Storage`] if the file exists but cannot be parsed.
    pub fn open(dir: &Path) -> Result<Self, PlusError> {
        let path = dir.join(format!("{}.json", config::OUTBOX_CACHE));
        let items: Vec<QueueItem> = read_json(&path)?.unwrap_or_default();
        Ok(Self { path, items: items.into(), last_queued_roast: None })
    }

    fn persist(&self) -> Result<(), PlusError> {
        let items: Vec<&QueueItem> = self.items.iter().collect();
        write_json(&self.path, &items)
    }

    /// Number of items waiting.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether the queue is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The item at the head, without removing it.
    #[must_use]
    pub fn peek(&self) -> Option<&QueueItem> {
        self.items.front()
    }

    /// Appends an item and saves.
    ///
    /// # Errors
    ///
    /// [`PlusError::Storage`] if the queue cannot be saved. The item is not kept then.
    pub fn put(&mut self, item: QueueItem) -> Result<(), PlusError> {
        self.items.push_back(item);
        if let Err(e) = self.persist() {
            self.items.pop_back();
            return Err(e);
        }
        Ok(())
    }

    /// Removes the head item and saves. Returns it, or `None` if the queue was empty.
    ///
    /// # Errors
    ///
    /// [`PlusError::Storage`] if the queue cannot be saved.
    pub fn task_done(&mut self) -> Result<Option<QueueItem>, PlusError> {
        let Some(item) = self.items.pop_front() else {
            return Ok(None);
        };
        if let Err(e) = self.persist() {
            self.items.push_front(item);
            return Err(e);
        }
        Ok(Some(item))
    }

    /// Python `queue_roast_item`: queues a roast payload unless it adds nothing to the
    /// last queued roast (ignoring `modified_at`). Returns whether it was queued.
    ///
    /// # Errors
    ///
    /// [`PlusError::Storage`] if the queue cannot be saved.
    pub fn queue_roast_item(&mut self, roast_url: &str, roast: Map<String, Json>) -> Result<bool, PlusError> {
        if let Some(last) = &self.last_queued_roast {
            if roast_subset_of(&roast, last) {
                return Ok(false);
            }
        }
        self.put(QueueItem { url: roast_url.to_owned(), data: roast.clone(), verb: Verb::Post })?;
        self.last_queued_roast = Some(roast);
        Ok(true)
    }
}

/// Gating from the account and the worker, as in `addRoast` and `sendLockSchedule`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QueueGate {
    /// The account is read-only. Nothing is queued.
    pub readonly: bool,
    /// The queue worker is running. Nothing is queued if it is not.
    pub running: bool,
}

/// Python `addRoast`. Queues the roast (a full record, or an update if `is_update`).
/// Returns whether an item was queued.
///
/// # Errors
///
/// [`PlusError::Storage`] if the queue cannot be saved.
pub fn add_roast(
    queue: &mut OutboxQueue,
    gate: QueueGate,
    roast: Map<String, Json>,
    is_update: bool,
    unsynced: bool,
    now: f64,
    cache: &SyncRecordCache,
) -> Result<bool, PlusError> {
    if gate.readonly || !gate.running {
        return Ok(false);
    }
    let Some(payload) = prepare_roast_upload(roast, is_update, unsynced, now, cache) else {
        return Ok(false);
    };
    queue.queue_roast_item(config::ROAST_URL, payload)
}

/// Python `sendLockSchedule`: queues the schedule lock for `today` (local date).
///
/// # Errors
///
/// [`PlusError::Storage`] if the queue cannot be saved.
pub fn send_lock_schedule(queue: &mut OutboxQueue, gate: QueueGate, today: NaiveDate) -> Result<bool, PlusError> {
    if gate.readonly || !gate.running {
        return Ok(false);
    }
    queue.put(QueueItem {
        url: format!("{}?today={today}", config::LOCK_SCHEDULE_URL),
        data: Map::new(),
        verb: Verb::Post,
    })?;
    Ok(true)
}

/// Retry settings of the worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Retries after the first attempt.
    pub retries: u32,
    /// Pause between attempts.
    pub retry_delay: Duration,
    /// Items with an older `modified_at` are discarded. Zero keeps them forever.
    pub discard_after_secs: u64,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            retries: config::QUEUE_RETRIES,
            retry_delay: Duration::from_secs(config::QUEUE_RETRY_DELAY),
            discard_after_secs: config::QUEUE_DISCARD_AFTER,
        }
    }
}

/// Why an item was removed without being sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropReason {
    /// The item has no URL.
    NoUrl,
    /// The item is older than the discard period.
    Expired,
    /// A partial update for a roast that is not under sync.
    UnsyncedUpdate,
    /// The server answered 409 (conflict). The item is faulty and is not retried.
    Conflict,
}

/// What happened to the head item in one pass.
#[derive(Debug, Clone, PartialEq)]
pub enum ItemOutcome {
    /// Sent and accepted.
    Sent,
    /// Removed without sending.
    Dropped(DropReason),
    /// All attempts failed. The item is removed, as in Python.
    Failed(PlusError),
    /// Offline. The item stays at the head for the next pass.
    Pending,
}

/// The result of [`process_next`].
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessReport {
    /// What happened.
    pub outcome: ItemOutcome,
    /// Attempts made in this pass.
    pub attempts: u32,
    /// `(roast_id, modified_at epoch)` to record in the sync register after a successful send.
    pub synced: Option<(String, f64)>,
    /// Account limits from the server reply, if any.
    pub account: Option<AccountState>,
}

/// Connection and transport hooks used by [`process_next`].
pub trait QueueHooks {
    /// Connects before sending (Python `controller.connect`).
    fn ensure_connected(&mut self);
    /// Sends one item.
    ///
    /// # Errors
    ///
    /// Transport errors, as [`crate::connection::PlusClient::send`].
    fn send(&mut self, item: &QueueItem) -> Result<Response, PlusError>;
    /// Whether the roast is under sync (Python `sync.getSync(roast_id)` is not `None`).
    fn is_synced(&self, roast_id: &str) -> bool;
    /// Pauses before the next attempt.
    fn sleep(&mut self, d: Duration);
    /// Disconnects. `stop_queue` pauses the worker too (offline). Otherwise the queue keeps
    /// running and reconnects later (an expired token).
    fn disconnect(&mut self, stop_queue: bool);
}

/// Processes the head item of `queue` once, with retries, as the Python worker loop does.
///
/// * No URL, or older than `discard_after_secs` (compared with `modified_at`): dropped.
/// * A full record, or a partial update for a roast under sync, is sent. A partial
///   update for an unsynced roast is dropped. A lock schedule message is always sent.
/// * Offline: disconnect, pause, and leave the item for the next pass ([`ItemOutcome::Pending`]).
/// * 401: disconnect (queue keeps running), pause, retry. 409: dropped.
/// * Anything else: pause for twice the delay, retry. After the last attempt, the item is removed.
///
/// `now` is the current epoch in seconds.
///
/// # Errors
///
/// [`PlusError::Storage`] if the queue cannot be saved after the outcome.
pub fn process_next(
    queue: &mut OutboxQueue,
    policy: RetryPolicy,
    now: f64,
    hooks: &mut dyn QueueHooks,
) -> Result<Option<ProcessReport>, PlusError> {
    let Some(item) = queue.peek().cloned() else {
        return Ok(None);
    };
    let mut report = ProcessReport { outcome: ItemOutcome::Pending, attempts: 0, synced: None, account: None };

    let mut iters: u32 = 1;
    if item.url.is_empty() {
        report.outcome = ItemOutcome::Dropped(DropReason::NoUrl);
        queue.task_done()?;
        return Ok(Some(report));
    }
    if let Some(modified) = item.data.get("modified_at").and_then(Json::as_str) {
        let expired = iso8601_to_epoch(modified)
            .is_some_and(|m| policy.discard_after_secs > 0 && now - m > policy.discard_after_secs as f64);
        if expired {
            report.outcome = ItemOutcome::Dropped(DropReason::Expired);
            queue.task_done()?;
            return Ok(Some(report));
        }
        iters = policy.retries + 1;
    }

    let roast_id = item.data.get("roast_id").and_then(Json::as_str).map(str::to_owned);
    let is_lock = item.url.starts_with(config::LOCK_SCHEDULE_URL);
    let mut last_error = None;
    let mut offline = false;

    while iters > 0 {
        let is_roast_send = is_full_roast_record(&item.data)
            || roast_id.as_deref().is_some_and(|id| !id.is_empty() && hooks.is_synced(id));
        if !(is_roast_send || is_lock) {
            // partial updates for roasts not under sync are ignored
            report.outcome = ItemOutcome::Dropped(DropReason::UnsyncedUpdate);
            break;
        }
        report.attempts += 1;
        hooks.ensure_connected();
        let result = hooks.send(&item).and_then(|r| r.raise_for_status().map(|()| r));
        match result {
            Ok(resp) => {
                if is_roast_send {
                    if let (Some(id), Some(m)) = (
                        item.data.get("roast_id").and_then(Json::as_str),
                        item.data.get("modified_at").and_then(Json::as_str).and_then(iso8601_to_epoch),
                    ) {
                        report.synced = Some((id.to_owned(), m));
                    }
                }
                if resp.status != 204 && resp.is_json() {
                    if let Ok(json) = resp.json() {
                        if json.as_object().is_some_and(|o| !o.is_empty()) {
                            report.account = Some(extract_account_state(&json));
                        }
                    }
                }
                report.outcome = ItemOutcome::Sent;
                break;
            }
            Err(PlusError::Offline(msg)) => {
                // Python retries the same item after a pause without using up an attempt.
                hooks.disconnect(true);
                hooks.sleep(policy.retry_delay);
                last_error = Some(PlusError::Offline(msg));
                offline = true;
                break;
            }
            Err(PlusError::Unauthorized) => {
                hooks.disconnect(false);
                iters -= 1;
                hooks.sleep(policy.retry_delay);
                last_error = Some(PlusError::Unauthorized);
            }
            Err(PlusError::Status { status: 409 }) => {
                report.outcome = ItemOutcome::Dropped(DropReason::Conflict);
                break;
            }
            Err(e) => {
                iters -= 1;
                hooks.sleep(policy.retry_delay * 2);
                last_error = Some(e);
            }
        }
    }

    match report.outcome {
        ItemOutcome::Sent | ItemOutcome::Dropped(_) => {
            queue.task_done()?;
        }
        _ if offline => {
            report.outcome = ItemOutcome::Pending;
        }
        _ => {
            report.outcome = match last_error {
                Some(e) => ItemOutcome::Failed(e),
                None => ItemOutcome::Failed(PlusError::Transport("no attempt made".into())),
            };
            queue.task_done()?;
        }
    }
    Ok(Some(report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;
    use std::collections::VecDeque as Q;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("artisan-plus-queue-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn obj(v: Json) -> Map<String, Json> {
        v.as_object().unwrap().clone()
    }

    fn full_roast(id: &str) -> Map<String, Json> {
        obj(json!({"roast_id": id, "date": "2026-01-01T00:00:00.000Z", "amount": 1.0,
                   "modified_at": "2026-01-01T00:00:00.000Z"}))
    }

    fn ok_resp() -> Response {
        Response { status: 200, content_type: "application/json".into(), body: br#"{"ol":{"rlimit":5,"rused":2}}"#.to_vec() }
    }

    /// Scripted hooks: each send pops the next result.
    struct Fake {
        results: RefCell<Q<Result<Response, PlusError>>>,
        sent: RefCell<Vec<QueueItem>>,
        sleeps: RefCell<Vec<Duration>>,
        disconnects: RefCell<Vec<bool>>,
        synced: Vec<String>,
        connects: RefCell<u32>,
    }

    impl Fake {
        fn new(results: Vec<Result<Response, PlusError>>, synced: Vec<&str>) -> Self {
            Self {
                results: RefCell::new(results.into()),
                sent: RefCell::new(vec![]),
                sleeps: RefCell::new(vec![]),
                disconnects: RefCell::new(vec![]),
                synced: synced.into_iter().map(str::to_owned).collect(),
                connects: RefCell::new(0),
            }
        }
    }

    impl QueueHooks for Fake {
        fn ensure_connected(&mut self) {
            *self.connects.borrow_mut() += 1;
        }
        fn send(&mut self, item: &QueueItem) -> Result<Response, PlusError> {
            self.sent.borrow_mut().push(item.clone());
            self.results.borrow_mut().pop_front().unwrap_or(Ok(ok_resp()))
        }
        fn is_synced(&self, roast_id: &str) -> bool {
            self.synced.iter().any(|s| s == roast_id)
        }
        fn sleep(&mut self, d: Duration) {
            self.sleeps.borrow_mut().push(d);
        }
        fn disconnect(&mut self, stop_queue: bool) {
            self.disconnects.borrow_mut().push(stop_queue);
        }
    }

    fn status(code: u16) -> Result<Response, PlusError> {
        Err(PlusError::from_status(code))
    }

    fn policy() -> RetryPolicy {
        RetryPolicy { retries: 2, retry_delay: Duration::from_secs(30), discard_after_secs: 259_200 }
    }

    const NOW: f64 = 1_767_225_600.0; // 2026-01-01T00:00:00Z

    // OutboxQueue: FIFO and persistence

    #[test]
    fn queue_is_fifo_and_persists() {
        let dir = temp_dir("fifo");
        {
            let mut q = OutboxQueue::open(&dir).unwrap();
            for id in ["a", "b", "c"] {
                q.put(QueueItem { url: "u".into(), data: full_roast(id), verb: Verb::Post }).unwrap();
            }
            assert_eq!(q.len(), 3);
            assert_eq!(q.peek().unwrap().data["roast_id"], json!("a"));
            assert_eq!(q.task_done().unwrap().unwrap().data["roast_id"], json!("a"));
        }
        let mut q = OutboxQueue::open(&dir).unwrap();
        assert_eq!(q.len(), 2);
        assert_eq!(q.task_done().unwrap().unwrap().data["roast_id"], json!("b"));
        assert_eq!(q.task_done().unwrap().unwrap().data["roast_id"], json!("c"));
        assert!(q.is_empty());
        assert!(q.task_done().unwrap().is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn dedup_skips_payload_contained_in_last_queued() {
        let dir = temp_dir("dedup");
        let mut q = OutboxQueue::open(&dir).unwrap();
        assert!(q.queue_roast_item(config::ROAST_URL, full_roast("r1")).unwrap());
        // same content, different modified_at: nothing new
        let mut again = full_roast("r1");
        again.insert("modified_at".into(), json!("2026-02-01T00:00:00.000Z"));
        assert!(!q.queue_roast_item(config::ROAST_URL, again).unwrap());
        // a real change is queued
        let mut changed = full_roast("r1");
        changed.insert("notes".into(), json!("new"));
        assert!(q.queue_roast_item(config::ROAST_URL, changed).unwrap());
        assert_eq!(q.len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn add_roast_respects_gate_and_completeness() {
        let dir = temp_dir("gate");
        let mut q = OutboxQueue::open(&dir).unwrap();
        let cache = SyncRecordCache::new();
        let r = full_roast("r1");
        assert!(!add_roast(&mut q, QueueGate { readonly: true, running: true }, r.clone(), false, false, NOW, &cache).unwrap());
        assert!(!add_roast(&mut q, QueueGate { readonly: false, running: false }, r.clone(), false, false, NOW, &cache).unwrap());
        let incomplete = obj(json!({"roast_id": "r2"}));
        assert!(!add_roast(&mut q, QueueGate { readonly: false, running: true }, incomplete, false, false, NOW, &cache).unwrap());
        assert!(add_roast(&mut q, QueueGate { readonly: false, running: true }, r, false, false, NOW, &cache).unwrap());
        assert_eq!(q.len(), 1);
        assert_eq!(q.peek().unwrap().url, config::ROAST_URL);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn lock_schedule_item_has_today_query() {
        let dir = temp_dir("lock");
        let mut q = OutboxQueue::open(&dir).unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 3, 4).unwrap();
        assert!(send_lock_schedule(&mut q, QueueGate { readonly: false, running: true }, day).unwrap());
        assert_eq!(q.peek().unwrap().url, format!("{}?today=2026-03-04", config::LOCK_SCHEDULE_URL));
        assert!(q.peek().unwrap().data.is_empty());
        assert!(!send_lock_schedule(&mut q, QueueGate { readonly: true, running: true }, day).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn full_record_detection() {
        assert!(is_full_roast_record(&full_roast("r")));
        assert!(!is_full_roast_record(&obj(json!({"roast_id": "r", "amount": 1}))));
        assert!(!is_full_roast_record(&obj(json!({"date": "d", "amount": 1}))));
    }

    // process_next

    #[test]
    fn success_sends_once_and_reports_sync_and_account() {
        let dir = temp_dir("ok");
        let mut q = OutboxQueue::open(&dir).unwrap();
        q.put(QueueItem { url: config::ROAST_URL.into(), data: full_roast("r1"), verb: Verb::Post }).unwrap();
        let mut hooks = Fake::new(vec![Ok(ok_resp())], vec![]);
        let rep = process_next(&mut q, policy(), NOW, &mut hooks).unwrap().unwrap();
        assert_eq!(rep.outcome, ItemOutcome::Sent);
        assert_eq!(rep.attempts, 1);
        assert_eq!(rep.synced.as_ref().unwrap().0, "r1");
        assert_eq!(rep.account.unwrap().rlimit, 5.0);
        assert!(q.is_empty());
        assert!(hooks.sleeps.borrow().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn empty_queue_returns_none() {
        let dir = temp_dir("empty");
        let mut q = OutboxQueue::open(&dir).unwrap();
        let mut hooks = Fake::new(vec![], vec![]);
        assert!(process_next(&mut q, policy(), NOW, &mut hooks).unwrap().is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn item_without_url_is_dropped() {
        let dir = temp_dir("nourl");
        let mut q = OutboxQueue::open(&dir).unwrap();
        q.put(QueueItem { url: String::new(), data: full_roast("r1"), verb: Verb::Post }).unwrap();
        let mut hooks = Fake::new(vec![], vec![]);
        let rep = process_next(&mut q, policy(), NOW, &mut hooks).unwrap().unwrap();
        assert_eq!(rep.outcome, ItemOutcome::Dropped(DropReason::NoUrl));
        assert!(hooks.sent.borrow().is_empty());
        assert!(q.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn expired_item_is_discarded_unsent() {
        let dir = temp_dir("expired");
        let mut q = OutboxQueue::open(&dir).unwrap();
        q.put(QueueItem { url: config::ROAST_URL.into(), data: full_roast("r1"), verb: Verb::Post }).unwrap();
        let mut hooks = Fake::new(vec![], vec![]);
        // 4 days after modified_at, past the 3 day discard period
        let rep = process_next(&mut q, policy(), NOW + 4.0 * 86_400.0, &mut hooks).unwrap().unwrap();
        assert_eq!(rep.outcome, ItemOutcome::Dropped(DropReason::Expired));
        assert!(hooks.sent.borrow().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn zero_discard_period_keeps_items() {
        let dir = temp_dir("keep");
        let mut q = OutboxQueue::open(&dir).unwrap();
        q.put(QueueItem { url: config::ROAST_URL.into(), data: full_roast("r1"), verb: Verb::Post }).unwrap();
        let mut hooks = Fake::new(vec![Ok(ok_resp())], vec![]);
        let p = RetryPolicy { discard_after_secs: 0, ..policy() };
        let rep = process_next(&mut q, p, NOW + 100.0 * 86_400.0, &mut hooks).unwrap().unwrap();
        assert_eq!(rep.outcome, ItemOutcome::Sent);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn partial_update_for_unsynced_roast_is_dropped() {
        let dir = temp_dir("unsynced");
        let mut q = OutboxQueue::open(&dir).unwrap();
        let update = obj(json!({"roast_id": "r9", "label": "x"}));
        q.put(QueueItem { url: config::ROAST_URL.into(), data: update, verb: Verb::Post }).unwrap();
        let mut hooks = Fake::new(vec![], vec![]);
        let rep = process_next(&mut q, policy(), NOW, &mut hooks).unwrap().unwrap();
        assert_eq!(rep.outcome, ItemOutcome::Dropped(DropReason::UnsyncedUpdate));
        assert!(hooks.sent.borrow().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn partial_update_for_synced_roast_is_sent() {
        let dir = temp_dir("synced");
        let mut q = OutboxQueue::open(&dir).unwrap();
        let update = obj(json!({"roast_id": "r9", "label": "x"}));
        q.put(QueueItem { url: config::ROAST_URL.into(), data: update, verb: Verb::Post }).unwrap();
        let mut hooks = Fake::new(vec![Ok(ok_resp())], vec!["r9"]);
        let rep = process_next(&mut q, policy(), NOW, &mut hooks).unwrap().unwrap();
        assert_eq!(rep.outcome, ItemOutcome::Sent);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn offline_keeps_item_and_pauses_with_disconnect() {
        let dir = temp_dir("offline");
        let mut q = OutboxQueue::open(&dir).unwrap();
        q.put(QueueItem { url: config::ROAST_URL.into(), data: full_roast("r1"), verb: Verb::Post }).unwrap();
        let mut hooks = Fake::new(vec![Err(PlusError::Offline("refused".into()))], vec![]);
        let rep = process_next(&mut q, policy(), NOW, &mut hooks).unwrap().unwrap();
        assert_eq!(rep.outcome, ItemOutcome::Pending);
        assert_eq!(q.len(), 1, "the item stays queued");
        assert_eq!(hooks.disconnects.borrow().as_slice(), &[true]);
        assert_eq!(hooks.sleeps.borrow().as_slice(), &[Duration::from_secs(30)]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unauthorized_disconnects_keeping_queue_and_retries() {
        let dir = temp_dir("401");
        let mut q = OutboxQueue::open(&dir).unwrap();
        q.put(QueueItem { url: config::ROAST_URL.into(), data: full_roast("r1"), verb: Verb::Post }).unwrap();
        let mut hooks = Fake::new(vec![status(401), Ok(ok_resp())], vec![]);
        let rep = process_next(&mut q, policy(), NOW, &mut hooks).unwrap().unwrap();
        assert_eq!(rep.outcome, ItemOutcome::Sent);
        assert_eq!(rep.attempts, 2);
        assert_eq!(hooks.disconnects.borrow().as_slice(), &[false]);
        assert_eq!(hooks.sleeps.borrow().as_slice(), &[Duration::from_secs(30)]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn conflict_drops_without_retry() {
        let dir = temp_dir("409");
        let mut q = OutboxQueue::open(&dir).unwrap();
        q.put(QueueItem { url: config::ROAST_URL.into(), data: full_roast("r1"), verb: Verb::Post }).unwrap();
        let mut hooks = Fake::new(vec![status(409)], vec![]);
        let rep = process_next(&mut q, policy(), NOW, &mut hooks).unwrap().unwrap();
        assert_eq!(rep.outcome, ItemOutcome::Dropped(DropReason::Conflict));
        assert_eq!(rep.attempts, 1);
        assert!(hooks.sleeps.borrow().is_empty());
        assert!(q.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn server_error_retries_with_double_delay_then_fails_and_is_removed() {
        let dir = temp_dir("500");
        let mut q = OutboxQueue::open(&dir).unwrap();
        q.put(QueueItem { url: config::ROAST_URL.into(), data: full_roast("r1"), verb: Verb::Post }).unwrap();
        let mut hooks = Fake::new(vec![status(500), status(500), status(500)], vec![]);
        let rep = process_next(&mut q, policy(), NOW, &mut hooks).unwrap().unwrap();
        assert_eq!(rep.attempts, 3, "retries + 1 attempts");
        assert_eq!(rep.outcome, ItemOutcome::Failed(PlusError::Status { status: 500 }));
        assert!(q.is_empty(), "exhausted items leave the queue, as task_done does");
        // one pause after each failed attempt, the last one included, as in Python
        assert_eq!(hooks.sleeps.borrow().as_slice(), &[Duration::from_secs(60); 3]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rate_limit_is_retried_like_other_errors() {
        let dir = temp_dir("429");
        let mut q = OutboxQueue::open(&dir).unwrap();
        q.put(QueueItem { url: config::ROAST_URL.into(), data: full_roast("r1"), verb: Verb::Post }).unwrap();
        let mut hooks = Fake::new(vec![status(429), Ok(ok_resp())], vec![]);
        let rep = process_next(&mut q, policy(), NOW, &mut hooks).unwrap().unwrap();
        assert_eq!(rep.outcome, ItemOutcome::Sent);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn lock_schedule_is_sent_without_roast_checks() {
        let dir = temp_dir("lockpass");
        let mut q = OutboxQueue::open(&dir).unwrap();
        let day = NaiveDate::from_ymd_opt(2026, 3, 4).unwrap();
        send_lock_schedule(&mut q, QueueGate { readonly: false, running: true }, day).unwrap();
        let mut hooks = Fake::new(vec![Ok(Response { status: 204, content_type: String::new(), body: vec![] })], vec![]);
        let rep = process_next(&mut q, policy(), NOW, &mut hooks).unwrap().unwrap();
        assert_eq!(rep.outcome, ItemOutcome::Sent);
        assert!(rep.synced.is_none());
        assert!(rep.account.is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn modified_at_string_is_used_for_sync_registration() {
        let dir = temp_dir("syncreg");
        let mut q = OutboxQueue::open(&dir).unwrap();
        q.put(QueueItem { url: config::ROAST_URL.into(), data: full_roast("r1"), verb: Verb::Post }).unwrap();
        let mut hooks = Fake::new(vec![Ok(ok_resp())], vec![]);
        let rep = process_next(&mut q, policy(), NOW, &mut hooks).unwrap().unwrap();
        assert_eq!(rep.synced, Some(("r1".into(), NOW)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

}
