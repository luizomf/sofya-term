"""One agent's round in the real Sofya: at each step, how it truly was and what Sofya showed.

    python3 round.py NAME

In a container that try.py made, with the agent installed and no network. How the agent truly is comes from the model,
which answers only when this says so: while an answer is held back the agent works, and nothing here goes by how long
something took. Prints one line of JSON.
"""

from __future__ import annotations

import json
import sys
import time
from pathlib import Path

from agents import AGENTS, HOME, folder
from model import Asked, Model
from sofya import STAYS, DriveError, Window, cant, until

# How long an agent may take to begin, and to ask the model once it has a message.
BEGINS = 60.0
ASKS_MODEL = 30.0
# Without a word for this long after the model told it to run a command, it waits for its user.
WAITS_FOR_ITS_USER = 4.0
# An agent at rest draws nothing for this long.
QUIET = 3.0
# Twice what Sofya waits for a program that was at rest to say that it took an Enter.
UNHEARD = 30.0
# The most times that it may ask again for what failed, or for more after its answer.
AGAIN = 8
WORD = "pineapple"


class Round:
    def __init__(self, name: str) -> None:
        self.agent = AGENTS[name]
        self.folder = Path(folder(name))
        self.set_up()
        self.model = Model()
        self.window = Window(name, self.folder)
        self.steps: list[dict[str, str]] = []

    def set_up(self) -> None:
        home = Path(HOME)
        for path, content in self.agent.files.items():
            file = home / path
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text(content)
        # As the folder of a project, which some agents look at before they begin.
        self.folder.mkdir(parents=True, exist_ok=True)
        (self.folder / "README.md").write_text("# Nothing\n")
        exports = "".join(f"export {name}={value}\n" for name, value in self.agent.environment.items())
        (home / ".zshrc").write_text("PS1='%% '\n" + exports)

    def note(self, step: str, true: str, shown: str) -> None:
        self.steps.append({"step": step, "true": true, "shown": shown})

    def rest(self) -> None:
        """Waits until it draws nothing more, as an agent that waits for its user."""
        until(lambda: self.window.is_quiet(QUIET), BEGINS)

    def begin(self) -> None:
        self.window.person.say(self.agent.start)
        if not until(self.window.programs, BEGINS):
            cant("it didn't begin")
        self.rest()
        if self.agent.trust:
            self.note("trusts", "asks", self.window.shown())
            self.window.person.press(self.agent.trust)
            self.rest()
            # After an Enter, Sofya gives one that said nothing of its question some time to say that it took it.
            return self.note("starts", "at rest", self.window.shown(after="working", patience=UNHEARD))
        return self.note("starts", "at rest", self.window.shown())

    def tell(self, words: str) -> Asked:
        """Gives it something to do, which it takes to the model."""
        self.window.person.say(words)
        asked = self.model.next(ASKS_MODEL)
        if asked is None:
            cant(f"it asked the model nothing after {words!r}")
        return asked

    def end(self, asked: Asked, words: str) -> None:
        """The model's last words of a turn, and the same to whatever else the agent still asks."""
        for _ in range(AGAIN):
            asked.say(words)
            more = self.model.next(STAYS)
            if more is None:
                return
            asked = more

    def first_turn(self) -> None:
        asked = self.tell(f"Say {WORD}")
        self.note("works", "works", self.window.shown())
        self.end(asked, "Hello from nobody.")
        self.note("answers", "answered", self.window.shown(after="working"))

    def question(self) -> None:
        self.tell("Please run it").run(self.agent.command)
        result = self.model.next(WAITS_FOR_ITS_USER)
        if result is None:
            asks = self.window.shown(after="working")
            self.note("asks", "asks", asks)
            self.window.person.press(self.agent.yes)
            result = self.model.next(ASKS_MODEL)
            if result is None:
                cant(f"it asked the model nothing after {self.agent.yes!r} to its question")
            self.note("allowed", "works", self.window.shown(after=asks))
        else:
            self.note("asks", "ran it unasked", self.window.shown())
        if not (self.folder / "allowed").exists():
            cant(f"it didn't run {self.agent.command!r}")
        self.end(result, "All done.")
        self.note("ends", "answered", self.window.shown(after="working"))

    def stop(self) -> None:
        asked = self.tell("Think about it")
        self.window.shown()
        for key in self.agent.stop:
            self.window.person.press(key)
            time.sleep(0.7)
        if not asked.dropped.wait(ASKS_MODEL):
            asked.say("Too late.")
            cant(f"it went on after {self.agent.stop!r}")
        self.note("stopped", "stopped", self.window.shown(after="working"))

    def failure(self) -> None:
        asked: Asked | None = self.tell("And again")
        # A request that fails takes its time too, and work that short is no answer to Sofya.
        self.window.shown()
        for _ in range(AGAIN):
            if asked is None:
                break
            asked.fail()
            asked = self.model.next(QUIET)
        self.note("fails", "failed", self.window.shown(after="working"))

    def way_back(self) -> None:
        self.window.lose_its_shell()
        until(self.prompt, ASKS_MODEL)
        until(lambda: len(self.prompt()) > 1, QUIET * 2)
        if len(self.prompt()) <= 1:
            return self.note("back", "its shell died", "no line")
        if self.window.programs():
            return self.note("back", "its shell died", "ran by itself")
        # As somebody who reads the line first: an Enter right after it came counts as one that only woke the window.
        time.sleep(1)
        self.window.person.press("\r")
        if not until(self.window.programs, BEGINS):
            cant(f"{self.prompt()!r} began nothing")
        self.rest()
        if self.agent.trust and self.agent.trusts_again:
            self.window.person.press(self.agent.trust)
            self.rest()
        # It only came back: nothing was asked of it, so it has answered nothing.
        self.note("returns", "at rest", self.window.shown(after="working", patience=UNHEARD))
        asked = self.tell("And now?")
        has_it = WORD in asked.said
        self.end(asked, "Back.")
        return self.note("back", "its shell died", "came back" if has_it else "another conversation")

    def prompt(self) -> str:
        """The line where the shell waits, with what is typed in it. Empty while there is none."""
        last = self.window.screen().splitlines()[-1:]
        return last[0] if last and last[0].startswith("%") else ""

    def run(self) -> dict[str, object]:
        parts = {
            self.begin: ["trusts", "starts"],
            self.first_turn: ["works", "answers"],
            self.question: ["asks", "allowed", "ends"],
            self.stop: ["stopped"],
            self.failure: ["fails"],
            self.way_back: ["returns", "back"],
        }
        failures = []
        for part, steps in parts.items():
            try:
                part()
            except DriveError as why:
                done = {step["step"] for step in self.steps}
                failures.append({"steps": [step for step in steps if step not in done], "why": str(why)})
                failures[-1]["screen"] = self.window.screen()
                self.settle()
        return {
            "steps": self.steps,
            "untried": failures,
            "signs": self.window.signs,
            "heard": self.model.heard,
            "tools": self.model.tools,
        }

    def settle(self) -> None:
        """Lets whatever it still asks the model end, so that the next part begins with it at rest."""
        while (asked := self.model.next(STAYS)) is not None:
            asked.say("Never mind.")
        self.rest()


if __name__ == "__main__":
    print(json.dumps(Round(sys.argv[1]).run()))
