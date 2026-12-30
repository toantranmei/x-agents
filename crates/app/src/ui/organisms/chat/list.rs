//! Phần tin nhắn của ô chat.

use super::*;
use crate::links::{How, Place, Target};
use crate::pictures::{self, Look};
use crate::ui::molecules::*;
use crate::ui::tokens;
use crate::ui::tokens::{px, text_px};
use std::rc::Rc;
use x_agents_core::chat::{Does, Fix, Ran, What};
use x_agents_lang::t;

/// Bản thay đổi dài hơn thế này thì hiện phần đầu, bấm mới hiện hết.
const SHORT_DIFF: usize = 14;
const LONG_DIFF: usize = 1500;

impl ChatPane {
    pub(super) fn render_list(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.started && self.rows.is_empty() && !self.busy() {
            let kind = self.copy.info.kind;
            let named = self.copy.info.role.is_some() && !self.copy.info.title.is_empty();
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(agent_mark(kind, 32.))
                .child(t!(
                    "What do you want {} to do?",
                    if named { self.copy.info.title.as_str() } else { kind.label() }
                ))
                .child(
                    note(t!("Type / for commands, @ to mention a file, ! to run a command \
                         yourself, or paste or drop images here."))
                    .text_xs(),
                )
                .into_any_element();
        }
        let render = cx.processor(|this: &mut Self, at: usize, _, cx| this.render_row(at, cx));
        div()
            .size_full()
            .text_size(text_px(13.))
            .line_height(relative(1.55))
            .child(list(self.list.clone(), render).size_full())
            .into_any_element()
    }

    /// Nút về cuối, khi bạn đã cuộn lên đọc phần trên.
    pub(super) fn render_jump(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.list.is_following_tail() || self.list.is_scrolled_to_end() != Some(false) {
            return None;
        }
        let label = if self.busy() { t!("New messages below") } else { t!("Jump to the end") };
        let button = div()
            .id("x-agents-cuoi")
            .px_3()
            .py_1()
            .flex()
            .items_center()
            .gap_1p5()
            .rounded_full()
            .bg(tokens::panel())
            .border_1()
            .border_color(tokens::line())
            .shadow_lg()
            .cursor_pointer()
            .text_xs()
            .child(glyph(icon::DOWN, tokens::dim()).size(px(12.)))
            .child(label)
            .on_click(cx.listener(|this, _, _, cx| {
                this.list.set_follow_mode(FollowMode::Tail);
                cx.notify();
            }));
        Some(div().absolute().bottom(px(10.)).w_full().flex().justify_center().child(button))
    }

    fn render_row(&mut self, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(at).copied() else { return div().into_any_element() };
        let body = match row {
            Row::Fold { first, last } => self.render_fold(first, last, cx),
            Row::One(id) => self.render_item(id, cx),
        };
        let last = at + 1 == self.rows.len();
        div()
            .w_full()
            .flex()
            .justify_center()
            .when(at == 0, |d| d.pt_4())
            .when(last, |d| d.pb_4())
            .child(talk_column().py(px(4.)).child(body))
            .into_any_element()
    }

    fn toggle(&mut self, id: ItemId, cx: &mut Context<Self>) {
        if !self.open.remove(&id) {
            self.open.insert(id);
        }
        // Mở một dòng ở giữa thì đứng yên tại đó, đừng nhảy xuống cuối.
        self.list.pause_following_tail();
        self.lay_out(&[id]);
        cx.notify();
    }

    fn render_fold(&self, first: ItemId, last: ItemId, cx: &mut Context<Self>) -> AnyElement {
        let from = self.copy.items.partition_point(|i| i.id < first);
        let to = self.copy.items.partition_point(|i| i.id <= last);
        fold_line(("gop", first), Some(self.open.contains(&first)))
            .text_color(tokens::dim())
            .child(talk::summary(&self.copy.items[from..to]))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(first, cx)))
            .into_any_element()
    }

    /// Các khối của một mẩu, từ khối thứ `skip`.
    fn prose(&self, id: ItemId, skip: usize, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(ready) = self.ready.get(&id) else { return Vec::new() };
        let owner = cx.weak_entity();
        let on_touch = Rc::new(move |touch: Touch, window: &mut Window, cx: &mut App| {
            let _ = owner.update(cx, |this, cx| this.touched(touch, window, cx));
        });
        let none = HashMap::new();
        let mut looks = HashMap::new();
        for name in ready.blocks.iter().skip(skip).flat_map(Block::pictures) {
            if let Some(file) = links::picture(&self.place, name) {
                let look = pictures::in_text(&file, &self.client, cx);
                if matches!(look, Look::Loading(_)) {
                    self.awaited.borrow_mut().insert(file);
                }
                looks.insert(name.to_owned(), look);
            }
        }
        let blocks = ready.blocks.iter().enumerate().skip(skip);
        blocks
            .map(|(n, block)| {
                let number = id as usize * BLOCKS + n;
                Prose::new(number, &none, &self.inks, &self.pick, on_touch.clone()).looks(&looks).block(block)
            })
            .collect()
    }

    fn with_menu(&self, id: ItemId, body: Div, cx: &mut Context<Self>) -> AnyElement {
        body.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                let whole = match this.item(id).map(|i| &i.part) {
                    Some(Part::User { text, .. } | Part::Say { text, .. }) => text.clone(),
                    _ => return,
                };
                let (picked, back) = (this.picked(), this.can_rewind(id));
                cx.emit(ChatEvent::Menu { at: e.position, picked, whole, back });
            }),
        )
        .into_any_element()
    }

    fn render_item(&mut self, id: ItemId, cx: &mut Context<Self>) -> AnyElement {
        self.prepare(id);
        let Some(item) = self.item(id).cloned() else { return div().into_any_element() };
        match item.part {
            Part::User { ref text, .. } if text.starts_with("[X Agents: ") => {
                self.render_letter(id, text, cx)
            }
            Part::Say { ref text, .. } if text.trim() == x_agents_core::bots::QUIET => {
                note(t!("Nothing to report")).text_xs().into_any_element()
            }
            Part::User { images, state, key, .. } => self.render_user(id, &images, &state, key, cx),
            Part::Say { .. } => {
                let body = div().flex().flex_col().gap_3().children(self.prose(id, 0, cx));
                self.with_menu(id, body, cx)
            }
            Part::Think { text, done, secs } => {
                let open = self.open.contains(&id);
                let label = match (done, secs) {
                    (false, _) => t!("Thinking…").to_owned(),
                    (true, 0..=1) => t!("Thought").to_owned(),
                    (true, s) => t!("Thought for {}", talk::length(s.into())),
                };
                let some = !text.trim().is_empty();
                div()
                    .child(
                        fold_line(("nghi", id), some.then_some(open))
                            .text_color(tokens::dim())
                            .text_size(text_px(13.))
                            .child(label)
                            .when(some, |d| {
                                d.on_click(cx.listener(move |this, _, _, cx| this.toggle(id, cx)))
                            }),
                    )
                    .when(open && some, |d| {
                        d.child(opened().gap_3().text_color(tokens::dim()).children(self.prose(id, 0, cx)))
                    })
                    .into_any_element()
            }
            Part::Tool(tool) => self.render_tool(id, &tool, cx),
            Part::Ask(ask) => {
                let outcome = ask.outcome.unwrap_or_default();
                let (sign, head, body) = match ask.what {
                    What::Allow { verb, title, .. } => (icon::ASK, format!("{verb}: {title}"), None),
                    What::Questions(all) => {
                        (icon::ASK, all.iter().map(|q| q.text.as_str()).collect::<Vec<_>>().join(" · "), None)
                    }
                    What::Plan(plan) => (icon::NOTE, t!("The plan").to_owned(), Some(plan)),
                };
                let open = self.open.contains(&id);
                let line = fold_line(("hoi", id), body.is_some().then_some(open))
                    .child(glyph(sign, tokens::dim()).size(px(13.)))
                    .child(note(head).min_w_0().flex_shrink(1.).truncate())
                    .child(div().flex_none().max_w(relative(0.6)).truncate().child(outcome));
                match body {
                    None => line.into_any_element(),
                    Some(plan) => {
                        let line = line.on_click(cx.listener(move |this, _, _, cx| this.toggle(id, cx)));
                        div()
                            .child(line)
                            .when(open, |d| d.child(opened().child(self.plan(&plan))))
                            .into_any_element()
                    }
                }
            }
            Part::Note { tone, text, fix } => {
                // Đã nhắn thêm gì sau đó thì nút này không còn đúng chỗ.
                let after = self.copy.items.partition_point(|i| i.id <= id);
                let last = !self.copy.items[after..].iter().any(|i| matches!(i.part, Part::User { .. }));
                let button = fix.filter(|_| last && !self.busy()).map(|fix| match fix {
                    Fix::Retry => button(("thu-lai", id), t!("Try again"), None)
                        .on_click(cx.listener(|this, _, _, cx| this.act(Act::Again(None), cx))),
                    Fix::SignIn => button(("dang-nhap", id), t!("Sign in from a terminal"), None)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::SignIn))),
                    Fix::Open => {
                        // Câu nhắc mở đầu bằng chính lệnh cần chạy.
                        let slash = text.split_whitespace().next().filter(|w| w.starts_with('/'));
                        let line = self.command_line(slash);
                        button(("mo-agent", id), t!("Open in terminal"), None).on_click(
                            cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::OpenAgent(line.clone()))),
                        )
                    }
                });
                talk_note(tone, text).children(button.map(|b| b.flex_none())).into_any_element()
            }
            Part::End { secs, tokens: count, cost, stopped } => {
                let mut parts = Vec::new();
                if stopped {
                    parts.push(t!("You stopped it").to_owned());
                }
                if secs > 0 {
                    parts.push(talk::length(secs.into()));
                }
                if count > 0 {
                    parts.push(t!("{} tokens written", talk::short(count)));
                }
                if cost >= 0.005 {
                    parts.push(format!("${cost:.2}"));
                }
                let answer = talk::answer(&self.copy.items, id);
                let copy = (!answer.is_empty()).then(|| {
                    icon_button(format!("chep-cau-{id}"), icon::COPY, t!("Copy answer")).on_click(
                        move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(answer.clone()));
                        },
                    )
                });
                let end = note(parts.join(" · ")).flex().items_center().gap_2().text_xs().children(copy);
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(self.render_edits(id, cx))
                    .child(end)
                    .into_any_element()
            }
        }
    }

    /// Tin app gửi vào: một dòng, bấm vào mới thấy nguyên văn. Lời của chính bạn thì mở sẵn.
    fn render_letter(&self, id: ItemId, text: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(letter) = talk::letter(text) else { return div().into_any_element() };
        let open = self.open.contains(&id) != letter.own;
        div()
            .pt_1()
            .child(
                fold_line(("thu", id), Some(open))
                    .child(glyph(icon::BOLT, tokens::accent()).size(px(13.)))
                    .child(div().flex_none().child(letter.about))
                    .child(note(letter.name).min_w_0().truncate())
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(id, cx))),
            )
            .when(open, |d| d.child(opened().child(self.plan(&letter.body))))
            .into_any_element()
    }

    pub(super) fn plan(&self, plan: &str) -> Div {
        let (none, inks, pick) = (HashMap::new(), CodeInks::new(), Pick::default());
        let blocks = markdown::parse_talk(plan);
        let quiet = Rc::new(|_: Touch, _: &mut Window, _: &mut App| {});
        let all = blocks.iter().enumerate();
        // Số đoạn riêng, không lẫn với tin nhắn.
        let all = all.map(|(n, b)| Prose::new((1 << 40) + n, &none, &inks, &pick, quiet.clone()).block(b));
        div().flex().flex_col().gap_2().children(all.collect::<Vec<_>>())
    }

    fn render_user(
        &mut self,
        id: ItemId,
        images: &[String],
        state: &Sent,
        key: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pictures: Vec<AnyElement> = images
            .iter()
            .map(|name| match self.image(name, cx).filter(|_| !name.is_empty()) {
                Some(image) => {
                    img(image).max_w(px(260.)).max_h(px(200.)).rounded(tokens::radius()).into_any_element()
                }
                None => note(t!("[image]")).into_any_element(),
            })
            .collect();
        let empty =
            matches!(self.item(id).map(|i| &i.part), Some(Part::User { text, .. }) if text.is_empty());
        let bubble = user_bubble()
            .children(pictures)
            .when(!empty, |d| d.children(self.prose(id, 0, cx)))
            .when(*state != Sent::Seen, |d| d.opacity(0.7));
        let can_take = self.copy.info.kind != x_agents_core::agents::Kind::Codex;
        let below = match state {
            Sent::Waiting if self.busy() => {
                let (hurry, small) =
                    (key, |id: &'static str, label: &'static str| chip((id, id.len()), label, false));
                Some(
                    note(if self.copy.info.phase == Phase::Starting {
                        t!("Sending…")
                    } else {
                        t!("Waiting for the agent to read it")
                    })
                    .when(can_take && self.copy.info.phase != Phase::Starting, |d| {
                        d.child(small("doc-ngay", t!("Read now")).on_click(
                            cx.listener(move |this, _, _, cx| this.act(Act::Hurry(hurry.clone()), cx)),
                        ))
                        .child(
                            small("rut-lai", t!("Take back"))
                                .on_click(cx.listener(move |this, _, _, cx| this.take_back(id, cx))),
                        )
                    }),
                )
            }
            Sent::Failed(why) => {
                let again = key;
                Some(error(why.clone()).child(
                    chip("gui-lai", t!("Send again"), false).text_color(tokens::text()).on_click(
                        cx.listener(move |this, _, _, cx| this.act(Act::Again(Some(again.clone())), cx)),
                    ),
                ))
            }
            _ => None,
        };
        let back = self.can_rewind(id).map(|back| {
            icon_button(format!("ve-cau-{id}"), icon::UNDO, t!("Go back to this message"))
                .flex_none()
                .invisible()
                .group_hover("cau-gui", |s| s.visible())
                .on_click(cx.listener(move |_, e: &ClickEvent, _, cx| {
                    cx.emit(ChatEvent::Back { at: Some(e.position()), back });
                }))
        });
        let body = div()
            .flex()
            .flex_col()
            .items_end()
            .gap_1()
            .pt_2()
            .group("cau-gui")
            .child(div().w_full().flex().justify_end().items_center().gap_1().children(back).child(bubble))
            .children(below.map(|d| d.flex().items_center().gap_1().text_xs()));
        self.with_menu(id, body, cx)
    }

    /// Bấm vào tên file thì mở nó, đúng dòng vừa sửa. Giữ ⇧⌘ thì mở bên cạnh.
    fn open_at(&self, path: &str, line: Option<u32>, cx: &mut Context<Self>) -> OnClick {
        let name = line.map_or_else(|| path.to_owned(), |line| format!("{path}:{line}"));
        Box::new(cx.listener(move |_, _: &ClickEvent, window, cx| {
            let m = window.modifiers();
            let held = if cfg!(target_os = "macos") { m.platform } else { m.control };
            let how = if m.shift && held { How::Other } else { How::Open };
            cx.emit(ChatEvent::Link { target: Target::File(Place::of(&name)), how });
        }))
    }

    /// Các file lượt này đã sửa: bấm tên để mở, bấm dòng để xem thay đổi ngay tại đây.
    fn render_edits(&self, id: ItemId, cx: &mut Context<Self>) -> Option<Div> {
        let edits = &self.ready.get(&id)?.edits;
        if edits.is_empty() {
            return None;
        }
        let most = if self.open.contains(&(id | EVERY)) { edits.len() } else { FEW };
        let rest = edits.len().saturating_sub(most);
        let rows = edits.iter().enumerate().take(most).map(|(n, edit)| {
            let key = id | ((n as ItemId + 1) * NTH);
            let open = self.open.contains(&key);
            let (dir, name) = edit.path.rsplit_once(['/', '\\']).unwrap_or(("", &edit.path));
            let place = ElementId::NamedInteger("ten".into(), key);
            let named = match edit.gone {
                true => {
                    div().line_through().text_color(tokens::dim()).child(name.to_owned()).into_any_element()
                }
                false => file_name(
                    place,
                    name.to_owned(),
                    edit.path.clone(),
                    self.open_at(&edit.path, edit.line, cx),
                )
                .flex_none()
                .into_any_element(),
            };
            let line = fold_line(("file-sua", key), Some(open))
                .mx(px(0.))
                .child(named)
                .child(note(dir.to_owned()).flex_1().min_w_0().truncate().text_xs())
                .when(edit.gone, |d| d.child(note(t!("deleted")).flex_none().text_xs()))
                .child(diff_count(&edit.code))
                .on_click(flip(id, key, cx));
            div().child(line).when(open, |d| {
                let lines = edit.code.lines.len();
                d.child(div().p_1().child(diff_box(&edit.code, LONG_DIFF))).when(lines > LONG_DIFF, |d| {
                    d.child(note(t!("Show {} more lines", lines - LONG_DIFF)).px_2().text_xs())
                })
            })
        });
        let rows: Vec<_> = rows.collect();
        let count = match edits.len() {
            1 => t!("1 file changed").to_owned(),
            n => t!("{n} files changed"),
        };
        Some(
            div()
                .mt_1()
                .p_1()
                .rounded(tokens::radius())
                .border_1()
                .border_color(tokens::line())
                .child(
                    div().px_2().flex().items_center().gap_2().text_xs().child(note(count).flex_1()).child(
                        chip(("xem-het", id), t!("All changes"), false)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Changes))),
                    ),
                )
                .children(rows)
                .when(rest > 0, |d| {
                    d.child(chip(("them-file", id), t!("Show {rest} more"), false).text_xs().on_click(flip(
                        id,
                        id | EVERY,
                        cx,
                    )))
                }),
        )
    }

    fn render_tool(
        &self,
        id: ItemId,
        tool: &x_agents_core::chat::Tool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ready = self.ready.get(&id);
        // Đang xin phép thì bản thay đổi đã nằm trong khung hỏi ngay bên dưới.
        let asked = tool.state == Ran::Running && self.copy.info.phase == Phase::Waiting;
        let code = ready.and_then(|r| r.code.as_ref()).filter(|c| !c.lines.is_empty() && !asked);
        let has = ready.is_some_and(|r| !r.blocks.is_empty()) || !tool.steps.is_empty();
        // Việc hỏng thì mở sẵn: lý do nằm ngay trong đó.
        let picture = |b: &Block| matches!(b, Block::Image(..));
        let shown = tool.state == Ran::Failed
            || tool.name == OWN_SHELL
            || (tool.state == Ran::Done && ready.is_some_and(|r| r.blocks.first().is_some_and(picture)));
        let open = self.open.contains(&id) != shown;
        let toggle =
            cx.listener(move |this: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                this.toggle(id, cx);
            });
        let one = matches!(tool.kind, Does::Edit | Does::Read) && !tool.title.contains(", ");
        let file = one.then(|| self.open_at(&tool.title, code.and_then(first_change), cx));
        let line = tool_line(("viec", id), tool, has.then_some(open), file).children(code.map(diff_count));
        let line = if has { line.on_click(toggle) } else { line };
        div()
            .child(line)
            .children(code.map(|code| {
                let (all, wide) = (code.lines.len(), self.open.contains(&(id | WIDE)));
                let most = if wide || all <= SHORT_DIFF + 4 { LONG_DIFF } else { SHORT_DIFF };
                let rest = all.saturating_sub(most);
                div().pl(px(12.)).pt_1().child(diff_box(code, most)).when(rest > 0 && !wide, |d| {
                    d.child(chip(("het", id), t!("Show {rest} more lines"), false).text_xs().on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.open.insert(id | WIDE);
                            this.list.pause_following_tail();
                            this.lay_out(&[id]);
                            cx.notify();
                        }),
                    ))
                })
            }))
            .when(open && has, |d| {
                let steps =
                    tool.steps.iter().rev().take(40).rev().cloned().map(|s| note(s).text_xs().truncate());
                d.child(
                    opened()
                        .text_size(text_px(12.))
                        .when(tool.steps.len() > 40, |d| {
                            d.child(note(t!("… {} earlier steps", tool.steps.len() - 40)).text_xs())
                        })
                        .children(steps)
                        .children(self.prose(id, 0, cx).into_iter().map(|b| {
                            // Kết quả dài thì cuộn trong khung của nó.
                            div().id(("khung", id)).max_h(px(320.)).overflow_y_scroll().child(b)
                        })),
                )
            })
            // Agent con đang làm: cho thấy việc mới nhất mà không cần mở ra.
            .when(tool.state == Ran::Running && !open, |d| {
                d.children(tool.steps.last().map(|s| note(s.clone()).ml(px(22.)).text_xs().truncate()))
            })
            .into_any_element()
    }
}

/// Dòng đầu tiên thật sự đổi, tính theo file sau khi sửa.
fn first_change(code: &Code) -> Option<u32> {
    use crate::diff::Kind;
    let at = code.lines.iter().position(|l| matches!(l.kind, Kind::Added | Kind::Removed))?;
    code.lines[at..].iter().find_map(|l| l.new)
}

/// Đóng mở `key` trong dòng của mẩu `id`.
fn flip(id: ItemId, key: ItemId, cx: &mut Context<ChatPane>) -> OnClick {
    Box::new(cx.listener(move |this: &mut ChatPane, _: &ClickEvent, _, cx| {
        if !this.open.remove(&key) {
            this.open.insert(key);
        }
        this.list.pause_following_tail();
        this.lay_out(&[id]);
        cx.notify();
    }))
}

/// Số file hiện sẵn ở cuối lượt.
const FEW: usize = 5;

/// Đánh dấu "hiện đủ các file" và từng file đang mở, trong cùng tập với các dòng đang mở.
const EVERY: ItemId = 1 << 61;
const NTH: ItemId = 1 << 44;

/// Đánh dấu "xem hết bản thay đổi" trong cùng tập với các dòng đang mở.
const WIDE: ItemId = 1 << 62;
