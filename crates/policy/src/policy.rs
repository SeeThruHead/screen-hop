use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::channel::{Channel, ChannelSet};
use crate::machine::{MachineKey, MachineName};

#[derive(Debug, thiserror::Error)]
pub enum PolicyError {
    #[error("policy file is not valid: {0}")]
    Syntax(String),
    #[error("allow rule names {0}, which is not listed under machines")]
    UnknownMachine(MachineName),
    #[error("machines {0} and {1} have the same key; each key belongs to one machine")]
    SharedKey(MachineName, MachineName),
    #[error("reach address {0:?} for {1} must be host:port")]
    BadAddress(String, MachineName),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Grant {
    pub send: ChannelSet,
    pub receive: ChannelSet,
}

impl Grant {
    pub const NONE: Grant = Grant {
        send: ChannelSet::EMPTY,
        receive: ChannelSet::EMPTY,
    };

    pub fn is_nothing(self) -> bool {
        self == Grant::NONE
    }

    pub fn combine(self, other: Grant) -> Grant {
        Grant {
            send: self.send.union(other.send),
            receive: self.receive.union(other.receive),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(into = "String")]
pub struct ReachAddress {
    host: String,
    port: u16,
}

impl ReachAddress {
    pub fn parse(text: &str) -> Option<ReachAddress> {
        let (host, port) = text.rsplit_once(':')?;
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let port = port.parse::<u16>().ok()?;
        (!host.is_empty()).then(|| ReachAddress {
            host: host.to_owned(),
            port,
        })
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

impl From<ReachAddress> for String {
    fn from(address: ReachAddress) -> Self {
        address.to_string()
    }
}

impl std::fmt::Display for ReachAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.host.contains(':') {
            true => write!(f, "[{}]:{}", self.host, self.port),
            false => write!(f, "{}:{}", self.host, self.port),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicyFile {
    #[serde(default)]
    machines: BTreeMap<MachineName, MachineKey>,
    #[serde(default)]
    reach: BTreeMap<MachineName, Vec<String>>,
    #[serde(default)]
    allow: Vec<Rule>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    with: Vec<MachineName>,
    #[serde(default)]
    channels: ChannelSet,
    #[serde(default)]
    send: ChannelSet,
    #[serde(default)]
    receive: ChannelSet,
}

impl Rule {
    fn grant(&self) -> Grant {
        Grant {
            send: self.channels.union(self.send),
            receive: self.channels.union(self.receive),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Policy {
    machines: BTreeMap<MachineName, MachineKey>,
    reach: BTreeMap<MachineName, Vec<ReachAddress>>,
    grants: BTreeMap<MachineName, Grant>,
}

impl Policy {
    pub fn parse(text: &str) -> Result<Policy, PolicyError> {
        let file: PolicyFile = match text.trim().is_empty() {
            true => PolicyFile {
                machines: BTreeMap::new(),
                reach: BTreeMap::new(),
                allow: Vec::new(),
            },
            false => {
                serde_norway::from_str(text).map_err(|e| PolicyError::Syntax(e.to_string()))?
            }
        };
        Policy::from_file(file)
    }

    fn from_file(file: PolicyFile) -> Result<Policy, PolicyError> {
        check_keys_are_unique(&file.machines)?;
        let grants = fold_grants(&file.allow, &file.machines)?;
        let reach = parse_reach(file.reach, &file.machines)?;
        Ok(Policy {
            machines: file.machines,
            reach,
            grants,
        })
    }

    pub fn grant_for(&self, machine: &MachineName) -> Grant {
        self.grants.get(machine).copied().unwrap_or(Grant::NONE)
    }

    pub fn machine_with_key(&self, key: &MachineKey) -> Option<&MachineName> {
        self.machines
            .iter()
            .find(|(_, known)| *known == key)
            .map(|(name, _)| name)
    }

    pub fn key_of(&self, machine: &MachineName) -> Option<&MachineKey> {
        self.machines.get(machine)
    }

    pub fn machines(&self) -> impl Iterator<Item = (&MachineName, &MachineKey)> {
        self.machines.iter()
    }

    pub fn reach_of(&self, machine: &MachineName) -> &[ReachAddress] {
        self.reach.get(machine).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn may_receive_from(&self, machine: &MachineName, channel: Channel) -> bool {
        self.grant_for(machine).receive.contains(channel)
    }

    pub fn sends_to_anyone(&self, channel: Channel) -> bool {
        self.grants
            .values()
            .any(|grant| grant.send.contains(channel))
    }
}

fn check_keys_are_unique(machines: &BTreeMap<MachineName, MachineKey>) -> Result<(), PolicyError> {
    let by_key: BTreeMap<&MachineKey, &MachineName> =
        machines.iter().map(|(name, key)| (key, name)).collect();
    match by_key.len() == machines.len() {
        true => Ok(()),
        false => Err(first_shared_key(machines)),
    }
}

fn first_shared_key(machines: &BTreeMap<MachineName, MachineKey>) -> PolicyError {
    let entries: Vec<(&MachineName, &MachineKey)> = machines.iter().collect();
    entries
        .iter()
        .enumerate()
        .find_map(|(index, (name, key))| {
            entries[index + 1..]
                .iter()
                .find(|(_, other)| other == key)
                .map(|(other, _)| PolicyError::SharedKey((*name).clone(), (*other).clone()))
        })
        .unwrap_or_else(|| PolicyError::Syntax("duplicate machine keys".to_owned()))
}

fn fold_grants(
    rules: &[Rule],
    machines: &BTreeMap<MachineName, MachineKey>,
) -> Result<BTreeMap<MachineName, Grant>, PolicyError> {
    rules
        .iter()
        .flat_map(|rule| rule.with.iter().map(move |machine| (machine, rule.grant())))
        .try_fold(BTreeMap::new(), |grants, (machine, grant)| {
            match machines.contains_key(machine) {
                true => Ok(with_grant(grants, machine, grant)),
                false => Err(PolicyError::UnknownMachine(machine.clone())),
            }
        })
}

fn with_grant(
    grants: BTreeMap<MachineName, Grant>,
    machine: &MachineName,
    grant: Grant,
) -> BTreeMap<MachineName, Grant> {
    let combined = grants
        .get(machine)
        .copied()
        .unwrap_or(Grant::NONE)
        .combine(grant);
    grants
        .into_iter()
        .chain(std::iter::once((machine.clone(), combined)))
        .collect()
}

fn parse_reach(
    reach: BTreeMap<MachineName, Vec<String>>,
    machines: &BTreeMap<MachineName, MachineKey>,
) -> Result<BTreeMap<MachineName, Vec<ReachAddress>>, PolicyError> {
    reach
        .into_iter()
        .map(|(machine, addresses)| parse_machine_reach(machine, addresses, machines))
        .collect()
}

fn parse_machine_reach(
    machine: MachineName,
    addresses: Vec<String>,
    machines: &BTreeMap<MachineName, MachineKey>,
) -> Result<(MachineName, Vec<ReachAddress>), PolicyError> {
    if !machines.contains_key(&machine) {
        return Err(PolicyError::UnknownMachine(machine));
    }
    let parsed = addresses
        .iter()
        .map(|text| {
            ReachAddress::parse(text)
                .ok_or_else(|| PolicyError::BadAddress(text.clone(), machine.clone()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((machine, parsed))
}
