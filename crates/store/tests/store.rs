#![allow(clippy::unwrap_used, clippy::expect_used)]

use hop_policy::MachineName;
use hop_store::{Received, Store, StoreError};
use hop_wakeup::{UnixMillis, WakeId, WakeText, Wakeup};
use proptest::prelude::*;

fn name(text: &str) -> MachineName {
    MachineName::parse(text).unwrap()
}

fn text(words: &str) -> WakeText {
    WakeText::parse(words).unwrap()
}

fn fresh() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("hop.db")).unwrap();
    (dir, store)
}

#[test]
fn a_queued_wakeup_survives_reopening_until_it_is_delivered() {
    let (dir, mut store) = fresh();
    let now = UnixMillis(1_000);
    let wakeup = store
        .enqueue(text("CAPTCHA"), &[name("mac-mini")], now)
        .unwrap();
    drop(store);
    let reopened = Store::open(&dir.path().join("hop.db")).unwrap();
    let due = reopened.due(now).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].wakeup, wakeup);
    let first = reopened
        .mark_delivered(wakeup.id, &name("mac-mini"), UnixMillis(2_000))
        .unwrap();
    let again = reopened
        .mark_delivered(wakeup.id, &name("mac-mini"), UnixMillis(3_000))
        .unwrap();
    assert_eq!(first, Some(now));
    assert_eq!(again, None);
    assert!(reopened.due(UnixMillis(99_999)).unwrap().is_empty());
}

#[test]
fn one_wakeup_to_two_machines_is_one_row_each_with_one_id() {
    let (_dir, mut store) = fresh();
    let wakeup = store
        .enqueue(
            text("hello"),
            &[name("mac-mini"), name("sthdev")],
            UnixMillis(5),
        )
        .unwrap();
    let due = store.due(UnixMillis(5)).unwrap();
    assert_eq!(due.len(), 2);
    assert!(due.iter().all(|pending| pending.wakeup.id == wakeup.id));
}

#[test]
fn a_deferred_wakeup_waits_for_its_next_attempt() {
    let (_dir, mut store) = fresh();
    let wakeup = store
        .enqueue(text("x"), &[name("mac-mini")], UnixMillis(0))
        .unwrap();
    store
        .defer(wakeup.id, &name("mac-mini"), UnixMillis(500))
        .unwrap();
    assert!(store.due(UnixMillis(499)).unwrap().is_empty());
    let due = store.due(UnixMillis(500)).unwrap();
    assert_eq!(due[0].attempts, 1);
}

#[test]
fn a_link_coming_up_makes_its_deferred_wakeups_due_at_once() {
    let (_dir, mut store) = fresh();
    let wakeup = store
        .enqueue(text("x"), &[name("mac-mini")], UnixMillis(0))
        .unwrap();
    store
        .enqueue(text("y"), &[name("sthdev")], UnixMillis(0))
        .unwrap();
    store
        .defer(wakeup.id, &name("mac-mini"), UnixMillis(60_000))
        .unwrap();
    store.make_due(&name("mac-mini"), UnixMillis(10)).unwrap();
    let due: std::collections::BTreeSet<String> = store
        .due(UnixMillis(10))
        .unwrap()
        .into_iter()
        .map(|p| p.recipient.to_string())
        .collect();
    assert_eq!(due, ["mac-mini".to_owned(), "sthdev".to_owned()].into());
}

#[test]
fn the_sixth_wakeup_in_a_burst_is_refused_and_not_stored() {
    let (_dir, mut store) = fresh();
    let now = UnixMillis(100_000);
    (0..5).for_each(|_| {
        store.enqueue(text("x"), &[name("mac-mini")], now).unwrap();
    });
    let refused = store
        .enqueue(text("x"), &[name("mac-mini")], now)
        .unwrap_err();
    assert!(matches!(refused, StoreError::RateLimited(_)));
    assert_eq!(store.undelivered().unwrap().len(), 5);
    assert!(
        store
            .enqueue(text("x"), &[name("mac-mini")], UnixMillis(110_000))
            .is_ok()
    );
}

#[test]
fn receiving_the_same_id_twice_is_a_duplicate_even_after_reopening() {
    let (dir, mut store) = fresh();
    let wakeup = Wakeup {
        id: WakeId::random(),
        text: text("CAPTCHA"),
        created_at: UnixMillis(1),
    };
    assert_eq!(
        store
            .receive(&name("work-mac"), &wakeup, UnixMillis(2))
            .unwrap(),
        Received::New
    );
    drop(store);
    let mut reopened = Store::open(&dir.path().join("hop.db")).unwrap();
    assert_eq!(
        reopened
            .receive(&name("work-mac"), &wakeup, UnixMillis(3))
            .unwrap(),
        Received::Duplicate
    );
    assert_eq!(reopened.inbox().unwrap().len(), 1);
}

#[test]
fn a_flooding_sender_is_told_to_wait() {
    let (_dir, mut store) = fresh();
    let now = UnixMillis(10);
    let outcomes: Vec<Received> = (0..6)
        .map(|_| {
            let wakeup = Wakeup {
                id: WakeId::random(),
                text: text("spam"),
                created_at: now,
            };
            store.receive(&name("work-mac"), &wakeup, now).unwrap()
        })
        .collect();
    assert!(
        outcomes[..5]
            .iter()
            .all(|outcome| *outcome == Received::New)
    );
    assert!(matches!(outcomes[5], Received::Busy(_)));
}

#[test]
fn shown_and_clicked_times_are_kept() {
    let (_dir, mut store) = fresh();
    let wakeup = Wakeup {
        id: WakeId::random(),
        text: text("CAPTCHA"),
        created_at: UnixMillis(1),
    };
    store
        .receive(&name("work-mac"), &wakeup, UnixMillis(2))
        .unwrap();
    assert_eq!(store.unshown().unwrap().len(), 1);
    store
        .mark_shown(wakeup.id, &name("work-mac"), UnixMillis(3))
        .unwrap();
    store
        .mark_clicked(wakeup.id, &name("work-mac"), UnixMillis(4))
        .unwrap();
    assert!(store.unshown().unwrap().is_empty());
    let entry = &store.inbox().unwrap()[0];
    assert_eq!(entry.shown_at, Some(UnixMillis(3)));
    assert_eq!(entry.clicked_at, Some(UnixMillis(4)));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]
    #[test]
    fn any_order_of_redeliveries_stores_each_wakeup_once(deliveries in proptest::collection::vec(0usize..4, 1..30)) {
        let (_dir, mut store) = fresh();
        let wakeups: Vec<Wakeup> = (0..4).map(|n| Wakeup { id: WakeId::random(), text: text(&format!("w{n}")), created_at: UnixMillis(1) }).collect();
        deliveries.iter().enumerate().for_each(|(step, index)| {
            store.receive(&name("mac-mini"), &wakeups[*index], UnixMillis(step as u64 * 20_000)).unwrap();
        });
        let distinct: std::collections::HashSet<usize> = deliveries.iter().copied().collect();
        prop_assert_eq!(store.inbox().unwrap().len(), distinct.len());
    }
}
