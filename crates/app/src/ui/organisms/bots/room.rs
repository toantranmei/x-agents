//! Nhóm: bạn và vài bot nói chuyện chung một chỗ.

use super::make::area_box;
use super::*;
use crate::ui::molecules::{bot_face, field};
use x_agents_core::bots::{Member, Post, Room, Who};

pub(super) struct Edit {
    name: Entity<TextInput>,
    rules: Entity<TextArea>,
}

impl BotsPane {
    /// Nhóm mới gồm mọi bot đang có; bỏ bớt trong phần sửa.
    pub(super) fn first_room(&self) -> Room {
        let all = self.view.state.bots.iter().take(8);
        let n = self.view.state.rooms.len() + 1;
        Room {
            name: t!("Group {n}"),
            members: all.map(|b| Member { bot: b.id, ..Member::default() }).collect(),
            ..Room::default()
        }
    }

    pub(super) fn post(&mut self, cx: &mut Context<Self>) {
        let Page::Room(id) = self.page else { return };
        let text = self.say.read(cx).text().trim().to_owned();
        if text.is_empty() || self.busy {
            return;
        }
        self.say.update(cx, |a, cx| a.set("", cx));
        self.act(Act::RoomPost { id, text, under: self.thread }, cx);
        self.scroll.scroll_to_bottom();
    }

    fn edit_room(&mut self, room: &Room, cx: &mut Context<Self>) {
        self.group = match self.group.take() {
            Some(_) => None,
            None => Some(Edit {
                name: cx.new(|cx| {
                    let mut input = TextInput::new(t!("Its name"), cx);
                    input.set(&room.name, cx);
                    input
                }),
                rules: cx.new(|cx| {
                    let mut area = TextArea::new(t!("For example: answer in two sentences"), cx);
                    area.set(&room.rules, cx);
                    area
                }),
            }),
        };
        cx.notify();
    }

    pub(super) fn render_room(&mut self, id: u32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let view = self.view.clone();
        let Some(room) = view.state.rooms.iter().find(|r| r.id == id) else {
            return div().p_4().child(note(t!("This group no longer exists")));
        };
        let under = self.thread;
        let busy = room.posts.iter().any(|p| !p.waits.is_empty());
        let faces = room.members.iter().filter_map(|m| view.bot(m.bot)).map(|b| bot_face(b, 22.));
        let own = room.clone();
        let head = div()
            .flex_none()
            .px_5()
            .py_2p5()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(tokens::soft_line())
            .when(under > 0, |d| {
                d.child(
                    icon_button("ra-nhom", icon::BACK, t!("Back to the group"))
                        .on_click(cx.listener(|this, _, _, cx| this.enter_thread(0, cx))),
                )
            })
            .child(strong(if under > 0 { t!("Thread in {}", room.name) } else { room.name.clone() }))
            .child(div().flex().gap_0p5().children(faces))
            .child(div().flex_1())
            .when(busy, |d| {
                d.child(
                    button("dung-nhom", t!("Stop"), None)
                        .on_click(cx.listener(move |this, _, _, cx| this.act(Act::RoomStop { id }, cx))),
                )
            })
            .child(
                icon_button("sua-nhom", icon::SLIDERS, t!("Members and rules"))
                    .on_click(cx.listener(move |this, _, _, cx| this.edit_room(&own, cx))),
            );
        let posts: Vec<_> = room
            .posts
            .iter()
            .filter(|p| p.under == under || (under > 0 && p.n == under))
            .map(|p| self.render_post(p, room, cx))
            .collect();
        let empty = posts.is_empty();
        let waits: Vec<_> = room
            .posts
            .iter()
            .filter(|p| p.under == under)
            .flat_map(|p| &p.waits)
            .filter_map(|b| view.bot(*b))
            .map(|b| {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(bot_face(b, 22.))
                    .child(note(t!("{} is writing…", b.name)).text_xs())
            })
            .collect();
        let edit = self.group.is_some().then(|| self.render_edit(room, cx));
        let focused = self.say.read(cx).focus.is_focused(window);
        let names = room.members.iter().filter_map(|m| view.bot(m.bot)).map(|b| {
            let name = b.name.clone();
            chip(("goi", b.id), format!("@{name}"), false).text_xs().on_click(cx.listener(
                move |this, _, window, cx| {
                    this.say.update(cx, |a, cx| a.insert(&format!("@{name} "), cx));
                    window.focus(&this.say.read(cx).focus.clone(), cx);
                },
            ))
        });
        let names: Vec<_> = names.collect();
        div()
            .size_full()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .child(head)
            .child(
                div().id("bai").flex_1().min_h_0().overflow_y_scroll().track_scroll(&self.scroll).child(
                    div()
                        .max_w(px(820.))
                        .mx_auto()
                        .px_5()
                        .py_4()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .children(edit)
                        .when(empty, |d| {
                            d.child(note(t!(
                                "Nobody has spoken yet. Name a bot with @ to ask it; bots can call each other in, up \
                                 to six turns for each message of yours."
                            )))
                        })
                        .children(posts)
                        .children(waits),
                ),
            )
            .child(
                div().flex_none().px_5().pb_4().child(
                    div()
                        .max_w(px(820.))
                        .mx_auto()
                        .child(div().flex().flex_wrap().gap_1().pb_1().children(names))
                        .child(
                            crate::ui::molecules::composer_frame(focused).child(
                                div()
                                    .px_3()
                                    .py_2()
                                    .flex()
                                    .items_end()
                                    .gap_2()
                                    .child(div().flex_1().min_w_0().child(self.say.clone()))
                                    .child(
                                        icon_button("gui-nhom", icon::SEND, t!("Send"))
                                            .on_click(cx.listener(|this, _, _, cx| this.post(cx))),
                                    ),
                            ),
                        ),
                ),
            )
    }

    fn enter_thread(&mut self, root: u32, cx: &mut Context<Self>) {
        self.thread = root;
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    fn render_post(&self, post: &Post, room: &Room, cx: &mut Context<Self>) -> Div {
        let n = post.n;
        let inside: Vec<&Post> = room.posts.iter().filter(|p| p.under == n).collect();
        // Bài của app chỉ là lời báo, không có gì để trả lời.
        let opens = self.thread == 0 && post.who != Who::App;
        let thread = opens.then(|| {
            let (text, tint) = match (inside.len(), inside.last()) {
                (1, Some(last)) => (t!("1 reply, {}", crate::launcher::age(last.at)), tokens::accent()),
                (many @ 2.., Some(last)) => {
                    (t!("{many} replies, last {}", crate::launcher::age(last.at)), tokens::accent())
                }
                _ => (t!("Reply in a thread").to_owned(), tokens::dim()),
            };
            div()
                .id(("luong", n))
                .pt_1()
                .flex()
                .text_xs()
                .text_color(tint)
                .cursor_pointer()
                .hover(|s| s.underline())
                // Lời mời chỉ hiện khi rê chuột, nhưng luôn giữ chỗ để bài không nhảy.
                .when(inside.is_empty(), |d| {
                    d.invisible().group_hover(SharedString::from(format!("bai-{n}")), |s| s.visible())
                })
                .child(text)
                .on_click(cx.listener(move |this, _, _, cx| this.enter_thread(n, cx)))
        });
        let (sign, name) = match post.who {
            Who::Owner => (div().size(px(26.)), t!("You").to_owned()),
            Who::App => (div().size(px(26.)).child(glyph(icon::BELL, tokens::dim())), "X Agents".into()),
            Who::Bot(id) => match self.view.bot(id) {
                Some(b) => (bot_face(b, 26.), b.name.clone()),
                None => (div().size(px(26.)), t!("Removed bot").into()),
            },
        };
        let mine = post.who == Who::Owner;
        let head =
            div().flex().gap_2().child(strong(name)).child(note(crate::launcher::age(post.at)).text_xs());
        div()
            .group(SharedString::from(format!("bai-{n}")))
            .flex()
            .gap_3()
            .when(mine, |d| d.p_3().rounded(tokens::radius_large()).bg(tokens::hover()))
            .when(!mine, |d| d.child(sign.flex_none()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(head)
                    .child(Self::prose(&post.text, 300_000 + post.n as usize))
                    .children(thread),
            )
    }

    fn render_edit(&self, room: &Room, cx: &mut Context<Self>) -> Div {
        let Some(edit) = &self.group else { return div() };
        let id = room.id;
        let bots = self.view.state.bots.iter().map(|b| {
            let on = room.members.iter().any(|m| m.bot == b.id);
            let mut new = Room { posts: Vec::new(), ..room.clone() };
            if on {
                new.members.retain(|m| m.bot != b.id);
            } else {
                new.members.push(Member { bot: b.id, ..Member::default() });
            }
            div()
                .id(("nguoi-nhom", b.id))
                .flex()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .child(check_box(("o-nhom", b.id), on))
                .child(bot_face(b, 20.))
                .child(b.name.clone())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.act(Act::RoomSave { room: Box::new(new.clone()) }, cx)
                }))
        });
        let bots: Vec<_> = bots.collect();
        let all = Room { posts: Vec::new(), all_reply: !room.all_reply, ..room.clone() };
        let base = Room { posts: Vec::new(), ..room.clone() };
        card()
            .p_4()
            .gap_3()
            .child(field(t!("Name"), edit.name.clone()))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(note(t!("Rules for everyone here")))
                    .child(area_box(edit.rules.clone(), 2.)),
            )
            .child(div().flex().flex_col().gap_1p5().child(note(t!("Members"))).children(bots))
            .child(
                div()
                    .id("ai-cung")
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .child(check_box("o-ai-cung", room.all_reply))
                    .child(t!("When I name nobody, everyone answers"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.act(Act::RoomSave { room: Box::new(all.clone()) }, cx);
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(button("luu-nhom", t!("Save"), Some(tokens::accent())).on_click(cx.listener(
                        move |this, _, _, cx| {
                            let Some(edit) = &this.group else { return };
                            let room = Room {
                                name: edit.name.read(cx).text().trim().into(),
                                rules: edit.rules.read(cx).text().trim().into(),
                                ..base.clone()
                            };
                            this.act_then(Act::RoomSave { room: Box::new(room) }, cx, |this, _, _| {
                                this.group = None
                            });
                        },
                    )))
                    .child(self.danger(
                        ('c', id),
                        t!("Clear the messages"),
                        t!("Clear them all?"),
                        Act::RoomClear { id },
                        cx,
                    ))
                    .child(self.danger(
                        ('n', id),
                        t!("Delete the group"),
                        t!("Delete the group?"),
                        Act::RoomRemove { id },
                        cx,
                    )),
            )
    }
}
