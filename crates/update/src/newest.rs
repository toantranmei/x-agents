//! Bản mới nhất của những công cụ mà x-agents nhờ tới. Chỉ hỏi số phiên bản ở nơi phát hành chính thức của từng cái,
//! không gửi gì về máy bạn.

use crate::fetch::{agent, get_in};
use serde_json::Value;
use std::collections::HashMap;

/// Lệnh gọi, chỗ hỏi, và tìm con số ở đâu trong câu trả lời.
const PLACES: &[(&str, &str, &str)] = &[
    ("claude", "https://registry.npmjs.org/@anthropic-ai%2Fclaude-code/latest", "/version"),
    ("codex", "https://registry.npmjs.org/@openai%2Fcodex/latest", "/version"),
    ("gh", "https://api.github.com/repos/cli/cli/releases/latest", "/tag_name"),
    ("glab", "https://gitlab.com/api/v4/projects/gitlab-org%2Fcli/releases/permalink/latest", "/tag_name"),
    ("cursor-agent", "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json", "cursor"),
];

fn read(body: &[u8], at: &str) -> Option<String> {
    let all: Value = serde_json::from_slice(body).ok()?;
    let found = match at.starts_with('/') {
        true => all.pointer(at)?,
        false => {
            let one = all["agents"].as_array()?.iter().find(|a| a["id"].as_str() == Some(at))?;
            &one["version"]
        }
    };
    let text = found.as_str()?.trim_start_matches('v');
    // "2026.12.03-abc" và "2.1.0-beta": phần sau không dùng để so.
    let number: String = text.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    (number.contains('.') && !number.ends_with('.')).then_some(number)
}

/// Không có mạng thì trả về được cái nào hay cái đó.
pub fn newest() -> HashMap<String, String> {
    let agent = agent();
    std::thread::scope(|scope| {
        let ask = |&(name, url, at): &(&'static str, &'static str, &'static str)| {
            let agent = &agent;
            scope.spawn(move || {
                let body = get_in(2, agent, url, 8_000_000, |_| {}).ok()??;
                Some((name.to_owned(), read(&body, at)?))
            })
        };
        let all: Vec<_> = PLACES.iter().map(ask).collect();
        all.into_iter().filter_map(|t| t.join().ok().flatten()).collect()
    })
}

/// `there` mới hơn `here`, so từng con số.
pub fn is_later(there: &str, here: &str) -> bool {
    let parts = |v: &str| v.split('.').map(|n| n.parse::<u64>().unwrap_or_default()).collect::<Vec<_>>();
    let (mut a, mut b) = (parts(there), parts(here));
    let long = a.len().max(b.len());
    a.resize(long, 0);
    b.resize(long, 0);
    a > b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_number_wherever_it_is() {
        assert_eq!(read(br#"{"version":"2.1.316"}"#, "/version").as_deref(), Some("2.1.316"));
        assert_eq!(read(br#"{"tag_name":"v2.90.1"}"#, "/tag_name").as_deref(), Some("2.90.1"));
        let all = br#"{"agents":[{"id":"x","version":"1.0"},{"id":"cursor","version":"2026.12.03"}]}"#;
        assert_eq!(read(all, "cursor").as_deref(), Some("2026.12.03"));
        assert_eq!(read(br#"{"message":"rate limited"}"#, "/tag_name"), None);
    }

    #[test]
    fn compares_numbers_not_letters() {
        assert!(is_later("2.10.0", "2.9.9") && is_later("2.1.1", "2.1") && !is_later("2.1", "2.1.0"));
    }
}
