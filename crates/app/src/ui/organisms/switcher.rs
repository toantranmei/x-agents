//! Bảng các tab vừa dùng, giữ Ctrl và bấm Tab để đi qua từng cái.

use crate::root::extras::is_extra;
use crate::root::trail::Switcher;
use crate::root::*;
use crate::ui::atoms::*;
use crate::ui::molecules::menu_row;
use crate::ui::organisms::tab_strip::extra_icon;
use crate::ui::tokens;
use crate::ui::tokens::px;
use gpui::{prelude::*, *};
use x_agents_core::proto::TermId;

impl Root {
    /// Hình đứng trước tên một tab.
    fn tab_sign(&self, id: TermId) -> AnyElement {
        if let Some((_, extra)) = self.layout.extras.get(&id).filter(|_| is_extra(id)) {
            return glyph(extra_icon(extra), tokens::dim()).into_any_element();
        }
        match self.agent_in(id) {
            Some(kind) => agent_mark(kind, 14.).into_any_element(),
            None => glyph(icon::TERMINAL, tokens::dim()).into_any_element(),
        }
    }

    pub(crate) fn render_switcher(&self, s: &Switcher, window: &Window, cx: &mut Context<Self>) -> Div {
        let room = window.viewport_size();
        let width = px(360.).min(room.width - px(24.));
        // Chỉ vẽ một khúc quanh dòng đang sáng, để trăm tab vẫn vừa màn hình.
        let most = ((room.height * 0.6 / px(32.)) as usize).clamp(3, 14);
        let from = s.index.saturating_sub(most / 2).min(s.tabs.len().saturating_sub(most));
        let rows = s.tabs.iter().enumerate().skip(from).take(most).map(|(i, &id)| {
            let tab = self.layout.current().and_then(|p| p.tabs().find(|t| t.focus == id));
            let tint = tab.and_then(|t| t.tint);
            menu_row(("vua-dung", i), self.tab_sign(id), self.jump_name(id, cx), None, i == s.index)
                .children(tint.map(|t| dot(tokens::tint(t)).size(px(7.)).mr_1()))
                .on_click(cx.listener(move |this, _, w, cx| this.finish_switch(Some(i), w, cx)))
        });
        let rows: Vec<_> = rows.collect();
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_start()
            .justify_center()
            .pt(room.height * 0.18)
            .child(sheet("vua-dung", width).relative().p_1().flex().flex_col().children(rows))
    }
}
