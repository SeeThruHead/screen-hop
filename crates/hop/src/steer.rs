use std::time::{Duration, Instant};

use hop_policy::{Agreed, Channel, MachineName};
use hop_proto::{Message, Steer, SteerAction, SteerDone, SteerOutcome};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};

use crate::context::Shared;
use crate::metrics::Event;
use crate::paths::Paths;
use crate::presence::Sighting;
use crate::seat;
use crate::view::{self, BackOutcome, ViewReason, ViewRequest, unix_micros};

const PEER_ANSWER_TIMEOUT: Duration = Duration::from_secs(7);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HopOutcome {
    Shown,
    WentBack,
    AlreadyThere,
    NothingToGoBackTo,
    WouldHop,
    Refused,
    Failed,
    NoSeat,
}

impl HopOutcome {
    pub fn exit_code(self) -> u8 {
        match self {
            HopOutcome::Shown
            | HopOutcome::WentBack
            | HopOutcome::AlreadyThere
            | HopOutcome::NothingToGoBackTo
            | HopOutcome::WouldHop => 0,
            HopOutcome::Failed => 1,
            HopOutcome::Refused => 2,
            HopOutcome::NoSeat => 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HopReport {
    pub outcome: HopOutcome,
    pub seat: Option<String>,
    pub machine: Option<String>,
    pub message: String,
    pub micros: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hop {
    To(MachineName),
    Back,
}

impl Hop {
    pub(crate) fn action(&self) -> SteerAction {
        match self {
            Hop::To(machine) => SteerAction::To {
                machine: machine.clone(),
            },
            Hop::Back => SteerAction::Back,
        }
    }
}

fn hop_of(action: &SteerAction) -> Hop {
    match action {
        SteerAction::To { machine } => Hop::To(machine.clone()),
        SteerAction::Back => Hop::Back,
    }
}

pub(crate) fn action_name(action: &SteerAction) -> &'static str {
    match action {
        SteerAction::To { .. } => "to",
        SteerAction::Back => "back",
    }
}

pub(crate) fn target(action: &SteerAction) -> Option<String> {
    match action {
        SteerAction::To { machine } => Some(machine.to_string()),
        SteerAction::Back => None,
    }
}

fn micros_since(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX)
}

pub async fn hop(context: &Shared, hop: Hop, dry_run: bool) -> HopReport {
    let started = Instant::now();
    let seat = seat::current(context);
    let action = hop.action();
    let (outcome, message) = decide(context, seat.as_ref(), &action, dry_run).await;
    let report = HopReport {
        outcome,
        seat: seat.map(|seat| seat.machine.to_string()),
        machine: target(&action),
        message,
        micros: micros_since(started),
    };
    context.metrics.emit(Event::HopAsked {
        action: action_name(&action).to_owned(),
        machine: report.machine.clone(),
        seat: report.seat.clone(),
        outcome: report.outcome,
        dry_run,
        micros: report.micros,
    });
    report
}

async fn decide(
    context: &Shared,
    seat: Option<&Sighting>,
    action: &SteerAction,
    dry_run: bool,
) -> (HopOutcome, String) {
    let Some(seat) = seat else {
        return (
            HopOutcome::NoSeat,
            "no machine has reported real input yet, so it is not known which screen you are at"
                .to_owned(),
        );
    };
    if let SteerAction::To { machine } = action
        && *machine == seat.machine
    {
        return (
            HopOutcome::AlreadyThere,
            format!("you are at {machine} already; nothing to do"),
        );
    }
    match seat.here {
        true => on_this_seat(context, action, dry_run).await,
        false => on_remote_seat(context, &seat.machine, action, dry_run).await,
    }
}

async fn on_this_seat(
    context: &Shared,
    action: &SteerAction,
    dry_run: bool,
) -> (HopOutcome, String) {
    let me = context.me.name.clone();
    match dry_run {
        true => match permitted(context, action) {
            Ok(()) => (
                HopOutcome::WouldHop,
                format!("dry run: would {} on {me}", describe(action)),
            ),
            Err(reason) => (HopOutcome::Refused, reason),
        },
        false => explained(&me, action, at_seat(context, "here", action).await),
    }
}

async fn on_remote_seat(
    context: &Shared,
    seat: &MachineName,
    action: &SteerAction,
    dry_run: bool,
) -> (HopOutcome, String) {
    let me = &context.me.name;
    let Some(link) = context.link_to(seat) else {
        return (
            HopOutcome::Refused,
            format!("you are at {seat}, but {me} has no link to it right now"),
        );
    };
    let Some(sender) = link.steer else {
        return (
            HopOutcome::Refused,
            format!(
                "you are at {seat}, but the policies of {me} and {seat} do not agree steer from {me} to {seat}"
            ),
        );
    };
    match dry_run {
        true => (
            HopOutcome::WouldHop,
            format!("dry run: would ask {seat} to {}", describe(action)),
        ),
        false => explained(
            seat,
            action,
            sender.ask(context, seat, action.clone()).await,
        ),
    }
}

fn describe(action: &SteerAction) -> String {
    match action {
        SteerAction::To { machine } => format!("show {machine}"),
        SteerAction::Back => "go back".to_owned(),
    }
}

fn explained(
    seat: &MachineName,
    action: &SteerAction,
    outcome: SteerOutcome,
) -> (HopOutcome, String) {
    match (outcome, action) {
        (SteerOutcome::Shown, SteerAction::To { machine }) => {
            (HopOutcome::Shown, format!("showing {machine} on {seat}"))
        }
        (SteerOutcome::Shown, SteerAction::Back) | (SteerOutcome::WentBack, _) => (
            HopOutcome::WentBack,
            format!("{seat} went back to what was in front before"),
        ),
        (SteerOutcome::NothingToGoBackTo, _) => (
            HopOutcome::NothingToGoBackTo,
            format!("{seat} is not showing another screen; nothing to go back to"),
        ),
        (SteerOutcome::Refused { reason }, _) => (HopOutcome::Refused, reason),
        (SteerOutcome::Failed { reason }, _) => (HopOutcome::Failed, reason),
    }
}

fn permitted(context: &Shared, action: &SteerAction) -> Result<(), String> {
    let me = &context.me.name;
    let SteerAction::To { machine } = action else {
        return Ok(());
    };
    if machine == me {
        return Err(format!(
            "{machine} is this machine; there is no screen to hop to"
        ));
    }
    let Some(link) = context.link_to(machine) else {
        return Err(format!("{me} has no link to {machine} right now"));
    };
    match link.agreed.lets_this_side_view_and_drive() {
        true => Ok(()),
        false => Err(format!(
            "the policies of {me} and {machine} do not let {me} receive pixels from and send input to {machine}"
        )),
    }
}

async fn at_seat(context: &Shared, from: &str, action: &SteerAction) -> SteerOutcome {
    let started = Instant::now();
    let outcome = match permitted(context, action) {
        Err(reason) => SteerOutcome::Refused { reason },
        Ok(()) => context.viewer.perform(context, hop_of(action)).await,
    };
    context.metrics.emit(Event::SteerDone {
        from: from.to_owned(),
        action: action_name(action).to_owned(),
        machine: target(action),
        outcome: outcome_name(&outcome).to_owned(),
        micros: micros_since(started),
    });
    outcome
}

fn outcome_name(outcome: &SteerOutcome) -> &'static str {
    match outcome {
        SteerOutcome::Shown => "shown",
        SteerOutcome::WentBack => "went_back",
        SteerOutcome::NothingToGoBackTo => "nothing_to_go_back_to",
        SteerOutcome::Refused { .. } => "refused",
        SteerOutcome::Failed { .. } => "failed",
    }
}

#[derive(Debug, Clone)]
pub enum ViewerBackend {
    Launcher(Paths),
    App,
}

impl ViewerBackend {
    async fn perform(&self, context: &Shared, hop: Hop) -> SteerOutcome {
        match (self, hop) {
            (ViewerBackend::Launcher(paths), Hop::To(machine)) => {
                let request = ViewRequest {
                    peer: machine.to_string(),
                    requested_at_micros: unix_micros(),
                    reason: ViewReason::Command,
                };
                match view::show(paths, &request).await {
                    Ok(()) => SteerOutcome::Shown,
                    Err(error) => SteerOutcome::Failed {
                        reason: error.to_string(),
                    },
                }
            }
            (ViewerBackend::Launcher(paths), Hop::Back) => match view::back(paths).await {
                Ok(BackOutcome::WentBack) => SteerOutcome::WentBack,
                Ok(BackOutcome::NothingToGoBackTo) | Err(_) => SteerOutcome::NothingToGoBackTo,
            },
            (ViewerBackend::App, hop) => context.app.hand_over(&context.me.name, hop).await,
        }
    }
}

#[derive(Clone)]
pub struct SteerSender(mpsc::Sender<Message>);

impl SteerSender {
    pub fn open(agreed: Agreed, outgoing: &mpsc::Sender<Message>) -> Option<SteerSender> {
        agreed
            .may_send(Channel::Steer)
            .then(|| SteerSender(outgoing.clone()))
    }

    async fn ask(&self, context: &Shared, seat: &MachineName, action: SteerAction) -> SteerOutcome {
        let id = context.next_steer_id();
        let (answer, answered) = oneshot::channel();
        context.steer_asked(seat, id, answer);
        let sent = self
            .0
            .send(Message::Steer(Steer { id, action }))
            .await
            .is_ok();
        let outcome = match sent {
            false => Err(format!(
                "the link to {seat} closed before the request went out"
            )),
            true => tokio::time::timeout(PEER_ANSWER_TIMEOUT, answered)
                .await
                .map_err(|_| {
                    format!(
                        "{seat} did not answer in {} s",
                        PEER_ANSWER_TIMEOUT.as_secs()
                    )
                })
                .and_then(|answer| {
                    answer.map_err(|_| format!("the link to {seat} closed before it answered"))
                }),
        };
        context.steer_forgotten(seat, id);
        outcome.unwrap_or_else(|reason| SteerOutcome::Failed { reason })
    }
}

pub struct SteerInbox {
    context: Shared,
    peer: MachineName,
    outgoing: mpsc::Sender<Message>,
}

impl SteerInbox {
    pub fn open(
        context: &Shared,
        peer: &MachineName,
        agreed: Agreed,
        outgoing: &mpsc::Sender<Message>,
    ) -> Option<SteerInbox> {
        agreed.may_receive(Channel::Steer).then(|| SteerInbox {
            context: context.clone(),
            peer: peer.clone(),
            outgoing: outgoing.clone(),
        })
    }

    pub fn receive(&self, steer: Steer) {
        let context = self.context.clone();
        let peer = self.peer.clone();
        let outgoing = self.outgoing.clone();
        tokio::spawn(async move {
            let outcome = at_seat(&context, peer.as_str(), &steer.action).await;
            let _ = outgoing
                .send(Message::SteerDone(SteerDone {
                    id: steer.id,
                    outcome,
                }))
                .await;
        });
    }
}

pub struct SteerReplies {
    context: Shared,
    peer: MachineName,
    link_id: u64,
}

impl SteerReplies {
    pub fn open(
        context: &Shared,
        peer: &MachineName,
        agreed: Agreed,
        link_id: u64,
    ) -> Option<SteerReplies> {
        agreed.may_send(Channel::Steer).then(|| SteerReplies {
            context: context.clone(),
            peer: peer.clone(),
            link_id,
        })
    }

    pub fn presence(&self, presence: hop_proto::Presence) {
        seat::heard_presence(&self.context, &self.peer, self.link_id, presence);
    }

    pub fn done(&self, done: SteerDone) {
        self.context
            .steer_answered(&self.peer, done.id, done.outcome);
    }
}
