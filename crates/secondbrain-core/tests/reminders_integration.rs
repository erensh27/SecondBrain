use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Duration, Utc};
use secondbrain_core::app_paths::AppPaths;
use secondbrain_core::error::SecondBrainError;
use secondbrain_core::reminders::{default_due_soon_window, effective_due_at};
use secondbrain_core::store::{NewItem, Store};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "secondbrain-reminders-{label}-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn app_paths(&self) -> AppPaths {
        AppPaths::new(self.path.join("data")).unwrap()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn dt(rfc3339: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(rfc3339)
        .unwrap()
        .with_timezone(&Utc)
}

fn create_item(store: &Store, title: &str) -> String {
    store
        .create_item(NewItem {
            title: title.to_string(),
            body: String::new(),
            source_url: None,
            kind: "task".to_string(),
            category_id: None,
            category_confidence: None,
        })
        .unwrap()
        .id
}

#[test]
fn reminder_create_get_list_round_trip() {
    let tmp = TempDir::new("roundtrip");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let item_id = create_item(&store, "Renew passport");

    let r1 = store
        .create_reminder(&item_id, "2027-01-01T05:30:00+05:30")
        .unwrap();
    assert_eq!(r1.due_at, "2027-01-01T00:00:00Z");
    assert_eq!(effective_due_at(&r1), "2027-01-01T00:00:00Z");

    let r2 = store
        .create_reminder(&item_id, "2026-12-30T10:00:00Z")
        .unwrap();

    assert_eq!(store.get_reminder(&r1.id).unwrap(), r1);

    let list = store.list_reminders_for_item(&item_id).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].id, r2.id);
    assert_eq!(list[1].id, r1.id);
}

#[test]
fn list_due_soon_filters_window_and_dismissed() {
    let tmp = TempDir::new("due-soon");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let item_id = create_item(&store, "Upcoming task");
    let now = dt("2026-12-28T12:00:00Z");

    let soon = store
        .create_reminder(&item_id, "2026-12-29T12:00:00Z")
        .unwrap();
    let far = store
        .create_reminder(&item_id, "2027-01-10T12:00:00Z")
        .unwrap();
    let snoozed_in = store
        .create_reminder(&item_id, "2027-01-15T12:00:00Z")
        .unwrap();
    store
        .snooze_reminder(&snoozed_in.id, now, Duration::hours(12))
        .unwrap();

    let dismissed = store
        .create_reminder(&item_id, "2026-12-28T15:00:00Z")
        .unwrap();
    store.dismiss_reminder(&dismissed.id, now).unwrap();

    let due_soon = store.list_due_soon(now, default_due_soon_window()).unwrap();
    let ids: Vec<_> = due_soon.iter().map(|r| r.id.as_str()).collect();
    assert!(ids.contains(&soon.id.as_str()));
    assert!(ids.contains(&snoozed_in.id.as_str()));
    assert!(!ids.contains(&far.id.as_str()));
    assert!(!ids.contains(&dismissed.id.as_str()));
}

#[test]
fn list_due_to_fire_and_mark_fired() {
    let tmp = TempDir::new("fire");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let item_id = create_item(&store, "Pay rent");
    let now = dt("2026-12-28T12:00:00Z");

    let overdue = store
        .create_reminder(&item_id, "2026-12-28T11:00:00Z")
        .unwrap();
    let exact = store
        .create_reminder(&item_id, "2026-12-28T12:00:00Z")
        .unwrap();
    let _future = store
        .create_reminder(&item_id, "2026-12-28T13:00:00Z")
        .unwrap();

    let due = store.list_due_to_fire(now).unwrap();
    assert_eq!(due.len(), 2);
    assert_eq!(due[0].reminder_id, overdue.id);
    assert!(due[0].is_overdue);
    assert_eq!(due[0].item_title, "Pay rent");

    assert_eq!(due[1].reminder_id, exact.id);
    assert!(!due[1].is_overdue);

    store.mark_reminder_fired(&overdue.id, now).unwrap();
    let after = store.list_due_to_fire(now).unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].reminder_id, exact.id);
}

#[test]
fn snooze_clears_fired_and_refires_at_new_time() {
    let tmp = TempDir::new("snooze-refire");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let item_id = create_item(&store, "Check flight");
    let now = dt("2026-12-28T12:00:00Z");

    let rem = store
        .create_reminder(&item_id, "2026-12-28T12:00:00Z")
        .unwrap();
    let fired = store.mark_reminder_fired(&rem.id, now).unwrap();
    assert!(fired.fired_at.is_some());

    let snoozed = store
        .snooze_reminder(&rem.id, now, Duration::hours(2))
        .unwrap();
    assert!(snoozed.fired_at.is_none());
    assert_eq!(effective_due_at(&snoozed), "2026-12-28T14:00:00Z");

    assert!(store
        .list_due_to_fire(now + Duration::hours(1))
        .unwrap()
        .is_empty());
    let refired = store.list_due_to_fire(now + Duration::hours(2)).unwrap();
    assert_eq!(refired.len(), 1);
    assert_eq!(refired[0].reminder_id, rem.id);
}

#[test]
fn snooze_rejects_non_positive_duration() {
    let tmp = TempDir::new("snooze-bad");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let item_id = create_item(&store, "Task");
    let now = dt("2026-12-28T12:00:00Z");
    let rem = store
        .create_reminder(&item_id, "2026-12-28T12:00:00Z")
        .unwrap();

    assert!(store
        .snooze_reminder(&rem.id, now, Duration::zero())
        .is_err());
    assert!(store
        .snooze_reminder(&rem.id, now, Duration::minutes(-5))
        .is_err());
}

#[test]
fn dismiss_suppresses_due_soon_and_firing() {
    let tmp = TempDir::new("dismiss");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let item_id = create_item(&store, "Dismiss me");
    let now = dt("2026-12-28T12:00:00Z");

    let rem = store
        .create_reminder(&item_id, "2026-12-28T11:30:00Z")
        .unwrap();
    let dismissed = store.dismiss_reminder(&rem.id, now).unwrap();
    assert!(dismissed.dismissed_at.is_some());

    assert!(store
        .list_due_soon(now, default_due_soon_window())
        .unwrap()
        .is_empty());
    assert!(store.list_due_to_fire(now).unwrap().is_empty());
}

#[test]
fn delete_item_cascades_to_reminders() {
    let tmp = TempDir::new("cascade");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let item_id = create_item(&store, "Temporary");
    let rem = store
        .create_reminder(&item_id, "2026-12-29T12:00:00Z")
        .unwrap();

    store.delete_item(&item_id).unwrap();
    assert!(matches!(
        store.get_reminder(&rem.id).unwrap_err(),
        SecondBrainError::NotFound(_)
    ));
    assert!(store.list_reminders_for_item(&item_id).unwrap().is_empty());
}

#[test]
fn create_reminder_rejects_invalid_timestamp() {
    let tmp = TempDir::new("bad-ts");
    let store = Store::open(&tmp.app_paths()).unwrap();
    let item_id = create_item(&store, "Bad date");

    assert!(store.create_reminder(&item_id, "not-a-date").is_err());
    assert!(store.create_reminder(&item_id, "2026-13-45").is_err());
}
