//! Hướng dẫn cho agent: `x-agents guide` in ra, và Claude nhận qua skill.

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

## Work in parallel without conflicts

    x-agents ls                                      # projects, worktrees, terminals
    dir=$(x-agents wt new <project> <branch>)        # separate folder and branch
    x-agents agent claude -C \"$dir\" '…'
    x-agents wt check <project> <branch>             # what removing it would lose
    x-agents wt rm <project> <branch>                # refuses when something would be lost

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
