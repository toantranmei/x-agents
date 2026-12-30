//! Dưới tin nhắn: việc đang làm, danh sách bước, câu hỏi, ô gõ và các lựa chọn. Cùng thanh nhỏ ở đầu ô.

use super::*;
use crate::ui::molecules::*;
use crate::ui::tokens;
use crate::ui::tokens::px;
use x_agents_core::chat::{Mode, Progress};
use x_agents_core::scope::plain;
use x_agents_core::status::{self, State};
use x_agents_lang::t;

fn modes() -> Vec<(Mode, &'static str, &'static str)> {
    vec![
        (Mode::Own, t!("System"), t!("Use the settings you gave the agent")),
        (Mode::Ask, t!("Ask first"), t!("Ask before every edit and command")),
        (
            Mode::Edits,
            t!("Edit automatically"),
            t!("Edit project files without asking, still ask for commands"),
        ),
        (Mode::Plan, t!("Plan"), t!("Only read and propose, touch nothing yet")),
        (Mode::Auto, t!("Auto-review"), t!("Another AI reviews for you")),
        (Mode::Full, t!("Full access"), t!("Ask nothing, not even for delete commands")),
    ]
}

pub(super) fn mode_name(mode: Mode) -> &'static str {
    modes().iter().find(|m| m.0 == mode).map_or("", |m| m.1)
}

pub(super) fn effort_name(level: &str) -> String {
    match level {
        "none" => t!("None"),
        "minimal" => t!("Very low"),
        "low" => t!("Low"),
        "medium" => t!("Medium"),
        "high" => t!("High"),
        "xhigh" | "extra-high" => t!("Very high"),
        "max" => t!("Maximum"),
        other => other,
    }
    .to_owned()
}

/// Một dòng trong bảng nhỏ: tên, giải thích, đang chọn.
type Line = (String, String, bool);

impl ChatPane {
    /// Cursor không có AI nào duyệt thay.
    fn modes(&self) -> impl Iterator<Item = (Mode, &'static str, &'static str)> + use<> {
        let cursor = self.copy.info.kind == x_agents_core::agents::Kind::Cursor;
        modes().into_iter().filter(move |m| !cursor || m.0 != Mode::Auto)
    }

    // ── Bảng nhỏ ──

    pub(super) fn find_popup(&mut self, text: &str, cx: &mut Context<Self>) {
        let head = self.area.read(cx).head();
        let before = &text[..head.min(text.len())];
        if before.starts_with('/') && !before.contains(char::is_whitespace) {
            self.popup = Some(Popup::Commands { index: 0 });
            return;
        }
        let word = before
            .rfind(char::is_whitespace)
            .map_or(0, |i| i + before[i..].chars().next().map_or(1, char::len_utf8));
        if let Some(query) = before[word..].strip_prefix('@') {
            let kept = match self.popup.take() {
                Some(Popup::Files { from, found, .. }) if from == word => found,
                _ => Vec::new(),
            };
            self.popup = Some(Popup::Files { from: word, found: kept, index: 0 });
            let (client, place, query) = (self.client.clone(), self.place.clone(), query.to_owned());
            // Gõ chữ mới thì lần hỏi cũ bị bỏ.
            self.finding = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(60)).await;
                let Ok(Reply::Files { files }) = ask(&client, Request::FileFind { place, query }).await
                else {
                    return;
                };
                let _ = this.update(cx, |this, cx| {
                    if let Some(Popup::Files { found, index, .. }) = &mut this.popup {
                        (*found, *index) = (files, 0);
                        cx.notify();
                    }
                });
            }));
            return;
        }
        // Bảng do lệnh như `/model` mở ra thì còn đó khi ô gõ vừa được xoá trống.
        if self.is_listing() || !text.is_empty() {
            self.popup = None;
        }
    }

    fn commands(&self, cx: &App) -> Vec<commands::Offer> {
        self.offers(self.area.read(cx).text().trim_start_matches('/'))
    }

    pub(super) fn open_popup(&mut self, popup: Popup, cx: &mut Context<Self>) {
        self.popup = Some(popup);
        self.choice = 0;
        // Đứng sẵn ở lựa chọn đang dùng.
        self.choice = self.popup_lines(cx).0.iter().position(|l| l.2).unwrap_or(0);
        cx.notify();
    }

    fn popup_lines(&self, cx: &App) -> (Vec<Line>, usize) {
        let info = &self.copy.info;
        let chosen = |on: &Option<String>, id: &str| on.as_deref() == Some(id);
        match &self.popup {
            None => (Vec::new(), 0),
            Some(Popup::Commands { index }) => {
                let line = |o: commands::Offer| {
                    (format!("/{} {}", o.name, o.hint).trim_end().into(), o.about, false)
                };
                let all = self.commands(cx).into_iter().map(line);
                (all.collect(), *index)
            }
            Some(Popup::Files { found, index, .. }) => {
                let line = |p: &PathBuf| {
                    let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    let dir = p.parent().map(|d| plain(d).display().to_string()).unwrap_or_default();
                    (name, dir, false)
                };
                (found.iter().map(line).collect(), *index)
            }
            Some(Popup::Model) => {
                let own =
                    (t!("Default").to_owned(), t!("Agent's own setting").to_owned(), info.model.is_none());
                let all = self.models().into_iter().filter(|(id, ..)| id != "default");
                let all = all.map(|(id, name, about, _)| (name, about, chosen(&info.model, &id)));
                (std::iter::once(own).chain(all).collect(), self.choice)
            }
            Some(Popup::Effort) => {
                let own = (t!("Default").to_owned(), String::new(), info.effort.is_none());
                let all = self
                    .efforts()
                    .into_iter()
                    .map(|e| (effort_name(&e), String::new(), chosen(&info.effort, &e)));
                (std::iter::once(own).chain(all).collect(), self.choice)
            }
            Some(Popup::Mode) => {
                let all = self.modes().map(|(m, name, about)| (name.into(), about.into(), m == info.mode));
                (all.collect(), self.choice)
            }
            Some(Popup::Back) => (
                self.backs().into_iter().map(|(_, text)| (text, String::new(), false)).collect(),
                self.choice,
            ),
        }
    }

    /// Mã, tên, giải thích, các mức suy nghĩ.
    pub(super) fn models(&self) -> Vec<(String, String, String, Vec<String>)> {
        let own = &self.copy.menu.models;
        if own.is_empty() {
            let known = self.copy.info.kind.models().into_iter();
            return known.map(|m| (m.id, m.label, String::new(), m.efforts)).collect();
        }
        own.iter().map(|m| (m.id.clone(), m.label.clone(), m.about.clone(), m.efforts.clone())).collect()
    }

    pub(super) fn efforts(&self) -> Vec<String> {
        let models = self.models();
        let now = self.copy.info.model.as_deref().unwrap_or("default");
        let found = models.iter().find(|m| m.0 == now).or(models.first());
        found.map(|m| m.3.clone()).unwrap_or_default()
    }

    pub(super) fn popup_step(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.popup_lines(cx).0.len();
        match &mut self.popup {
            Some(Popup::Commands { index } | Popup::Files { index, .. }) => {
                *index = crate::root::turn(*index, count, by);
            }
            Some(_) => self.choice = crate::root::turn(self.choice, count, by),
            None => return,
        }
        cx.notify();
    }

    /// Bảng đi theo chữ đang gõ.
    fn is_listing(&self) -> bool {
        matches!(self.popup, Some(Popup::Commands { .. } | Popup::Files { .. }))
    }

    pub(super) fn is_choosing(&self) -> bool {
        self.popup.is_some()
    }

    /// Enter khi có bảng đang mở. `false`: chữ trong ô gõ đã đủ, cứ gửi.
    pub(super) fn popup_choose(&mut self, cx: &mut Context<Self>) -> bool {
        let (lines, index) = self.popup_lines(cx);
        if !self.is_choosing() || lines.is_empty() {
            return false;
        }
        if matches!(self.popup, Some(Popup::Commands { .. })) {
            let typed = self.area.read(cx).text().trim().trim_start_matches('/').to_owned();
            let all = self.commands(cx);
            // Đã gõ đủ tên thì là lệnh đó, dù dòng đang sáng là dòng khác.
            let Some(at) = all.iter().position(|o| o.name == typed).or((index < all.len()).then_some(index))
            else {
                return false;
            };
            // Lệnh phải kèm nội dung thì điền sẵn rồi đợi gõ tiếp.
            let more = all[at].hint.starts_with('<');
            self.popup_pick(at, cx);
            return more;
        }
        self.popup_pick(index, cx);
        true
    }

    pub(super) fn use_model(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        let models = self.models();
        let model = id.as_ref().and_then(|id| models.iter().find(|m| m.0 == *id));
        // Mức cũ mà model mới không có thì về mặc định.
        let keep = |e: &String| model.is_none_or(|m| m.3.contains(e));
        if self.copy.info.effort.as_ref().is_some_and(|e| !keep(e)) {
            self.act(Act::SetEffort(None), cx);
        }
        self.act(Act::SetModel(id), cx);
    }

    fn popup_pick(&mut self, index: usize, cx: &mut Context<Self>) {
        match self.popup.take() {
            Some(Popup::Commands { .. }) => {
                if let Some(offer) = self.commands(cx).into_iter().nth(index) {
                    self.area.update(cx, |a, cx| a.set(&format!("/{} ", offer.name), cx));
                }
            }
            Some(Popup::Files { from, found, .. }) => {
                if let Some(path) = found.get(index) {
                    let path = plain(path).display().to_string();
                    self.area.update(cx, |a, cx| a.replace(from..a.head(), &format!("@{path} "), cx));
                }
            }
            Some(Popup::Model) => {
                let all: Vec<_> = self.models().into_iter().filter(|m| m.0 != "default").collect();
                let id = index.checked_sub(1).and_then(|i| all.get(i)).map(|m| m.0.clone());
                self.use_model(id, cx);
            }
            Some(Popup::Effort) => {
                let level = index.checked_sub(1).and_then(|i| self.efforts().into_iter().nth(i));
                self.act(Act::SetEffort(level), cx);
            }
            Some(Popup::Mode) => {
                if let Some((mode, ..)) = self.modes().nth(index) {
                    self.act(Act::SetMode(mode), cx);
                }
            }
            Some(Popup::Back) => {
                let back = self.backs().get(index).and_then(|(id, _)| self.can_rewind(*id));
                if let Some(back) = back {
                    cx.emit(ChatEvent::Back { at: None, back });
                }
            }
            None => {}
        }
        cx.notify();
    }

    fn render_popup(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let popup = self.popup.as_ref()?;
        let (lines, index) = self.popup_lines(cx);
        if lines.is_empty() {
            let text = match popup {
                Popup::Commands { .. } if self.copy.menu.commands.is_empty() => {
                    t!("Asking the agent for its commands…")
                }
                _ => return None,
            };
            return Some(
                sheet("bang-nho", px(320.))
                    .bottom_full()
                    .mb_2()
                    .left_0()
                    .p_3()
                    .child(note(text))
                    .into_any_element(),
            );
        }
        let wide = matches!(popup, Popup::Commands { .. } | Popup::Files { .. } | Popup::Back);
        let count = lines.len();
        // Chỉ vẽ quanh dòng đang sáng: Claude có cả trăm lệnh.
        let from = if wide { index.saturating_sub(6).min(count.saturating_sub(9)) } else { 0 };
        let most = if wide { 9 } else { count };
        let rows = lines.into_iter().enumerate().skip(from).take(most).map(|(i, (name, about, on))| {
            div()
                .id(("muc-nho", i))
                .px_2p5()
                .py_1()
                .flex()
                .items_center()
                .gap_3()
                .rounded(tokens::radius())
                .cursor_pointer()
                .map(|d| if i == index { d.bg(tokens::chosen()) } else { d.hover(|s| s.bg(tokens::hover())) })
                .map(|d| {
                    if wide {
                        d.child(
                            div()
                                .flex_none()
                                .max_w(relative(if about.is_empty() { 1. } else { 0.5 }))
                                .truncate()
                                .child(name),
                        )
                        .child(note(about).flex_1().min_w_0().truncate().text_xs())
                    } else {
                        d.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(name)
                                .when(!about.is_empty(), |d| d.child(note(about).text_xs())),
                        )
                    }
                })
                .when(on, |d| d.child(glyph(icon::CHECK, tokens::accent())))
                .on_click(cx.listener(move |this, _, window, cx| {
                    window.focus(&this.focus(cx), cx);
                    match &mut this.popup {
                        Some(Popup::Commands { index }) => {
                            *index = i;
                            this.submit(cx);
                        }
                        _ => this.popup_pick(i, cx),
                    }
                }))
        });
        let more = count.saturating_sub(from + most);
        let list =
            div().id("ds-nho").p_1().max_h(px(380.)).overflow_y_scroll().children(rows).when(more > 0, |d| {
                d.child(note(t!("{more} more, keep typing to filter")).px_2p5().py_1().text_xs())
            });
        let sheet = sheet("bang-nho", px(if wide { 520. } else { 330. }))
            .max_w_full()
            .bottom_full()
            .mb_2()
            .left_0()
            .child(list);
        Some(
            sheet
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.popup = None;
                    cx.notify();
                }))
                .into_any_element(),
        )
    }

    // ── Các dải ──

    /// Cạnh nút gửi: ngữ cảnh đã đầy tới đâu, và những việc ít dùng hơn.
    fn render_gauge(&self, cx: &mut Context<Self>) -> Div {
        let info = &self.copy.info;
        let (used, all) = info.context;
        let mut hint = t!("Context: {} of {} tokens used", talk::short(used), talk::short(all));
        if info.cost >= 0.005 {
            hint += &format!(" · ${:.2}", info.cost);
        }
        let hint: SharedString = hint.into();
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            .when(used > 0 && all > 0, |d| {
                let part = (used as f32 / all as f32).clamp(0., 1.);
                d.child(
                    div()
                        .id("ngu-canh")
                        .flex_none()
                        .size(px(26.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .cursor_pointer()
                        .hover(|s| s.bg(tokens::hover()))
                        .child(context_ring(part))
                        .on_click(cx.listener(|this, _, _, cx| match this.page {
                            Some(about::Page::Context) => {
                                this.page = None;
                                cx.notify();
                            }
                            _ => this.open_page(about::Page::Context, cx),
                        }))
                        .tooltip(move |_, cx| cx.new(|_| Hint(hint.clone())).into()),
                )
            })
            .child(icon_button("them-viec", icon::MORE, t!("More")).on_click(
                cx.listener(|_, e: &ClickEvent, _, cx| cx.emit(ChatEvent::More { at: e.position() })),
            ))
    }

    /// Model đang dùng thật, gọi như trong bảng chọn. Chưa chọn thì là model agent báo.
    pub(super) fn model_name(&self) -> String {
        let (info, all) = (&self.copy.info, self.models());
        let named = |id: &str| all.iter().find(|m| m.0 == id).map(|m| m.1.clone());
        match &info.model {
            Some(id) => named(id).unwrap_or_else(|| talk::model(id)),
            None if info.using.is_empty() => t!("Default model").to_owned(),
            None => named(&info.using).unwrap_or_else(|| talk::model(&info.using)),
        }
    }

    fn render_doing(&self, cx: &mut Context<Self>) -> Option<Div> {
        let info = &self.copy.info;
        if !self.busy() && info.shells > 0 {
            return Some(
                note(t!("Running your command"))
                    .px_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .child(div().flex_1())
                    .child(t!("Esc to stop")),
            );
        }
        if !self.busy() {
            let names = info.children.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(" · ");
            return (!names.is_empty()).then(|| {
                note(t!("Still running in the background: {names}"))
                    .px_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
            });
        }
        if info.phase == Phase::Waiting {
            return None;
        }
        let doing = match info.phase {
            Phase::Starting if !info.live => t!("Starting the agent").to_owned(),
            _ if info.doing.is_empty() => t!("Working").to_owned(),
            _ => info.doing.clone(),
        };
        let secs = status::now().saturating_sub(info.since);
        let stopping = info.phase == Phase::Stopping;
        let inside = info.children.len();
        Some(
            div()
                .px_1()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .child(state_mark(State::Running, false))
                .child(note(doing).min_w_0().truncate())
                .when(inside > 0, |d| d.child(note(t!("· {inside} tasks in parallel")).flex_none()))
                .when(secs >= 3, |d| d.child(note(talk::length(secs)).flex_none()))
                .child(div().flex_1())
                .child(if stopping {
                    chip("tat-han", t!("Not stopping? Force quit"), false)
                        .flex_none()
                        .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
                        .into_any_element()
                } else {
                    note(t!("Esc to stop")).flex_none().into_any_element()
                }),
        )
    }

    fn render_notice(&self, cx: &mut Context<Self>) -> Option<Div> {
        let notice = self.notice.as_ref()?;
        let open = notice.open.clone().map(|line| {
            button("mo-lenh", t!("Open in terminal"), None).flex_none().text_xs().on_click(cx.listener(
                move |this, _, _, cx| {
                    this.notice = None;
                    cx.emit(ChatEvent::OpenAgent(line.clone()));
                    cx.notify();
                },
            ))
        });
        Some(
            div()
                .px_3()
                .py_1p5()
                .flex()
                .items_center()
                .gap_3()
                .text_xs()
                .rounded(tokens::radius())
                .border_1()
                .border_color(tokens::line())
                .bg(tokens::hover())
                .child(div().flex_1().min_w_0().child(notice.text.clone()))
                .children(open),
        )
    }

    fn render_steps(&self, cx: &mut Context<Self>) -> Option<Div> {
        let all = &self.copy.info.todo;
        let done = all.iter().filter(|s| s.state == Progress::Done).count();
        // Xong hết và agent đã nghỉ thì không còn gì để theo dõi.
        if all.is_empty() || (done == all.len() && !self.busy()) {
            return None;
        }
        let now = all
            .iter()
            .find(|s| s.state == Progress::Doing)
            .or(all.iter().find(|s| s.state == Progress::Todo));
        let open = self.steps_open;
        Some(
            div()
                .px_3()
                .py_1p5()
                .rounded(tokens::radius())
                .border_1()
                .border_color(tokens::line())
                .bg(tokens::hover())
                .child(
                    div()
                        .id("cac-buoc")
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .child(
                            glyph(if open { icon::DOWN } else { icon::CHEVRON }, tokens::ring())
                                .size(px(11.)),
                        )
                        .child(note(t!("{done}/{} steps", all.len())).flex_none())
                        .when(!open, |d| {
                            d.children(now.map(|s| div().min_w_0().truncate().child(s.text.clone())))
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.steps_open = !this.steps_open;
                            cx.notify();
                        })),
                )
                .when(open, |d| {
                    let list =
                        div().id("ds-buoc").pt_1p5().max_h(px(220.)).overflow_y_scroll().flex().flex_col();
                    d.child(list.gap_1().children(all.iter().map(step_line)))
                }),
        )
    }

    fn picker(
        &self,
        id: &'static str,
        label: String,
        popup: fn() -> Popup,
        loud: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        chip(id, label, false).flex_none().text_xs().when(loud, |d| d.text_color(tokens::calling())).on_click(
            cx.listener(move |this, _, window, cx| {
                // Con trỏ ở lại ô gõ, để gõ tiếp hay bấm Esc đều được ngay.
                window.focus(&this.focus(cx), cx);
                match &this.popup {
                    Some(now) if std::mem::discriminant(now) == std::mem::discriminant(&popup()) => {
                        this.popup = None;
                    }
                    _ => this.open_popup(popup(), cx),
                }
                cx.notify();
            }),
        )
    }

    pub(super) fn render_dock(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let info = &self.copy.info;
        let text = !self.area.read(cx).text().trim().is_empty() || !self.attached.is_empty();
        let mode = modes().iter().find(|m| m.0 == info.mode).map_or("", |m| m.1);
        let model = self.model_name();
        let effort = info.effort.as_deref().map_or(t!("Thinking: default").to_owned(), |e| {
            t!("Thinking: {}", effort_name(e).to_lowercase())
        });
        let command = self.is_command(cx);
        let words = self.words_mean().filter(|_| !command);
        let send = match words {
            Some(meaning) => button_if(text, "gui", meaning, None)
                .h(px(26.))
                .text_xs()
                .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
            None if (self.busy() || info.shells > 0) && !text => round("dung", icon::STOP, true)
                .tooltip(|_, cx| cx.new(|_| Hint(t!("Stop (Esc)").into())).into())
                .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
            None => round("gui", icon::SEND, text).on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
        };
        let attached = self.attached.iter().enumerate().map(|(i, a)| {
            div()
                .relative()
                .child(img(a.image.clone()).h(px(56.)).max_w(px(120.)).rounded(tokens::radius()))
                .child(
                    quiet_icon_button(format!("bo-anh-{i}"), icon::CLOSE)
                        .absolute()
                        .top(px(2.))
                        .right(px(2.))
                        .size(px(18.))
                        .bg(tokens::panel())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.attached.remove(i);
                            cx.notify();
                        })),
                )
        });
        let has_efforts = !self.efforts().is_empty();
        let frame = composer_frame(self.area.read(cx).focus.is_focused(window))
            .when(command, |d| {
                let about = t!("Runs like in a terminal, in this folder. The agent sees the \
                     result with your next message.");
                d.border_color(tokens::accent()).child(note(about).px_3().pt_2().text_xs())
            })
            .when(!self.attached.is_empty(), |d| {
                d.child(
                    div().px_3().pt_2p5().flex().flex_wrap().gap_2().children(attached.collect::<Vec<_>>()),
                )
            })
            .child(
                div()
                    .px_3()
                    .pt_2p5()
                    .pb_1()
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .when(self.is_choosing(), |d| d.key_context("ChatPopup"))
                    .on_action(cx.listener(|this, _: &crate::root::MenuUp, _, cx| this.popup_step(-1, cx)))
                    .on_action(cx.listener(|this, _: &crate::root::MenuDown, _, cx| this.popup_step(1, cx)))
                    // Tab chỉ điền nốt, không chạy.
                    .on_action(cx.listener(|this, _: &crate::root::NextField, _, cx| {
                        let (lines, index) = this.popup_lines(cx);
                        if index < lines.len() {
                            this.popup_pick(index, cx);
                        }
                    }))
                    .child(self.area.clone()),
            )
            .child(
                div()
                    .px_2()
                    .pb_2()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1()
                            .child(self.picker(
                                "quyen",
                                mode.into(),
                                || Popup::Mode,
                                info.mode == Mode::Full,
                                cx,
                            ))
                            .child(self.picker("model", model, || Popup::Model, false, cx))
                            .when(has_efforts, |d| {
                                d.child(self.picker("nghi", effort, || Popup::Effort, false, cx))
                            }),
                    )
                    .child(self.render_gauge(cx))
                    .child(send),
            );
        div().flex_none().w_full().flex().justify_center().child(
            talk_column()
                .pb_3()
                .flex()
                .flex_col()
                .gap_2()
                .children(self.render_page(cx))
                .children(self.render_notice(cx))
                .children(self.render_steps(cx))
                .children(self.render_doing(cx))
                .children(self.render_ask(cx))
                .child(div().relative().children(self.render_popup(cx)).child(frame)),
        )
    }
}

fn round(id: &'static str, sign: &'static str, on: bool) -> Stateful<Div> {
    div().id(id).flex_none().size(px(26.)).rounded_full().flex().items_center().justify_center().map(|d| {
        if on {
            d.bg(tokens::accent())
                .cursor_pointer()
                .hover(|s| s.opacity(0.88))
                .child(glyph(sign, tokens::side()))
        } else {
            d.bg(tokens::chosen()).child(glyph(sign, tokens::dim()))
        }
    })
}
