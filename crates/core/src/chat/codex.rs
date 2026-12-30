//! Codex ở chế độ `codex app-server`: JSON-RPC, mỗi dòng một tin.

use super::claude::{said, thousands};
use super::*;
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use x_agents_lang::t;

#[derive(Default)]
pub struct Codex {
    cwd: String,
    /// Thư mục ngoài dự án mà nó cũng được sửa.
    folders: Vec<PathBuf>,
    brief: String,
    replay: bool,
    next: u64,
    thread: Option<String>,
    turn: Option<String>,
    pending: HashMap<u64, Wanted>,
    /// Câu gửi khi chưa có phiên, hoặc lượt đang chạy không nhận thêm lời.
    held: Vec<Held>,
    /// Câu hỏi về chính cuộc chat tới trước khi Codex đáp lời chào.
    early: Vec<Subject>,
    greeted: bool,
    items: HashMap<String, ItemId>,
    asks: HashMap<ItemId, Asked>,
    thinking: Option<std::time::Instant>,
}

#[derive(Clone)]
struct Held {
    key: String,
    input: Value,
}

struct Asked {
    request: Value,
    kind: Sort,
}

enum Sort {
    Approve { always: Option<Value> },
    Questions,
    Permissions(Value),
}

enum Wanted {
    Hello,
    Models,
    Account,
    Thread,
    Turn(Held),
    Steer(Held),
    /// Tìm lượt chứa câu cần quay về. Các lượt đã xem, mới trước cũ sau.
    Turns {
        key: String,
        seen: Vec<Value>,
    },
    Back,
    Look(Subject),
    Other,
}

impl Codex {
    pub fn new(cwd: &str, folders: &[PathBuf]) -> Self {
        Self { cwd: cwd.into(), folders: folders.into(), ..Self::default() }
    }

    /// Lời dặn riêng cho cuộc này, ngoài cấu hình của người dùng.
    pub fn briefed(mut self, brief: &str) -> Self {
        self.brief = brief.into();
        self
    }

    fn call(&mut self, wanted: Wanted, method: &str, params: Value) -> Value {
        self.next += 1;
        self.pending.insert(self.next, wanted);
        json!({"id": self.next, "method": method, "params": params})
    }

    fn setup(&self, talk: &Talk) -> Value {
        let (approval, sandbox, reviewer) = policy(talk.info.mode);
        let mut params = json!({"cwd": self.cwd, "model": talk.info.model});
        if let Some(sandbox) = sandbox {
            params["approvalPolicy"] = approval.into();
            params["sandbox"] = sandbox.into();
            params["approvalsReviewer"] = reviewer.into();
        }
        let notes: Vec<String> = [crate::store::about_folders(&self.folders), Some(self.brief.clone())]
            .into_iter()
            .flatten()
            .filter(|n| !n.is_empty())
            .collect();
        if !notes.is_empty() {
            params["developerInstructions"] = notes.join("\n\n").into();
        }
        params
    }

    fn open(&mut self, talk: &Talk) -> Value {
        let mut params = self.setup(talk);
        match &talk.info.session {
            Some(id) => {
                params["threadId"] = id.as_str().into();
                params["excludeTurns"] = (!talk.items.is_empty()).into();
                self.call(Wanted::Thread, "thread/resume", params)
            }
            None => self.call(Wanted::Thread, "thread/start", params),
        }
    }

    fn start(&mut self, held: Held, talk: &mut Talk) -> Value {
        let mut params = json!({
            "threadId": self.thread, "clientUserMessageId": held.key, "input": held.input,
            "model": talk.info.model, "effort": talk.info.effort,
        });
        let (approval, sandbox, reviewer) = policy(talk.info.mode);
        if let Some(sandbox) = sandbox {
            params["approvalPolicy"] = approval.into();
            params["approvalsReviewer"] = reviewer.into();
            params["sandboxPolicy"] = match sandbox {
                "read-only" => json!({"type": "readOnly", "networkAccess": false}),
                "workspace-write" => {
                    json!({"type": "workspaceWrite", "writableRoots": self.folders, "networkAccess": false,
                    "excludeTmpdirEnvVar": false, "excludeSlashTmp": false})
                }
                _ => json!({"type": "dangerFullAccess"}),
            };
        }
        // Chế độ này là của cả phiên, nên lần nào cũng nói rõ, kẻo kẹt lại ở "kế hoạch".
        let model = talk.info.model.clone().unwrap_or_else(|| talk.info.using.clone());
        if !model.is_empty() {
            let mode = if talk.info.mode == Mode::Plan { "plan" } else { "default" };
            params["collaborationMode"] = json!({"mode": mode, "settings": {
                "model": model, "reasoning_effort": talk.info.effort, "developer_instructions": null}});
        }
        if !matches!(talk.info.phase, Phase::Working | Phase::Waiting) {
            talk.phase(Phase::Working);
            talk.doing(t!("Thinking"));
        }
        self.call(Wanted::Turn(held), "turn/start", params)
    }

    /// Gửi các câu đang giữ, khi đã rảnh.
    fn release(&mut self, talk: &mut Talk) -> Vec<Value> {
        if self.thread.is_none() || self.turn.is_some() || self.held.is_empty() {
            return Vec::new();
        }
        // Một lượt nhận một câu; câu sau chen vào chính lượt đó ngay khi nó bắt đầu.
        let first = self.held.remove(0);
        vec![self.start(first, talk)]
    }

    fn told(&mut self, line: &Value, talk: &mut Talk) -> Vec<Value> {
        let Some(wanted) = line["id"].as_u64().and_then(|id| self.pending.remove(&id)) else {
            return Vec::new();
        };
        let error = line["error"]["message"].as_str().map(first_line);
        let result = &line["result"];
        match (wanted, error) {
            (Wanted::Hello, None) => {
                self.greeted = true;
                let mut out = vec![
                    json!({"method": "initialized"}),
                    self.call(Wanted::Models, "model/list", json!({})),
                    self.call(Wanted::Account, "account/read", json!({})),
                    self.open(talk),
                ];
                for subject in std::mem::take(&mut self.early) {
                    out.extend(self.look(subject, talk));
                }
                return out;
            }
            (Wanted::Models, None) => {
                let models = blocks(&result["data"]).filter(|m| m["hidden"] != true).map(|m| Model {
                    id: text(&m["model"]),
                    label: text(&m["displayName"]),
                    about: text(&m["description"]),
                    efforts: blocks(&m["supportedReasoningEfforts"])
                        .map(|e| text(&e["reasoningEffort"]))
                        .collect(),
                });
                let own = [
                    ("compact", t!("Summarize the chat to free up context")),
                    ("review", t!("Review uncommitted changes")),
                ];
                let commands = own.map(|(name, about)| Command {
                    name: name.into(),
                    about: about.into(),
                    hint: String::new(),
                });
                talk.menu(super::Menu { models: models.collect(), commands: commands.into() });
            }
            (Wanted::Account, None)
                if result["requiresOpenaiAuth"] == true && result["account"].is_null() =>
            {
                talk.note(Tone::Bad, t!("Codex is not signed in."), Some(Fix::SignIn));
            }
            (Wanted::Thread, None) => {
                let thread = &result["thread"];
                self.thread = thread["id"].as_str().map(str::to_owned);
                let (session, using) = (self.thread.clone(), text(&result["model"]));
                talk.info(|i| (i.session, i.using) = (session, using));
                let turns: Vec<&Value> = blocks(&thread["turns"]).collect();
                let fresh = |i: &Item| matches!(i.part, Part::User { state: Sent::Waiting, .. });
                if !turns.is_empty() && talk.items.iter().all(fresh) {
                    // Câu vừa gõ đứng sau phần cũ.
                    let waiting = talk.clear();
                    turns.into_iter().for_each(|turn| self.past(turn, talk));
                    for item in waiting {
                        talk.add(item.part);
                    }
                }
                if talk.info.phase == Phase::Starting {
                    talk.phase(Phase::Idle);
                }
                return self.release(talk);
            }
            (Wanted::Turns { key, seen }, None) => return self.found(key, seen, result, talk),
            (Wanted::Back, None) => {
                self.thread = result["thread"]["id"].as_str().map(str::to_owned);
                self.items.clear();
                let session = self.thread.clone();
                talk.info(|i| i.session = session);
                talk.rewound = Some(Ok(String::new()));
            }
            (Wanted::Turns { .. } | Wanted::Back, Some(e)) => {
                talk.rewound = Some(Err(t!("Codex could not go back: {e}")));
            }
            (Wanted::Look(subject), None) => talk.look(
                subject,
                Ok(|looks: &mut Looks| match subject {
                    Subject::Mcp => looks.servers = Some(about::servers(result)),
                    _ => {
                        let now = status::now();
                        let own = crate::usage::from_codex(result, None, now);
                        let limits =
                            own.windows.into_iter().map(|window| Limit { of: String::new(), window });
                        let plan = text(&result["rateLimits"]["planType"]);
                        looks.spent =
                            Some(Spent { at: now, plan, limits: limits.collect(), ..Spent::default() });
                    }
                }),
            ),
            (Wanted::Look(subject), Some(why)) => talk.look(subject, Err::<fn(&mut Looks), _>(why)),
            (Wanted::Turn(_), None) => {
                self.turn = result["turn"]["id"].as_str().map(str::to_owned);
                return self.push_rest();
            }
            // Lượt vừa hết, hoặc đang ở việc không chen lời được: giữ lại, tới lượt sau gửi.
            (Wanted::Steer(held), Some(_)) => {
                self.held.push(held);
                return self.release(talk);
            }
            (Wanted::Thread | Wanted::Hello, Some(e)) => {
                talk.phase(Phase::Idle);
                talk.info(|i| i.failed = true);
                self.drop_held(&e, talk);
                talk.note(Tone::Bad, t!("Codex could not open the session: {e}"), Some(Fix::Retry));
            }
            (Wanted::Turn(held), Some(e)) => {
                talk.sent(&held.key, Sent::Failed(e.clone()));
                talk.phase(Phase::Idle);
                talk.info(|i| i.failed = true);
                self.drop_held(&e, talk);
            }
            _ => {}
        }
        Vec::new()
    }

    fn turns(&mut self, key: String, seen: Vec<Value>, cursor: &Value) -> Value {
        let params = json!({"threadId": self.thread, "itemsView": "full", "limit": 50,
            "sortDirection": "desc", "cursor": cursor});
        self.call(Wanted::Turns { key, seen }, "thread/turns/list", params)
    }

    /// Rẽ ra phiên mới dừng ngay trước lượt chứa câu này. Phiên cũ còn nguyên.
    fn found(&mut self, key: String, mut seen: Vec<Value>, page: &Value, talk: &mut Talk) -> Vec<Value> {
        seen.extend(blocks(&page["data"]).cloned());
        let own = |i: &&Value| i["type"] == "userMessage";
        let is = |i: &Value| i["clientId"] == key.as_str() || i["id"] == key.as_str();
        let at = seen.iter().position(|t| blocks(&t["items"]).filter(own).any(is));
        let more = &page["nextCursor"];
        if at.is_none_or(|at| at + 1 == seen.len()) && !more.is_null() {
            return vec![self.turns(key, seen, more)];
        }
        let Some(at) = at else {
            talk.rewound = Some(Err(t!("Codex no longer remembers this message").into()));
            return Vec::new();
        };
        if !blocks(&seen[at]["items"]).find(own).is_some_and(is) {
            talk.rewound =
                Some(Err(t!("This message came in the middle of a turn. Go back to the message \
                 that started the turn.")
                .into()));
            return Vec::new();
        }
        let mut params = self.setup(talk);
        vec![match seen.get(at + 1) {
            Some(before) => {
                params["threadId"] = json!(self.thread);
                params["lastTurnId"] = before["id"].clone();
                params["excludeTurns"] = true.into();
                self.call(Wanted::Back, "thread/fork", params)
            }
            None => self.call(Wanted::Back, "thread/start", params),
        }]
    }

    /// Codex không nhận lý do kèm câu từ chối, nên lời dặn đi thành một câu riêng ngay sau đó.
    fn aside(&mut self, said: String, talk: &mut Talk) -> Option<Value> {
        if said.trim().is_empty() {
            return None;
        }
        let key = new_key();
        let input = json!([{"type": "text", "text": said, "text_elements": []}]);
        talk.add(Part::User { key: key.clone(), text: said, images: vec![], state: Sent::Waiting });
        Some(self.steer(Held { key, input }))
    }

    fn drop_held(&mut self, why: &str, talk: &mut Talk) {
        for held in std::mem::take(&mut self.held) {
            talk.sent(&held.key, Sent::Failed(why.into()));
        }
    }

    fn push_rest(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.held).into_iter().map(|h| self.steer(h)).collect()
    }

    fn steer(&mut self, held: Held) -> Value {
        let params = json!({"threadId": self.thread, "expectedTurnId": self.turn,
            "clientUserMessageId": held.key, "input": held.input});
        self.call(Wanted::Steer(held), "turn/steer", params)
    }

    pub fn past(&mut self, turn: &Value, talk: &mut Talk) {
        let was = std::mem::replace(&mut self.replay, true);
        let at = turn["startedAt"].as_u64().unwrap_or_else(status::now);
        for item in blocks(&turn["items"]) {
            self.item(item, true, talk, at);
        }
        let secs = (turn["durationMs"].as_u64().unwrap_or(0) / 1000) as u32;
        let stopped = turn["status"] == "interrupted";
        talk.add_at(
            Part::End { secs, tokens: 0, cost: 0., stopped },
            turn["completedAt"].as_u64().unwrap_or(at),
        );
        self.replay = was;
    }

    fn item(&mut self, item: &Value, done: bool, talk: &mut Talk, at: u64) {
        let key = text(&item["id"]);
        let known = self.items.get(&key).copied();
        let part = match item["type"].as_str().unwrap_or_default() {
            "userMessage" => {
                let own = text(&item["clientId"]);
                if talk.user(&own).is_some() {
                    if !done {
                        talk.sent(&own, Sent::Seen);
                    }
                    return;
                }
                let all: Vec<&Value> = blocks(&item["content"]).collect();
                let said: Vec<&str> = all.iter().filter_map(|c| c["text"].as_str()).collect();
                let pictures =
                    all.iter().filter(|c| c["type"].as_str().is_some_and(|t| t.contains("mage"))).count();
                let (said, images) = (own_words(&said.join("\n")).to_owned(), vec![String::new(); pictures]);
                if said.trim_start().starts_with('<') || (said.is_empty() && pictures == 0) {
                    return;
                }
                Part::User { key: key.clone(), text: said, images, state: Sent::Seen }
            }
            "agentMessage" | "plan" => {
                if !done && !self.replay {
                    talk.doing(t!("Writing"));
                }
                Part::Say { text: text(&item["text"]), done }
            }
            "reasoning" => {
                let all =
                    [&item["summary"], &item["content"]].into_iter().find(|v| blocks(v).next().is_some());
                let all: Vec<String> = all.into_iter().flat_map(blocks).map(text).collect();
                if !done {
                    self.thinking = Some(std::time::Instant::now());
                    talk.doing(t!("Thinking"));
                }
                let secs = self.thinking.filter(|_| done).map_or(0, |t| t.elapsed().as_secs() as u32);
                if all.is_empty() && secs == 0 && known.is_none() {
                    return;
                }
                Part::Think { text: all.join("\n\n"), done, secs }
            }
            "contextCompaction" if done => {
                Part::Note { tone: Tone::Info, text: t!("Summarized the earlier part").into(), fix: None }
            }
            "exitedReviewMode" if done => Part::Say { text: text(&item["review"]), done: true },
            kind => {
                let Some(mut tool) = self.tool(kind, item) else { return };
                tool.key.clone_from(&key);
                // Lệnh bị cắt vì bạn bấm dừng thì không phải là hỏng.
                if done && tool.state == Ran::Failed && talk.info.phase == Phase::Stopping {
                    tool.state = Ran::Stopped;
                }
                if !done {
                    tool.state = Ran::Running;
                    talk.doing(look::doing(&tool));
                }
                Part::Tool(Box::new(tool))
            }
        };
        match known {
            Some(id) => talk.edit(id, |old| match (old, part) {
                // Chữ đã chảy về mà tin chốt lại để trống thì giữ chữ đã có.
                (Part::Say { text, done }, Part::Say { text: new, done: now }) => {
                    *done = now;
                    if !new.is_empty() {
                        *text = new;
                    }
                }
                (Part::Think { text, done, secs }, Part::Think { text: new, done: now, secs: took }) => {
                    (*done, *secs) = (now, took);
                    if !new.is_empty() {
                        *text = new;
                    }
                }
                (Part::Tool(old), Part::Tool(mut new)) => {
                    if new.output.is_empty() {
                        new.output = std::mem::take(&mut old.output);
                    }
                    *old = new;
                }
                (old, new) => *old = new,
            }),
            None => {
                let id = talk.add_at(part, at);
                self.items.insert(key, id);
            }
        }
    }

    fn tool(&self, kind: &str, item: &Value) -> Option<Tool> {
        let state = match item["status"].as_str() {
            Some("failed") => Ran::Failed,
            Some("declined") => Ran::Denied,
            Some("inProgress") => Ran::Stopped,
            _ => Ran::Done,
        };
        let secs = item["durationMs"].as_f64().unwrap_or(0.) as f32 / 1000.;
        let tool = Tool { name: kind.into(), state, secs, ..Tool::default() };
        Some(match kind {
            "commandExecution" => {
                let actions: Vec<&Value> = blocks(&item["commandActions"]).collect();
                let all = |t: &str| !actions.is_empty() && actions.iter().all(|a| a["type"] == t);
                let command = look::bare_command(&text(&item["command"]));
                let kind = if all("read") {
                    Does::Read
                } else if all("search") {
                    Does::Find
                } else {
                    Does::Run
                };
                Tool {
                    kind,
                    title: command,
                    output: clip(super::claude::plain(&text(&item["aggregatedOutput"])).trim_end()),
                    state: if item["exitCode"].as_i64().is_some_and(|c| c != 0) {
                        Ran::Failed
                    } else {
                        state
                    },
                    ..tool
                }
            }
            "fileChange" => {
                let changes: Vec<&Value> = blocks(&item["changes"]).collect();
                let names: Vec<String> =
                    changes.iter().map(|c| look::near(&text(&c["path"]), &self.cwd)).collect();
                Tool { kind: Does::Edit, title: names.join(", "), diff: diff_of(&changes), ..tool }
            }
            "mcpToolCall" => Tool {
                title: format!("{} · {}", text(&item["server"]), text(&item["tool"])),
                input: clip(&serde_json::to_string_pretty(&item["arguments"]).unwrap_or_default()),
                output: match item["error"]["message"].as_str() {
                    Some(error) => error.into(),
                    None => {
                        let parts = blocks(&item["result"]["content"]).filter_map(|c| c["text"].as_str());
                        clip(&parts.collect::<Vec<_>>().join("\n"))
                    }
                },
                ..tool
            },
            "webSearch" => Tool { kind: Does::Web, title: text(&item["query"]), ..tool },
            "imageView" => {
                Tool { kind: Does::Read, title: look::near(&text(&item["path"]), &self.cwd), ..tool }
            }
            "collabAgentToolCall" => Tool {
                kind: Does::Agent,
                title: item["prompt"].as_str().map_or_else(|| text(&item["tool"]), first_line),
                input: text(&item["prompt"]),
                ..tool
            },
            "dynamicToolCall" => Tool { title: text(&item["tool"]), ..tool },
            "imageGeneration" => Tool { title: t!("Create an image").into(), ..tool },
            _ => return None,
        })
    }

    fn asked(&mut self, line: &Value, talk: &mut Talk) -> Vec<Value> {
        let (id, p) = (line["id"].clone(), &line["params"]);
        let why = first_line(&text(&p["reason"]));
        let (what, kind) = match line["method"].as_str().unwrap_or_default() {
            "item/commandExecution/requestApproval" => {
                let command = look::bare_command(&text(&p["command"]));
                let rule = &p["proposedExecpolicyAmendment"];
                let offered = |name: &str| {
                    p["availableDecisions"].is_null()
                        || blocks(&p["availableDecisions"]).any(|d| d == name || !d[name].is_null())
                };
                let words: Vec<String> = blocks(rule).map(text).collect();
                // Chỉ trong phiên thì tốt hơn; Codex không cho chọn thế thì mới tới luật ghi lại mãi.
                let forever = !offered("acceptForSession") && !words.is_empty();
                let (always, scope) = if offered("acceptForSession") {
                    (Some("acceptForSession".into()), Some(t!("exactly this command").to_owned()))
                } else if forever && offered("acceptWithExecpolicyAmendment") {
                    let decision = json!({"acceptWithExecpolicyAmendment": {"execpolicy_amendment": rule}});
                    (Some(decision), Some(t!("every command starting with “{}”", words.join(" "))))
                } else {
                    (None, None)
                };
                let host = p["networkApprovalContext"]["host"].as_str();
                let what = What::Allow {
                    kind: Does::Run,
                    verb: if host.is_some() {
                        t!("Use the network").into()
                    } else {
                        look::verb(Does::Run).into()
                    },
                    title: host.map_or(command.clone(), str::to_owned),
                    about: if host.is_some() { command } else { String::new() },
                    why,
                    diff: String::new(),
                    always: scope,
                    forever,
                };
                (what, Sort::Approve { always })
            }
            "item/fileChange/requestApproval" => {
                let item = self.items.get(&text(&p["itemId"])).and_then(|id| talk.get(*id));
                let (title, diff) = match item {
                    Some(Part::Tool(t)) => (t.title.clone(), t.diff.clone()),
                    _ => (text(&p["grantRoot"]), String::new()),
                };
                let what = What::Allow {
                    kind: Does::Edit,
                    verb: look::verb(Does::Edit).into(),
                    title,
                    about: String::new(),
                    why,
                    diff,
                    always: Some(t!("these files").into()),
                    forever: false,
                };
                (what, Sort::Approve { always: Some("acceptForSession".into()) })
            }
            "item/tool/requestUserInput" => {
                let all = blocks(&p["questions"]).map(|q| Question {
                    id: text(&q["id"]),
                    head: text(&q["header"]),
                    text: text(&q["question"]),
                    many: false,
                    options: blocks(&q["options"])
                        .map(|o| (text(&o["label"]), text(&o["description"])))
                        .collect(),
                    secret: q["isSecret"] == true,
                });
                (What::Questions(all.collect()), Sort::Questions)
            }
            "item/permissions/requestApproval" => {
                let wanted = p["permissions"].clone();
                let what = What::Allow {
                    kind: Does::Other,
                    verb: t!("Ask for more permissions").into(),
                    title: first_line(&serde_json::to_string(&wanted).unwrap_or_default()),
                    about: String::new(),
                    why,
                    diff: String::new(),
                    always: Some(t!("this permission").into()),
                    forever: false,
                };
                (what, Sort::Permissions(wanted))
            }
            "mcpServer/elicitation/request" => {
                let server = text(&p["serverName"]);
                talk.note(
                    Tone::Warn,
                    t!("{server} wants to ask more, but chat does not support that yet, \
                     so it was declined."),
                    None,
                );
                return vec![
                    json!({"id": id, "result": {"action": "decline", "content": null, "_meta": null}}),
                ];
            }
            other => {
                let error = json!({"code": -32601, "message": t!("{other} is not supported")});
                return vec![json!({"id": id, "error": error})];
            }
        };
        let item = talk.add(Part::Ask(Box::new(Ask { what, outcome: None })));
        self.asks.insert(item, Asked { request: id, kind });
        talk.phase(Phase::Waiting);
        Vec::new()
    }

    fn done(&mut self, turn: &Value, talk: &mut Talk) -> Vec<Value> {
        self.turn = None;
        self.asks.clear();
        talk.settle();
        let stopped = turn["status"] == "interrupted";
        let failed = turn["status"] == "failed";
        if failed {
            trouble(&turn["error"], talk);
            // Codex không nói khi nào nạp lại; bên lo bot sẽ tự tra trong hạn mức đã biết.
            if turn["error"]["codexErrorInfo"] == "usageLimitExceeded" {
                talk.info(|i| i.until = status::now() + 5 * 3600);
            }
        }
        let secs = (turn["durationMs"].as_u64().unwrap_or(0) / 1000) as u32;
        talk.add(Part::End { secs, tokens: 0, cost: 0., stopped });
        talk.phase(Phase::Idle);
        talk.info(|i| (i.failed, i.stopped) = (failed, stopped));
        self.release(talk)
    }
}

impl Brain for Codex {
    fn hello(&mut self, _: &mut Talk) -> Vec<Value> {
        let client = json!({"name": "x-agents", "title": "x-agents", "version": env!("CARGO_PKG_VERSION")});
        let params = json!({"clientInfo": client, "capabilities": {"experimentalApi": true}});
        vec![self.call(Wanted::Hello, "initialize", params)]
    }

    fn hear(&mut self, line: &Value, talk: &mut Talk) -> Vec<Value> {
        let Some(method) = line["method"].as_str() else { return self.told(line, talk) };
        if !line["id"].is_null() {
            return self.asked(line, talk);
        }
        let p = &line["params"];
        // Agent con có phiên riêng; việc của nó hiện ở mẩu "giao việc".
        let other =
            p["threadId"].as_str().is_some_and(|t| self.thread.as_deref().is_some_and(|own| own != t));
        if other {
            return Vec::new();
        }
        let id = self.items.get(p["itemId"].as_str().unwrap_or_default()).copied();
        match method {
            "turn/started" => {
                self.turn = p["turn"]["id"].as_str().map(str::to_owned);
                if matches!(talk.info.phase, Phase::Idle | Phase::Starting) {
                    talk.phase(Phase::Working);
                }
            }
            "turn/completed" => return self.done(&p["turn"], talk),
            "item/started" => self.item(&p["item"], false, talk, status::now()),
            "item/completed" => self.item(&p["item"], true, talk, status::now()),
            "item/agentMessage/delta"
            | "item/plan/delta"
            | "item/reasoning/summaryTextDelta"
            | "item/reasoning/textDelta"
            | "item/commandExecution/outputDelta" => {
                if let (Some(id), Some(new)) = (id, p["delta"].as_str()) {
                    talk.more(id, new);
                }
            }
            "item/reasoning/summaryPartAdded" => {
                if let Some(id) = id
                    .filter(|id| matches!(talk.get(*id), Some(Part::Think { text, .. }) if !text.is_empty()))
                {
                    talk.more(id, "\n\n");
                }
            }
            "thread/tokenUsage/updated" => {
                let used = p["tokenUsage"]["last"]["totalTokens"].as_u64().unwrap_or(0);
                let window = p["tokenUsage"]["modelContextWindow"].as_u64().unwrap_or(0);
                talk.info(|i| i.context = (used, window));
            }
            "turn/plan/updated" => {
                let steps = blocks(&p["plan"]).enumerate().map(|(n, s)| Step {
                    id: n.to_string(),
                    text: text(&s["step"]),
                    state: match s["status"].as_str() {
                        Some("inProgress") => Progress::Doing,
                        Some("completed") => Progress::Done,
                        _ => Progress::Todo,
                    },
                });
                let steps = steps.collect();
                talk.info(|i| i.todo = steps);
            }
            "error" if p["willRetry"] == true => {
                talk.doing(t!("Network error, retrying: {}", first_line(&text(&p["error"]["message"]))));
            }
            "model/rerouted" => {
                let to = text(&p["toModel"]);
                talk.note(Tone::Warn, t!("Codex switched to the model {to}"), None);
                talk.info(|i| i.using = to);
            }
            "serverRequest/resolved" => {
                let gone = self.asks.iter().find(|(_, a)| a.request == p["requestId"]).map(|(id, _)| *id);
                if let Some(item) = gone {
                    self.asks.remove(&item);
                    talk.answered(item, t!("No answer needed anymore"));
                }
            }
            _ => {}
        }
        Vec::new()
    }

    fn send(&mut self, key: &str, said: &str, images: &[(Picture, String)], talk: &mut Talk) -> Vec<Value> {
        let word = said.trim();
        if let (Some(thread), "/compact" | "/review") = (self.thread.clone(), word) {
            talk.sent(key, Sent::Seen);
            talk.phase(Phase::Working);
            let (method, params) = if word == "/compact" {
                ("thread/compact/start", json!({"threadId": thread}))
            } else {
                ("review/start", json!({"threadId": thread, "target": {"type": "uncommittedChanges"}}))
            };
            return vec![self.call(Wanted::Other, method, params)];
        }
        let mut input: Vec<Value> =
            images.iter().map(|(_, path)| json!({"type": "localImage", "path": path})).collect();
        if !said.is_empty() || input.is_empty() {
            input.push(json!({"type": "text", "text": said, "text_elements": []}));
        }
        let held = Held { key: key.into(), input: input.into() };
        if self.turn.is_some() {
            return vec![self.steer(held)];
        }
        self.held.push(held);
        let starting = self.pending.values().any(|w| matches!(w, Wanted::Turn(_)));
        if starting { Vec::new() } else { self.release(talk) }
    }

    fn look(&mut self, subject: Subject, _: &mut Talk) -> Vec<Value> {
        if !self.greeted {
            self.early.push(subject);
            return Vec::new();
        }
        match subject {
            Subject::Usage => vec![self.call(Wanted::Look(subject), "account/rateLimits/read", json!({}))],
            Subject::Mcp => {
                let params = json!({"detail": "toolsAndAuthOnly"});
                vec![self.call(Wanted::Look(subject), "mcpServerStatus/list", params)]
            }
            // Codex tự báo con số này sau mỗi lượt, đã có sẵn trong `info`.
            Subject::Context => Vec::new(),
        }
    }

    fn rewind(&mut self, key: &str, _files: bool, talk: &mut Talk) -> Vec<Value> {
        if self.thread.is_none() {
            talk.rewound = Some(Err(t!("Codex is still opening the session, try again in a moment").into()));
            return Vec::new();
        }
        vec![self.turns(key.into(), Vec::new(), &Value::Null)]
    }

    fn stop(&mut self, talk: &mut Talk) -> Vec<Value> {
        for held in std::mem::take(&mut self.held) {
            talk.sent(&held.key, Sent::Taken);
        }
        match (&self.thread, &self.turn) {
            (Some(thread), Some(turn)) => {
                let params = json!({"threadId": thread, "turnId": turn});
                vec![self.call(Wanted::Other, "turn/interrupt", params)]
            }
            _ => Vec::new(),
        }
    }

    fn answer(&mut self, item: ItemId, answer: Answer, talk: &mut Talk) -> Result<Vec<Value>, String> {
        let asked = self.asks.remove(&item).ok_or(t!("Codex is no longer waiting for this answer"))?;
        let mut out = Vec::new();
        let (result, outcome) = match (asked.kind, answer) {
            (Sort::Approve { .. }, Answer::Allow | Answer::Go(_)) => {
                (json!({"decision": "accept"}), t!("Allowed").to_owned())
            }
            (Sort::Approve { always }, Answer::AllowAlways) => (
                json!({"decision": always.unwrap_or("accept".into())}),
                t!("Allowed for this session").to_owned(),
            ),
            (Sort::Approve { .. }, Answer::Deny(why)) => {
                out.extend(self.aside(why, talk));
                (json!({"decision": "decline"}), t!("Denied").to_owned())
            }
            (Sort::Questions, Answer::Deny(why)) => {
                out.extend(self.aside(why, talk));
                (json!({"answers": {}}), t!("Skipped").to_owned())
            }
            (Sort::Questions, Answer::Choices(picked)) => {
                let secret = match talk.get(item) {
                    Some(Part::Ask(a)) => matches!(&a.what, What::Questions(q) if q.iter().any(|q| q.secret)),
                    _ => false,
                };
                let answers: serde_json::Map<String, Value> =
                    picked.iter().map(|(q, a)| (q.clone(), json!({"answers": a}))).collect();
                (
                    json!({"answers": answers}),
                    if secret { t!("Answered").into() } else { said(&picked, talk.get(item)) },
                )
            }
            (Sort::Questions, _) => (json!({"answers": {}}), t!("Skipped").to_owned()),
            (Sort::Permissions(wanted), Answer::Allow | Answer::Go(_)) => {
                (json!({"permissions": wanted, "scope": "turn"}), t!("Allowed").to_owned())
            }
            (Sort::Permissions(wanted), Answer::AllowAlways) => (
                json!({"permissions": wanted, "scope": "session"}),
                t!("Allowed for this session").to_owned(),
            ),
            (Sort::Permissions(_), _) => {
                (json!({"permissions": {}, "scope": "turn"}), t!("Denied").to_owned())
            }
            (Sort::Approve { .. }, Answer::Choices(_)) => {
                return Err(t!("This question only takes yes or no").into());
            }
        };
        out.insert(0, json!({"id": asked.request, "result": result}));
        talk.answered(item, outcome);
        Ok(out)
    }
}

/// Khi nào hỏi, được ghi tới đâu, ai duyệt.
fn policy(mode: Mode) -> (&'static str, Option<&'static str>, &'static str) {
    match mode {
        Mode::Own => ("", None, "user"),
        Mode::Ask | Mode::Plan => ("on-request", Some("read-only"), "user"),
        Mode::Edits => ("on-request", Some("workspace-write"), "user"),
        Mode::Auto => ("on-request", Some("workspace-write"), "auto_review"),
        Mode::Full => ("never", Some("danger-full-access"), "user"),
    }
}

fn diff_of(changes: &[&Value]) -> String {
    let mut out = String::new();
    for change in changes {
        let body = change["diff"].as_str().unwrap_or_default();
        if changes.len() > 1 {
            out += &format!("diff --git {}\n", text(&change["path"]));
        }
        match change["kind"]["type"].as_str() {
            Some("add") if !body.starts_with("@@") => out += &look::added(body),
            Some("delete") if !body.starts_with("@@") => {
                out += &format!("@@ -1,{} +0,0 @@\n", body.lines().count());
                body.lines().for_each(|l| out += &format!("-{l}\n"));
            }
            _ => out += body,
        }
        if !out.ends_with('\n') {
            out.push('\n');
        }
    }
    clip(&out)
}

fn trouble(error: &Value, talk: &mut Talk) {
    let message = text(&error["message"]);
    // Lỗi từ máy chủ thường là cả một cục JSON.
    let message = serde_json::from_str::<Value>(&message)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().or(v["detail"].as_str()).map(str::to_owned))
        .unwrap_or(message);
    let message = first_line(&message);
    let (tone, text, fix) = match error["codexErrorInfo"].as_str().unwrap_or_default() {
        "unauthorized" => (Tone::Bad, t!("Codex could not sign in. {message}"), Some(Fix::SignIn)),
        "usageLimitExceeded" | "rateLimitExceeded" => {
            (Tone::Warn, t!("Codex usage limit reached. {message}"), Some(Fix::Retry))
        }
        "contextWindowExceeded" => (
            Tone::Warn,
            t!("The chat is too long for the model. Type /compact to summarize it, then \
             ask again.")
            .into(),
            None,
        ),
        "serverOverloaded" => (Tone::Warn, t!("Codex's servers are overloaded.").into(), Some(Fix::Retry)),
        _ => (
            Tone::Bad,
            if message.is_empty() { t!("Codex reported an error.").into() } else { message },
            Some(Fix::Retry),
        ),
    };
    talk.note(tone, text, fix);
}

/// Cỡ phiên cũ, để báo trước khi gửi lại cả cục.
pub(super) fn heavy(tokens: u64) -> Option<String> {
    (tokens >= 100_000).then(|| {
        t!(
            "This session carries {} tokens of context. Your first message sends all \
             of it again and uses more of your limit than usual. Type /compact first to make it \
             lighter.",
            thousands(tokens)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> (Codex, Talk) {
        let (mut c, mut t) = (Codex::new("/du/an", &[]), Talk::default());
        c.hello(&mut t);
        let out = c.hear(&json!({"id": 1, "result": {}}), &mut t);
        let open = out.iter().find(|m| m["method"] == "thread/start").unwrap()["id"].clone();
        c.hear(&json!({"id": open, "result": {"model": "m", "thread": {"id": "T", "turns": []}}}), &mut t);
        (c, t)
    }

    fn say(t: &mut Talk, key: &str) {
        t.add(Part::User { key: key.into(), text: key.into(), images: vec![], state: Sent::Waiting });
    }

    #[test]
    fn a_message_typed_before_the_session_exists_is_not_lost() {
        let (mut c, mut t) = (Codex::new("/", &[]), Talk::default());
        c.hello(&mut t);
        say(&mut t, "a");
        assert!(c.send("a", "a", &[], &mut t).is_empty());
        let out = c.hear(&json!({"id": 1, "result": {}}), &mut t);
        let open = out.last().unwrap()["id"].clone();
        let out = c.hear(&json!({"id": open, "result": {"thread": {"id": "T"}}}), &mut t);
        assert_eq!(out[0]["method"], "turn/start");
        assert_eq!(out[0]["params"]["clientUserMessageId"], "a");
        assert_eq!(t.items.len(), 1);
    }

    #[test]
    fn a_steer_that_misses_the_turn_starts_the_next_one() {
        let (mut c, mut t) = ready();
        say(&mut t, "a");
        let start = c.send("a", "a", &[], &mut t)[0]["id"].clone();
        c.hear(&json!({"id": start, "result": {"turn": {"id": "L1"}}}), &mut t);
        say(&mut t, "b");
        let steer = c.send("b", "b", &[], &mut t);
        assert_eq!(steer[0]["params"]["expectedTurnId"], "L1");
        c.hear(&json!({"method": "turn/completed", "params": {"threadId": "T", "turn": {"id": "L1", "status": "completed"}}}), &mut t);
        let out = c.hear(&json!({"id": steer[0]["id"], "error": {"message": "no active turn"}}), &mut t);
        assert_eq!(out[0]["method"], "turn/start");
        assert_eq!(out[0]["params"]["clientUserMessageId"], "b");
    }

    #[test]
    fn streamed_words_survive_an_empty_final_message() {
        let (mut c, mut t) = ready();
        let item = |text: &str| json!({"type": "agentMessage", "id": "i", "text": text});
        c.hear(&json!({"method": "item/started", "params": {"threadId": "T", "item": item("")}}), &mut t);
        c.hear(&json!({"method": "item/agentMessage/delta", "params": {"threadId": "T", "itemId": "i", "delta": "chào"}}), &mut t);
        c.hear(&json!({"method": "item/completed", "params": {"threadId": "T", "item": item("")}}), &mut t);
        assert!(matches!(&t.items[0].part, Part::Say { text, done: true } if text == "chào"));
    }

    #[test]
    fn a_secret_answer_is_never_written_down() {
        let (mut c, mut t) = ready();
        c.hear(&json!({"id": 9, "method": "item/tool/requestUserInput", "params": {"threadId": "T", "questions": [
            {"id": "q", "header": "Khoá", "question": "Khoá API?", "isSecret": true, "options": null}]}}), &mut t);
        let item = t.open_ask().unwrap();
        let out =
            c.answer(item, Answer::Choices([("q".into(), vec!["sk-bimat".into()])].into()), &mut t).unwrap();
        assert_eq!(out[0]["result"]["answers"]["q"]["answers"][0], "sk-bimat");
        assert!(!serde_json::to_string(&t.items).unwrap().contains("bimat"));
    }
}
