//! Trang Tài khoản: GitHub và GitLab trên từng máy, và dự án nào dùng tài khoản nào.

use super::{Group, Section, SettingsPage};
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::*;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_core::forges::{Account, Deed, Desk, FORGES, Forge, Login, Tie};
use x_agents_core::proto::Project;
use x_agents_core::scope::machine_of_path;
use x_agents_lang::t;

impl Root {
    pub(super) fn login_groups(&self, page: &SettingsPage, cx: &mut Context<Self>) -> Vec<Group> {
        let about = |forge| match forge {
            Forge::GitHub => {
                t!("Kept by GitHub CLI (gh) on each machine. X Agents does not store your \
                 password or token.")
            }
            Forge::GitLab => t!("Kept by GitLab CLI (glab) on each machine."),
        };
        let mut all: Vec<Group> = FORGES
            .into_iter()
            .map(|forge| Group {
                section: Section::Logins,
                title: forge.label(),
                about: about(forge),
                words: "github gitlab gh glab tài khoản account login đăng nhập đăng xuất token",
                rows: self.forge_rows(page, forge, cx),
            })
            .collect();
        all.push(Group {
            section: Section::Logins,
            title: t!("Which account each project uses"),
            about: t!(
                "Terminals, chats, bots and git over https in that project use the chosen account. The \
                 other projects are not affected, and nothing is switched for the whole machine. New \
                 terminals pick it up; the ones already open keep the old one."
            ),
            words: "github gitlab dự án project tài khoản account",
            rows: self.project_logins(page, cx),
        });
        all
    }

    fn forge_rows(&self, page: &SettingsPage, forge: Forge, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let many = page.logins.len() > 1;
        let mut out: Vec<AnyElement> = Vec::new();
        out.extend(page.login_error.clone().map(|why| error(why).text_xs().into_any_element()));
        if page.logins.is_empty() {
            out.push(note(t!("Looking…")).into_any_element());
        }
        for (machine, desks) in &page.logins {
            let machine = *machine;
            let Some(desk) = desks.iter().find(|d| d.forge == forge) else { continue };
            let whose = self.host(machine).filter(|_| many).map(|h| h.name.clone());
            for (i, one) in desk.accounts.iter().enumerate() {
                out.push(self.login_row(page, machine, i, one, whose.as_deref(), cx));
            }
            out.push(self.desk_foot(machine, desk, whose, cx));
        }
        out
    }

    fn login_row(
        &self,
        page: &SettingsPage,
        machine: u16,
        i: usize,
        one: &Account,
        whose: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let login = &one.login;
        let users = self.projects.iter().filter(|p| machine_of_path(&p.path) == machine);
        let users = users.filter(|p| p.logins.contains(login)).count();
        let mut about: Vec<String> = whose.map(str::to_owned).into_iter().collect();
        if login.host != login.forge.home() {
            about.push(login.host.clone());
        }
        if one.active {
            about.push(t!("used wherever nothing else is chosen").into());
        }
        if users > 0 {
            about.push(if users == 1 {
                t!("used by 1 project").into()
            } else {
                t!("used by {users} projects")
            });
        }
        if let Some(name) = &one.env {
            about.push(t!("comes from the variable {name}, change it where you set it"));
        }
        let id =
            |what: &str| SharedString::from(format!("tk-{what}-{machine}-{}-{i}", login.forge.command()));
        let act =
            |what: &str, label: &'static str, deed: Deed, tint: Option<Hsla>, cx: &mut Context<Self>| {
                let login = login.clone();
                button(id(what), label, tint).on_click(cx.listener(move |this, _, w, cx| {
                    this.login_do(machine, login.clone(), deed.clone(), w, cx)
                }))
            };
        let sure = page.leaving.as_ref() == Some(&(machine, login.clone()));
        let own = one.env.is_none();
        let can_prefer = own && !one.active && one.trouble.is_none() && login.forge == Forge::GitHub;
        let end = div()
            .flex()
            .gap_2()
            .when(can_prefer, |d| d.child(act("chung", t!("Make default"), Deed::Prefer, None, cx)))
            .when(own, |d| {
                let label = if sure { t!("Press again to sign out") } else { t!("Sign out") };
                d.child(act("ra", label, Deed::SignOut, sure.then(tokens::danger), cx))
            });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(dot(if one.trouble.is_some() { tokens::danger() } else { tokens::good() }))
            .child(
                div()
                    .flex_1()
                    .min_w(px(180.))
                    .child(strong(login.user.clone()))
                    .when(!about.is_empty(), |d| d.child(note(about.join(" · ")).text_xs()))
                    .children(one.trouble.clone().map(|why| error(why).text_xs())),
            )
            .child(end)
            .into_any_element()
    }

    /// Cuối danh sách của mỗi máy: thêm tài khoản, hoặc cài công cụ trước đã.
    fn desk_foot(
        &self,
        machine: u16,
        desk: &Desk,
        whose: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = desk.forge.command();
        let id = SharedString::from(format!("tk-them-{machine}-{name}"));
        let whose = whose.map(|w| format!("{w} · ")).unwrap_or_default();
        if !desk.installed {
            let tool =
                self.settings.as_ref().into_iter().flat_map(|p| &p.tools).filter(|(m, _)| *m == machine);
            let tool = tool.flat_map(|(_, t)| t).find(|t| t.program.command() == name).cloned();
            let act = tool.map(|tool| match tool.install.clone() {
                Some(line) => button(id, t!("Install"), Some(tokens::accent())).on_click(cx.listener(
                    move |this, _, w, cx| {
                        let title = format!("{} {}", t!("Install"), tool.program.label());
                        this.run_for_tool(machine, title, line.clone(), w, cx)
                    },
                )),
                None => {
                    let page = tool.page.clone();
                    button(id, t!("Open the download page"), None)
                        .on_click(move |_, _, cx| cx.open_url(&page))
                }
            });
            let text = format!("{whose}{}", t!("{name} is not installed on this machine"));
            return row(note(text), act.map(IntoElement::into_any_element));
        }
        let text = match &desk.error {
            Some(why) => format!("{whose}{why}"),
            None if desk.accounts.is_empty() => format!("{whose}{}", t!("No account yet.")),
            None => whose.trim_end_matches(" · ").to_owned(),
        };
        let line = desk.add.clone();
        let title = t!("Sign in to {}", desk.forge.label());
        let label = if desk.accounts.is_empty() { t!("Sign in") } else { t!("Add another account") };
        let add = button(id, label, desk.accounts.is_empty().then(tokens::accent)).on_click(cx.listener(
            move |this, _, w, cx| {
                this.run_for_tool(machine, title.clone(), line.clone(), w, cx);
            },
        ));
        let again = quiet_icon_button(format!("tk-lai-{machine}-{name}"), icon::RELOAD)
            .on_click(cx.listener(|this, _, w, cx| this.look_at_logins(w, cx)));
        row(note(text), Some(div().flex().items_center().gap_1().child(again).child(add).into_any_element()))
    }

    fn project_logins(&self, page: &SettingsPage, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        for p in self.projects.iter().filter(|p| p.git) {
            let machine = machine_of_path(&p.path);
            let Some((_, desks)) = page.logins.iter().find(|(m, _)| *m == machine) else { continue };
            let tie = page.ties.get(&p.id);
            // Biết dự án nối với bên nào thì chỉ hỏi bên đó.
            let forges =
                FORGES.into_iter().filter(|f| tie.is_none_or(|t| t.forge.is_none_or(|own| own == *f)));
            let mut rows = Vec::new();
            for forge in forges {
                let accounts = desks.iter().filter(|d| d.forge == forge).flat_map(|d| &d.accounts);
                let host = tie.filter(|t| t.forge == Some(forge)).map(|t| t.host.as_str());
                let fits = |a: &&Account| a.env.is_none() && host.is_none_or(|h| h == a.login.host);
                let logins: Vec<&Login> = accounts.filter(fits).map(|a| &a.login).collect();
                let chosen = p.logins.iter().find(|l| l.forge == forge);
                if !logins.is_empty() || chosen.is_some() {
                    rows.push(self.chooser(p, forge, &logins, chosen, cx));
                }
            }
            if rows.is_empty() {
                continue;
            }
            let near = self.host(machine).filter(|h| h.id != 0).map(|h| h.name.clone());
            out.push(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(badge(&p.name))
                            .child(strong(p.name.clone()))
                            .children(near.map(|n| note(n).text_xs())),
                    )
                    .children(tie.map(|t| self.tie_note(p, t)))
                    .children(rows)
                    .into_any_element(),
            );
        }
        if out.is_empty() {
            out.push(note(t!("Sign in to an account first, then choose here.")).into_any_element());
        }
        out
    }

    fn chooser(
        &self,
        p: &Project,
        forge: Forge,
        logins: &[&Login],
        chosen: Option<&Login>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pick = |id: String, label: String, on: bool, login: Option<Login>, cx: &mut Context<Self>| {
            let project = p.id.clone();
            chip(SharedString::from(id), label, on).px_2p5().on_click(cx.listener(move |this, _, w, cx| {
                this.project_login(project.clone(), forge, login.clone(), w, cx)
            }))
        };
        let key = format!("tk-da-{}-{}", p.id, forge.command());
        let mut all = segmented().child(pick(key.clone(), t!("Default").into(), chosen.is_none(), None, cx));
        for login in logins {
            let on = chosen == Some(login);
            let id = format!("{key}-{}-{}", login.host, login.user);
            all = all.child(pick(id, login.user.clone(), on, Some((*login).clone()), cx));
        }
        // Tài khoản đã chọn mà nay không còn trên máy: nói ra, đừng để trông như đang dùng tài khoản chung.
        let lost = chosen.filter(|c| !logins.contains(c));
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(note(forge.label()).text_xs().w(px(48.)))
            .child(all)
            .children(lost.map(|l| {
                error(t!(
                    "{} is not signed in any more. Nothing here can reach {} until you choose again.",
                    l.user,
                    forge.label()
                ))
                .text_xs()
            }))
            .into_any_element()
    }

    /// Kho nào, commit ghi tên ai, và lời nhắc khi đi bằng SSH.
    fn tie_note(&self, p: &Project, tie: &Tie) -> Div {
        let mut about = Vec::new();
        if !tie.repo.is_empty() {
            about.push(tie.repo.clone());
        }
        if !tie.email.is_empty() {
            about.push(t!("commits are signed as {}", tie.email));
        }
        div().flex().flex_col().child(note(about.join(" · ")).text_xs()).when(
            tie.ssh && !p.logins.is_empty(),
            |d| {
                d.child(div().text_xs().text_color(tokens::calling()).child(t!(
                    "This project pushes over SSH, so your SSH key decides who pushes. The account here is \
                         used for pull requests, issues and everything else."
                )))
            },
        )
    }
}

fn row(text: impl IntoElement, end: Option<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(div().flex_1().min_w(px(160.)).text_xs().child(text))
        .children(end)
        .into_any_element()
}
