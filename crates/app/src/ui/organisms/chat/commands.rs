//! Lệnh `/`. Lệnh nào trong terminal mở ra một màn hình thì ở đây có chỗ hiện riêng; lệnh nào agent tự làm được thì gửi
//! cho nó; lệnh chỉ chạy được trong terminal thì nói rõ và mở giúp. Không lệnh nào bị nuốt mất.

use super::about::Page;
use super::*;
use x_agents_core::agents::Kind;
use x_agents_core::chat::{Command, Mode, Phase};
use x_agents_core::fold::fold;

pub(super) struct Own {
    /// Tên chính, rồi các tên khác người ta quen gõ.
    pub names: &'static [&'static str],
    pub hint: &'static str,
    does: Does,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Does {
    Show(Page),
    Model,
    Effort,
    Permissions,
    Plan,
    History,
    Clear,
    Rename,
    Back,
    Changes,
    Copy,
    Export,
    SignIn,
    Memory,
    Terminal,
}

const fn own(names: &'static [&'static str], hint: &'static str, does: Does) -> Own {
    Own { names, hint, does }
}

pub(super) const OWN: &[Own] = &[
    own(&["usage", "cost", "stats"], "", Does::Show(Page::Usage)),
    own(&["context"], "", Does::Show(Page::Context)),
    own(&["status"], "", Does::Show(Page::Session)),
    own(&["mcp"], "", Does::Show(Page::Mcp)),
    own(&["help", "commands"], "", Does::Show(Page::Commands)),
    own(&["model"], "[model]", Does::Model),
    own(&["effort"], "[level]", Does::Effort),
    own(&["permissions", "approvals", "allowed-tools"], "", Does::Permissions),
    own(&["plan"], "[task]", Does::Plan),
    own(&["clear", "new", "reset"], "", Does::Clear),
    own(&["resume", "continue", "sessions"], "", Does::History),
    own(&["rewind", "undo", "checkpoint"], "", Does::Back),
    own(&["rename"], "<name>", Does::Rename),
    own(&["diff"], "", Does::Changes),
    own(&["copy"], "", Does::Copy),
    own(&["export"], "", Does::Export),
    own(&["memory"], "", Does::Memory),
    own(&["login"], "", Does::SignIn),
    own(&["terminal"], "", Does::Terminal),
];

pub(super) fn blurb(name: &str) -> &'static str {
    match name {
        "usage" => t!("Plan limits, cost and tokens"),
        "context" => t!("What fills the context, and how much is left"),
        "status" => t!("Model, permissions, folder and session"),
        "mcp" => t!("MCP servers and whether they work"),
        "help" => t!("Every command"),
        "model" => t!("Choose the model"),
        "effort" => t!("How long to think"),
        "permissions" => t!("What the agent may do without asking"),
        "plan" => t!("Only read and propose, touch nothing yet"),
        "clear" => t!("Start over in this tab; the old chat stays in history"),
        "resume" => t!("Open an earlier chat"),
        "rewind" => t!("Go back to an earlier message"),
        "rename" => t!("Name this chat"),
        "diff" => t!("Everything changed in this folder"),
        "copy" => t!("Copy the last answer"),
        "export" => t!("Copy the whole chat as Markdown"),
        "memory" => t!("Open the instructions file of this project"),
        "login" => t!("Sign in from a terminal"),
        "terminal" => t!("Continue in terminal"),
        _ => "",
    }
}

/// Chỉ có trên màn hình của chính agent trong terminal.
const TERMINAL_ONLY: &[&str] = &[
    "add-dir",
    "agents",
    "apps",
    "bug",
    "chrome",
    "config",
    "desktop",
    "doctor",
    "experimental",
    "feedback",
    "hooks",
    "ide",
    "install-github-app",
    "install-slack-app",
    "keybindings",
    "keymap",
    "logout",
    "mobile",
    "output-style",
    "personality",
    "plugin",
    "plugins",
    "privacy-settings",
    "release-notes",
    "remote-control",
    "remote-env",
    "sandbox",
    "settings",
    "setup-default-sandbox",
    "skills",
    "stickers",
    "statusline",
    "tasks",
    "terminal-setup",
    "theme",
    "tui",
    "upgrade",
    "vim",
];

/// Có trong danh sách agent đưa, nhưng không phải để người gõ.
fn is_junk(c: &Command) -> bool {
    c.name.starts_with('_')
        || c.about.starts_with("(removed)")
        || matches!(c.name.as_str(), "workflow-launch-exec" | "heapdump")
}

fn find(name: &str) -> Option<&'static Own> {
    OWN.iter().find(|c| c.names.contains(&name))
}

/// `/tên phần-còn-lại`. Đường dẫn như `/Users/toan` thì không phải lệnh.
pub(super) fn split(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix('/')?;
    let (name, rest) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let fine = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '.');
    let first = name.chars().next()?;
    (first.is_alphanumeric() || first == '_').then_some(())?;
    name.chars().all(fine).then_some((name, rest.trim()))
}

/// Tên gần giống nhất, nếu đủ giống để đáng nhắc.
fn nearest<'a>(name: &str, all: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let most = name.chars().count() / 3 + 1;
    let all = all.map(|n| (apart(name, n), n)).filter(|(d, n)| *d <= most || n.starts_with(name));
    all.min_by_key(|(d, _)| *d).map(|(_, n)| n)
}

/// Sửa bao nhiêu chữ thì chữ này thành chữ kia; đảo hai chữ liền nhau tính là một lần sửa.
fn apart(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut table = vec![vec![0; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            table[i][j] = if i == 0 || j == 0 {
                i + j
            } else {
                let swap = i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1];
                let other = table[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
                let best = other.min(table[i - 1][j] + 1).min(table[i][j - 1] + 1);
                if swap { best.min(table[i - 2][j - 2] + 1) } else { best }
            };
        }
    }
    table[a.len()][b.len()]
}

/// Một dòng nhắc nhỏ trên ô gõ, tự mất khi gõ tiếp.
pub(super) struct Notice {
    pub text: String,
    /// Dòng lệnh để mở trong terminal.
    pub open: Option<String>,
}

/// Một lệnh trong bảng gợi ý.
pub(super) struct Offer {
    pub name: String,
    pub about: String,
    pub hint: String,
}

impl ChatPane {
    /// Lệnh của agent mà app không tự làm.
    pub(super) fn agent_commands(&self) -> impl Iterator<Item = &Command> {
        self.copy.menu.commands.iter().filter(|c| !is_junk(c) && find(&c.name).is_none())
    }

    pub(super) fn offers(&self, typed: &str) -> Vec<Offer> {
        let typed = fold(typed);
        let fits = |name: &str| fold(name).contains(&typed);
        // Gõ tên khác của lệnh, như `/cost`, thì vẫn ra đúng lệnh đó, dưới tên đang gõ.
        let own = OWN.iter().filter_map(|c| {
            let name = c.names.iter().find(|n| fits(n))?;
            Some(Offer { name: (*name).into(), about: blurb(c.names[0]).into(), hint: c.hint.into() })
        });
        let rest = self.agent_commands().filter(|c| fits(&c.name));
        let rest = rest.map(|c| Offer { name: c.name.clone(), about: c.about.clone(), hint: c.hint.clone() });
        let mut all: Vec<_> = own.chain(rest).collect();
        // Bắt đầu bằng đúng chữ đã gõ thì đứng trước.
        all.sort_by_key(|o| !fold(&o.name).starts_with(&typed));
        all
    }

    /// Lệnh gọi đúng agent này, đúng tài khoản này, trong terminal.
    pub fn command_line(&self, slash: Option<&str>) -> String {
        let info = &self.copy.info;
        let own = if info.command.trim().is_empty() { info.kind.default_command() } else { &info.command };
        match slash {
            // Hai agent kia không nhận lệnh `/` ngay lúc mở.
            Some(slash) if info.kind == Kind::Claude => format!("{own} {slash}"),
            _ => own.to_owned(),
        }
    }

    fn tell(&mut self, text: String, open: Option<String>, cx: &mut Context<Self>) {
        self.notice = Some(Notice { text, open });
        cx.notify();
    }

    pub(super) fn needs_terminal(&mut self, slash: &str, cx: &mut Context<Self>) {
        let text = match self.copy.info.kind {
            Kind::Claude => t!("/{slash} only works on Claude's own screen in a terminal."),
            kind => t!("/{slash} only works in a terminal. Open {} there and type it.", kind.label()),
        };
        let line = self.command_line(Some(&format!("/{slash}")));
        self.tell(text, Some(line), cx);
    }

    /// Chọn từ bảng chọn thay vì gõ. Chữ đang soạn dở thì giữ lại.
    pub fn run(&mut self, slash: &str, cx: &mut Context<Self>) {
        let draft = self.area.read(cx).text().to_owned();
        self.run_command(slash, cx);
        if !draft.is_empty() {
            self.area.update(cx, |a, cx| a.set(&draft, cx));
        }
    }

    /// Làm lệnh này. `false`: không phải việc của app, cứ gửi cho agent.
    pub(super) fn run_command(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let Some((name, rest)) = split(text) else { return false };
        self.notice = None;
        let from_agent = self.copy.menu.commands.iter().any(|c| c.name == name && !is_junk(c));
        if let Some(own) = find(name) {
            // `/mcp reconnect x` và những thứ tương tự là việc của agent.
            if from_agent && !rest.is_empty() && own.hint.is_empty() {
                return false;
            }
            let (does, rest) = (own.does, rest.to_owned());
            if self.do_own(does, &rest, cx) {
                self.empty(cx);
            }
            return true;
        }
        if from_agent {
            return false;
        }
        if TERMINAL_ONLY.contains(&name) {
            let name = name.to_owned();
            self.empty(cx);
            self.needs_terminal(&name, cx);
            return true;
        }
        // Chưa biết agent có những lệnh gì thì không dám nói là sai.
        if self.copy.menu.commands.is_empty() || self.doubted.as_deref() == Some(text) {
            self.doubted = None;
            return false;
        }
        self.doubted = Some(text.to_owned());
        let known = OWN.iter().flat_map(|c| c.names.iter().copied());
        let known = known.chain(self.agent_commands().map(|c| c.name.as_str()));
        let say = match nearest(name, known) {
            Some(near) => {
                t!("There is no /{name}. Did you mean /{near}? Press Enter again to send it as a message.")
            }
            None => t!("There is no /{name}. Press Enter again to send it as a message."),
        };
        self.tell(say, None, cx);
        true
    }

    /// `false`: giữ nguyên chữ trong ô gõ.
    fn do_own(&mut self, does: Does, rest: &str, cx: &mut Context<Self>) -> bool {
        match does {
            Does::Show(page) => self.open_page(page, cx),
            Does::Model if rest.is_empty() => self.open_popup(Popup::Model, cx),
            Does::Model => return self.set_model(rest, cx),
            Does::Effort if rest.is_empty() => self.open_popup(Popup::Effort, cx),
            Does::Effort => return self.set_effort(rest, cx),
            Does::Permissions => self.open_popup(Popup::Mode, cx),
            Does::Plan => {
                self.act(Act::SetMode(Mode::Plan), cx);
                match rest {
                    "" => self.tell(
                        t!("Plan mode is on: the agent reads and proposes, and touches nothing.").into(),
                        None,
                        cx,
                    ),
                    task => self.act(Act::Send { text: task.into(), images: Vec::new() }, cx),
                }
            }
            Does::History => cx.emit(ChatEvent::History),
            Does::Clear => {
                if self.copy.info.phase != Phase::Idle {
                    self.tell(t!("The agent is still working. Stop it with Esc first.").into(), None, cx);
                    return false;
                }
                self.page = None;
                self.act(Act::Clear, cx);
            }
            Does::Rename if rest.is_empty() => {
                self.area.update(cx, |a, cx| a.set("/rename ", cx));
                return false;
            }
            Does::Rename => {
                self.act(Act::Rename(rest.into()), cx);
                self.tell(t!("This chat is now called \"{rest}\"."), None, cx);
            }
            Does::Back => {
                if self.backs().is_empty() {
                    let why = if self.busy() {
                        t!("The agent is still working. Stop it with Esc first.")
                    } else {
                        t!("There is no message to go back to.")
                    };
                    self.tell(why.into(), None, cx);
                } else {
                    self.open_popup(Popup::Back, cx);
                }
            }
            Does::Changes => cx.emit(ChatEvent::Changes),
            Does::Copy => {
                let last = self.copy.items.last().map_or(0, |i| i.id + 1);
                let items = &self.copy.items;
                // Câu trả lời cuối có thể nằm trước vài câu chưa được trả lời.
                let last =
                    items.iter().rfind(|i| matches!(i.part, Part::Say { .. })).map_or(last, |i| i.id + 1);
                let answer = talk::answer(items, last);
                let say = if answer.is_empty() {
                    t!("There is no answer to copy yet.")
                } else {
                    t!("Copied the last answer.")
                };
                if !answer.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(answer));
                }
                self.tell(say.into(), None, cx);
            }
            Does::Export => self.copy_everything(cx),
            Does::SignIn => cx.emit(ChatEvent::SignIn),
            Does::Memory => {
                let name = if self.copy.info.kind == Kind::Claude { "CLAUDE.md" } else { "AGENTS.md" };
                let target = Target::File(links::Place::of(name));
                cx.emit(ChatEvent::Link { target, how: How::Open });
            }
            Does::Terminal => cx.emit(if crate::root::chat::can_swap(self.copy.info.kind) {
                ChatEvent::ToTerminal
            } else {
                ChatEvent::OpenAgent(self.command_line(None))
            }),
        }
        true
    }

    fn set_model(&mut self, wanted: &str, cx: &mut Context<Self>) -> bool {
        let (all, want) = (self.models(), fold(wanted));
        let exact = all.iter().find(|m| fold(&m.0) == want || fold(&m.1) == want);
        match exact.or(all.iter().find(|m| fold(&m.0).contains(&want) || fold(&m.1).contains(&want))) {
            Some(model) => {
                let (id, name) = (model.0.clone(), model.1.clone());
                self.use_model((id != "default").then_some(id), cx);
                self.tell(t!("Model: {name}."), None, cx);
                true
            }
            // Tên đầy đủ mà danh sách không kể vẫn có thể dùng được.
            None if want.contains('-') => {
                self.use_model(Some(wanted.into()), cx);
                self.tell(t!("Model: {wanted}."), None, cx);
                true
            }
            None => {
                self.open_popup(Popup::Model, cx);
                self.tell(t!("No model is called \"{wanted}\". Pick one from the list."), None, cx);
                true
            }
        }
    }

    fn set_effort(&mut self, wanted: &str, cx: &mut Context<Self>) -> bool {
        let want = fold(wanted);
        let found =
            self.efforts().into_iter().find(|e| *e == want || fold(&composer::effort_name(e)) == want);
        match found {
            Some(level) => {
                self.tell(t!("Thinking: {}.", composer::effort_name(&level).to_lowercase()), None, cx);
                self.act(Act::SetEffort(Some(level)), cx);
            }
            None if matches!(want.as_str(), "auto" | "default") => self.act(Act::SetEffort(None), cx),
            None if self.efforts().is_empty() => {
                self.tell(t!("This model has no thinking levels.").into(), None, cx);
            }
            None => {
                self.open_popup(Popup::Effort, cx);
                self.tell(t!("There is no level called \"{wanted}\". Pick one from the list."), None, cx);
            }
        }
        true
    }

    /// Các câu quay lại được, mới nhất trước.
    pub(super) fn backs(&self) -> Vec<(ItemId, String)> {
        let own = self.copy.items.iter().rev().filter_map(|i| match &i.part {
            Part::User { text, .. } if !text.starts_with("[X Agents: ") => {
                self.can_rewind(i.id)?;
                Some((i.id, text.lines().next().unwrap_or_default().to_owned()))
            }
            _ => None,
        });
        own.take(30).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{OWN, TERMINAL_ONLY, apart, blurb, nearest, split};

    #[test]
    fn a_path_is_not_a_command() {
        assert_eq!(split("/usage"), Some(("usage", "")));
        assert_eq!(split("/model  opus "), Some(("model", "opus")));
        assert_eq!(split("/plugin:do-it x\ny"), Some(("plugin:do-it", "x\ny")));
        for not in ["/Users/toan/a.rs nghĩa là gì", "/", "/ a", "usage", "//", "/a,b"] {
            assert_eq!(split(not), None, "{not}");
        }
    }

    #[test]
    fn a_typo_finds_its_command() {
        let all = || OWN.iter().flat_map(|c| c.names.iter().copied());
        assert_eq!(nearest("usgae", all()), Some("usage"));
        assert_eq!(nearest("contxt", all()), Some("context"));
        assert_eq!(nearest("xyzzyq", all()), None);
        assert_eq!((apart("", "ab"), apart("ab", "ba"), apart("abc", "abc")), (2, 1, 0));
    }

    #[test]
    fn every_name_leads_to_one_place() {
        let mut all: Vec<_> = OWN.iter().flat_map(|c| c.names.iter()).chain(TERMINAL_ONLY).collect();
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), count);
        assert!(OWN.iter().all(|c| !blurb(c.names[0]).is_empty()));
    }
}
