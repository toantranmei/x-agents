//! Tài khoản GitHub, GitLab của từng máy, và bản mới của các công cụ.

use super::*;
use std::time::Instant;
use x_agents_core::forges::{Deed, Forge, Login};

/// Bản mới nhất của từng công cụ, theo tên lệnh.
#[derive(Default)]
pub(crate) struct Newest {
    pub all: HashMap<String, String>,
    at: Option<Instant>,
}

impl Root {
    /// Hỏi mọi máy đang nối. Máy chạy bản cũ không hiểu thì không hiện.
    pub(crate) fn look_at_logins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for machine in self.hosts.iter().filter(|h| h.client().is_some()).map(|h| h.id).collect::<Vec<_>>() {
            self.ask_on(machine, Request::LoginsFind, window, cx, move |this, result, _, cx| {
                if let (Some(page), Ok(Reply::Logins { desks })) = (&mut this.settings, result) {
                    page.logins.retain(|(m, _)| *m != machine);
                    page.logins.push((machine, desks));
                    page.logins.sort_by_key(|(m, _)| *m);
                    cx.notify();
                }
            });
        }
        let git = self.projects.iter().filter(|p| p.git).map(|p| (machine_of_path(&p.path), p.id.clone()));
        for (machine, project) in git.collect::<Vec<_>>() {
            let ask = Request::ProjectTie { project: project.clone() };
            self.ask_on(machine, ask, window, cx, move |this, result, _, cx| {
                if let (Some(page), Ok(Reply::Tie { tie })) = (&mut this.settings, result) {
                    page.ties.insert(project, tie);
                    cx.notify();
                }
            });
        }
    }

    pub(crate) fn login_do(
        &mut self,
        machine: u16,
        login: Login,
        deed: Deed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = &mut self.settings else { return };
        page.login_error = None;
        // Đăng xuất thì hỏi lại ngay trên nút.
        if deed == Deed::SignOut && page.leaving.as_ref() != Some(&(machine, login.clone())) {
            page.leaving = Some((machine, login));
            return cx.notify();
        }
        page.leaving = None;
        cx.notify();
        self.ask_on(machine, Request::LoginDo { login, deed }, window, cx, |this, result, window, cx| {
            if let (Some(page), Err(why)) = (&mut this.settings, result) {
                page.login_error = Some(why);
            }
            this.look_at_logins(window, cx);
        });
    }

    pub(crate) fn project_login(
        &mut self,
        project: String,
        forge: Forge,
        login: Option<Login>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = self.projects.iter().find(|p| p.id == project) else { return };
        let machine = machine_of_path(&p.path);
        if let Some(page) = &mut self.settings {
            page.login_error = None;
        }
        let ask = Request::ProjectLogin { project, forge, login };
        self.ask_on(machine, ask, window, cx, move |this, result, window, cx| {
            if let (Some(page), Err(why)) = (&mut this.settings, result) {
                page.login_error = Some(why);
            }
            this.reload_projects(machine, window, cx);
            cx.notify();
        });
    }

    /// Quyền ổ đĩa của phần chạy nền: nó sống lâu hơn cửa sổ, nên có thể còn câu trả lời cũ.
    #[cfg(target_os = "macos")]
    pub(crate) fn look_behind(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(home) = x_agents_core::os::home() else { return };
        let ask = Request::Folders { at: Some(home.join("Library/Application Support/com.apple.TCC")) };
        self.ask_on(0, ask, window, cx, |this, result, _, cx| {
            if let Some(page) = &mut this.settings {
                page.behind = match result {
                    Ok(_) => Some(true),
                    Err(why) if why.contains("os error 1)") => Some(false),
                    Err(_) => None,
                };
                cx.notify();
            }
        });
    }

    /// Phần chạy nền tự mở lại chính nó, terminal vẫn giữ nguyên, để nhận quyền vừa cấp.
    #[cfg(target_os = "macos")]
    pub(crate) fn renew_behind(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(exe) = std::env::current_exe() else { return };
        self.ask_on(0, Request::Upgrade { exe }, window, cx, |this, result, _, cx| {
            if let Err(why) = result {
                this.say(why, cx);
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = this.update_in(cx, |this, window, cx| this.look_behind(window, cx));
        })
        .detach();
    }

    /// Hỏi nơi phát hành, mỗi sáu giờ một lần là nhiều nhất.
    pub(crate) fn look_for_newest(&mut self, cx: &mut Context<Self>) {
        const EVERY: Duration = Duration::from_secs(6 * 3600);
        if self.newest.at.is_some_and(|at| at.elapsed() < EVERY) {
            return;
        }
        self.newest.at = Some(Instant::now());
        let look = cx.background_spawn(async { x_agents_update::newest::newest() });
        cx.spawn(async move |this, cx| {
            let all = look.await;
            let _ = this.update(cx, |this, cx| {
                if all.is_empty() {
                    // Mất mạng: lần mở sau hỏi lại.
                    this.newest.at = None;
                }
                this.newest.all.extend(all);
                cx.notify();
            });
        })
        .detach();
    }
}
