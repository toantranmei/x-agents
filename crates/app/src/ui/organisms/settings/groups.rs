//! Từng nhóm cài đặt và các dòng bên trong.

use super::{Group, List, PairRow, Section, SettingsPage};
use crate::layout::Pace;
use crate::links::Click;
use crate::root::meet::{table, verdict};
use crate::root::*;
use crate::shortcuts;
use crate::theme;
use crate::ui::atoms::*;
use crate::ui::molecules::*;
use crate::ui::tokens;
use gpui::{prelude::*, *};
use x_agents_core::agents;
use x_agents_core::fold::fold;
use x_agents_core::guide::GuideState;
use x_agents_lang::t;

impl Root {
    /// Mỗi chương trình một dòng: có chưa, đăng nhập chưa, và nút làm việc còn thiếu.
    fn tool_rows(&self, page: &SettingsPage, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let many = page.tools.len() > 1;
        let mut out = Vec::new();
        for (machine, tools) in &page.tools {
            let machine = *machine;
            let whose =
                self.host(machine).filter(|_| many).map(|h| format!("{} · ", h.name)).unwrap_or_default();
            for tool in tools {
                let name = tool.program.label();
                let state = match (tool.installed, tool.signed) {
                    (false, _) => t!("Not found on this machine"),
                    (true, Some(false)) => t!("Installed, not signed in"),
                    (true, Some(true)) => t!("Installed and signed in"),
                    (true, None) => t!("Installed"),
                };
                let newest = tool.version.as_ref().and_then(|own| {
                    let there = self.newest.all.get(tool.program.command())?;
                    x_agents_update::newest::is_later(there, own).then_some(there)
                });
                let state = match (&tool.version, newest) {
                    (Some(own), Some(there)) => format!("{state} · {own} · {}", t!("version {there} is out")),
                    (Some(own), None) => format!("{state} · {own}"),
                    _ => state.to_owned(),
                };
                let id = SharedString::from(format!("cong-cu-{machine}-{}", tool.program.command()));
                let run = |what: &str, label: String, line: String, main: bool, cx: &mut Context<Self>| {
                    let id = SharedString::from(format!("{id}-{what}"));
                    button(id, label.clone(), main.then(tokens::accent)).on_click(cx.listener(
                        move |this, _, w, cx| {
                            this.run_for_tool(machine, format!("{label} {name}"), line.clone(), w, cx)
                        },
                    ))
                };
                let act = match (tool.installed, &tool.install, &tool.login) {
                    (false, Some(line), _) => Some(run("cai", t!("Install").into(), line.clone(), true, cx)),
                    (false, None, _) => {
                        let page = tool.page.clone();
                        let open = button(id.clone(), t!("Open the download page"), None);
                        Some(open.on_click(move |_, _, cx| cx.open_url(&page)))
                    }
                    (true, _, Some(line)) if tool.signed != Some(true) => {
                        Some(run("vao", t!("Sign in").into(), line.clone(), tool.signed == Some(false), cx))
                    }
                    _ => None,
                };
                let renew = match (newest, &tool.update) {
                    (Some(_), Some(line)) => Some(run("moi", t!("Update").into(), line.clone(), true, cx)),
                    _ => None,
                };
                out.push(
                    setting_line(
                        name,
                        format!("{whose}{state}"),
                        div().flex().gap_2().children(act).children(renew),
                    )
                    .into_any_element(),
                );
            }
        }
        if !out.is_empty() {
            let again = button("do-lai", t!("Check again"), None)
                .on_click(cx.listener(|this, _, w, cx| this.look_at_tools(w, cx)));
            out.push(div().flex().child(again).into_any_element());
        }
        out
    }

    /// Mỗi agent một dòng, ghi rõ file nào sẽ được viết và ở máy nào.
    fn guide_rows(&self, page: &SettingsPage, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let many = page.guides.len() > 1;
        let mut out = Vec::new();
        for (machine, guides) in &page.guides {
            let machine = *machine;
            let whose =
                self.host(machine).filter(|_| many).map(|h| format!("{} · ", h.name)).unwrap_or_default();
            for guide in guides {
                let kind = guide.kind;
                let path = guide.path.display();
                let (about, action) = match guide.state {
                    GuideState::Absent => (t!("Will write {path}"), Some((t!("Install"), true))),
                    GuideState::Installed => (t!("Written to {path}"), Some((t!("Remove"), false))),
                    GuideState::Foreign => {
                        (t!("{path} was changed or written by something else, so it is left alone."), None)
                    }
                };
                let act = action.map(|(label, on)| {
                    let id = SharedString::from(format!("huong-dan-{machine}-{}", kind.name()));
                    button(id, label, None)
                        .on_click(cx.listener(move |this, _, w, cx| this.set_guide(machine, kind, on, w, cx)))
                });
                let line = setting_line(kind.label(), format!("{whose}{about}"), div().children(act));
                out.push(line.into_any_element());
            }
        }
        out
    }

    fn pair_rows(
        &self,
        list: List,
        rows: &[PairRow],
        add: &'static str,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let key = match list {
            List::Quick => "nhanh",
            List::Machines => "may",
        };
        let mut out: Vec<AnyElement> = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let remove = quiet_icon_button(format!("bo-{key}-{i}"), icon::CLOSE)
                .on_click(cx.listener(move |this, _, _, cx| this.remove_pair(list, i, cx)));
            let fast = (list == List::Machines).then(|| {
                chip(("nhanh", i), t!("Fast link"), row.fast)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_fast(i, cx)))
            });
            let end = div().flex().items_center().gap_1().children(fast).child(remove);
            out.push(pair_row(row.inputs[0].clone(), row.inputs[1].clone(), end).into_any_element());
        }
        let add = button(SharedString::from(format!("them-{key}")), add, None)
            .on_click(cx.listener(move |this, _, window, cx| this.add_pair(list, window, cx)));
        out.push(div().flex().child(add).into_any_element());
        out
    }

    fn meet_rows(&self, page: &SettingsPage, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let meet = &self.meet;
        let label = if meet.busy { t!("Pairing…") } else { t!("Pair") };
        let entry = div()
            .key_context("Search")
            .on_action(cx.listener(Self::meet_pair))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().max_w(px(340.)).child(page.code.clone()))
                    .child(
                        button_if(!meet.busy, "ghep", label, Some(tokens::accent()))
                            .flex_none()
                            .on_click(cx.listener(|this, _, w, cx| this.meet_pair(&Confirm, w, cx))),
                    ),
            )
            .children(meet.error.clone().map(|e| error(e).text_xs()));
        let mut rows = vec![entry.into_any_element()];
        for (i, peer) in meet.peers.iter().enumerate() {
            let step = meet.step.as_ref().filter(|(id, _)| *id == peer.id).map(|(_, text)| text.clone());
            let result = meet.results.get(&peer.id);
            let line = match (step, result) {
                (Some(step), _) => note(step),
                (None, Some(Ok(report))) => {
                    let tint = if report.direct.is_some() { tokens::good() } else { tokens::calling() };
                    div().text_color(tint).child(verdict(report))
                }
                (None, Some(Err(e))) => error(e.clone()),
                (None, None) => note(t!("Paired.")),
            };
            let full = result.and_then(|r| r.as_ref().ok()).map(table);
            let (look, again, gone) = (peer.clone(), peer.clone(), peer.id.clone());
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(glyph(icon::SCREEN, tokens::dim()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(peer.name.clone()))
                            .child(line.text_xs()),
                    )
                    .children(full.map(|text| {
                        chip(("chep-do", i), t!("Copy results"), false).flex_none().text_xs().on_click(
                            cx.listener(move |_, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                            }),
                        )
                    }))
                    .when(peer.desk, |d| {
                        d.child(
                            button(("mo-man-hinh", i), t!("Open screen"), Some(tokens::accent()))
                                .flex_none()
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.meet_look(look.clone(), cx)),
                                ),
                        )
                    })
                    .child(
                        button_if(meet.step.is_none(), ("do", i), t!("Measure"), None).flex_none().on_click(
                            cx.listener(move |this, _, w, cx| this.meet_measure(again.clone(), w, cx)),
                        ),
                    )
                    .child(
                        icon_button(format!("bo-ghep-{i}"), icon::CLOSE, t!("Remove this machine"))
                            .on_click(cx.listener(move |this, _, w, cx| this.meet_forget(&gone, w, cx))),
                    )
                    .into_any_element(),
            );
        }
        rows
    }

    /// Bộ khuyên dùng đứng riêng một hàng, ba lựa chọn còn lại chia đều hàng dưới.
    pub(crate) fn theme_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let pick = |id: &'static str, card: Stateful<Div>, cx: &mut Context<Self>| {
            card.on_click(cx.listener(move |this, _, w, cx| this.pick_theme(id, w, cx)))
        };
        let on = |id: &str| theme::chosen(&self.layout.theme) == id;
        let own = &theme::OWN;
        let own = pick(own.id, theme_banner(own, on(own.id)), cx);
        let light = pick(
            theme::LIGHT.id,
            theme_card(&[&theme::LIGHT], (theme::LIGHT.name)(), on(theme::LIGHT.id)),
            cx,
        );
        let dark =
            pick(theme::DARK.id, theme_card(&[&theme::DARK], (theme::DARK.name)(), on(theme::DARK.id)), cx);
        let both = theme_card(&[&theme::LIGHT, &theme::DARK], t!("System"), on(theme::AUTO));
        let both = pick(theme::AUTO, both, cx);
        let rest = div().flex().gap_3().child(light).child(dark).child(both);
        vec![div().flex().flex_col().gap_3().child(own).child(rest).into_any_element()]
    }

    pub(crate) fn font_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let size = self.layout.font_size;
        self.stepper(
            t!("Terminal text size"),
            "chu",
            format!("{size:.0}"),
            [size - 1., size + 1.],
            Self::zoom,
            cx,
        )
    }

    fn reading_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let now = self.layout.reading;
        let shown = format!("{:.0}%", now * 100.);
        let steps = [now - 0.1, now + 0.1];
        self.stepper(t!("Files and chats"), "doc", shown, steps, Self::zoom_reading, cx)
    }

    /// Những phông chữ đều nét đang có trong máy. Dấu nhắc nhiều biểu tượng cần một phông Nerd Font.
    fn family_row(&self, cx: &mut Context<Self>) -> AnyElement {
        const MOST: usize = 18;
        let fixed = |name: &String| {
            let low = name.to_lowercase();
            let known = [
                "menlo",
                "monaco",
                "consolas",
                "hack",
                "iosevka",
                "courier new",
                "fira code",
                "cascadia code",
            ];
            (known.contains(&low.as_str()) || low.contains(" mono") || low.contains("mono ") || low.ends_with("code"))
                && !low.starts_with('.')
                // Phông Nerd Font nào cũng kèm bản chữ thưa và bản không ghép nét, chọn vào là lệch cột.
                && !["propo", "prop", "caps", "slanted", " nl", "nfp", "emoji", "math", "light", "medium", "thin", "semibold", "extra"]
                    .iter()
                    .any(|skip| low.contains(skip))
        };
        static NAMES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
        let names = NAMES.get_or_init(|| {
            let mut all: Vec<String> = cx.text_system().all_font_names().into_iter().filter(fixed).collect();
            all.sort_by_key(|n| (!n.contains("Nerd"), n.to_lowercase()));
            all.dedup();
            all.truncate(MOST);
            all
        });
        let now = &self.layout.font;
        let pick = |id: SharedString, label: SharedString, name: String, cx: &mut Context<Self>| {
            let family =
                if name.is_empty() { tokens::mono().into() } else { SharedString::from(name.clone()) };
            chip(id, label, *now == name).font_family(family).on_click(cx.listener(move |this, _, w, cx| {
                this.layout.font = name.clone();
                this.changed(w, cx);
                cx.refresh_windows();
            }))
        };
        let mut all = vec![pick("phong-may".into(), t!("Default").into(), String::new(), cx)];
        all.extend(names.iter().map(|n| pick(format!("phong-{n}").into(), n.clone().into(), n.clone(), cx)));
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(t!("Terminal and code font"))
            .child(div().flex().flex_wrap().gap_1p5().children(all))
            .into_any_element()
    }

    fn language_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let chosen = x_agents_lang::chosen(&self.paths.home);
        let pick =
            |id: &'static str, name: SharedString, code: Option<&'static str>, cx: &mut Context<Self>| {
                chip(id, name, chosen.as_deref() == code)
                    .px_2p5()
                    .on_click(cx.listener(move |this, _, w, cx| this.use_language(code, w, cx)))
            };
        let system = x_agents_lang::ALL[x_agents_lang::of_system()].1;
        let mut all = vec![pick("ngon-ngu-may", t!("System ({system})").into(), None, cx)];
        all.extend(x_agents_lang::ALL.iter().map(|&(code, name)| pick(code, name.into(), Some(code), cx)));
        vec![div().flex().child(segmented().flex_wrap().children(all)).into_any_element()]
    }

    fn scale_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let scale = self.layout.scale;
        let now = format!("{:.0}%", scale * 100.);
        self.stepper(t!("Interface size"), "giao-dien", now, [scale - 0.1, scale + 0.1], Self::scale, cx)
    }

    fn stepper(
        &self,
        name: &'static str,
        id: &'static str,
        now: String,
        [less, more]: [f32; 2],
        set: fn(&mut Self, f32, &mut Window, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let step = |sign: &'static str, to: f32, cx: &mut Context<Self>| {
            let id = SharedString::from(format!("{id}{sign}"));
            chip(id, sign, false).px_2p5().on_click(cx.listener(move |this, _, w, cx| set(this, to, w, cx)))
        };
        div()
            .flex()
            .items_center()
            .child(div().flex_1().child(name))
            .child(
                segmented()
                    .child(step("−", less, cx))
                    .child(div().px_2().py_0p5().child(now))
                    .child(step("+", more, cx)),
            )
            .into_any_element()
    }

    fn key_rows(&self, page: &SettingsPage, wanted: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let changed = shortcuts::changed();
        let row = |s: &'static shortcuts::Shortcut| {
            let id = s.id;
            let recording = page.recording.as_ref().is_some_and(|(r, _)| *r == id);
            let keys = match shortcuts::hint(id) {
                _ if recording => t!("Press the new keys…").into(),
                Some(keys) => keys,
                None => t!("Not set").into(),
            };
            let why = page.key_error.as_ref().filter(|(at, _)| *at == id).map(|(_, why)| why.clone());
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().child((s.label)()).children(why.map(|w| error(w).text_xs())))
                .when(changed.contains_key(id), |d| {
                    d.child(
                        icon_button(format!("mac-dinh-{id}"), icon::RELOAD, t!("Back to the default keys"))
                            .on_click(cx.listener(move |this, _, _, cx| this.save_key(id, None, cx))),
                    )
                })
                .child(
                    chip(SharedString::from(format!("phim-{id}")), keys, true)
                        .px_2p5()
                        .on_click(cx.listener(move |this, _, w, cx| this.record_key(id, w, cx))),
                )
                .into_any_element()
        };
        shortcuts::ALL.iter().filter(|s| fold((s.label)()).contains(wanted)).map(row).collect()
    }

    /// Mọi nhóm, theo thứ tự hiện. `wanted` là chữ đang tìm, đã bỏ dấu.
    pub(super) fn setting_groups(
        &self,
        page: &SettingsPage,
        wanted: &str,
        cx: &mut Context<Self>,
    ) -> Vec<Group> {
        let system = if page.system_shell.is_empty() {
            t!("System shell").into()
        } else {
            t!("System shell ({})", page.system_shell)
        };
        let shell = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div().flex().child(
                    segmented()
                        .child(
                            chip("shell-may", system, !page.custom)
                                .px_2p5()
                                .on_click(cx.listener(|this, _, w, cx| this.use_custom_shell(false, w, cx))),
                        )
                        .child(
                            chip("shell-khac", t!("Another shell"), page.custom)
                                .px_2p5()
                                .on_click(cx.listener(|this, _, w, cx| this.use_custom_shell(true, w, cx))),
                        ),
                ),
            )
            .when(page.custom, |d| {
                d.child(page.shell.clone()).child(match &page.error {
                    Some(why) => error(why.clone()).text_xs(),
                    None => note(t!("Applies to terminals opened from now on. Open terminals keep \
                     their shell."))
                    .text_xs(),
                })
            })
            .when(!page.custom, |d| d.children(page.error.clone().map(|why| error(why).text_xs())));
        let agents = agents::KINDS.into_iter().zip(&page.agents).map(|(kind, input)| {
            setting_row(agent_mark(kind, 16.), kind.label(), input.clone()).into_any_element()
        });
        let pick = |id: &'static str, label: &'static str, chat: bool, cx: &mut Context<Self>| {
            chip(id, label, self.layout.chat == chat).px_2p5().on_click(cx.listener(move |this, _, w, cx| {
                this.layout.chat = chat;
                this.changed(w, cx);
            }))
        };
        let by = segmented().child(pick("bang-tm", "Terminal", false, cx)).child(pick(
            "bang-chat",
            "Chat",
            true,
            cx,
        ));
        let by = setting_line(t!("Open agents in"), t!("The chat icon in the menu always opens a chat."), by);
        let agents = agents.chain([by.into_any_element()]);
        let click = |id: &'static str, label: &'static str, click: Click, cx: &mut Context<Self>| {
            chip(id, label, self.layout.link_click == click).px_2p5().on_click(cx.listener(
                move |this, _, w, cx| {
                    this.layout.link_click = click;
                    this.changed(w, cx);
                },
            ))
        };
        let by_click = segmented()
            .child(click("bam-hoi", t!("Show choices"), Click::Ask, cx))
            .child(click("bam-mo", t!("Open it"), Click::Open, cx))
            .child(click("bam-giu", t!("Nothing"), Click::Held, cx));
        let inside = |id: &'static str, label: &'static str, inside: bool, cx: &mut Context<Self>| {
            chip(id, label, self.layout.links_inside == inside).px_2p5().on_click(cx.listener(
                move |this, _, w, cx| {
                    this.layout.links_inside = inside;
                    this.changed(w, cx);
                },
            ))
        };
        let by_browser = segmented()
            .child(inside("mo-ngoai", t!("System browser"), false, cx))
            .child(inside("mo-trong", t!("X Agents browser"), true, cx));
        let pace = |id: &'static str, label: &'static str, pace: Pace, cx: &mut Context<Self>| {
            chip(id, label, self.layout.scroll == pace).px_2p5().on_click(cx.listener(
                move |this, _, w, cx| {
                    this.layout.scroll = pace;
                    this.changed(w, cx);
                },
            ))
        };
        let by_pace = segmented()
            .child(pace("cuon-cham", t!("Slow"), Pace::Slow, cx))
            .child(pace("cuon-vua", t!("Normal"), Pace::Normal, cx))
            .child(pace("cuon-nhanh", t!("Fast"), Pace::Fast, cx));
        let link_rows = vec![
            setting_line(
                t!("Clicking a link"),
                t!("{} always opens it. Add Shift for the second choice.", crate::links::keys(false)),
                by_click,
            )
            .into_any_element(),
            setting_line(
                t!("Open web pages in"),
                t!("Without the browser plugin, the X Agents browser is a live picture of Chrome."),
                by_browser,
            )
            .into_any_element(),
        ];
        let keys = t!("Shortcuts");
        let whole = fold(keys).contains(wanted);
        let group = |section, title, about, words, rows| Group { section, title, about, words, rows };
        let mut all = vec![
            group(
                Section::Look,
                t!("Language"),
                t!("Applies right away. Agents and your own commands keep their language."),
                "ngôn ngữ tiếng việt tiếng anh language english vietnamese",
                self.language_rows(cx),
            ),
            group(
                Section::Look,
                t!("Colors"),
                t!("Applies right away to the app and terminals. Running programs may \
                 need a restart to follow."),
                "theme sáng tối xưởng nền giao diện light dark appearance",
                self.theme_rows(cx),
            ),
            group(
                Section::Look,
                t!("Size"),
                t!("Terminals and reading each have their own text size. Interface size \
                 scales everything."),
                t!("font cỡ chữ terminal phóng to thu nhỏ zoom scale"),
                vec![self.font_row(cx), self.reading_row(cx), self.scale_row(cx), self.family_row(cx)],
            ),
            group(
                Section::Terminal,
                t!("Terminal shell"),
                t!("The program that takes commands in each new terminal."),
                "zsh bash fish powershell pwsh cmd wsl",
                vec![shell.into_any_element()],
            ),
            group(
                Section::Terminal,
                t!("Scrolling"),
                t!("How far a turn of the wheel or a swipe moves the terminal."),
                "scroll wheel trackpad speed cuộn lăn chuột tốc độ",
                vec![setting_line(t!("Scroll speed"), "", by_pace).into_any_element()],
            ),
            group(
                Section::Terminal,
                t!("Links and file paths"),
                t!("Web addresses and files that programs print, in terminals and chats."),
                "link url path click browser liên kết đường dẫn bấm trình duyệt",
                link_rows,
            ),
            group(
                Section::Terminal,
                t!("Quick commands"),
                t!("Shown in the + menu; choosing one runs it in a new tab."),
                "command menu",
                self.pair_rows(List::Quick, &page.quick, t!("Add command"), cx),
            ),
            group(
                Section::Agent,
                t!("Agent commands"),
                t!("The command that opens each agent; add options or use an alias. Leave \
                 it empty to hide the agent from the menu."),
                "claude codex cursor lệnh alias command",
                agents.collect(),
            ),
            group(
                Section::Agent,
                t!("Programs X Agents works with"),
                t!(
                    "Install runs the official command in a terminal, so you see what it does. GitHub CLI is \
                 for pull requests, issues and CI."
                ),
                "cài install gh github git claude codex cursor đăng nhập sign in login",
                self.tool_rows(page, cx),
            ),
            group(
                Section::Agent,
                t!("Teach agents the x-agents command"),
                t!("So they open other agents, make worktrees and use the browser the right way. Claude \
                 already knows. Codex and Cursor only read a file in your home folder, written when you \
                 choose Install and kept up to date after that."),
                "skill hướng dẫn guide worktree codex cursor instructions",
                self.guide_rows(page, cx),
            ),
            group(
                Section::Agent,
                t!("While an agent is working"),
                t!("Only prevents automatic sleep. The screen still turns off, and \
                 closing the lid still sleeps."),
                "ngủ thức pin sleep awake battery",
                vec![
                    div()
                        .flex()
                        .child(
                            segmented()
                                .child(
                                    chip("thuc", t!("Keep awake"), page.awake == Some(true))
                                        .px_2p5()
                                        .on_click(cx.listener(|this, _, w, cx| this.set_awake(true, w, cx))),
                                )
                                .child(
                                    chip("ngu", t!("Allow sleep"), page.awake == Some(false))
                                        .px_2p5()
                                        .on_click(cx.listener(|this, _, w, cx| this.set_awake(false, w, cx))),
                                ),
                        )
                        .into_any_element(),
                ],
            ),
            group(
                Section::Notify,
                t!("Notifications"),
                t!("When an agent finishes or needs an answer while you are not looking at it."),
                t!("notification báo alert"),
                vec![
                    div()
                        .flex()
                        .child(
                            segmented()
                                .child(
                                    chip("bao", t!("Notify through the system"), self.layout.notify)
                                        .px_2p5()
                                        .on_click(cx.listener(|this, _, w, cx| {
                                            this.layout.notify = true;
                                            this.changed(w, cx);
                                        })),
                                )
                                .child(
                                    chip("im", t!("Only show a dot in the app"), !self.layout.notify)
                                        .px_2p5()
                                        .on_click(cx.listener(|this, _, w, cx| {
                                            this.layout.notify = false;
                                            this.changed(w, cx);
                                        })),
                                ),
                        )
                        .into_any_element(),
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap_2()
                        .when(self.layout.notify, |d| {
                            d.child(button("thu-bao", t!("Send a test notification"), None).on_click(
                                |_, _, cx| {
                                    crate::bell::ask();
                                    crate::bell::ring(
                                        "thu".into(),
                                        "X Agents".into(),
                                        t!("Notifications work. Click one to go to its agent.").into(),
                                        cx,
                                    );
                                },
                            ))
                        })
                        .when(self.layout.notify && crate::bell::is_blocked(), |d| {
                            d.child(note(t!("macOS has not allowed X Agents to send notifications."))).child(
                                button("mo-bao", t!("Open System Settings"), Some(tokens::accent()))
                                    .on_click(|_, _, cx| cx.open_url(crate::bell::SWITCH)),
                            )
                        })
                        .into_any_element(),
                ],
            ),
            group(
                Section::Keys,
                keys,
                t!("Click a shortcut and press the new keys. Esc cancels, Backspace clears it."),
                // Tìm theo tên việc thì chỉ hiện những dòng khớp.
                if whole { "" } else { "*" },
                self.key_rows(page, if whole { "" } else { wanted }, cx),
            ),
            group(
                Section::Remote,
                t!("Connect to another machine"),
                t!("Open this same page on the other machine, let other machines connect \
                 to it, then enter its code here. Mac, Windows and Linux can all connect to each \
                 other, with no VPN or open ports."),
                "windows mac linux pair ghép mã remote từ xa parsec điều khiển control code",
                self.meet_rows(page, cx),
            ),
        ];
        #[cfg(target_os = "macos")]
        all.extend(self.permit_groups(page, cx));
        all.extend(self.login_groups(page, cx));
        all.extend(self.home_groups(page, cx));
        all.extend([
            group(
                Section::Remote,
                t!("Connect over SSH"),
                t!("Uses your existing SSH keys, good for servers. The app copies the \
                 x-agents command to that machine (~/.x-agents/bin). The fast link \
                 (experimental) uses UDP and suits weak networks; if blocked, it falls back to \
                 SSH. The app connects when you leave settings."),
                "ssh remote quic udp server máy chủ",
                self.pair_rows(List::Machines, &page.machines, t!("Add machine"), cx),
            ),
            group(
                Section::Remote,
                t!("Remote screen: keyboard and mouse"),
                t!("Turn on input methods on the Windows machine: X Agents sends keys, \
                 not finished text."),
                "phím command ctrl windows cuộn chuột tab unikey keyboard mouse scroll",
                self.hand_rows(cx),
            ),
            group(
                Section::Remote,
                t!("Remote screen: clipboard"),
                t!("Text and images cross by themselves. Files are sent when you paste; \
                 files copied over there show a Download button."),
                "clipboard copy paste hình ảnh file image",
                self.copy_rows(cx),
            ),
            group(
                Section::Remote,
                t!("Remote screen: the other machine"),
                t!("Speakers and resolution go back to normal when you stop watching."),
                "khoá lock loa âm thanh tiếng vẽ thẳng độ trễ sound speaker latency",
                self.home_rows(cx),
            ),
        ]);
        all.extend(self.about_groups(cx));
        all
    }
}
