//! `x-agents account …`: tài khoản GitHub, GitLab của máy và của từng dự án, từ dòng lệnh.

use super::{Res, connect, done, odd};
use x_agents_core::forges::{self, Account, Deed, FORGES, Forge, Login};
use x_agents_core::paths::Paths;
use x_agents_core::proto::{Reply, Request};
use x_agents_lang::t;

fn usage() -> &'static str {
    t!("\
x-agents account                                      accounts on this machine and who uses them
x-agents account add <github|gitlab> [host]           sign in with one more account
x-agents account default <user> [host]                use it wherever nothing else was chosen (GitHub)
x-agents account remove <github|gitlab> <user> [host] sign out
x-agents account use <project> <github|gitlab> <user|default>
                                                      choose the account of one project
")
}

fn forge(name: &str) -> Res<Forge> {
    FORGES.into_iter().find(|f| f.label().eq_ignore_ascii_case(name)).ok_or(usage().into())
}

fn all(paths: &Paths) -> Res<Vec<Account>> {
    let Reply::Logins { desks } = connect(paths)?.call(Request::LoginsFind)? else { return Err(odd()) };
    Ok(desks.into_iter().flat_map(|d| d.accounts).collect())
}

fn find(paths: &Paths, forge: Forge, user: &str, host: Option<&str>) -> Res<Login> {
    let all = all(paths)?.into_iter().map(|a| a.login);
    let mut fits = all.filter(|l| {
        l.forge == forge && l.user.eq_ignore_ascii_case(user) && host.is_none_or(|h| h == l.host)
    });
    fits.next().ok_or_else(|| t!("{user} is not signed in on this machine"))
}

pub fn run(paths: &Paths, args: &[&str]) -> Res<()> {
    match args {
        [] => list(paths),
        ["add", name, host @ ..] if host.len() < 2 => {
            let path = x_agents_core::daemon::user_path();
            forges::add(paths, &path, forge(name)?, host.first().copied())?;
            println!("{}", t!("Signed in. Choose the account for a project in Settings › Accounts."));
            Ok(())
        }
        ["default", user, host @ ..] if host.len() < 2 => {
            let login = find(paths, Forge::GitHub, user, host.first().copied())?;
            done(paths, Request::LoginDo { login, deed: Deed::Prefer })
        }
        ["remove", name, user, host @ ..] if host.len() < 2 => {
            let login = find(paths, forge(name)?, user, host.first().copied())?;
            done(paths, Request::LoginDo { login, deed: Deed::SignOut })
        }
        ["use", project, name, user] => {
            let forge = forge(name)?;
            let login = if *user == "default" { None } else { Some(find(paths, forge, user, None)?) };
            done(paths, Request::ProjectLogin { project: project.to_string(), forge, login })
        }
        _ => {
            print!("{}", usage());
            Ok(())
        }
    }
}

fn list(paths: &Paths) -> Res<()> {
    let daemon = connect(paths)?;
    let Reply::Logins { desks } = daemon.call(Request::LoginsFind)? else { return Err(odd()) };
    let Reply::Projects { projects } = daemon.call(Request::ProjectList)? else { return Err(odd()) };
    for desk in desks {
        println!("{}", desk.forge.label());
        if !desk.installed {
            println!("  {}", t!("{} is not installed on this machine", desk.forge.command()));
            continue;
        }
        desk.error.iter().for_each(|e| println!("  {e}"));
        if desk.accounts.is_empty() && desk.error.is_none() {
            println!("  {}", t!("No account yet. Add one with: {}", desk.add));
        }
        for one in &desk.accounts {
            let mut about = Vec::new();
            if one.active {
                about.push(t!("default").to_owned());
            }
            about.extend(one.env.as_ref().map(|e| t!("from {e}")));
            about.extend(one.trouble.clone());
            let users = projects.iter().filter(|p| p.logins.contains(&one.login));
            about.extend(users.map(|p| p.id.clone()));
            println!("  {}  {}  {}", one.login.user, one.login.host, about.join(", "));
        }
    }
    Ok(())
}
