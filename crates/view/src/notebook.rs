//! Sổ tay Jupyter thành Markdown, kèm những hình nó vẽ ra.

use base64::Engine;
use serde_json::Value;

/// Hình trong sổ tay: tên dùng trong Markdown, loại, nội dung.
pub struct Picture {
    pub name: String,
    pub kind: Kind,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Png,
    Jpeg,
    Svg,
}

/// Kết quả in ra dài hơn thì cắt: vòng lặp in cả triệu dòng là chuyện thường.
const LONGEST: usize = 20_000;

pub fn read(text: &str) -> Result<(String, Vec<Picture>), String> {
    let book: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let cells = book["cells"].as_array().or_else(|| book["worksheets"][0]["cells"].as_array());
    let cells = cells.ok_or("this is not a notebook")?;
    let info = &book["metadata"];
    let named = info["language_info"]["name"].as_str().or(info["kernelspec"]["language"].as_str());
    let language = named.unwrap_or("python");
    let (mut out, mut pictures) = (String::new(), Vec::new());
    for cell in cells {
        let source = joined(if cell["source"].is_null() { &cell["input"] } else { &cell["source"] });
        match cell["cell_type"].as_str() {
            Some("markdown" | "heading") => {
                out.push_str(&with_attachments(source, &cell["attachments"], &mut pictures));
            }
            Some("raw") => fence(&mut out, "", &source),
            _ => {
                fence(&mut out, language, &source);
                for output in cell["outputs"].as_array().into_iter().flatten() {
                    show(&mut out, output, &mut pictures);
                }
            }
        }
        out.push_str("\n\n");
    }
    Ok((out, pictures))
}

/// Chữ trong sổ tay là một chuỗi, hoặc một danh sách dòng.
fn joined(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(lines) => lines.iter().filter_map(Value::as_str).collect(),
        _ => String::new(),
    }
}

fn fence(out: &mut String, language: &str, text: &str) {
    let text = text.trim_end();
    if text.is_empty() {
        return;
    }
    // Bên trong có sẵn dấu rào thì rào ngoài phải dài hơn.
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let bar = "`".repeat(longest.max(2) + 1);
    out.push_str(&format!("\n{bar}{language}\n{text}\n{bar}\n"));
}

fn show(out: &mut String, output: &Value, pictures: &mut Vec<Picture>) {
    let plain = |text: String| {
        let text = without_colors(&text);
        match text.char_indices().nth(LONGEST) {
            Some((at, _)) => format!("{}\n…", &text[..at]),
            None => text,
        }
    };
    if output["output_type"] == "error" || output["output_type"] == "pyerr" {
        return fence(out, "", &plain(joined_lines(&output["traceback"])));
    }
    if !output["text"].is_null() && output["data"].is_null() {
        return fence(out, "", &plain(joined(&output["text"])));
    }
    // Bản cũ để thẳng ở ngoài, không có `data`.
    let data = if output["data"].is_null() { output } else { &output["data"] };
    if let Some(name) = keep(data, pictures) {
        return out.push_str(&format!("\n![]({name})\n"));
    }
    if !data["text/markdown"].is_null() {
        out.push('\n');
        return out.push_str(&joined(&data["text/markdown"]));
    }
    fence(out, "", &plain(joined(&data["text/plain"])));
}

fn joined_lines(value: &Value) -> String {
    value.as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join("\n")
}

/// Cất hình đầu tiên tìm thấy, trả về tên của nó.
fn keep(data: &Value, pictures: &mut Vec<Picture>) -> Option<String> {
    let of = |kind: Kind, bytes: Option<Vec<u8>>| Some((kind, bytes?));
    let coded = |key: &str| {
        let text: String = joined(&data[key]).split_whitespace().collect();
        let found = (!text.is_empty()).then_some(text)?;
        base64::engine::general_purpose::STANDARD.decode(found).ok()
    };
    let drawn = joined(&data["image/svg+xml"]);
    let (kind, bytes) = of(Kind::Png, coded("image/png"))
        .or_else(|| of(Kind::Jpeg, coded("image/jpeg")))
        .or_else(|| of(Kind::Svg, (!drawn.is_empty()).then(|| drawn.into_bytes())))?;
    let name = format!("notebook:{}", pictures.len());
    pictures.push(Picture { name: name.clone(), kind, bytes });
    Some(name)
}

/// Hình dán thẳng vào ô Markdown được gọi bằng `attachment:tên`.
fn with_attachments(mut text: String, all: &Value, pictures: &mut Vec<Picture>) -> String {
    for (name, data) in all.as_object().into_iter().flatten() {
        if let Some(kept) = keep(data, pictures) {
            text = text.replace(&format!("attachment:{name}"), &kept);
        }
    }
    text
}

/// Lỗi của Python được tô màu bằng mã của terminal.
fn without_colors(text: &str) -> String {
    let (mut out, mut chars) = (String::new(), text.chars().peekable());
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            chars.by_ref().find(|c| c.is_ascii_alphabetic());
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notebook_reads_like_a_document() {
        let book = r##"{"metadata":{"language_info":{"name":"python"}},"cells":[
          {"cell_type":"markdown","source":["# Doanh thu\n","![x](attachment:a.png)"],"attachments":{"a.png":{"image/png":"AAEC"}}},
          {"cell_type":"code","source":"print(1)","outputs":[
            {"output_type":"stream","text":["1\n"]},
            {"output_type":"display_data","data":{"image/png":"AAEC\n","text/plain":["<Figure>"]}},
            {"output_type":"error","traceback":["\u001b[31mLỗi\u001b[0m","dòng 2"]}]},
          {"cell_type":"code","source":[],"outputs":[]}]}"##;
        let (text, pictures) = read(book).unwrap();
        assert!(text.starts_with("# Doanh thu\n![x](notebook:0)"), "{text}");
        assert!(text.contains("```python\nprint(1)\n```"));
        assert!(text.contains("```\n1\n```"));
        assert!(text.contains("![](notebook:1)") && !text.contains("<Figure>"));
        assert!(text.contains("```\nLỗi\ndòng 2\n```"), "{text}");
        assert_eq!(pictures.len(), 2);
        assert_eq!((pictures[1].kind, &pictures[1].bytes[..]), (Kind::Png, &[0, 1, 2][..]));
        assert!(read("{}").is_err() && read("abc").is_err());
    }

    #[test]
    fn fences_grow_around_fences() {
        let mut out = String::new();
        fence(&mut out, "", "a\n```\nb");
        assert_eq!(out, "\n````\na\n```\nb\n````\n");
    }
}
