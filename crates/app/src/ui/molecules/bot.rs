use crate::layout::Tint;
use crate::ui::atoms::{dot, glyph, icon, selectable};
use crate::ui::tokens;
use crate::ui::tokens::px;
use base64::Engine;
use gpui::{prelude::*, *};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use x_agents_core::bots::{Bot, Face};
use x_agents_lang::t;

pub const FACES: [&str; 8] = [
    icon::FACE_SMILE,
    icon::FACE_CALM,
    icon::FACE_GLASSES,
    icon::FACE_ONE,
    icon::FACE_CAT,
    icon::FACE_ROBOT,
    icon::FACE_WINK,
    icon::FACE_GHOST,
];

pub const TINTS: [Tint; 8] =
    [Tint::Blue, Tint::Orange, Tint::Green, Tint::Purple, Tint::Teal, Tint::Pink, Tint::Yellow, Tint::Gray];

/// Khuôn mặt của bot.
pub fn face(look: Face, side: f32) -> Div {
    let side = px(side);
    div()
        .flex_none()
        .size(side)
        .flex()
        .items_center()
        .justify_center()
        .rounded(side / 3.4)
        .bg(tokens::tint(TINTS[usize::from(look.color) % TINTS.len()]))
        .child(glyph(FACES[usize::from(look.shape) % FACES.len()], white()).size(side * 0.86))
}

/// Mặt của một bot thật: ảnh bạn chọn, hoặc hình vẽ sẵn.
pub fn bot_face(bot: &Bot, side: f32) -> Div {
    match picture(&bot.picture) {
        None => face(bot.face, side),
        Some(image) => {
            let side = px(side);
            let round = side / 3.4;
            div()
                .flex_none()
                .size(side)
                .rounded(round)
                .overflow_hidden()
                .child(img(image).size(side).rounded(round).object_fit(ObjectFit::Cover))
        }
    }
}

/// Ảnh đã giải mã, nhớ lại vì mỗi khung hình đều hỏi.
fn picture(data: &str) -> Option<Arc<Image>> {
    thread_local! {
        static KNOWN: RefCell<HashMap<String, Arc<Image>>> = RefCell::default();
    }
    if data.is_empty() {
        return None;
    }
    KNOWN.with_borrow_mut(|known| {
        if let Some(image) = known.get(data) {
            return Some(image.clone());
        }
        let bytes = base64::engine::general_purpose::STANDARD.decode(data).ok()?;
        let image = Arc::new(Image::from_bytes(ImageFormat::Png, bytes));
        if known.len() > 64 {
            known.clear();
        }
        known.insert(data.to_owned(), image.clone());
        Some(image)
    })
}

/// Ảnh nào cũng thành hình vuông nhỏ: nó đi cùng sổ của bot tới mọi máy.
pub fn small_picture(file: &std::path::Path) -> Result<String, String> {
    let read = || image::ImageReader::open(file).ok()?.with_guessed_format().ok()?.decode().ok();
    let picture = read().ok_or(t!("This file is not a picture X Agents can read"))?;
    let side = picture.width().min(picture.height());
    let (x, y) = ((picture.width() - side) / 2, (picture.height() - side) / 2);
    let small =
        picture.crop_imm(x, y, side, side).resize_exact(96, 96, image::imageops::FilterType::Lanczos3);
    let mut png = std::io::Cursor::new(Vec::new());
    small.to_rgba8().write_to(&mut png, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(base64::engine::general_purpose::STANDARD.encode(png.into_inner()))
}

/// Chữ ngắn trong khung bo tròn: trạng thái, số lượng.
pub fn pill(text: impl Into<SharedString>, tint: Hsla) -> Div {
    div()
        .flex_none()
        .px_1p5()
        .rounded_full()
        .text_xs()
        .bg(Hsla { a: 0.16, ..tint })
        .text_color(tint)
        .child(text.into())
}

/// Một bot ở cột trái: mặt, tên, và điều duy nhất đáng biết lúc này.
pub fn bot_row(
    id: impl Into<ElementId>,
    bot: &Bot,
    name: impl Into<SharedString>,
    here: bool,
    (needs, working, news, paused): (usize, bool, bool, bool),
) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(30.))
        .px_2()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .rounded(tokens::radius())
        .cursor_pointer()
        .map(selectable(here))
        .child(bot_face(bot, 20.).when(paused, |d| d.opacity(0.45)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .when(paused, |d| d.text_color(tokens::dim()))
                .when(news && !here, |d| d.font_weight(FontWeight::SEMIBOLD))
                .child(name.into()),
        )
        .map(|d| match () {
            () if needs > 0 => d.child(pill(needs.to_string(), tokens::calling())),
            () if paused => d.child(glyph(icon::PAUSE, tokens::dim())),
            () if working => d.child(glyph(icon::RING, tokens::busy())),
            () if news => d.child(dot(tokens::good())),
            () => d,
        })
}
