//! Từng nhóm cài đặt và các dòng bên trong.

use super::{Group, List, PairRow, Section, SettingsPage};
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

impl Root {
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
                chip(("nhanh", i), "Đường nhanh", row.fast)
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
        let label = if meet.busy { "Đang ghép…" } else { "Ghép" };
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
                (None, None) => note("Đã ghép."),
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
                        chip(("chep-do", i), "Chép kết quả", false).flex_none().text_xs().on_click(
                            cx.listener(move |_, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                            }),
                        )
                    }))
                    .child(
                        button(("mo-man-hinh", i), "Mở màn hình", Some(tokens::accent()))
                            .flex_none()
                            .on_click(cx.listener(move |this, _, _, cx| this.meet_look(look.clone(), cx))),
                    )
                    .child(
                        button_if(meet.step.is_none(), ("do", i), "Đo", None).flex_none().on_click(
                            cx.listener(move |this, _, w, cx| this.meet_measure(again.clone(), w, cx)),
                        ),
                    )
                    .child(
                        icon_button(format!("bo-ghep-{i}"), icon::CLOSE, "Bỏ máy này")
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
        let light =
            pick(theme::LIGHT.id, theme_card(&[&theme::LIGHT], theme::LIGHT.name, on(theme::LIGHT.id)), cx);
        let dark =
            pick(theme::DARK.id, theme_card(&[&theme::DARK], theme::DARK.name, on(theme::DARK.id)), cx);
        let both = theme_card(&[&theme::LIGHT, &theme::DARK], "Theo máy", on(theme::AUTO));
        let both = pick(theme::AUTO, both, cx);
        let rest = div().flex().gap_3().child(light).child(dark).child(both);
        vec![div().flex().flex_col().gap_3().child(own).child(rest).into_any_element()]
    }

    pub(crate) fn font_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let size = self.layout.font_size;
        self.stepper("Cỡ chữ", "chu", format!("{size:.0}"), [size - 1., size + 1.], Self::zoom, cx)
    }

    fn scale_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let scale = self.layout.scale;
        let now = format!("{:.0}%", scale * 100.);
        self.stepper("Cỡ giao diện", "giao-dien", now, [scale - 0.1, scale + 0.1], Self::scale, cx)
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
                _ if recording => "Gõ phím mới…".into(),
                Some(keys) => keys,
                None => "Chưa đặt".into(),
            };
            let why = page.key_error.as_ref().filter(|(at, _)| *at == id).map(|(_, why)| why.clone());
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().child(s.label).children(why.map(|w| error(w).text_xs())))
                .when(changed.contains_key(id), |d| {
                    d.child(
                        icon_button(format!("mac-dinh-{id}"), icon::RELOAD, "Về phím mặc định")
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
        shortcuts::ALL.iter().filter(|s| fold(s.label).contains(wanted)).map(row).collect()
    }

    /// Mọi nhóm, theo thứ tự hiện. `wanted` là chữ đang tìm, đã bỏ dấu.
    pub(super) fn setting_groups(
        &self,
        page: &SettingsPage,
        wanted: &str,
        cx: &mut Context<Self>,
    ) -> Vec<Group> {
        let system = if page.system_shell.is_empty() {
            "Shell của máy".into()
        } else {
            format!("Shell của máy ({})", page.system_shell)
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
                            chip("shell-khac", "Shell khác", page.custom)
                                .px_2p5()
                                .on_click(cx.listener(|this, _, w, cx| this.use_custom_shell(true, w, cx))),
                        ),
                ),
            )
            .when(page.custom, |d| {
                d.child(page.shell.clone()).child(match &page.error {
                    Some(why) => error(why.clone()).text_xs(),
                    None => note("Áp dụng cho terminal mở từ bây giờ. Terminal đang mở giữ nguyên shell cũ.")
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
        let by = setting_line("Mở agent bằng", "Bấm biểu tượng chat trong menu thì luôn mở chat.", by);
        let agents = agents.chain([by.into_any_element()]);
        let keys = "Phím tắt";
        let whole = fold(keys).contains(wanted);
        let group = |section, title, about, words, rows| Group { section, title, about, words, rows };
        let mut all = vec![
            group(
                Section::Look,
                "Màu",
                "Áp dụng ngay cho cả app và terminal. Chương trình đang chạy có thể phải mở lại mới đổi theo.",
                "theme sáng tối xưởng nền giao diện",
                self.theme_rows(cx),
            ),
            group(
                Section::Look,
                "Cỡ",
                "Cỡ chữ áp cho terminal, file và phần thay đổi. Cỡ giao diện phóng tất cả.",
                "font cỡ chữ terminal phóng to thu nhỏ zoom",
                vec![self.font_row(cx), self.scale_row(cx)],
            ),
            group(
                Section::Terminal,
                "Shell cho terminal",
                "Chương trình nhận lệnh trong mỗi terminal mới.",
                "zsh bash fish powershell pwsh cmd wsl",
                vec![shell.into_any_element()],
            ),
            group(
                Section::Terminal,
                "Lệnh nhanh",
                "Hiện trong menu của nút +, bấm là chạy trong tab mới.",
                "command menu",
                self.pair_rows(List::Quick, &page.quick, "Thêm lệnh", cx),
            ),
            group(
                Section::Agent,
                "Lệnh mở agent",
                "Lệnh dùng để mở từng agent, thêm tuỳ chọn hoặc dùng alias đều được. Để trống thì ẩn khỏi menu.",
                "claude codex cursor lệnh alias",
                agents.collect(),
            ),
            group(
                Section::Agent,
                "Khi agent đang làm việc",
                "Chỉ chặn máy tự ngủ. Màn hình vẫn tắt như thường, và gập máy lại thì máy vẫn ngủ.",
                "ngủ thức pin sleep",
                vec![
                    div()
                        .flex()
                        .child(
                            segmented()
                                .child(
                                    chip("thuc", "Giữ máy thức", page.awake == Some(true))
                                        .px_2p5()
                                        .on_click(cx.listener(|this, _, w, cx| this.set_awake(true, w, cx))),
                                )
                                .child(
                                    chip("ngu", "Để máy ngủ", page.awake == Some(false))
                                        .px_2p5()
                                        .on_click(cx.listener(|this, _, w, cx| this.set_awake(false, w, cx))),
                                ),
                        )
                        .into_any_element(),
                ],
            ),
            group(
                Section::Notify,
                "Thông báo",
                "Khi agent làm xong hoặc cần bạn trả lời mà bạn đang không nhìn nó.",
                "notification báo",
                vec![
                    div()
                        .flex()
                        .child(
                            segmented()
                                .child(chip("bao", "Báo qua hệ thống", self.layout.notify).px_2p5().on_click(
                                    cx.listener(|this, _, w, cx| {
                                        this.layout.notify = true;
                                        this.changed(w, cx);
                                    }),
                                ))
                                .child(
                                    chip("im", "Chỉ hiện chấm trong app", !self.layout.notify)
                                        .px_2p5()
                                        .on_click(cx.listener(|this, _, w, cx| {
                                            this.layout.notify = false;
                                            this.changed(w, cx);
                                        })),
                                ),
                        )
                        .into_any_element(),
                ],
            ),
            group(
                Section::Keys,
                keys,
                "Bấm vào phím để đổi, rồi gõ phím mới. Esc là thôi, phím xoá lùi là bỏ trống.",
                // Tìm theo tên việc thì chỉ hiện những dòng khớp.
                if whole { "" } else { "*" },
                self.key_rows(page, if whole { "" } else { wanted }, cx),
            ),
            group(
                Section::Remote,
                "Ghép với máy ở nhà",
                "Trên máy Windows: x-agents › Cài đặt › Máy này, bật lên rồi nhập mã nó hiện vào đây. Hai máy nối thẳng với nhau, \
                 không cần VPN hay SSH. Độ phân giải và độ nét chỉnh ngay trong cửa sổ màn hình.",
                "windows pair ghép mã remote từ xa parsec độ phân giải",
                self.meet_rows(page, cx),
            ),
            group(
                Section::Remote,
                "Bàn phím và chuột",
                "Bộ gõ tiếng Việt phải bật ở máy Windows: x-agents gửi từng phím, không gửi chữ đã gõ xong.",
                "phím command ctrl windows cuộn chuột tab unikey",
                self.hand_rows(cx),
            ),
            group(
                Section::Remote,
                "Chép dán",
                "Chữ và hình tự sang. File thì đi khi bạn bấm dán; file chép bên kia thì hiện nút Tải về.",
                "clipboard copy paste hình ảnh file",
                self.copy_rows(cx),
            ),
            group(
                Section::Remote,
                "Máy ở nhà khi bạn đang dùng",
                "Loa và độ phân giải trở lại như cũ khi bạn thôi xem.",
                "khoá lock loa âm thanh tiếng vẽ thẳng độ trễ",
                self.home_rows(cx),
            ),
            group(
                Section::Machines,
                "Máy qua SSH",
                "Nối qua SSH bằng khoá đã có. App tự chép lệnh x-agents sang máy đó (~/.x-agents/bin). \
                 Đường nhanh (thử nghiệm) đi qua UDP, hợp với mạng yếu; bị chặn thì tự về SSH. Rời trang cài đặt là nối.",
                "ssh remote quic udp",
                self.pair_rows(List::Machines, &page.machines, "Thêm máy", cx),
            ),
        ];
        #[cfg(windows)]
        all.extend(self.home_groups(page, cx));
        all.extend(self.about_groups(cx));
        all
    }
}
