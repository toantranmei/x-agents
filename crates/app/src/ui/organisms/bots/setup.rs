//! Cài đặt của một bot.

use super::make::{area_box, labeled};
use super::*;
use crate::ui::molecules::{
    FACES, TINTS, bot_face, face, field, segmented, setting_group, setting_line, small_picture,
};
use x_agents_core::bots::when::{self, stamp};
use x_agents_core::bots::{Bot, Face, Gear, Spare};
use x_agents_core::chat::Mode;

/// Bản đang sửa. Các công tắc lưu ngay; chữ thì chờ bấm Lưu.
pub(super) struct Setup {
    bot: BotId,
    name: Entity<TextInput>,
    purpose: Entity<TextArea>,
    command: Entity<TextInput>,
    model: Entity<TextInput>,
    effort: Entity<TextInput>,
    shelf: Entity<TextInput>,
    focus: Entity<TextArea>,
    times: Entity<TextInput>,
    token: Entity<TextInput>,
    tool: [Entity<TextInput>; 2],
    files: bool,
}

const MODES: [Mode; 6] = [Mode::Own, Mode::Ask, Mode::Edits, Mode::Plan, Mode::Auto, Mode::Full];

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Own => t!("As in the agent"),
        Mode::Ask => t!("Ask me"),
        Mode::Edits => t!("Edit files"),
        Mode::Plan => t!("Plan only"),
        Mode::Auto => t!("Decide itself"),
        Mode::Full => t!("Do anything"),
    }
}

impl BotsPane {
    fn ensure_setup(&mut self, bot: &Bot, cx: &mut Context<Self>) {
        if self.setup.as_ref().is_some_and(|s| s.bot == bot.id) {
            return;
        }
        let input = |hint: &'static str, text: &str, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut input = TextInput::new(hint, cx);
                input.set(text, cx);
                input
            })
        };
        let area = |hint: &'static str, text: &str, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut area = TextArea::new(hint, cx);
                area.set(text, cx);
                area
            })
        };
        self.setup = Some(Setup {
            bot: bot.id,
            name: input(t!("Its name"), &bot.name, cx),
            purpose: area(t!("What is it for? One or two sentences."), &bot.purpose, cx),
            command: input(t!("Same account as in Settings"), &bot.command, cx),
            model: input(t!("The agent's own choice"), bot.model.as_deref().unwrap_or_default(), cx),
            effort: input(t!("The agent's own choice"), bot.effort.as_deref().unwrap_or_default(), cx),
            shelf: input(t!("None"), &bot.shelf, cx),
            focus: area(
                t!("Reviews, failing checks and promises, unless you say otherwise"),
                &bot.look.focus,
                cx,
            ),
            times: input(t!("weekdays 9:00, or five cron fields"), &bot.look.cron, cx),
            token: cx.new(|cx| TextInput::new("123456:ABC…", cx).hidden()),
            tool: [input(t!("name"), "", cx), input(t!("https://… or the command that starts it"), "", cx)],
            files: false,
        });
    }

    fn save_setup(&mut self, bot: &Bot, cx: &mut Context<Self>) {
        let Some(s) = &self.setup else { return };
        let read = |i: &Entity<TextInput>| i.read(cx).text().trim().to_owned();
        let some = |text: String| (!text.is_empty()).then_some(text);
        let cron = match when::normal(&read(&s.times)) {
            Ok(cron) => cron,
            Err(e) => return cx.emit(BotsEvent::Say(e)),
        };
        let mut new = Bot {
            name: read(&s.name),
            purpose: s.purpose.read(cx).text().trim().into(),
            command: read(&s.command),
            model: some(read(&s.model)),
            effort: some(read(&s.effort)),
            shelf: read(&s.shelf),
            ..bot.clone()
        };
        new.look.focus = s.focus.read(cx).text().trim().into();
        new.look.cron = cron;
        self.act_then(Act::Set { bot: Box::new(new) }, cx, |this, _, cx| {
            this.setup = None;
            cx.emit(BotsEvent::Say(t!("Saved").into()));
        });
    }

    fn put(&mut self, bot: Bot, cx: &mut Context<Self>) {
        self.act(Act::Set { bot: Box::new(bot) }, cx);
    }

    fn switch(
        &self,
        id: &'static str,
        on: bool,
        bot: &Bot,
        cx: &mut Context<Self>,
        change: fn(&mut Bot, bool),
    ) -> Stateful<Div> {
        let mut new = bot.clone();
        change(&mut new, !on);
        check_box(id, on).on_click(cx.listener(move |this, _, _, cx| this.put(new.clone(), cx)))
    }

    pub(super) fn render_setup(&mut self, bot: &Bot, cx: &mut Context<Self>) -> Div {
        self.ensure_setup(bot, cx);
        let id = bot.id;
        let Some(s) = &self.setup else { return div() };
        let (name, purpose, command) = (s.name.clone(), s.purpose.clone(), s.command.clone());
        let (model, effort, shelf) = (s.model.clone(), s.effort.clone(), s.shelf.clone());
        let (focus, times) = (s.focus.clone(), s.times.clone());
        let faces = (0..FACES.len() as u8).map(|shape| {
            let look = Face { shape, ..bot.face };
            let new = Bot { face: look, ..bot.clone() };
            div()
                .id(("mat-bot", usize::from(shape)))
                .p_0p5()
                .rounded(tokens::radius())
                .cursor_pointer()
                .border_2()
                .border_color(if bot.face.shape == shape { tokens::text() } else { transparent_black() })
                .child(face(look, 26.))
                .on_click(cx.listener(move |this, _, _, cx| this.put(new.clone(), cx)))
        });
        let faces: Vec<_> = faces.collect();
        let colors = TINTS.iter().enumerate().map(|(i, tint)| {
            let new = Bot { face: Face { color: i as u8, ..bot.face }, ..bot.clone() };
            swatch(("mau-bot", i), Some(tokens::tint(*tint)), usize::from(bot.face.color) == i)
                .on_click(cx.listener(move |this, _, _, cx| this.put(new.clone(), cx)))
        });
        let colors: Vec<_> = colors.collect();
        let kept = bot.clone();
        let agents = segmented().children(x_agents_core::agents::KINDS.into_iter().map(|kind| {
            // Agent khác thì model và tài khoản cũ không còn nghĩa.
            let new = Bot { agent: kind, command: String::new(), model: None, effort: None, ..bot.clone() };
            chip(kind.name(), kind.label(), kind == bot.agent).on_click(cx.listener(move |this, _, _, cx| {
                this.setup = None;
                this.put(new.clone(), cx);
            }))
        }));
        let modes = segmented().children(MODES.into_iter().map(|mode| {
            let new = Bot { mode, ..bot.clone() };
            chip(mode_name(mode), mode_name(mode), mode == bot.mode)
                .on_click(cx.listener(move |this, _, _, cx| this.put(new.clone(), cx)))
        }));
        let home = self.view.home(bot);
        let notes = ["SOUL.md", "MEMORY.md"].map(|file| {
            let path = home.join(file);
            button(file, file, None)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(BotsEvent::File(path.clone()))))
        });
        let project = self.render_project(bot, cx);
        let who = card()
            .p_4()
            .gap_3()
            .child(field(t!("Name"), name))
            .child(labeled(t!("What it is for"), area_box(purpose, 3.)))
            .child(
                note(t!("Its current chat learns a new job description when you start it over.")).text_xs(),
            )
            .child(labeled(t!("Face"), div().flex().flex_wrap().items_center().gap_1().children(faces)))
            .child(div().flex().gap_1().children(colors))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(!bot.picture.is_empty(), |d| {
                        let new = Bot { picture: String::new(), ..bot.clone() };
                        d.child(bot_face(bot, 26.)).child(
                            button("bo-anh", t!("Remove the picture"), None)
                                .on_click(cx.listener(move |this, _, _, cx| this.put(new.clone(), cx))),
                        )
                    })
                    .child(
                        button("chon-anh", t!("Use a picture…"), None)
                            .on_click(cx.listener(move |this, _, _, cx| this.pick_picture(id, cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(div().flex_1().min_w(px(180.)).child(field(t!("Model"), model)))
                    .child(div().flex_1().min_w(px(180.)).child(field(t!("Effort"), effort)))
                    .child(div().flex_1().min_w(px(180.)).child(field(t!("Shelf in the sidebar"), shelf))),
            )
            .child(field(t!("Command, to use another account (for example claude-p)"), command))
            .child(
                div().flex().child(
                    button("luu-bot", t!("Save"), Some(tokens::accent()))
                        .on_click(cx.listener(move |this, _, _, cx| this.save_setup(&kept, cx))),
                ),
            );
        let runs = setting_group(
            Some(t!("How it works")),
            "",
            vec![
                setting_line(t!("Agent"), t!("Changing it starts a new main chat."), agents)
                    .into_any_element(),
                setting_line(
                    t!("Permission"),
                    t!("What it may do without asking. Its workers get the same."),
                    modes,
                )
                .into_any_element(),
                setting_line(t!("Project"), t!("Where its work belongs."), project).into_any_element(),
                setting_line(
                    t!("Close finished runs"),
                    t!("Keeps the last ten chats made by automations."),
                    self.switch("tu-cat", bot.put_away, bot, cx, |b, on| b.put_away = on),
                )
                .into_any_element(),
                setting_line(
                    t!("One chat for everything"),
                    t!("Automations write into its main chat instead of a new one each time."),
                    self.switch("mot-cuoc", bot.one_chat, bot, cx, |b, on| b.one_chat = on),
                )
                .into_any_element(),
                setting_line(
                    t!("Its notes"),
                    t!("Instructions and what it remembers. Plain files in its home folder."),
                    div().flex().gap_2().children(notes),
                )
                .into_any_element(),
            ],
        );
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(who)
            .child(runs)
            .child(self.render_spares(bot, cx))
            .child(self.render_look(bot, focus, times, cx))
            .child(self.render_upkeep(bot, cx))
            .child(self.render_tools(bot, cx))
            .child(self.render_telegram(bot, cx))
            .child(self.render_end(id, bot, cx))
    }

    /// Ảnh chọn ở máy đang ngồi, kể cả khi bot nằm ở máy khác.
    fn pick_picture(&mut self, id: BotId, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: true, directories: false, multiple: false, prompt: None };
        let picked = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(file) = paths.into_iter().next() else { return };
            let small = cx.background_spawn(async move { small_picture(&file) }).await;
            let _ = this.update(cx, |this, cx| match small {
                Ok(picture) => {
                    if let Some(bot) = this.view.bot(id).cloned() {
                        this.put(Bot { picture, ..bot }, cx);
                    }
                }
                Err(e) => cx.emit(BotsEvent::Say(e)),
            });
        })
        .detach();
    }

    /// Hết hạn mức thì nói tiếp bằng gì.
    fn render_spares(&self, bot: &Bot, cx: &mut Context<Self>) -> Div {
        let mut rows: Vec<AnyElement> = bot
            .spares
            .iter()
            .enumerate()
            .map(|(i, spare)| {
                let mut new = bot.clone();
                new.spares.remove(i);
                let line =
                    if spare.command.is_empty() { spare.agent.label().into() } else { spare.command.clone() };
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(note(format!("{}.", i + 1)))
                    .child(agent_mark(spare.agent, 14.))
                    .child(div().flex_1().min_w_0().truncate().child(line))
                    .child(
                        icon_button(format!("bo-du-{i}"), icon::CLOSE, t!("Remove"))
                            .on_click(cx.listener(move |this, _, _, cx| this.put(new.clone(), cx))),
                    )
                    .into_any_element()
            })
            .collect();
        let plain =
            x_agents_core::agents::KINDS.into_iter().map(|k| (k.label().to_owned(), k, String::new()));
        let known = self.around.accounts.iter().map(|a| (a.name.clone(), a.kind, a.command.clone()));
        let left = plain.chain(known).filter(|(_, kind, command)| {
            let same = *kind == bot.agent && *command == bot.command;
            !same && !bot.spares.iter().any(|s| s.agent == *kind && s.command == *command)
        });
        let add = left.enumerate().map(|(i, (name, agent, command))| {
            let mut new = bot.clone();
            new.spares.push(Spare { agent, command });
            chip(("them-du", i), format!("+ {name}"), false)
                .on_click(cx.listener(move |this, _, _, cx| this.put(new.clone(), cx)))
        });
        rows.push(div().flex().flex_wrap().gap_1().children(add.collect::<Vec<_>>()).into_any_element());
        setting_group(
            Some(t!("When the usage limit is reached")),
            t!(
                "Goes on at once with the first of these that still has some left. Another account of the same agent keeps the whole conversation; another agent gets a written handover. With none, it waits for the reset. Check that your plans allow this."
            ),
            rows,
        )
    }

    fn render_project(&self, bot: &Bot, cx: &mut Context<Self>) -> Div {
        let pick = |id: usize, name: String, path: Option<PathBuf>, cx: &mut Context<Self>| {
            let on = bot.project == path;
            let new = Bot { project: path, ..bot.clone() };
            chip(("du-an-bot", id), name, on)
                .on_click(cx.listener(move |this, _, _, cx| this.put(new.clone(), cx)))
        };
        let mut out = segmented().child(pick(0, t!("Any").into(), None, cx));
        for (i, (_, name, path)) in self.projects.iter().enumerate() {
            out = out.child(pick(i + 1, name.clone(), Some(path.clone()), cx));
        }
        out
    }

    fn render_look(
        &self,
        bot: &Bot,
        focus: Entity<TextArea>,
        times: Entity<TextInput>,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = bot.id;
        let last = if bot.look.last > bot.created {
            t!("Last looked {}.", stamp(bot.look.last))
        } else {
            t!("Has not looked yet.").into()
        };
        let mut rows = vec![
            setting_line(
                t!("Look around by itself"),
                t!("Reads your repositories and GitHub, changes nothing, and suggests what to do next. Uses your agent's limit each time."),
                self.switch("nhin", bot.look.on, bot, cx, |b, on| b.look.on = on),
            )
            .into_any_element(),
            setting_line(
                t!("Now"),
                last,
                button("nhin-ngay", t!("Look now"), None)
                    .on_click(cx.listener(move |this, _, _, cx| this.act(Act::LookNow { bot: id }, cx))),
            )
            .into_any_element(),
        ];
        if bot.look.on {
            rows.push(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(labeled(t!("What to look for"), area_box(focus, 2.)))
                    .child(field(t!("When"), times))
                    .child(note(t!("Press Save above to keep these two.")).text_xs())
                    .into_any_element(),
            );
        }
        if !bot.look.error.is_empty() {
            rows.push(error(bot.look.error.clone()).text_xs().into_any_element());
        }
        setting_group(Some(t!("Looking around")), "", rows)
    }

    fn render_upkeep(&self, bot: &Bot, cx: &mut Context<Self>) -> Div {
        let id = bot.id;
        let up = &bot.upkeep;
        let weekly =
            segmented().children([(false, t!("Every night")), (true, t!("Every week"))].map(|(on, name)| {
                let mut new = bot.clone();
                new.upkeep.weekly = on;
                chip(name, name, up.weekly == on)
                    .on_click(cx.listener(move |this, _, _, cx| this.put(new.clone(), cx)))
            }));
        let mut rows = vec![
            setting_line(
                t!("Tidy its memory"),
                t!("Merges repeats and puts away old facts at night. Nothing is deleted: removed lines go to memory/archive.md."),
                self.switch("don-nho", up.on, bot, cx, |b, on| b.upkeep.on = on),
            )
            .into_any_element(),
            setting_line(
                t!("How often"),
                if up.last > bot.created { t!("Last done {}.", stamp(up.last)) } else { String::new() },
                div().flex().flex_wrap().gap_2().child(weekly).child(
                    button("don-ngay", t!("Tidy now"), None)
                        .on_click(cx.listener(move |this, _, _, cx| this.act(Act::TidyNow { bot: id }, cx))),
                ),
            )
            .into_any_element(),
        ];
        if let Some(r) = &up.report {
            let what = t!("{} merged, {} put away, {} moved to their own file", r.merged, r.retired, r.moved);
            let undone = r.undone;
            rows.push(
                setting_line(
                    t!("Last time"),
                    what,
                    div().when(undone, |d| d.child(note(t!("Undone")))).when(!undone, |d| {
                        d.child(button("lui-don", t!("Undo"), None).on_click(
                            cx.listener(move |this, _, _, cx| this.act(Act::TidyUndo { bot: id }, cx)),
                        ))
                    }),
                )
                .into_any_element(),
            );
        }
        if !up.error.is_empty() {
            rows.push(error(up.error.clone()).text_xs().into_any_element());
        }
        setting_group(Some(t!("Memory")), "", rows)
    }

    fn render_tools(&self, bot: &Bot, cx: &mut Context<Self>) -> Div {
        let Some(s) = &self.setup else { return div() };
        let [name, at] = s.tool.clone();
        let mut rows: Vec<AnyElement> = bot
            .tools
            .iter()
            .enumerate()
            .map(|(i, gear)| {
                let mut new = bot.clone();
                new.tools.remove(i);
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(glyph(icon::PLUG, tokens::dim()))
                    .child(gear.name.clone())
                    .child(note(gear.at.clone()).flex_1().min_w_0().truncate().text_xs())
                    .child(
                        icon_button(format!("bo-cu-{i}"), icon::CLOSE, t!("Remove"))
                            .on_click(cx.listener(move |this, _, _, cx| this.put(new.clone(), cx))),
                    )
                    .into_any_element()
            })
            .collect();
        let base = bot.clone();
        let (from, to) = (name.clone(), at.clone());
        let add = button("them-cu", t!("Add"), None).on_click(cx.listener(move |this, _, _, cx| {
            let gear =
                Gear { name: from.read(cx).text().trim().into(), at: to.read(cx).text().trim().into() };
            let mut new = base.clone();
            new.tools.push(gear);
            this.act_then(Act::Set { bot: Box::new(new) }, cx, |this, _, _| this.setup = None);
        }));
        rows.push(crate::ui::molecules::pair_row(name, at, add).into_any_element());
        setting_group(
            Some(t!("Tools of its own")),
            t!(
                "MCP servers only this bot gets, on top of those your agent already has: Linear, Slack, a calendar. New chats see them."
            ),
            rows,
        )
    }

    fn render_telegram(&self, bot: &Bot, cx: &mut Context<Self>) -> Div {
        let id = bot.id;
        let Some(s) = &self.setup else { return div() };
        let token = s.token.clone();
        let mut rows: Vec<AnyElement> = Vec::new();
        match &bot.telegram {
            None => {
                let input = token.clone();
                rows.push(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            note(t!("1. In Telegram, write /newbot to @BotFather and follow it.")).text_xs(),
                        )
                        .child(
                            note(t!("2. Paste the token it gives you. It stays on this machine.")).text_xs(),
                        )
                        .child(
                            div().flex().gap_2().child(div().flex_1().min_w_0().child(input)).child(
                                button_if(!self.busy, "noi-tele", t!("Connect"), Some(tokens::accent()))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let token = token.read(cx).text().trim().to_owned();
                                        if !token.is_empty() {
                                            this.act_then(
                                                Act::Telegram { bot: id, token },
                                                cx,
                                                |this, _, _| {
                                                    this.setup = None;
                                                },
                                            );
                                        }
                                    })),
                            ),
                        )
                        .into_any_element(),
                );
            }
            Some(t) => {
                let link = format!("https://t.me/{}?start={}", t.username, t.code);
                let about = match &t.owner {
                    Some(owner) => t!("Connected to {}. Its answers go back there.", owner.name),
                    None => {
                        t!("Now open the link on your phone and press Start, so it knows who its owner is.")
                            .into()
                    }
                };
                let code =
                    t.owner.is_none().then(|| {
                        let copied = link.clone();
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(tokens::mono())
                                    .text_xs()
                                    .child(link.clone()),
                            )
                            .child(icon_button("chep-tele", icon::COPY, t!("Copy the link")).on_click(
                                move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                                },
                            ))
                            .child(icon_button("mo-tele", icon::EXTERNAL, t!("Open the link")).on_click(
                                cx.listener(move |_, _, _, cx| cx.emit(BotsEvent::Url(link.clone()))),
                            ))
                    });
                rows.push(
                    setting_line(
                        "Telegram",
                        format!("@{}. {about}", t.username),
                        self.danger(
                            ('t', id),
                            t!("Disconnect"),
                            t!("Disconnect it?"),
                            Act::Telegram { bot: id, token: String::new() },
                            cx,
                        ),
                    )
                    .into_any_element(),
                );
                rows.extend(code.map(IntoElement::into_any_element));
                if !t.error.is_empty() {
                    rows.push(error(t.error.clone()).text_xs().into_any_element());
                }
                for (i, person) in bot.people.iter().enumerate() {
                    let own = person.id.clone();
                    let other = person.id.clone();
                    rows.push(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().child(person.name.clone()))
                            .when(person.asking, |d| {
                                d.child(note(t!("wants to talk to it")).text_xs()).child(
                                    button(("cho", i), t!("Allow"), None).on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            let act =
                                                Act::PersonSet { bot: id, id: own.clone(), allow: true };
                                            this.act(act, cx);
                                        },
                                    )),
                                )
                            })
                            .child(button(("cam", i), t!("Remove"), None).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.act(Act::PersonSet { bot: id, id: other.clone(), allow: false }, cx);
                                },
                            )))
                            .into_any_element(),
                    );
                }
            }
        }
        setting_group(
            Some("Telegram"),
            t!("Talk to it from your phone. This machine talks to Telegram directly, nothing in between."),
            rows,
        )
    }

    fn render_end(&self, id: BotId, bot: &Bot, cx: &mut Context<Self>) -> Div {
        let files = self.setup.as_ref().is_some_and(|s| s.files);
        let name = bot.name.clone();
        let rows = vec![
            setting_line(
                t!("Take it elsewhere"),
                t!("Its instructions, skills and automations. Never its memory, keys or chats."),
                div()
                    .flex()
                    .gap_2()
                    .child(button("chep-bot", t!("Copy as text"), None).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.act_then(Act::Export { bot: id }, cx, |_, said, cx| {
                                if let Said::Text(text) = said {
                                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                                    cx.emit(BotsEvent::Say(
                                        t!("Copied. On the other machine: New bot, Paste a copied bot.")
                                            .into(),
                                    ));
                                }
                            });
                        },
                    )))
                    .child(button("nhan-bot", t!("Duplicate"), None).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.act_then(Act::Copy { bot: id }, cx, |_, said, cx| {
                                if let Said::Number(id) = said {
                                    cx.emit(BotsEvent::Made(id));
                                }
                            });
                        },
                    ))),
            )
            .into_any_element(),
            setting_line(
                t!("Remove this bot"),
                t!("Its chats, items and automations go with it."),
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("xoa-ca-nha")
                            .flex()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .child(check_box("o-ca-nha", files))
                            .child(note(t!("and its home folder")).text_xs())
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(s) = &mut this.setup {
                                    s.files = !s.files;
                                }
                                this.sure = None;
                                cx.notify();
                            })),
                    )
                    .child(self.danger_named(('b', id), &name, Act::Remove { bot: id, files }, cx)),
            )
            .into_any_element(),
        ];
        setting_group(None, "", rows)
    }

    fn danger_named(&self, key: (char, u32), name: &str, act: Act, cx: &mut Context<Self>) -> Stateful<Div> {
        let asked = self.sure == Some(key);
        let label = if asked { t!("Remove {name} for good?") } else { t!("Remove").into() };
        button("xoa-bot", label, asked.then(tokens::danger)).on_click(cx.listener(move |this, _, _, cx| {
            if this.sure == Some(key) {
                return this.act(act.clone(), cx);
            }
            this.sure = Some(key);
            cx.notify();
        }))
    }
}
