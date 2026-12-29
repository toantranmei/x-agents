//! Bấm vào một liên kết thì mở được bằng những cách nào.

use super::context::reveal_label;
use super::*;
use crate::ask::bring;
use crate::launcher::native;
use crate::links::{self, How, Place as Path_, Reading, Target};
use crate::ui::atoms::icon;
use crate::ui::organisms::file_pane::exists;
use crate::ui::organisms::settings::Section;
use x_agents_core::files::Spot as FileSpot;
use x_agents_core::pictures::Picture;
use x_agents_core::scope::plain;

/// Một cách mở.
pub(super) struct Way {
    pub sign: &'static str,
    pub text: &'static str,
    #[allow(clippy::type_complexity)]
    pub run: Box<dyn Fn(&mut Root, &mut Window, &mut Context<Root>)>,
}

impl Way {
    fn new(
        sign: &'static str,
        text: &'static str,
        run: impl Fn(&mut Root, &mut Window, &mut Context<Root>) + 'static,
    ) -> Self {
        Self { sign, text, run: Box::new(run) }
    }
}

/// Chữ để chép, và chữ để hiện (thêm số dòng).
pub(super) fn shown(target: &Target) -> (String, String) {
    match target {
        Target::Web(url) | Target::App(url) => (url.clone(), url.clone()),
        Target::Picture(p) => {
            let path = plain(p.source.as_ref().unwrap_or(&p.file)).display().to_string();
            let named = p.source.is_some().then(|| path.clone());
            (path, named.unwrap_or_else(|| t!("Picture, {} × {}", p.width, p.height)))
        }
        Target::File(place) => {
            let read = place.reading();
            let name = place
                .spot
                .as_ref()
                .map_or_else(|| read.name.clone(), |s| plain(&s.path).display().to_string());
            let line = read.line.map_or(String::new(), |n| format!(":{n}"));
            let column = read.column.map_or(String::new(), |n| format!(":{n}"));
            (name.clone(), format!("{name}{line}{column}"))
        }
    }
}

/// Địa chỉ `file://` của một file, cho trình duyệt.
fn file_url(path: &Path) -> String {
    let path = plain(path).to_string_lossy().replace('\\', "/");
    let mut url = String::from(if path.starts_with('/') { "file://" } else { "file:///" });
    for byte in path.bytes() {
        match byte {
            b'%' | b'#' | b'?' | b' ' | 0x80.. => url.push_str(&format!("%{byte:02X}")),
            byte => url.push(byte as char),
        }
    }
    url
}

impl Root {
    /// Người dùng bấm vào `target`, in ra trong ô `id`.
    pub(crate) fn follow(
        &mut self,
        id: TermId,
        at: Point<Pixels>,
        target: Target,
        how: How,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            Target::Picture(p) if crate::pictures::is_broken(&p.file) => crate::pictures::again(&p.file, cx),
            Target::File(place) if place.spot.is_none() => {
                self.find_then_follow(id, at, place, how, window, cx)
            }
            target => {
                let mut ways = self.ways(id, &target);
                // App khác thì luôn phải thấy địa chỉ trước đã: chữ trong terminal có thể do bất kỳ ai in ra.
                let direct = how != How::Ask && !matches!(target, Target::App(_)) && !ways.is_empty();
                if !direct {
                    return self.show_ways(at, &target, ways, window, cx);
                }
                let which = usize::from(how == How::Other && ways.len() > 1);
                (ways.swap_remove(which).run)(self, window, cx);
            }
        }
    }

    fn find_then_follow(
        &mut self,
        id: TermId,
        at: Point<Pixels>,
        place: Path_,
        how: How,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(info) = self.terms.get(&id) else { return };
        let Some(client) = self.client_on(machine_of_term(id)).cloned() else { return };
        let (cwd, home) = (info.cwd.clone(), self.place_for(info));
        cx.spawn_in(window, async move |this, cx| {
            let found = match links::look(&client, id, home.clone(), place.names()).await {
                Ok(found) => found,
                Err(_) => look_by_hand(&client, id, &[cwd, home], &place).await,
            };
            let _ = this.update_in(cx, |this, window, cx| match found {
                Some(spot) => {
                    let place = Path_ { spot: Some(spot), ..place };
                    this.follow(id, at, Target::File(place), how, window, cx);
                }
                None => {
                    let shown = &place.reading().name;
                    this.say(t!("File not found: {shown}."), cx);
                }
            });
        })
        .detach();
    }

    /// Các cách mở, cách thường dùng đứng trước.
    pub(super) fn ways(&self, id: TermId, target: &Target) -> Vec<Way> {
        match target {
            Target::Web(url) => self.web_ways(id, url),
            Target::Picture(p) => self.picture_ways(id, p),
            Target::App(url) => {
                let url = url.clone();
                vec![Way::new(icon::EXTERNAL, t!("Open in another app"), move |_, _, cx| cx.open_url(&url))]
            }
            Target::File(place) => match &place.spot {
                Some(spot) => self.file_ways(spot, place.reading()),
                None => {
                    let place = place.clone();
                    vec![Way::new(icon::NOTE, t!("Open file"), move |this, w, cx| {
                        this.follow(id, w.mouse_position(), Target::File(place.clone()), How::Open, w, cx);
                    })]
                }
            },
        }
    }

    fn picture_ways(&self, id: TermId, picture: &Picture) -> Vec<Way> {
        let way = |sign, text, then: fn(&mut Root, PathBuf, &mut Window, &mut Context<Root>)| {
            let picture = picture.clone();
            Way::new(sign, text, move |this, w, cx| this.with_whole(id, &picture, then, w, cx))
        };
        let far = machine_of_term(id) != 0;
        vec![
            way(icon::SPLIT_RIGHT, t!("Open picture side by side"), |this, file, w, cx| {
                this.open_line(file, None, w, cx);
                this.newest_to_side(w, cx);
            }),
            way(icon::EYE, t!("Open picture"), |this, file, w, cx| this.open_line(file, None, w, cx)),
            match far {
                true => way(icon::EXTERNAL, t!("Download and open with default app"), |this, file, _, cx| {
                    this.download(file, true, cx);
                }),
                false => way(icon::EXTERNAL, t!("Open with default app"), |_, file, _, cx| {
                    cx.open_with_system(&native(&file));
                }),
            },
            way(icon::COPY, t!("Copy picture"), |this, file, _, cx| this.copy_picture(&file, cx)),
            way(icon::DISK, t!("Save to Downloads"), |this, file, _, cx| this.download(file, false, cx)),
        ]
    }

    /// Tìm bản gốc của ảnh rồi mới làm `then`. Không tìm được thì dùng bản đang vẽ.
    fn with_whole(
        &mut self,
        id: TermId,
        picture: &Picture,
        then: fn(&mut Root, PathBuf, &mut Window, &mut Context<Root>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(source) = picture.source.clone() {
            return then(self, source, window, cx);
        }
        let Some(client) = self.client_on(machine_of_term(id)).cloned() else { return };
        let file = picture.file.clone();
        cx.spawn_in(window, async move |this, cx| {
            let request = Request::PictureWhole { term: id, file: file.clone() };
            let whole = match crate::ask::ask(&client, request).await {
                Ok(Reply::Spot { spot: Some(spot) }) => spot.path,
                _ => file,
            };
            let _ = this.update_in(cx, |this, window, cx| then(this, whole, window, cx));
        })
        .detach();
    }

    fn copy_picture(&mut self, file: &Path, cx: &mut Context<Self>) {
        let Some(client) = self.client_on(machine_of_path(file)).cloned() else { return };
        let file = file.to_owned();
        let kind = match file.extension().and_then(|e| e.to_str()) {
            Some("jpg" | "jpeg") => ImageFormat::Jpeg,
            Some("gif") => ImageFormat::Gif,
            Some("webp") => ImageFormat::Webp,
            _ => ImageFormat::Png,
        };
        cx.spawn(async move |this, cx| {
            let read = crate::ask::read_file(&client, &file, None, 1 << 27, |_, _| {}).await;
            let _ = this.update(cx, |this, cx| match read {
                Ok(Some(whole)) => {
                    #[cfg(target_os = "linux")]
                    crate::ask::copy_picture(kind.mime_type(), whole.bytes.clone());
                    cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(kind, whole.bytes)));
                    this.say(t!("Picture copied."), cx);
                }
                Ok(None) => {}
                Err(e) => this.say(e, cx),
            });
        })
        .detach();
    }

    fn web_ways(&self, id: TermId, url: &str) -> Vec<Way> {
        let machine = machine_of_term(id);
        let out = url.to_owned();
        let out = Way::new(icon::EXTERNAL, t!("System browser"), move |this, w, cx| {
            this.open_link(machine, &out, w, cx);
        });
        let (tab, side) = (url.to_owned(), url.to_owned());
        // Đang làm ở máy khác thì trang vẫn chạy trên máy này: nét, mượt, và không cần trình duyệt bên đó.
        let show = move |this: &mut Root, url: String, w: &mut Window, cx: &mut Context<Root>| match machine {
            0 => this.open_inside(url, w, cx),
            _ => this.open_here(Some(url), w, cx),
        };
        let there = url.to_owned();
        let there = (machine != 0).then(|| {
            Way::new(icon::SCREEN, t!("Browser on that machine"), move |this, w, cx| {
                this.open_inside(there.clone(), w, cx);
            })
        });
        let tab = Way::new(icon::GLOBE, t!("x-agents browser"), move |this, w, cx| {
            show(this, tab.clone(), w, cx);
        });
        let side = Way::new(icon::SPLIT_RIGHT, t!("x-agents browser, side by side"), move |this, w, cx| {
            show(this, side.clone(), w, cx);
            this.newest_to_side(w, cx);
        });
        let inside = self.layout.links_inside || machine != 0 && launcher::web_of(url).is_some();
        let ways = if inside { [tab, out, side] } else { [out, tab, side] };
        ways.into_iter().chain(there).collect()
    }

    fn file_ways(&self, spot: &FileSpot, read: &Reading) -> Vec<Way> {
        let machine = machine_of_path(&spot.path);
        let path = || spot.path.clone();
        let mut ways = Vec::new();
        let outside = |sign, text| {
            let path = path();
            Way::new(sign, text, move |_, _, cx: &mut Context<Root>| cx.open_with_system(&native(&path)))
        };
        if spot.folder {
            if self.places().contains(&spot.path) {
                let path = path();
                ways.push(Way::new(icon::WORKTREE, t!("Switch to this worktree"), move |this, w, cx| {
                    this.select(path.clone(), w, cx);
                }));
            }
            if machine == 0 {
                ways.push(outside(icon::FOLDER, reveal_label()));
            }
            return ways;
        }
        let line = read.line;
        let (here, side) = (path(), path());
        ways.push(Way::new(icon::NOTE, t!("Open file"), move |this, w, cx| {
            this.open_line(here.clone(), line, w, cx);
        }));
        if machine == 0 {
            ways.push(outside(icon::EXTERNAL, t!("Open with default app")));
        } else {
            let path = path();
            ways.push(Way::new(
                icon::EXTERNAL,
                t!("Download and open with default app"),
                move |this, _, cx| {
                    this.download(path.clone(), true, cx);
                },
            ));
        }
        ways.push(Way::new(icon::SPLIT_RIGHT, t!("Open file side by side"), move |this, w, cx| {
            this.open_line(side.clone(), line, w, cx);
            this.newest_to_side(w, cx);
        }));
        let web = spot.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("html") || e == "htm");
        if web {
            let url = file_url(&spot.path);
            ways.push(Way::new(icon::GLOBE, t!("x-agents browser"), move |this, w, cx| {
                this.open_inside(url.clone(), w, cx);
            }));
        }
        let path = path();
        ways.push(if machine == 0 {
            Way::new(icon::FOLDER, reveal_label(), move |_, _, cx| cx.reveal_path(&native(&path)))
        } else {
            Way::new(icon::DISK, t!("Download"), move |this, _, cx| this.download(path.clone(), false, cx))
        });
        ways
    }

    /// Đưa tab vừa mở sang ô bên phải, nếu chỗ này chưa chia ô.
    fn newest_to_side(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let alone = self.layout.current().is_some_and(|p| !p.is_split());
        if let Some(id) = self.layout.focused().filter(|_| alone) {
            self.tab_to_side(id, crate::layout::Side::Right, window, cx);
        }
    }

    /// Tải một file ở máy khác về, vào Downloads hoặc chỗ tạm để mở ngay.
    pub(super) fn download(&mut self, path: PathBuf, open: bool, cx: &mut Context<Self>) {
        let Some(client) = self.client_on(machine_of_path(&path)).cloned() else { return };
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        // File ở ngay máy này thì chép xong tức thì, không cần báo trước.
        if machine_of_path(&path) != 0 {
            self.say(t!("Downloading {name} to this machine…"), cx);
        }
        let home = x_agents_core::os::home().filter(|_| !open).map(|h| h.join("Downloads"));
        let dir = home.unwrap_or_else(|| std::env::temp_dir().join("x-agents"));
        cx.spawn(async move |this, cx| {
            let saved = bring(&client, &path, &dir, open).await;
            let _ = this.update(cx, |this, cx| match saved {
                Ok(to) => {
                    this.say(t!("Saved to {}", to.display()), cx);
                    if open {
                        cx.open_with_system(&native(&to));
                    }
                }
                Err(e) => this.say(e, cx),
            });
        })
        .detach();
    }

    fn show_ways(
        &mut self,
        at: Point<Pixels>,
        target: &Target,
        ways: Vec<Way>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (copied, shown) = shown(target);
        let gear = |this: &mut Root, w: &mut Window, cx: &mut Context<Root>| {
            this.open_settings_at(Section::Terminal, w, cx);
        };
        let what = if matches!(target, Target::File(_) | Target::Picture(_)) {
            t!("Copy path")
        } else {
            t!("Copy link")
        };
        let mut menu = ContextMenu::new(at, cx).about(shown, copied, what, t!("Link settings"), gear);
        let asks = matches!(target, Target::App(_));
        for (i, way) in ways.into_iter().enumerate() {
            menu = menu.item(way.sign, way.text, move |this, w, cx| (way.run)(this, w, cx));
            if i < 2 && !asks {
                menu = menu.hint(Some(links::keys(i == 1).to_owned()));
            }
        }
        self.show_context(menu, window, cx);
    }
}

/// Máy kia còn dùng bản cũ, chưa biết tìm file theo chữ: tự thử từng chỗ.
async fn look_by_hand(
    client: &Arc<Client>,
    id: TermId,
    bases: &[PathBuf],
    place: &Path_,
) -> Option<FileSpot> {
    let scope = x_agents_core::scope::Scope { machine: machine_of_term(id) };
    for (which, name) in place.names().iter().enumerate() {
        let bare = name.strip_prefix("a/").or(name.strip_prefix("b/"));
        for name in std::iter::once(name.as_str()).chain(bare) {
            for base in bases {
                let rooted = name.starts_with('/');
                let path = if rooted { scope.path(Path::new(name)) } else { base.join(name) };
                let path: PathBuf = path.components().collect();
                if exists(client, &path).await {
                    return Some(FileSpot { path, folder: false, which });
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::file_url;
    use std::path::Path;

    #[test]
    fn writes_addresses_a_browser_can_open() {
        assert_eq!(file_url(Path::new("/tmp/báo cáo#1.html")), "file:///tmp/b%C3%A1o%20c%C3%A1o%231.html");
        assert_eq!(file_url(Path::new("/ssh:2/C:/web/a.html")), "file:///C:/web/a.html");
    }
}
