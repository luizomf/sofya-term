# Talk to one agent, and it runs the others

You talk with one agent. It starts others, each in a window of its own, gives each one a job, and tells you when one is done or asks
something. Meanwhile you can go on talking with it, or go and look at the others. Claude Code's own subagents work out of sight. These you can
see, talk to, and keep for the next job.

## Try it

Take a small project, with all your work committed. In Sofya, go to its folder and start `claude`, as always. Then paste this:

```
You're in Sofya, a terminal where you can open other windows and give work to other agents. Read `sofya help agents` first. Then open two windows in this folder, start an agent like you in each, and give each one a job:

1. Find where the README and the code disagree.
2. Find what the tests don't cover.

Name each window after its job. Begin each job with: "I'm the agent that your user talks with, and I'll bring you more work from them." For now they only read, and change nothing.

Wait for them in the background, so that you and I can go on talking. When one ends, tell me in a few lines what it found. If one asks for something, ask me, and don't answer for me. Leave their windows open until I say so.
```

- **It spends your plan,** or your API credit. Each of the two is a whole Claude Code, which reads your project on its own, and the one you
  talk with spends at each step too. For cheaper ones, add a line at the end of the text: "Start them with `claude --model haiku`."
- **It may ask you first.** If your Claude Code asks before each command, expect some six questions before the first answer, and more from the
  others. Give each a plain yes. "Don't ask again for `sofya`" would also let it type in every other window of Sofya, [an `ssh` to a server
  included](permissions.md#typing-in-other-windows).

## What you'll see

Nothing opens in front of you. A window in Sofya is a shell inside your tab, and the status line at the bottom lists them:

```
claude:1   readme-vs-code:2   test-coverage:3
```

Click one to go there. You see that agent at work, and you can type to it. Click the first to come back.

What follows is from a real run, in a small program that splits the bill of a restaurant, with a small model, Haiku, in all three. After 17
seconds:

> Both windows are open and their agents are working. I'm waiting on them in the background, so we can keep talking.
>
> - readme-vs-code (%2): looking for places where the README and the code disagree.
> - test-coverage (%3): looking for what the tests don't cover.

`%2` and `%3` are the ids of the two windows. Nobody typed anything more, and this came:

> The readme-vs-code window has finished. It found two mismatches, both in README.md against split.py:
>
> 1. --currency doesn't exist. The README example at line 9 uses --currency €. […]
> 2. Default people is 1, not 2. The README at line 6 says python3 split.py 100 is "for two people". […]
>
> The test-coverage window is still working. I'm waiting on it in the background.

Then it told what the other one found. All of it took less than a minute, and takes longer in a large project.

**From there you just talk.** The next message was:

> The README is right. Have the first one mend the code, and when it's done, have the other one write the tests that were missing.

It gave the first its work, waited, gave the second its own, and came back with the code fixed, 12 new tests, and three questions.

**How they all are** shows beside their names, in that row and in the panel (`Cmd+P`, on Linux `Ctrl+Shift+P`). [The signs](using.md#the-signs)
are those of the one you talk with, only small and dim: a ring while it works, a yellow dot when it waits for an answer, a green check when
it's done and you haven't been there.

**If it seems stuck,** look for a small yellow dot. Pinned (`Shift+Cmd+S` in the panel), the panel also has what that one asks, and for how long.
In the terminal, `sofya list-windows -a` in another tab says the same. Each line ends with how that window is: `working`, `done`, `blocked` and what
it asks, or `idle`, when it has nothing to do or the agent there is gone. Your other windows are in the list too.

```
split-the-bill:1 %1 awake claude /private/tmp/split-the-bill: working
split-the-bill:2 %2 awake claude /private/tmp/split-the-bill (readme-vs-code): done
split-the-bill:3 %3 awake claude /private/tmp/split-the-bill (test-coverage): working
```

**To end them,** tell the one you talk with to close their windows. To do it yourself, go to each, press `Shift+Cmd+W` (`Ctrl+Shift+Alt+W` on
Linux) and confirm. Closing the tab [doesn't end them](using.md#open-close-get-back), nor does quitting, if you press Enter when Sofya asks.
What they were doing goes on, and spends.

## What they may do

- **Each one may do what your settings let Claude Code do.** "Only read" is something that you asked for, and not a lock. In the run above,
  one ran the tests, and that left a folder behind.
- **Your yes goes through the one you talk with.** When another one asks for a permission, it tells you, you say yes, and it presses the key
  there. It could also press it without asking you, or choose "don't ask again", and no setting of Sofya prevents that. Where it matters,
  answer in that window yourself.
- **They share the folder.** Let them write in turns, as above, or each in a git worktree, or they get in each other's way.

## What it doesn't do

- **Sofya doesn't plan, and doesn't check the work.** It gives the windows, and says when one stops. The agent you talk with does the rest,
  and can be wrong, as the others can.
- **The others don't call you themselves,** they only have the small signs beside their names. Sofya
  [calls you](agents.md#when-an-agent-needs-you) for the one you talk with: when it needs a permission itself, at its first answer, when
  it has nothing left to wait for, and when another one asks something that it knows of and leaves to you. A question that another one
  asks in plain words, at the end of its turn, looks like any answer, and calls nobody by itself.
- **If the one you talk with is gone, the others go on,** and nobody tells you when they're done. Their signs show it.
- **One may refuse what the first one brings.** Sofya puts `[from the agent in %1, not from your user]`, with the id of its window, before its
  messages to an agent that already runs. That's why the text has each job begin with who it's from. If one still refuses, tell it yourself,
  in its window.

## With another agent

Pi did it too, with nearly the same text and a small model on the same computer. But it stayed busy until both were done, and one of two times
it gave the second its job only after the first. No other was tried. [What each agent has](agents.md#what-each-agent-has) says which ones can be
waited for.

The commands, and what an agent should know to do this well, are in [the page for agents](agents.md#for-the-agent).
