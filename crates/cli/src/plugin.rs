//! `x-agents plugin …`: xem, cài, cập nhật và gỡ plugin từ dòng lệnh, cho máy không mở app.

use crate::Res;
use std::io::{IsTerminal, Write};
use x_agents_core::client::Client;
use x_agents_core::paths::Paths;
use x_agents_core::proto::Request;
use x_agents_core::web::{Action, Aim};
use x_agents_update::plugin::{BROWSER, Offer, install, installed, offers, remove};

const HELP: &str = "\
x-agents plugin                       những plugin có thể cài
  install <tên>                       cài, hoặc lên bản mới nhất
  update                              cập nhật mọi plugin đã cài
  remove <tên> [--data]               gỡ; --data xoá cả đăng nhập và lịch sử của nó
";

pub fn run(paths: &Paths, args: &[&str]) -> Res<()> {
    let all = |ask| offers(env!("CARGO_PKG_VERSION"), ask);
    let one = |id: &str, ask| {
        all(ask).into_iter().find(|o| o.id == id).ok_or_else(|| format!("Không có plugin {id} cho máy này."))
    };
    match args {
        [] | ["list"] => {
            for offer in all(true) {
                let state = match installed(paths, &offer.id) {
                    Some(now) if offer.is_fresher_than(&now) => {
                        format!("đã cài {}, có bản {}", now.version, offer.version)
                    }
                    Some(now) => format!("đã cài {} ({} MB)", now.version, now.disk >> 20),
                    None => format!("chưa cài, tải {} MB", offer.to_fetch(paths) >> 20),
                };
                println!("{}  {}: {state}\n    {}", offer.id, offer.name, offer.summary);
            }
            Ok(())
        }
        ["install", id] => bring(paths, &one(id, true)?),
        ["update"] => {
            for offer in all(true) {
                match installed(paths, &offer.id) {
                    Some(now) if offer.is_fresher_than(&now) => bring(paths, &offer)?,
                    Some(now) => println!("{} đang là bản mới nhất ({}).", offer.name, now.version),
                    None => {}
                }
            }
            Ok(())
        }
        ["remove", id, rest @ ..] => {
            if installed(paths, id).is_none() {
                return Err(format!("Chưa cài plugin {id}."));
            }
            quit(paths, id);
            remove(paths, id, rest.contains(&"--data"))?;
            println!("Đã gỡ.");
            Ok(())
        }
        _ => {
            print!("{HELP}");
            Ok(())
        }
    }
}

/// Đang chạy thì tắt trước, để file không bị giữ.
fn quit(paths: &Paths, id: &str) {
    if id == BROWSER
        && let Ok(client) = Client::connect(paths, |_| {})
    {
        let _ = client.call(Request::Web { action: Action::Quit, aim: Aim::default() });
    }
}

fn bring(paths: &Paths, offer: &Offer) -> Res<()> {
    let shown = std::io::stdout().is_terminal();
    let now = install(paths, offer, |got, whole| {
        if shown && whole > 0 {
            print!("\rĐang tải {} {}: {} / {} MB", offer.name, offer.version, got >> 20, whole >> 20);
            let _ = std::io::stdout().flush();
        }
    })?;
    // Đang mở bản cũ, hoặc Chrome của máy: tắt để lần mở tới dùng bản này. Tab được nhớ lại.
    quit(paths, &offer.id);
    println!(
        "{}Đã cài {} {} ({} MB).",
        if shown { "\n" } else { "" },
        offer.name,
        now.version,
        now.disk >> 20
    );
    Ok(())
}
