use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Pixels,
    Input,
    Clipboard,
    Files,
    Wakeup,
    Steer,
}

impl Channel {
    pub const ALL: [Channel; 6] = [
        Channel::Pixels,
        Channel::Input,
        Channel::Clipboard,
        Channel::Files,
        Channel::Wakeup,
        Channel::Steer,
    ];

    const fn bit(self) -> u8 {
        match self {
            Channel::Pixels => 1,
            Channel::Input => 1 << 1,
            Channel::Clipboard => 1 << 2,
            Channel::Files => 1 << 3,
            Channel::Wakeup => 1 << 4,
            Channel::Steer => 1 << 5,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Channel::Pixels => "pixels",
            Channel::Input => "input",
            Channel::Clipboard => "clipboard",
            Channel::Files => "files",
            Channel::Wakeup => "wakeup",
            Channel::Steer => "steer",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(from = "Vec<Channel>", into = "Vec<Channel>")]
pub struct ChannelSet(u8);

impl ChannelSet {
    pub const EMPTY: ChannelSet = ChannelSet(0);

    pub fn all() -> ChannelSet {
        ChannelSet::from_iter(Channel::ALL)
    }

    pub fn contains(self, channel: Channel) -> bool {
        self.0 & channel.bit() != 0
    }

    pub fn union(self, other: ChannelSet) -> ChannelSet {
        ChannelSet(self.0 | other.0)
    }

    pub fn intersection(self, other: ChannelSet) -> ChannelSet {
        ChannelSet(self.0 & other.0)
    }

    pub fn is_subset_of(self, other: ChannelSet) -> bool {
        self.intersection(other) == self
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn channels(self) -> impl Iterator<Item = Channel> {
        Channel::ALL
            .into_iter()
            .filter(move |channel| self.contains(*channel))
    }
}

impl FromIterator<Channel> for ChannelSet {
    fn from_iter<I: IntoIterator<Item = Channel>>(channels: I) -> Self {
        channels
            .into_iter()
            .fold(ChannelSet::EMPTY, |set, channel| {
                ChannelSet(set.0 | channel.bit())
            })
    }
}

impl From<Vec<Channel>> for ChannelSet {
    fn from(channels: Vec<Channel>) -> Self {
        channels.into_iter().collect()
    }
}

impl From<ChannelSet> for Vec<Channel> {
    fn from(set: ChannelSet) -> Self {
        set.channels().collect()
    }
}

impl std::fmt::Display for ChannelSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.channels().map(Channel::name).collect();
        write!(f, "[{}]", names.join(", "))
    }
}
