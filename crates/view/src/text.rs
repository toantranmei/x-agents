//! Chữ trên trang PDF: nằm ở đâu, đọc theo dòng nào, để bôi, chép và tìm.

use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Device, DrawMode, DrawProps, Image, ImageDrawProps, SoftMask,
};
use hayro::kurbo::{Affine, BezPath, Point, Rect, Vec2};
use icu_normalizer::{ComposingNormalizerBorrowed, DecomposingNormalizerBorrowed};
use std::ops::Range;

/// Chỗ nằm trên trang, đơn vị là điểm, gốc ở góc trên bên trái: trái, trên, phải, dưới.
pub type Area = [f32; 4];

#[derive(Debug, Default)]
pub struct Line {
    pub text: String,
    /// Mỗi chữ bắt đầu ở byte nào của `text`, và nằm ở đâu.
    letters: Vec<(usize, Area)>,
    pub area: Area,
}

#[derive(Debug, Default)]
pub struct Text {
    pub lines: Vec<Line>,
}

/// Một chỗ khớp có thể vắt qua vài dòng.
pub type Found = Vec<(usize, Range<usize>)>;

fn join(a: Area, b: Area) -> Area {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

impl Line {
    fn end_of(&self, at: usize) -> usize {
        self.letters.get(at + 1).map_or(self.text.len(), |l| l.0)
    }

    /// Phần `range` của dòng chiếm chỗ nào trên trang.
    pub fn span(&self, range: &Range<usize>) -> Option<Area> {
        let inside =
            |(at, (from, _)): &(usize, &(usize, Area))| *from < range.end && self.end_of(*at) > range.start;
        self.letters.iter().enumerate().filter(inside).map(|(_, l)| l.1).reduce(join)
    }

    /// Ranh giới giữa hai chữ gần `x` nhất, tính bằng byte.
    fn at(&self, x: f32) -> usize {
        let past = self.letters.iter().find(|(_, a)| x < (a[0] + a[2]) / 2.);
        past.map_or(self.text.len(), |l| l.0)
    }
}

impl Text {
    /// Điểm này rơi vào dòng nào, ở byte thứ mấy. Bấm ra ngoài thì lấy dòng gần nhất.
    pub fn spot(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let off = |v: f32, from: f32, to: f32| (from - v).max(v - to).max(0.);
        // Lệch trên dưới tính nặng hơn: ở cuối dòng ngắn thì vẫn là dòng đó, không phải dòng dài kế bên.
        let far = |l: &Line| off(y, l.area[1], l.area[3]) * 4. + off(x, l.area[0], l.area[2]);
        let near = self.lines.iter().enumerate().min_by(|a, b| far(a.1).total_cmp(&far(b.1)))?;
        Some((near.0, near.1.at(x)))
    }

    /// Mọi chỗ có `wanted`, không phân biệt hoa thường, và cũng thấy khi câu bị ngắt sang dòng sau.
    pub fn find(&self, wanted: &str) -> Vec<Found> {
        let wanted: Vec<char> = plain(wanted.trim());
        let Some(&first) = wanted.first() else { return Vec::new() };
        let mut all: Vec<(char, usize, Range<usize>)> = Vec::new();
        for (n, line) in self.lines.iter().enumerate() {
            for (at, c) in line.text.char_indices() {
                let place = at..at + c.len_utf8();
                all.extend(plain(c.encode_utf8(&mut [0; 4])).into_iter().map(|c| (c, n, place.clone())));
            }
            // Dòng ngắt cũng là một khoảng trắng.
            if all.last().is_some_and(|l| l.0 != ' ') {
                all.push((' ', n, line.text.len()..line.text.len()));
            }
        }
        let (mut out, mut from) = (Vec::new(), 0);
        while from + wanted.len() <= all.len() {
            let here = &all[from..from + wanted.len()];
            if here[0].0 != first || !here.iter().map(|l| l.0).eq(wanted.iter().copied()) {
                from += 1;
                continue;
            }
            let mut found = Found::new();
            for (_, line, place) in here {
                match found.last_mut().filter(|(n, _)| n == line) {
                    Some((_, range)) => range.end = place.end,
                    None => found.push((*line, place.clone())),
                }
            }
            found.retain(|(_, r)| !r.is_empty());
            out.push(found);
            from += wanted.len();
        }
        out
    }
}

/// Dạng để so: chữ thường, dấu tách khỏi chữ, chữ dính (ﬁ) tách ra. PDF tiếng Việt mỗi nơi ghi dấu một kiểu.
fn plain(text: &str) -> Vec<char> {
    let apart = DecomposingNormalizerBorrowed::new_nfkd().normalize(text);
    let lower = apart.chars().flat_map(char::to_lowercase);
    lower.map(|c| if c.is_whitespace() { ' ' } else { c }).collect()
}

/// Dấu rời ghép lại vào chữ, để dán ra chỗ khác vẫn là tiếng Việt bình thường.
pub fn whole(text: &str) -> String {
    ComposingNormalizerBorrowed::new_nfc().normalize(text).into_owned()
}

struct Letter {
    text: String,
    from: Point,
    to: Point,
    size: f64,
    area: Area,
}

/// Nghe trang được vẽ, và chỉ ghi lại chữ.
#[derive(Default)]
pub(crate) struct Reader {
    letters: Vec<Letter>,
}

/// Trang có nhiều chữ hơn thì phần sau không bôi được, thay vì làm đầy RAM.
const MOST: usize = 200_000;

impl Reader {
    fn add(&mut self, glyph: &Glyph<'_>, place: Affine) {
        let text = match glyph.as_unicode() {
            Some(BfString::Char(c)) => c.to_string(),
            Some(BfString::String(s)) => s,
            None => return,
        };
        let text: String = text.chars().filter(|c| !c.is_control() && *c != '\u{feff}').collect();
        if text.is_empty() || self.letters.len() >= MOST {
            return;
        }
        let wide = match glyph {
            Glyph::Outline(g) => g.advance_width(),
            Glyph::Type3(g) => g.advance_width(),
        };
        let wide = f64::from(wide.filter(|w| *w > 0.).unwrap_or(500.));
        let (from, to) = (place * Point::ZERO, place * Point::new(wide, 0.));
        let size = (place * Point::new(0., 1000.) - from).hypot();
        if !(from.is_finite() && to.is_finite() && size > 0.1) {
            return;
        }
        // Chữ đậm giả là in hai lần gần như chồng nhau.
        let twice = |l: &Letter| l.text == text && (l.from - from).hypot() < size * 0.08;
        if self.letters.iter().rev().take(3).any(twice) {
            return;
        }
        let b = place.transform_rect_bbox(Rect::new(0., -210., wide, 790.));
        let area = [b.x0 as f32, b.y0 as f32, b.x1 as f32, b.y1 as f32];
        self.letters.push(Letter { text, from, to, size, area });
    }

    pub(crate) fn finish(self) -> Text {
        let mut lines: Vec<Line> = Vec::new();
        let mut last: Option<Letter> = None;
        for letter in self.letters {
            let mut gap = false;
            let same = last.as_ref().is_some_and(|l| {
                let along = l.to - l.from;
                let along = if along.hypot() > 1e-6 { along / along.hypot() } else { Vec2::new(1., 0.) };
                let step = letter.from - l.to;
                let size = l.size.max(letter.size);
                let (ahead, aside) = (step.dot(along), step.cross(along).abs());
                gap = ahead > size * 0.18;
                aside < size * 0.45 && ahead > -size * 0.6 && ahead < size * 3.
            });
            if !same || lines.is_empty() {
                lines.push(Line { area: letter.area, ..Line::default() });
            }
            let line = lines.last_mut().expect("just added");
            let blank = letter.text.trim().is_empty();
            if same && gap && !blank && !line.text.ends_with(' ') {
                line.text.push(' ');
            }
            line.letters.push((line.text.len(), letter.area));
            line.text.push_str(if blank { " " } else { &letter.text });
            line.area = join(line.area, letter.area);
            last = Some(letter);
        }
        lines.retain(|l| !l.text.trim().is_empty());
        Text { lines }
    }
}

impl<'a> Device<'a> for Reader {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        for glyph in run.glyphs() {
            self.add(glyph, props.transform * glyph.transform());
        }
    }

    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode, _: bool, _: bool) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}
