//! Các mảng quanh vùng làm việc, mỗi mảng một view riêng để dùng lại hình cũ.
//!
//! Terminal vẽ lại tới vài chục lần mỗi giây. Nếu cột dự án và hàng tab nằm thẳng trong `Root` thì chúng cũng
//! phải dựng lại ngần ấy lần dù không đổi gì. Tách ra thì chúng chỉ dựng lại khi `Root` thật sự báo có đổi.

use super::*;

#[derive(Clone, Copy)]
enum Which {
    Sidebar,
    /// Hàng tab của một nhóm.
    Strip(u64),
    Status,
}

pub(crate) struct Part {
    root: WeakEntity<Root>,
    which: Which,
    _changes: Subscription,
}

pub(crate) struct Parts {
    sidebar: Entity<Part>,
    strips: HashMap<u64, Entity<Part>>,
    status: Entity<Part>,
}

fn part(which: Which, cx: &mut Context<Root>) -> Entity<Part> {
    let root = cx.entity();
    cx.new(|cx| Part {
        root: root.downgrade(),
        which,
        _changes: cx.observe(&root, |_, root, cx| {
            // Đang kéo đổi cỡ thì nội dung các mảng này không đổi; bề rộng đổi thì view tự biết mà dựng lại.
            if !root.read(cx).resizing {
                cx.notify();
            }
        }),
    })
}

impl Parts {
    pub fn new(cx: &mut Context<Root>) -> Self {
        Self { sidebar: part(Which::Sidebar, cx), strips: HashMap::new(), status: part(Which::Status, cx) }
    }

    pub fn sidebar(&self, width: Pixels) -> impl IntoElement + use<> {
        let look = StyleRefinement::default().flex_none().h_full().w(width);
        AnyView::from(self.sidebar.clone()).cached(look)
    }

    /// Hàng tab của từng nhóm, theo thứ tự đã cho. Nhóm không còn thì bỏ view của nó.
    pub fn strips(&mut self, groups: &[(u64, Pixels)], cx: &mut Context<Root>) -> HashMap<u64, AnyElement> {
        self.strips.retain(|id, _| groups.iter().any(|(g, _)| g == id));
        let draw = |&(id, height): &(u64, Pixels)| {
            let view = self.strips.entry(id).or_insert_with(|| part(Which::Strip(id), cx)).clone();
            let look = StyleRefinement::default().flex_none().w_full().h(height);
            (id, AnyView::from(view).cached(look).into_any_element())
        };
        groups.iter().map(draw).collect()
    }

    pub fn status(&self) -> impl IntoElement + use<> {
        let look = StyleRefinement::default().flex_none().w_full().h(tokens::status());
        AnyView::from(self.status.clone()).cached(look)
    }
}

impl Render for Part {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drawn = self.root.update(cx, |root, cx| match self.which {
            Which::Sidebar => root.render_sidebar(window, cx),
            Which::Strip(group) => root.render_tabs(group, window, cx),
            Which::Status => root.render_status(window, cx),
        });
        drawn.unwrap_or_else(|_| div())
    }
}
