//! Bảng kể về chính cuộc chat, mở ngay trên ô gõ: hạn mức, ngữ cảnh, phiên, máy chủ MCP, các lệnh.
//! Đây là thứ `/usage`, `/context`, `/status`, `/mcp`, `/help` mở ra, thay cho các màn hình trong terminal.

use super::commands::{OWN, blurb};
use super::*;
use crate::launcher::since;
use crate::layout::Tint;
use crate::ui::molecules::*;
use crate::ui::tokens;
use crate::ui::tokens::px;
use x_agents_core::chat::{Limit, Server, Spent, Subject};
use x_agents_core::status;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Page {
    Usage,
    Context,
    Session,
    Mcp,
    Commands,
}

impl Page {
    const ALL: [Self; 5] = [Self::Usage, Self::Context, Self::Session, Self::Mcp, Self::Commands];

    fn name(self) -> &'static str {
        match self {
            Self::Usage => t!("Usage"),
            Self::Context => t!("Context"),
            Self::Session => t!("Session"),
            Self::Mcp => "MCP",
            Self::Commands => t!("Commands"),
        }
    }

    fn subject(self) -> Option<Subject> {
        match self {
            Self::Usage => Some(Subject::Usage),
            Self::Context => Some(Subject::Context),
            Self::Mcp => Some(Subject::Mcp),
            Self::Session | Self::Commands => None,
        }
    }
}

/// Mỗi phần của ngữ cảnh một màu, theo tên phần chứ không theo thứ tự: lần sau mở ra vẫn màu ấy.
fn ink(id: &str, at: usize) -> Hsla {
    use Tint::*;
    tokens::tint(match id {
        "messages" => Blue,
        "system_prompt" => Purple,
        "system_tools" => Teal,
        "mcp_tools" => Orange,
        "memory_files" => Green,
        "skills" => Yellow,
        "custom_agents" => Pink,
        _ => [Red, Gray, Teal, Orange, Pink][at % 5],
    })
}

/// Tên Claude đặt là tiếng Anh; phần nào quen thì gọi bằng tiếng của app.
fn named(id: &str, name: &str) -> String {
    match id {
        "messages" => t!("Messages").into(),
        "system_prompt" => t!("System prompt").into(),
        "system_tools" => t!("Built-in tools").into(),
        "mcp_tools" => t!("MCP tools").into(),
        "memory_files" => t!("Instruction files").into(),
        "skills" => t!("Skills").into(),
        "custom_agents" => t!("Agents").into(),
        _ => name.into(),
    }
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or(String::new(), |c| c.to_uppercase().chain(letters).collect())
}

fn waiting(text: &'static str) -> Div {
    div()
        .py_4()
        .flex()
        .items_center()
        .gap_2()
        .child(state_mark(x_agents_core::status::State::Running, false))
        .child(note(text))
}

impl ChatPane {
    pub(super) fn open_page(&mut self, page: Page, cx: &mut Context<Self>) {
        (self.page, self.popup, self.notice) = (Some(page), None, None);
        self.ask_page(cx);
        cx.notify();
    }

    /// Hỏi agent số mới cho trang đang mở.
    pub(super) fn ask_page(&mut self, cx: &mut Context<Self>) {
        let Some(subject) = self.page.and_then(Page::subject) else { return };
        let (client, term) = (self.client.clone(), self.id);
        self.copy.looks.trouble.remove(&subject);
        cx.spawn(async move |this, cx| {
            let reply = ask(&client, Request::Chat { term, act: Act::Look(subject) }).await;
            let Err(why) = reply else { return };
            // Máy kia còn bản cũ thì không hiểu câu hỏi này.
            let old = crate::root::chat::is_old(term, &client);
            let why = if old { t!("Update X Agents on that machine to see this.").into() } else { why };
            let _ = this.update(cx, |this, cx| {
                this.copy.looks.trouble.insert(subject, why);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_page(&self, cx: &mut Context<Self>) -> Option<Div> {
        let page = self.page?;
        let tabs = Page::ALL.map(|p| {
            chip(("trang", p as usize), p.name(), p == page)
                .on_click(cx.listener(move |this, _, _, cx| this.open_page(p, cx)))
        });
        let body = match page {
            Page::Usage => self.usage_page(),
            Page::Context => self.context_page(cx),
            Page::Session => self.session_page(cx),
            Page::Mcp => self.mcp_page(cx),
            Page::Commands => self.commands_page(cx),
        };
        let trouble = page.subject().and_then(|s| self.copy.looks.trouble.get(&s));
        Some(
            div()
                .rounded(tokens::radius_large())
                .border_1()
                .border_color(tokens::line())
                .bg(tokens::panel())
                .shadow_lg()
                .child(
                    div()
                        .px_3()
                        .py_1p5()
                        .flex()
                        .items_center()
                        .gap_1()
                        .border_b_1()
                        .border_color(tokens::soft_line())
                        .child(div().flex_1().min_w_0().flex().flex_wrap().gap_1().text_xs().children(tabs))
                        .when(page.subject().is_some(), |d| {
                            d.child(icon_button("hoi-lai", icon::RELOAD, t!("Refresh")).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.ask_page(cx);
                                    cx.notify();
                                }),
                            ))
                        })
                        .child(icon_button("dong-trang", icon::CLOSE, t!("Close (Esc)")).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.page = None;
                                window.focus(&this.focus(cx), cx);
                                cx.notify();
                            }),
                        )),
                )
                .child(
                    div()
                        .id(("than-trang", page as usize))
                        .p_3()
                        .max_h(px(440.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .children(
                            trouble.map(|why| note(why.clone()).text_xs().text_color(tokens::calling())),
                        )
                        .child(body),
                ),
        )
    }

    fn failed(&self, subject: Subject) -> bool {
        self.copy.looks.trouble.contains_key(&subject)
    }

    fn who(&self) -> Div {
        let info = &self.copy.info;
        let own = info.command.split_whitespace().last().unwrap_or_default();
        let own = own.rsplit(['/', '\\']).next().unwrap_or_default().trim_end_matches(".exe").to_owned();
        let name = if own.is_empty() { info.kind.label().to_owned() } else { own };
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(agent_mark(info.kind, 14.))
            .child(strong(name).min_w_0().truncate())
    }

    fn usage_page(&self) -> Div {
        let Some(spent) = &self.copy.looks.spent else {
            let quiet = self.failed(Subject::Usage);
            return if quiet { div() } else { waiting(t!("Asking the agent for the figures…")) };
        };
        let now = status::now();
        let limits = spent.limits.iter().map(|Limit { of, window }| {
            let mut span = crate::root::quota::span(window, now);
            if !of.is_empty() {
                span.name = format!("{} · {of}", span.name).into();
            }
            quota_line(&span)
        });
        let some = !spent.limits.is_empty();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                self.who()
                    .when(!spent.plan.is_empty(), |d| d.child(pill(capital(&spent.plan), tokens::dim())))
                    .child(div().flex_1())
                    .child(note(since(spent.at)).text_xs()),
            )
            .children(limits)
            .when(!some, |d| {
                d.child(
                    note(t!("This sign-in reports no plan limits, so it is likely billed per use."))
                        .text_xs(),
                )
            })
            .children(self.spending(spent))
    }

    fn spending(&self, spent: &Spent) -> Option<Div> {
        let tokens_of = |m: &x_agents_core::chat::Used| m.sent + m.written + m.read + m.kept;
        let all: u64 = spent.models.iter().map(tokens_of).sum();
        let changed = spent.added + spent.removed > 0;
        if all == 0 && spent.cost <= 0. && !changed {
            return None;
        }
        let lines = div()
            .flex()
            .gap_1p5()
            .child(div().text_color(tokens::good()).child(format!("+{}", spent.added)))
            .child(div().text_color(tokens::danger()).child(format!("−{}", spent.removed)));
        let cell = |text: String| div().flex_none().w(px(62.)).flex().justify_end().child(text);
        let row = |name: String, cells: [String; 5]| {
            div()
                .flex()
                .gap_2()
                .text_xs()
                .child(div().flex_1().min_w_0().truncate().child(name))
                .children(cells.map(cell))
        };
        let head = [t!("sent"), t!("written"), t!("cache read"), t!("cached"), t!("cost")].map(str::to_owned);
        let rows = spent.models.iter().map(|m| {
            let short = talk::short;
            let cells =
                [short(m.sent), short(m.written), short(m.read), short(m.kept), format!("${:.2}", m.cost)];
            row(m.model.clone(), cells)
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(group_name(t!("Since this chat was last opened")))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(stat(format!("${:.2}", spent.cost), t!("at API prices")))
                        .child(stat(talk::length(spent.busy / 1000), t!("of work")))
                        .child(stat(talk::short(all), t!("tokens")))
                        .when(changed, |d| d.child(stat(lines, t!("lines changed")))),
                )
                .when(!spent.models.is_empty(), |d| {
                    d.child(row(t!("Model").to_owned(), head).text_color(tokens::dim())).children(rows)
                }),
        )
    }

    fn context_page(&self, cx: &mut Context<Self>) -> Div {
        let (used, all) = self.copy.info.context;
        // Codex và Cursor chỉ nói tổng số.
        let plain = x_agents_core::chat::Filled { used, all, ..Default::default() };
        let filled = match &self.copy.looks.filled {
            Some(filled) => filled,
            None if all > 0 && (used > 0 || self.copy.info.kind != x_agents_core::agents::Kind::Claude) => {
                &plain
            }
            None if self.failed(Subject::Context) => return div(),
            None if self.copy.info.kind == x_agents_core::agents::Kind::Claude => {
                return waiting(t!("Asking the agent for the figures…"));
            }
            None => return div().child(note(t!("Known after the first message."))),
        };
        let whole = filled.all.max(1) as f32;
        let part = |n: u64| n as f32 / whole;
        let parts: Vec<_> =
            filled.parts.iter().enumerate().map(|(i, s)| (part(s.tokens), ink(&s.id, i))).collect();
        let bar = match parts.is_empty() {
            true => vec![(part(filled.used), tokens::tint(Tint::Blue))],
            false => parts,
        };
        let folds = (filled.folds > 0 && filled.folds < filled.all).then(|| part(filled.folds));
        let left = filled.folds.min(filled.all).saturating_sub(filled.used);
        let busy = self.busy();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .child(strong(format!("{:.0}%", part(filled.used) * 100.)).text_lg())
                    .child(note(t!("{} of {} tokens", talk::short(filled.used), talk::short(filled.all))))
                    .child(div().flex_1())
                    .child(button_if(!busy, "tom-tat", t!("Summarize now"), None).text_xs().on_click(
                        cx.listener(|this, _, _, cx| {
                            this.page = None;
                            this.act(Act::Send { text: "/compact".into(), images: Vec::new() }, cx);
                            cx.notify();
                        }),
                    )),
            )
            .child(stacked_bar(bar, folds))
            .when(folds.is_some(), |d| {
                d.child(
                    note(t!(
                        "The line marks where the agent summarizes by itself, {} tokens from now.",
                        talk::short(left)
                    ))
                    .text_xs(),
                )
            })
            .child(div().flex().flex_col().gap_1().children(filled.parts.iter().enumerate().map(|(i, s)| {
                share_row(ink(&s.id, i), named(&s.id, &s.name), talk::short(s.tokens), part(s.tokens))
            })))
    }

    fn session_page(&self, cx: &mut Context<Self>) -> Div {
        let info = &self.copy.info;
        let own = t!("Default").to_owned();
        let model = self.model_name();
        let copied = |id: &'static str, text: String| {
            let whole = text.clone();
            div().flex().items_center().gap_1().child(div().min_w_0().truncate().child(text)).child(
                icon_button(id, icon::COPY, t!("Copy")).on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(whole.clone()));
                }),
            )
        };
        let place = x_agents_core::scope::plain(&self.place).display().to_string();
        let turns = self.copy.items.iter().filter(|i| matches!(i.part, Part::User { .. })).count();
        let turns = if self.copy.more { format!("{turns}+") } else { turns.to_string() };
        let swap = crate::root::chat::can_swap(info.kind);
        div()
            .flex()
            .flex_col()
            .child(self.who().pb_2())
            .when(!info.title.is_empty(), |d| {
                d.child(fact_row(t!("Name"), div().truncate().child(info.title.clone())))
            })
            .child(fact_row(t!("Model"), model))
            .child(fact_row(t!("Thinking level"), info.effort.as_deref().map_or(own, composer::effort_name)))
            .child(fact_row(t!("Permissions"), composer::mode_name(info.mode)))
            .child(fact_row(t!("Messages sent"), turns))
            .child(fact_row(t!("Folder"), copied("chep-noi", place)))
            .children(info.session.clone().map(|s| fact_row(t!("Session"), copied("chep-phien", s))))
            .when(swap, |d| {
                d.child(
                    div().pt_2().flex().child(
                        button("tiep-terminal", t!("Continue in terminal"), None)
                            .text_xs()
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::ToTerminal))),
                    ),
                )
            })
    }

    fn mcp_page(&self, cx: &mut Context<Self>) -> Div {
        let Some(servers) = &self.copy.looks.servers else {
            return if self.failed(Subject::Mcp) {
                div()
            } else {
                waiting(t!("Asking the agent for its servers…"))
            };
        };
        let row = |s: &Server| {
            let (tint, state) = match s.state.as_str() {
                "connected" => (tokens::good(), t!("works")),
                "needs-auth" => (tokens::calling(), t!("needs sign-in")),
                "failed" => (tokens::danger(), t!("failed")),
                "pending" => (tokens::busy(), t!("connecting")),
                _ => (tokens::dim(), t!("off")),
            };
            div()
                .min_h(px(28.))
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .child(dot(tint))
                .child(div().flex_none().child(s.name.clone()))
                .child(note(s.why.clone()).flex_1().min_w_0().truncate())
                .when(s.tools > 0, |d| d.child(note(t!("{} tools", s.tools)).flex_none()))
                .child(div().flex_none().text_color(tint).child(state))
        };
        let line = self.command_line(Some("/mcp"));
        div()
            .flex()
            .flex_col()
            .gap_2()
            .when(servers.is_empty(), |d| d.child(note(t!("No MCP servers in this chat."))))
            .child(div().children(servers.iter().map(row)))
            .child(
                div().flex().child(
                    button("sua-mcp", t!("Manage in terminal"), None).text_xs().on_click(
                        cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::OpenAgent(line.clone()))),
                    ),
                ),
            )
    }

    fn commands_page(&self, cx: &mut Context<Self>) -> Div {
        let agent: Vec<_> = self.agent_commands().collect();
        let row = |at: usize, name: String, hint: String, about: String, cx: &mut Context<Self>| {
            let typed = format!("/{name} ");
            div()
                .id(("lenh", at))
                .px_2()
                .mx(px(-8.))
                .py_0p5()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .rounded(tokens::radius_small())
                .cursor_pointer()
                .hover(|s| s.bg(tokens::hover()))
                .child(div().flex_none().child(format!("/{name}")))
                .when(!hint.is_empty(), |d| {
                    d.child(
                        div().flex_none().max_w(px(150.)).truncate().text_color(tokens::ring()).child(hint),
                    )
                })
                .child(note(about).flex_1().min_w_0().truncate())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.page = None;
                    this.area.update(cx, |a, cx| a.set(&typed, cx));
                    window.focus(&this.focus(cx), cx);
                    cx.notify();
                }))
        };
        let own: Vec<_> = OWN
            .iter()
            .enumerate()
            .map(|(i, c)| row(i, c.names[0].into(), c.hint.into(), blurb(c.names[0]).into(), cx))
            .collect();
        let rest: Vec<_> = agent
            .into_iter()
            .enumerate()
            .map(|(i, c)| row(i + OWN.len(), c.name.clone(), c.hint.clone(), c.about.clone(), cx))
            .collect();
        div().child(group_name("X Agents").pb_1()).children(own).when(!rest.is_empty(), |d| {
            d.child(group_name(self.copy.info.kind.label()).pt_3().pb_1()).children(rest)
        })
    }
}
