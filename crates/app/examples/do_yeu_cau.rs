//! Đo thời gian daemon trả lời từng loại việc trên một dự án thật:
//! `X_AGENTS_HOME=/tmp/do cargo run --release -p x-agents-app --example do_yeu_cau -- <daemon> <dự án git> <file bất kỳ trong đó>`

use std::path::PathBuf;
use std::time::Instant;
use x_agents_core::client::Client;
use x_agents_core::grep::Query;
use x_agents_core::paths::Paths;
use x_agents_core::proto::{Reply, Request};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (exe, place, file) = (PathBuf::from(&args[1]), PathBuf::from(&args[2]), args[3].clone());
    let paths = Paths::from_env().expect("X_AGENTS_HOME");
    let client = Client::connect_or_start(&paths, &exe, |_| {}).expect("không nối được daemon");
    let Ok(Reply::Project { project }) = client.call(Request::ProjectAdd { path: place.clone() }) else {
        panic!("không thêm được dự án");
    };
    let time = |name: &str, request: &dyn Fn(usize) -> Request| {
        let mut all: Vec<f64> = (0..7)
            .map(|i| {
                let start = Instant::now();
                let reply = client.call(request(i));
                if let Err(e) = reply {
                    println!("{name}: {e}");
                }
                start.elapsed().as_secs_f64() * 1000.
            })
            .collect();
        let first = all[0];
        all.sort_by(f64::total_cmp);
        println!("{:>8.1} ms  lần đầu {first:>7.1}  {name}", all[3]);
    };
    let at = || place.clone();
    time("danh sách dự án, worktree", &|_| Request::ProjectList);
    time("danh sách nhánh", &|_| Request::BranchList { project: project.id.clone() });
    time("thay đổi so với commit", &|_| Request::Changes { place: at() });
    time("diff một file", &|_| Request::Diff { place: at(), path: file.clone(), old: None });
    time("trạng thái đẩy kéo", &|_| Request::RemoteLook { place: at() });
    time("tìm file theo tên", &|i| Request::FileFind {
        place: at(),
        query: ["term", "main ts", "button", "x", "git", "read", "zoom"][i].into(),
    });
    let wanted = |text: &str| Query { text: text.into(), ..Query::default() };
    time("tìm chữ trong mọi file, chữ hiếm", &|i| Request::TextFind {
        place: at(),
        query: wanted(["screencastFrameAck", "worktreeinclude", "setWindowOpenHandler"][i % 3]),
        asker: 1,
    });
    time("tìm chữ trong mọi file, chữ hay gặp", &|i| Request::TextFind {
        place: at(),
        query: wanted(["const", "terminal", "return"][i % 3]),
        asker: 1,
    });
    let log = |path| Request::Log { place: at(), path, skip: 0 };
    time("lịch sử commit, 200 dòng", &|_| log(None));
    if let Ok(Reply::Log { entries }) = client.call(log(None))
        && let Some(first) = entries.first()
    {
        time("mở một commit", &|_| Request::CommitLook { place: at(), hash: first.hash.clone() });
    }
    time("cây thư mục, 4 nhánh mở", &|_| Request::DirList {
        place: at(),
        dirs: ["", "src", "src/main", "src/shared"].map(String::from).into(),
        unless: None,
    });
    time("đọc một file", &|_| Request::FileRead {
        path: place.join(&file),
        from: 0,
        unless: None,
        most: None,
        within: None,
    });
    time("phiên agent cũ", &|_| Request::AgentSessions {
        cwd: at(),
        claude: "claude".into(),
        codex: "codex".into(),
        all: false,
    });
    time("hạn mức agent", &|_| Request::Usage);
    time("cổng web đang mở", &|_| Request::Ports { place: at() });
    time("kiểm tra trước khi xoá worktree", &|_| Request::WorktreeCheck {
        project: project.id.clone(),
        path: at(),
    });
    let start = Instant::now();
    match client.call(Request::WorktreeCreate {
        project: project.id.clone(),
        branch: "do-thu".into(),
        base: None,
    }) {
        Ok(Reply::Worktree { worktree }) => {
            println!("{:>8.1} ms  tạo worktree", start.elapsed().as_secs_f64() * 1000.);
            let id = project.id.clone();
            let start = Instant::now();
            let _ = client.call(Request::WorktreeWeigh { project: id.clone(), path: worktree.path.clone() });
            println!("{:>8.1} ms  cân dung lượng worktree", start.elapsed().as_secs_f64() * 1000.);
            let start = Instant::now();
            let done = client.call(Request::WorktreeRemove { project: id, path: worktree.path, force: true });
            println!("{:>8.1} ms  xoá worktree {}", start.elapsed().as_secs_f64() * 1000., done.is_ok());
        }
        other => println!("tạo worktree: {other:?}"),
    }
    let _ = client.call(Request::Shutdown { force: true });
}
