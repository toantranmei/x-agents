//! Đi hết một thư mục bằng nhiều luồng, nhớ lại cỡ của từng thư mục con để bấm vào đâu cũng có số ngay.
//!
//! Mỗi thư mục là một việc. Luồng nào rảnh thì lấy việc tiếp theo; kết quả được ghi một lần cho cả thư mục, nên
//! các luồng gần như không phải chờ nhau. Chỉ nhớ thư mục, không nhớ từng file, trừ những file to.

use super::{guard, known};
use crate::os;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard};

/// Từ cỡ này trở lên thì kể tên từng file.
pub const BIG: u64 = 50_000_000;
/// Kể tối đa chừng này file.
const MOST: usize = 1000;

pub struct Node {
    pub parent: u32,
    pub name: Box<str>,
    /// Các file nằm thẳng trong nó; quét xong thì cộng cả bên trong.
    pub bytes: u64,
    pub files: u32,
    /// Giây Unix lần cuối có file đổi, không kể `.git` và những thứ tạo lại được.
    pub touched: u64,
    pub kind: Option<known::Kind>,
    /// Là một gói mà người dùng thấy như một file.
    pub package: bool,
    /// Có `.git` bên trong: gốc của một dự án.
    pub repo: bool,
    /// Đang ở trong một thứ đã được kể tên rồi: gói, thư mục tạo lại được, hay `.git`.
    pub inside: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct File {
    pub bytes: u64,
    pub touched: u64,
    pub dir: u32,
    pub name: Box<str>,
}

#[derive(Default)]
struct State {
    nodes: Vec<Node>,
    waiting: Vec<(u32, PathBuf)>,
    working: usize,
    /// Luồng đang chờ việc; không ai chờ thì khỏi gọi.
    idle: usize,
    big: BinaryHeap<Reverse<File>>,
    linked: HashSet<(u64, u64)>,
    refused: usize,
}

pub struct Scan {
    pub root: PathBuf,
    state: Mutex<State>,
    more: Condvar,
    stop: AtomicBool,
    done: AtomicBool,
}

/// Những gì cần cho một lần vẽ lúc đang quét.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sum {
    pub bytes: u64,
    pub files: u64,
    pub refused: usize,
}

pub(super) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Không đi vào: ổ ảo của hệ thống, bản thứ hai của cùng một ổ trên macOS, và ổ cắm thêm khi quét cả máy.
fn is_elsewhere(path: &Path) -> bool {
    const SKIP: &[&str] = &[
        "/proc",
        "/sys",
        "/dev",
        "/run",
        "/net",
        "/System/Volumes",
        "/Volumes",
        "/private/var/vm",
        "/mnt",
        "/media",
    ];
    cfg!(unix) && SKIP.iter().any(|s| path == Path::new(s))
}

impl Scan {
    pub fn new(root: PathBuf) -> Self {
        let first = Node {
            parent: 0,
            name: root.to_string_lossy().into(),
            bytes: 0,
            files: 0,
            touched: 0,
            kind: None,
            package: false,
            repo: false,
            inside: false,
        };
        let state = State { nodes: vec![first], waiting: vec![(0, root.clone())], ..State::default() };
        Self {
            root,
            state: Mutex::new(state),
            more: Condvar::new(),
            stop: AtomicBool::new(false),
            done: AtomicBool::new(false),
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, Relaxed);
        self.more.notify_all();
    }

    pub fn is_done(&self) -> bool {
        self.done.load(Relaxed)
    }

    /// Chạy tới khi hết. Bị dừng giữa chừng thì trả `false`.
    pub fn run(&self, threads: usize) -> bool {
        std::thread::scope(|scope| {
            for _ in 0..threads.max(1) {
                scope.spawn(|| self.work());
            }
        });
        if self.stop.load(Relaxed) {
            return false;
        }
        let mut state = lock(&self.state);
        add_up(&mut state.nodes);
        state.linked = HashSet::new();
        let packages: Vec<File> = (0u32..)
            .zip(&state.nodes)
            .filter(|(_, n)| n.package && !n.inside && n.bytes >= BIG)
            .map(|(_, n)| File { bytes: n.bytes, touched: n.touched, dir: n.parent, name: n.name.clone() })
            .collect();
        packages.into_iter().for_each(|f| keep(&mut state.big, f));
        self.done.store(true, Relaxed);
        true
    }

    fn work(&self) {
        let mut state = lock(&self.state);
        loop {
            if self.stop.load(Relaxed) {
                return;
            }
            let Some((id, path)) = state.waiting.pop() else {
                if state.working == 0 {
                    self.more.notify_all();
                    return;
                }
                state.idle += 1;
                state = self.more.wait(state).unwrap_or_else(|e| e.into_inner());
                state.idle -= 1;
                continue;
            };
            let inside = {
                let node = &state.nodes[id as usize];
                node.inside || node.package || node.kind.is_some() || &*node.name == ".git"
            };
            state.working += 1;
            drop(state);
            let found = read(&path, id, inside);
            state = lock(&self.state);
            state.working -= 1;
            let Some(found) = found else {
                state.refused += 1;
                if state.working == 0 && state.waiting.is_empty() {
                    self.more.notify_all();
                }
                continue;
            };
            let mut bytes = found.bytes;
            for (id, size) in found.linked {
                // File nối cứng nhiều nơi vẫn chỉ chiếm chỗ một lần.
                if state.linked.insert(id) {
                    bytes += size;
                }
            }
            let node = &mut state.nodes[id as usize];
            (node.bytes, node.files, node.touched, node.repo) =
                (bytes, found.files, found.touched, found.repo);
            for file in found.big {
                keep(&mut state.big, file);
            }
            for (node, path) in found.dirs {
                let next = state.nodes.len() as u32;
                state.nodes.push(node);
                state.waiting.push((next, path));
            }
            if state.idle > 0 {
                self.more.notify_all();
            }
        }
    }

    pub fn sum(&self) -> Sum {
        let state = lock(&self.state);
        let (bytes, files) = if self.is_done() {
            (state.nodes[0].bytes, u64::from(state.nodes[0].files))
        } else {
            state.nodes.iter().fold((0, 0), |(b, f), n| (b + n.bytes, f + u64::from(n.files)))
        };
        Sum { bytes, files, refused: state.refused }
    }

    /// Nhìn vào cây. Chưa quét xong thì không có gì để xem.
    pub fn look<T>(&self, work: impl FnOnce(&[Node], &[File]) -> T) -> Option<T> {
        self.is_done().then(|| {
            let state = lock(&self.state);
            let mut big: Vec<File> = state.big.iter().map(|f| f.0.clone()).collect();
            big.sort_by(|a, b| b.cmp(a));
            work(&state.nodes, &big)
        })
    }

    /// Vừa xoá xong: trừ khỏi cây để số trên trang đúng ngay, khỏi quét lại.
    pub fn forget(&self, path: &Path) {
        let mut state = lock(&self.state);
        let Some(parent) = path.parent().and_then(|p| find(&state.nodes, &self.root, p)) else { return };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let child = (0u32..).zip(&state.nodes).skip(1).find(|(_, n)| n.parent == parent && *n.name == *name);
        let gone = match child.map(|(i, n)| (i, n.bytes, n.files)) {
            Some((id, bytes, files)) => {
                let node = &mut state.nodes[id as usize];
                // Số thứ tự của mọi thư mục phải giữ nguyên, nên chỉ xoá tên.
                (node.name, node.bytes, node.files, node.kind) = ("".into(), 0, 0, None);
                let under: HashSet<u32> =
                    (0..state.nodes.len() as u32).filter(|i| up(&state.nodes, *i).any(|a| a == id)).collect();
                state.big.retain(|f| !under.contains(&f.0.dir));
                (bytes, files)
            }
            None => (0, 0),
        };
        let mut file = None;
        state.big.retain(|f| {
            let same = f.0.dir == parent && *f.0.name == *name;
            if same {
                file = Some(f.0.bytes);
            }
            !same
        });
        let (bytes, files) = if child_was(gone) { gone } else { (file.unwrap_or(0), 1) };
        let line: Vec<u32> = std::iter::once(parent).chain(up(&state.nodes, parent)).collect();
        for id in line {
            let node = &mut state.nodes[id as usize];
            node.bytes = node.bytes.saturating_sub(bytes);
            node.files = node.files.saturating_sub(files);
        }
    }
}

fn child_was((bytes, files): (u64, u32)) -> bool {
    bytes > 0 || files > 0
}

/// Các thư mục chứa `id`, từ gần tới xa.
pub fn up(nodes: &[Node], id: u32) -> impl Iterator<Item = u32> + '_ {
    std::iter::successors(Some(id), |&i| (i != 0).then(|| nodes[i as usize].parent)).skip(1)
}

pub fn path_of(nodes: &[Node], root: &Path, id: u32) -> PathBuf {
    let mut names: Vec<&str> = std::iter::once(id)
        .chain(up(nodes, id))
        .filter(|i| *i != 0)
        .map(|i| &*nodes[i as usize].name)
        .collect();
    names.reverse();
    let mut path = root.to_owned();
    path.extend(names);
    path
}

pub fn find(nodes: &[Node], root: &Path, path: &Path) -> Option<u32> {
    let mut at = 0;
    for part in path.strip_prefix(root).ok()?.iter() {
        let part = part.to_string_lossy();
        at = (0u32..).zip(nodes).skip(1).find(|(_, n)| n.parent == at && *n.name == *part)?.0;
    }
    Some(at)
}

fn keep(big: &mut BinaryHeap<Reverse<File>>, file: File) {
    big.push(Reverse(file));
    if big.len() > MOST {
        big.pop();
    }
}

/// Con luôn đứng sau cha trong danh sách, nên đi ngược một lượt là xong.
fn add_up(nodes: &mut [Node]) {
    for i in (1..nodes.len()).rev() {
        let (parent, bytes, files) = (nodes[i].parent as usize, nodes[i].bytes, nodes[i].files);
        let touched = if nodes[i].kind.is_some() || &*nodes[i].name == ".git" { 0 } else { nodes[i].touched };
        nodes[parent].bytes += bytes;
        nodes[parent].files += files;
        nodes[parent].touched = nodes[parent].touched.max(touched);
    }
}

#[derive(Default)]
struct Found {
    bytes: u64,
    files: u32,
    touched: u64,
    repo: bool,
    linked: Vec<((u64, u64), u64)>,
    big: Vec<File>,
    dirs: Vec<(Node, PathBuf)>,
}

fn read(dir: &Path, id: u32, inside: bool) -> Option<Found> {
    let mut found = Found::default();
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        let name = entry.file_name();
        found.repo |= name == ".git";
        if kind.is_dir() {
            let path = entry.path();
            if is_elsewhere(&path) || os::is_online_only(&entry) {
                continue;
            }
            let text = name.to_string_lossy();
            let kind = if !inside && known::is_named(&text) { known::kind(&path) } else { None };
            let package = !inside && guard::is_package(&name);
            let node = Node {
                parent: id,
                name: text.into(),
                bytes: 0,
                files: 0,
                touched: 0,
                kind,
                package,
                repo: false,
                inside,
            };
            found.dirs.push((node, path));
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let bytes = if kind.is_file() { os::weigh_file(&meta) } else { 0 };
        found.files += 1;
        // `.DS_Store` đổi mỗi lần mở Finder, không nói lên điều gì.
        if name != ".DS_Store" {
            found.touched = found.touched.max(crate::git::touched(&meta));
        }
        match os::hidden_id(&meta) {
            Some(id) => found.linked.push((id, bytes)),
            None => found.bytes += bytes,
        }
        if bytes >= BIG && !inside {
            let name = name.to_string_lossy().into();
            found.big.push(File { bytes, touched: crate::git::touched(&meta), dir: id, name });
        }
    }
    Some(found)
}
