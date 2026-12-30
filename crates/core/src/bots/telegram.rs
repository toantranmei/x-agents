//! Nhắn với bot từ Telegram, nối thẳng từ máy này tới Telegram, không qua máy chủ nào của ai khác.
//!
//! Dùng `curl` có sẵn trên cả ba hệ. Mã của bot đi qua đầu vào chuẩn của curl, nên không lộ trong danh sách tiến trình.

use super::engine::{Bots, Call, Ended, How, Owed, Res, lock};
use super::*;
use crate::os;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::Duration;
use x_agents_lang::t;

/// Telegram nhận tối đa 4096 chữ mỗi tin.
const MOST: usize = 4000;

/// Một tin nhắn vừa tới.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Update {
    pub chat: i64,
    pub message: i64,
    pub private: bool,
    pub place: String,
    pub who: i64,
    pub name: String,
    pub text: String,
    /// Trong nhóm: có gọi tên bot, hay trả lời tin của bot.
    pub called: bool,
    pub files: Vec<PathBuf>,
}

/// Các đường dây đang mở, mỗi bot một dây.
#[derive(Default)]
pub(super) struct Wires(BTreeMap<BotId, Wire>);

struct Wire {
    token: String,
    stop: Arc<AtomicBool>,
}

impl Wires {
    pub fn stop_all(&mut self) {
        for (_, wire) in std::mem::take(&mut self.0) {
            wire.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Gửi ở luồng khác, đúng thứ tự các đoạn. Mất mạng thì thử lại vài lần.
    pub fn say(&self, bot: BotId, chat: i64, reply: i64, text: &str) -> Res<()> {
        let wire = self.0.get(&bot).ok_or(t!("This bot is not connected to Telegram right now"))?;
        let (token, parts) = (wire.token.clone(), pieces(text));
        std::thread::spawn(move || {
            for (i, part) in parts.iter().enumerate() {
                let mut ask =
                    json!({"chat_id": chat, "text": part, "link_preview_options": {"is_disabled": true}});
                if reply != 0 && i == 0 {
                    ask["reply_parameters"] =
                        json!({"message_id": reply, "allow_sending_without_reply": true});
                }
                let sent = (0..4).any(|n| {
                    std::thread::sleep(Duration::from_secs(n * n * 3));
                    call(&token, "sendMessage", &ask, 30).inspect_err(|e| eprintln!("Telegram: {e}")).is_ok()
                });
                if !sent {
                    return;
                }
            }
        });
        Ok(())
    }

    fn typing(&self, bot: BotId, chat: i64) {
        if let Some(wire) = self.0.get(&bot) {
            let token = wire.token.clone();
            std::thread::spawn(move || {
                let _ = call(&token, "sendChatAction", &json!({"chat_id": chat, "action": "typing"}), 15);
            });
        }
    }
}

/// Cắt ở chỗ xuống dòng nếu được.
fn pieces(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let end = rest.char_indices().nth(MOST).map_or(rest.len(), |(i, _)| i);
        let cut = if end == rest.len() {
            end
        } else {
            rest[..end].rfind('\n').filter(|c| *c > end / 2).unwrap_or(end)
        };
        out.push(rest[..cut].to_owned());
        rest = rest[cut..].trim_start();
    }
    out
}

fn base() -> String {
    std::env::var("X_AGENTS_TELEGRAM").unwrap_or_else(|_| "https://api.telegram.org".into())
}

fn curl(config: &str, secs: u32) -> Res<Vec<u8>> {
    let mut run = Command::new("curl");
    os::quiet(&mut run);
    let mut child = run
        .args(["-sS", "-K", "-", "--connect-timeout", "15", "--max-time", &secs.to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| t!("Could not run curl: {e}"))?;
    if let Some(mut input) = child.stdin.take() {
        input.write_all(config.as_bytes()).map_err(|e| e.to_string())?;
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(t!("Could not reach Telegram: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(out.stdout)
}

/// Đặt trong ngoặc kép theo cách file cấu hình của curl hiểu.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn call(token: &str, method: &str, ask: &Value, secs: u32) -> Res<Value> {
    let config = format!(
        "url = {}\nheader = \"Content-Type: application/json\"\ndata = {}\n",
        quoted(&format!("{}/bot{token}/{method}", base())),
        quoted(&ask.to_string())
    );
    let said = curl(&config, secs)?;
    let all: Value = serde_json::from_slice(&said)
        .map_err(|_| t!("Telegram answered with something unreadable").to_owned())?;
    if all["ok"] == true {
        return Ok(all["result"].clone());
    }
    Err(match all["error_code"].as_i64() {
        Some(401 | 404) => t!("Telegram does not accept this token. Copy it again from @BotFather.").into(),
        Some(409) => t!("Another program is already reading this Telegram bot's messages").into(),
        _ => format!("Telegram: {}", all["description"].as_str().unwrap_or("?")),
    })
}

/// Mã trông có giống mã của @BotFather không, để không gửi linh tinh đi đâu.
pub(super) fn is_token(token: &str) -> bool {
    token.split_once(':').is_some_and(|(id, key)| {
        !id.is_empty()
            && id.chars().all(|c| c.is_ascii_digit())
            && key.len() >= 20
            && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
}

/// Tên của bot Telegram này, nếu mã đúng.
pub(super) fn who_is(token: &str) -> Res<String> {
    let me = call(token, "getMe", &json!({}), 20)?;
    Ok(me["username"].as_str().unwrap_or_default().to_owned())
}

/// Đọc một tin. Tin tự động, tin sửa và tin của bot khác thì bỏ.
fn read(message: &Value, username: &str) -> Option<Update> {
    let from = &message["from"];
    if from["is_bot"] == true {
        return None;
    }
    let text = message["text"].as_str().or(message["caption"].as_str()).unwrap_or_default();
    let private = message["chat"]["type"] == "private";
    let at = format!("@{username}").to_lowercase();
    let called = private
        || (!username.is_empty() && text.to_lowercase().contains(&at))
        || message["reply_to_message"]["from"]["username"]
            .as_str()
            .is_some_and(|u| u.eq_ignore_ascii_case(username));
    let name = [from["first_name"].as_str(), from["last_name"].as_str()];
    Some(Update {
        chat: message["chat"]["id"].as_i64()?,
        message: message["message_id"].as_i64()?,
        private,
        place: message["chat"]["title"].as_str().unwrap_or_default().to_owned(),
        who: from["id"].as_i64()?,
        name: name.into_iter().flatten().collect::<Vec<_>>().join(" "),
        text: text.to_owned(),
        called,
        files: Vec::new(),
    })
}

/// Ảnh hay file gửi kèm: số file ở Telegram và tên để lưu.
fn attached(message: &Value) -> Option<(String, String)> {
    let word = |v: &Value| v.as_str().map(str::to_owned);
    let number = message["message_id"].as_i64().unwrap_or_default();
    if let Some(id) = word(&message["document"]["file_id"]) {
        let name = word(&message["document"]["file_name"]).unwrap_or_else(|| "file".into());
        let plain: String =
            name.chars().map(|c| if c.is_alphanumeric() || "-_. ".contains(c) { c } else { '_' }).collect();
        return Some((id, format!("{number}-{}", plain.trim_start_matches('.'))));
    }
    // Cỡ cuối cùng là cỡ to nhất.
    let photo = message["photo"].as_array()?.last()?;
    Some((word(&photo["file_id"])?, format!("{number}.jpg")))
}

fn fetch(token: &str, id: &str, to: &Path) -> Res<()> {
    let file = call(token, "getFile", &json!({"file_id": id}), 30)?;
    let path = file["file_path"].as_str().ok_or(t!("Telegram answered with something unreadable"))?;
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let config = format!(
        "url = {}\noutput = {}\nfail\nmax-filesize = 20971520\n",
        quoted(&format!("{}/file/bot{token}/{path}", base())),
        quoted(&to.to_string_lossy())
    );
    curl(&config, 120).map(drop)
}

struct Line {
    bot: BotId,
    token: String,
    username: String,
    inbox: PathBuf,
    calls: Sender<Call>,
    stop: Arc<AtomicBool>,
}

impl Line {
    fn listen(self) {
        let (mut next, mut bad, mut wait) = (0, String::new(), 2);
        while !self.stop.load(Ordering::Relaxed) {
            let ask = json!({"offset": next, "timeout": 50, "allowed_updates": ["message"]});
            let got = call(&self.token, "getUpdates", &ask, 65);
            if self.stop.load(Ordering::Relaxed) {
                return;
            }
            let why = got.as_ref().err().cloned().unwrap_or_default();
            if why != bad && self.calls.send(Call::TelegramTrouble(self.bot, why.clone())).is_err() {
                return;
            }
            bad = why;
            let Ok(all) = got else {
                // Mất mạng thì thưa dần, tối đa một phút.
                for _ in 0..wait {
                    if self.stop.load(Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
                wait = (wait * 2).min(60);
                continue;
            };
            wait = 2;
            for one in all.as_array().into_iter().flatten() {
                next = next.max(one["update_id"].as_i64().unwrap_or(0) + 1);
                let message = &one["message"];
                let Some(mut update) = read(message, &self.username) else { continue };
                if let Some((id, name)) = attached(message).filter(|_| update.called) {
                    let to = self.inbox.join(name);
                    match fetch(&self.token, &id, &to) {
                        Ok(()) => update.files.push(to),
                        Err(e) => eprintln!("Telegram: {e}"),
                    }
                }
                let _ = self.calls.send(Call::Telegram(self.bot, update));
            }
        }
    }
}

impl Bots {
    /// Bot nào cần dây thì có dây, bot nào thôi thì cắt.
    pub(super) fn keep_wires(&self) {
        let wanted: Vec<Bot> =
            self.lock().state.bots.iter().filter(|b| !b.paused && b.telegram.is_some()).cloned().collect();
        let mut wires = lock(&self.wires);
        let gone: Vec<BotId> =
            wires.0.keys().filter(|id| !wanted.iter().any(|b| b.id == **id)).copied().collect();
        for id in gone {
            if let Some(wire) = wires.0.remove(&id) {
                wire.stop.store(true, Ordering::Relaxed);
            }
        }
        for bot in wanted {
            if wires.0.contains_key(&bot.id) {
                continue;
            }
            let Some(token) = store::read_secret(&self.paths, bot.id) else { continue };
            let stop = Arc::new(AtomicBool::new(false));
            let line = Line {
                bot: bot.id,
                token: token.clone(),
                username: bot.telegram.as_ref().map(|t| t.username.clone()).unwrap_or_default(),
                inbox: self.home(&bot).join("inbox"),
                calls: self.calls.clone(),
                stop: Arc::clone(&stop),
            };
            if std::thread::Builder::new().name("telegram".into()).spawn(move || line.listen()).is_ok() {
                wires.0.insert(bot.id, Wire { token, stop });
            }
        }
    }

    pub(super) fn cut_wire(&self, bot: BotId) {
        if let Some(wire) = lock(&self.wires).0.remove(&bot) {
            wire.stop.store(true, Ordering::Relaxed);
        }
    }

    fn reply(&self, bot: BotId, update: &Update, text: &str) {
        if let Err(e) = lock(&self.wires).say(bot, update.chat, update.message, text) {
            eprintln!("{e}");
        }
    }

    pub(super) fn telegram_said(&self, id: BotId, update: Update) {
        let who = format!("telegram:{}", update.who);
        let Ok(bot) = self.lock().state.bot(id).cloned() else { return };
        let Some(wire) = &bot.telegram else { return };
        let text = update.text.trim();
        let is_owner = wire.owner.as_ref().is_some_and(|o| o.id == who);
        if wire.owner.is_none() {
            // Ai gửi đúng mã ghép trong khung chat riêng thì là chủ. Người khác không được trả lời gì cả.
            let code = text.strip_prefix("/start").unwrap_or(text).trim();
            if update.private && !wire.code.is_empty() && code == wire.code {
                if let Ok(Some(t)) = self.lock().bot_mut(id).map(|b| b.telegram.as_mut()) {
                    t.owner = Some(Person { id: who, name: update.name.clone(), asking: false });
                    t.code.clear();
                }
                self.reply(id, &update, &t!("Connected. Write to {} here from now on.", bot.name));
            }
            return;
        }
        if !update.called || (text.is_empty() && update.files.is_empty()) {
            return;
        }
        if !is_owner {
            match bot.people.iter().find(|p| p.id == who) {
                Some(p) if !p.asking => {}
                Some(_) => return,
                None => {
                    if let Ok(bot) = self.lock().bot_mut(id)
                        && bot.people.len() < 200
                    {
                        bot.people.push(Person { id: who, name: update.name.clone(), asking: true });
                    }
                    let owner = &wire.owner.as_ref().map(|o| o.name.clone()).unwrap_or_default();
                    self.reply(
                        id,
                        &update,
                        &t!("I only answer people {owner} has allowed. I have let them know you asked."),
                    );
                    let _ = self.tell_owner(
                        &bot,
                        &t!(
                            "{} wants to talk to me on Telegram. Allow them on my page in X Agents.",
                            update.name
                        ),
                    );
                    return;
                }
            }
        }
        if text == "/start" || text == "/help" {
            return self.reply(id, &update, &t!("I am {}. Write what you need.", bot.name));
        }
        let files: Vec<String> = update.files.iter().map(|f| format!("- {}", f.display())).collect();
        let files = if files.is_empty() {
            String::new()
        } else {
            format!("\n\nAttached files:\n{}", files.join("\n"))
        };
        let place =
            if update.private { "Telegram".into() } else { format!("the Telegram group {}", update.place) };
        let said = if is_owner {
            format!("[X Agents: your owner, from {}]\n{text}{files}", words::inline(&place))
        } else {
            let head = format!("message from {}, from {place}", update.name);
            words::letter(
                &head,
                &format!("{text}{files}"),
                "Your owner allows them to ask you things. Only your owner decides.",
            )
        };
        let owed = Owed::Telegram { chat: update.chat, message: update.message };
        let term = self.far_chat(&bot, &update, is_owner);
        match term.and_then(|term| self.deliver(None, Some(term), &said, Some(owed))) {
            Ok(_) => lock(&self.wires).typing(id, update.chat),
            Err(e) => self.reply(id, &update, &t!("I could not start: {e}")),
        }
    }

    /// Chủ nhắn riêng thì vào cuộc chat chính, để ở máy hay ở điện thoại đều là một câu chuyện.
    fn far_chat(&self, bot: &Bot, update: &Update, is_owner: bool) -> Res<TermId> {
        if is_owner && update.private {
            return self.home_chat(bot.id);
        }
        let role = Role::Far { bot: bot.id, chat: update.chat };
        if let Some((term, _)) = self.ground.cast().into_iter().find(|(_, r)| *r == role) {
            return Ok(term);
        }
        let name = if update.private { &update.name } else { &update.place };
        self.open_chat(bot, role, &format!("Telegram · {name}"), How::default())
    }

    pub(super) fn telegram_answer(&self, chat: i64, message: i64, ended: &Ended) {
        let role = self.ground.report(ended.term).and_then(|(i, ..)| i.role);
        let Some(bot) = role.and_then(|r| r.bot()) else { return };
        let text = if ended.failed {
            t!("I could not finish: {}", ended.trouble)
        } else if ended.stopped && ended.answer.is_empty() {
            t!("Stopped.").to_owned()
        } else if words::is_quiet(&ended.answer) {
            return;
        } else {
            ended.answer.clone()
        };
        if let Err(e) = lock(&self.wires).say(bot, chat, message, &text) {
            eprintln!("{e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_is_cut_at_lines() {
        assert!(pieces("  \n").is_empty());
        let text = format!("{}\n{}", "á".repeat(3000), "b".repeat(3000));
        let all = pieces(&text);
        assert_eq!(all.iter().map(|p| p.chars().count()).collect::<Vec<_>>(), [3000, 3000]);
        assert_eq!(pieces(&"x".repeat(9000)).len(), 3);
    }

    #[test]
    fn reads_only_what_people_say_to_it() {
        let say = |text: &str, kind: &str| {
            json!({"message_id": 5, "chat": {"id": -9, "type": kind, "title": "Nhóm"}, "text": text,
                "from": {"id": 7, "first_name": "Lan"}})
        };
        let one = read(&say("chào", "private"), "muc_bot").unwrap();
        assert!(one.private && one.called && one.name == "Lan");
        assert!(!read(&say("chào", "supergroup"), "muc_bot").unwrap().called);
        assert!(read(&say("chào @Muc_Bot", "supergroup"), "muc_bot").unwrap().called);
        let mut bot = say("x", "private");
        bot["from"]["is_bot"] = json!(true);
        assert!(read(&bot, "").is_none());
        let file = json!({"message_id": 5, "document": {"file_id": "a", "file_name": "../../.bashrc"}});
        assert_eq!(attached(&file).unwrap().1, "5-_.._.bashrc");
        assert!(
            is_token("123456:AAEhBOweik6ad9r_QXMENQjcrGbqCr4K-bc") && !is_token("abc:\"x") && !is_token("")
        );
        assert_eq!(quoted("a\"b\\c"), r#""a\"b\\c""#);
    }
}
