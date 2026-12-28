//! Kịch bản: nhiều bước trong một lần gọi. Agent viết một đoạn JavaScript nhỏ, chạy ngay cạnh trình duyệt, và chỉ nhận lại
//! thứ nó `print` ra, nên những trang trung gian không phải đi qua mô hình. Cùng ý với "Code Mode" của Cloudflare.
//! Đoạn mã không có file, không có mạng, không có gì ngoài `web` và `print`.

use super::words;
use super::{Action, Aim, Answer, Browser};
use base64::Engine;
use rquickjs::{Context, Ctx, Exception, Function, Runtime};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const MOST: usize = 20_000;
const START: &str = r#"
globalThis.web = new Proxy({}, { get: (_, name) => (...args) => {
  if (typeof name !== 'string') return undefined;
  name = name.replace(/[A-Z]/g, (c) => '-' + c.toLowerCase());
  const words = [name], flags = [];
  for (const a of args) {
    if (typeof a === 'function') words.push(`(${a})()`);
    else if (a && typeof a === 'object' && name !== 'headers') {
      for (const [k, v] of Object.entries(a)) {
        if (v === false || v == null) continue;
        flags.push('--' + k.replace(/[A-Z]/g, (c) => '-' + c.toLowerCase()));
        if (v !== true) flags.push(String(v));
      }
    } else words.push(a && typeof a === 'object' ? JSON.stringify(a) : String(a));
  }
  const said = __web([words[0], ...flags, '--', ...words.slice(1)]);
  if (name === 'eval' || name === 'is') return said === '' ? undefined : JSON.parse(said);
  return name === 'get' && args[0] === 'count' ? +said : said;
} });
globalThis.print = (...all) => __print(all.map((a) => typeof a === 'string' ? a : JSON.stringify(a)).join(' '));
globalThis.console = { log: print };
globalThis.sleep = (ms) => __sleep(ms);
"#;

impl Browser {
    pub(super) fn script(self: &Arc<Self>, code: &str, aim: &Aim, seconds: u64) -> Result<Answer, String> {
        let until = Instant::now() + Duration::from_secs(seconds);
        let out = Rc::new(RefCell::new(String::new()));
        let runtime = Runtime::new().map_err(|e| e.to_string())?;
        runtime.set_memory_limit(64 << 20);
        runtime.set_max_stack_size(512 << 10);
        runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() > until)));
        let context = Context::full(&runtime).map_err(|e| e.to_string())?;
        let failed = context.with(|js| {
            let (browser, aim) = (self.clone(), aim.clone());
            let web = move |js: Ctx, words: Vec<String>| {
                let late = Instant::now() > until;
                let done =
                    if late { Err("The script ran out of time".into()) } else { browser.step(&words, &aim) };
                done.map_err(|e| Exception::throw_message(&js, &e))
            };
            let say = out.clone();
            let print = move |text: String| {
                let mut out = say.borrow_mut();
                if out.len() < MOST {
                    out.push_str(&text);
                    out.push('\n');
                }
            };
            let sleep = move |ms: f64| {
                let left = until.saturating_duration_since(Instant::now());
                std::thread::sleep(Duration::from_millis(ms.max(0.) as u64).min(left));
            };
            let run = || -> rquickjs::Result<()> {
                let all = js.globals();
                all.set("__web", Function::new(js.clone(), web)?)?;
                all.set("__print", Function::new(js.clone(), print)?)?;
                all.set("__sleep", Function::new(js.clone(), sleep)?)?;
                js.eval::<(), _>(START)?;
                // Bọc trong hàm để viết `return` được; trả về gì thì in ra.
                js.eval::<(), _>(format!(
                    "{{ const said = (() => {{ {code}\n }})(); if (said !== undefined) print(said); }}"
                ))
            };
            run().err().map(|_| {
                let problem = js.catch();
                let text = problem.as_exception().and_then(|e| e.message());
                text.or_else(|| problem.as_string().and_then(|s| s.to_string().ok())).unwrap_or_default()
            })
        });
        let mut text = out.take();
        if text.len() > MOST {
            let mut at = MOST;
            while !text.is_char_boundary(at) {
                at -= 1;
            }
            text.truncate(at);
            text.push_str("\n(cut here: print less)");
        }
        match failed {
            None => Ok(Answer::Text(if text.is_empty() { "(done, nothing printed)".into() } else { text })),
            Some(why) => {
                let why =
                    if why.is_empty() || why == "interrupted" { "The script ran out of time" } else { &why };
                // Đã in gì trước khi hỏng thì vẫn cần để biết hỏng ở đâu.
                Err(if text.is_empty() { why.to_owned() } else { format!("{text}{why}") })
            }
        }
    }

    fn step(self: &Arc<Self>, words: &[String], aim: &Aim) -> Result<String, String> {
        let parsed = words::parse(words)?;
        let action = match parsed.action {
            // Trong kịch bản thì cần giá trị thật chứ không phải chữ để đọc.
            Action::Eval { code, seconds } => Action::Do {
                what: "json".into(),
                args: serde_json::json!({ "code": code, "seconds": seconds }),
            },
            other => other,
        };
        match self.run(action, aim)? {
            Answer::Text(text) => Ok(text),
            Answer::Picture(bytes) => {
                static NEXT: AtomicU64 = AtomicU64::new(1);
                let asked = parsed.file.unwrap_or_default().to_lowercase();
                let kind = if asked.ends_with("jpg") || asked.ends_with("jpeg") { "jpg" } else { "png" };
                let name = format!(
                    "x-agents-{}-{}.{kind}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                );
                let file = std::env::temp_dir().join(name);
                std::fs::write(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
                Ok(file.display().to_string())
            }
        }
    }
}

/// Hình trong câu trả lời của kịch bản, cho MCP gửi kèm.
pub fn pictures(text: &str) -> Vec<(&'static str, String)> {
    let mine = |word: &&str| word.contains("x-agents-") && (word.ends_with(".png") || word.ends_with(".jpg"));
    let read = |word: &str| {
        let kind = if word.ends_with(".png") { "image/png" } else { "image/jpeg" };
        let bytes = std::fs::read(word).ok()?;
        Some((kind, base64::engine::general_purpose::STANDARD.encode(bytes)))
    };
    text.lines().filter(mine).filter_map(read).take(4).collect()
}
