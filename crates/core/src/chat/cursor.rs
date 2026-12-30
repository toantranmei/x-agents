//! Cursor ở chế độ `cursor-agent acp`: Agent Client Protocol, JSON-RPC mỗi dòng một tin, cộng vài việc riêng của
//! Cursor. Cách nó cư xử thật thì học từ tài liệu của Cursor và từ mã của Orca.

use super::claude::{plain, said};
use super::*;
use serde_json::json;
use std::collections::HashMap;
use std::time::Instant;
use x_agents_lang::t;

/// Cursor gọi một câu hỏi là "xin phép" khi nó không hỏi thẳng được; lựa chọn này là dấu để nhận ra.
const SKIP: &str = "__ask_question_skip__";

#[derive(Default)]
pub struct Cursor {
    cwd: String,
    brief: String,
    servers: Value,
    next: u64,
    pending: HashMap<u64, Wanted>,
    session: Option<String>,
    /// Phiên đã mở và các lựa chọn đã đặt xong, nhận câu hỏi được rồi.
    ready: bool,
    /// Đang nghe đọc lại phiên cũ.
    replay: Replay,
    answered: bool,
    can_load: bool,
    can_see: bool,
    mode: String,
    options: Vec<Value>,
    /// Lựa chọn vừa đặt gần nhất, để không xin đi xin lại một thứ nó không cho.
    tried: Vec<(String, String)>,
    /// Câu chờ tới lượt: giao thức này mỗi lúc chỉ nhận một câu.
    held: Vec<Held>,
    running: Option<Instant>,
    /// Lời hoặc suy nghĩ đang chảy về.
    open: Option<ItemId>,
    tools: HashMap<String, ItemId>,
    asks: HashMap<ItemId, Asked>,
}

#[derive(Default, PartialEq)]
enum Replay {
    #[default]
    No,
    /// Sổ đang trống nên ghi lại.
    Keep,
    /// Sổ đã có đủ rồi.
    Drop,
}

struct Held {
    key: String,
    prompt: Value,
}

struct Asked {
    request: Value,
    kind: Sort,
}

enum Sort {
    Approve(Vec<Value>),
    /// Câu hỏi núp trong lời xin phép.
    Pick(Vec<Value>),
    Questions(Vec<Value>),
    Plan,
}

enum Wanted {
    Hello,
    Models,
    Open,
    Option,
    Mode,
    Turn(String),
}

impl Cursor {
    pub fn new(cwd: &str) -> Self {
        Self { cwd: cwd.into(), servers: json!([]), ..Self::default() }
    }

    /// Cursor không có chỗ cho lời dặn riêng, nên nó đi kèm câu đầu tiên của phiên.
    pub fn briefed(mut self, brief: &str, tools: Value) -> Self {
        self.brief = brief.into();
        self.servers = tools;
        self
    }

    fn call(&mut self, wanted: Wanted, method: &str, params: Value) -> Value {
        self.next += 1;
        self.pending.insert(self.next, wanted);
        json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params})
    }

    fn reply(id: &Value, result: Value) -> Value {
        json!({"jsonrpc": "2.0", "id": id, "result": result})
    }

    fn told(&mut self, line: &Value, talk: &mut Talk) -> Vec<Value> {
        let Some(wanted) = line["id"].as_u64().and_then(|id| self.pending.remove(&id)) else {
            return Vec::new();
        };
        let (error, result) = (&line["error"], &line["result"]);
        let why = first_line(error["data"]["message"].as_str().unwrap_or(&text(&error["message"])));
        match wanted {
            Wanted::Hello if error.is_null() => {
                self.answered = true;
                let can = &result["agentCapabilities"];
                self.can_load = can["loadSession"] == true;
                self.can_see = can["promptCapabilities"]["image"] == true;
                let mut out = vec![self.call(Wanted::Models, "cursor/list_available_models", json!({}))];
                let mut params = json!({"cwd": self.cwd, "mcpServers": self.servers});
                // Không gọi `authenticate`: chưa đăng nhập thì nó tự mở trình duyệt rồi treo ở đó.
                out.push(match talk.info.session.clone().filter(|_| self.can_load) {
                    Some(old) => {
                        self.replay = if talk.items.iter().any(|i| matches!(i.part, Part::Say { .. })) {
                            Replay::Drop
                        } else {
                            Replay::Keep
                        };
                        params["sessionId"] = old.as_str().into();
                        self.session = Some(old);
                        self.call(Wanted::Open, "session/load", params)
                    }
                    None => self.call(Wanted::Open, "session/new", params),
                });
                return out;
            }
            Wanted::Hello | Wanted::Open if !error.is_null() => {
                self.replay = Replay::No;
                talk.phase(Phase::Idle);
                talk.info(|i| i.failed = true);
                let signed_out = error["code"] == -32000 || why.to_lowercase().contains("authentic");
                let (text, fix) = if signed_out {
                    (t!("Cursor is not signed in.").to_owned(), Fix::SignIn)
                } else {
                    (t!("Cursor could not open the session: {why}"), Fix::Retry)
                };
                for held in std::mem::take(&mut self.held) {
                    talk.sent(&held.key, Sent::Failed(text.clone()));
                }
                talk.note(Tone::Bad, text, Some(fix));
            }
            Wanted::Open => {
                if let Some(id) = result["sessionId"].as_str() {
                    self.session = Some(id.into());
                }
                self.close(talk);
                self.replay = Replay::No;
                self.mode = text(&result["modes"]["currentModeId"]);
                self.options = blocks(&result["configOptions"]).cloned().collect();
                let session = self.session.clone();
                talk.info(|i| i.session = session);
                return self.settle(talk);
            }
            Wanted::Models if error.is_null() => {
                let models = blocks(&result["models"]).map(|m| {
                    let efforts = blocks(&m["configOptions"]).find(|o| o["category"] == "thought_level");
                    Model {
                        id: text(&m["value"]),
                        label: text(&m["name"]),
                        about: text(&m["description"]),
                        efforts: efforts.map(choices).unwrap_or_default().into_iter().map(|c| c.0).collect(),
                    }
                });
                let menu = super::Menu { models: models.collect(), commands: talk.menu.commands.clone() };
                talk.menu(menu);
            }
            Wanted::Option => {
                if error.is_null() {
                    self.options = blocks(&result["configOptions"]).cloned().collect();
                } else {
                    talk.note(Tone::Warn, t!("Cursor did not accept this choice: {why}"), None);
                }
                return self.settle(talk);
            }
            Wanted::Mode => {
                if !error.is_null() {
                    talk.note(Tone::Warn, t!("Cursor could not change the mode: {why}"), None);
                }
                return self.settle(talk);
            }
            Wanted::Turn(key) => {
                let secs = self.running.take().map_or(0, |t| t.elapsed().as_secs() as u32);
                self.close(talk);
                self.asks.clear();
                talk.settle();
                let stopped = result["stopReason"] == "cancelled";
                if !error.is_null() {
                    talk.sent(&key, Sent::Seen);
                    talk.note(Tone::Bad, t!("Cursor reported an error: {why}"), Some(Fix::Retry));
                } else if result["stopReason"] == "refusal" {
                    talk.note(Tone::Warn, t!("Cursor refused to answer this message."), None);
                } else if result["stopReason"] == "max_tokens" {
                    talk.note(Tone::Warn, t!("The answer was cut off at the maximum length."), None);
                }
                talk.add(Part::End { secs, tokens: 0, cost: 0., stopped });
                talk.phase(Phase::Idle);
                let failed = !error.is_null();
                talk.info(|i| (i.failed, i.stopped) = (failed, stopped));
                return self.settle(talk);
            }
            Wanted::Hello | Wanted::Models => {}
        }
        Vec::new()
    }

    fn option(&self, category: &str) -> Option<&Value> {
        self.options.iter().find(|o| o["category"] == category)
    }

    /// Đưa chế độ, model và mức suy nghĩ về đúng thứ bạn chọn, từng cái một: đổi model thì danh sách mức cũng đổi
    /// theo. Xong hết mới gửi câu đang chờ.
    fn settle(&mut self, talk: &mut Talk) -> Vec<Value> {
        let Some(session) = self.session.clone() else { return Vec::new() };
        if self.running.is_some() {
            return Vec::new();
        }
        let mode = if talk.info.mode == Mode::Plan { "plan" } else { "agent" };
        if !self.mode.is_empty() && self.mode != mode && self.attempt("mode", mode) {
            self.mode = mode.into();
            return vec![self.call(
                Wanted::Mode,
                "session/set_mode",
                json!({"sessionId": session, "modeId": mode}),
            )];
        }
        let wanted = [("model", talk.info.model.clone()), ("thought_level", talk.info.effort.clone())];
        for (category, value) in wanted {
            let (Some(value), Some(option)) = (value, self.option(category)) else { continue };
            let offered = choices(option).iter().any(|c| c.0 == value);
            let id = text(&option["id"]);
            if offered && option["currentValue"] != value.as_str() && self.attempt(&id, &value) {
                let params = json!({"sessionId": session, "configId": id, "value": value});
                return vec![self.call(Wanted::Option, "session/set_config_option", params)];
            }
        }
        self.tried.clear();
        self.ready = true;
        if let Some(option) = self.option("model") {
            let now = &option["currentValue"];
            let name = choices(option).into_iter().find(|c| *now == c.0.as_str()).map(|c| c.1);
            let name = name.unwrap_or_else(|| text(now));
            talk.info(|i| i.using = name);
        }
        if talk.info.phase == Phase::Starting && self.held.is_empty() {
            talk.phase(Phase::Idle);
        }
        self.release(talk)
    }

    fn attempt(&mut self, id: &str, value: &str) -> bool {
        let new = (id.to_owned(), value.to_owned());
        let first = !self.tried.contains(&new);
        self.tried.push(new);
        first
    }

    fn release(&mut self, talk: &mut Talk) -> Vec<Value> {
        if !self.ready || self.running.is_some() || self.held.is_empty() {
            return Vec::new();
        }
        let mut held = self.held.remove(0);
        let brief = std::mem::take(&mut self.brief);
        let new = !talk.items.iter().any(|i| matches!(i.part, Part::Say { .. }));
        if new
            && !brief.is_empty()
            && let Some(parts) = held.prompt.as_array_mut()
        {
            parts.insert(0, json!({"type": "text", "text": brief}));
        }
        self.running = Some(Instant::now());
        talk.sent(&held.key, Sent::Seen);
        talk.phase(Phase::Working);
        talk.doing(t!("Thinking"));
        let params = json!({"sessionId": self.session, "prompt": held.prompt});
        vec![self.call(Wanted::Turn(held.key), "session/prompt", params)]
    }

    /// Khép lại mẩu đang chảy, vì thứ tới sau không còn thuộc về nó.
    fn close(&mut self, talk: &mut Talk) {
        let Some(id) = self.open.take() else { return };
        talk.edit(id, |part| {
            if let Part::Say { done, .. } | Part::Think { done, .. } = part {
                *done = true;
            }
        });
    }

    fn flow(&mut self, new: &str, think: bool, talk: &mut Talk) {
        let same = |p: &Part| matches!((p, think), (Part::Say { .. }, false) | (Part::Think { .. }, true));
        if let Some(id) = self.open
            && talk.get(id).is_some_and(same)
        {
            return talk.more(id, new);
        }
        self.close(talk);
        if new.trim().is_empty() {
            return;
        }
        let new = new.trim_start().to_owned();
        if self.replay == Replay::No {
            talk.doing(if think { t!("Thinking") } else { t!("Writing") });
        }
        self.open = Some(talk.add(if think {
            Part::Think { text: new, done: false, secs: 0 }
        } else {
            Part::Say { text: new, done: false }
        }));
    }

    fn update(&mut self, u: &Value, talk: &mut Talk) {
        let kind = u["sessionUpdate"].as_str().unwrap_or_default();
        let old = matches!(
            kind,
            "agent_message_chunk"
                | "agent_thought_chunk"
                | "user_message_chunk"
                | "tool_call"
                | "tool_call_update"
        );
        if old && self.replay == Replay::Drop {
            return;
        }
        match kind {
            "agent_message_chunk" => {
                self.flow(u["content"]["text"].as_str().unwrap_or_default(), false, talk)
            }
            "agent_thought_chunk" => self.flow(u["content"]["text"].as_str().unwrap_or_default(), true, talk),
            "user_message_chunk" if self.replay == Replay::Keep => {
                let new = own_words(u["content"]["text"].as_str().unwrap_or_default()).to_owned();
                self.close(talk);
                if !new.trim().is_empty() {
                    talk.add(Part::User { key: new_key(), text: new, images: vec![], state: Sent::Seen });
                }
            }
            "tool_call" | "tool_call_update" => {
                self.close(talk);
                self.tool(u, talk);
            }
            "plan" => {
                let steps = blocks(&u["entries"]).enumerate().map(|(n, e)| step(n.to_string(), e));
                let steps = steps.collect();
                talk.info(|i| i.todo = steps);
            }
            "available_commands_update" => {
                let commands = blocks(&u["availableCommands"]).map(|c| Command {
                    name: text(&c["name"]),
                    about: text(&c["description"]),
                    hint: text(&c["input"]["hint"]),
                });
                let menu = super::Menu { models: talk.menu.models.clone(), commands: commands.collect() };
                talk.menu(menu);
            }
            "current_mode_update" => {
                self.mode = text(&u["currentModeId"]);
                // Nó tự ra khỏi chế độ kế hoạch thì nút của bạn cũng phải theo.
                match (self.mode.as_str(), talk.info.mode) {
                    ("plan", _) => talk.info(|i| i.mode = Mode::Plan),
                    (_, Mode::Plan) => talk.info(|i| i.mode = Mode::Own),
                    _ => {}
                }
            }
            "config_option_update" => self.options = blocks(&u["configOptions"]).cloned().collect(),
            "session_info_update" => {
                let title = first_line(&text(&u["title"]));
                if !title.is_empty() && talk.info.title.is_empty() {
                    talk.info(|i| i.title = title);
                }
            }
            "usage_update" => {
                let n = |k: &str| u[k].as_u64().unwrap_or(0);
                let used = (n("used"), n("size"));
                talk.info(|i| i.context = used);
            }
            _ => {}
        }
    }

    fn tool(&mut self, u: &Value, talk: &mut Talk) {
        let key = text(&u["toolCallId"]);
        let id = match self.tools.get(&key) {
            Some(id) => *id,
            None => {
                let id = talk.add(Part::Tool(Box::new(Tool { key: key.clone(), ..Tool::default() })));
                self.tools.insert(key, id);
                id
            }
        };
        let (cwd, stopping) = (self.cwd.clone(), talk.info.phase == Phase::Stopping);
        talk.edit(id, |part| {
            if let Part::Tool(tool) = part {
                fill(tool, u, &cwd, stopping);
            }
        });
        if self.replay == Replay::No
            && let Some(Part::Tool(tool)) = talk.get(id)
            && tool.state == Ran::Running
        {
            let doing = look::doing(tool);
            talk.doing(doing);
        }
    }

    fn asked(&mut self, line: &Value, talk: &mut Talk) -> Vec<Value> {
        let (id, p) = (line["id"].clone(), &line["params"]);
        self.close(talk);
        let (what, kind) = match line["method"].as_str().unwrap_or_default() {
            "session/request_permission" => {
                let options: Vec<Value> = blocks(&p["options"]).cloned().collect();
                let call = &p["toolCall"];
                if options.iter().any(|o| o["optionId"] == SKIP) {
                    let inner = blocks(&call["content"]).find_map(|c| c["content"]["text"].as_str());
                    let question = Question {
                        id: "0".into(),
                        head: String::new(),
                        text: inner.map_or_else(|| text(&call["title"]), str::to_owned),
                        many: false,
                        options: options
                            .iter()
                            .filter(|o| o["optionId"] != SKIP)
                            .map(|o| (text(&o["name"]), String::new()))
                            .collect(),
                        secret: false,
                    };
                    (What::Questions(vec![question]), Sort::Pick(options))
                } else {
                    let known = self.tools.get(&text(&call["toolCallId"])).and_then(|id| talk.get(*id));
                    let mut tool = match known {
                        Some(Part::Tool(tool)) => (**tool).clone(),
                        _ => Tool::default(),
                    };
                    fill(&mut tool, call, &self.cwd, false);
                    let own = match talk.info.mode {
                        Mode::Full => true,
                        Mode::Edits => tool.kind == Does::Edit,
                        _ => false,
                    };
                    if let Some(yes) = option_of(&options, "allow_once").filter(|_| own) {
                        return vec![Self::reply(&id, picked(yes))];
                    }
                    let always = options.iter().find(|o| o["kind"] == "allow_always");
                    let what = What::Allow {
                        kind: tool.kind,
                        verb: look::verb(tool.kind).into(),
                        title: tool.title,
                        about: tool.about,
                        why: String::new(),
                        diff: tool.diff,
                        always: always.map(|o| text(&o["name"])),
                        // Cursor ghi vào danh sách cho phép của nó, không chỉ nhớ trong phiên.
                        forever: true,
                    };
                    (what, Sort::Approve(options))
                }
            }
            "cursor/ask_question" => {
                let all: Vec<Value> = blocks(&p["questions"]).cloned().collect();
                let shown = all.iter().map(|q| Question {
                    id: text(&q["id"]),
                    head: text(&p["title"]),
                    text: text(&q["prompt"]),
                    many: q["allowMultiple"] == true,
                    options: blocks(&q["options"]).map(|o| (text(&o["label"]), String::new())).collect(),
                    secret: false,
                });
                (What::Questions(shown.collect()), Sort::Questions(all))
            }
            "cursor/create_plan" => {
                let plan = [&p["plan"], &p["overview"]].into_iter().map(text).find(|t| !t.trim().is_empty());
                let steps: Vec<Step> = blocks(&p["todos"]).map(|t| step(text(&t["id"]), t)).collect();
                talk.info(|i| i.todo = steps);
                (
                    What::Plan(plan.unwrap_or_else(|| t!("(Cursor wrote nothing in the plan)").into())),
                    Sort::Plan,
                )
            }
            "cursor/update_todos" => {
                self.todos(p, talk);
                return vec![Self::reply(&id, json!({}))];
            }
            "cursor/task" | "cursor/generate_image" => return vec![Self::reply(&id, json!({}))],
            other => {
                let error = json!({"code": -32601, "message": t!("{other} is not supported")});
                return vec![json!({"jsonrpc": "2.0", "id": id, "error": error})];
            }
        };
        let item = talk.add(Part::Ask(Box::new(Ask { what, outcome: None })));
        self.asks.insert(item, Asked { request: id, kind });
        talk.phase(Phase::Waiting);
        Vec::new()
    }

    fn todos(&self, p: &Value, talk: &mut Talk) {
        let new = blocks(&p["todos"]).map(|t| step(text(&t["id"]), t));
        let mut all = if p["merge"] == true { talk.info.todo.clone() } else { Vec::new() };
        for step in new {
            match all.iter_mut().find(|s| s.id == step.id) {
                Some(old) => *old = step,
                None => all.push(step),
            }
        }
        talk.info(|i| i.todo = all);
    }

    /// Lời dặn thêm, đi thành một câu riêng khi lượt này xong.
    fn aside(&mut self, said: &str, talk: &mut Talk) {
        if said.trim().is_empty() {
            return;
        }
        let key = new_key();
        talk.add(Part::User { key: key.clone(), text: said.into(), images: vec![], state: Sent::Waiting });
        self.held.push(Held { key, prompt: json!([{"type": "text", "text": said}]) });
    }
}

/// Những gì chọn được trong một lựa chọn: giá trị và tên. Có khi chúng được xếp thành nhóm.
fn choices(option: &Value) -> Vec<(String, String)> {
    blocks(&option["options"])
        .flat_map(|o| if o["options"].is_array() { blocks(&o["options"]).collect() } else { vec![o] })
        .map(|o| (text(&o["value"]), text(&o["name"])))
        .collect()
}

fn option_of<'a>(options: &'a [Value], kind: &str) -> Option<&'a Value> {
    options.iter().find(|o| o["kind"] == kind)
}

fn picked(option: &Value) -> Value {
    json!({"outcome": {"outcome": "selected", "optionId": option["optionId"]}})
}

fn step(id: String, entry: &Value) -> Step {
    let state = match entry["status"].as_str() {
        Some("in_progress") => Progress::Doing,
        Some("completed" | "cancelled") => Progress::Done,
        _ => Progress::Todo,
    };
    Step { id, text: text(&entry["content"]), state }
}

fn fill(tool: &mut Tool, u: &Value, cwd: &str, stopping: bool) {
    if let Some(kind) = u["kind"].as_str() {
        tool.kind = match kind {
            "read" => Does::Read,
            "edit" | "delete" | "move" => Does::Edit,
            "search" => Does::Find,
            "execute" => Does::Run,
            "fetch" => Does::Web,
            _ => Does::Other,
        };
        tool.name = kind.into();
    }
    let input = &u["rawInput"];
    let path = blocks(&u["locations"]).next().map(|l| look::near(&text(&l["path"]), cwd));
    let exact = match tool.kind {
        Does::Run => input["command"].as_str().map(str::to_owned),
        Does::Read | Does::Edit => path.or_else(|| input["path"].as_str().map(|p| look::near(p, cwd))),
        Does::Find => {
            ["pattern", "query", "globPattern"].iter().find_map(|k| input[k].as_str()).map(str::to_owned)
        }
        Does::Web => ["url", "query", "searchTerm"].iter().find_map(|k| input[k].as_str()).map(str::to_owned),
        _ => None,
    };
    if let Some(title) = exact.filter(|t| !t.is_empty()) {
        tool.title = title;
    } else if let Some(title) = u["title"].as_str().filter(|_| tool.title.is_empty()) {
        tool.title = title.trim_matches('`').into();
    }
    if tool.kind == Does::Other && input.as_object().is_some_and(|o| !o.is_empty()) {
        tool.input = clip(&serde_json::to_string_pretty(input).unwrap_or_default());
    }
    let (mut diff, mut words) = (String::new(), Vec::new());
    for block in blocks(&u["content"]) {
        match block["type"].as_str() {
            Some("diff") => {
                let (old, new) = (block["oldText"].as_str(), block["newText"].as_str().unwrap_or_default());
                // File mới tới dưới dạng hai dòng đầu của một bản diff.
                diff += &match old {
                    Some("-- /dev/null") | None => {
                        let body = new.strip_prefix("++ b/").and_then(|r| r.split_once('\n'));
                        look::added(body.map_or(new, |(_, body)| body))
                    }
                    Some(old) => look::changed(old, new),
                };
                if tool.title.is_empty() {
                    tool.title = look::near(&text(&block["path"]), cwd);
                }
            }
            Some("content") => words.extend(block["content"]["text"].as_str().map(str::to_owned)),
            _ => {}
        }
    }
    if !diff.is_empty() {
        tool.diff = clip(&diff);
    }
    let raw = &u["rawOutput"];
    let out = if words.is_empty() {
        let parts = ["stdout", "stderr", "content", "output"].iter().filter_map(|k| raw[k].as_str());
        let parts = parts.filter(|t| !t.trim().is_empty()).collect::<Vec<_>>().join("\n");
        if parts.is_empty() { text(raw) } else { parts }
    } else {
        words.join("\n")
    };
    if !out.trim().is_empty() && tool.kind != Does::Edit {
        tool.output = clip(plain(&out).trim_end());
    }
    let broken = raw["exitCode"].as_i64().is_some_and(|c| c != 0) || raw["error"].is_string();
    tool.state = match u["status"].as_str() {
        Some("completed") if broken => Ran::Failed,
        Some("completed") => Ran::Done,
        Some("failed") if stopping => Ran::Stopped,
        Some("failed") => Ran::Failed,
        _ => tool.state,
    };
}

impl Brain for Cursor {
    fn hello(&mut self, _: &mut Talk) -> Vec<Value> {
        let params = json!({
            "protocolVersion": 1,
            // File và terminal thì Cursor tự làm lấy. Dòng cuối để model và mức suy nghĩ tới riêng từng cái.
            "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false,
                "_meta": {"parameterizedModelPicker": true}},
            "clientInfo": {"name": "x-agents", "title": "x-agents", "version": env!("CARGO_PKG_VERSION")},
        });
        vec![self.call(Wanted::Hello, "initialize", params)]
    }

    fn hear(&mut self, line: &Value, talk: &mut Talk) -> Vec<Value> {
        let Some(method) = line["method"].as_str() else { return self.told(line, talk) };
        if !line["id"].is_null() {
            return self.asked(line, talk);
        }
        match method {
            "session/update"
                if self.session.is_none() || line["params"]["sessionId"] == json!(self.session) =>
            {
                self.update(&line["params"]["update"], talk);
            }
            "cursor/update_todos" => self.todos(&line["params"], talk),
            _ => {}
        }
        Vec::new()
    }

    fn send(&mut self, key: &str, said: &str, images: &[(Picture, String)], talk: &mut Talk) -> Vec<Value> {
        let mut prompt: Vec<Value> = images
            .iter()
            .map(|(p, _)| json!({"type": "image", "mimeType": format!("image/{}", p.format), "data": p.data}))
            .collect();
        if !said.is_empty() || prompt.is_empty() {
            prompt.push(json!({"type": "text", "text": said}));
        }
        if self.ready && !self.can_see && !images.is_empty() {
            talk.note(
                Tone::Warn,
                t!("This version of Cursor does not take images, so they may be ignored."),
                None,
            );
        }
        self.held.push(Held { key: key.into(), prompt: prompt.into() });
        self.release(talk)
    }

    fn take(&mut self, key: &str, hurry: bool, talk: &mut Talk) -> Vec<Value> {
        let Some(at) = self.held.iter().position(|h| h.key == key) else { return Vec::new() };
        let held = self.held.remove(at);
        if !hurry {
            talk.sent(key, Sent::Taken);
            return Vec::new();
        }
        // Dừng việc đang làm; hết lượt là câu này được gửi trước.
        self.held.insert(0, held);
        self.cancel(talk)
    }

    fn stop(&mut self, talk: &mut Talk) -> Vec<Value> {
        for held in std::mem::take(&mut self.held) {
            talk.sent(&held.key, Sent::Taken);
        }
        self.cancel(talk)
    }

    fn answer(&mut self, item: ItemId, answer: Answer, talk: &mut Talk) -> Result<Vec<Value>, String> {
        let asked = self.asks.remove(&item).ok_or(t!("Cursor is no longer waiting for this answer"))?;
        let skipped = |why: &str| json!({"outcome": {"outcome": "skipped", "reason": why}});
        let (result, outcome) = match (asked.kind, answer) {
            (Sort::Approve(options), Answer::Allow | Answer::Go(_)) => {
                let yes = option_of(&options, "allow_once").or(options.first()).cloned().unwrap_or_default();
                (picked(&yes), t!("Allowed").to_owned())
            }
            (Sort::Approve(options), Answer::AllowAlways) => {
                let yes = option_of(&options, "allow_always").or(option_of(&options, "allow_once"));
                (picked(yes.unwrap_or(&Value::Null)), t!("Always allowed").to_owned())
            }
            (Sort::Approve(options), Answer::Deny(why)) => {
                self.aside(&why, talk);
                let no = option_of(&options, "reject_once").map(picked);
                (no.unwrap_or_else(|| json!({"outcome": {"outcome": "cancelled"}})), t!("Denied").to_owned())
            }
            (Sort::Approve(options), Answer::Choices(_)) => {
                self.asks.insert(item, Asked { request: asked.request, kind: Sort::Approve(options) });
                return Err(t!("This question only takes yes or no").into());
            }
            (Sort::Pick(options), Answer::Choices(all)) => {
                let word = all.get("0").and_then(|w| w.first()).cloned().unwrap_or_default();
                let found = options.iter().find(|o| o["name"] == word.as_str() && !word.is_empty());
                if found.is_none() {
                    self.aside(&word, talk);
                }
                let skip = json!({"optionId": SKIP});
                (picked(found.unwrap_or(&skip)), said(&all, talk.get(item)))
            }
            (Sort::Pick(_), other) => {
                if let Answer::Deny(why) = other {
                    self.aside(&why, talk);
                }
                (picked(&json!({"optionId": SKIP})), t!("Skipped").to_owned())
            }
            (Sort::Questions(asked), Answer::Choices(all)) => {
                let (mut own, mut answers) = (Vec::new(), Vec::new());
                for q in &asked {
                    let mut ids = Vec::new();
                    for word in all.get(&text(&q["id"])).into_iter().flatten() {
                        match blocks(&q["options"]).find(|o| o["label"] == word.as_str()) {
                            Some(o) => ids.push(o["id"].clone()),
                            None => own.push(format!("{}: {word}", text(&q["prompt"]))),
                        }
                    }
                    answers.push(json!({"questionId": q["id"], "selectedOptionIds": ids}));
                }
                // Cursor chỉ nhận lựa chọn có sẵn; lời tự gõ thì đi bằng đường "bỏ qua, vì…" cùng mọi câu trả lời.
                let result = if own.is_empty() {
                    json!({"outcome": {"outcome": "answered", "answers": answers}})
                } else {
                    let all = asked.iter().filter_map(|q| {
                        let words = all.get(&text(&q["id"]))?;
                        Some(format!("{}: {}", text(&q["prompt"]), words.join(", ")))
                    });
                    skipped(&t!("The user answered: {}", all.collect::<Vec<_>>().join("; ")))
                };
                (result, said(&all, talk.get(item)))
            }
            (Sort::Questions(_), Answer::Deny(why)) => (skipped(&why), t!("Skipped").to_owned()),
            (Sort::Questions(_), _) => (skipped(""), t!("Skipped").to_owned()),
            (Sort::Plan, Answer::Deny(why)) => {
                let result = json!({"outcome": {"outcome": "rejected", "reason": why}});
                (result, t!("Asked for changes to the plan").to_owned())
            }
            (Sort::Plan, other) => {
                let mode = if let Answer::Go(mode) = other { mode } else { Mode::Own };
                talk.info(|i| i.mode = mode);
                talk.answered(item, t!("Agreed to the plan"));
                // Nhận kế hoạch xong là Cursor nghỉ; phải có câu tiếp theo nó mới bắt tay làm.
                self.aside(t!("Follow this plan."), talk);
                (json!({"outcome": {"outcome": "accepted"}}), t!("Agreed to the plan").to_owned())
            }
        };
        talk.answered(item, outcome);
        Ok(vec![Self::reply(&asked.request, result)])
    }

    fn has_answered(&self) -> bool {
        self.answered
    }

    fn set_model(&mut self, talk: &mut Talk) -> Vec<Value> {
        self.settle(talk)
    }

    fn set_effort(&mut self, talk: &mut Talk) -> Vec<Value> {
        self.settle(talk)
    }

    fn set_mode(&mut self, talk: &mut Talk) -> Vec<Value> {
        self.settle(talk)
    }
}

impl Cursor {
    fn cancel(&mut self, talk: &mut Talk) -> Vec<Value> {
        if self.running.is_none() {
            return Vec::new();
        }
        let mut out = vec![
            json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": self.session}}),
        ];
        // Giao thức buộc phải trả lời nốt mọi câu đang chờ.
        for (item, asked) in self.asks.drain() {
            talk.answered(item, t!("No answer needed anymore"));
            out.push(Self::reply(&asked.request, json!({"outcome": {"outcome": "cancelled"}})));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready(mode: Mode) -> (Cursor, Talk) {
        let (mut c, mut t) = (Cursor::new("/du/an"), Talk::default());
        t.info.mode = mode;
        c.hello(&mut t);
        let out = c.hear(&json!({"id": 1, "result": {"agentCapabilities": {"loadSession": true}}}), &mut t);
        assert_eq!(out[1]["method"], "session/new");
        c.hear(&json!({"id": 3, "result": {"sessionId": "S", "modes": {"currentModeId": "agent"}}}), &mut t);
        (c, t)
    }

    fn say(c: &mut Cursor, t: &mut Talk, key: &str) -> Vec<Value> {
        t.add(Part::User { key: key.into(), text: key.into(), images: vec![], state: Sent::Waiting });
        c.send(key, key, &[], t)
    }

    #[test]
    fn one_message_at_a_time_and_hurry_cuts_in() {
        let (mut c, mut t) = ready(Mode::Own);
        let first = say(&mut c, &mut t, "a");
        assert_eq!(first[0]["method"], "session/prompt");
        assert!(say(&mut c, &mut t, "b").is_empty() && say(&mut c, &mut t, "c").is_empty());
        assert_eq!(c.take("c", true, &mut t)[0]["method"], "session/cancel");
        let next = c.hear(&json!({"id": first[0]["id"], "result": {"stopReason": "cancelled"}}), &mut t);
        assert_eq!(next[0]["params"]["prompt"][0]["text"], "c");
        c.take("b", false, &mut t);
        assert_eq!(t.waiting().count(), 0);
    }

    #[test]
    fn full_access_never_answers_a_question_for_you() {
        let (mut c, mut t) = ready(Mode::Full);
        let ask = |id: u32, option: &str| {
            json!({"id": id, "method": "session/request_permission", "params": {"sessionId": "S",
                "toolCall": {"toolCallId": "x", "title": "`ls`", "kind": "execute"},
                "options": [{"optionId": "allow-once", "name": "Cho", "kind": "allow_once"},
                    {"optionId": option, "name": "Never mind", "kind": "allow_once"}]}})
        };
        let out = c.hear(&ask(7, "khac"), &mut t);
        assert_eq!(out[0]["result"]["outcome"]["optionId"], "allow-once");
        assert!(c.hear(&ask(8, SKIP), &mut t).is_empty());
        let item = t.open_ask().unwrap();
        let out = c.answer(item, Answer::Choices([("0".into(), vec!["Cho".into()])].into()), &mut t).unwrap();
        assert_eq!(out[0]["result"]["outcome"]["optionId"], "allow-once");
    }

    #[test]
    fn a_plan_you_approve_gets_built() {
        let (mut c, mut t) = ready(Mode::Own);
        let turn = say(&mut c, &mut t, "a")[0]["id"].clone();
        c.hear(&json!({"id": 9, "method": "cursor/create_plan", "params": {"toolCallId": "p", "plan": "# Làm", "todos": []}}), &mut t);
        let item = t.open_ask().unwrap();
        let out = c.answer(item, Answer::Go(Mode::Edits), &mut t).unwrap();
        assert_eq!(out[0]["result"]["outcome"]["outcome"], "accepted");
        let next = c.hear(&json!({"id": turn, "result": {"stopReason": "end_turn"}}), &mut t);
        assert_eq!(next[0]["method"], "session/prompt");
    }

    #[test]
    fn words_that_are_not_an_option_still_arrive() {
        let (mut c, mut t) = ready(Mode::Own);
        c.hear(
            &json!({"id": 9, "method": "cursor/ask_question", "params": {"toolCallId": "q", "questions": [
            {"id": "m", "prompt": "Màu gì?", "options": [{"id": "d", "label": "Đỏ"}]}]}}),
            &mut t,
        );
        let item = t.open_ask().unwrap();
        let out = c.answer(item, Answer::Choices([("m".into(), vec!["Tím".into()])].into()), &mut t).unwrap();
        assert_eq!(out[0]["result"]["outcome"]["outcome"], "skipped");
        assert!(out[0]["result"]["outcome"]["reason"].as_str().unwrap().contains("Tím"));
    }
}
