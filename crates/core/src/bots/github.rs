//! Chuyện xảy ra trên GitHub, hỏi bằng chính `gh` của người dùng mỗi phút một lần. Không cần máy chủ trung gian nào, đổi
//! lại chỉ thấy khi máy đang thức; lúc tỉnh dậy thì đọc bù những gì đã lỡ.
//!
//! Mỗi kho chỉ tốn một câu hỏi GraphQL, dù có bao nhiêu việc tự động đang canh nó.

use super::engine::{Bots, Call, lock};
use super::*;
use crate::os;
use crate::paths::{Paths, write_atomic};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::process::{Command, Stdio};
use std::sync::Arc;
use x_agents_lang::t;

/// Tên và ý nghĩa, đúng như dòng lệnh dùng.
pub const EVENTS: &[(&str, &str)] = &[
    ("pr_opened", "a pull request was opened"),
    ("pr_merged", "a pull request was merged"),
    ("pr_closed", "a pull request was closed without merging"),
    ("pr_labeled", "a label was added to a pull request"),
    ("pr_conflicted", "a pull request got merge conflicts"),
    ("review_requested", "you were asked to review a pull request"),
    ("review", "someone reviewed a pull request"),
    ("comment", "someone commented on a pull request or issue"),
    ("ci_failed", "the checks of a pull request failed"),
    ("ci_passed", "the checks of a pull request all passed"),
    ("ci_finished", "the checks of a pull request finished, either way"),
    ("issue_opened", "an issue was opened"),
    ("issue_closed", "an issue was closed"),
    ("issue_labeled", "a label was added to an issue"),
    ("release", "a release was published"),
];

const EVERY: u64 = 60;

const QUESTION: &str = "query($o:String!,$r:String!){viewer{login}repository(owner:$o,name:$r){\
pullRequests(first:30,orderBy:{field:UPDATED_AT,direction:DESC}){nodes{number title url state isDraft createdAt \
author{login}mergeable headRefOid labels(first:20){nodes{name}}reviewRequests(first:20){nodes{requestedReviewer{\
...on User{login}}}}comments(last:10){nodes{id createdAt url body author{login}}}reviews(last:10){nodes{id submittedAt \
url state body author{login}comments(first:10){nodes{path line body}}}}commits(last:1){nodes{commit{statusCheckRollup{\
state contexts(first:50){nodes{...on CheckRun{name conclusion}...on StatusContext{context state}}}}}}}}}\
issues(first:30,orderBy:{field:UPDATED_AT,direction:DESC}){nodes{number title url state createdAt body author{login}\
labels(first:20){nodes{name}}comments(last:10){nodes{id createdAt url body author{login}}}}}\
releases(first:5,orderBy:{field:CREATED_AT,direction:DESC}){nodes{tagName url description isDraft author{login}}}}}";

#[derive(Default)]
pub struct Watch {
    pub trouble: String,
    last: u64,
    busy: bool,
}

/// Lần nhìn trước của một kho.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Snap {
    /// Đã nhìn lần nào chưa: lần đầu chỉ ghi nhớ, không coi mọi thứ cũ là mới.
    ready: bool,
    pulls: BTreeMap<u32, Pull>,
    issues: BTreeMap<u32, Issue>,
    /// Bình luận và lượt duyệt đã thấy.
    said: BTreeSet<String>,
    releases: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Pull {
    state: String,
    labels: BTreeSet<String>,
    asked: bool,
    conflicted: bool,
    /// Commit và kết quả đã báo cho nó.
    checked: (String, String),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Issue {
    open: bool,
    labels: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct News {
    pub event: &'static str,
    pub number: Option<u32>,
    pub label: String,
    pub who: String,
    pub text: String,
}

impl Rule {
    /// `github.ci_failed in=chu/kho number=12 from=@lan,@nam contains="chữ có dấu cách"`.
    pub fn read(text: &str) -> Result<Self, String> {
        let words = split(text);
        let mut words = words.iter();
        let event = words.next().map(|w| w.trim_start_matches("github.")).unwrap_or_default();
        if !EVENTS.iter().any(|(name, _)| *name == event) {
            let all: Vec<_> = EVENTS.iter().map(|(n, _)| format!("github.{n}")).collect();
            return Err(t!("There is no event \"{event}\". Known: {}", all.join(", ")));
        }
        let mut rule = Self { event: event.into(), ..Self::default() };
        let people = |v: &str| -> Vec<String> {
            v.split(',')
                .map(|p| p.trim().trim_start_matches('@').to_lowercase())
                .filter(|p| !p.is_empty())
                .collect()
        };
        for word in words {
            let (key, value) =
                word.split_once('=').ok_or_else(|| t!("\"{word}\" should look like key=value"))?;
            match key {
                "in" | "repo" => rule.repo = value.into(),
                "number" | "subject" => {
                    let (repo, number) = value.rsplit_once('#').unwrap_or(("", value));
                    if !repo.is_empty() {
                        rule.repo = repo.into();
                    }
                    rule.number = Some(number.parse().map_err(|_| t!("\"{number}\" is not a number"))?);
                }
                "label" => rule.label = value.into(),
                "from" => rule.from = people(value),
                "except" => rule.except = people(value),
                "contains" => rule.contains = value.into(),
                _ => {
                    return Err(t!(
                        "Unknown filter \"{key}\". Use in, number, label, from, except, contains."
                    ));
                }
            }
        }
        if !is_repo(&rule.repo) {
            return Err(t!("Say which repository: in=owner/name").into());
        }
        Ok(rule)
    }

    /// `rule` là chuyện vừa xảy ra, viết cùng dạng.
    pub fn matches(&self, rule: &Rule, text: &str, who: &str) -> bool {
        let who = who.to_lowercase();
        let has = |all: &[String]| all.contains(&who);
        self.event == rule.event
            && self.repo.eq_ignore_ascii_case(&rule.repo)
            && self.number.is_none_or(|n| rule.number == Some(n))
            && (self.label.is_empty() || self.label.eq_ignore_ascii_case(&rule.label))
            && (self.from.is_empty() || has(&self.from))
            && !has(&self.except)
            && (self.contains.is_empty()
                || crate::fold::fold(text).contains(&crate::fold::fold(&self.contains)))
    }

    pub fn show(&self) -> String {
        let mut out = format!("github.{} in={}", self.event, self.repo);
        let mut put = |key: &str, value: &str| {
            if !value.is_empty() {
                out += &if value.contains(' ') {
                    format!(" {key}=\"{value}\"")
                } else {
                    format!(" {key}={value}")
                };
            }
        };
        put("number", &self.number.map(|n| n.to_string()).unwrap_or_default());
        put("label", &self.label);
        put("from", &self.from.join(","));
        put("except", &self.except.join(","));
        put("contains", &self.contains);
        out
    }
}

pub(super) fn is_repo(name: &str) -> bool {
    let word = |p: &str| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    name.split_once('/').is_some_and(|(a, b)| word(a) && word(b))
}

/// Tách theo dấu cách, giữ nguyên phần trong ngoặc kép.
fn split(text: &str) -> Vec<String> {
    let (mut out, mut now, mut quoted) = (Vec::new(), String::new(), false);
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !now.is_empty() {
                    out.push(std::mem::take(&mut now));
                }
            }
            c => now.push(c),
        }
    }
    if !now.is_empty() {
        out.push(now);
    }
    out
}

fn nodes(value: &Value) -> impl Iterator<Item = &Value> {
    value["nodes"].as_array().into_iter().flatten()
}

fn word(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn short(text: &str) -> String {
    text.chars().take(2000).collect()
}

/// So với lần trước, có gì mới. `watched`: những số có người canh riêng, đã xanh sẵn thì báo ngay.
fn compare(old: &Snap, seen: &Value, watched: &BTreeSet<u32>) -> (Snap, Vec<News>) {
    let me = word(&seen["viewer"]["login"]);
    let repo = &seen["repository"];
    let mut new = Snap { ready: true, ..old.clone() };
    let mut out = Vec::new();
    let login = |v: &Value| word(&v["author"]["login"]);
    let labels = |v: &Value| nodes(&v["labels"]).map(|l| word(&l["name"])).collect::<BTreeSet<_>>();
    let mut say = |event, number: Option<u32>, label: &str, who: String, text: String| {
        out.push(News { event, number, label: label.into(), who, text });
    };
    let comments = |one: &Value, head: &str, number: u32, new: &mut Snap, say: &mut dyn FnMut(News)| {
        for c in nodes(&one["comments"]) {
            let who = word(&c["author"]["login"]);
            // Chính chủ (và bot làm thay chủ) nói thì không tự gọi mình dậy.
            if new.said.insert(word(&c["id"])) && old.ready && who != me {
                let text = format!(
                    "@{who} commented on {head}\n{}\n\n{}",
                    word(&c["url"]),
                    short(&word(&c["body"]))
                );
                say(News { event: "comment", number: Some(number), label: String::new(), who, text });
            }
        }
    };
    let mut talk = Vec::new();
    for pr in nodes(&repo["pullRequests"]) {
        let Some(number) = pr["number"].as_u64().map(|n| n as u32) else { continue };
        let head = format!("pull request #{number} \"{}\"", word(&pr["title"]));
        let link = word(&pr["url"]);
        let before = old.pulls.get(&number);
        // Lần đầu nhìn kho, hoặc pull request cũ vừa ngoi lên lại: chỉ ghi nhớ.
        let known = before.is_some();
        let was = before.cloned().unwrap_or_default();
        let mut now = Pull { state: word(&pr["state"]), labels: labels(pr), ..was.clone() };
        let who = login(pr);
        if !known && old.ready && now.state == "OPEN" {
            say("pr_opened", Some(number), "", who.clone(), format!("@{who} opened {head}\n{link}"));
        }
        if known && was.state == "OPEN" && now.state == "MERGED" {
            say("pr_merged", Some(number), "", who.clone(), format!("{head} was merged\n{link}"));
        }
        if known && was.state == "OPEN" && now.state == "CLOSED" {
            say(
                "pr_closed",
                Some(number),
                "",
                who.clone(),
                format!("{head} was closed without merging\n{link}"),
            );
        }
        for label in now.labels.difference(&was.labels).filter(|_| known) {
            say(
                "pr_labeled",
                Some(number),
                label,
                who.clone(),
                format!("{head} got the label {label}\n{link}"),
            );
        }
        now.asked = nodes(&pr["reviewRequests"]).any(|r| r["requestedReviewer"]["login"] == me.as_str());
        if now.asked && !was.asked && old.ready {
            say(
                "review_requested",
                Some(number),
                "",
                who.clone(),
                format!("Your review was requested on {head}\n{link}"),
            );
        }
        // UNKNOWN nghĩa là GitHub đang tính lại, giữ ý kiến cũ.
        let open = now.state == "OPEN";
        match pr["mergeable"].as_str() {
            Some("CONFLICTING") => now.conflicted = true,
            Some("MERGEABLE") => now.conflicted = false,
            _ => {}
        }
        let first = !old.ready && watched.contains(&number);
        if open && now.conflicted && !was.conflicted && (old.ready || first) {
            say(
                "pr_conflicted",
                Some(number),
                "",
                who.clone(),
                format!("{head} has merge conflicts\n{link}"),
            );
        }
        let rollup = nodes(&pr["commits"]).next().map_or(&Value::Null, |c| &c["commit"]["statusCheckRollup"]);
        let result = match rollup["state"].as_str() {
            Some("SUCCESS") => "passed",
            Some("FAILURE" | "ERROR") => "failed",
            _ => "",
        };
        let checked = (word(&pr["headRefOid"]), result.to_owned());
        if open && !result.is_empty() && checked != was.checked {
            now.checked = checked;
            if known || first {
                let bad: Vec<String> = nodes(&rollup["contexts"])
                    .filter(|c| {
                        let end = c["conclusion"].as_str().or(c["state"].as_str()).unwrap_or_default();
                        !matches!(end, "" | "SUCCESS" | "NEUTRAL" | "SKIPPED" | "PENDING" | "EXPECTED")
                    })
                    .map(|c| c["name"].as_str().or(c["context"].as_str()).unwrap_or("?").to_owned())
                    .collect();
                let list =
                    if bad.is_empty() { String::new() } else { format!("\nFailed: {}", bad.join(", ")) };
                let text = format!("The checks of {head} {result}\n{link}{list}");
                let event = if result == "passed" { "ci_passed" } else { "ci_failed" };
                say(event, Some(number), "", who.clone(), text.clone());
                say("ci_finished", Some(number), "", who.clone(), text);
            }
        }
        for review in nodes(&pr["reviews"]) {
            let who = login(review);
            if !new.said.insert(word(&review["id"])) || !old.ready || who == me {
                continue;
            }
            let state = word(&review["state"]).to_lowercase().replace('_', " ");
            let lines: Vec<String> = nodes(&review["comments"])
                .map(|c| format!("- {}:{} {}", word(&c["path"]), c["line"], short(&word(&c["body"]))))
                .collect();
            let text = format!(
                "@{who} reviewed {head}: {state}\n{}\n\n{}\n{}",
                word(&review["url"]),
                short(&word(&review["body"])),
                lines.join("\n")
            );
            talk.push(News { event: "review", number: Some(number), label: String::new(), who, text });
        }
        comments(pr, &head, number, &mut new, &mut |n| talk.push(n));
        new.pulls.insert(number, now);
    }
    for issue in nodes(&repo["issues"]) {
        let Some(number) = issue["number"].as_u64().map(|n| n as u32) else { continue };
        let (head, link) = (format!("issue #{number} \"{}\"", word(&issue["title"])), word(&issue["url"]));
        let before = old.issues.get(&number);
        let was = before.cloned().unwrap_or_default();
        let now = Issue { open: issue["state"] == "OPEN", labels: labels(issue) };
        let who = login(issue);
        if before.is_none() && old.ready && now.open {
            let text = format!("@{who} opened {head}\n{link}\n\n{}", short(&word(&issue["body"])));
            say("issue_opened", Some(number), "", who.clone(), text);
        }
        if was.open && !now.open {
            say("issue_closed", Some(number), "", who.clone(), format!("{head} was closed\n{link}"));
        }
        for label in now.labels.difference(&was.labels).filter(|_| before.is_some()) {
            say(
                "issue_labeled",
                Some(number),
                label,
                who.clone(),
                format!("{head} got the label {label}\n{link}"),
            );
        }
        comments(issue, &head, number, &mut new, &mut |n| talk.push(n));
        new.issues.insert(number, now);
    }
    for release in nodes(&repo["releases"]).filter(|r| r["isDraft"] != true) {
        let tag = word(&release["tagName"]);
        if new.releases.insert(tag.clone()) && old.ready {
            let text = format!(
                "{tag} was released\n{}\n\n{}",
                word(&release["url"]),
                short(&word(&release["description"]))
            );
            say("release", None, "", login(release), text);
        }
    }
    // Sổ không được dài mãi.
    while new.pulls.len() > 500 {
        new.pulls.pop_first();
    }
    while new.issues.len() > 500 {
        new.issues.pop_first();
    }
    out.extend(talk);
    (new, out)
}

fn file(paths: &Paths) -> PathBuf {
    paths.home.join("bots-github.json")
}

fn ask(path: &str, repo: &str) -> Result<Value, String> {
    let gh = os::find_program("gh", path)
        .ok_or_else(|| t!("GitHub CLI is not installed. Install it in Settings › Agents.").to_owned())?;
    let (owner, name) = repo.split_once('/').unwrap_or_default();
    let mut run = Command::new(gh);
    os::quiet(&mut run);
    crate::forges::env_of_repo(repo).put_on(&mut run);
    let out = run
        .args(["api", "graphql", "-f", &format!("query={QUESTION}"), "-f", &format!("o={owner}"), "-f"])
        .arg(format!("r={name}"))
        .env("PATH", path)
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        if why.contains("gh auth login") {
            return Err(t!("GitHub CLI is not signed in. Run `gh auth login` on this machine.").into());
        }
        return Err(format!("{repo}: {}", crate::chat::first_line(&why)));
    }
    let all: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    Ok(all["data"].clone())
}

impl Bots {
    pub(super) fn watch_hub(self: &Arc<Self>, now: u64) {
        let mut repos: BTreeMap<String, BTreeSet<u32>> = BTreeMap::new();
        {
            let book = self.lock();
            for trigger in book.state.routines.iter().filter(|r| r.on).flat_map(|r| &r.triggers) {
                if let Trigger::Hub(rule) = trigger {
                    repos.entry(rule.repo.to_lowercase()).or_default().extend(rule.number);
                }
            }
        }
        let mut hub = lock(&self.hub);
        if repos.is_empty() {
            hub.trouble.clear();
            return;
        }
        if hub.busy || now < hub.last + EVERY {
            return;
        }
        (hub.busy, hub.last) = (true, now);
        let me = Arc::clone(self);
        std::thread::spawn(move || {
            let trouble = me.look_at_hub(&repos);
            let mut hub = lock(&me.hub);
            hub.busy = false;
            if hub.trouble != trouble {
                let _ = me.calls.send(Call::HubTrouble(trouble));
            }
        });
    }

    fn look_at_hub(&self, repos: &BTreeMap<String, BTreeSet<u32>>) -> String {
        let file = file(&self.paths);
        let mut all: BTreeMap<String, Snap> =
            std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        all.retain(|repo, _| repos.contains_key(repo));
        let path = crate::daemon::user_path();
        let mut trouble = String::new();
        for (repo, watched) in repos {
            let seen = match ask(&path, repo) {
                Ok(seen) if seen["repository"].is_object() => seen,
                Ok(_) => {
                    trouble = t!("{repo} was not found, or this GitHub account cannot see it");
                    continue;
                }
                Err(e) => {
                    trouble = e;
                    continue;
                }
            };
            let old = all.remove(repo).unwrap_or_default();
            let (new, news) = compare(&old, &seen, watched);
            all.insert(repo.clone(), new);
            for one in news {
                let rule = Rule {
                    event: one.event.into(),
                    repo: repo.clone(),
                    number: one.number,
                    label: one.label,
                    ..Rule::default()
                };
                let _ = self.calls.send(Call::Hub { rule, text: one.text, who: one.who, key: String::new() });
            }
        }
        if let Err(e) =
            serde_json::to_vec(&all).map_err(std::io::Error::other).and_then(|b| write_atomic(&file, &b))
        {
            eprintln!("Could not write {}: {e}", file.display());
        }
        trouble
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn world(state: &str, sha: &str, ci: &str, comments: &[(&str, &str)]) -> Value {
        let comments: Vec<Value> = comments
            .iter()
            .map(|(id, who)| json!({"id": id, "url": "u", "body": "sửa giúp", "author": {"login": who}}))
            .collect();
        json!({"viewer": {"login": "toan"}, "repository": {
            "pullRequests": {"nodes": [{"number": 7, "title": "Sửa lỗi", "url": "https://x/7", "state": state,
                "author": {"login": "lan"}, "mergeable": "MERGEABLE", "headRefOid": sha,
                "labels": {"nodes": [{"name": "bug"}]}, "comments": {"nodes": comments},
                "commits": {"nodes": [{"commit": {"statusCheckRollup": {"state": ci, "contexts": {"nodes":
                    [{"name": "lint", "conclusion": "FAILURE"}, {"name": "test", "conclusion": "SUCCESS"}]}}}}]}}]},
            "issues": {"nodes": []}, "releases": {"nodes": []}}})
    }

    fn names(news: &[News]) -> Vec<&str> {
        news.iter().map(|n| n.event).collect()
    }

    #[test]
    fn tells_each_thing_once() {
        let none = BTreeSet::new();
        let (a, news) = compare(&Snap::default(), &world("OPEN", "1", "SUCCESS", &[("c1", "lan")]), &none);
        assert!(news.is_empty(), "lần đầu chỉ ghi nhớ");
        let (b, news) = compare(
            &a,
            &world("OPEN", "2", "PENDING", &[("c1", "lan"), ("c2", "toan"), ("c3", "nam")]),
            &none,
        );
        assert_eq!(names(&news), ["comment"], "lời của chính chủ không tính");
        assert_eq!(news[0].who, "nam");
        let (c, news) = compare(&b, &world("OPEN", "2", "FAILURE", &[]), &none);
        assert_eq!(names(&news), ["ci_failed", "ci_finished"]);
        assert!(news[0].text.ends_with("Failed: lint"));
        let (d, news) = compare(&c, &world("OPEN", "2", "FAILURE", &[]), &none);
        assert!(news.is_empty());
        let (_, news) = compare(&d, &world("MERGED", "3", "SUCCESS", &[]), &none);
        assert_eq!(names(&news), ["pr_merged"]);
        // Canh riêng một pull request đã xanh sẵn: báo luôn, không chờ lần đổi tiếp.
        let (_, news) = compare(&Snap::default(), &world("OPEN", "1", "SUCCESS", &[]), &BTreeSet::from([7]));
        assert_eq!(names(&news), ["ci_passed", "ci_finished"]);
    }

    #[test]
    fn rules_read_and_match() {
        let rule = Rule::read("github.comment in=Toan/Web from=@Lan,nam contains=\"sua giup\"").unwrap();
        assert_eq!(Rule::read(&rule.show()).unwrap(), rule);
        let seen =
            Rule { event: "comment".into(), repo: "toan/web".into(), number: Some(7), ..Rule::default() };
        assert!(rule.matches(&seen, "nhờ sửa giúp với", "LAN"));
        assert!(!rule.matches(&seen, "nhờ sửa giúp với", "ai-do") && !rule.matches(&seen, "xong", "lan"));
        assert_eq!(Rule::read("ci_failed number=a/b#12").unwrap().number, Some(12));
        for bad in [
            "",
            "github.x in=a/b",
            "github.comment",
            "github.comment in=a",
            "comment in=a/b mau=do",
            "comment in=a/b;ls/c",
        ] {
            assert!(Rule::read(bad).is_err(), "{bad}");
        }
    }
}
