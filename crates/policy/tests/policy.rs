#![allow(clippy::unwrap_used, clippy::expect_used)]

use hop_policy::{
    Agreed, Channel, ChannelSet, Grant, MachineKey, MachineName, Offer, Policy, PolicyError,
};
use proptest::prelude::*;

const MAC_MINI_KEY: &str = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE";
const WORK_MAC_KEY: &str = "AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI";
const STHDEV_KEY: &str = "AwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwM";

fn name(text: &str) -> MachineName {
    MachineName::parse(text).unwrap()
}

fn set(channels: &[Channel]) -> ChannelSet {
    channels.iter().copied().collect()
}

fn sthdev_policy() -> Policy {
    Policy::parse(&format!(
        "machines:
  mac-mini: {MAC_MINI_KEY}
  work-mac: {WORK_MAC_KEY}
reach:
  mac-mini: [\"mac-mini.local:49380\", \"[fe80::1]:49380\"]
allow:
  - with: [mac-mini]
    channels: [pixels, input, clipboard, files, wakeup]
  - with: [work-mac]
    receive: [pixels, wakeup]
    send: [input]
"
    ))
    .unwrap()
}

fn work_mac_policy() -> Policy {
    Policy::parse(&format!(
        "machines:
  mac-mini: {MAC_MINI_KEY}
  sthdev: {STHDEV_KEY}
allow:
  - with: [mac-mini, sthdev]
    send: [pixels, wakeup]
    receive: [input]
"
    ))
    .unwrap()
}

#[test]
fn a_machine_with_no_rule_gets_nothing() {
    let policy = Policy::parse(&format!("machines:\n  mac-mini: {MAC_MINI_KEY}\n")).unwrap();
    assert_eq!(policy.grant_for(&name("mac-mini")), Grant::NONE);
}

#[test]
fn an_empty_file_denies_everyone() {
    let policy = Policy::parse("").unwrap();
    assert_eq!(policy.grant_for(&name("anyone")), Grant::NONE);
    assert!(
        policy
            .machine_with_key(&MachineKey::parse(MAC_MINI_KEY).unwrap())
            .is_none()
    );
}

#[test]
fn work_mac_and_sthdev_agree_on_pixels_input_and_wakeup_only() {
    let sthdev_side = Agreed::negotiate(
        sthdev_policy().grant_for(&name("work-mac")),
        Offer::from(work_mac_policy().grant_for(&name("sthdev"))),
    );
    assert_eq!(
        sthdev_side.inbound(),
        set(&[Channel::Pixels, Channel::Wakeup])
    );
    assert_eq!(sthdev_side.outbound(), set(&[Channel::Input]));
}

#[test]
fn a_wider_home_policy_cannot_open_clipboard_from_the_work_mac() {
    let widened = Policy::parse(&format!(
        "machines:\n  work-mac: {WORK_MAC_KEY}\nallow:\n  - with: [work-mac]\n    channels: [pixels, input, clipboard, files, wakeup]\n"
    ))
    .unwrap();
    let agreed = Agreed::negotiate(
        widened.grant_for(&name("work-mac")),
        Offer::from(work_mac_policy().grant_for(&name("sthdev"))),
    );
    assert!(!agreed.may_receive(Channel::Clipboard));
    assert!(!agreed.may_send(Channel::Clipboard));
    assert!(!agreed.may_receive(Channel::Files));
}

#[test]
fn rules_for_the_same_machine_add_up() {
    let policy = Policy::parse(&format!(
        "machines:\n  mac-mini: {MAC_MINI_KEY}\nallow:\n  - with: [mac-mini]\n    send: [wakeup]\n  - with: [mac-mini]\n    receive: [pixels]\n"
    ))
    .unwrap();
    let grant = policy.grant_for(&name("mac-mini"));
    assert_eq!(grant.send, set(&[Channel::Wakeup]));
    assert_eq!(grant.receive, set(&[Channel::Pixels]));
}

#[test]
fn a_rule_for_an_unlisted_machine_is_refused() {
    let error =
        Policy::parse("allow:\n  - with: [stranger]\n    channels: [pixels]\n").unwrap_err();
    assert!(
        matches!(error, PolicyError::UnknownMachine(machine) if machine.as_str() == "stranger")
    );
}

#[test]
fn an_unknown_channel_is_refused() {
    let error = Policy::parse(&format!(
        "machines:\n  mac-mini: {MAC_MINI_KEY}\nallow:\n  - with: [mac-mini]\n    channels: [audio]\n"
    ))
    .unwrap_err();
    assert!(matches!(error, PolicyError::Syntax(_)));
}

#[test]
fn two_machines_cannot_share_a_key() {
    let error = Policy::parse(&format!(
        "machines:\n  a: {MAC_MINI_KEY}\n  b: {MAC_MINI_KEY}\n"
    ))
    .unwrap_err();
    assert!(matches!(error, PolicyError::SharedKey(_, _)));
}

#[test]
fn keys_find_their_machine_and_reach_addresses_parse() {
    let policy = sthdev_policy();
    let key = MachineKey::parse(WORK_MAC_KEY).unwrap();
    assert_eq!(policy.machine_with_key(&key), Some(&name("work-mac")));
    let reach: Vec<String> = policy
        .reach_of(&name("mac-mini"))
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(reach, vec!["mac-mini.local:49380", "[fe80::1]:49380"]);
}

#[test]
fn bad_names_and_keys_are_refused() {
    assert!(MachineName::parse("Mac Mini").is_err());
    assert!(MachineName::parse("").is_err());
    assert!(MachineName::parse("9lives").is_err());
    assert!(MachineKey::parse("short").is_err());
}

fn channel_set() -> impl Strategy<Value = ChannelSet> {
    proptest::sample::subsequence(Channel::ALL.to_vec(), 0..=Channel::ALL.len())
        .prop_map(|channels| channels.into_iter().collect())
}

fn grant() -> impl Strategy<Value = Grant> {
    (channel_set(), channel_set()).prop_map(|(send, receive)| Grant { send, receive })
}

proptest! {
    #[test]
    fn both_ends_see_the_same_agreement_mirrored(a in grant(), b in grant()) {
        let a_side = Agreed::negotiate(a, Offer::from(b));
        let b_side = Agreed::negotiate(b, Offer::from(a));
        prop_assert_eq!(a_side.outbound(), b_side.inbound());
        prop_assert_eq!(a_side.inbound(), b_side.outbound());
    }

    #[test]
    fn an_agreement_never_exceeds_either_policy(a in grant(), b in grant()) {
        let agreed = Agreed::negotiate(a, Offer::from(b));
        prop_assert!(agreed.outbound().is_subset_of(a.send));
        prop_assert!(agreed.outbound().is_subset_of(b.receive));
        prop_assert!(agreed.inbound().is_subset_of(a.receive));
        prop_assert!(agreed.inbound().is_subset_of(b.send));
    }

    #[test]
    fn denying_everything_on_one_side_opens_nothing(a in grant()) {
        prop_assert!(Agreed::negotiate(a, Offer::from(Grant::NONE)).is_nothing());
        prop_assert!(Agreed::negotiate(Grant::NONE, Offer::from(a)).is_nothing());
    }

    #[test]
    fn grants_form_a_monoid(a in grant(), b in grant(), c in grant()) {
        prop_assert_eq!(a.combine(b).combine(c), a.combine(b.combine(c)));
        prop_assert_eq!(a.combine(Grant::NONE), a);
        prop_assert_eq!(Grant::NONE.combine(a), a);
        prop_assert_eq!(a.combine(b), b.combine(a));
    }

    #[test]
    fn channel_sets_round_trip_through_yaml(channels in channel_set()) {
        let text = serde_norway::to_string(&channels).unwrap();
        let back: ChannelSet = serde_norway::from_str(&text).unwrap();
        prop_assert_eq!(back, channels);
    }

    #[test]
    fn keys_round_trip_through_text(bytes in proptest::array::uniform32(any::<u8>())) {
        let key = MachineKey::from_bytes(bytes);
        prop_assert_eq!(MachineKey::parse(&key.encode()).unwrap(), key);
    }
}

#[test]
fn a_machine_asks_its_own_grant_before_showing_or_watching_a_screen() {
    let sthdev = sthdev_policy();
    assert!(sthdev.may_receive_from(&name("work-mac"), Channel::Pixels));
    assert!(!sthdev.may_receive_from(&name("work-mac"), Channel::Input));
    assert!(!sthdev.may_receive_from(&name("stranger"), Channel::Pixels));
    assert!(sthdev.sends_to_anyone(Channel::Pixels));
    let work = work_mac_policy();
    assert!(!work.may_receive_from(&name("mac-mini"), Channel::Pixels));
    assert!(work.sends_to_anyone(Channel::Pixels));
    assert!(!work.sends_to_anyone(Channel::Clipboard));
    assert!(!Policy::default().sends_to_anyone(Channel::Pixels));
}

#[test]
fn steer_opens_only_where_both_home_policies_grant_it_and_never_to_the_work_mac() {
    let home = |peer: &str, peer_key: &str| {
        Policy::parse(&format!(
            "machines:\n  {peer}: {peer_key}\n  work-mac: {WORK_MAC_KEY}\nallow:\n  - with: [{peer}]\n    channels: [pixels, input, wakeup, steer]\n  - with: [work-mac]\n    receive: [pixels, wakeup]\n    send: [input]\n"
        ))
        .unwrap()
    };
    let mac_mini = home("sthdev", STHDEV_KEY);
    let sthdev = home("mac-mini", MAC_MINI_KEY);
    let home_pair = Agreed::negotiate(
        mac_mini.grant_for(&name("sthdev")),
        Offer::from(sthdev.grant_for(&name("mac-mini"))),
    );
    assert!(home_pair.may_send(Channel::Steer));
    assert!(home_pair.may_receive(Channel::Steer));
    assert!(home_pair.lets_this_side_view_and_drive());
    let widened_work_mac = Policy::parse(&format!(
        "machines:\n  sthdev: {STHDEV_KEY}\nallow:\n  - with: [sthdev]\n    channels: [pixels, input, wakeup, steer]\n"
    ))
    .unwrap();
    let work_to_sthdev = Agreed::negotiate(
        widened_work_mac.grant_for(&name("sthdev")),
        Offer::from(sthdev.grant_for(&name("work-mac"))),
    );
    assert!(!work_to_sthdev.may_send(Channel::Steer));
    assert!(!work_to_sthdev.lets_this_side_view_and_drive());
}

#[test]
fn viewing_and_driving_needs_pixels_in_and_input_out() {
    let grant = |send: &[Channel], receive: &[Channel]| Grant {
        send: set(send),
        receive: set(receive),
    };
    let both = Agreed::negotiate(
        grant(&[Channel::Input], &[Channel::Pixels]),
        Offer::from(grant(&[Channel::Pixels], &[Channel::Input])),
    );
    let pixels_only = Agreed::negotiate(
        grant(&[], &[Channel::Pixels]),
        Offer::from(grant(&[Channel::Pixels], &[Channel::Input])),
    );
    assert!(both.lets_this_side_view_and_drive());
    assert!(!pixels_only.lets_this_side_view_and_drive());
}
