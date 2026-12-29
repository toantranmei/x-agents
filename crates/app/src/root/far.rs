//! Dùng máy khác mà như ngồi ở đó: nhớ nó có gì khi mất nối, gửi file và ảnh sang, mở web của nó, chọn thư mục trên nó.

use super::*;
use crate::launcher::web_of;
use crate::ui::organisms::desk_window::to_png;
use serde::{Deserialize, Serialize};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use x_agents_core::files::Folder;
use x_agents_core::scope::plain;
use x_agents_lang::t;

/// Khúc nhỏ để phím đang gõ chen vào giữa được, kể cả khi mạng chậm.
const PIECE: usize = 96 * 1024;
const LARGEST: u64 = 1024 * 1024 * 1024;

/// Dự án và terminal của một máy ở lần nối gần nhất.
#[derive(Serialize, Deserialize)]
struct Seen {
    projects: Vec<Project>,
    terms: Vec<TermInfo>,
}

/// Danh sách thư mục đang mở trong hộp thoại, để chọn chỗ trên máy khác.
pub(crate) struct Browse {
    pub machine: u16,
    pub input: Entity<TextInput>,
    pub here: PathBuf,
    pub up: Option<PathBuf>,
    pub all: Vec<Folder>,
    pub said: Option<String>,
}

/// Đường dẫn để gõ vào shell của máy đích.
fn typed(path: &str, windows: bool) -> String {
    let plain = |c: char| c.is_alphanumeric() || "/._-+@=,:".contains(c) || (windows && c == '\\');
    match (path.chars().all(plain), windows) {
        (true, _) => path.into(),
        (false, true) => format!("\"{path}\""),
        (false, false) => format!("'{}'", path.replace('\'', r"'\''")),
    }
}

/// Máy này dùng Windows không, đoán theo dạng đường dẫn của nó.
pub(crate) fn is_windows(place: &Path) -> bool {
    match machine_of_path(place) {
        0 => cfg!(windows),
        _ => plain(place).to_string_lossy().as_bytes().get(1) == Some(&b':'),
    }
}

impl Root {
    fn seen_file(&self, machine: u16) -> PathBuf {
        self.paths.home.join("machines").join(format!("{machine}.json"))
    }

    /// Lúc mở app, máy khác còn chưa nối: hiện những gì nó có ở lần trước.
    pub(crate) fn recall_machine(&mut self, machine: u16) {
        let read = std::fs::read(self.seen_file(machine)).ok();
        let Some(seen) = read.and_then(|b| serde_json::from_slice::<Seen>(&b).ok()) else { return };
        // Số của máy có thể đã được cấp cho máy khác.
        self.projects.extend(seen.projects.into_iter().filter(|p| machine_of_project(&p.id) == machine));
        let terms = seen.terms.into_iter().filter(|t| machine_of_term(t.id) == machine);
        self.terms.extend(terms.map(|t| (t.id, t)));
        self.sort_projects();
    }

    /// Ghi lại những gì các máy đang nối có, nếu đã khác lần ghi trước.
    pub(crate) fn note_machines(&mut self) {
        let ready = self.hosts.iter().filter(|h| h.id != 0 && h.client().is_some());
        for machine in ready.map(|h| h.id).collect::<Vec<_>>() {
            let projects = self.projects.iter().filter(|p| machine_of_project(&p.id) == machine);
            let terms = self.terms.values().filter(|t| machine_of_term(t.id) == machine);
            let seen = Seen {
                projects: projects.cloned().collect(),
                terms: terms
                    .map(|t| {
                        let mut t = t.clone();
                        // Trạng thái đổi liên tục và lần sau cũng không còn đúng.
                        if let Some(agent) = &mut t.agent {
                            (agent.state, agent.since) = (x_agents_core::status::State::Ready, 0);
                            agent.note.clear();
                            agent.children.clear();
                        }
                        t
                    })
                    .collect(),
            };
            let Ok(body) = serde_json::to_vec(&seen) else { continue };
            let mut hash = DefaultHasher::new();
            body.hash(&mut hash);
            let hash = hash.finish();
            if self.noted.insert(machine, hash) == Some(hash) {
                continue;
            }
            let file = self.seen_file(machine);
            let done = std::fs::create_dir_all(file.parent().unwrap_or(&self.paths.home))
                .and_then(|()| write_atomic(&file, &body));
            if let Err(e) = done {
                eprintln!("Could not remember the machine {machine}: {e}");
            }
        }
    }

    pub(crate) fn forget_machine(&mut self, machine: u16) {
        self.noted.remove(&machine);
        let _ = std::fs::remove_file(self.seen_file(machine));
    }

    // ── File và ảnh ──

    /// Thả file vào terminal: máy này thì gõ đường dẫn, máy khác thì gửi file sang trước.
    pub(crate) fn drop_files(&mut self, term: TermId, files: Vec<PathBuf>, cx: &mut Context<Self>) {
        if machine_of_term(term) != 0 {
            return self.send_over(term, files.into_iter().map(Load::File).collect(), cx);
        }
        let paths = files.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        self.type_paths(term, paths, cx);
    }

    /// Dán ảnh. Agent ở máy khác không đọc được clipboard của máy này, nên ảnh thành file rồi gửi sang.
    pub(crate) fn drop_picture(&mut self, term: TermId, image: Image, cx: &mut Context<Self>) {
        self.send_over(term, vec![Load::Picture(image)], cx);
    }

    fn type_paths(&self, term: TermId, paths: Vec<String>, cx: &mut Context<Self>) {
        let windows = self.terms.get(&term).is_some_and(|t| is_windows(&t.cwd));
        let line: String = paths.iter().map(|p| typed(p, windows) + " ").collect();
        self.with_view(term, cx, |v, cx| v.put(&line, cx));
    }

    fn send_over(&mut self, term: TermId, loads: Vec<Load>, cx: &mut Context<Self>) {
        self.send_files(
            machine_of_term(term),
            loads,
            move |this, paths, cx| this.type_paths(term, paths, cx),
            cx,
        );
    }

    /// Thả file từ ngoài vào cây thư mục: chép vào `dir` của `place`.
    pub(crate) fn bring_files(
        &mut self,
        place: PathBuf,
        dir: String,
        files: Vec<PathBuf>,
        done: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let machine = machine_of_path(&place);
        let bring = move |this: &mut Self, from: Vec<PathBuf>, take, cx: &mut Context<Self>| {
            let Some(client) = this.client_on(machine).cloned() else { return };
            cx.spawn(async move |this, cx| {
                let result = crate::ask::ask(&client, Request::FileBring { place, dir, from, take }).await;
                let _ = this.update(cx, |this, cx| match result {
                    Ok(_) => done(this, cx),
                    Err(e) => this.say(e, cx),
                });
            })
            .detach();
        };
        if machine == 0 {
            return bring(self, files, false, cx);
        }
        let loads = files.into_iter().map(Load::File).collect();
        self.send_files(
            machine,
            loads,
            move |this, paths, cx| bring(this, paths.into_iter().map(PathBuf::from).collect(), true, cx),
            cx,
        );
    }

    fn send_files(
        &mut self,
        machine: u16,
        loads: Vec<Load>,
        then: impl FnOnce(&mut Self, Vec<String>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client_on(machine).cloned() else { return };
        let name = self.host(machine).map_or_else(String::new, |h| h.name.clone());
        let (tx, rx) = async_channel::unbounded();
        let (paths, remote) = (self.paths.clone(), self.host(machine).and_then(|h| h.remote.clone()));
        std::thread::spawn(move || {
            // Thứ nặng đi đường riêng. Mở không được thì vẫn gửi chung đường.
            let heavy = loads.iter().any(Load::is_heavy);
            let side = remote.filter(|_| heavy).and_then(|m| machines::side_line(&paths, &m).ok());
            let client = side.unwrap_or(client);
            let done = loads.into_iter().map(|load| load.send(&client, &tx)).collect::<Result<Vec<_>, _>>();
            let _ = tx.send_blocking(Told::Done(done));
        });
        let here = machine == 0;
        cx.spawn(async move |this, cx| {
            let mut said = false;
            let mut then = Some(then);
            while let Ok(told) = rx.recv().await {
                let going = this.update(cx, |this, cx| match told {
                    // Ảnh nhỏ qua mạng nhanh thì xong trước khi kịp đọc chữ: đừng nháy.
                    Told::At(file, part) if !here && part < 100 => {
                        said = true;
                        this.say(t!("Sending {file} to {name}: {part}%"), cx);
                    }
                    Told::At(..) => {}
                    Told::Done(Ok(paths)) => {
                        if said {
                            this.notice = None;
                            cx.notify();
                        }
                        if let Some(then) = then.take() {
                            then(this, paths, cx);
                        }
                    }
                    Told::Done(Err(e)) => this.say(e, cx),
                });
                if going.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    // ── Web ──

    /// Mở một liên kết in ra ở `machine`. `localhost` ở đó là của máy đó, nên phải đưa cổng về đây trước.
    pub(crate) fn open_link(&mut self, machine: u16, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        match web_of(url).filter(|_| machine != 0) {
            Some(web) => self.open_web(machine, web, window, cx),
            None => cx.open_url(url),
        }
    }

    // ── Chọn thư mục ──

    /// Xem thư mục `at` của máy đó ngay trong hộp thoại; chọn tới đâu, ô `input` theo tới đó.
    pub(crate) fn browse(
        &mut self,
        machine: u16,
        input: Entity<TextInput>,
        at: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let set = at.is_some();
        self.ask_on(machine, Request::Folders { at }, window, cx, move |this, result, _, cx| {
            let Some(dialog) = &mut this.dialog else { return };
            match result {
                Ok(Reply::Folders { here, up, all }) => {
                    let text = plain(&here).display().to_string();
                    // Gốc của Windows chỉ là danh sách ổ đĩa, không phải một thư mục.
                    if set && text != "/" {
                        input.update(cx, |i, cx| i.set(&text, cx));
                    }
                    dialog.browse = Some(Browse { machine, input, here, up, all, said: None });
                }
                Ok(_) => {}
                Err(e) => match &mut dialog.browse {
                    Some(browse) => browse.said = Some(e),
                    None => dialog.error = Some(e),
                },
            }
            cx.notify();
        });
    }

    /// Bấm "Chọn…": mở danh sách ở chỗ đang gõ, hoặc đóng nó lại.
    pub(crate) fn toggle_browse(
        &mut self,
        machine: u16,
        input: Entity<TextInput>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = &mut self.dialog else { return };
        if dialog.browse.take().is_some() {
            return cx.notify();
        }
        let typed = input.read(cx).text().trim().to_owned();
        let at = (!typed.is_empty()).then(|| begin::typed_path(machine, &typed));
        self.browse(machine, input, at, window, cx);
    }
}

enum Told {
    At(String, u64),
    Done(Result<Vec<String>, String>),
}

/// Thứ cần gửi sang.
enum Load {
    File(PathBuf),
    Picture(Image),
}

impl Load {
    fn is_heavy(&self) -> bool {
        const HEAVY: u64 = 256 * 1024;
        match self {
            Load::File(path) => path.metadata().is_ok_and(|m| m.len() > HEAVY),
            Load::Picture(image) => image.bytes.len() as u64 > HEAVY,
        }
    }

    fn send(self, client: &Client, tell: &async_channel::Sender<Told>) -> Result<String, String> {
        let (name, size, mut source): (String, u64, Box<dyn Read>) = match self {
            Load::File(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let meta = path.metadata().map_err(|e| t!("Could not read {name}: {e}"))?;
                if meta.is_dir() {
                    return Err(t!("{name} is a folder. Drop files one by one, or compress it first."));
                }
                if meta.len() > LARGEST {
                    return Err(t!("{name} is larger than 1 GB, too large to send this way."));
                }
                let file = std::fs::File::open(&path).map_err(|e| t!("Could not read {name}: {e}"))?;
                (name, meta.len(), Box::new(file))
            }
            Load::Picture(image) => {
                let png = to_png(image)?;
                ("anh.png".into(), png.len() as u64, Box::new(std::io::Cursor::new(png)))
            }
        };
        use base64::Engine;
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let key = format!("{:x}", nanos.as_nanos());
        let (mut from, mut told) = (0, Instant::now());
        loop {
            let mut piece = Vec::with_capacity(PIECE);
            let read = source.by_ref().take(PIECE as u64).read_to_end(&mut piece);
            read.map_err(|e| t!("Reading {name} failed halfway: {e}"))?;
            let data = base64::engine::general_purpose::STANDARD.encode(&piece);
            let put = Request::FilePut { key: key.clone(), name: name.clone(), from, data };
            let Reply::Text { text } = client.call(put)? else {
                return Err(t!("Unexpected reply from the other machine").into());
            };
            from += piece.len() as u64;
            if piece.len() < PIECE {
                return Ok(text);
            }
            if told.elapsed() > Duration::from_millis(400) {
                told = Instant::now();
                let _ = tell.try_send(Told::At(name.clone(), from * 100 / size.max(1)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{is_windows, typed};
    use std::path::Path;
    use x_agents_core::scope::Scope;

    #[test]
    fn paths_fit_the_shell_they_go_to() {
        assert_eq!(typed("/a/b.png", false), "/a/b.png");
        assert_eq!(typed("/a/b c's.png", false), r"'/a/b c'\''s.png'");
        assert_eq!(typed("C:/Users/Toan Tran/a.png", true), "\"C:/Users/Toan Tran/a.png\"");
        let on_machine = |machine, path| Scope { machine }.path(Path::new(path));
        assert!(is_windows(&on_machine(2, "D:/web")) && !is_windows(&on_machine(2, "/web")));
    }
}
