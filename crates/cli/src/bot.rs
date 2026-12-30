//! `x-agents bot|worker|auto`: bot, người làm và việc tự động. Chủ yếu cho agent gọi, nên chữ in ra là tiếng Anh, ngắn,
//! và có `--json` cho ai muốn đọc bằng máy.

use crate::{Res, connect, odd, there};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use x_agents_core::agents::{KINDS, Kind};
use x_agents_core::bots::{
    self, Act, Ask, Bot, BotId, Item, ItemChange, Job, Link, NewTree, Place, Role, Routine, Rule, Said,
    Status, Trigger, View, What, Who, Worker, WorkerState, templates, when,
};
use x_agents_core::chat::Mode;
use x_agents_core::client::Client;
use x_agents_core::paths::Paths;
use x_agents_core::proto::{Reply, Request, TermId};
use x_agents_lang::t;

const BOT: &str = "\
x-agents bot: agents with a name, a memory and a job

  bot list                                   every bot, what it is for and how many items need you
  bot show <bot>
  bot new <name> --purpose '...' [--template <key>] [--agent claude|codex|cursor] [--model m] [--effort e]
                 [--command '...'] [--project <folder>] [--mode ask|edits|plan|auto|full]
  bot templates
  bot tell <bot> '...' [--new]               write to it as its owner; --new opens a separate chat
  bot ask <bot> '...' [--item n] [--new]     ask it as another agent; its answer comes back to this chat
  bot pause|resume <bot>
  bot remove <bot> [--files]                 --files also deletes its home folder
  bot export <bot> <file>                    its instructions, skills and automations; never its memory
  bot import <file>
  bot bring [<folder> [--go]]                bots of OpenClaw and Hermes on this machine; with a folder: what would
                                             come over; --go does it
  bot forget '<words of the line>' [--bot b] take a fact out of MEMORY.md
  bot tell-owner '...'                       from a bot: write to its owner on Telegram
  bot suggest --title '...' --ask '...' [--why '...'] [--link url]
  bot offer <name> --purpose '...' [--agent a]   from a bot: propose another bot, the owner decides
  bot tools <bot> [add <name> <url or command> | rm <name>]   MCP servers only this bot gets
  bot spares <bot> [<agent or command>... | none]   what it goes on with, in order, when its usage limit is reached,
                                             for example: claude-g codex. --agent says whose commands they are
  bot move <chat> <command>                  go on in this chat with another account or agent, for example claude-g
  bot look <bot>                             look around now for things to suggest
  bot tidy <bot>                             tidy its memory now

  bot item list [--bot b | --all] [--status s] [--closed]
  bot item show <n>
  bot item add --title '...' [--about '...'] [--done-means '...'] [--status s] [--note '...'] [--link x] [--bot b]
  bot item set <n> [--status s] [--note '...'] [--say '...'] [--title '...'] [--about '...'] [--done-means '...']
                   [--ask '...' --option 'A|what it means' --option 'B' --best 1 --many]... [--attach file]...
                   [--if-version v] [--force]
  bot item done <n> [--say '...']            bot item cancel <n> --note 'why'
  bot item say <n> '...' [--attach file]
  bot item link <n> <url | worker:5 | auto:3 | file>
  bot item give <n> <bot | me> [--note '...']
        statuses: needs-you, in-progress, waiting, planned, done, canceled

  bot group list                             bot group say <group> [--under <message number>] '...'
";

const WORKER: &str = "\
x-agents worker: give a task to another agent; its last message comes back to this chat

  worker start [--new <branch> [--project p] [--from base] | -C <folder>] [--item n] [--after n]... [--title '...']
               [--agent claude|codex|cursor] [--model m] [--effort e] [--command '...'] [--mode ask|edits|plan|auto|full]
               [--machine <name>]          on another machine, with --new and --project as that machine names it
               'the whole task' (or --file <path>)
  worker list [--all]                        worker show <n>
  worker send <n> '...' [--now]              the next step, or the answer to its question; --now interrupts it
  worker stop <n>
  worker wait <n>... [--timeout seconds]     only for terminals; in a chat the report arrives by itself
  worker ask '...'                           from a worker: ask whoever gave you the task, then end your turn
  worker machines [add <name> <me@host> | rm <name>]   machines that take tasks from here, over SSH.
                                             Paired machines are turned on in the app, in the bots overview
  worker machines take on|off                let other machines give tasks to this one
  worker forget <n | --all>                  close finished ones; worktrees stay
";

const AUTO: &str = "\
x-agents auto: start work later, on a schedule, or when something happens

  auto new (--ask 'for an agent' | --run 'command' | --say 'message to the owner' | --file <path>) [--name '...']
           when:   --every 'weekdays 9:00' | --every '*/30 * * * *' | --at 2h | --at '2026-12-31 09:00' | --on '<event>'
           once:   --once [--by 2h]          a reminder or a wait; --by wakes it even if nothing happened
           where:  --here | --home | --fresh | --folder <dir> | --worktree <project> [--from base] | --group <group>
           more:   --check 'command' [--check-timeout s]   runs first; a non-zero exit skips that run, without an agent
                   --overlap                 start even while the previous run is still going
                   --bot b --item n --agent a --model m --effort e --mode x --command '...' --off
  auto options                               the events and the ways to write a time
  auto list [--all]                          auto show <n>            auto run <n>
  auto on|off <n>                            auto remove <n>          auto key <n>     a new address for its web call
  auto set <n> [the same options as new]
  auto watch-pr <owner/repo#12>              wake this chat when the pull request needs something
";

/// Tuỳ chọn theo đúng thứ tự gõ, vì `--option` thuộc về `--ask` đứng trước nó.
struct Args<'a> {
    words: Vec<&'a str>,
    flags: Vec<(&'a str, &'a str)>,
}

const SWITCHES: &[&str] = &[
    "--json",
    "--all",
    "--closed",
    "--new-chat",
    "--files",
    "--many",
    "--force",
    "--now",
    "--once",
    "--overlap",
    "--here",
    "--home",
    "--fresh",
    "--off",
];

impl<'a> Args<'a> {
    fn read(all: &[&'a str], switches: &[&str], known: &[&str]) -> Res<Self> {
        let mut out = Self { words: Vec::new(), flags: Vec::new() };
        let mut rest = all.iter();
        while let Some(&one) = rest.next() {
            if one == "--" {
                out.words.extend(rest);
                break;
            }
            // Chỉ nhận chữ trông như tuỳ chọn; lời dặn bắt đầu bằng `-` thì để sau `--`.
            if !(one.starts_with("--") || one == "-C") {
                out.words.push(one);
                continue;
            }
            if SWITCHES.contains(&one) || switches.contains(&one) {
                out.flags.push((one, ""));
                continue;
            }
            if !known.contains(&one) {
                return Err(t!("Unknown option {one}. Put text that starts with - after --."));
            }
            out.flags.push((one, rest.next().ok_or_else(|| t!("{one} needs a value"))?));
        }
        Ok(out)
    }

    fn get(&self, name: &str) -> Option<&'a str> {
        self.flags.iter().rev().find(|(n, _)| *n == name).map(|(_, v)| *v)
    }

    fn all(&self, name: &str) -> Vec<&'a str> {
        self.flags.iter().filter(|(n, _)| *n == name).map(|(_, v)| *v).collect()
    }

    fn on(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    fn number(&self, name: &str) -> Res<Option<u32>> {
        self.get(name).map(number).transpose()
    }

    /// Lời dài: ghép các từ còn lại, hoặc đọc từ file.
    fn text(&self, from: usize) -> Res<String> {
        if let Some(file) = self.get("--file") {
            return std::fs::read_to_string(file).map_err(|e| t!("Could not read {file}: {e}"));
        }
        Ok(self.words.get(from..).unwrap_or_default().join(" "))
    }
}

fn number(text: &str) -> Res<u32> {
    text.trim_start_matches('#').parse().map_err(|_| t!("\"{text}\" is not a number"))
}

fn kind(text: &str) -> Res<Kind> {
    KINDS
        .into_iter()
        .find(|k| k.name() == text)
        .ok_or_else(|| t!("Only claude, codex or cursor can be opened").into())
}

fn mode(text: &str) -> Res<Mode> {
    Ok(match text {
        "own" => Mode::Own,
        "ask" => Mode::Ask,
        "edits" => Mode::Edits,
        "plan" => Mode::Plan,
        "auto" => Mode::Auto,
        "full" => Mode::Full,
        _ => return Err(t!("Modes: ask, edits, plan, auto, full").into()),
    })
}

struct Desk {
    client: Arc<Client>,
    from: Option<TermId>,
}

impl Desk {
    fn open(paths: &Paths) -> Res<Self> {
        let read = |name: &str| std::env::var(name).ok().and_then(|t| t.parse().ok());
        // Đang nói với máy khác thì số ở đây không có nghĩa gì bên đó.
        let far = crate::MACHINE.get().is_some();
        let from = read("X_AGENTS_CHAT").or_else(|| read("X_AGENTS_TERM")).filter(|_| !far);
        Ok(Self { client: connect(paths)?, from })
    }

    fn act(&self, act: Act) -> Res<Said> {
        match self.client.call(Request::Bot { act: Box::new(act), from: self.from })? {
            Reply::Bot { said } => Ok(said),
            _ => Err(odd()),
        }
    }

    fn view(&self) -> Res<View> {
        match self.act(Act::Look)? {
            Said::View(view) => Ok(*view),
            _ => Err(odd()),
        }
    }

    /// Bot đang gõ lệnh này, nếu là bot.
    fn me(&self, view: &View) -> Option<BotId> {
        let own = view.chats.iter().find(|c| Some(c.term) == self.from)?;
        own.role.bot()
    }

    fn bot_or_me(&self, view: &View, args: &Args) -> Res<Option<BotId>> {
        match args.get("--bot") {
            Some(name) => bot(view, name).map(|b| Some(b.id)),
            None => Ok(self.me(view)),
        }
    }
}

fn bot<'a>(view: &'a View, name: &str) -> Res<&'a Bot> {
    let plain = name.trim_start_matches('@').to_lowercase();
    let all = &view.state.bots;
    all.iter()
        .find(|b| b.name.to_lowercase() == plain || b.folder == plain || b.id.to_string() == plain)
        .ok_or_else(|| t!("There is no bot \"{name}\". See them with: x-agents bot list"))
}

fn print_json(value: &impl serde::Serialize) -> Res<()> {
    println!("{}", serde_json::to_string_pretty(value).map_err(|e| e.to_string())?);
    Ok(())
}

fn tell(said: &Said) {
    match said {
        Said::Number(n) => println!("{n}"),
        Said::Term(n) => println!("{}", t!("Sent to chat {n}")),
        Said::Text(text) => println!("{text}"),
        Said::Olds(all) => {
            all.iter().for_each(|o| println!("{}: {} ({})", o.app, o.name, o.folder.display()))
        }
        Said::Plan(plan) => {
            println!("{}", plan.name);
            plan.comes.iter().for_each(|(what, to)| println!("  + {what} -> {to}"));
            plan.stays.iter().for_each(|(what, why)| println!("  - {what}: {why}"));
        }
        Said::View(_) | Said::Errands(_) | Said::Done => println!("{}", t!("Done")),
    }
}

fn usage(text: &str) -> Res<()> {
    print!("{text}");
    Ok(())
}

pub fn run(paths: &Paths, args: &[&str]) -> Res<()> {
    let ["item", rest @ ..] = args else {
        return match args {
            [] | ["help" | "--help" | "-h"] => usage(BOT),
            ["group", rest @ ..] => group(paths, rest),
            [what, rest @ ..] => bots(paths, what, rest),
        };
    };
    match rest {
        [] => usage(BOT),
        [what, rest @ ..] => item(paths, what, rest),
    }
}

fn bots(paths: &Paths, what: &str, rest: &[&str]) -> Res<()> {
    let known = [
        "--purpose",
        "--template",
        "--agent",
        "--model",
        "--effort",
        "--command",
        "--project",
        "--mode",
        "--item",
        "--bot",
        "--title",
        "--ask",
        "--why",
        "--link",
        "--file",
    ];
    let args = Args::read(rest, &["--new", "--go"], &known)?;
    if what == "templates" {
        for one in templates::all() {
            println!("{:<14} {}: {}", one.key, one.name, one.about);
        }
        return Ok(());
    }
    let desk = Desk::open(paths)?;
    let first = || {
        args.words
            .first()
            .copied()
            .ok_or_else(|| t!("Say which bot. See them with: x-agents bot list").to_owned())
    };
    match what {
        "list" => {
            let view = desk.view()?;
            if args.on("--json") {
                return print_json(&view.state.bots);
            }
            if view.state.bots.is_empty() {
                println!("{}", t!("No bots yet. Make one with: x-agents bot new <name> --purpose '...'"));
            }
            for one in &view.state.bots {
                let mine = view.state.items.iter().filter(|i| i.bot == one.id);
                let (open, need) = mine.fold((0, 0), |(o, n), i| {
                    (o + u32::from(i.status.is_open()), n + u32::from(i.status == Status::NeedsYou))
                });
                let paused = if one.paused { ", paused" } else { "" };
                let about = one.purpose.lines().next().unwrap_or_default();
                println!(
                    "{} ({}{paused}): {about} [{open} open, {need} need the owner]",
                    one.name,
                    one.agent.name()
                );
            }
            Ok(())
        }
        "show" => {
            let view = desk.view()?;
            let one = bot(&view, first()?)?;
            if args.on("--json") {
                return print_json(one);
            }
            println!(
                "{} ({})\n{}\n{}",
                one.name,
                one.agent.name(),
                one.purpose.trim(),
                view.home(one).display()
            );
            for chat in view.chats.iter().filter(|c| c.role.bot() == Some(one.id)) {
                println!("  chat {} {}", chat.term, role_name(&chat.role));
            }
            for r in view.state.routines.iter().filter(|r| r.bot == Some(one.id)) {
                println!("  auto {}", routine_line(r));
            }
            for i in view.state.items.iter().filter(|i| i.bot == one.id && i.status.is_open()) {
                println!("  item {}", item_line(i, None));
            }
            Ok(())
        }
        "new" | "offer" => {
            let name = args.words.join(" ");
            let purpose = args.get("--purpose").unwrap_or_default().to_owned();
            let agent = args.get("--agent").map(kind).transpose()?;
            if what == "offer" {
                desk.act(Act::Offer { name, purpose, agent }).map(|s| tell(&s))
            } else {
                let own = |n: &str| args.get(n).map(str::to_owned);
                let bot = Bot {
                    name,
                    purpose,
                    agent: agent.unwrap_or(Kind::Claude),
                    template: own("--template").unwrap_or_default(),
                    command: own("--command").unwrap_or_default(),
                    model: own("--model"),
                    effort: own("--effort"),
                    project: args.get("--project").map(there).transpose()?,
                    mode: args.get("--mode").map(mode).transpose()?.unwrap_or_default(),
                    ..Bot::default()
                };
                desk.act(Act::New { bot: Box::new(bot) }).map(|s| tell(&s))
            }
        }
        "tell" | "ask" => {
            let view = desk.view()?;
            let to = bot(&view, first()?)?.id;
            let (text, fresh) = (args.text(1)?, args.on("--new"));
            let act = if what == "tell" && desk.me(&view).is_none() {
                Act::Tell { bot: to, text, fresh }
            } else {
                Act::Mail { to, text, item: args.number("--item")?, fresh }
            };
            desk.act(act).map(|s| tell(&s))
        }
        "tools" => {
            let view = desk.view()?;
            let mut bot = bot(&view, first()?)?.clone();
            match &args.words[1..] {
                [] => {
                    bot.tools.iter().for_each(|g| println!("{} {}", g.name, g.at));
                    return Ok(());
                }
                ["add", name, at @ ..] => {
                    bot.tools.retain(|g| g.name != *name);
                    bot.tools.push(bots::Gear { name: (*name).into(), at: at.join(" ") });
                }
                ["rm", name] => bot.tools.retain(|g| g.name != *name),
                _ => return usage(BOT),
            }
            desk.act(Act::Set { bot: Box::new(bot) }).map(|s| tell(&s))
        }
        "move" => {
            let [chat, line] = args.words[..] else { return usage(BOT) };
            let agent = args.get("--agent").map(kind).transpose()?;
            let guess = || KINDS.into_iter().find(|k| line.starts_with(k.name()));
            let kind = agent.or_else(guess).unwrap_or(Kind::Claude);
            let why = t!("Moved to {line} by hand.");
            let act = x_agents_core::chat::Act::Move { kind, command: line.into(), why };
            desk.client.call(Request::Chat { term: number(chat)?.into(), act }).map(drop)
        }
        "spares" => {
            let view = desk.view()?;
            let mut bot = bot(&view, first()?)?.clone();
            match &args.words[1..] {
                [] => {
                    bot.spares.iter().for_each(|s| println!("{} {}", s.agent.name(), s.command));
                    return Ok(());
                }
                ["none"] => bot.spares.clear(),
                all => {
                    let told = args.get("--agent").map(kind).transpose()?;
                    let one = |line: &&str| match KINDS.into_iter().find(|k| k.name() == *line) {
                        Some(agent) => bots::Spare { agent, command: String::new() },
                        None => {
                            let guess = || KINDS.into_iter().find(|k| line.starts_with(k.name()));
                            let agent = told.or_else(guess).unwrap_or(bot.agent);
                            bots::Spare { agent, command: (*line).into() }
                        }
                    };
                    bot.spares = all.iter().map(one).collect();
                }
            }
            desk.act(Act::Set { bot: Box::new(bot) }).map(|s| tell(&s))
        }
        "bring" => match args.words[..] {
            [] => desk.act(Act::Olds).map(|s| tell(&s)),
            [folder] => {
                desk.act(Act::Bring { folder: there(folder)?, dry: !args.on("--go") }).map(|s| tell(&s))
            }
            _ => usage(BOT),
        },
        "pause" | "resume" => {
            let view = desk.view()?;
            let bot = Bot { paused: what == "pause", ..bot(&view, first()?)?.clone() };
            desk.act(Act::Set { bot: Box::new(bot) }).map(|s| tell(&s))
        }
        "remove" => {
            let id = bot(&desk.view()?, first()?)?.id;
            desk.act(Act::Remove { bot: id, files: args.on("--files") }).map(|s| tell(&s))
        }
        "export" => {
            let id = bot(&desk.view()?, first()?)?.id;
            let to = args.words.get(1).ok_or(t!("Usage: x-agents bot export <bot> <file>"))?;
            let Said::Text(text) = desk.act(Act::Export { bot: id })? else { return Err(odd()) };
            std::fs::write(to, text).map_err(|e| t!("Could not write {to}: {e}"))?;
            println!("{}", t!("Written to {to}"));
            Ok(())
        }
        "import" => {
            let file = args.words.first().ok_or(t!("Usage: x-agents bot import <file>"))?;
            let text = std::fs::read_to_string(file).map_err(|e| t!("Could not read {file}: {e}"))?;
            desk.act(Act::Import { text }).map(|s| tell(&s))
        }
        "forget" => {
            let bot = desk.bot_or_me(&desk.view()?, &args)?.ok_or(t!("Say which bot with --bot"))?;
            desk.act(Act::Forget { bot, words: args.text(0)? }).map(|s| tell(&s))
        }
        "tell-owner" => desk.act(Act::PostOwner { text: args.text(0)? }).map(|s| tell(&s)),
        "suggest" => {
            let bot = desk.bot_or_me(&desk.view()?, &args)?.ok_or(t!("Say which bot with --bot"))?;
            let own = |n: &str| args.get(n).unwrap_or_default().to_owned();
            let act = Act::Hint {
                bot,
                title: own("--title"),
                why: own("--why"),
                ask: own("--ask"),
                link: own("--link"),
            };
            desk.act(act).map(|s| tell(&s))
        }
        "look" | "tidy" => {
            let bot = bot(&desk.view()?, first()?)?.id;
            desk.act(if what == "look" { Act::LookNow { bot } } else { Act::TidyNow { bot } })
                .map(|s| tell(&s))
        }
        _ => Err(format!("{}\n\n{BOT}", t!("Unknown command."))),
    }
}

fn role_name(role: &Role) -> &'static str {
    match role {
        Role::Home(_) => "home",
        Role::Side(_) => "side",
        Role::Run { .. } => "run",
        Role::Seat { .. } => "group",
        Role::Far { .. } => "telegram",
        Role::Look(_) => "look",
        Role::Tidy(_) => "tidy",
        Role::Worker(_) => "worker",
    }
}

fn item_line(item: &Item, bot: Option<&Bot>) -> String {
    let who = bot.map(|b| format!(" ({})", b.name)).unwrap_or_default();
    let note =
        if item.note.is_empty() { String::new() } else { format!(": {}", item.note.replace('\n', " ")) };
    format!("{} [{}] {}{who}{note}", item.n, item.status.name(), item.title)
}

fn link(text: &str) -> Res<Link> {
    if let Some(id) = text.strip_prefix("worker:") {
        return Ok(Link::Worker(number(id)?));
    }
    if let Some(id) = text.strip_prefix("auto:") {
        return Ok(Link::Routine(number(id)?));
    }
    if text.starts_with("https://") || text.starts_with("http://") {
        return Ok(Link::Url(text.into()));
    }
    there(text).map(Link::File)
}

fn item(paths: &Paths, what: &str, rest: &[&str]) -> Res<()> {
    let known = [
        "--bot",
        "--status",
        "--title",
        "--about",
        "--done-means",
        "--note",
        "--link",
        "--say",
        "--ask",
        "--option",
        "--best",
        "--attach",
        "--if-version",
        "--file",
    ];
    let args = Args::read(rest, &[], &known)?;
    let desk = Desk::open(paths)?;
    let status = args.get("--status").map(|s| {
        Status::read(s).ok_or_else(|| {
            t!("Statuses: needs-you, in-progress, waiting, planned, done, canceled").to_owned()
        })
    });
    let status = status.transpose()?;
    let own = |n: &str| args.get(n).map(str::to_owned);
    let n = || {
        args.words.first().map_or_else(|| Err(t!("Say which item, by its number").to_owned()), |n| number(n))
    };
    let files = || args.all("--attach").into_iter().map(there).collect::<Res<Vec<PathBuf>>>();
    let set = |change: ItemChange| desk.act(Act::ItemSet(Box::new(change))).map(drop);
    match what {
        "list" => {
            let view = desk.view()?;
            let bot = if args.on("--all") { None } else { desk.bot_or_me(&view, &args)? };
            let fits = |i: &&Item| {
                bot.is_none_or(|b| i.bot == b)
                    && status.map_or(i.status.is_open() || args.on("--closed"), |s| i.status == s)
            };
            let all: Vec<&Item> = view.state.items.iter().filter(fits).collect();
            if args.on("--json") {
                return print_json(&all);
            }
            for one in all {
                println!("{}", item_line(one, view.bot(one.bot).filter(|_| bot.is_none())));
            }
            Ok(())
        }
        "show" => {
            let (view, n) = (desk.view()?, n()?);
            let one = view.state.items.iter().find(|i| i.n == n).ok_or_else(|| t!("There is no item {n}"))?;
            if args.on("--json") {
                return print_json(one);
            }
            println!("{}\nversion {}", item_line(one, view.bot(one.bot)), one.version);
            for (name, text) in [("about", &one.about), ("done means", &one.done_means)] {
                if !text.is_empty() {
                    println!("{name}: {text}");
                }
            }
            for link in &one.links {
                println!("link: {}", link_name(link));
            }
            for ask in &one.asks {
                println!("asks: {}", ask.text);
            }
            for event in &one.events {
                let who = match event.who {
                    Who::Owner => "owner".to_owned(),
                    Who::App => "X Agents".into(),
                    Who::Bot(id) => view.bot(id).map_or("a bot".into(), |b| b.name.clone()),
                };
                println!("{} {who} {}", when::stamp(event.at), what_text(&event.what));
            }
            Ok(())
        }
        "add" => {
            let view = desk.view()?;
            let bot = desk.bot_or_me(&view, &args)?.ok_or(t!("Say which bot with --bot"))?;
            let item = Item {
                bot,
                title: own("--title").unwrap_or_else(|| args.words.join(" ")),
                about: own("--about").unwrap_or_default(),
                done_means: own("--done-means").unwrap_or_default(),
                status: status.unwrap_or_default(),
                note: own("--note").unwrap_or_default(),
                links: args.all("--link").into_iter().map(link).collect::<Res<_>>()?,
                ..Item::default()
            };
            desk.act(Act::ItemAdd { item: Box::new(item) }).map(|s| tell(&s))
        }
        "set" => {
            let mut asks: Vec<Ask> = Vec::new();
            for (name, value) in &args.flags {
                match (*name, asks.last_mut()) {
                    ("--ask", _) => asks.push(Ask { text: (*value).into(), ..Ask::default() }),
                    ("--option", Some(ask)) => {
                        let (label, about) = value.split_once('|').unwrap_or((value, ""));
                        ask.options.push((label.trim().into(), about.trim().into()));
                    }
                    ("--best", Some(ask)) => ask.best = number(value)?,
                    ("--many", Some(ask)) => ask.many = true,
                    ("--option" | "--best" | "--many", None) => {
                        return Err(t!("{name} goes after the --ask it belongs to"));
                    }
                    _ => {}
                }
            }
            set(ItemChange {
                n: n()?,
                version: args.number("--if-version")?,
                title: own("--title"),
                about: own("--about"),
                done_means: own("--done-means"),
                status,
                note: own("--note").unwrap_or_default(),
                say: own("--say").unwrap_or_default(),
                files: files()?,
                asks,
                force: args.on("--force"),
            })
        }
        "done" | "cancel" => set(ItemChange {
            n: n()?,
            status: Some(if what == "done" { Status::Done } else { Status::Canceled }),
            note: own("--note").unwrap_or_default(),
            say: own("--say").unwrap_or_default(),
            files: files()?,
            force: args.on("--force"),
            ..ItemChange::default()
        }),
        "say" => desk.act(Act::ItemSay { n: n()?, text: args.text(1)?, files: files()? }).map(drop),
        "link" => {
            let links = args.words.iter().skip(1).map(|l| link(l)).collect::<Res<_>>()?;
            desk.act(Act::ItemLink { n: n()?, links }).map(drop)
        }
        "give" => {
            let to = args.words.get(1).ok_or(t!("Say who to give it to: a bot, or me"))?;
            let to = if *to == "me" { None } else { Some(bot(&desk.view()?, to)?.id) };
            desk.act(Act::ItemGive { n: n()?, to, note: own("--note").unwrap_or_default() }).map(drop)
        }
        _ => Err(format!("{}\n\n{BOT}", t!("Unknown command."))),
    }
}

fn link_name(link: &Link) -> String {
    match link {
        Link::Worker(id) => format!("worker {id}"),
        Link::Routine(id) => format!("automation {id}"),
        Link::Url(url) => url.clone(),
        Link::File(file) => file.display().to_string(),
    }
}

fn what_text(what: &What) -> String {
    match what {
        What::Added => "added it".into(),
        What::Moved { to, why } if why.is_empty() => format!("set it to {}", to.name()),
        What::Moved { to, why } => format!("set it to {}: {why}", to.name()),
        What::Said { text, files } => {
            let files: Vec<_> = files.iter().map(|f| format!(" [{}]", f.display())).collect();
            format!("wrote: {text}{}", files.concat())
        }
        What::Asked(all) => format!("asked: {}", all.join(" / ")),
        What::Linked(link) => format!("linked {}", link_name(link)),
        What::Edited => "edited it".into(),
        What::Gave { to } => format!("gave it to {to}"),
    }
}

fn group(paths: &Paths, args: &[&str]) -> Res<()> {
    let desk = Desk::open(paths)?;
    let view = desk.view()?;
    match args {
        ["list"] => {
            for room in &view.state.rooms {
                let names: Vec<_> =
                    room.members.iter().filter_map(|m| Some(view.bot(m.bot)?.name.clone())).collect();
                println!("{} {}: {}", room.id, room.name, names.join(", "));
            }
            Ok(())
        }
        ["say", name, words @ ..] => {
            let id = room(&view, name)?;
            let (under, words) = match words {
                ["--under", n, rest @ ..] => (number(n)?, rest),
                _ => (0, words),
            };
            desk.act(Act::RoomPost { id, text: words.join(" "), under }).map(|s| tell(&s))
        }
        _ => usage(BOT),
    }
}

fn room(view: &View, name: &str) -> Res<u32> {
    let fits = |r: &&bots::Room| r.name.to_lowercase() == name.to_lowercase() || r.id.to_string() == name;
    view.state.rooms.iter().find(fits).map(|r| r.id).ok_or_else(|| t!("There is no group \"{name}\""))
}

// ── Người làm ──

pub fn worker(paths: &Paths, args: &[&str]) -> Res<()> {
    let [what, rest @ ..] = args else { return usage(WORKER) };
    let known = [
        "--new",
        "--project",
        "--from",
        "-C",
        "--item",
        "--after",
        "--title",
        "--agent",
        "--model",
        "--effort",
        "--command",
        "--mode",
        "--file",
        "--timeout",
        "--machine",
    ];
    let args = Args::read(rest, &[], &known)?;
    let desk = Desk::open(paths)?;
    let id = || {
        args.words
            .first()
            .map_or_else(|| Err(t!("Say which worker, by its number").to_owned()), |n| number(n))
    };
    match *what {
        "start" => {
            let own = |n: &str| args.get(n).map(str::to_owned);
            let machine = own("--machine").unwrap_or_default();
            let here = if machine.is_empty() { there(args.get("-C").unwrap_or("."))? } else { "".into() };
            let tree = match args.get("--new") {
                // Dự án ở máy kia: gọi bằng tên, máy đó tự tìm.
                Some(branch) if !machine.is_empty() => Some(NewTree {
                    project: own("--project")
                        .ok_or(t!("Say which project, by its name on that machine: --project"))?,
                    branch: branch.into(),
                    base: own("--from"),
                }),
                Some(branch) => {
                    let all = crate::projects(&desk.client)?;
                    let project = crate::find_project(&all, args.get("--project").unwrap_or("."))?;
                    Some(NewTree { project: project.id.clone(), branch: branch.into(), base: own("--from") })
                }
                None => None,
            };
            let agent = args.get("--agent").map(kind).transpose()?;
            let worker = Worker {
                id: 0,
                by: None,
                bot: None,
                item: args.number("--item")?,
                term: None,
                title: own("--title").unwrap_or_default(),
                spec: args.text(0)?,
                agent: agent.unwrap_or(Kind::Claude),
                command: own("--command").unwrap_or_default(),
                model: own("--model"),
                effort: own("--effort"),
                mode: args.get("--mode").map(mode).transpose()?.unwrap_or_default(),
                place: here,
                tree: None,
                after: args.all("--after").into_iter().map(number).collect::<Res<_>>()?,
                state: WorkerState::Queued,
                report: String::new(),
                question: String::new(),
                created: 0,
                ended: None,
                keep: false,
                depth: 0,
                machine,
                base: None,
                key: String::new(),
                away: None,
                unsent: Vec::new(),
                trouble: String::new(),
            };
            let Said::Number(n) =
                desk.act(Act::WorkerStart { worker: Box::new(worker), tree, same: agent.is_none() })?
            else {
                return Err(odd());
            };
            println!("worker {n}");
            if std::env::var_os("X_AGENTS_CHAT").is_some() {
                println!("Its report arrives in this chat. End your turn when nothing else is left to do.");
            } else {
                println!("Wait for its report with: x-agents worker wait {n}");
            }
            Ok(())
        }
        "list" => {
            let view = desk.view()?;
            let mine = |w: &&Worker| args.on("--all") || desk.from.is_none() || w.by == desk.from;
            let all: Vec<_> = view.state.workers.iter().filter(mine).collect();
            if args.on("--json") {
                return print_json(&all);
            }
            for w in all {
                let place = if w.machine.is_empty() {
                    w.place.display().to_string()
                } else {
                    let (project, branch) = w.tree.clone().unwrap_or_default();
                    format!("{project} {branch} on {}", w.machine)
                };
                let trouble = if w.trouble.is_empty() { String::new() } else { format!(": {}", w.trouble) };
                println!("{} [{}] {} ({}, {place}){trouble}", w.id, w.state.name(), w.title, w.agent.name());
            }
            Ok(())
        }
        "machines" => {
            let view = desk.view()?;
            match args.words[..] {
                [] => {
                    view.state.hands.iter().for_each(|h| println!("{} ({})", h.name, h.host));
                    Ok(())
                }
                ["take", on @ ("on" | "off")] => desk.act(Act::TakeWork { on: on == "on" }).map(|s| tell(&s)),
                ["add", name, host] => {
                    let hand = bots::Hand { name: name.into(), host: host.into(), ..Default::default() };
                    desk.act(Act::Lend { hand, on: true }).map(|s| tell(&s))
                }
                ["rm", name] => {
                    let hand = view.state.hands.iter().find(|h| h.name == name).cloned();
                    let hand = hand.ok_or_else(|| t!("There is no machine {name}"))?;
                    desk.act(Act::Lend { hand, on: false }).map(|s| tell(&s))
                }
                _ => usage(WORKER),
            }
        }
        "show" => {
            let (view, id) = (desk.view()?, id()?);
            let w = view
                .state
                .workers
                .iter()
                .find(|w| w.id == id)
                .ok_or_else(|| t!("There is no worker {id}"))?;
            if args.on("--json") {
                return print_json(w);
            }
            println!("{} [{}] {}\nfolder: {}", w.id, w.state.name(), w.title, w.place.display());
            if let Some((_, branch)) = &w.tree {
                println!("branch: {branch}");
            }
            println!("\ntask:\n{}", w.spec);
            for (name, text) in [("question", &w.question), ("report", &w.report)] {
                if !text.is_empty() {
                    println!("\n{name}:\n{text}");
                }
            }
            Ok(())
        }
        "send" => {
            desk.act(Act::WorkerSend { id: id()?, text: args.text(1)?, now: args.on("--now") }).map(drop)
        }
        "stop" => desk.act(Act::WorkerStop { id: id()? }).map(drop),
        "ask" => {
            desk.act(Act::WorkerAsk { text: args.text(0)? })?;
            println!("Sent. End your turn; the answer arrives as your next message.");
            Ok(())
        }
        "forget" => {
            let id = if args.on("--all") { 0 } else { id()? };
            desk.act(Act::WorkerForget { id }).map(|s| tell(&s))
        }
        "wait" => {
            let ids = args.words.iter().map(|n| number(n)).collect::<Res<Vec<u32>>>()?;
            if ids.is_empty() {
                return Err(t!("Say which worker, by its number").into());
            }
            let limit = Duration::from_secs(args.number("--timeout")?.unwrap_or(1800).into());
            let start = Instant::now();
            loop {
                let view = desk.view()?;
                for id in &ids {
                    let w = view.state.workers.iter().find(|w| w.id == *id);
                    let w = w.ok_or_else(|| t!("There is no worker {id}"))?;
                    if !matches!(w.state, WorkerState::Queued | WorkerState::Working) {
                        let text = if w.question.is_empty() { &w.report } else { &w.question };
                        println!("worker {} {}\n{text}", w.id, w.state.name());
                        return Ok(());
                    }
                }
                if start.elapsed() > limit {
                    return Err(t!("Not finished after {} seconds", limit.as_secs()));
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        }
        _ => Err(format!("{}\n\n{WORKER}", t!("Unknown command."))),
    }
}

// ── Việc tự động ──

fn trigger_name(trigger: &Trigger) -> String {
    match trigger {
        Trigger::Cron(cron) => format!("every {cron}"),
        Trigger::At(at) => format!("at {}", when::stamp(*at)),
        Trigger::Hub(rule) => rule.show(),
        Trigger::Hook => "hook".into(),
    }
}

fn routine_line(r: &Routine) -> String {
    let mut when: Vec<_> = r.triggers.iter().take(3).map(trigger_name).collect();
    if r.triggers.len() > 3 {
        when.push(format!("{} more", r.triggers.len() - 3));
    }
    let next = r.next.map(|n| format!(", next {}", when::stamp(n))).unwrap_or_default();
    let last = r.runs.last().map(|l| format!(", last {:?}", l.state).to_lowercase()).unwrap_or_default();
    format!("{} [{}] {} ({}{next}{last})", r.id, if r.on { "on" } else { "off" }, r.name, when.join("; "))
}

pub fn auto(paths: &Paths, args: &[&str]) -> Res<()> {
    let [what, rest @ ..] = args else { return usage(AUTO) };
    let known = [
        "--ask",
        "--run",
        "--say",
        "--file",
        "--name",
        "--every",
        "--at",
        "--on",
        "--by",
        "--folder",
        "--worktree",
        "--from",
        "--group",
        "--check",
        "--check-timeout",
        "--bot",
        "--item",
        "--agent",
        "--model",
        "--effort",
        "--mode",
        "--command",
    ];
    let args = Args::read(rest, &[], &known)?;
    if *what == "options" {
        println!(
            "--every: 'hourly', 'daily 9:00', 'weekdays 9:00', 'weekly monday 16:00', or five cron fields in this machine's time"
        );
        println!("--at, --by: 45m, 2h, 3d, or 2026-12-31T09:00\n\n--on, repeat it for several:");
        for (name, about) in bots::GITHUB_EVENTS {
            println!("  github.{name:<18} {about}");
        }
        println!(
            "  hook                      a web call to an address only this machine can reach; see it with: auto show <n>"
        );
        println!(
            "\nGitHub filters: in=owner/repo (needed) number=12 label=bug from=@ann,@bob except=@bot contains=\"two words\""
        );
        println!("GitHub is asked once a minute with your own gh sign-in, while this machine is awake.");
        return Ok(());
    }
    let desk = Desk::open(paths)?;
    let id = || {
        args.words
            .first()
            .map_or_else(|| Err(t!("Say which automation, by its number").to_owned()), |n| number(n))
    };
    let find = |view: &View, id: u32| {
        let found = view.state.routines.iter().find(|r| r.id == id).cloned();
        found.ok_or_else(|| t!("There is no automation {id}"))
    };
    match *what {
        "new" => {
            let base = Routine { on: true, no_overlap: true, ..Routine::default() };
            save(&desk, &args, base)
        }
        "set" => {
            let old = find(&desk.view()?, id()?)?;
            save(&desk, &args, old)
        }
        "list" => {
            let view = desk.view()?;
            let me = if args.on("--all") { None } else { desk.bot_or_me(&view, &args)? };
            let all: Vec<_> = view.state.routines.iter().filter(|r| me.is_none() || r.bot == me).collect();
            if args.on("--json") {
                return print_json(&all);
            }
            all.iter().for_each(|r| println!("{}", routine_line(r)));
            if !view.hub.is_empty() {
                println!("GitHub: {}", view.hub);
            }
            Ok(())
        }
        "show" => {
            let view = desk.view()?;
            let r = find(&view, id()?)?;
            if args.on("--json") {
                return print_json(&r);
            }
            println!("{}\n{}", routine_line(&r), r.job.text());
            if r.triggers.contains(&Trigger::Hook) {
                println!("address: {}{}", view.hooks, r.hook);
            }
            if !r.check.is_empty() {
                println!("check: {}", r.check);
            }
            if !view.hub.is_empty() && r.triggers.iter().any(|t| matches!(t, Trigger::Hub(_))) {
                println!("GitHub: {}", view.hub);
            }
            for run in r.runs.iter().rev() {
                let chat = run.term.map(|t| format!(" chat {t}")).unwrap_or_default();
                println!("  {} {:?} ({}){chat} {}", when::stamp(run.at), run.state, run.why, run.note);
            }
            Ok(())
        }
        "on" | "off" => desk.act(Act::RoutineOn { id: id()?, on: *what == "on" }).map(drop),
        "run" => desk.act(Act::RoutineRun { id: id()? }).map(drop),
        "remove" => desk.act(Act::RoutineRemove { id: id()? }).map(drop),
        "key" => {
            desk.act(Act::RoutineKey { id: id()? })?;
            let view = desk.view()?;
            println!("{}{}", view.hooks, find(&view, id()?)?.hook);
            Ok(())
        }
        "watch-pr" => {
            let pr = args.words.first().ok_or(t!("Usage: x-agents auto watch-pr <owner/repo#12>"))?;
            let pr = pr.trim_start_matches("https://github.com/").replace("/pull/", "#");
            let (repo, n) = pr.split_once('#').ok_or(t!("Usage: x-agents auto watch-pr <owner/repo#12>"))?;
            let events =
                ["pr_merged", "pr_closed", "ci_failed", "ci_passed", "pr_conflicted", "review", "comment"];
            let of =
                |event: &str| Rule::read(&format!("github.{event} in={repo} number={n}")).map(Trigger::Hub);
            let base = Routine {
                on: true,
                once: true,
                no_overlap: true,
                name: format!("Watch {pr}"),
                job: Job::Ask(bots::watch_pr(&pr)),
                triggers: events.iter().map(|e| of(e)).collect::<Res<_>>()?,
                by: Some(when::moment("1d", x_agents_core::status::now())?),
                ..Routine::default()
            };
            save(&desk, &args, base)
        }
        _ => Err(format!("{}\n\n{AUTO}", t!("Unknown command."))),
    }
}

fn save(desk: &Desk, args: &Args, mut r: Routine) -> Res<()> {
    let view = desk.view()?;
    let now = x_agents_core::status::now();
    let own = |n: &str| args.get(n).map(str::to_owned);
    let file = || args.text(usize::MAX);
    if args.on("--file") {
        r.job = Job::Ask(file()?);
    }
    for (name, of) in [("--ask", Job::Ask as fn(String) -> Job), ("--run", Job::Shell), ("--say", Job::Say)] {
        if let Some(text) = own(name) {
            r.job = of(text);
        }
    }
    let mut triggers = Vec::new();
    for (name, value) in &args.flags {
        match *name {
            "--every" => triggers.push(Trigger::Cron(when::normal(value)?)),
            "--at" => triggers.push(Trigger::At(when::moment(value, now)?)),
            "--on" if *value == "hook" => triggers.push(Trigger::Hook),
            "--on" => triggers.push(Trigger::Hub(Rule::read(value)?)),
            _ => {}
        }
    }
    if !triggers.is_empty() {
        r.triggers = triggers;
    }
    let set = |to: &mut String, name: &str| {
        if let Some(value) = own(name) {
            *to = value;
        }
    };
    set(&mut r.name, "--name");
    set(&mut r.check, "--check");
    set(&mut r.command, "--command");
    r.once |= args.on("--once");
    if let Some(by) = args.get("--by") {
        r.by = Some(when::moment(by, now)?);
        r.once = true;
    }
    if let Some(secs) = args.number("--check-timeout")? {
        r.check_secs = secs;
    }
    r.no_overlap &= !args.on("--overlap");
    r.on &= !args.on("--off");
    if let Some(name) = args.get("--bot") {
        r.bot = Some(bot(&view, name)?.id);
    }
    (r.item, r.model, r.effort) =
        (args.number("--item")?.or(r.item), own("--model").or(r.model), own("--effort").or(r.effort));
    if let Some(agent) = args.get("--agent") {
        r.agent = Some(kind(agent)?);
    }
    if let Some(own) = args.get("--mode") {
        r.mode = Some(mode(own)?);
    }
    if args.on("--home") {
        r.place = Place::Home;
    } else if args.on("--here") {
        r.place = Place::Chat(desk.from.ok_or(t!("--here only works in a chat"))?);
    } else if args.on("--fresh") {
        r.place = Place::Fresh;
    } else if let Some(folder) = args.get("--folder") {
        r.place = Place::Folder(there(folder)?);
    } else if let Some(project) = args.get("--worktree") {
        let all = crate::projects(&desk.client)?;
        let project = crate::find_project(&all, project)?.id.clone();
        r.place = Place::Worktree { project, base: own("--from") };
    } else if let Some(name) = args.get("--group") {
        r.place = Place::Room(room(&view, name)?);
    } else if r.id == 0 && r.bot.is_none() && desk.me(&view).is_none() && matches!(r.place, Place::Fresh) {
        // Gõ ở terminal, không nói ở đâu: chạy ở thư mục đang đứng.
        let chat = std::env::var_os("X_AGENTS_CHAT").is_some();
        if !chat {
            r.place = Place::Folder(there(".")?);
        }
    }
    let Said::Number(id) = desk.act(Act::RoutineSave { routine: Box::new(r) })? else { return Err(odd()) };
    let view = desk.view()?;
    if let Some(r) = view.state.routines.iter().find(|r| r.id == id) {
        println!("{}", routine_line(r));
        if r.triggers.contains(&Trigger::Hook) {
            println!("address: {}{}", view.hooks, r.hook);
        }
    }
    Ok(())
}
