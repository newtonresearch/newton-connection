//! Chooses the network interfaces to use.

use std::{collections::BTreeMap, ffi::CStr, net::Ipv4Addr, process::Command};

#[derive(Clone, Debug, PartialEq)]
pub struct Interface {
    /// Such as en0.
    pub device: String,
    /// What System Settings calls it, such as Wi-Fi.
    pub label: String,
    pub address: Ipv4Addr,
    pub mask: Ipv4Addr,
}

impl Interface {
    pub fn is_wifi(&self) -> bool {
        self.label == "Wi-Fi"
    }

    fn same_network(&self, other: &Self) -> bool {
        let network = |i: &Self| u32::from(i.address) & u32::from(i.mask);
        self.mask == other.mask && network(self) == network(other)
    }
}

/// The main interface, and the Wi-Fi one for short packets.
pub type Choice = (Interface, Option<Interface>);

/// Choose from `all`, or only look for the Wi-Fi to go with `wanted`. Prefers a
/// wired interface on the same network as the Wi-Fi, then Wi-Fi, then the
/// wired one that `default` names, then any.
pub fn choose(all: &[Interface], wanted: Option<&str>, default: Option<&str>) -> Option<Choice> {
    let wifi = all.iter().find(|i| i.is_wifi());
    let with_wifi = |main: &Interface| {
        let wifi = wifi.filter(|w| !main.is_wifi() && w.same_network(main));
        (main.clone(), wifi.cloned())
    };
    if let Some(wanted) = wanted {
        return all.iter().find(|i| i.device == wanted).map(with_wifi);
    }
    let wired = || all.iter().filter(|i| !i.is_wifi());
    wired()
        .find(|i| wifi.is_some_and(|w| w.same_network(i)))
        .or(wifi)
        .or_else(|| wired().find(|i| Some(i.device.as_str()) == default))
        .or_else(|| wired().next())
        .map(with_wifi)
}

/// Device names and labels from `networksetup -listallhardwareports`.
fn parse_ports(text: &str) -> Vec<(String, String)> {
    let lines: Vec<_> = text.lines().collect();
    lines
        .windows(2)
        .filter_map(|w| {
            let label = w[0].strip_prefix("Hardware Port: ")?;
            let device = w[1].strip_prefix("Device: ")?;
            Some((device.to_string(), label.to_string()))
        })
        .collect()
}

fn output(program: &str, args: &[&str]) -> String {
    let out = Command::new(program).args(args).output();
    out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

/// The hardware interfaces that are connected to an IPv4 network.
pub fn connected() -> Vec<Interface> {
    let addresses = addresses();
    parse_ports(&output("/usr/sbin/networksetup", &["-listallhardwareports"]))
        .into_iter()
        .filter_map(|(device, label)| {
            let (address, mask) = *addresses.get(&device)?;
            Some(Interface { device, label, address, mask })
        })
        .collect()
}

/// The interface that leads to the internet.
pub fn default_route() -> Option<String> {
    output("/sbin/route", &["-n", "get", "default"])
        .lines()
        .find_map(|l| l.trim().strip_prefix("interface: ").map(String::from))
}

/// The first IPv4 address and mask of each interface that is up.
fn addresses() -> BTreeMap<String, (Ipv4Addr, Ipv4Addr)> {
    let mut found = BTreeMap::new();
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs fills in a linked list that stays valid until
    // freeifaddrs; addresses are only read as IPv4 when marked as such.
    unsafe {
        if libc::getifaddrs(&mut list) != 0 {
            return found;
        }
        let mut next = list;
        while let Some(i) = next.as_ref() {
            next = i.ifa_next;
            let up = (libc::IFF_UP | libc::IFF_RUNNING) as u32;
            if i.ifa_addr.is_null()
                || i.ifa_netmask.is_null()
                || i32::from((*i.ifa_addr).sa_family) != libc::AF_INET
                || i.ifa_flags & up != up
            {
                continue;
            }
            let ip = |a: *const libc::sockaddr| {
                let a = a.cast::<libc::sockaddr_in>().read_unaligned();
                Ipv4Addr::from(u32::from_be(a.sin_addr.s_addr))
            };
            let name = CStr::from_ptr(i.ifa_name).to_string_lossy().into_owned();
            found.entry(name).or_insert((ip(i.ifa_addr), ip(i.ifa_netmask)));
        }
        libc::freeifaddrs(list);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn interface(device: &str, label: &str, address: [u8; 4]) -> Interface {
        Interface {
            device: device.into(),
            label: label.into(),
            address: address.into(),
            mask: [255, 255, 255, 0].into(),
        }
    }

    fn names(choice: Option<Choice>) -> (String, Option<String>) {
        let (main, wifi) = choice.unwrap();
        (main.device, wifi.map(|w| w.device))
    }

    #[test]
    fn chooses_interfaces() {
        let main = interface("en0", "Ethernet", [10, 0, 0, 2]);
        let second = interface("en1", "USB LAN", [10, 0, 9, 2]);
        let wifi = interface("en2", "Wi-Fi", [10, 0, 9, 3]);
        let all = [main.clone(), second.clone(), wifi.clone()];
        let pair = |a: &str, b: Option<&str>| (a.to_string(), b.map(String::from));

        // The wired one on the Wi-Fi's network, not the default one.
        assert_eq!(names(choose(&all, None, Some("en0"))), pair("en1", Some("en2")));
        assert_eq!(names(choose(&[main.clone(), wifi], None, Some("en0"))), pair("en2", None));
        assert_eq!(names(choose(&[main, second], None, Some("en1"))), pair("en1", None));
        assert_eq!(names(choose(&all[..1], None, None)), pair("en0", None));
        assert_eq!(choose(&[], None, None), None);

        assert_eq!(names(choose(&all, Some("en0"), None)), pair("en0", None));
        assert_eq!(names(choose(&all, Some("en1"), None)), pair("en1", Some("en2")));
        assert_eq!(names(choose(&all, Some("en2"), None)), pair("en2", None));
        assert_eq!(choose(&all, Some("en9"), None), None);
    }

    #[test]
    fn reads_hardware_ports() {
        let text = "\nHardware Port: Ethernet\nDevice: en0\nEthernet Address: x\n\n\
                    Hardware Port: Wi-Fi\nDevice: en2\nEthernet Address: y\n\nVLAN Configurations\n";
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(parse_ports(text), [pair("en0", "Ethernet"), pair("en2", "Wi-Fi")]);
    }
}
