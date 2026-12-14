use std::path::Path;

use crate::link::LocalInterface;

pub trait InterfaceSource: Send + Sync {
    fn interfaces(&self) -> Vec<LocalInterface>;
}

pub struct SystemInterfaces;

impl InterfaceSource for SystemInterfaces {
    fn interfaces(&self) -> Vec<LocalInterface> {
        if_addrs::get_if_addrs()
            .unwrap_or_default()
            .into_iter()
            .map(|interface| LocalInterface {
                driver: driver_of(&interface.name),
                speed_mbps: speed_of(&interface.name),
                address: interface.ip(),
                prefix_len: prefix_len(&interface.addr),
                name: interface.name,
            })
            .collect()
    }
}

pub struct FixedInterfaces(pub Vec<LocalInterface>);

impl InterfaceSource for FixedInterfaces {
    fn interfaces(&self) -> Vec<LocalInterface> {
        self.0.clone()
    }
}

fn prefix_len(address: &if_addrs::IfAddr) -> u8 {
    match address {
        if_addrs::IfAddr::V4(v4) => v4.prefixlen,
        if_addrs::IfAddr::V6(v6) => v6.prefixlen,
    }
}

fn sysfs(name: &str) -> std::path::PathBuf {
    Path::new("/sys/class/net").join(name)
}

fn driver_of(name: &str) -> Option<String> {
    std::fs::read_link(sysfs(name).join("device/driver"))
        .ok()
        .and_then(|target| {
            target
                .file_name()
                .map(|file| file.to_string_lossy().into_owned())
        })
}

fn speed_of(name: &str) -> Option<u32> {
    std::fs::read_to_string(sysfs(name).join("speed"))
        .ok()
        .and_then(|text| text.trim().parse::<i64>().ok())
        .and_then(|speed| u32::try_from(speed).ok())
        .filter(|speed| *speed > 0)
}
