use std::time::{Duration, Instant};

use hop_policy::MachineName;

pub const INJECTION_SHADOW: Duration = Duration::from_millis(2500);
pub const INJECTION_LEAD: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LocalPresence {
    last_real_input: Option<Instant>,
    last_injected: Option<Instant>,
}

impl LocalPresence {
    pub fn observed(self, input_at: Instant) -> LocalPresence {
        match self.explained_by_injection(input_at) {
            true => self,
            false => LocalPresence {
                last_real_input: later(self.last_real_input, Some(input_at)),
                ..self
            },
        }
    }

    pub fn injected(self, at: Instant) -> LocalPresence {
        LocalPresence {
            last_injected: later(self.last_injected, Some(at)),
            ..self
        }
    }

    pub fn last_real_input(self) -> Option<Instant> {
        self.last_real_input
    }

    fn explained_by_injection(self, input_at: Instant) -> bool {
        self.last_injected.is_some_and(|injected| {
            injected <= input_at + INJECTION_LEAD && input_at <= injected + INJECTION_SHADOW
        })
    }
}

fn later(a: Option<Instant>, b: Option<Instant>) -> Option<Instant> {
    a.max(b)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sighting {
    pub machine: MachineName,
    pub here: bool,
    pub last_input: Option<Instant>,
}

impl Sighting {
    pub fn age(&self, now: Instant) -> Option<Duration> {
        self.last_input
            .map(|input| now.saturating_duration_since(input))
    }
}

pub fn seat_of(sightings: &[Sighting]) -> Option<&Sighting> {
    sightings
        .iter()
        .filter(|sighting| sighting.last_input.is_some())
        .max_by_key(|sighting| (sighting.last_input, sighting.here))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use proptest::prelude::*;

    fn at(base: Instant, millis: u64) -> Instant {
        base + Duration::from_millis(millis)
    }

    #[test]
    fn real_input_moves_the_last_input_forward_and_never_back() {
        let base = Instant::now();
        let presence = LocalPresence::default()
            .observed(at(base, 5000))
            .observed(at(base, 1000));
        assert_eq!(presence.last_real_input(), Some(at(base, 5000)));
    }

    #[test]
    fn input_screen_hop_injected_is_not_real_input() {
        let base = Instant::now();
        let presence = LocalPresence::default()
            .observed(at(base, 1000))
            .injected(at(base, 10_000))
            .observed(at(base, 10_001))
            .observed(at(base, 12_000));
        assert_eq!(presence.last_real_input(), Some(at(base, 1000)));
    }

    #[test]
    fn input_well_after_the_last_injection_is_real_again() {
        let base = Instant::now();
        let presence = LocalPresence::default()
            .injected(at(base, 10_000))
            .observed(at(base, 20_000));
        assert_eq!(presence.last_real_input(), Some(at(base, 20_000)));
    }

    #[test]
    fn the_seat_is_the_machine_with_the_newest_real_input() {
        let base = Instant::now();
        let name = |text: &str| MachineName::parse(text).unwrap();
        let sightings = [
            Sighting {
                machine: name("sthdev"),
                here: true,
                last_input: Some(at(base, 1000)),
            },
            Sighting {
                machine: name("mac-mini"),
                here: false,
                last_input: Some(at(base, 3000)),
            },
            Sighting {
                machine: name("work-mac"),
                here: false,
                last_input: None,
            },
        ];
        assert_eq!(
            seat_of(&sightings).map(|seat| seat.machine.clone()),
            Some(name("mac-mini"))
        );
        assert_eq!(seat_of(&sightings[2..]), None);
    }

    proptest! {
        #[test]
        fn observing_in_any_order_gives_the_same_presence(
            inputs in proptest::collection::vec(0u64..100_000, 0..20),
            injected in proptest::option::of(0u64..100_000),
        ) {
            let base = Instant::now();
            let start = injected
                .into_iter()
                .fold(LocalPresence::default(), |presence, millis| presence.injected(at(base, millis)));
            let forward = inputs
                .iter()
                .fold(start, |presence, millis| presence.observed(at(base, *millis)));
            let backward = inputs
                .iter()
                .rev()
                .fold(start, |presence, millis| presence.observed(at(base, *millis)));
            prop_assert_eq!(forward, backward);
        }
    }
}
