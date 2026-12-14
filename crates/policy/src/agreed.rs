use serde::{Deserialize, Serialize};

use crate::channel::{Channel, ChannelSet};
use crate::policy::Grant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub send: ChannelSet,
    pub receive: ChannelSet,
}

impl From<Grant> for Offer {
    fn from(grant: Grant) -> Self {
        Offer {
            send: grant.send,
            receive: grant.receive,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Agreed {
    outbound: ChannelSet,
    inbound: ChannelSet,
}

impl Agreed {
    pub fn negotiate(local: Grant, remote: Offer) -> Agreed {
        Agreed {
            outbound: local.send.intersection(remote.receive),
            inbound: local.receive.intersection(remote.send),
        }
    }

    pub fn outbound(self) -> ChannelSet {
        self.outbound
    }

    pub fn inbound(self) -> ChannelSet {
        self.inbound
    }

    pub fn may_send(self, channel: Channel) -> bool {
        self.outbound.contains(channel)
    }

    pub fn may_receive(self, channel: Channel) -> bool {
        self.inbound.contains(channel)
    }

    pub fn lets_this_side_view_and_drive(self) -> bool {
        self.may_receive(Channel::Pixels) && self.may_send(Channel::Input)
    }

    pub fn is_nothing(self) -> bool {
        self.outbound.is_empty() && self.inbound.is_empty()
    }
}
