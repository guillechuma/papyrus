//! What the home base asks Tailscale: its own address, its owner, and who a caller is.
//!
//! Everything comes from the `tailscale` command on the machine at run time; no address, name
//! or account is written in Papyrus.

use anyhow::{Context, Result, bail};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;
use std::process::Command;

/// The `tailscale` command: on the PATH, or where the macOS app and Linux packages put it.
pub fn exe() -> Option<PathBuf> {
    let on_path = std::env::var_os("PATH").into_iter().flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).map(|d| d.join("tailscale"));
    let usual = ["/Applications/Tailscale.app/Contents/MacOS/Tailscale", "/usr/local/bin/tailscale", "/usr/bin/tailscale", "/opt/homebrew/bin/tailscale"].map(PathBuf::from);
    on_path.chain(usual).find(|p| p.is_file())
}

fn run(exe: &PathBuf, args: &[&str]) -> Result<String> {
    let out = Command::new(exe).args(args).output().with_context(|| format!("running {} {}", exe.display(), args.join(" ")))?;
    if !out.status.success() {
        bail!("tailscale {} failed: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// This machine's Tailscale IPv4 address.
pub fn own_ipv4(exe: &PathBuf) -> Result<Ipv4Addr> {
    let out = run(exe, &["ip", "-4"]).context("Is Tailscale running and logged in?")?;
    out.lines().find_map(|l| l.trim().parse::<Ipv4Addr>().ok()).context("Tailscale gave no IPv4 address. Is it logged in?")
}

/// The Tailscale user this machine belongs to.
pub fn own_user(exe: &PathBuf) -> Result<String> {
    let v: serde_json::Value = serde_json::from_str(&run(exe, &["status", "--json"])?).context("reading tailscale status")?;
    user_id(&v["Self"]["UserID"]).context("Tailscale did not say which user this machine belongs to")
}

/// The Tailscale user a tailnet address belongs to, or `None` if Tailscale doesn't know it.
pub fn user_of(exe: &PathBuf, ip: IpAddr) -> Result<Option<String>> {
    let out = Command::new(exe).args(["whois", "--json", &ip.to_string()]).output().context("running tailscale whois")?;
    if !out.status.success() {
        return Ok(None);
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).context("reading tailscale whois")?;
    // A tagged device belongs to its tags, not to a person: it is nobody's own device.
    if v["Node"]["Tags"].as_array().is_some_and(|t| !t.is_empty()) {
        return Ok(None);
    }
    Ok(user_id(&v["UserProfile"]["ID"]))
}

fn user_id(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::String(s) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

/// Whether an address is in the ranges Tailscale gives out: 100.64.0.0/10 and
/// fd7a:115c:a1e0::/48.
pub fn in_tailnet_range(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            a == 100 && (64..128).contains(&b)
        }
        IpAddr::V6(v6) => v6.segments()[..3] == Ipv6Addr::new(0xfd7a, 0x115c, 0xa1e0, 0, 0, 0, 0, 0).segments()[..3],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tailnet_addresses_are_told_apart() {
        for ip in ["100.64.0.1", "100.127.255.254", "fd7a:115c:a1e0::1"] {
            assert!(in_tailnet_range(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["100.63.255.255", "100.128.0.1", "192.168.1.10", "127.0.0.1", "0.0.0.0", "::1", "fd7a:115c:a1e1::1"] {
            assert!(!in_tailnet_range(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn user_ids_come_as_numbers_or_strings() {
        assert_eq!(user_id(&serde_json::json!(12345)), Some("12345".into()));
        assert_eq!(user_id(&serde_json::json!("u123")), Some("u123".into()));
        assert_eq!(user_id(&serde_json::json!(null)), None);
    }
}
