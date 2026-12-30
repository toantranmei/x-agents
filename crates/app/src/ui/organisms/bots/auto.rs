//! Việc tự động của một bot: danh sách, và khung tạo hay sửa.

use super::make::{area_box, labeled};
use super::*;
use crate::ui::molecules::{field, pill, segmented};
use x_agents_core::bots::when::{self, stamp};
use x_agents_core::bots::{Bot, GITHUB_EVENTS, Job, Place, Routine, Rule, RunState, Trigger};

#[derive(Clone, Copy, PartialEq)]
enum What {
    Ask,
    Shell,
    Say,
}

#[derive(Clone, Copy, PartialEq)]
enum Start {
    Every,
    At,
    Hub,
    Hook,
}

/// Đang tạo hoặc sửa một việc.
pub(super) struct Form {
    base: Routine,
    what: What,
    start: Start,
    text: Entity<TextArea>,
    name: Entity<TextInput>,
    time: Entity<TextInput>,
    repo: Entity<TextInput>,
    check: Entity<TextInput>,
    event: &'static str,
    home: bool,
    /// Việc không của bot nào thì chạy ở dự án này.
    folder: Option<PathBuf>,
}

const TIMES: [&str; 4] = ["weekdays 9:00", "daily 9:00", "weekly monday 9:00", "hourly"];

fn run_look(state: RunState) -> (&'static str, Hsla) {
    match state {
        RunState::Running => (t!("Running"), tokens::busy()),
        RunState::Done => (t!("Done"), tokens::good()),
        RunState::Failed => (t!("Failed"), tokens::danger()),
        RunState::Skipped => (t!("Skipped"), tokens::dim()),
        RunState::Stopped => (t!("Stopped"), tokens::dim()),
    }
}

/// Lịch viết cho người đọc.
fn cron_words(cron: &str) -> String {
    let parts: Vec<&str> = cron.split(' ').collect();
    let [m, h, day, month, week] = parts[..] else { return cron.into() };
    let clock = || Some(format!("{:02}:{:02}", h.parse::<u32>().ok()?, m.parse::<u32>().ok()?));
    let days = [
        t!("Sunday"),
        t!("Monday"),
        t!("Tuesday"),
        t!("Wednesday"),
        t!("Thursday"),
        t!("Friday"),
        t!("Saturday"),
        t!("Sunday"),
    ];
    match (clock(), day, month, week) {
        (None, "*", "*", "*") if h == "*" && m.parse::<u32>().is_ok() => t!("Every hour").into(),
        (Some(at), "*", "*", "*") => t!("Every day at {at}"),
        (Some(at), "*", "*", "1-5") => t!("Weekdays at {at}"),
        (Some(at), "*", "*", w) => match w.parse::<usize>().ok().and_then(|w| days.get(w)) {
            Some(day) => t!("Every {day} at {at}"),
            None => cron.into(),
        },
        _ => cron.into(),
    }
}

fn event_words(event: &str) -> &'static str {
    match event {
        "pr_opened" => t!("a pull request is opened"),
        "pr_merged" => t!("a pull request is merged"),
        "pr_closed" => t!("a pull request is closed"),
        "pr_labeled" => t!("a pull request gets a label"),
        "pr_conflicted" => t!("a pull request has conflicts"),
        "review_requested" => t!("my review is requested"),
        "review" => t!("someone reviews"),
        "comment" => t!("someone comments"),
        "ci_failed" => t!("checks fail"),
        "ci_passed" => t!("checks pass"),
        "ci_finished" => t!("checks finish"),
        "issue_opened" => t!("an issue is opened"),
        "issue_closed" => t!("an issue is closed"),
        "issue_labeled" => t!("an issue gets a label"),
        _ => t!("a release is published"),
    }
}

fn trigger_words(trigger: &Trigger) -> String {
    match trigger {
        Trigger::Cron(cron) => cron_words(cron),
        Trigger::At(at) => t!("Once at {}", stamp(*at)),
        Trigger::Hub(rule) => {
            let repo = if rule.repo.is_empty() { t!("(no repository yet)") } else { &rule.repo };
            t!("When {} in {repo}", event_words(&rule.event))
        }
        Trigger::Hook => t!("When its web address is called").into(),
    }
}

impl BotsPane {
    fn open_form(&mut self, base: Routine, cx: &mut Context<Self>) {
        let (start, time, rule) = match base.triggers.first() {
            Some(Trigger::At(at)) => (Start::At, stamp(*at), None),
            Some(Trigger::Hub(rule)) => (Start::Hub, String::new(), Some(rule.clone())),
            Some(Trigger::Hook) => (Start::Hook, String::new(), None),
            Some(Trigger::Cron(cron)) => (Start::Every, cron.clone(), None),
            None => (Start::Every, TIMES[0].into(), None),
        };
        let what = match base.job {
            Job::Ask(_) => What::Ask,
            Job::Shell(_) => What::Shell,
            Job::Say(_) => What::Say,
        };
        let input = |hint: &'static str, text: &str, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut input = TextInput::new(hint, cx);
                input.set(text, cx);
                input
            })
        };
        let event = rule.as_ref().and_then(|r| GITHUB_EVENTS.iter().find(|(n, _)| *n == r.event));
        let text = base.job.text().to_owned();
        self.form = Some(Form {
            what,
            start,
            text: cx.new(|cx| {
                let mut area = TextArea::new(t!("What should happen? Write it so it stands alone."), cx);
                area.set(&text, cx);
                area
            }),
            name: input(t!("Name, optional"), &base.name, cx),
            time: input(t!("weekdays 9:00, or five cron fields"), &time, cx),
            repo: input(t!("owner/repository"), &rule.map(|r| r.repo).unwrap_or_default(), cx),
            check: input(t!("Optional, for example: ./has-news.sh"), &base.check, cx),
            event: event.map_or("ci_failed", |e| e.0),
            home: base.place == Place::Home,
            folder: match &base.place {
                Place::Folder(path) => Some(path.clone()),
                _ => None,
            },
            base,
        });
        cx.notify();
    }

    fn save_form(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.form else { return };
        let read = |i: &Entity<TextInput>| i.read(cx).text().trim().to_owned();
        let text = form.text.read(cx).text().trim().to_owned();
        let time = read(&form.time);
        let trigger = match form.start {
            Start::Every => when::normal(&time).map(Trigger::Cron),
            Start::At => when::moment(&time, x_agents_core::status::now()).map(Trigger::At),
            Start::Hook => Ok(Trigger::Hook),
            Start::Hub => {
                // Giữ những bộ lọc đặt từ dòng lệnh mà khung này không có chỗ hiện.
                let old = form.base.triggers.iter().find_map(|t| match t {
                    Trigger::Hub(rule) if rule.event == form.event => Some(rule.clone()),
                    _ => None,
                });
                let rule =
                    Rule { event: form.event.into(), repo: read(&form.repo), ..old.unwrap_or_default() };
                Rule::read(&rule.show()).map(Trigger::Hub)
            }
        };
        let trigger = match trigger {
            Ok(trigger) => trigger,
            Err(e) => return cx.emit(BotsEvent::Say(e)),
        };
        let mut triggers = vec![trigger];
        triggers.extend(form.base.triggers.iter().skip(1).cloned());
        let routine = Routine {
            name: read(&form.name),
            job: match form.what {
                What::Ask => Job::Ask(text),
                What::Shell => Job::Shell(text),
                What::Say => Job::Say(text),
            },
            triggers,
            check: read(&form.check),
            place: match (&form.base.place, form.home) {
                _ if form.base.bot.is_none() && form.folder.is_some() => {
                    Place::Folder(form.folder.clone().unwrap_or_default())
                }
                (_, true) => Place::Home,
                (Place::Home, false) => Place::Fresh,
                (other, false) => other.clone(),
            },
            on: true,
            ..form.base.clone()
        };
        self.act_then(Act::RoutineSave { routine: Box::new(routine) }, cx, |this, _, _| this.form = None);
    }

    pub(super) fn render_autos(&mut self, bot: &Bot, cx: &mut Context<Self>) -> Div {
        if self.form.is_some() {
            return self.render_form(cx);
        }
        let view = self.view.clone();
        let id = bot.id;
        let all: Vec<&Routine> = view.state.routines.iter().filter(|r| r.bot == Some(id)).collect();
        let hub = !view.hub.is_empty()
            && all.iter().any(|r| r.on && r.triggers.iter().any(|t| matches!(t, Trigger::Hub(_))));
        let rows: Vec<_> = all.iter().map(|r| self.render_auto(r, cx)).collect();
        let none = rows.is_empty();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_end()
                    .justify_between()
                    .gap_2()
                    .child(
                        Self::heading(
                            t!("Automations"),
                            t!("They run while this machine is awake. Each run uses your agent's limit, except plain commands."),
                        )
                        .flex_1(),
                    )
                    .child(button("them-viec", t!("New automation"), Some(tokens::accent())).on_click(cx.listener(
                        move |this, _, _, cx| {
                            let base = Routine { bot: Some(id), on: true, no_overlap: true, ..Routine::default() };
                            this.open_form(base, cx);
                        },
                    ))),
            )
            .when(hub, |d| d.child(error(view.hub.clone()).text_xs()))
            .when(!none, |d| d.child(card().children(rows)))
            .when(none, |d| d.child(note(t!("None yet. You can also ask the bot for one in its chat."))))
    }

    /// Việc tự động của dự án, không qua bot nào.
    pub(super) fn render_loose(&mut self, cx: &mut Context<Self>) -> Div {
        if self.form.is_some() {
            return self.render_form(cx);
        }
        let view = self.view.clone();
        let all: Vec<&Routine> = view.state.routines.iter().filter(|r| r.bot.is_none()).collect();
        let rows: Vec<_> = all.iter().map(|r| self.render_auto(r, cx)).collect();
        let first = self.projects.first().map(|p| p.2.clone());
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap_2()
                    .child(
                        Self::heading(
                            t!("Automations without a bot"),
                            t!("A command or a fresh agent in one of your projects."),
                        )
                        .flex_1(),
                    )
                    .children(first.map(|folder| {
                        button("viec-du-an", t!("New automation"), None).on_click(cx.listener(
                            move |this, _, _, cx| {
                                let place = Place::Folder(folder.clone());
                                this.open_form(
                                    Routine { on: true, no_overlap: true, place, ..Routine::default() },
                                    cx,
                                );
                            },
                        ))
                    })),
            )
            .when(!rows.is_empty(), |d| d.child(card().children(rows)))
    }

    fn render_auto(&mut self, r: &Routine, cx: &mut Context<Self>) -> Div {
        let id = r.id;
        let open = self.open.contains(&('a', id));
        let when: Vec<String> = r.triggers.iter().map(trigger_words).collect();
        let next = r.next.filter(|_| r.on).map(|n| t!(" · next {}", stamp(n))).unwrap_or_default();
        let last = r.runs.last().map(|l| run_look(l.state));
        let (base, on) = (r.clone(), r.on);
        let needs_repo = r.triggers.iter().any(|t| matches!(t, Trigger::Hub(rule) if rule.repo.is_empty()));
        let line = div()
            .id(("tu-dong", id))
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .gap_2p5()
            .cursor_pointer()
            .hover(|s| s.bg(tokens::hover()))
            .child(check_box(("bat", id), on).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                // Mẫu chưa biết kho nào: mở khung để điền thay vì báo lỗi.
                if !on && needs_repo {
                    return this.open_form(base.clone(), cx);
                }
                this.act(Act::RoutineOn { id, on: !on }, cx);
            })))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(!on, |d| d.text_color(tokens::dim()))
                    .child(div().truncate().child(r.name.clone()))
                    .child(note(format!("{}{next}", when.join(", "))).text_xs().truncate()),
            )
            .children(last.map(|(name, tint)| pill(name, tint)))
            .child(icon_button(format!("chay-{id}"), icon::PLAY, t!("Run now")).on_click(cx.listener(
                move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.act(Act::RoutineRun { id }, cx);
                },
            )))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(('a', id), cx)));
        div().flex().flex_col().child(line).when(open, |d| d.child(self.render_auto_inside(r, cx)))
    }

    fn render_auto_inside(&mut self, r: &Routine, cx: &mut Context<Self>) -> Div {
        let id = r.id;
        let base = r.clone();
        let address = r.triggers.contains(&Trigger::Hook).then(|| format!("{}{}", self.view.hooks, r.hook));
        let runs = r.runs.iter().rev().take(10).map(|run| {
            let (name, tint) = run_look(run.state);
            let (term, number) = (run.term, run.id);
            let took = run.ended.filter(|e| *e > run.at + 1).map(|e| crate::launcher::lasted(e - run.at));
            div()
                .id(("lan", number))
                .py_1()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .child(note(stamp(run.at)).flex_none())
                .child(pill(name, tint))
                .children(took.map(|t| note(t).flex_none()))
                .child(div().flex_1().min_w_0().truncate().child(if run.note.is_empty() {
                    run.why.clone()
                } else {
                    run.note.clone()
                }))
                .when(run.state == RunState::Running, |d| {
                    d.child(icon_button(format!("ngung-{number}"), icon::STOP, t!("Stop")).on_click(
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.act(Act::RoutineStop { id, run: number }, cx);
                        }),
                    ))
                })
                .when_some(term, |d, term| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(tokens::hover()))
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(BotsEvent::Chat(term))))
                })
        });
        let runs: Vec<_> = runs.collect();
        div()
            .pl(px(36.))
            .pr_3()
            .pb_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_xs().child(r.job.text().to_owned()))
            .children(address.map(|url| {
                let copied = url.clone();
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .child(div().flex_1().min_w_0().truncate().font_family(tokens::mono()).child(url))
                    .child(icon_button(format!("chep-{id}"), icon::COPY, t!("Copy the address")).on_click(
                        move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone())),
                    ))
                    .child(
                        icon_button(format!("khoa-{id}"), icon::RELOAD, t!("Make a new address")).on_click(
                            cx.listener(move |this, _, _, cx| this.act(Act::RoutineKey { id }, cx)),
                        ),
                    )
            }))
            .children(runs)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button(("sua", id), t!("Edit"), None)
                            .on_click(cx.listener(move |this, _, _, cx| this.open_form(base.clone(), cx))),
                    )
                    .child(self.danger(
                        ('r', id),
                        t!("Delete"),
                        t!("Delete it?"),
                        Act::RoutineRemove { id },
                        cx,
                    )),
            )
    }

    fn render_form(&mut self, cx: &mut Context<Self>) -> Div {
        let Some(form) = &self.form else { return div() };
        let what = [
            (
                What::Ask,
                if self.form.as_ref().is_some_and(|f| f.base.bot.is_none()) {
                    t!("Ask an agent")
                } else {
                    t!("Ask the bot")
                },
                t!("An agent turn, in its own chat"),
            ),
            (What::Shell, t!("Run a command"), t!("No agent, costs nothing")),
            (What::Say, t!("Send me a message"), t!("Word for word, on Telegram")),
        ];
        let about = what.iter().find(|w| w.0 == form.what).map_or("", |w| w.2);
        let loose = form.base.bot.is_none();
        // Không có bot thì không có ai để nhắn.
        let what = what.into_iter().filter(|w| !(loose && w.0 == What::Say));
        let whats = segmented().children(what.map(|(what, name, _)| {
            chip(name, name, form.what == what).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(form) = &mut this.form {
                    form.what = what;
                }
                cx.notify();
            }))
        }));
        let starts = [
            (Start::Every, t!("On a schedule")),
            (Start::At, t!("Once")),
            (Start::Hub, t!("On GitHub")),
            (Start::Hook, t!("Web call")),
        ];
        let start = segmented().children(starts.into_iter().map(|(start, name)| {
            chip(name, name, form.start == start).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(form) = &mut this.form {
                    form.start = start;
                    let text = if start == Start::At { "2h" } else { TIMES[0] };
                    form.time.clone().update(cx, |i, cx| i.set(text, cx));
                }
                cx.notify();
            }))
        }));
        let detail = match form.start {
            Start::Every => {
                let ready = TIMES.map(|time| {
                    let shown = when::normal(time).map_or_else(|_| time.into(), |c| cron_words(&c));
                    chip(time, shown, form.time.read(cx).text() == time).on_click(cx.listener(
                        move |this, _, _, cx| {
                            if let Some(form) = &this.form {
                                form.time.clone().update(cx, |i, cx| i.set(time, cx));
                            }
                            cx.notify();
                        },
                    ))
                });
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().flex().child(segmented().children(ready)))
                    .child(form.time.clone())
            }
            Start::At => div()
                .flex()
                .flex_col()
                .gap_1()
                .child(form.time.clone())
                .child(note(t!("45m, 2h, 3d, or a time like 2026-12-31 09:00")).text_xs()),
            Start::Hub => {
                let now = form.event;
                let all = GITHUB_EVENTS.iter().map(|(name, _)| {
                    chip(*name, event_words(name), *name == now).on_click(cx.listener(
                        move |this, _, _, cx| {
                            if let Some(form) = &mut this.form {
                                form.event = name;
                            }
                            cx.notify();
                        },
                    ))
                });
                let all: Vec<_> = all.collect();
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(segmented().children(all))
                    .child(form.repo.clone())
                    .child(
                        note(t!("Checked once a minute with the GitHub CLI signed in on this machine."))
                            .text_xs(),
                    )
            }
            Start::Hook => div().child(
                note(t!(
                    "After saving, open it to copy the address. Only programs on this machine can call it."
                ))
                .text_xs(),
            ),
        };
        let home = form.home;
        let is_ask = form.what == What::Ask && !loose;
        let folder = form.folder.clone();
        let ready = !form.text.read(cx).text().trim().is_empty() && !self.busy;
        card()
            .p_4()
            .gap_3()
            .child(strong(if form.base.id == 0 { t!("New automation") } else { t!("Edit automation") }))
            .child(labeled(
                t!("What"),
                div().flex().flex_col().gap_1().child(div().flex().child(whats)).child(note(about).text_xs()),
            ))
            .child(area_box(form.text.clone(), 4.))
            .when(loose, |d| {
                let all = self.projects.iter().enumerate().map(|(i, (_, name, path))| {
                    let own = path.clone();
                    chip(("o-dau", i), name.clone(), folder.as_ref() == Some(path)).on_click(cx.listener(
                        move |this, _, _, cx| {
                            if let Some(form) = &mut this.form {
                                form.folder = Some(own.clone());
                            }
                            cx.notify();
                        },
                    ))
                });
                let all: Vec<_> = all.collect();
                d.child(labeled(t!("Where"), div().flex().child(segmented().children(all))))
            })
            .child(labeled(t!("When"), div().flex().child(start)))
            .child(detail)
            .when(is_ask, |d| {
                d.child(
                    div()
                        .id("vao-chinh")
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .child(check_box("o-chinh", home))
                        .child(t!("Run in its main chat, instead of a new chat each time"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(form) = &mut this.form {
                                form.home = !form.home;
                            }
                            cx.notify();
                        })),
                )
            })
            .child(field(t!("Name"), form.name.clone()))
            .when(form.start == Start::Every, |d| {
                d.child(field(t!("Only when this command succeeds"), form.check.clone()))
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button_if(ready, "luu-viec", t!("Save and turn on"), Some(tokens::accent()))
                            .on_click(cx.listener(|this, _, _, cx| this.save_form(cx))),
                    )
                    .child(button("thoi-viec", t!("Cancel"), None).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.form = None;
                            cx.notify();
                        },
                    ))),
            )
    }
}
