//! Mạng của mỗi máy trông ra sao từ Internet, và vì sao hai máy chưa nối thẳng được với nhau.

use iroh::{Endpoint, Watcher};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use x_agents_lang::t;

/// Máy nhà luôn mở đúng cổng này nếu còn trống, để router có thể mở sẵn cho nó.
pub const PORT: u16 = 47810;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Net {
    /// Ra được Internet bằng UDP.
    pub udp: bool,
    /// Mạng đổi cổng theo từng nơi nó gọi tới, nên máy kia không đoán được cổng.
    pub shifty: Option<bool>,
    /// Có địa chỉ IPv6 riêng ra Internet.
    pub v6: bool,
    /// Trạm gần nhất.
    pub relay: Option<String>,
    /// Những địa chỉ máy kia có thể thử.
    pub places: Vec<SocketAddr>,
}

impl Net {
    pub(crate) fn of(endpoint: &Endpoint) -> Self {
        let places = endpoint.addr().ip_addrs().copied().take(10).collect();
        let Some(report) = endpoint.net_report().get() else { return Self { places, ..Self::default() } };
        Self {
            udp: report.has_udp(),
            shifty: report.mapping_varies_by_dest_ipv4,
            v6: report.global_v6.is_some(),
            relay: report.preferred_relay.as_ref().and_then(|r| r.host_str().map(str::to_owned)),
            places,
        }
    }

    pub(crate) fn is_known(&self) -> bool {
        self.udp || self.relay.is_some()
    }
}

/// Vì sao phải đi vòng, và làm gì được. `away` là máy này, `home` là máy nhà.
pub fn why_detour(away: &Net, home: Option<&Net>) -> String {
    let forward =
        t!("On the other machine's router: turn on UPnP, or open UDP port {PORT} for that machine.");
    let Some(home) = home.filter(|h| h.is_known()) else {
        return t!("The other machine runs an old version, so the reason is unknown. Update \
         x-agents there.")
        .into();
    };
    if !away.udp {
        return t!("Your network blocks UDP, so only the relay works. Try another network.").into();
    }
    if !home.udp {
        return t!("The other machine's network blocks UDP. Check its router firewall and antivirus.").into();
    }
    if away.v6 && home.v6 {
        return t!("Both networks have IPv6 but still cannot connect, usually because the other \
         machine's router blocks it. {forward}");
    }
    match (away.shifty, home.shifty) {
        (Some(true), Some(true)) => {
            t!("Both networks keep changing ports, so the machines cannot find each \
             other. {forward}")
        }
        (Some(true), _) => {
            t!("Your network keeps changing ports and the other machine's router does not \
             recognize it. {forward}")
        }
        (_, Some(true)) => t!("The other machine's router keeps changing ports. {forward}"),
        _ => t!("The other machine's router or firewall is blocking the connection. {forward}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_is_in_the_way() {
        let good = Net { udp: true, shifty: Some(false), ..Net::default() };
        let shifty = Net { shifty: Some(true), ..good.clone() };
        assert!(why_detour(&good, None).contains("old version"));
        assert!(why_detour(&good, Some(&Net::default())).contains("old version"));
        assert!(why_detour(&shifty, Some(&good)).starts_with("Your network keeps changing ports"));
        assert!(why_detour(&shifty, Some(&shifty)).starts_with("Both networks keep changing ports"));
        assert!(why_detour(&good, Some(&good)).contains("47810"));
        assert!(
            why_detour(&Net { relay: Some("a".into()), ..Net::default() }, Some(&good))
                .contains("blocks UDP")
        );
    }
}
