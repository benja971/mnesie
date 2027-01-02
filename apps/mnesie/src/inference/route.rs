//! Chemin vers le service. HTTP ne chiffre rien : il n'est permis que sur ce PC et sur un réseau
//! privé, d'après l'adresse réellement atteinte et non le nom tapé.

use std::net::{IpAddr, SocketAddr, ToSocketAddrs};

use anyhow::{Context, Result};
use url::{Host, Url};

use crate::agent::{AgentErrorCode, coded_error};

/// Arguments qui imposent ce chemin à `curl`.
pub(super) fn arguments(address: &Url) -> Result<Vec<String>> {
    if !address.username().is_empty() || address.password().is_some() {
        return Err(refused("the AI address must not hold credentials"));
    }
    match address.scheme() {
        "https" => Ok(vec!["--proto".to_string(), "=https".to_string()]),
        "http" => private_arguments(address),
        _ => Err(refused("the AI address must use https or http")),
    }
}

fn private_arguments(address: &Url) -> Result<Vec<String>> {
    let host = address.host().context("the AI address names no machine")?;
    let port = address
        .port_or_known_default()
        .context("resolving the AI address port")?;
    let reached = match host {
        Host::Ipv4(ip) => vec![SocketAddr::from((ip, port))],
        Host::Ipv6(ip) => vec![SocketAddr::from((ip, port))],
        Host::Domain(name) => (name, port)
            .to_socket_addrs()
            .map_err(|error| {
                coded_error(
                    AgentErrorCode::AiUnreachable,
                    format!("finding the AI machine: {error}"),
                )
            })?
            .collect(),
    };
    if reached.is_empty() || !reached.iter().all(|reached| is_private(reached.ip())) {
        return Err(refused(
            "http is only permitted on this PC or a private network: use https",
        ));
    }
    let name = address
        .host_str()
        .context("the AI address names no machine")?;
    let mut arguments = vec![
        "--proto".to_string(),
        "=http".to_string(),
        // Un proxy choisirait lui-même l'adresse atteinte.
        "--noproxy".to_string(),
        name.trim_matches(['[', ']']).to_string(),
    ];
    if matches!(address.host(), Some(Host::Domain(_))) {
        let pinned = reached
            .iter()
            .map(|reached| match reached.ip() {
                IpAddr::V4(ip) => ip.to_string(),
                IpAddr::V6(ip) => format!("[{ip}]"),
            })
            .collect::<Vec<_>>();
        arguments.push("--resolve".to_string());
        arguments.push(format!("{name}:{port}:{}", pinned.join(",")));
    }
    Ok(arguments)
}

/// Ce PC, un réseau de la maison, ou `100.64.0.0/10`, la plage de Tailscale.
fn is_private(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let [first, second, ..] = ip.octets();
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || (first == 100 && (64..=127).contains(&second))
        }
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

fn refused(message: &str) -> anyhow::Error {
    coded_error(AgentErrorCode::AiAddressRefused, message)
}

#[cfg(test)]
mod tests {
    #![expect(clippy::expect_used, reason = "une adresse de test est valide")]

    use super::is_private;

    #[test]
    fn http_reaches_only_this_pc_and_private_networks() {
        for (ip, expected) in [
            ("127.0.0.1", true),
            ("::1", true),
            ("9.255.255.255", false),
            ("10.0.0.0", true),
            ("10.255.255.255", true),
            ("11.0.0.0", false),
            ("172.15.255.255", false),
            ("172.16.0.0", true),
            ("172.31.255.255", true),
            ("172.32.0.0", false),
            ("192.167.255.255", false),
            ("192.168.0.0", true),
            ("192.169.0.0", false),
            ("169.254.1.1", true),
            ("100.63.255.255", false),
            ("100.64.0.0", true),
            ("100.127.255.255", true),
            ("100.128.0.0", false),
            ("0.0.0.0", false),
            ("fbff::1", false),
            ("fc00::1", true),
            ("fdff::1", true),
            ("fe00::1", false),
            ("fe80::1", true),
            ("2001:4860:4860::8888", false),
            ("::ffff:192.168.1.2", true),
            ("::ffff:8.8.8.8", false),
        ] {
            assert_eq!(is_private(ip.parse().expect("IP")), expected, "{ip}");
        }
    }
}
