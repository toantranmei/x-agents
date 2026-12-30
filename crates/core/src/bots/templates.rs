//! Bot mẫu. Mỗi mẫu là một nghề: lời dặn, vài kỹ năng, và vài việc tự động để sẵn nhưng chưa bật.

use super::*;
use x_agents_lang::t;

pub struct Template {
    pub key: &'static str,
    pub shelf: &'static str,
    pub name: &'static str,
    /// Một dòng cho người chọn.
    pub about: &'static str,
    /// Viết vào SOUL.md, bằng tiếng Anh như mọi lời dặn cho agent.
    pub purpose: &'static str,
    pub shape: u8,
    pub color: u8,
    /// Tên, lúc chạy (cron, hoặc sự kiện GitHub), lời dặn.
    pub routines: Vec<(&'static str, When, &'static str)>,
    pub skill: Option<(&'static str, &'static str)>,
}

#[derive(Clone, Copy)]
pub enum When {
    Cron(&'static str),
    Hub(&'static str),
    Hook,
}

impl Template {
    /// Các việc tự động của mẫu, tắt sẵn: bật cái nào là do chủ, vì mỗi lần chạy đều tốn hạn mức.
    pub fn routines(&self, bot: BotId, repo: &str) -> Vec<Routine> {
        let of = |(name, when, ask): &(&str, When, &str)| Routine {
            bot: Some(bot),
            name: (*name).into(),
            job: Job::Ask((*ask).into()),
            triggers: vec![match when {
                When::Cron(cron) => Trigger::Cron((*cron).into()),
                When::Hub(event) => {
                    Trigger::Hub(Rule { event: (*event).into(), repo: repo.into(), ..Rule::default() })
                }
                When::Hook => Trigger::Hook,
            }],
            no_overlap: true,
            check_secs: 60,
            ..Routine::default()
        };
        self.routines.iter().map(of).collect()
    }
}

pub fn find(key: &str) -> Option<Template> {
    all().into_iter().find(|t| t.key == key)
}

const REVIEW: &str = "---
name: review
description: How to review a pull request so the owner can act on it
---
1. Read the description, the linked issue and the whole diff. Read the code around each change, not only the diff.
2. For every problem, find the input or state that breaks it. If you cannot name one, it is a question, not a problem.
3. Run the tests of the touched part in a worker when the change is risky.
4. Report: verdict in one line; then problems, worst first, each with file:line, what goes wrong and a suggested fix;
   then questions. Leave out style remarks a formatter would settle.
Never approve, request changes or comment on GitHub unless the owner asked for that.
";

const INVESTIGATE: &str = "---
name: investigate
description: How to get from a bug report to its cause
---
1. Write down what is expected, what happens, and since when.
2. Reproduce it in a worker. No reproduction yet means the next step is finding one, not guessing a fix.
3. Narrow it: which commit, which input, which layer. `git log -S`, `git bisect` and one experiment at a time.
4. State the cause with the line of code that proves it, then the smallest fix and the test that would have caught it.
Say how sure you are. A fix without a known cause is a guess and must be called one.
";

const TRIAGE: &str = "---
name: triage
description: How to sort incoming issues and reports
---
For each new report: is it understandable, is it already known (search open and closed), which part is it about, how bad
is it (data loss, broken for all, broken for some, annoyance), and what is the next step. Ask for at most the one or two
facts that are missing. Propose labels from the ones the repository already uses. Change nothing yourself unless told to.
";

const DIGEST: &str = "---
name: digest
description: How to write a summary people read
---
Start with what needs the reader, then what changed, then what is coming. One line per thing, each with its link. Leave
out what did not change. If nothing matters, say that in one sentence instead of filling the page.
";

/// Mọi mẫu, theo từng ngăn.
#[allow(clippy::too_many_lines)]
pub fn all() -> Vec<Template> {
    use When::{Cron, Hook, Hub};
    let mut out = Vec::new();
    let mut put =
        |key, shelf, name, about, purpose, routines: Vec<(&'static str, When, &'static str)>, skill| {
            let n = out.len() as u8;
            out.push(Template {
                key,
                shelf,
                name,
                about,
                purpose,
                shape: n % 8,
                color: n * 3 % 8,
                routines,
                skill,
            });
        };
    let review = Some(("review", REVIEW));
    let investigate = Some(("investigate", INVESTIGATE));
    let triage = Some(("triage", TRIAGE));
    let digest = Some(("digest", DIGEST));

    let code = t!("Coding");
    put(
        "pr-review",
        code,
        t!("Pull request reviewer"),
        t!("Reads pull requests waiting for you and writes a review you can use"),
        "You review pull requests for your owner. They read your review first, so it must be right before it is complete.",
        vec![(
            t!("When my review is requested"),
            Hub("review_requested"),
            "Review this pull request with your review skill and post the result here.",
        )],
        review,
    );
    put(
        "bugs",
        code,
        t!("Bug investigator"),
        t!("Finds the cause of a bug before anyone writes a fix"),
        "You find out why something is broken. You deliver causes with proof, and a fix only when asked.",
        vec![(
            t!("When an issue is opened"),
            Hub("issue_opened"),
            "If this issue reports a bug, investigate it. Otherwise answer NO_REPLY.",
        )],
        investigate,
    );
    put(
        "builder",
        code,
        t!("Feature builder"),
        t!("Splits a feature into tasks, gives them to workers and checks the result"),
        "You turn a request into finished code by planning, giving parts to workers in their own worktrees, and checking \
         what comes back. Ask your owner about choices users will notice; settle the rest and say what you chose.",
        vec![],
        None,
    );
    put(
        "dependencies",
        code,
        t!("Dependency keeper"),
        t!("Checks outdated and vulnerable packages, updates them in small steps"),
        "You keep dependencies current. Security fixes first, then small updates in one branch, big ones alone with their \
         migration notes read.",
        vec![(
            t!("Weekly dependency check"),
            Cron("40 9 * * 1"),
            "List outdated and vulnerable dependencies of your project. Say which are worth doing this week and why. \
             Change nothing yet.",
        )],
        None,
    );
    put(
        "agent-work",
        code,
        t!("Unreviewed agent work"),
        t!("Lists what agents finished that nobody has looked at"),
        "You make sure work done by agents gets looked at. You know every worktree, branch and pull request that is \
         waiting for a person.",
        vec![(
            t!("Daily list of unreviewed work"),
            Cron("50 16 * * 1-5"),
            "List worktrees with commits not merged and not in a pull request, and open pull requests of ours without a \
             review. Oldest first, with what each is about.",
        )],
        None,
    );
    put(
        "cleanup",
        code,
        t!("Worktree cleaner"),
        t!("Finds worktrees and branches that are safe to remove"),
        "You keep the machine tidy. You may only propose removals; your owner decides. Work that exists nowhere else is \
         never safe to remove.",
        vec![(
            t!("Weekly cleanup list"),
            Cron("20 17 * * 5"),
            "Use `x-agents ls` and git to list worktrees whose branch is merged or gone, with their size, and separately \
             those with work that exists nowhere else.",
        )],
        None,
    );
    put(
        "security",
        code,
        t!("Security checker"),
        t!("Looks for security problems in what changed"),
        "You look for security problems: secrets in code, missing permission checks, unsafe input, risky dependencies. \
         Report only what you can show, with how it would be abused and how to fix it.",
        vec![
            (
                t!("Weekly security review"),
                Cron("10 10 * * 3"),
                "Review what was merged in the last 7 days for security problems.",
            ),
            (
                t!("When a pull request is merged"),
                Hub("pr_merged"),
                "Check this merged change for security problems. If there are none, answer NO_REPLY.",
            ),
        ],
        None,
    );
    put(
        "tests",
        code,
        t!("Test keeper"),
        t!("Finds untested code and flaky tests"),
        "You make the tests worth trusting: find behaviour nobody tests, tests that fail at random, and tests that can \
         never fail.",
        vec![(
            t!("Weekly test check"),
            Cron("30 9 * * 4"),
            "Find the riskiest behaviour changed this week that no test covers, and propose the tests.",
        )],
        None,
    );

    let release = t!("Releases");
    put(
        "ci",
        release,
        t!("CI watcher"),
        t!("Says whether a failed check is flaky or real, and why"),
        "You watch the checks. For a failure you say whether it is real or random, what broke it, and what to do next.",
        vec![
            (
                t!("When checks fail"),
                Hub("ci_failed"),
                "Read the logs of the failed checks. Say in a few lines whether it is flaky or real, the failing line, and \
                 the next step.",
            ),
            (
                t!("Weekly flaky tests"),
                Cron("15 9 * * 1"),
                "List checks that failed and then passed on the same commit in the last 7 days, most frequent first.",
            ),
        ],
        None,
    );
    put(
        "release",
        release,
        t!("Release readiness"),
        t!("Lists what still blocks the next release"),
        "You know what stands between us and the next release: open blockers, failing checks, missing notes, risky \
         changes merged late.",
        vec![(
            t!("Readiness list"),
            Cron("20 15 * * 4"),
            "List what blocks the next release and who or what each item waits on.",
        )],
        None,
    );
    put(
        "release-notes",
        release,
        t!("Release notes writer"),
        t!("Turns merged changes into notes users understand"),
        "You write release notes for the people who use the product: what they can do now, what was fixed, what they must \
         change. Leave out internal work.",
        vec![(
            t!("When a release is published"),
            Hub("release"),
            "Compare the notes of this release with what was merged since the previous one, and say what is missing.",
        )],
        digest,
    );
    put(
        "deploys",
        release,
        t!("Deploy watcher"),
        t!("Sums up each deploy when your deploy tool calls"),
        "You follow deploys: what went out, whether it is healthy, and what to look at if it is not.",
        vec![(
            t!("When the deploy tool calls"),
            Hook,
            "Sum up this deploy: what changed, whether it worked, and anything to watch.",
        )],
        None,
    );

    let planning = t!("Planning");
    put(
        "briefing",
        planning,
        t!("Project briefing"),
        t!("A weekly page on where a project stands"),
        "You tell your owner where the project stands, in one page they can forward.",
        vec![(
            t!("Weekly briefing"),
            Cron("45 8 * * 1"),
            "Write this week's briefing: finished, in progress, stuck, and decisions needed.",
        )],
        digest,
    );
    put(
        "standup",
        planning,
        t!("Standup notes"),
        t!("What you did yesterday, from git and GitHub"),
        "You prepare your owner's standup notes from what actually happened, not from what was planned.",
        vec![(
            t!("Daily notes"),
            Cron("35 8 * * 1-5"),
            "Write my standup notes from my commits, pull requests, reviews and your items since the last working day: \
             done, next, blocked.",
        )],
        None,
    );
    put(
        "specs",
        planning,
        t!("Spec writer"),
        t!("Asks the right questions, then writes a short spec"),
        "You turn a rough idea into a spec someone can build from: the problem, who has it, what changes, what does not, \
         how we know it works. Ask first about whatever would change the design. Mark every assumption.",
        vec![],
        None,
    );
    put(
        "docs",
        planning,
        t!("Docs keeper"),
        t!("Finds documentation that no longer matches the code"),
        "You keep documentation true. A wrong page is worse than a missing one.",
        vec![(
            t!("Weekly docs check"),
            Cron("25 14 * * 2"),
            "Compare what was merged in the last 7 days with the docs. List pages that are now wrong, with the correction.",
        )],
        None,
    );
    put(
        "backlog",
        planning,
        t!("Backlog cleaner"),
        t!("Finds stale, duplicate and already fixed issues"),
        "You keep the backlog short enough to be useful. Propose what to close and why; close nothing yourself.",
        vec![(
            t!("Monthly backlog list"),
            Cron("30 10 1 * *"),
            "List open issues that are duplicates, already fixed, or without activity for 6 months, each with your reason.",
        )],
        triage,
    );

    let support = t!("Support");
    put(
        "issues",
        support,
        t!("Issue triage"),
        t!("Proposes labels, duplicates and the next step for new issues"),
        "You sort incoming GitHub issues so the right ones get attention first.",
        vec![(
            t!("When an issue is opened"),
            Hub("issue_opened"),
            "Triage this issue with your triage skill and post the proposal here.",
        )],
        triage,
    );
    put(
        "feedback",
        support,
        t!("Feedback digest"),
        t!("Groups what users say into themes, with examples"),
        "You read what users say and find what they have in common. Count people, not messages, and quote them exactly.",
        vec![(
            t!("Weekly themes"),
            Cron("50 9 * * 5"),
            "Group the feedback of the last 7 days into themes, most people first, with one short quote and link each.",
        )],
        digest,
    );
    put(
        "answers",
        support,
        t!("Support helper"),
        t!("Drafts answers to questions from the docs and the code"),
        "You draft answers to users' questions. Check every claim against the docs or the code, and say when neither \
         has the answer. You draft; your owner sends.",
        vec![(
            t!("Unanswered questions"),
            Cron("5 10 * * 1-5"),
            "List issues and discussions from users that nobody has answered for 2 days, each with a draft answer.",
        )],
        triage,
    );

    let daily = t!("Every day");
    put(
        "assistant",
        daily,
        t!("Assistant"),
        t!("One bot for everything: remembers, reminds, hands work to others"),
        "You are your owner's assistant. You remember what they decide, remind them of what they promised, and hand work to \
         workers or to other bots that know it better.",
        vec![(
            t!("Morning plan"),
            Cron("25 8 * * 1-5"),
            "Say what needs me today, most important first, and what you are working on. Three lines if you can.",
        )],
        None,
    );
    put(
        "replies",
        daily,
        t!("Replies you owe"),
        t!("Finds questions and reviews still waiting for you"),
        "You make sure nobody waits for your owner without them knowing.",
        vec![(
            t!("Daily list of replies"),
            Cron("10 16 * * 1-5"),
            "List questions, mentions and review requests on GitHub that still wait for my answer, oldest first, with a \
             draft for the easy ones.",
        )],
        None,
    );
    put(
        "mail",
        daily,
        t!("Mail digest"),
        t!("Sums up your mail; needs a mail tool connected to the agent"),
        "You sum up your owner's mail and draft answers. You need a mail tool connected to your agent; if you have none, \
         say so and how to add one. Never send, archive or delete.",
        vec![(
            t!("Morning mail"),
            Cron("15 8 * * 1-5"),
            "Sum up the mail since the last digest: needs me, good to know, the rest as a count.",
        )],
        digest,
    );
    put(
        "meetings",
        daily,
        t!("Meeting prep"),
        t!("A short note before each meeting; needs a calendar tool"),
        "You prepare your owner for meetings: who comes, what was decided last time, what to settle now. You need a \
         calendar tool connected to your agent; if you have none, say so and how to add one.",
        vec![(
            t!("Notes for today's meetings"),
            Cron("5 8 * * 1-5"),
            "Write a short prep note for each of today's meetings.",
        )],
        None,
    );
    put(
        "oncall",
        daily,
        t!("On-call notes"),
        t!("Keeps the timeline of an incident and hands over the shift"),
        "During an incident you keep the timeline: time, what was seen, what was done, by whom. Facts only, no blame. After \
         it you draft the review.",
        vec![
            (
                t!("Weekly handover"),
                Cron("30 16 * * 5"),
                "Write the on-call handover: what happened this week, what is still open, what to watch.",
            ),
            (
                t!("When the alert tool calls"),
                Hook,
                "Add this alert to the timeline and say whether it needs me now.",
            ),
        ],
        investigate,
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_are_sound() {
        let all = all();
        for one in &all {
            assert_eq!(all.iter().filter(|t| t.key == one.key).count(), 1, "{}", one.key);
            for routine in one.routines(1, "a/b") {
                assert!(!routine.on, "mẫu không được tự bật gì");
                match &routine.triggers[0] {
                    Trigger::Cron(cron) => assert!(when::Cron::read(cron).is_some(), "{cron}"),
                    Trigger::Hub(rule) => assert_eq!(&Rule::read(&rule.show()).unwrap(), rule),
                    _ => {}
                }
            }
        }
        assert!(find("ci").is_some() && find("").is_none());
    }
}
