//! Những con số agent tự kể về cuộc chat: hạn mức, ngữ cảnh, máy chủ MCP. App vẽ thành thẻ thay cho các màn hình mà
//! `/usage`, `/context`, `/mcp` mở ra trong terminal. Hỏi không tốn hạn mức, và hỏi được cả khi agent đang làm.

use super::*;
use crate::usage::Window;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Subject {
    Usage,
    Context,
    Mcp,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Looks {
    pub spent: Option<Spent>,
    pub filled: Option<Filled>,
    pub servers: Option<Vec<Server>>,
    /// Vì sao câu hỏi này không có số.
    pub trouble: BTreeMap<Subject, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spent {
    pub at: u64,
    /// Gói đăng ký: `max`, `pro`… Trống là trả theo lượng dùng, hoặc agent không nói.
    pub plan: String,
    pub limits: Vec<Limit>,
    pub cost: f64,
    /// Mili giây agent thật sự làm.
    pub busy: u64,
    pub added: u64,
    pub removed: u64,
    pub models: Vec<Used>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Limit {
    /// Riêng cho model này; trống là cho mọi model.
    pub of: String,
    pub window: Window,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Used {
    pub model: String,
    pub sent: u64,
    pub written: u64,
    pub read: u64,
    pub kept: u64,
    pub cost: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filled {
    pub at: u64,
    pub used: u64,
    pub all: u64,
    /// Đầy tới đây thì agent tự tóm tắt; 0 là không biết.
    pub folds: u64,
    pub parts: Vec<Share>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Share {
    pub id: String,
    pub name: String,
    pub tokens: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    pub name: String,
    /// `connected`, `failed`, `needs-auth`, `pending`, `disabled`.
    pub state: String,
    pub tools: u32,
    pub why: String,
}

/// Câu trả lời `get_usage` của Claude.
pub(super) fn spent(r: &Value) -> Spent {
    let own = &r["session"];
    let n = |v: &Value| v.as_u64().or_else(|| v.as_f64().map(|f| f as u64)).unwrap_or(0);
    let models = own["model_usage"].as_object().into_iter().flatten().map(|(name, u)| Used {
        model: name.clone(),
        sent: n(&u["inputTokens"]),
        written: n(&u["outputTokens"]),
        read: n(&u["cacheReadInputTokens"]),
        kept: n(&u["cacheCreationInputTokens"]),
        cost: u["costUSD"].as_f64().unwrap_or(0.),
    });
    let mut models: Vec<_> = models.collect();
    models.sort_by(|a, b| b.cost.total_cmp(&a.cost));
    let limits = r["rate_limits"].as_object().into_iter().flatten().filter_map(|(key, w)| {
        // Mỗi khung có tên riêng, và Claude thỉnh thoảng thêm khung cho một model: đọc theo cách đặt tên của nó.
        let (minutes, of) = match (key.strip_prefix("five_hour"), key.strip_prefix("seven_day")) {
            (Some(rest), _) => (300, rest),
            (_, Some(rest)) => (10080, rest),
            _ => return None,
        };
        let window = crate::usage::claude_window(w, minutes)?;
        Some(Limit { of: named(of), window })
    });
    let mut limits: Vec<_> = limits.collect();
    limits.sort_by_key(|l| (l.window.minutes, l.of.clone()));
    Spent {
        at: status::now(),
        plan: text(&r["subscription_type"]),
        limits,
        cost: own["total_cost_usd"].as_f64().unwrap_or(0.),
        busy: n(&own["total_api_duration_ms"]),
        added: n(&own["total_lines_added"]),
        removed: n(&own["total_lines_removed"]),
        models,
    }
}

/// `_opus` thành `Opus`, `_oauth_apps` thành `Oauth apps`.
fn named(key: &str) -> String {
    let words = key.trim_matches('_').replace('_', " ");
    let mut letters = words.chars();
    letters.next().map_or(String::new(), |c| c.to_uppercase().chain(letters).collect())
}

/// Câu trả lời `get_context_usage` của Claude.
pub(super) fn filled(r: &Value) -> Filled {
    let n = |v: &Value| v.as_u64().unwrap_or(0);
    let all = n(&r["maxTokens"]);
    let kind = |c: &Value| c["kind"].as_str().map(str::to_owned).unwrap_or_default();
    let parts = blocks(&r["categories"])
        // Công cụ để dành thì chưa nằm trong ngữ cảnh; chỗ trống thì tính ra được.
        .filter(|c| !matches!(&*kind(c), "deferred" | "free" | "buffer") && c["isDeferred"] != true)
        .map(|c| Share { id: text(&c["id"]), name: text(&c["name"]), tokens: n(&c["tokens"]) })
        .filter(|s| s.tokens > 0 && s.id != "free_space" && s.name != "Free space");
    let buffer = blocks(&r["categories"]).find(|c| kind(c) == "buffer").map(|c| n(&c["tokens"]));
    let window = r["autoWindowAhead"].as_u64().or(r["autoCompactThreshold"].as_u64());
    Filled {
        at: status::now(),
        used: n(&r["totalTokens"]),
        all,
        folds: window.or(buffer.map(|b| all.saturating_sub(b))).unwrap_or(0),
        parts: parts.collect(),
    }
}

pub(super) fn servers(r: &Value) -> Vec<Server> {
    let list = |key: &str| blocks(&r[key]).cloned().collect::<Vec<_>>();
    let all = [list("mcpServers"), list("data")].concat();
    let one = |s: &Value| {
        let tools = s["tools"].as_array().map(Vec::len).or(s["tools"].as_object().map(|t| t.len()));
        // Codex chỉ kể máy chủ đã nối được, và nói riêng chuyện đăng nhập.
        let state = match (s["status"].as_str(), s["authStatus"].as_str()) {
            (Some(state), _) => state,
            (_, Some("notLoggedIn")) => "needs-auth",
            _ => "connected",
        };
        Server {
            name: text(&s["name"]),
            state: state.into(),
            tools: tools.unwrap_or(0) as u32,
            why: first_line(s["error"].as_str().unwrap_or_default()),
        }
    };
    all.iter().map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_what_claude_says_about_usage() {
        let s = spent(&json!({
            "session": {"total_cost_usd": 1.5, "total_api_duration_ms": 61000.7, "total_lines_added": 12,
                "total_lines_removed": 3, "model_usage": {
                    "claude-haiku": {"inputTokens": 1, "outputTokens": 2, "costUSD": 0.1},
                    "claude-opus": {"inputTokens": 5, "outputTokens": 6, "cacheReadInputTokens": 700, "costUSD": 1.4}}},
            "subscription_type": "max", "rate_limits_available": true, "rate_limits": {
                "seven_day_opus": {"utilization": 10.0, "resets_at": "2026-01-01T00:00:00Z"},
                "five_hour": {"utilization": 42.0, "resets_at": "2026-01-01T00:00:00Z"},
                "seven_day": {"utilization": 20.0, "resets_at": "2026-01-01T00:00:00Z"},
                "seven_day_sonnet": null, "extra_usage": {"is_enabled": false}}}));
        let limits: Vec<_> = s.limits.iter().map(|l| (&*l.of, l.window.minutes, l.window.used)).collect();
        assert_eq!(limits, [("", 300, 42.), ("", 10080, 20.), ("Opus", 10080, 10.)]);
        assert_eq!(
            (s.busy, s.added, s.models[0].model.as_str(), s.models[0].read),
            (61000, 12, "claude-opus", 700)
        );
        // Đăng nhập bằng khoá API: không có hạn mức nào, chứ không phải lỗi.
        assert!(spent(&json!({"session": {}, "rate_limits": null})).limits.is_empty());
    }

    #[test]
    fn counts_only_what_really_fills_the_context() {
        let f = filled(
            &json!({"totalTokens": 16112, "maxTokens": 1_000_000, "autoWindowAhead": 400_000, "categories": [
            {"id": "system_prompt", "name": "System prompt", "tokens": 2324, "kind": "used"},
            {"id": "system_tools_deferred", "name": "x", "tokens": 11123, "isDeferred": true, "kind": "deferred"},
            {"id": "autocompact_buffer", "name": "Autocompact buffer", "tokens": 33000, "kind": "buffer"},
            {"id": "free_space", "name": "Free space", "tokens": 950_888, "kind": "free"}]}),
        );
        assert_eq!((f.used, f.folds, f.parts.len()), (16112, 400_000, 1));
        let s = servers(&json!({"mcpServers": [{"name": "a", "status": "failed", "error": "x\ny"},
            {"name": "b", "status": "connected", "tools": [1, 2]}]}));
        assert_eq!((s[0].why.as_str(), s[1].tools), ("x", 2));
    }
}
