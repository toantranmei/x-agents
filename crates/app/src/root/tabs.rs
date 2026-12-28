//! Đổi tên, mở lại, phóng to và tìm chữ trong tab.

use super::*;
use crate::layout::Tab;
use x_agents_lang::t;

/// Tab vừa đóng, đủ để mở lại.
pub(crate) struct Closed {
    place: PathBuf,
    command: Option<String>,
    name: Option<String>,
    /// Phiên agent bên trong, để mở lại đúng cuộc trò chuyện.
    session: Option<String>,
    chat: bool,
    /// Là một trang web, không phải terminal.
    page: Option<String>,
}

impl Closed {
    pub fn page(place: PathBuf, id: String) -> Self {
        Self { place, command: None, name: None, session: None, chat: false, page: Some(id) }
    }
}

pub(crate) struct Renaming {
    pub focus: TermId,
    pub input: Entity<TextInput>,
    _blur: Subscription,
}

pub(crate) struct Find {
    pub term: TermId,
    pub input: Entity<TextInput>,
    _changes: Subscription,
}

const KEEP_CLOSED: usize = 20;

impl Root {
    pub(crate) fn tab_name(&self, tab: &Tab) -> String {
        tab.name.clone().unwrap_or_else(|| self.term_name(tab.focus))
    }

    pub(crate) fn start_rename(&mut self, focus: TermId, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.layout.all_tabs().find(|t| t.focus == focus);
        let Some(name) = now.map(|t| self.tab_name(t)) else { return };
        let input = cx.new(|cx| TextInput::new(t!("tab name"), cx).bare());
        input.update(cx, |i, cx| {
            i.set(&name, cx);
            i.select_all(cx);
        });
        let handle = input.read(cx).focus.clone();
        window.focus(&handle, cx);
        // Bấm ra ngoài là đồng ý tên mới.
        let blur = cx.on_blur(&handle, window, |this, window, cx| this.finish_rename(true, window, cx));
        self.renaming = Some(Renaming { focus, input, _blur: blur });
        cx.notify();
    }

    pub(crate) fn finish_rename(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(renaming) = self.renaming.take() else { return };
        if keep {
            let name = renaming.input.read(cx).text().trim().to_owned();
            let auto = self.term_name(renaming.focus);
            let tabs = self.layout.all_tabs_mut();
            for tab in tabs.filter(|t| t.focus == renaming.focus) {
                // Xoá trống thì trở về tên tự động.
                tab.name = Some(name.clone()).filter(|n| !n.is_empty() && *n != auto);
            }
        }
        self.changed(window, cx);
    }

    /// Ghi lại trước khi terminal biến mất khỏi bố cục.
    pub(crate) fn remember_closed(&mut self, term: TermId) {
        let Some(info) = self.terms.get(&term) else { return };
        let tabs = self.layout.all_tabs();
        let name = tabs.filter(|t| t.pane.terms() == [term]).find_map(|t| t.name.clone());
        let session = info.agent.as_ref().and_then(|a| a.session.clone());
        self.closed.push(Closed {
            place: self.place_for(info),
            command: info.command.clone(),
            name,
            session,
            chat: info.chat.is_some(),
            page: None,
        });
        if self.closed.len() > KEEP_CLOSED {
            self.closed.remove(0);
        }
    }

    pub(crate) fn reopen_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.places();
        while let Some(last) = self.closed.pop() {
            // Worktree đã xoá thì bỏ qua, lấy cái trước nữa.
            if known.contains(&last.place) {
                self.layout.select(Some(last.place));
                if let Some(id) = last.page {
                    return self.show_extra(Extra::Page { id }, window, cx);
                }
                let Some(session) = last.session else {
                    return self.open_named(Slot::Tab, last.command, last.name, window, cx);
                };
                return self.ask_sessions(window, cx, move |this, all, window, cx| {
                    let found = all.into_iter().find(|s| s.id == session);
                    if last.chat {
                        return match found {
                            Some(s) => this.open_chat(Slot::Tab, chat::Opening::resume(&s), window, cx),
                            None => this.say(t!("That chat has no messages to reopen yet."), cx),
                        };
                    }
                    let resume = found.map(|s| s.resume);
                    this.open_named(Slot::Tab, resume.or(last.command), last.name, window, cx);
                });
            }
        }
        self.say(t!("No closed tabs left to reopen."), cx);
    }

    pub(crate) fn toggle_zoom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.layout.current_tab_mut().filter(|t| t.pane.terms().len() > 1) {
            tab.zoomed = !tab.zoomed;
            self.changed(window, cx);
        }
    }

    // ── Tìm trong terminal ──

    pub(crate) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let here = self.layout.focused();
        match here.and_then(|id| self.extras.get(&id)).map(|(view, _)| view.clone()) {
            Some(ExtraView::File(view)) => return view.update(cx, |v, cx| v.open_find(window, cx)),
            Some(ExtraView::Changes(view)) => return view.update(cx, |v, cx| v.open_find(window, cx)),
            Some(ExtraView::History(view)) => return view.update(cx, |v, cx| v.open_find(window, cx)),
            Some(ExtraView::Web(view)) => return view.update(cx, |v, cx| v.open_find(window, cx)),
            _ => {}
        }
        let Some(term) = here.filter(|id| self.views.contains_key(id)) else { return };
        if let Some(find) = self.find.as_ref().filter(|f| f.term == term) {
            let focus = find.input.read(cx).focus.clone();
            find.input.clone().update(cx, |i, cx| i.select_all(cx));
            return window.focus(&focus, cx);
        }
        self.close_find(window, cx);
        let input = cx.new(|cx| TextInput::new(t!("Find in terminal"), cx).bare());
        let changes = cx.subscribe(&input, move |this, input, _: &Changed, cx| {
            let text = input.read(cx).text().to_owned();
            this.with_view(term, cx, |v, cx| v.find(&text, cx));
            cx.notify();
        });
        let focus = input.read(cx).focus.clone();
        self.find = Some(Find { term, input, _changes: changes });
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(crate) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(find) = self.find.take() {
            self.with_view(find.term, cx, |v, cx| v.find("", cx));
            self.focus_terminal(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn find_step(&mut self, older: bool, cx: &mut Context<Self>) {
        if let Some(term) = self.find.as_ref().map(|f| f.term) {
            self.with_view(term, cx, |v, cx| v.find_step(older, cx));
            cx.notify();
        }
    }
}
