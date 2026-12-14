#![allow(clippy::unwrap_used, clippy::expect_used)]

use hop_wakeup::{
    Admitted, MAX_CHARS, MAX_LINES, RateLimit, UnixMillis, WakeId, WakeText, WakeTextError,
};
use proptest::prelude::*;

#[test]
fn the_captcha_message_is_accepted() {
    let text = WakeText::parse("Work Mac is waiting for you to solve a CAPTCHA").unwrap();
    assert_eq!(
        text.as_str(),
        "Work Mac is waiting for you to solve a CAPTCHA"
    );
}

#[test]
fn blank_text_is_refused() {
    assert_eq!(WakeText::parse("  \n "), Err(WakeTextError::Empty));
}

#[test]
fn bidi_overrides_and_carriage_returns_are_refused() {
    assert_eq!(
        WakeText::parse("a\u{202E}b"),
        Err(WakeTextError::NotPlainText(0x202E))
    );
    assert_eq!(
        WakeText::parse("a\rb"),
        Err(WakeTextError::NotPlainText(0x0D))
    );
    assert_eq!(
        WakeText::parse("a\tb"),
        Err(WakeTextError::NotPlainText(0x09))
    );
}

#[test]
fn a_receiver_refuses_an_oversized_wakeup_on_the_wire() {
    let json = format!(
        "{{\"id\":\"{}\",\"text\":\"{}\",\"created_at\":1}}",
        WakeId::random(),
        "x".repeat(MAX_CHARS + 1)
    );
    assert!(serde_json::from_str::<hop_wakeup::Wakeup>(&json).is_err());
}

#[test]
fn five_wakeups_fit_in_a_burst_and_the_sixth_waits() {
    let start = UnixMillis(1_000_000);
    let history: Vec<UnixMillis> = vec![start; 5];
    let refused = RateLimit::WAKEUP.check(&history, start).unwrap_err();
    assert_eq!(refused.retry_after_millis, 10_000);
    assert!(
        RateLimit::WAKEUP
            .check(&history, UnixMillis(start.0 + 10_000))
            .is_ok()
    );
    assert!(RateLimit::WAKEUP.check(&history[..4], start).is_ok());
}

#[test]
fn admitting_is_refused_by_the_limit() {
    let now = UnixMillis(50_000);
    let text = WakeText::parse("hi").unwrap();
    assert!(Admitted::admit(text.clone(), &[now; 5], now).is_err());
    let admitted = Admitted::admit(text, &[], now).unwrap();
    assert_eq!(admitted.wakeup().created_at, now);
}

fn plain_char() -> impl Strategy<Value = char> {
    any::<char>().prop_filter("plain", |c| WakeText::parse(&c.to_string()).is_ok())
}

fn any_text_char() -> impl Strategy<Value = char> {
    prop_oneof![plain_char(), Just('\n'), any::<char>()]
}

proptest! {
    #[test]
    fn accepted_text_always_obeys_every_limit(chars in proptest::collection::vec(any_text_char(), 0..1200)) {
        let text: String = chars.into_iter().collect();
        if let Ok(accepted) = WakeText::parse(&text) {
            prop_assert!(accepted.as_str().chars().count() <= MAX_CHARS);
            prop_assert!(accepted.as_str().split('\n').count() <= MAX_LINES);
            prop_assert!(accepted.as_str().chars().all(|c| c == '\n' || !c.is_control()));
            prop_assert!(!accepted.as_str().trim().is_empty());
            prop_assert_eq!(accepted.as_str(), text.as_str());
        }
    }

    #[test]
    fn short_plain_text_is_never_refused(chars in proptest::collection::vec(plain_char(), 1..MAX_CHARS)) {
        let text: String = chars.into_iter().collect();
        prop_assume!(!text.trim().is_empty());
        prop_assert!(WakeText::parse(&text).is_ok());
    }

    #[test]
    fn more_than_eight_lines_is_refused(extra in 0usize..20) {
        let text = vec!["line"; MAX_LINES + 1 + extra].join("\n");
        prop_assert_eq!(WakeText::parse(&text), Err(WakeTextError::TooManyLines(MAX_LINES + 1 + extra)));
    }

    #[test]
    fn wire_round_trip_keeps_the_text(chars in proptest::collection::vec(plain_char(), 1..200)) {
        let text: String = chars.into_iter().collect();
        prop_assume!(!text.trim().is_empty());
        let wakeup = hop_wakeup::Wakeup { id: WakeId::random(), text: WakeText::parse(&text).unwrap(), created_at: UnixMillis(7) };
        let back: hop_wakeup::Wakeup = serde_json::from_str(&serde_json::to_string(&wakeup).unwrap()).unwrap();
        prop_assert_eq!(back, wakeup);
    }

    #[test]
    fn no_window_of_the_limit_admits_more_than_a_burst(gaps in proptest::collection::vec(0u64..15_000, 1..60)) {
        let attempts = gaps.iter().fold(Vec::<UnixMillis>::new(), |attempts, gap| {
            let last = attempts.last().map_or(0, |at| at.0);
            attempts.into_iter().chain(std::iter::once(UnixMillis(last + gap))).collect()
        });
        let admitted = attempts.iter().fold(Vec::<UnixMillis>::new(), |admitted, now| {
            match RateLimit::WAKEUP.check(&admitted, *now) {
                Ok(()) => admitted.into_iter().chain(std::iter::once(*now)).collect(),
                Err(_) => admitted,
            }
        });
        let limit = RateLimit::WAKEUP;
        let span = limit.interval_millis * u64::from(limit.burst);
        let most_within = |length: u64| admitted.iter().map(|start| admitted.iter().filter(|at| (start.0..start.0 + length).contains(&at.0)).count()).max().unwrap_or(0);
        prop_assert!(most_within(limit.interval_millis) <= limit.burst as usize);
        prop_assert!(most_within(span) < 2 * limit.burst as usize);
    }

    #[test]
    fn wake_ids_round_trip(_seed in any::<u8>()) {
        let id = WakeId::random();
        prop_assert_eq!(WakeId::parse(&id.to_string()), Some(id));
    }
}
