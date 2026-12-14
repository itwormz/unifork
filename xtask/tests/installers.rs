//! Exercises the `check_network` function that `scripts/install-proxmox.sh` runs on the host.

use std::fs;
use std::path::Path;
use std::process::Command;

const GATEWAY_NEEDS_STATIC: &str = "A static gateway requires a static IPv4 address.";
const BAD_ADDRESS: &str =
    "Enter a static IPv4 address in CIDR notation and a gateway on the same subnet.";
const BAD_DNS: &str = "Enter valid DNS server addresses separated by spaces.";

fn check_network(address: &str, gateway: &str, dns: &str) -> (bool, String) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives inside the repository");
    let script = fs::read_to_string(root.join("scripts/install-proxmox.sh")).expect("read script");
    let begin = script
        .find("# begin check_network\n")
        .expect("begin marker");
    let end = script.find("# end check_network\n").expect("end marker");
    assert!(begin < end, "markers are out of order");
    let function = &script[begin..end];
    let output = Command::new("bash")
        .args(["-c", &format!("{function}\ncheck_network \"$@\""), "_"])
        .args([address, gateway, dns])
        .output()
        .expect("run bash");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stderr).trim().to_string(),
    )
}

#[test]
fn accepts_valid_network_settings() {
    for (address, gateway, dns) in [
        ("dhcp", "", ""),
        ("192.168.1.10/24", "192.168.1.1", ""),
        ("10.0.0.2/8", "10.255.0.1", "1.1.1.1 2606:4700:4700::1111"),
    ] {
        let (ok, stderr) = check_network(address, gateway, dns);
        assert!(ok, "{address} {gateway} {dns:?} rejected: {stderr}");
        assert_eq!(stderr, "");
    }
}

#[test]
fn rejects_invalid_network_settings() {
    for (address, gateway, dns, message) in [
        ("dhcp", "192.168.1.1", "", GATEWAY_NEEDS_STATIC),
        ("192.168.1.10", "192.168.1.1", "", BAD_ADDRESS),
        ("192.168.1.10/24", "192.168.2.1", "", BAD_ADDRESS),
        ("192.168.1.1/24", "192.168.1.1", "", BAD_ADDRESS),
        ("192.168.1.300/24", "192.168.1.1", "", BAD_ADDRESS),
        ("192.168.1.10/33", "192.168.1.1", "", BAD_ADDRESS),
        ("192.168.1.10/24", "192.168.1.1", "1.1.1", BAD_DNS),
        ("192.168.1.10/24", "192.168.1.1", "dns.google", BAD_DNS),
    ] {
        let (ok, stderr) = check_network(address, gateway, dns);
        assert!(!ok, "{address} {gateway} {dns:?} was accepted");
        assert_eq!(stderr, message, "{address} {gateway} {dns:?}");
    }
}
