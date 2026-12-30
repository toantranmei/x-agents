//! Nhóm bot: chủ nói một câu, bot nào được nhắc tên thì trả lời, và bot có thể mời nhau nói tiếp.

use super::engine::{Bots, Ended, How, Owed, Res};
use super::*;
use std::sync::Arc;
use x_agents_lang::t;

/// Bot nhắc nhau nhiều nhất chừng này lượt cho mỗi câu của chủ, để hai bot không cảm ơn nhau cả đêm.
const MOST_HOPS: u32 = 6;

/// Ai được nhắc trong câu này. Tên dài khớp trước; chữ trong mã và trong ngoặc trích thì không tính.
pub(super) fn mentions(text: &str, members: &[(BotId, String)]) -> (Vec<BotId>, bool) {
    let mut names: Vec<(BotId, String)> =
        members.iter().map(|(id, name)| (*id, name.to_lowercase())).filter(|(_, n)| !n.is_empty()).collect();
    names.sort_by_key(|(_, n)| std::cmp::Reverse(n.chars().count()));
    let (mut found, mut everyone) = (Vec::new(), false);
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced || line.trim_start().starts_with('>') {
            continue;
        }
        // Bỏ phần nằm giữa hai dấu `.
        let line: String = line
            .split('`')
            .enumerate()
            .filter(|(i, _)| i % 2 == 0)
            .map(|(_, p)| p)
            .collect::<Vec<_>>()
            .join(" ");
        let line = line.to_lowercase();
        let mut before = None;
        for (at, c) in line.char_indices() {
            let glued = before.is_some_and(|b: char| b.is_alphanumeric() || "_./@".contains(b));
            before = Some(c);
            if c != '@' || glued {
                continue;
            }
            let rest = &line[at + 1..];
            let ends = |name: &str| {
                rest.strip_prefix(name)
                    .is_some_and(|after| !after.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
            };
            if ["everyone", "all", "tất cả"].iter().any(|w| ends(w)) {
                everyone = true;
            } else if let Some((id, _)) = names.iter().find(|(_, n)| ends(n))
                && !found.contains(id)
            {
                found.push(*id);
            }
        }
    }
    (found, everyone)
}

/// Chỗ của bot này trong nhóm chung hoặc trong một luồng riêng.
fn seat(room: &mut Room, under: u32, bot: BotId) -> &mut Member {
    let members = if under == 0 {
        &mut room.members
    } else {
        let at = room.threads.iter().position(|t| t.root == under).unwrap_or_else(|| {
            room.threads.push(Thread { root: under, members: Vec::new() });
            room.threads.len() - 1
        });
        &mut room.threads[at].members
    };
    let at = members.iter().position(|m| m.bot == bot).unwrap_or_else(|| {
        members.push(Member { bot, ..Member::default() });
        members.len() - 1
    });
    &mut members[at]
}

impl Bots {
    /// Đăng một bài. `only`: chỉ mời bot này, như khi việc tự động chạy trong nhóm.
    pub(super) fn post(
        self: &Arc<Self>,
        room: u32,
        who: Who,
        text: &str,
        only: Option<BotId>,
        (under, hops): (u32, u32),
    ) -> Res<u32> {
        if text.trim().is_empty() {
            return Err(t!("There is nothing to send yet").into());
        }
        let (n, calls) = {
            let mut book = self.lock();
            let names: Vec<(BotId, String)> = {
                let state = &book.state;
                let room =
                    state.rooms.iter().find(|r| r.id == room).ok_or(t!("This group no longer exists"))?;
                let of =
                    |m: &Member| state.bots.iter().find(|b| b.id == m.bot).map(|b| (b.id, b.name.clone()));
                room.members.iter().filter_map(of).collect()
            };
            let paused: Vec<BotId> = book.state.bots.iter().filter(|b| b.paused).map(|b| b.id).collect();
            let one = book.room(room)?;
            let (mut calls, everyone) = mentions(text, &names);
            if under > 0 && !one.posts.iter().any(|p| p.n == under && p.under == 0) {
                return Err(t!("This message is no longer in the group").into());
            }
            // Trong luồng riêng mà không nhắc ai thì là nói với bot vừa nói gần nhất ở đó.
            let last = one.posts.iter().rev().filter(|p| p.under == under || p.n == under);
            let last = last.filter(|_| under > 0).find_map(|p| match p.who {
                Who::Bot(id) if names.iter().any(|(n, _)| *n == id) => Some(id),
                _ => None,
            });
            match (&who, only) {
                (_, Some(bot)) => calls = vec![bot],
                (Who::Owner, _) if everyone || (calls.is_empty() && last.is_none() && one.all_reply) => {
                    calls = names.iter().map(|(id, _)| *id).collect();
                }
                (Who::Owner, _) if calls.is_empty() => calls.extend(last),
                (Who::Bot(own), _) => calls.retain(|b| b != own),
                _ => {}
            }
            calls.retain(|b| !paused.contains(b));
            if hops >= MOST_HOPS {
                calls.clear();
            }
            let n = one.posts.last().map_or(1, |p| p.n + 1);
            let at = crate::status::now();
            let text = text.trim().to_owned();
            one.posts.push(Post { n, at, who, text, waits: calls.clone(), hops, under });
            let extra = one.posts.len().saturating_sub(2000);
            one.posts.drain(..extra);
            (n, calls)
        };
        for bot in calls {
            if let Err(e) = self.invite(room, n, bot) {
                self.answered(room, n, bot);
                let name = self.lock().state.bot(bot).map(|b| b.name.clone()).unwrap_or_default();
                let _ =
                    self.post(room, Who::App, &t!("{name} could not answer: {e}"), None, (under, MOST_HOPS));
            }
        }
        Ok(n)
    }

    fn invite(&self, room: u32, n: u32, id: BotId) -> Res<()> {
        let (bot, term, name, text, under) = {
            let mut book = self.lock();
            let bot = book.state.bot(id)?.clone();
            let names: Vec<(BotId, String)> =
                book.state.bots.iter().map(|b| (b.id, b.name.clone())).collect();
            let one = book.room(room)?;
            let name = one.name.clone();
            if !one.members.iter().any(|m| m.bot == id) {
                return Err(t!("This bot is not in the group").into());
            }
            let under = one.posts.iter().find(|p| p.n == n).map_or(0, |p| p.under);
            let seat = seat(one, under, id);
            let (read, term) = (seat.read, seat.term);
            seat.read = n;
            let who = |w: &Who| match w {
                Who::Owner => "Owner".to_owned(),
                Who::App => "X Agents".to_owned(),
                Who::Bot(b) => names.iter().find(|(i, _)| i == b).map_or("a bot".into(), |(_, n)| n.clone()),
            };
            let last = one.posts.iter().find(|p| p.n == n);
            let calls = last.map(|p| who(&p.who)).unwrap_or_default();
            let said = last.map(|p| p.text.clone()).unwrap_or_default();
            // Câu của chính chủ thì đi nguyên vẹn; những gì người khác nói trước đó chỉ là để biết.
            let past: Vec<String> = one
                .posts
                .iter()
                .filter(|p| p.n > read && p.n < n && (p.under == under || p.n == under))
                // Luồng mới mở: bot chưa thấy câu nào ở đây, kể cả câu của chính nó.
                .filter(|p| p.who != Who::Bot(id) || (under > 0 && read == 0))
                .map(|p| format!("{}: {}", who(&p.who), p.text))
                .collect();
            let mut text = format!(
                "[X Agents: {} speaks to you in the group {}]\n",
                words::inline(&calls),
                words::inline(&name)
            );
            if !past.is_empty() {
                let skip = past.len().saturating_sub(40);
                text += &format!(
                    "Said since your last turn, for context:\n{}\n\n",
                    words::fence(&past[skip..].join("\n\n"))
                );
            }
            let owner = last.is_some_and(|p| p.who == Who::Owner);
            text += &if owner { said } else { words::fence(&said) };
            (bot, term, name, text, under)
        };
        let term = match term.filter(|t| self.ground.report(*t).is_some()) {
            Some(term) => term,
            None => {
                let title = format!("{} · {name}", bot.name);
                let term =
                    self.open_chat(&bot, Role::Seat { bot: id, room, under }, &title, How::default())?;
                seat(self.lock().room(room)?, under, id).term = Some(term);
                term
            }
        };
        self.deliver(None, Some(term), &text, Some(Owed::Post { room, n })).map(drop)
    }

    /// Đã trả lời xong bài này. Trả về luồng của nó và số lượt đã chuyền.
    fn answered(&self, room: u32, n: u32, bot: BotId) -> (u32, u32) {
        let mut book = self.lock();
        let Ok(one) = book.room(room) else { return (0, MOST_HOPS) };
        let Some(post) = one.posts.iter_mut().find(|p| p.n == n) else { return (0, MOST_HOPS) };
        post.waits.retain(|b| *b != bot);
        (post.under, post.hops)
    }

    pub(super) fn seat_answered(self: &Arc<Self>, room: u32, n: u32, ended: &Ended) {
        let role = self.ground.report(ended.term).and_then(|(i, ..)| i.role);
        let Some(Role::Seat { bot, .. }) = role else { return };
        let (under, hops) = self.answered(room, n, bot);
        if ended.stopped {
            return;
        }
        if ended.failed {
            let name = self.lock().state.bot(bot).map(|b| b.name.clone()).unwrap_or_default();
            let text = t!("{name} could not answer: {}", ended.trouble);
            let _ = self.post(room, Who::App, &text, None, (under, MOST_HOPS));
        } else if !words::is_quiet(&ended.answer) {
            let _ = self.post(room, Who::Bot(bot), &ended.answer, None, (under, hops + 1));
        }
    }

    pub(super) fn stop_room(&self, room: u32) -> Res<()> {
        let terms: Vec<TermId> = {
            let mut book = self.lock();
            book.room(room)?.posts.iter_mut().for_each(|p| p.waits.clear());
            book.owed.retain(|(_, o)| !matches!(o, Owed::Post { room: r, .. } if *r == room));
            book.room(room)?.terms()
        };
        terms.into_iter().for_each(|t| self.ground.stop(t));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_who_was_called() {
        let all = [(1, "Mực".to_owned()), (2, "Mực Đen".to_owned()), (3, "scout".to_owned())];
        let who = |text: &str| mentions(text, &all);
        assert_eq!(who("@Mực Đen ơi, và @scout"), (vec![2, 3], false));
        assert_eq!(who("chào @mực, xem giúp"), (vec![1], false));
        assert_eq!(who("gửi tới a@scout.vn hay example.org/@scout"), (vec![], false));
        assert_eq!(who("@scouting không phải ai"), (vec![], false));
        assert_eq!(who("```\n@scout\n```\n> @scout\nxem `@scout`"), (vec![], false));
        assert_eq!(who("@everyone họp"), (vec![], true));
    }
}
