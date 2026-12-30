//! Tạo bot mới: chọn một nghề có sẵn hoặc bắt đầu từ trang trắng.

use super::*;
use crate::ui::molecules::{face, field, segmented};
use x_agents_core::agents::{KINDS, Kind};
use x_agents_core::bots::{Bot, Face, templates};

pub(super) struct Making {
    template: &'static str,
    look: Face,
    name: Entity<TextInput>,
    purpose: Entity<TextArea>,
    agent: Kind,
    command: Entity<TextInput>,
    project: Option<PathBuf>,
}

/// Khung quanh một ô nhập nhiều dòng.
pub(super) fn area_box(area: Entity<TextArea>, rows: f32) -> Div {
    div()
        .min_h(px(rows * 20.))
        .px_2p5()
        .py_1p5()
        .rounded(tokens::radius())
        .border_1()
        .border_color(tokens::field_line())
        .bg(tokens::field())
        .child(area)
}

pub(super) fn labeled(label: &'static str, control: impl IntoElement) -> Div {
    div().flex().flex_col().gap_1p5().child(note(label)).child(control)
}

impl BotsPane {
    pub fn start_making(&mut self, cx: &mut Context<Self>) {
        let n = self.view.state.bots.len() as u8;
        self.making = Some(Making {
            template: "",
            look: Face { shape: n % 8, color: n % 8 },
            name: cx.new(|cx| TextInput::new(t!("Its name"), cx)),
            purpose: cx.new(|cx| TextArea::new(t!("What is it for? One or two sentences."), cx)),
            agent: Kind::Claude,
            command: cx.new(|cx| TextInput::new(t!("Same account as in Settings"), cx)),
            project: None,
        });
        self.scroll.set_offset(Point::default());
        self.plan = None;
        self.act_then(Act::Olds, cx, |this, said, _| {
            if let Said::Olds(all) = said {
                this.olds = all;
            }
        });
        cx.notify();
    }

    fn look_into(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.act_then(Act::Bring { folder: folder.clone(), dry: true }, cx, move |this, said, _| {
            if let Said::Plan(plan) = said {
                this.plan = Some((folder, plan));
            }
        });
    }

    fn pick_folder(&mut self, cx: &mut Context<Self>) {
        let options = PathPromptOptions { files: false, directories: true, multiple: false, prompt: None };
        let picked = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(folder) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |this, cx| this.look_into(folder, cx));
        })
        .detach();
    }

    /// Mang bot từ app khác sang: xem trước sẽ mang gì, rồi mới làm.
    fn render_bring(&self, cx: &mut Context<Self>) -> Div {
        let found = self.olds.iter().enumerate().map(|(i, old)| {
            let folder = old.folder.clone();
            let on = self.plan.as_ref().is_some_and(|(f, _)| *f == old.folder);
            button(("cu", i), format!("{} · {}", old.name, old.app), on.then(tokens::accent))
                .on_click(cx.listener(move |this, _, _, cx| this.look_into(folder.clone(), cx)))
        });
        let found: Vec<_> = found.collect();
        // Hộp chọn thư mục chỉ thấy máy đang ngồi.
        let here = self.whose.is_empty() || !self.around.machines.is_empty();
        let plan = self.plan.as_ref().map(|(folder, plan)| {
            let folder = folder.clone();
            let list = |name: &'static str, rows: &[(String, String)]| {
                let rows = rows.iter().map(|(what, to)| {
                    div()
                        .flex()
                        .gap_3()
                        .child(div().w(relative(0.45)).flex_none().child(what.clone()))
                        .child(note(to.clone()).flex_1().min_w_0())
                });
                div().flex().flex_col().gap_1().child(note(name).text_xs()).children(rows.collect::<Vec<_>>())
            };
            card()
                .p_4()
                .gap_3()
                .child(strong(plan.name.clone()))
                .child(list(t!("Comes over"), &plan.comes))
                .child(list(t!("Stays behind"), &plan.stays))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            button_if(!self.busy, "mang", t!("Bring it over"), Some(tokens::accent()))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.act_then(
                                        Act::Bring { folder: folder.clone(), dry: false },
                                        cx,
                                        |this, said, cx| {
                                            if let Said::Number(id) = said {
                                                (this.making, this.plan) = (None, None);
                                                cx.emit(BotsEvent::Made(id));
                                            }
                                        },
                                    );
                                })),
                        )
                        .child(button("thoi-mang", t!("Cancel"), None).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.plan = None;
                                cx.notify();
                            },
                        ))),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(Self::heading(
                t!("Or bring one from another app"),
                t!("From OpenClaw, Hermes or any folder with a SOUL.md. Nothing changes there, and you see what comes over first."),
            ))
            .child(div().flex().flex_wrap().items_center().gap_1p5().children(found).when(here, |d| {
                d.child(
                    button("chon-cu", t!("Choose a folder…"), None)
                        .on_click(cx.listener(|this, _, _, cx| this.pick_folder(cx))),
                )
            }))
            .children(plan)
    }

    pub(super) fn pick_template(&mut self, key: &'static str, cx: &mut Context<Self>) {
        let Some(making) = &mut self.making else { return };
        let found = templates::find(key);
        making.template = key;
        let (name, purpose) = found.as_ref().map_or(("", ""), |t| (t.name, t.about));
        if let Some(t) = &found {
            making.look = Face { shape: t.shape, color: t.color };
        }
        making.name.update(cx, |i, cx| i.set(name, cx));
        making.purpose.update(cx, |i, cx| i.set(purpose, cx));
        cx.notify();
    }

    fn make(&mut self, cx: &mut Context<Self>) {
        let Some(making) = &self.making else { return };
        let bot = Bot {
            name: making.name.read(cx).text().trim().into(),
            purpose: making.purpose.read(cx).text().trim().into(),
            template: making.template.into(),
            face: making.look,
            agent: making.agent,
            command: making.command.read(cx).text().trim().into(),
            project: making.project.clone(),
            ..Bot::default()
        };
        self.act_then(Act::New { bot: Box::new(bot) }, cx, |this, said, cx| {
            if let Said::Number(id) = said {
                this.making = None;
                cx.emit(BotsEvent::Made(id));
            }
        });
    }

    pub(super) fn agent_chips(
        &self,
        id: &'static str,
        now: Kind,
        cx: &mut Context<Self>,
        set: fn(&mut Self, Kind),
    ) -> Div {
        let all = segmented().children(KINDS.into_iter().map(|kind| {
            chip(SharedString::from(format!("{id}-{}", kind.name())), kind.label(), kind == now).on_click(
                cx.listener(move |this, _, _, cx| {
                    set(this, kind);
                    cx.notify();
                }),
            )
        }));
        div().flex().child(all)
    }

    /// Chọn dự án mà bot lo.
    pub(super) fn project_chips(
        &self,
        id: &'static str,
        now: Option<&PathBuf>,
        cx: &mut Context<Self>,
        set: fn(&mut Self, Option<PathBuf>),
    ) -> Div {
        let none = chip(SharedString::from(format!("{id}-khong")), t!("Any"), now.is_none()).on_click(
            cx.listener(move |this, _, _, cx| {
                set(this, None);
                cx.notify();
            }),
        );
        let all =
            segmented().child(none).children(self.projects.iter().enumerate().map(|(i, (_, name, path))| {
                let own = path.clone();
                chip(SharedString::from(format!("{id}-{i}")), name.clone(), now == Some(path)).on_click(
                    cx.listener(move |this, _, _, cx| {
                        set(this, Some(own.clone()));
                        cx.notify();
                    }),
                )
            }));
        div().flex().child(all)
    }

    pub(super) fn render_making(&mut self, cx: &mut Context<Self>) -> Div {
        let Some(making) = &self.making else { return div() };
        let chosen = making.template;
        let mut shelves: Vec<(&'static str, Vec<AnyElement>)> = Vec::new();
        for t in templates::all() {
            let key = t.key;
            let card = div()
                .id(key)
                .w(relative(0.49))
                .min_w(px(240.))
                .flex_1()
                .px_2p5()
                .py_2()
                .flex()
                .items_center()
                .gap_2p5()
                .rounded(tokens::radius())
                .border_1()
                .border_color(if chosen == key { tokens::accent() } else { tokens::soft_line() })
                .cursor_pointer()
                .hover(|s| s.bg(tokens::hover()))
                .child(face(Face { shape: t.shape, color: t.color }, 26.))
                .child(
                    div().flex_1().min_w_0().child(strong(t.name).truncate()).child(note(t.about).text_xs()),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let again = this.making.as_ref().is_some_and(|m| m.template == key);
                    this.pick_template(if again { "" } else { key }, cx);
                }))
                .into_any_element();
            match shelves.iter_mut().find(|(name, _)| *name == t.shelf) {
                Some((_, all)) => all.push(card),
                None => shelves.push((t.shelf, vec![card])),
            }
        }
        let shelves = shelves.into_iter().map(|(name, cards)| {
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(note(name).text_xs().pt_1())
                .child(div().flex().flex_wrap().gap_2().children(cards))
        });
        let ready = !making.name.read(cx).text().trim().is_empty() && !self.busy;
        let (agent, project) = (making.agent, making.project.clone());
        let form = card()
            .p_4()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap_3()
                    .child(face(making.look, 40.))
                    .child(div().flex_1().min_w_0().child(field(t!("Name"), making.name.clone()))),
            )
            .child(labeled(t!("What it is for"), area_box(making.purpose.clone(), 3.)))
            .child(labeled(
                t!("Agent"),
                self.agent_chips("moi", agent, cx, |this, kind| {
                    if let Some(m) = &mut this.making {
                        m.agent = kind;
                    }
                }),
            ))
            .when(!self.projects.is_empty(), |d| {
                d.child(labeled(
                    t!("Project it looks after"),
                    self.project_chips("du-an", project.as_ref(), cx, |this, path| {
                        if let Some(m) = &mut this.making {
                            m.project = path;
                        }
                    }),
                ))
            })
            .child(field(
                t!("Command, to use another account (for example claude-p)"),
                making.command.clone(),
            ))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(button_if(ready, "tao", t!("Create bot"), Some(tokens::accent())).on_click(
                        cx.listener(|this, _, _, cx| {
                            let named =
                                this.making.as_ref().map(|m| m.name.read(cx).text().trim().is_empty());
                            if named == Some(false) && !this.busy {
                                this.make(cx);
                            }
                        }),
                    ))
                    .child(button("thoi", t!("Cancel"), None).on_click(cx.listener(|this, _, _, cx| {
                        this.making = None;
                        cx.notify();
                    }))),
            );
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().flex().items_center().child(self.title(t!("New bot")).flex_1()).child(
                button("dan-bot", t!("Paste a copied bot"), None).on_click(cx.listener(|this, _, _, cx| {
                    let text = cx.read_from_clipboard().and_then(|c| c.text()).unwrap_or_default();
                    this.act_then(Act::Import { text }, cx, |this, said, cx| {
                        if let Said::Number(id) = said {
                            this.making = None;
                            cx.emit(BotsEvent::Made(id));
                        }
                    });
                })),
            ))
            .child(form)
            .child(self.render_bring(cx))
            .child(Self::heading(
                t!("Or start from a job"),
                t!("Fills in the form above and adds automations, switched off until you want them."),
            ))
            .children(shelves)
    }
}
