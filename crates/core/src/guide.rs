//! Hướng dẫn cho agent: `x-agents guide` in ra. Claude nhận qua plugin của phần chạy nền; Codex và Cursor chỉ đọc skill
//! trong thư mục nhà, nên người dùng phải bấm cài. Chỉ ghi, sửa hay xoá đúng file do x-agents viết ra.

use crate::agents::Kind;
use crate::paths::{Paths, write_atomic};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use x_agents_lang::t;

/// Đầu file skill. `when` nói thêm lúc nào mới được dùng.
pub fn skill(when: &str) -> String {
    format!(
        "---\nname: x-agents\ndescription: Use when the user asks to create a worktree, work on several things in parallel, \
         hand work to another agent, open or watch another agent or terminal, or drive a real Chrome browser (open a \
         page, click, type, screenshot, end-to-end test). {when}\n---\n\n{TEXT}"
    )
}

/// Thư mục này agent mở ở chỗ khác cũng đọc, nên phải dặn chỉ dùng khi ở trong x-agents.
fn shared_skill() -> String {
    skill(
        "Only when the X_AGENTS_TERM or X_AGENTS_CHAT environment variable is set: then you run inside x-agents and the `x-agents` \
         command does these. Otherwise ignore this skill.",
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuideState {
    Absent,
    Installed,
    /// Có file ở đó nhưng không phải bản x-agents viết: người dùng đã sửa, hoặc của nơi khác.
    Foreign,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Guide {
    pub kind: Kind,
    pub path: PathBuf,
    pub state: GuideState,
}

/// Những agent phải cài mới biết.
pub const NEED: [Kind; 2] = [Kind::Codex, Kind::Cursor];

fn file_of(kind: Kind, user: &Path) -> Option<PathBuf> {
    // Codex đọc thư mục chung mà nhiều agent cùng dùng.
    let root = match kind {
        Kind::Codex => ".agents",
        Kind::Cursor => ".cursor",
        Kind::Claude => return None,
    };
    Some(user.join(root).join("skills").join("x-agents").join("SKILL.md"))
}

/// Dấu của những bản đã viết, để biết file còn nguyên không.
type Written = BTreeMap<PathBuf, String>;

fn note(paths: &Paths) -> PathBuf {
    paths.home.join("guides.json")
}

fn written(paths: &Paths) -> Written {
    std::fs::read(note(paths)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn keep(paths: &Paths, all: &Written) -> Result<(), String> {
    let body = serde_json::to_vec_pretty(all).map_err(|e| e.to_string())?;
    write_atomic(&note(paths), &body).map_err(|e| e.to_string())
}

fn mark(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn state_of(file: &Path, all: &Written) -> GuideState {
    let dir = file.parent().unwrap_or(file);
    if [dir, file].iter().any(|p| p.symlink_metadata().is_ok_and(|m| m.is_symlink())) {
        return GuideState::Foreign;
    }
    match std::fs::read(file) {
        Ok(body) if all.get(file).is_some_and(|m| *m == mark(&body)) => GuideState::Installed,
        Ok(_) => GuideState::Foreign,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => GuideState::Absent,
        Err(_) => GuideState::Foreign,
    }
}

pub fn look(paths: &Paths, user: &Path) -> Vec<Guide> {
    let all = written(paths);
    let of = |kind| file_of(kind, user).map(|path| Guide { kind, state: state_of(&path, &all), path });
    NEED.into_iter().filter_map(of).collect()
}

fn write(paths: &Paths, file: &Path) -> Result<(), String> {
    let fail = |e: std::io::Error| t!("Could not write {}: {e}", file.display());
    let body = shared_skill();
    let mut all = written(paths);
    // Ghi dấu trước: sập giữa chừng thì cùng lắm là file chưa có, không phải file lạ.
    all.insert(file.to_owned(), mark(body.as_bytes()));
    keep(paths, &all)?;
    std::fs::create_dir_all(file.parent().unwrap_or(file)).map_err(fail)?;
    write_atomic(file, body.as_bytes()).map_err(fail)
}

/// Cài hoặc gỡ. File không phải của x-agents thì không đụng tới.
pub fn set(paths: &Paths, user: &Path, kind: Kind, on: bool) -> Result<(), String> {
    let Some(file) = file_of(kind, user) else {
        return Err(t!("Claude already knows the x-agents command.").into());
    };
    let mut all = written(paths);
    let state = state_of(&file, &all);
    if state == GuideState::Foreign {
        return Err(t!("{} was changed or written by something else, so it was left alone.", file.display()));
    }
    if on {
        return write(paths, &file);
    }
    if state == GuideState::Installed {
        std::fs::remove_file(&file).map_err(|e| t!("Could not delete {}: {e}", file.display()))?;
        // Chỉ bỏ thư mục khi trống.
        let _ = file.parent().map(std::fs::remove_dir);
    }
    all.remove(&file);
    keep(paths, &all)
}

/// Bản mới của x-agents có thể có thêm lệnh: file nào còn nguyên như lúc viết thì viết lại.
pub fn refresh(paths: &Paths, user: &Path) {
    let now = mark(shared_skill().as_bytes());
    let all = written(paths);
    for file in NEED.into_iter().filter_map(|k| file_of(k, user)) {
        let old = all.get(&file).is_some_and(|m| *m != now);
        if old
            && state_of(&file, &all) == GuideState::Installed
            && let Err(e) = write(paths, &file)
        {
            eprintln!("{e}");
        }
    }
}

pub const TEXT: &str = "\
# x-agents

You are inside x-agents, which keeps terminals, git worktrees and agents running in the background.
Everything below is the `x-agents` command. Output is plain text. Your own terminal number is `$X_AGENTS_TERM`.

## Hand work to another agent

    id=$(x-agents agent claude -C <folder> 'what to do, with all the context it needs')
    x-agents wait $id                 # until it is done or needs an answer; prints the state and its last words
    x-agents text $id 200             # read more of its screen
    x-agents send $id 'follow-up'     # answer it or give the next step
    x-agents key $id esc              # stop its current turn
    x-agents agents                   # every open agent: number, kind, state, subagents, task, activity
    x-agents close $id                # when finished

Kinds: `claude`, `codex`, `cursor`. Optional: `--model <name>`, `--effort <level>`.
The other agent knows nothing about this conversation, so write the full task.
`x-agents wait` takes several numbers and returns when the first one changes; add `--all` to wait for all.
States: `running`, `waiting` (needs a person or you to answer), `done`, `monitoring` (it answered, but left something running in the background),
`failed` (its turn ended on an error), `interrupted` (a person stopped it), `gone`.
Do not send text to a terminal that you did not open unless the user asks.

### With a report that comes back by itself

`x-agents worker` does the same for work that takes long, with a worktree, a queue and an answer in one step:

    x-agents worker start --new fix/login 'the whole task'     # its own branch; or -C <folder>
    x-agents worker start --after 5 -C <folder> 'what builds on worker 5'
    x-agents worker send 5 'the next step, or the answer to its question'

In a chat of the app (`$X_AGENTS_CHAT` is set) the report arrives as your next message: start the workers, end your turn,
never poll. In a terminal, run `x-agents worker wait 5`. A worker you got a task from is asked with `x-agents worker ask`.
`x-agents worker` lists the rest.

## Do something later, on a schedule, or when something happens

    x-agents auto new --once --at 2h --ask 'look at the deploy again'
    x-agents auto new --every 'weekdays 9:00' --folder . --name 'CI check' --ask '...'
    x-agents auto new --every '*/30 * * * *' --folder . --run './sync.sh'      # a plain command, without an agent
    x-agents auto watch-pr owner/repo#12
    x-agents auto options                                                    # events and ways to write a time

It keeps working after you are gone, so make one only when the user asked for it, and say what you made.
`x-agents bot` talks to the user's bots, if they have any.

## Work in parallel without conflicts

A worktree is a separate folder and branch of the same project.

    dir=$(x-agents wt new . <branch>)                # . is the project you are in; prints the new folder
    x-agents agent claude -C \"$dir\" '…'
    x-agents ls                                      # projects, worktrees, terminals
    x-agents wt check . <branch>                     # what removing it would lose
    x-agents wt rm . <branch>                        # refuses when something would be lost

Make one when the user asks for a worktree or a separate branch, or when several agents would change the same
project at once. For a single task, stay in the folder you are in.
Use this command, not `git worktree add`: it copies the local files the project needs and shows up in the app.
It starts from the project's main branch. Add `--from <branch>` only when the user wants to build on another one;
uncommitted changes never come along. Name the branch after the task, like `fix/login`.
Do not remove a worktree unless the user asks, and never add `--force` on your own: it throws work away.

## Run a server or a long command in the background

    id=$(x-agents run -C <folder> pnpm dev)
    x-agents text $id 40

## Drive the browser

The user sees your page as a tab in their app and may be signed in to sites there. You have your own page in
each worktree and never take over the page they are reading. Leave passwords for them to type.

    x-agents web open http://localhost:3000
    x-agents web snapshot --only         # what you can use, numbered; without --only: the text too
    x-agents web click 12                # or '#save', 'text=Save', 'label=Email', 'role=button Save'
    x-agents web type 7 'text' --enter   # replaces what is in the field
    x-agents web click 12 --see          # do it, then show only what changed on the page
    x-agents web wait --for .result      # or 'some text', --url '*/done', --idle
    x-agents web shot page.png --labels  # look at it, with the snapshot numbers drawn on
    x-agents web console --errors        # and: network --failed
    x-agents web help cookies            # find any other command

For more than two or three steps, write them as one program. It is faster, and only what you print
comes back, so big pages never reach you:

    x-agents web run - <<'JS'
    web.open('http://localhost:3000/login')
    web.type('label=Email', 'a@b.c'); web.click('role=button Sign in')
    web.wait({ url: '*/home' })
    print(web.eval(() => [...document.querySelectorAll('li')].map(e => e.innerText)))
    JS

A number stays valid while its element is on the page. f1.3 is item 3 inside frame f1.
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touches_only_the_file_it_wrote() {
        let home = std::env::temp_dir().join(format!("x-agents-guide-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let (paths, user) = (Paths::at(home.join("own")), home.join("user"));
        std::fs::create_dir_all(&paths.home).unwrap();
        let state = |kind| look(&paths, &user).into_iter().find(|g| g.kind == kind).unwrap().state;
        let file = file_of(Kind::Codex, &user).unwrap();

        assert_eq!(state(Kind::Codex), GuideState::Absent);
        set(&paths, &user, Kind::Codex, true).unwrap();
        assert_eq!((state(Kind::Codex), state(Kind::Cursor)), (GuideState::Installed, GuideState::Absent));
        let body = std::fs::read_to_string(&file).unwrap();
        assert!(body.starts_with("---\nname: x-agents\ndescription: ") && body.contains("X_AGENTS_TERM"));

        // Bản cũ còn nguyên thì tự lên bản mới.
        std::fs::write(&file, "cũ").unwrap();
        keep(&paths, &Written::from([(file.clone(), mark("cũ".as_bytes()))])).unwrap();
        refresh(&paths, &user);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), body);

        // Người dùng đã sửa thì không ghi đè, không xoá.
        std::fs::write(&file, "của tôi").unwrap();
        assert_eq!(state(Kind::Codex), GuideState::Foreign);
        refresh(&paths, &user);
        assert!(
            set(&paths, &user, Kind::Codex, true).is_err() && set(&paths, &user, Kind::Codex, false).is_err()
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "của tôi");

        std::fs::write(&file, &body).unwrap();
        std::fs::write(file.with_file_name("khac.md"), "").unwrap();
        set(&paths, &user, Kind::Codex, false).unwrap();
        assert!(!file.exists() && file.with_file_name("khac.md").exists());
        // Tự tay xoá file thì lần sau không tự hiện lại.
        set(&paths, &user, Kind::Cursor, true).unwrap();
        std::fs::remove_file(file_of(Kind::Cursor, &user).unwrap()).unwrap();
        refresh(&paths, &user);
        assert_eq!(state(Kind::Cursor), GuideState::Absent);
        std::fs::remove_dir_all(home).unwrap();
    }
}
