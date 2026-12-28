//! Máy này cho máy khác nối vào: trạng thái của dịch vụ, và việc bật tắt nó.

use super::*;
#[cfg(windows)]
pub(crate) use may_nha::control::{self, Deed, State};
#[cfg(unix)]
pub(crate) use x_agents_meet::control::{self, Deed, State};

/// Phần cho máy khác nối vào, trong trang Cài đặt. Bỏ đi thì thôi hỏi dịch vụ.
pub(crate) struct Home {
    /// `None` là chưa hỏi xong lần đầu.
    pub state: Option<State>,
    /// Đang chờ làm xong, hoặc chờ hộp hỏi quyền của Windows.
    pub asking: bool,
    pub error: Option<String>,
    pub copied: bool,
    _loop: Task<()>,
}

impl Home {
    pub fn new(cx: &mut Context<Root>) -> Self {
        let watch = cx.spawn(async move |this, cx| {
            loop {
                let state = cx.background_spawn(async { control::look() }).await;
                let kept = this.update(cx, |this, cx| this.home_now(state, cx));
                if kept.is_err() {
                    return;
                }
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
        });
        Self { state: None, asking: false, error: None, copied: false, _loop: watch }
    }
}

impl Root {
    fn home_now(&mut self, state: State, cx: &mut Context<Self>) {
        let Some(home) = self.settings.as_mut().map(|p| &mut p.home) else { return };
        // Có mã thì đồng hồ đếm ngược phải chạy.
        if home.state.as_ref() != Some(&state) || state.view.code.is_some() {
            home.state = Some(state);
            cx.notify();
        }
    }

    pub(crate) fn home_do(&mut self, deed: Deed, cx: &mut Context<Self>) {
        let Some(home) = self.settings.as_mut().map(|p| &mut p.home).filter(|h| !h.asking) else { return };
        (home.asking, home.error) = (true, None);
        cx.notify();
        let done = cx.background_spawn(async move { (control::change(deed), control::look()) });
        cx.spawn(async move |this, cx| {
            let (done, state) = done.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(page) = &mut this.settings {
                    (page.home.asking, page.home.error) = (false, done.err());
                }
                this.home_now(state, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Việc dịch vụ tự làm được, không cần quyền.
    pub(crate) fn home_ask(&mut self, ask: impl FnOnce() -> State + Send + 'static, cx: &mut Context<Self>) {
        if let Some(page) = &mut self.settings {
            page.home.copied = false;
        }
        let asking = cx.background_spawn(async move { ask() });
        cx.spawn(async move |this, cx| {
            let state = asking.await;
            let _ = this.update(cx, |this, cx| this.home_now(state, cx));
        })
        .detach();
    }

    pub(crate) fn home_copy(&mut self, code: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(code));
        if let Some(page) = &mut self.settings {
            page.home.copied = true;
        }
        cx.notify();
    }
}
