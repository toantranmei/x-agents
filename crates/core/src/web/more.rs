//! Những việc agent và e2e cần thêm ngoài mở, bấm, gõ: hỏi về phần tử, chuột, cookie, mạng, giả lập máy.

use super::*;
use x_agents_lang::t;

/// Một thứ trên trang: số trong snapshot, hoặc `#id`, `//xpath`, `text=…`, `label=…`, `role=button Tên`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Item(pub String);

impl From<usize> for Item {
    fn from(n: usize) -> Self {
        Self(n.to_string())
    }
}

impl From<&str> for Item {
    fn from(s: &str) -> Self {
        Self(s.to_owned())
    }
}

impl Item {
    /// Khung và phần tử trong khung: `f2.7` là mục 7 của khung f2.
    pub(super) fn place(&self) -> Result<(usize, &str), String> {
        let in_frame = self.0.strip_prefix('f').and_then(|s| s.split_once('.'));
        Ok(match in_frame.and_then(|(n, rest)| Some((n.parse::<usize>().ok().filter(|n| *n > 0)?, rest))) {
            Some((_, "")) => return Err(t!("Missing element after {}", self.0)),
            Some(place) => place,
            None => (0, &self.0),
        })
    }
}

/// Máy giả lập: tên, rộng, cao, độ nét, hệ điều hành trong tên trình duyệt.
const DEVICES: &[(&str, u32, u32, f64, &str)] = &[
    ("iphone", 393, 852, 3., IOS),
    ("iphone-se", 375, 667, 2., IOS),
    ("iphone-max", 430, 932, 3., IOS),
    ("ipad", 820, 1180, 2., IPAD),
    ("pixel", 412, 915, 2.625, ANDROID),
    ("galaxy", 360, 780, 3., ANDROID),
];
const IOS: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Mobile/15E148 Safari/604.1";
const IPAD: &str = "Mozilla/5.0 (iPad; CPU OS 18_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Mobile/15E148 Safari/604.1";
const ANDROID: &str = "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Mobile Safari/537.36";

impl Page {
    pub(super) fn mouse(&self, kind: &str, at: (f64, f64), button: &str, count: u32) -> Result<(), String> {
        let held = match (kind, button) {
            ("mouseReleased", _) | (_, "none") => 0,
            (_, "right") => 2,
            (_, "middle") => 4,
            _ => 1,
        };
        let params = json!({
            "type": kind, "x": at.0, "y": at.1, "button": button, "buttons": held, "clickCount": count,
        });
        self.call("Input.dispatchMouseEvent", params).map(|_| ())
    }

    pub(super) fn press_at(&self, at: (f64, f64), button: &str, times: u32) -> Result<(), String> {
        self.show(at, true);
        self.mouse("mouseMoved", at, "none", 0)?;
        for count in 1..=times {
            self.mouse("mousePressed", at, button, count)?;
            self.mouse("mouseReleased", at, button, count)?;
        }
        Ok(())
    }

    pub(super) fn point(&self, item: &Item) -> Result<(f64, f64), String> {
        let at = self.ask_of("point", item, json!([]))?;
        let from = self.corner(item)?;
        Ok((at[0].as_f64().unwrap_or(0.) + from.0, at[1].as_f64().unwrap_or(0.) + from.1))
    }

    /// Góc trên trái của khung chứa phần tử, tính theo trang ngoài cùng.
    fn corner(&self, item: &Item) -> Result<(f64, f64), String> {
        let (frame, _) = item.place()?;
        if frame == 0 {
            return Ok((0., 0.));
        }
        let find = |all: Vec<Value>| all.into_iter().find(|f| f["n"] == frame);
        let one = find(self.frames()).ok_or(format!("Frame f{frame} is not visible"))?;
        Ok((one["x"].as_f64().unwrap_or(0.), one["y"].as_f64().unwrap_or(0.)))
    }

    /// Những khung lấy từ trang khác, như ô thanh toán hay đăng nhập.
    fn frames(&self) -> Vec<Value> {
        let all = if self.own { self.call("XAgents.frames", json!({})).ok() } else { None };
        all.and_then(|a| a["frames"].as_array().cloned()).unwrap_or_default()
    }

    /// Gõ vào ô đang chọn, kể cả khi ô nằm trong khung của trang khác.
    pub(super) fn insert(&self, text: &str) -> Result<(), String> {
        let method = if self.own { "XAgents.insert" } else { "Input.insertText" };
        self.call(method, json!({ "text": text })).map(|_| ())
    }

    /// Thiết lập còn hiệu lực chừng nào còn gắn vào trang, nên bảo plugin đừng gỡ ra.
    fn keep(&self, method: &str, params: Value) -> Result<(), String> {
        if self.own {
            self.call("XAgents.hold", json!({}))?;
        }
        self.call(method, params).map(|_| ())
    }

    fn is(&self, what: &str, item: &Item) -> Result<Value, String> {
        let (frame, item) = item.place()?;
        self.ask_in(frame, "is", json!([what, item]))
    }

    fn get(&self, what: &str, item: &Item, name: &str) -> Result<Value, String> {
        let (frame, item) = item.place()?;
        self.ask_in(frame, "get", json!([what, item, name]))
    }

    fn plugin(&self, method: &str, params: Value) -> Result<Value, String> {
        if self.own { self.call(method, params) } else { Err(needs_plugin().into()) }
    }
}

impl Browser {
    pub(super) fn more(
        self: &Arc<Self>,
        page: &Page,
        aim: &Aim,
        what: &str,
        args: &Value,
    ) -> Result<Answer, String> {
        let word = |key: &str| args[key].as_str().unwrap_or_default();
        let number = |key: &str| args[key].as_f64();
        let item = || args["item"].as_str().map(Item::from).ok_or(t!("Missing element"));
        let done = |text: &str| Ok(Answer::Text(text.to_owned()));
        let here = || {
            self.settle(aim);
            Ok(Answer::Text(self.describe(aim)))
        };
        match what {
            "click" => {
                let times = number("times").unwrap_or(1.) as u32;
                let button = if word("button").is_empty() { "left" } else { word("button") };
                page.press_at(page.point(&item()?)?, button, times)?;
                here()
            }
            "check" => {
                let (item, wanted) = (item()?, args["on"] == true);
                if page.is("checked", &item)? != wanted {
                    page.press_at(page.point(&item)?, "left", 1)?;
                    if page.is("checked", &item)? != wanted {
                        return Err("Clicked it, but it did not change".into());
                    }
                }
                done(if wanted { "checked" } else { "unchecked" })
            }
            "focus" | "view" | "highlight" | "clear" => {
                let item = item()?;
                page.ask_of(what, &item, json!([]))?;
                if what == "clear" && !page.get("value", &item, "")?.as_str().is_none_or(str::is_empty) {
                    page.press("Backspace")?;
                }
                done("done")
            }
            // Bôi đen: cùng một bước mà lệnh `type` làm trước khi thay chữ.
            "select_all" => page.ask_of("clear", &item()?, json!([])).and_then(|_| done("selected")),
            "write" => {
                page.insert(word("text"))?;
                done("typed")
            }
            "scroll" => {
                let at = page.ask_of("scroll", &item()?, json!([number("by").unwrap_or(0.)]))?;
                done(&format!("scrolled to {at}"))
            }
            "drag" => {
                let (from, to) = (page.point(&word("from").into())?, page.point(&word("to").into())?);
                // Cuộn tới đích có thể đã dời điểm đầu đi, nên hỏi lại.
                let from = page.point(&word("from").into()).unwrap_or(from);
                let to = page.point(&word("to").into()).unwrap_or(to);
                page.show(from, true);
                if page.own {
                    page.call("XAgents.drag", json!({ "from": [from.0, from.1], "to": [to.0, to.1] }))?;
                    page.show(to, false);
                    return here();
                }
                page.mouse("mouseMoved", from, "none", 0)?;
                page.mouse("mousePressed", from, "left", 1)?;
                for step in 1..=10 {
                    let part = f64::from(step) / 10.;
                    let at = (from.0 + (to.0 - from.0) * part, from.1 + (to.1 - from.1) * part);
                    page.mouse("mouseMoved", at, "left", 0)?;
                    std::thread::sleep(Duration::from_millis(16));
                }
                page.show(to, false);
                page.mouse("mouseReleased", to, "left", 1)?;
                here()
            }
            "mouse" => {
                let at = (number("x").unwrap_or(0.), number("y").unwrap_or(0.));
                let button = if word("button").is_empty() { "left" } else { word("button") };
                match word("do") {
                    "move" | "down" | "up" => page.show(at, word("do") == "down"),
                    _ => {}
                }
                match word("do") {
                    "move" => page.mouse("mouseMoved", at, "none", 0)?,
                    "down" => page.mouse("mousePressed", at, button, 1)?,
                    "up" => page.mouse("mouseReleased", at, button, 1)?,
                    "click" => page.press_at(at, button, 1)?,
                    "wheel" => {
                        let (dx, dy) = (number("dx").unwrap_or(0.), number("dy").unwrap_or(0.));
                        let turn =
                            json!({ "type": "mouseWheel", "x": at.0, "y": at.1, "deltaX": dx, "deltaY": dy });
                        page.call("Input.dispatchMouseEvent", turn)?;
                    }
                    other => return Err(t!("Unknown mouse action {other}")),
                }
                done("done")
            }
            "get" => match word("what") {
                "url" | "title" => {
                    let code = if word("what") == "url" { "location.href" } else { "document.title" };
                    page.eval(code, None).map(|v| Answer::Text(string(v)))
                }
                "count" => page.ask_of("count", &item()?, json!([])).map(|v| Answer::Text(string(v))),
                one => {
                    let read = page.get(one, &item()?, word("name"));
                    read.map(|v| Answer::Text(if v.is_null() { String::new() } else { string(v) }))
                }
            },
            "is" => page.is(word("what"), &item()?).map(|v| Answer::Text(string(v))),
            "wait" => self.wait_for(page, aim, args),
            "shot" => {
                if args["labels"] == true {
                    page.ask("labels", json!([true]))?;
                }
                let mut params = json!({ "format": if args["jpeg"] == true { "jpeg" } else { "png" } });
                if args["item"].is_string() {
                    let item = item()?;
                    let r = page.ask_of("rect", &item, json!([]))?;
                    let from = page.corner(&item)?;
                    let side = |i: usize, by: f64| r[i].as_f64().unwrap_or(0.) + by;
                    params["clip"] = json!({ "x": side(0, from.0), "y": side(1, from.1), "width": r[2], "height": r[3], "scale": 1 });
                    params["captureBeyondViewport"] = true.into();
                }
                if args["full"] == true {
                    let size = page.call("Page.getLayoutMetrics", json!({}))?["cssContentSize"].clone();
                    params["clip"] = json!({
                        "x": 0, "y": 0, "width": size["width"], "height": size["height"].as_f64().unwrap_or(800.).min(16000.), "scale": 1,
                    });
                    params["captureBeyondViewport"] = true.into();
                }
                let shot = page.call("Page.captureScreenshot", params);
                if args["labels"] == true {
                    let _ = page.ask("labels", json!([false]));
                }
                let shot = shot?;
                let data = shot["data"].as_str().unwrap_or_default();
                base64::engine::general_purpose::STANDARD
                    .decode(data)
                    .map(Answer::Picture)
                    .map_err(|e| e.to_string())
            }
            "snapshot" => {
                let (only, diff) = (args["only"] == true, args["diff"] == true);
                if args["item"].is_string() {
                    let item = item()?;
                    let (frame, _) = item.place()?;
                    let part = string(page.ask_of("snapshot", &item, json!([only]))?);
                    return Ok(Answer::Text(in_frame(&part, frame)));
                }
                let mut all = string(page.ask("snapshot", json!([null, only, diff]))?);
                for frame in page.frames() {
                    let n = frame["n"].as_u64().unwrap_or(0) as usize;
                    let Ok(inner) = page.ask_in(n, "snapshot", json!([null, only, diff])) else { continue };
                    let inner = in_frame(&string(inner), n);
                    let body = inner.splitn(4, '\n').nth(3).unwrap_or_default().trim_end();
                    if !body.is_empty() && body != "(nothing changed)" {
                        all.push_str(&format!(
                            "\n\nframe f{n} ({}):\n{body}",
                            frame["url"].as_str().unwrap_or_default()
                        ));
                    }
                }
                Ok(Answer::Text(all))
            }
            "json" => {
                let seconds = args["seconds"].as_u64().unwrap_or(120);
                let value = page.eval_for(word("code"), None, seconds)?;
                done(&if value.is_null() { String::new() } else { value.to_string() })
            }
            "console" => {
                let state = lock(&self.state);
                let logs = state.running.as_ref().and_then(|r| r.tabs.get(r.aim(aim)?)).map(|t| &t.logs);
                let bad = |l: &&String| {
                    args["errors"] != true || l.starts_with("error") || l.starts_with("exception")
                };
                let all: Vec<_> = logs.into_iter().flatten().filter(bad).cloned().collect();
                let from = all.len().saturating_sub(args["limit"].as_u64().unwrap_or(100) as usize);
                done(&if all.is_empty() { "(nothing logged)".into() } else { all[from..].join("\n") })
            }
            "cookies" => self.cookies(page, args),
            "storage" => {
                let kind = if word("kind") == "session" { "sessionStorage" } else { "localStorage" };
                let (key, value) = (json!(word("key")), json!(word("value")));
                let code = match word("do") {
                    "get" if word("key").is_empty() => format!("JSON.stringify({{...{kind}}}, null, 2)"),
                    "get" => format!("{kind}.getItem({key})"),
                    "set" => format!("{kind}.setItem({key}, {value}), 'done'"),
                    "delete" => format!("{kind}.removeItem({key}), 'done'"),
                    "clear" => format!("{kind}.clear(), 'done'"),
                    other => return Err(t!("Unknown action {other}")),
                };
                page.eval(&code, None).map(|v| Answer::Text(string(v)))
            }
            "network" => {
                page.plugin("XAgents.network", args.clone()).map(|v| Answer::Text(string(v["text"].clone())))
            }
            "route" => {
                page.plugin("XAgents.hold", json!({}))?;
                page.plugin("XAgents.route", args.clone()).map(|v| Answer::Text(string(v["text"].clone())))
            }
            "mark" => page.plugin("XAgents.mark", args.clone()).and_then(|_| done("done")),
            "notes" => {
                let tabs = self.state().tabs;
                let tab = tabs.iter().find(|t| t.id == page.target).ok_or("No such tab")?;
                if args["clear"] == true {
                    page.plugin("XAgents.mark", json!({ "do": "clear" }))?;
                }
                done(&if tab.more.marks.is_empty() {
                    "(no notes on this page)".into()
                } else {
                    marked(&tab.url, &tab.more.marks)
                })
            }
            "auth" => page.plugin("XAgents.auth", args.clone()).and_then(|_| done("done")),
            "headers" => {
                page.keep("Network.enable", json!({}))?;
                page.keep("Network.setExtraHTTPHeaders", json!({ "headers": args["headers"] }))?;
                done("done, for requests from now on")
            }
            "offline" => {
                page.keep("Network.enable", json!({}))?;
                let speed = json!({
                    "offline": args["on"], "latency": 0, "downloadThroughput": -1, "uploadThroughput": -1,
                });
                page.keep("Network.emulateNetworkConditions", speed)?;
                done(if args["on"] == true { "offline" } else { "online" })
            }
            "geo" => {
                let origin = string(page.eval("location.origin", None)?);
                let place = json!({
                    "latitude": args["lat"], "longitude": args["lon"], "accuracy": number("accuracy").unwrap_or(10.),
                });
                page.keep("Emulation.setGeolocationOverride", place)?;
                // Đã đặt vị trí giả thì trang được phép hỏi, khỏi hiện câu xin quyền.
                if page.own {
                    page.call("XAgents.allow", json!({ "origin": origin, "kind": "geolocation" }))?;
                } else {
                    let grant = json!({ "origin": origin, "permissions": ["geolocation"] });
                    page.pipe.call(None, "Browser.grantPermissions", grant)?;
                }
                done("done")
            }
            "media" => {
                let mut features = Vec::new();
                for (key, name) in [("scheme", "prefers-color-scheme"), ("motion", "prefers-reduced-motion")]
                {
                    if !word(key).is_empty() {
                        features.push(json!({ "name": name, "value": word(key) }));
                    }
                }
                page.keep(
                    "Emulation.setEmulatedMedia",
                    json!({ "media": word("media"), "features": features }),
                )?;
                done("done")
            }
            "device" => {
                let name = word("name").to_lowercase().replace(' ', "-");
                let Some((_, width, height, scale, agent)) = DEVICES.iter().find(|d| d.0 == name) else {
                    let known: Vec<_> = DEVICES.iter().map(|d| d.0).collect();
                    return Err(t!("There is no device \"{name}\". Available: {}", known.join(", ")));
                };
                let size =
                    json!({ "width": width, "height": height, "deviceScaleFactor": scale, "mobile": true });
                page.call("Emulation.setDeviceMetricsOverride", size)?;
                self.sized(true);
                page.keep("Emulation.setUserAgentOverride", json!({ "userAgent": agent }))?;
                page.keep("Emulation.setTouchEmulationEnabled", json!({ "enabled": true }))?;
                page.call("Page.reload", json!({}))?;
                here()
            }
            "reset" => {
                page.call("Emulation.clearDeviceMetricsOverride", json!({}))?;
                self.sized(false);
                if page.own {
                    page.call("XAgents.release", json!({}))?;
                } else {
                    for (method, params) in [
                        ("Emulation.setUserAgentOverride", json!({ "userAgent": "" })),
                        ("Emulation.setTouchEmulationEnabled", json!({ "enabled": false })),
                        ("Emulation.setEmulatedMedia", json!({ "media": "", "features": [] })),
                        ("Emulation.clearGeolocationOverride", json!({})),
                        ("Network.setExtraHTTPHeaders", json!({ "headers": {} })),
                    ] {
                        page.call(method, params)?;
                    }
                }
                done("back to normal")
            }
            "clipboard" => {
                let said = page.plugin("XAgents.clipboard", args.clone())?;
                done(said["text"].as_str().unwrap_or("done"))
            }
            "download" => {
                page.plugin("XAgents.expect", json!({ "path": word("file") }))?;
                page.press_at(page.point(&item()?)?, "left", 1)?;
                let (start, limit) = (Instant::now(), number("seconds").unwrap_or(60.));
                loop {
                    let said = page.call("XAgents.arrived", json!({}))?;
                    match said["state"].as_str() {
                        Some("xong") => return done(said["path"].as_str().unwrap_or_default()),
                        Some("huy" | "hong") => return Err("The download failed".into()),
                        _ if start.elapsed().as_secs_f64() > limit => {
                            page.call("XAgents.expect", json!({ "path": "" }))?;
                            return Err(format!("No finished download after {limit} s"));
                        }
                        _ => std::thread::sleep(Duration::from_millis(150)),
                    }
                }
            }
            other => Err(t!("Unknown action {other}")),
        }
    }

    fn wait_for(self: &Arc<Self>, page: &Page, aim: &Aim, args: &Value) -> Result<Answer, String> {
        let (start, gone) = (Instant::now(), args["gone"] == true);
        let limit = Duration::from_secs(args["seconds"].as_u64().unwrap_or(10));
        let (mut quiet, mut last) = (Instant::now(), Value::Null);
        loop {
            // Đang chuyển trang thì hỏi không được: coi như chưa thấy. Bộ chọn viết sai thì báo ngay.
            let there = if let Some(item) = args["item"].as_str() {
                match page.ask_of("seen", &item.into(), json!([])) {
                    Err(e) if e.starts_with("Bad") => return Err(e),
                    seen => seen.ok().and_then(|v| v.as_bool()),
                }
            } else if let Some(url) = args["url"].as_str() {
                page.eval("location.href", None).ok().map(|v| matches(url, v.as_str().unwrap_or_default()))
            } else if let Some(code) = args["code"].as_str() {
                page.eval(&format!("!!({code})"), None).ok().and_then(|v| v.as_bool())
            } else {
                // Trang yên: tải xong và nửa giây không có thêm gì tải về.
                let now =
                    page.eval("document.readyState + performance.getEntriesByType('resource').length", None);
                let now = now.unwrap_or_default();
                if now != last {
                    (quiet, last) = (Instant::now(), now);
                }
                let ready = last.as_str().is_some_and(|s| s.starts_with("complete"));
                Some(ready && quiet.elapsed() > Duration::from_millis(500))
            };
            if there == Some(!gone) {
                return Ok(Answer::Text(self.describe(aim)));
            }
            if start.elapsed() > limit {
                return Err(format!("Still waiting after {} s", limit.as_secs()));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn cookies(&self, page: &Page, args: &Value) -> Result<Answer, String> {
        let word = |key: &str| args[key].as_str().unwrap_or_default();
        let url = if word("url").is_empty() {
            string(page.eval("location.href", None)?)
        } else {
            word("url").into()
        };
        Ok(Answer::Text(match word("do") {
            "get" => {
                let all = page.call("Network.getCookies", json!({ "urls": [url] }))?["cookies"].clone();
                let all: Vec<_> = all.as_array().into_iter().flatten().collect();
                let line = |c: &&Value| {
                    let flags = [("httpOnly", " httpOnly"), ("secure", " secure")];
                    let flags: String =
                        flags.iter().filter(|(k, _)| c[*k] == true).map(|(_, s)| *s).collect();
                    let text = |k: &str| c[k].as_str().unwrap_or_default().to_owned();
                    format!("{}={}  {}{}{flags}", text("name"), text("value"), text("domain"), text("path"))
                };
                match word("name") {
                    "" if all.is_empty() => "(no cookies)".into(),
                    "" => all.iter().map(line).collect::<Vec<_>>().join("\n"),
                    name => all
                        .iter()
                        .find(|c| c["name"] == name)
                        .and_then(|c| c["value"].as_str())
                        .ok_or_else(|| format!("No cookie {name}"))?
                        .to_owned(),
                }
            }
            "set" => {
                let mut cookie = json!({ "name": word("name"), "value": word("value"), "url": url });
                for key in ["domain", "path", "sameSite", "secure", "httpOnly", "expires"] {
                    if !args[key].is_null() {
                        cookie[key] = args[key].clone();
                    }
                }
                let set = page.call("Network.setCookie", cookie)?;
                if set["success"] == false {
                    return Err("The browser refused this cookie".into());
                }
                "done".into()
            }
            "delete" => {
                page.call("Network.deleteCookies", json!({ "name": word("name"), "url": url }))?;
                "done".into()
            }
            other => return Err(t!("Unknown action {other}")),
        }))
    }
}

/// Số trong khung con được viết kèm tên khung: `[3]` thành `[f1.3]`.
fn in_frame(text: &str, frame: usize) -> String {
    if frame == 0 {
        return text.to_owned();
    }
    let line = |l: &str| {
        let sign = l.len() - l.trim_start_matches(['+', '-', ' ']).len();
        match l[sign..].strip_prefix('[') {
            Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => {
                format!("{}[f{frame}.{rest}", &l[..sign])
            }
            _ => l.to_owned(),
        }
    };
    text.lines().map(line).collect::<Vec<_>>().join("\n")
}

/// Mẫu địa chỉ: `*` là gì cũng được, không có `*` thì chỉ cần nằm trong địa chỉ.
pub(super) fn matches(pattern: &str, url: &str) -> bool {
    if !pattern.contains('*') {
        return url.contains(pattern);
    }
    let parts: Vec<&str> = pattern.split('*').filter(|p| !p.is_empty()).collect();
    let mut rest = url;
    for (i, part) in parts.iter().enumerate() {
        match rest.find(part) {
            Some(at) if i > 0 || pattern.starts_with('*') || at == 0 => rest = &rest[at + part.len()..],
            _ => return false,
        }
    }
    pattern.ends_with('*') || rest.is_empty()
}

#[cfg(test)]
mod tests {
    #[test]
    fn address_patterns() {
        let url = "https://a.vn/don/12?x=1";
        for good in ["/don/", "https://a.vn/*", "*/don/*", "*x=1", "https://*/12*"] {
            assert!(super::matches(good, url), "{good}");
        }
        for bad in ["/gio/", "http://a.vn/*", "*/don", "a.vn*"] {
            assert!(!super::matches(bad, url), "{bad}");
        }
    }
}
