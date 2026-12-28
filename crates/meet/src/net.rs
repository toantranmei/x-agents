//! Mạng của mỗi máy trông ra sao từ Internet, và vì sao hai máy chưa nối thẳng được với nhau.

use iroh::{Endpoint, Watcher};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;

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
    let forward = format!("Trên router ở nhà: bật UPnP, hoặc mở cổng UDP {PORT} cho máy Windows.");
    let Some(home) = home.filter(|h| h.is_known()) else {
        return "Máy kia đang chạy bản cũ nên chưa biết vì sao. Hãy cập nhật x-agents bên đó.".into();
    };
    if !away.udp {
        return "Mạng bạn đang dùng chặn UDP nên chỉ đi qua trạm được. Hãy thử mạng khác.".into();
    }
    if !home.udp {
        return "Mạng ở nhà chặn UDP. Kiểm tra tường lửa của router và phần mềm diệt virus.".into();
    }
    if away.v6 && home.v6 {
        return format!("Cả hai mạng đều có IPv6 mà vẫn không thông, thường do router ở nhà chặn. {forward}");
    }
    match (away.shifty, home.shifty) {
        (Some(true), Some(true)) => {
            format!("Cả hai mạng đều đổi cổng liên tục nên không tìm được nhau. {forward}")
        }
        (Some(true), _) => {
            format!("Mạng bạn đang dùng đổi cổng liên tục, router ở nhà không nhận ra. {forward}")
        }
        (_, Some(true)) => format!("Router ở nhà đổi cổng liên tục. {forward}"),
        _ => format!("Router hoặc tường lửa ở nhà đang chặn. {forward}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_is_in_the_way() {
        let good = Net { udp: true, shifty: Some(false), ..Net::default() };
        let shifty = Net { shifty: Some(true), ..good.clone() };
        assert!(why_detour(&good, None).contains("bản cũ"));
        assert!(why_detour(&good, Some(&Net::default())).contains("bản cũ"));
        assert!(why_detour(&shifty, Some(&good)).starts_with("Mạng bạn đang dùng đổi cổng"));
        assert!(why_detour(&shifty, Some(&shifty)).starts_with("Cả hai mạng đều đổi cổng"));
        assert!(why_detour(&good, Some(&good)).contains("47810"));
        assert!(
            why_detour(&Net { relay: Some("a".into()), ..Net::default() }, Some(&good)).contains("chặn UDP")
        );
    }
}
