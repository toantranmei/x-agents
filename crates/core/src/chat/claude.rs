//! Claude Code ở chế độ `--output-format stream-json --input-format stream-json`.

use super::*;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use x_agents_lang::t;

#[derive(Default)]
pub struct Claude {
    cwd: String,
    /// Đang đọc lại bản ghi cũ: không có gì đang chạy cả.
    replay: bool,
    next: u64,
    /// Yêu cầu của ta đang chờ trả lời.
    pending: HashMap<String, Wanted>,
    /// Câu hỏi của agent: số mẩu → mã yêu cầu và tham số gốc.
    asks: HashMap<ItemId, Asked>,
    /// Các khối của tin nhắn đang chảy về, và đã chốt được mấy khối.
    message: String,
    blocks: Vec<Option<ItemId>>,
    settled: usize,
    thinking: Option<std::time::Instant>,
    /// Công cụ bị bạn từ chối: kết quả "lỗi" của nó không phải là hỏng.
    denied: HashSet<String>,
    /// `total_cost_usd` là số cộng dồn từ lúc bật tiến trình.
    cost_before: f64,
    window: u64,
    /// Câu đã đưa mà agent chưa đọc, giữ nguyên cả ảnh để còn đưa lại khi bạn bắt đọc ngay.
    sent: HashMap<String, Value>,
}

struct Asked {
    request: String,
    tool: String,
    input: Value,
    always: Vec<Value>,
}

enum Wanted {
    Hello,
    Take {
        key: String,
        hurry: bool,
    },
    Mode,
    Model,
    /// Xem trước việc trả file về trước câu này.
    Preview(String),
    /// Trả thật các file này.
    Rewind(Vec<String>),
    Look(Subject),
    Other,
}

impl Claude {
    pub fn new(cwd: &str) -> Self {
        Self { cwd: cwd.into(), window: 200_000, ..Self::default() }
    }

    /// Để dịch file bản ghi mà Claude lưu trên đĩa.
    pub fn replay(cwd: &str) -> Self {
        Self { replay: true, ..Self::new(cwd) }
    }

    fn control(&mut self, wanted: Wanted, request: Value) -> Value {
        self.next += 1;
        let id = format!("x-agents-{}", self.next);
        self.pending.insert(id.clone(), wanted);
        json!({"type": "control_request", "request_id": id, "request": request})
    }

    fn say(key: &str, text: &str, images: &[(Picture, String)]) -> Value {
        let mut content: Vec<Value> = images
            .iter()
            .map(|(p, _)| {
                json!({"type": "image", "source": {
                    "type": "base64", "media_type": format!("image/{}", p.format), "data": p.data,
                }})
            })
            .collect();
        if !text.is_empty() || content.is_empty() {
            content.push(json!({"type": "text", "text": text}));
        }
        json!({
            "type": "user", "uuid": key, "session_id": "", "parent_tool_use_id": null, "priority": "next",
            "message": {"role": "user", "content": content},
        })
    }

    fn reply(request: &str, response: Value) -> Value {
        json!({"type": "control_response",
            "response": {"subtype": "success", "request_id": request, "response": response}})
    }

    fn refuse(request: &str, why: &str) -> Value {
        json!({"type": "control_response",
            "response": {"subtype": "error", "request_id": request, "error": why}})
    }

    // ── Chữ đang chảy về ──

    fn stream(&mut self, event: &Value, talk: &mut Talk) {
        let index = event["index"].as_u64().unwrap_or(0) as usize;
        match event["type"].as_str().unwrap_or_default() {
            "message_start" => {
                self.message = text(&event["message"]["id"]);
                self.blocks.clear();
                self.settled = 0;
                self.busy(talk);
                self.count(&event["message"]["usage"], talk);
            }
            "content_block_start" => {
                let block = &event["content_block"];
                let id = match block["type"].as_str().unwrap_or_default() {
                    "text" => {
                        talk.doing(t!("Writing"));
                        Some(talk.add(Part::Say { text: text(&block["text"]), done: false }))
                    }
                    "thinking" | "redacted_thinking" => {
                        talk.doing(t!("Thinking"));
                        self.thinking = Some(std::time::Instant::now());
                        Some(talk.add(Part::Think { text: String::new(), done: false, secs: 0 }))
                    }
                    "tool_use" => {
                        let tool = Tool {
                            key: text(&block["id"]),
                            ..look::claude(&text(&block["name"]), &Value::Null, &self.cwd)
                        };
                        talk.doing(t!("Preparing {}", look::verb(tool.kind).to_lowercase()));
                        Some(talk.add(Part::Tool(Box::new(tool))))
                    }
                    _ => None,
                };
                if self.blocks.len() <= index {
                    self.blocks.resize(index + 1, None);
                }
                self.blocks[index] = id;
            }
            "content_block_delta" => {
                let Some(Some(id)) = self.blocks.get(index) else { return };
                let delta = &event["delta"];
                let new = delta["text"].as_str().or(delta["thinking"].as_str());
                if let Some(new) = new.filter(|t| !t.is_empty()) {
                    talk.more(*id, new);
                }
            }
            "content_block_stop" => {
                if let Some(Some(id)) = self.blocks.get(index) {
                    self.close(*id, None, talk);
                }
            }
            "message_delta" => {}
            _ => {}
        }
    }

    fn close(&mut self, id: ItemId, whole: Option<&str>, talk: &mut Talk) {
        let open =
            matches!(talk.get(id), Some(Part::Say { done: false, .. } | Part::Think { done: false, .. }));
        if !open {
            return;
        }
        let took = self.thinking.map_or(0, |t| t.elapsed().as_secs() as u32);
        talk.edit(id, |part| match part {
            Part::Say { text, done } => {
                *done = true;
                if let Some(whole) = whole {
                    whole.clone_into(text);
                }
            }
            Part::Think { text, done, secs } => {
                (*done, *secs) = (true, took);
                if let Some(whole) = whole.filter(|w| !w.is_empty()) {
                    whole.clone_into(text);
                }
            }
            _ => {}
        });
    }

    fn busy(&self, talk: &mut Talk) {
        if !self.replay && matches!(talk.info.phase, Phase::Idle | Phase::Starting) {
            talk.phase(Phase::Working);
        }
    }

    fn count(&self, usage: &Value, talk: &mut Talk) {
        let n = |key: &str| usage[key].as_u64().unwrap_or(0);
        let used = n("input_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens");
        if used > 0 {
            let window = self.window.max(talk.info.context.1);
            talk.info(|i| i.context = (used + n("output_tokens"), window));
        }
    }

    // ── Từng loại tin ──

    fn assistant(&mut self, line: &Value, talk: &mut Talk, at: u64) {
        let message = &line["message"];
        if let Some(parent) = line["parent_tool_use_id"].as_str() {
            for block in blocks(&message["content"]).filter(|b| b["type"] == "tool_use") {
                let step = look::doing(&look::claude(&text(&block["name"]), &block["input"], &self.cwd));
                talk.tool(parent, |t| t.steps.push(step));
            }
            return;
        }
        let id = text(&message["id"]);
        if id != self.message {
            self.message = id;
            self.blocks.clear();
            self.settled = 0;
        }
        if let Some(error) = line["error"].as_str() {
            let said =
                blocks(&message["content"]).filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n");
            let (tone, text, fix) = trouble(error, &said);
            return talk.note(tone, text, fix);
        }
        if line["local_command_outcome"]["kind"] == "unavailable_headless" {
            let said: String = blocks(&message["content"]).filter_map(|b| b["text"].as_str()).collect();
            let word = said.split_whitespace().next().unwrap_or("/").to_owned();
            return talk.note(Tone::Info, t!("{word} needs Claude's own screen."), Some(Fix::Open));
        }
        // Chữ canh cột cho terminal thì phải giữ nguyên từng dấu cách.
        let ran = &line["local_command_run"]["command"];
        if ran.is_string() && ran != "context" {
            let said: String = blocks(&message["content"]).filter_map(|b| b["text"].as_str()).collect();
            let table = said.contains('\n') && said.contains("  ");
            let said = if table { format!("```\n{}\n```", said.trim_end()) } else { said };
            talk.add_at(Part::Say { text: said, done: true }, at);
            return;
        }
        if message["model"] != "<synthetic>" {
            self.count(&message["usage"], talk);
        }
        for block in blocks(&message["content"]) {
            let streamed = self.blocks.get(self.settled).copied().flatten();
            self.settled += 1;
            match block["type"].as_str().unwrap_or_default() {
                "text" => {
                    let whole = text(&block["text"]);
                    let known = streamed.filter(|id| matches!(talk.get(*id), Some(Part::Say { .. })));
                    match known {
                        Some(id) => self.close(id, Some(&whole), talk),
                        None if whole.trim().is_empty() => {}
                        None => drop(talk.add_at(Part::Say { text: whole, done: true }, at)),
                    }
                }
                "thinking" => {
                    let whole = text(&block["thinking"]);
                    let known = streamed.filter(|id| matches!(talk.get(*id), Some(Part::Think { .. })));
                    match known {
                        Some(id) => self.close(id, Some(&whole), talk),
                        None if whole.trim().is_empty() => {}
                        None => drop(talk.add_at(Part::Think { text: whole, done: true, secs: 0 }, at)),
                    }
                }
                "tool_use" => self.tool(block, talk, at),
                _ => {}
            }
        }
    }

    fn tool(&mut self, block: &Value, talk: &mut Talk, at: u64) {
        let (name, input) = (text(&block["name"]), &block["input"]);
        let tool = Tool { key: text(&block["id"]), ..look::claude(&name, input, &self.cwd) };
        if !self.replay {
            talk.doing(look::doing(&tool));
        }
        self.todo(&name, input, talk);
        let (key, new) = (tool.key.clone(), tool.clone());
        let known = talk.tool(&key, |old| {
            let state = old.state;
            *old = Tool { state, ..tool };
        });
        if !known {
            talk.add_at(Part::Tool(Box::new(new)), at);
        }
    }

    fn todo(&self, name: &str, input: &Value, talk: &mut Talk) {
        let state = |v: &Value| match v.as_str() {
            Some("in_progress") => Progress::Doing,
            Some("completed") => Progress::Done,
            _ => Progress::Todo,
        };
        match name {
            "TodoWrite" => {
                let all = input["todos"].as_array().into_iter().flatten().enumerate();
                let all = all.map(|(n, t)| Step {
                    id: n.to_string(),
                    text: text(&t["content"]),
                    state: state(&t["status"]),
                });
                let all = all.collect();
                talk.info(|i| i.todo = all);
            }
            "TaskUpdate" => {
                let id = text(&input["taskId"]);
                talk.info(|i| {
                    if input["status"] == "deleted" {
                        return i.todo.retain(|t| t.id != id);
                    }
                    if let Some(step) = i.todo.iter_mut().find(|t| t.id == id) {
                        if !input["status"].is_null() {
                            step.state = state(&input["status"]);
                        }
                        if let Some(subject) = input["subject"].as_str() {
                            step.text = subject.into();
                        }
                    }
                });
            }
            _ => {}
        }
    }

    fn user(&mut self, line: &Value, talk: &mut Talk, at: u64) {
        if !line["parent_tool_use_id"].is_null() {
            return;
        }
        let content = &line["message"]["content"];
        let result =
            if line["tool_use_result"].is_null() { &line["toolUseResult"] } else { &line["tool_use_result"] };
        for block in blocks(content).filter(|b| b["type"] == "tool_result") {
            self.result(block, result, talk);
        }
        let key = text(&line["uuid"]);
        if talk.user(&key).is_some() {
            talk.sent(&key, Sent::Seen);
            return;
        }
        // Lời do máy chèn vào, không phải bạn gõ.
        if ["isMeta", "isSynthetic", "isCompactSummary", "isVisibleInTranscriptOnly"]
            .iter()
            .any(|k| line[*k] == true)
        {
            return;
        }
        let said = match content.as_str() {
            Some(text) => text.to_owned(),
            None => {
                let parts =
                    blocks(content).filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str());
                parts
                    .filter(|t| !t.trim_start().starts_with("<system-reminder>"))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        };
        if let Some(out) = between(&said, "<local-command-stdout>", "</local-command-stdout>") {
            let out = plain(out);
            if !out.trim().is_empty() {
                talk.add_at(Part::Say { text: format!("```\n{}\n```", out.trim_end()), done: true }, at);
            }
            return;
        }
        if said.starts_with("[Request interrupted by user") {
            if self.replay {
                talk.add_at(Part::End { secs: 0, tokens: 0, cost: 0., stopped: true }, at);
            }
            return;
        }
        let pictures = blocks(content).filter(|b| b["type"] == "image").count();
        let said = match between(&said, "<command-name>", "</command-name>") {
            Some(name) => {
                let args = between(&said, "<command-args>", "</command-args>").unwrap_or_default();
                format!("{name} {args}").trim().to_owned()
            }
            None if said.trim_start().starts_with('<') || said.starts_with("Caveat:") => return,
            None => own_words(&said).to_owned(),
        };
        if said.trim().is_empty() && pictures == 0 {
            return;
        }
        // Câu do nơi khác gửi vào, hoặc đọc lại từ bản ghi.
        if self.replay {
            let images = vec![String::new(); pictures];
            talk.add_at(Part::User { key, text: said, images, state: Sent::Seen }, at);
        }
    }

    fn result(&mut self, block: &Value, result: &Value, talk: &mut Talk) {
        let key = text(&block["tool_use_id"]);
        let mut out = match block["content"].as_str() {
            Some(text) => text.to_owned(),
            None => {
                let part = |b: &Value| match b["type"].as_str() {
                    Some("image") => Some(t!("[image]").to_owned()),
                    Some("tool_reference") => b["tool_name"].as_str().map(str::to_owned),
                    _ => b["text"].as_str().map(str::to_owned),
                };
                blocks(&block["content"]).filter_map(part).collect::<Vec<_>>().join("\n")
            }
        };
        let failed = block["is_error"] == true;
        // Bấm dừng thì Claude cũng ghi câu này, nhưng đó không phải là bạn từ chối.
        let refused = failed && out.starts_with("The user doesn't want to proceed with this tool use");
        let cut = refused && talk.info.phase == Phase::Stopping;
        let denied = self.denied.remove(&key) || refused;
        if let Some(inner) = between(&out, "<tool_use_error>", "</tool_use_error>") {
            out = inner.to_owned();
        }
        let created = (result["task"]["id"].as_str(), result["task"]["subject"].as_str());
        if let (Some(id), Some(subject)) = created {
            let step = Step { id: id.into(), text: subject.into(), state: Progress::Todo };
            talk.info(|i| {
                if i.todo.iter().all(|t| t.state == Progress::Done) {
                    i.todo.clear();
                }
                i.todo.push(step);
            });
        }
        let real = look::patch(&result["structuredPatch"]);
        talk.tool(&key, |tool| {
            tool.state = match (denied, failed) {
                _ if cut => Ran::Stopped,
                (true, _) => Ran::Denied,
                (_, true) => Ran::Failed,
                _ => Ran::Done,
            };
            tool.output = match tool.kind {
                _ if denied => String::new(),
                // "File đã sửa" không nói thêm gì ngoài phần thay đổi đang hiện.
                Does::Edit if !failed => String::new(),
                _ => clip(plain(&out).trim_end()),
            };
            if let Some(real) = real {
                tool.diff = real;
            }
        });
    }

    fn system(&mut self, line: &Value, talk: &mut Talk) {
        let child = |talk: &mut Talk, id: &str, note: String| {
            talk.info(|i| {
                if let Some(child) = i.children.iter_mut().find(|c| c.id == id) {
                    child.note = note;
                }
            });
        };
        let task = text(&line["task_id"]);
        match line["subtype"].as_str().unwrap_or_default() {
            "init" => {
                let (session, model) = (text(&line["session_id"]), text(&line["model"]));
                talk.info(|i| {
                    i.session = Some(session);
                    i.using = model;
                });
            }
            "status" => match line["status"].as_str() {
                Some("compacting") => talk.doing(t!("Summarizing the chat to save space")),
                Some("requesting") => {
                    self.busy(talk);
                    talk.doing(t!("Thinking"));
                }
                _ => {}
            },
            "api_retry" => {
                let wait = line["retry_delay_ms"].as_u64().unwrap_or(0).div_ceil(1000);
                let why = match line["error_status"].as_u64() {
                    Some(529) => t!("Claude's servers are overloaded"),
                    Some(429) => t!("Sending faster than allowed"),
                    Some(500..) => t!("Claude's servers have an error"),
                    _ => t!("Network lost"),
                };
                let (now, all) = (&line["attempt"], &line["max_retries"]);
                talk.doing(t!("{why}, retry {now}/{all} in {wait} seconds"));
            }
            "compact_boundary" => {
                let before = line["compact_metadata"]["pre_tokens"].as_u64().unwrap_or(0);
                let after = line["compact_metadata"]["post_tokens"].as_u64();
                let size = after.map_or(String::new(), |n| t!(" to {}", thousands(n)));
                talk.note(
                    Tone::Info,
                    t!("Summarized the earlier part: {}{size} tokens", thousands(before)),
                    None,
                );
                if let Some(after) = after {
                    talk.info(|i| i.context.0 = after);
                }
            }
            // Lệnh thường cũng được báo như một việc; chỉ agent con và việc thật sự chạy nền mới đáng kể riêng.
            "task_started"
                if line["ambient"] != true
                    && (line["is_backgrounded"] == true || !line["subagent_type"].is_null()) =>
            {
                let name = text(&line["description"]);
                talk.info(|i| {
                    i.children.retain(|c| c.id != task);
                    i.children.push(Child { id: task, name, note: String::new(), since: status::now() });
                });
            }
            "task_progress" => {
                let note = line["summary"].as_str().or(line["last_tool_name"].as_str());
                child(talk, &task, note.unwrap_or_default().into());
            }
            "task_notification" => talk.info(|i| i.children.retain(|c| c.id != task)),
            "task_updated" => {
                if matches!(line["patch"]["status"].as_str(), Some("completed" | "failed" | "killed")) {
                    talk.info(|i| i.children.retain(|c| c.id != task));
                }
            }
            "background_tasks_changed" => {
                let now: Vec<String> = blocks(&line["tasks"]).map(|t| text(&t["task_id"])).collect();
                talk.info(|i| {
                    i.children.retain(|c| now.contains(&c.id));
                    for task in blocks(&line["tasks"]).filter(|t| t["ambient"] != true) {
                        let id = text(&task["task_id"]);
                        if i.children.iter().all(|c| c.id != id) {
                            let name = text(&task["description"]);
                            i.children.push(Child { id, name, note: String::new(), since: status::now() });
                        }
                    }
                });
            }
            "permission_denied" => {
                self.denied.insert(text(&line["tool_use_id"]));
                let why = line["decision_reason"].as_str().or(line["message"].as_str()).unwrap_or_default();
                talk.note(Tone::Warn, t!("Not allowed: {}", first_line(why)), None);
            }
            "local_command_output" => {
                let out = plain(&text(&line["content"]));
                talk.add(Part::Say { text: format!("```\n{}\n```", out.trim_end()), done: true });
            }
            "informational" if line["level"] == "warning" => {
                talk.note(Tone::Warn, text(&line["content"]), None);
            }
            "model_refusal_fallback" | "model_fallback" => {
                talk.note(Tone::Warn, text(&line["content"]), None);
            }
            _ => {}
        }
    }

    fn done(&mut self, line: &Value, talk: &mut Talk) {
        talk.settle();
        self.asks.clear();
        let total = line["total_cost_usd"].as_f64().unwrap_or(0.);
        let cost = (total - self.cost_before).max(0.);
        self.cost_before = total;
        let window = line["modelUsage"]
            .as_object()
            .and_then(|m| m.values().filter_map(|u| u["contextWindow"].as_u64()).max());
        if let Some(window) = window {
            self.window = window;
        }
        let stopped = talk.info.phase == Phase::Stopping || line["terminal_reason"] == "aborted_streaming";
        let failed = line["is_error"] == true && !stopped;
        let errors: Vec<String> =
            blocks(&line["errors"]).filter_map(|e| e.as_str().map(first_line)).collect();
        match line["subtype"].as_str().unwrap_or_default() {
            "error_max_turns" => {
                talk.note(Tone::Warn, t!("Reached the step limit, type “continue” to go on."), None)
            }
            "error_max_budget_usd" => talk.note(Tone::Warn, t!("Reached the spending limit."), None),
            _ if failed && !errors.is_empty() => talk.note(Tone::Bad, errors.join("\n"), Some(Fix::Retry)),
            _ => {}
        }
        let secs = (line["duration_ms"].as_u64().unwrap_or(0) / 1000) as u32;
        let tokens = line["usage"]["output_tokens"].as_u64().unwrap_or(0);
        // Vừa về trang trắng thì để nó trắng.
        if !talk.items.is_empty() {
            talk.add(Part::End { secs, tokens, cost, stopped });
        }
        talk.phase(Phase::Idle);
        talk.info(|i| {
            i.cost += cost;
            (i.failed, i.stopped) = (failed, stopped);
            if let Some(window) = window {
                i.context.1 = window;
            }
        });
    }

    fn asked(&mut self, line: &Value, talk: &mut Talk) -> Vec<Value> {
        let (id, request) = (text(&line["request_id"]), &line["request"]);
        match request["subtype"].as_str().unwrap_or_default() {
            "can_use_tool" => {}
            "elicitation" => {
                let server = text(&request["mcp_server_name"]);
                talk.note(
                    Tone::Warn,
                    t!("{server} wants to ask more, but chat does not support that yet, \
                     so it was declined."),
                    None,
                );
                return vec![Self::reply(&id, json!({"action": "decline"}))];
            }
            other => return vec![Self::refuse(&id, &t!("{other} is not supported"))],
        }
        let (name, input) = (text(&request["tool_name"]), request["input"].clone());
        let mut always = Vec::new();
        let what = match name.as_str() {
            "AskUserQuestion" => What::Questions(
                blocks(&input["questions"])
                    .map(|q| Question {
                        id: text(&q["question"]),
                        head: text(&q["header"]),
                        text: text(&q["question"]),
                        many: q["multiSelect"] == true,
                        options: blocks(&q["options"])
                            .map(|o| (text(&o["label"]), text(&o["description"])))
                            .collect(),
                        secret: false,
                    })
                    .collect(),
            ),
            "ExitPlanMode" => What::Plan(text(&input["plan"])),
            _ => {
                let tool = look::claude(&name, &input, &self.cwd);
                always = blocks(&request["permission_suggestions"]).cloned().collect();
                let why = request["decision_reason"].as_str().unwrap_or_default();
                let by_child = !request["agent_id"].is_null();
                What::Allow {
                    kind: tool.kind,
                    verb: format!(
                        "{}{}",
                        look::verb(tool.kind),
                        if by_child { t!(" (subagent)") } else { "" }
                    ),
                    about: if tool.input.is_empty() { tool.about } else { tool.input },
                    title: tool.title,
                    why: first_line(why),
                    diff: tool.diff,
                    always: scope(&always),
                    forever: false,
                }
            }
        };
        let item = talk.add(Part::Ask(Box::new(Ask { what, outcome: None })));
        self.asks.insert(item, Asked { request: id, tool: text(&request["tool_use_id"]), input, always });
        talk.phase(Phase::Waiting);
        Vec::new()
    }

    fn told(&mut self, line: &Value, talk: &mut Talk) -> Vec<Value> {
        let response = &line["response"];
        let wanted = self.pending.remove(response["request_id"].as_str().unwrap_or_default());
        let error = response["error"].as_str().map(first_line);
        match (wanted, error) {
            (Some(Wanted::Hello), None) => {
                let r = &response["response"];
                let models = blocks(&r["models"]).map(|m| Model {
                    id: text(&m["value"]),
                    label: text(&m["displayName"]),
                    about: text(&m["description"]),
                    efforts: blocks(&m["supportedEffortLevels"]).map(text).collect(),
                });
                let commands = blocks(&r["commands"]).map(|c| Command {
                    name: text(&c["name"]),
                    about: text(&c["description"]),
                    hint: text(&c["argumentHint"]),
                });
                talk.menu(super::Menu { models: models.collect(), commands: commands.collect() });
            }
            (Some(Wanted::Look(subject)), None) => {
                let r = &response["response"];
                talk.look(
                    subject,
                    Ok(|looks: &mut Looks| match subject {
                        Subject::Usage => looks.spent = Some(about::spent(r)),
                        Subject::Context => looks.filled = Some(about::filled(r)),
                        Subject::Mcp => looks.servers = Some(about::servers(r)),
                    }),
                );
            }
            (Some(Wanted::Look(subject)), Some(_)) => {
                let why = t!("This version of Claude is too old, update it and try again").to_owned();
                talk.look(subject, Err::<fn(&mut Looks), _>(why));
            }
            // Bản làm thật không kể tên file, nên hỏi thử trước để biết.
            (Some(Wanted::Preview(key)), None) if response["response"]["canRewind"] == true => {
                let names = blocks(&response["response"]["filesChanged"]);
                let names = names.map(|f| look::near(&text(f), &self.cwd)).collect();
                let request = json!({"subtype": "rewind_files", "user_message_id": key});
                return vec![self.control(Wanted::Rewind(names), request)];
            }
            (Some(Wanted::Rewind(names)), None) if response["response"]["canRewind"] == true => {
                let count = names.len();
                let more = if count > 4 { t!(" and {} more files", count - 4) } else { String::new() };
                let some = names[..count.min(4)].join(", ");
                talk.rewound = Some(Ok(match count {
                    0 => t!("There were no files to restore.").into(),
                    _ => t!("Restored {count} files to before that message: {some}{more}"),
                }));
            }
            (Some(Wanted::Preview(_) | Wanted::Rewind(_)), error) => {
                let why = error.unwrap_or_else(|| first_line(&text(&response["response"]["error"])));
                talk.rewound = Some(Err(t!("Claude could not restore the files: {why}")));
            }
            (Some(Wanted::Take { key, hurry }), None) if response["response"]["cancelled"] == true => {
                let kept = self.sent.remove(&key);
                let Some(mut again) = kept.filter(|_| hurry) else {
                    talk.sent(&key, Sent::Taken);
                    return Vec::new();
                };
                let new = new_key();
                again["uuid"] = new.as_str().into();
                if let Some(id) = talk.user(&key) {
                    talk.edit(id, |part| {
                        if let Part::User { key, .. } = part {
                            key.clone_from(&new);
                        }
                    });
                }
                // Ưu tiên "now" vẫn chờ công cụ đang chạy xong, nên phải dừng lượt này trước.
                talk.phase(Phase::Stopping);
                let stop = self.control(Wanted::Other, json!({"subtype": "interrupt"}));
                self.sent.insert(new, again.clone());
                return vec![stop, again];
            }
            (Some(Wanted::Mode), Some(e)) => {
                talk.note(Tone::Warn, t!("Could not change the permission mode: {e}"), None)
            }
            (Some(Wanted::Model), Some(e)) => {
                talk.note(Tone::Warn, t!("Could not change the model: {e}"), None)
            }
            (Some(Wanted::Hello), Some(e)) => talk.note(Tone::Bad, t!("Claude could not start: {e}"), None),
            _ => {}
        }
        Vec::new()
    }
}

impl Brain for Claude {
    fn hello(&mut self, _: &mut Talk) -> Vec<Value> {
        vec![self.control(Wanted::Hello, json!({"subtype": "initialize"}))]
    }

    fn hear(&mut self, line: &Value, talk: &mut Talk) -> Vec<Value> {
        let at = when(&line["timestamp"]).unwrap_or_else(status::now);
        match line["type"].as_str().unwrap_or_default() {
            "stream_event" if line["parent_tool_use_id"].is_null() => self.stream(&line["event"], talk),
            "assistant" => self.assistant(line, talk, at),
            "user" => self.user(line, talk, at),
            "system" => self.system(line, talk),
            "result" => self.done(line, talk),
            // `/clear` của chính Claude, hoặc một lệnh khác làm việc đó.
            "conversation_reset" => talk.wipe(),
            "command_lifecycle" => {
                let key = text(&line["command_uuid"]);
                match line["state"].as_str() {
                    Some("started" | "completed") => {
                        self.sent.remove(&key);
                        let waiting = talk.waiting().any(|(_, k)| k == key);
                        if waiting {
                            talk.sent(&key, Sent::Seen);
                        }
                        if line["state"] == "started" {
                            self.busy(talk);
                        }
                    }
                    Some("cancelled" | "discarded") if talk.waiting().any(|(_, k)| k == key) => {
                        // Rút lại theo ý bạn thì câu trả lời của yêu cầu đó lo phần còn lại.
                        let own = self
                            .pending
                            .values()
                            .any(|w| matches!(w, Wanted::Take { key: k, .. } if *k == key));
                        if !own {
                            talk.sent(&key, Sent::Failed(t!("Claude skipped this message").into()));
                        }
                    }
                    _ => {}
                }
            }
            "rate_limit_event" => limit(&line["rate_limit_info"], talk),
            "control_request" => return self.asked(line, talk),
            "control_response" => return self.told(line, talk),
            "control_cancel_request" => {
                let gone = self
                    .asks
                    .iter()
                    .find(|(_, a)| line["request_id"] == a.request.as_str())
                    .map(|(id, _)| *id);
                if let Some(item) = gone {
                    self.asks.remove(&item);
                    talk.answered(item, t!("No answer needed anymore"));
                }
            }
            _ => {}
        }
        Vec::new()
    }

    fn send(&mut self, key: &str, text: &str, images: &[(Picture, String)], _: &mut Talk) -> Vec<Value> {
        // `next`: agent đọc ở chỗ nghỉ gần nhất, giữa hai công cụ, chứ không bị cắt ngang.
        let said = Self::say(key, text, images);
        self.sent.insert(key.into(), said.clone());
        vec![said]
    }

    fn look(&mut self, subject: Subject, _: &mut Talk) -> Vec<Value> {
        let request = match subject {
            Subject::Usage => json!({"subtype": "get_usage", "skip_behaviors": true}),
            Subject::Context => json!({"subtype": "get_context_usage"}),
            Subject::Mcp => json!({"subtype": "mcp_status"}),
        };
        vec![self.control(Wanted::Look(subject), request)]
    }

    fn take(&mut self, key: &str, hurry: bool, _: &mut Talk) -> Vec<Value> {
        let wanted = Wanted::Take { key: key.into(), hurry };
        vec![self.control(wanted, json!({"subtype": "cancel_async_message", "message_uuid": key}))]
    }

    fn rewind(&mut self, key: &str, _files: bool, _: &mut Talk) -> Vec<Value> {
        let request = json!({"subtype": "rewind_files", "user_message_id": key, "dry_run": true});
        vec![self.control(Wanted::Preview(key.into()), request)]
    }

    fn stop(&mut self, _: &mut Talk) -> Vec<Value> {
        vec![self.control(Wanted::Other, json!({"subtype": "interrupt"}))]
    }

    fn answer(&mut self, item: ItemId, answer: Answer, talk: &mut Talk) -> Result<Vec<Value>, String> {
        let asked = self.asks.remove(&item).ok_or(t!("The agent is no longer waiting for this answer"))?;
        let allow = |input: Value, rules: Vec<Value>| {
            let mut body = json!({"behavior": "allow", "updatedInput": input, "toolUseID": asked.tool});
            if !rules.is_empty() {
                body["updatedPermissions"] = rules.into();
            }
            Self::reply(&asked.request, body)
        };
        let mut out = Vec::new();
        let outcome = match answer {
            Answer::Allow => {
                out.push(allow(asked.input, Vec::new()));
                t!("Allowed").to_owned()
            }
            Answer::AllowAlways => {
                // Chỉ trong phiên này: không lặng lẽ sửa file cài đặt của dự án.
                let rules = asked.always.into_iter().map(|mut rule| {
                    rule["destination"] = "session".into();
                    rule
                });
                out.push(allow(asked.input, rules.collect()));
                t!("Allowed for this session").to_owned()
            }
            Answer::Deny(why) => {
                self.denied.insert(asked.tool.clone());
                let what = match talk.get(item) {
                    Some(Part::Ask(ask)) => Some(&ask.what),
                    _ => None,
                };
                let why = why.trim();
                let (message, outcome) = match (what, why) {
                    (Some(What::Questions(_)), "") => {
                        ("The user skipped these questions.".to_owned(), t!("Skipped").to_owned())
                    }
                    (Some(What::Questions(_)), why) => (
                        format!("The user skipped these questions and said instead: {why}"),
                        t!("Skipped: {why}"),
                    ),
                    (Some(What::Plan(_)), "") => {
                        ("The user did not approve this plan.".to_owned(), t!("Not approved yet").to_owned())
                    }
                    (Some(What::Plan(_)), why) => {
                        (format!("The user wants changes to the plan: {why}"), t!("Asked for changes: {why}"))
                    }
                    (_, "") => ("The user denied this action.".to_owned(), t!("Denied").to_owned()),
                    (_, why) => (format!("The user denied this action and said: {why}"), t!("Denied: {why}")),
                };
                let body = json!({"behavior": "deny", "message": message, "toolUseID": asked.tool});
                out.push(Self::reply(&asked.request, body));
                outcome
            }
            Answer::Choices(picked) => {
                let mut input = asked.input;
                let answers = picked.iter().map(|(q, a)| (q.clone(), Value::from(a.join(", "))));
                input["answers"] = Value::Object(answers.collect());
                out.push(allow(input, Vec::new()));
                said(&picked, talk.get(item))
            }
            Answer::Go(mode) => {
                out.push(allow(asked.input, Vec::new()));
                talk.info(|i| i.mode = mode);
                out.extend(self.set_mode(talk));
                t!("Plan approved").to_owned()
            }
        };
        talk.answered(item, outcome);
        Ok(out)
    }

    fn set_model(&mut self, talk: &mut Talk) -> Vec<Value> {
        let model = talk.info.model.clone();
        vec![self.control(Wanted::Model, json!({"subtype": "set_model", "model": model}))]
    }

    fn set_effort(&mut self, talk: &mut Talk) -> Vec<Value> {
        let settings = json!({"effortLevel": talk.info.effort});
        vec![self.control(Wanted::Model, json!({"subtype": "apply_flag_settings", "settings": settings}))]
    }

    fn set_mode(&mut self, talk: &mut Talk) -> Vec<Value> {
        let Some(mode) = mode_name(talk.info.mode) else { return Vec::new() };
        vec![self.control(Wanted::Mode, json!({"subtype": "set_permission_mode", "mode": mode}))]
    }
}

pub fn mode_name(mode: Mode) -> Option<&'static str> {
    Some(match mode {
        Mode::Own => return None,
        Mode::Ask => "default",
        Mode::Edits => "acceptEdits",
        Mode::Plan => "plan",
        Mode::Auto => "auto",
        Mode::Full => "bypassPermissions",
    })
}

/// Tuỳ chọn dòng lệnh lúc bật.
pub fn flags(info: &Info, resume: bool, new_session: &str) -> Vec<String> {
    let mut out: Vec<String> = [
        "--output-format",
        "stream-json",
        "--input-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--replay-user-messages",
        "--permission-prompt-tool",
        "stdio",
    ]
    .map(str::to_owned)
    .into();
    fn put(out: &mut Vec<String>, name: &str, value: &str) {
        out.extend([name.to_owned(), value.to_owned()]);
    }
    match (&info.back, &info.session) {
        // Vừa quay ngược: rẽ ra phiên mới từ đúng chỗ đó, phiên cũ còn nguyên.
        (Some((old, point)), _) if !resume => {
            put(&mut out, "--resume", old);
            put(&mut out, "--resume-session-at", point);
            put(&mut out, "--session-id", new_session);
            out.push("--fork-session".into());
        }
        (_, Some(id)) if resume => put(&mut out, "--resume", id),
        _ => put(&mut out, "--session-id", new_session),
    }
    if let Some(model) = &info.model {
        put(&mut out, "--model", model);
    }
    if let Some(effort) = &info.effort {
        put(&mut out, "--effort", effort);
    }
    match info.mode {
        Mode::Full => out.push("--dangerously-skip-permissions".into()),
        Mode::Ask => put(&mut out, "--permission-mode", "manual"),
        mode => {
            if let Some(name) = mode_name(mode) {
                put(&mut out, "--permission-mode", name);
            }
        }
    }
    out
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let rest = &text[text.find(open)? + open.len()..];
    Some(&rest[..rest.find(close).unwrap_or(rest.len())])
}

/// Bỏ mã màu của terminal.
pub(super) fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            if c != '\r' {
                out.push(c);
            }
            continue;
        }
        match chars.next() {
            Some('[') => drop(chars.find(|c| ('@'..='~').contains(c))),
            Some(']') => drop(chars.find(|c| *c == '\x07' || *c == '\x1b')),
            _ => {}
        }
    }
    out
}

pub(super) fn thousands(n: u64) -> String {
    if n < 1000 { n.to_string() } else { format!("{}k", (n + 500) / 1000) }
}

/// Tóm lại những gì đã chọn, theo thứ tự câu hỏi.
pub(super) fn said(picked: &BTreeMap<String, Vec<String>>, asked: Option<&Part>) -> String {
    let Some(Part::Ask(ask)) = asked else { return String::new() };
    let What::Questions(all) = &ask.what else { return String::new() };
    let all: Vec<String> = all.iter().filter_map(|q| picked.get(&q.id)).map(|a| a.join(", ")).collect();
    if all.is_empty() { t!("Skipped").into() } else { all.join(" · ") }
}

/// "Luôn cho phép" thì cho phép những gì, nói rõ ra.
fn scope(rules: &[Value]) -> Option<String> {
    let one = |r: &Value| -> Option<String> {
        match r["type"].as_str()? {
            "addRules" => {
                let named = blocks(&r["rules"]).map(|rule| match rule["ruleContent"].as_str() {
                    Some(what) if !what.is_empty() => what.to_owned(),
                    _ => t!("every use of {}", text(&rule["toolName"])),
                });
                Some(named.collect::<Vec<_>>().join(", "))
            }
            "setMode" if r["mode"] == "acceptEdits" => Some(t!("every file edit").into()),
            "setMode" => Some(t!("{} mode", text(&r["mode"]))),
            "addDirectories" => {
                let dirs = blocks(&r["directories"]).filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
                Some(t!("folder {dirs}"))
            }
            _ => None,
        }
    };
    let all: Vec<String> = rules.iter().filter_map(one).filter(|s| !s.is_empty()).collect();
    (!all.is_empty()).then(|| all.join(" · "))
}

fn trouble(error: &str, said: &str) -> (Tone, String, Option<Fix>) {
    let said = first_line(said);
    let with = |head: &str| if said.is_empty() { head.to_owned() } else { format!("{head} ({said})") };
    match error {
        "authentication_failed"
        | "oauth_org_not_allowed"
        | "cloud_credential_error"
        | "verification_required" => {
            // Lời của Claude ở đây chỉ dẫn gõ lệnh, mà nút bên cạnh đã làm việc đó.
            let text = t!("Claude is not signed in, or the sign-in has expired. If you use another \
             account, change the command in Settings › Agents, for example: \
             CLAUDE_CONFIG_DIR=~/.claude-other claude");
            (Tone::Bad, text.into(), Some(Fix::SignIn))
        }
        "billing_error" | "account_on_hold" => {
            (Tone::Bad, with(t!("The Claude account has a billing problem.")), None)
        }
        "rate_limit" => (Tone::Warn, with(t!("Claude usage limit reached.")), Some(Fix::Retry)),
        "overloaded" => (Tone::Warn, with(t!("Claude's servers are overloaded.")), Some(Fix::Retry)),
        "model_not_found" => {
            (Tone::Bad, with(t!("This account cannot use this model, please choose another.")), None)
        }
        "max_output_tokens" => (Tone::Warn, t!("The answer was too long and was cut off.").into(), None),
        _ => (
            Tone::Bad,
            if said.is_empty() { t!("Claude reported an error.").into() } else { said },
            Some(Fix::Retry),
        ),
    }
}

fn limit(info: &Value, talk: &mut Talk) {
    let name = match info["rateLimitType"].as_str() {
        Some("five_hour") => t!("5-hour limit"),
        Some(kind) if kind.starts_with("seven_day") => t!("weekly limit"),
        _ => t!("usage limit"),
    };
    let at = info["resetsAt"].as_u64().unwrap_or(0);
    let left = at.saturating_sub(status::now()) / 60;
    let when = match (left / 60, left % 60) {
        (0, 0) => String::new(),
        (0, m) => t!(", resets in {m} min"),
        (h, m) if h < 24 => t!(", resets in {h} h {m} min"),
        (h, _) => t!(", resets in {} days", h.div_ceil(24)),
    };
    let text = match info["status"].as_str() {
        Some("rejected") => {
            talk.info(|i| i.until = at);
            t!("Used up the {name}{when}.")
        }
        Some("allowed_warning") => match info["utilization"].as_f64() {
            Some(used) => t!("Used {:.0}% of the {name}{when}.", used * 100.),
            None => t!("Close to the {name}{when}."),
        },
        _ => return,
    };
    // Tin này lặp lại ở mọi lượt; nói một lần là đủ.
    let head = |t: &str| t.split([',', '%']).next().unwrap_or_default().to_owned();
    let told = talk
        .items
        .iter()
        .rev()
        .take(40)
        .any(|i| matches!(&i.part, Part::Note { text: t, .. } if head(t) == head(&text)));
    if !told {
        talk.note(Tone::Warn, text, None);
    }
}

/// `2026-12-26T20:16:11.572Z` → giây Unix.
pub(super) fn when(stamp: &Value) -> Option<u64> {
    let s = stamp.as_str()?;
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    // Đếm ngày theo lịch Gregory, năm bắt đầu từ tháng Ba cho khỏi vướng ngày nhuận.
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d - 1 - 719_468;
    u64::try_from(days * 86_400 + n(11..13)? * 3600 + n(14..16)? * 60 + n(17..19)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_timestamps() {
        assert_eq!(when(&"1970-01-01T00:00:00Z".into()), Some(0));
        assert_eq!(when(&"2024-02-29T12:30:15.5Z".into()), Some(1_709_209_815));
        assert_eq!(when(&"hôm qua".into()), None);
    }

    fn talk(lines: &[Value]) -> (Claude, Talk) {
        let (mut c, mut t) = (Claude::new("/du/an"), Talk::default());
        for line in lines {
            c.hear(line, &mut t);
        }
        (c, t)
    }

    fn ask(tool: &str, input: Value) -> Value {
        json!({"type": "control_request", "request_id": "r1", "request": {
            "subtype": "can_use_tool", "tool_name": tool, "input": input, "tool_use_id": "t1",
            "permission_suggestions": [{"type": "addRules", "destination": "localSettings", "behavior": "allow",
                "rules": [{"toolName": "Bash", "ruleContent": "npm test:*"}]}],
        }})
    }

    fn answered(text: &str, extra: &str, value: Value) -> Value {
        let mut line = json!({"type": "assistant", "message": {"model": "<synthetic>",
            "content": [{"type": "text", "text": text}]}});
        line[extra] = value;
        line
    }

    #[test]
    fn a_command_without_a_screen_here_offers_the_terminal() {
        let none = json!({"kind": "unavailable_headless"});
        let (_, t) =
            talk(&[answered("/hooks isn't available in this environment.", "local_command_outcome", none)]);
        let Part::Note { text, fix, .. } = &t.items[0].part else { panic!("{:?}", t.items) };
        assert!(text.starts_with("/hooks ") && *fix == Some(Fix::Open), "{text}");
    }

    #[test]
    fn columns_meant_for_a_terminal_stay_in_line() {
        let ran = json!({"command": "config", "args": ""});
        let (_, t) = talk(&[answered("a   1\nbb  2", "local_command_run", ran)]);
        assert!(matches!(&t.items[0].part, Part::Say { text, .. } if text == "```\na   1\nbb  2\n```"));
    }

    #[test]
    fn a_reset_by_the_agent_leaves_a_blank_page() {
        let said = answered("chào", "x", Value::Null);
        let end = json!({"type": "result", "subtype": "success", "duration_ms": 1200});
        let (_, t) = talk(&[said, json!({"type": "conversation_reset"}), end]);
        assert!(t.items.is_empty(), "{:?}", t.items);
    }

    #[test]
    fn always_allow_never_touches_project_settings() {
        let (mut c, mut t) = talk(&[ask("Bash", json!({"command": "npm test"}))]);
        assert_eq!(t.info.phase, Phase::Waiting);
        let item = t.open_ask().unwrap();
        let out = c.answer(item, Answer::AllowAlways, &mut t).unwrap();
        let sent = &out[0]["response"]["response"];
        assert_eq!(sent["behavior"], "allow");
        assert_eq!(sent["updatedPermissions"][0]["destination"], "session");
        assert_eq!(t.info.phase, Phase::Working);
        assert!(
            c.answer(item, Answer::Allow, &mut t).is_err(),
            "trả lời hai lần thì lần sau không được gửi đi"
        );
    }

    #[test]
    fn a_withdrawn_question_closes_itself() {
        let gone = json!({"type": "control_cancel_request", "request_id": "r1"});
        let (_, t) = talk(&[ask("Bash", json!({"command": "ls"})), gone]);
        assert_eq!(t.open_ask(), None);
        assert_eq!(t.info.phase, Phase::Working);
    }

    #[test]
    fn a_denied_tool_is_not_a_failed_one() {
        let start = json!({"type": "assistant", "message": {"id": "m", "content": [
            {"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "rm x"}}]}});
        let (mut c, mut t) = talk(&[start, ask("Bash", json!({"command": "rm x"}))]);
        let item = t.open_ask().unwrap();
        c.answer(item, Answer::Deny("để đó".into()), &mut t).unwrap();
        c.hear(
            &json!({"type": "user", "message": {"content": [
            {"type": "tool_result", "tool_use_id": "t1", "is_error": true, "content": "để đó"}]}}),
            &mut t,
        );
        assert!(matches!(&t.items[0].part, Part::Tool(x) if x.state == Ran::Denied));
    }

    #[test]
    fn a_message_read_late_moves_below_what_came_before_it() {
        let mut c = Claude::new("/");
        let mut t = Talk::default();
        t.add(Part::User { key: "a".into(), text: "hai".into(), images: vec![], state: Sent::Waiting });
        t.add(Part::Say { text: "đang làm một".into(), done: true });
        c.hear(&json!({"type": "command_lifecycle", "command_uuid": "a", "state": "started"}), &mut t);
        assert!(matches!(&t.items[1].part, Part::User { state: Sent::Seen, .. }));
        assert_eq!(t.items.len(), 2);
        assert!(t.take().contains(&Change::Gone(0)));
    }

    #[test]
    fn the_same_limit_is_told_once() {
        let near = |used: f64| {
            json!({"type": "rate_limit_event", "rate_limit_info": {
            "status": "rejected", "rateLimitType": "five_hour", "utilization": used, "resetsAt": status::now() + 7000}})
        };
        let (_, t) = talk(&[near(1.), near(1.)]);
        assert_eq!(t.items.len(), 1);
        assert!(
            matches!(&t.items[0].part, Part::Note { text, .. } if text.starts_with("Used up the 5-hour limit, resets in 1 h"))
        );
    }

    #[test]
    fn a_task_list_follows_what_the_agent_reports() {
        let call = |id: &str, name: &str, input: Value| {
            json!({"type": "assistant", "message": {"id": id, "content": [
                {"type": "tool_use", "id": id, "name": name, "input": input}]}})
        };
        let made = |id: &str, n: &str| {
            json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": id, "content": ""}]},
                "tool_use_result": {"task": {"id": n, "subject": format!("Bước {n}")}}})
        };
        let (_, t) = talk(&[
            call("a", "TaskCreate", json!({})),
            made("a", "1"),
            call("b", "TaskCreate", json!({})),
            made("b", "2"),
            call("c", "TaskUpdate", json!({"taskId": "1", "status": "completed"})),
        ]);
        let steps: Vec<_> = t.info.todo.iter().map(|s| (s.text.as_str(), s.state)).collect();
        assert_eq!(steps, [("Bước 1", Progress::Done), ("Bước 2", Progress::Todo)]);
        let (_, t) =
            talk(&[call("a", "TodoWrite", json!({"todos": [{"content": "x", "status": "in_progress"}]}))]);
        assert_eq!(t.info.todo[0].state, Progress::Doing);
    }

    #[test]
    fn terminal_colours_are_dropped() {
        assert_eq!(plain("\x1b[1;32mxong\x1b[0m\r\n\x1b]0;tên\x07hết"), "xong\nhết");
    }
}
