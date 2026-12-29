"""The app on a desktop that nobody sees: KWin with a virtual screen, and hands and eyes on it.

`just test-desktop` runs it, on a Linux with KDE's window manager. It ends with the first thing that isn't as it should.
"""

from __future__ import annotations

import os
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import TYPE_CHECKING, Any

import dbus  # ty: ignore[import-not-found]

if TYPE_CHECKING:
    from collections.abc import Callable

PROGRAMS = Path(__file__).parents[2] / "target/debug"
PATIENCE = 10.0
FAKE_INPUT = "org_kde_kwin_fake_input"
# The numbers of things in what is said on Wayland, and how long the beginning of each word is.
DISPLAY, LIST, OVER, INPUT = 1, 2, 3, 4
HEAD = 8
# As the kernel numbers them.
LEFT = 0x110
ESCAPE, ENTER, CONTROL, SHIFT, ALT, F11 = 1, 28, 29, 42, 56, 87
KEYS = dict(zip("1234567890-=", range(2, 14), strict=True)) | {" ": 57, "\n": ENTER, ".": 52, "/": 53}
for row, first in (("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)):
    KEYS |= {letter: first + index for index, letter in enumerate(row)}
# Where a Brazilian keyboard has these.
TILDE, ACUTE, CEDILLA = 40, 26, 39
# Of the title bar that KDE draws: how high it is, and how far its buttons are from its right.
BAR, CROSS, FULL = 46, 19, 49
# A bus that starts no program by itself: KDE's would crash here, one after the other.
BUS = """<busconfig><type>session</type><listen>unix:path={}/bus</listen><auth>EXTERNAL</auth><policy context="default">
<allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>"""
# Stands for another machine: a folder is its state, and what would go there by ssh runs here.
SSH = r"""#!/bin/sh
for line; do :; done
export HOME={0} SOFYA_STATE_DIR={0}/box
case $line in "env PATH="*) exec sh -c "$(echo "$line" | sed 's/^env PATH="[^"]*"/env PATH="$PATH"/')" ;; esac
"""
LAYOUT = "[Layout]\nLayoutList=br\nUse=true\n"


def text(value: str) -> bytes:
    raw = value.encode() + b"\0"
    return struct.pack("<I", len(raw)) + raw + b"\0" * (-len(raw) % 4)


class Hands:
    """Types and clicks, in the few words of Wayland that this takes."""

    def __init__(self, path: Path) -> None:
        self.stream = socket.socket(socket.AF_UNIX)
        self.stream.connect(str(path))
        self.send(DISPLAY, 1, struct.pack("<I", LIST))
        self.send(DISPLAY, 0, struct.pack("<I", OVER))
        name = self.find(FAKE_INPUT)
        self.send(LIST, 0, struct.pack("<I", name) + text(FAKE_INPUT) + struct.pack("<II", 4, INPUT))
        self.send(INPUT, 0, text("a test") + text("to test"))

    def send(self, thing: int, request: int, body: bytes = b"") -> None:
        self.stream.sendall(struct.pack("<II", thing, (HEAD + len(body)) << 16 | request) + body)

    def find(self, wanted: str) -> int:
        data = b""
        while True:
            data += self.stream.recv(1 << 16)
            while len(data) >= HEAD and len(data) >= (size := struct.unpack_from("<I", data, 4)[0] >> 16):
                thing, body, data = struct.unpack_from("<I", data)[0], data[HEAD:size], data[size:]
                if thing == OVER:
                    sys.exit(f"this KWin has no {wanted}")
                if thing == LIST:
                    name, length = struct.unpack_from("<II", body)
                    if body[HEAD : HEAD + length - 1].decode() == wanted:
                        return name

    def move(self, x: float, y: float) -> None:
        self.send(INPUT, 9, struct.pack("<ii", int(x * 256), int(y * 256)))
        time.sleep(0.03)

    def button(self, *, down: bool) -> None:
        self.send(INPUT, 2, struct.pack("<II", LEFT, down))
        time.sleep(0.03)

    def click(self, x: float, y: float) -> None:
        self.move(x, y)
        self.button(down=True)
        self.button(down=False)

    def drag(self, start: tuple[float, float], by: tuple[float, float]) -> None:
        self.move(*start)
        self.button(down=True)
        for step in range(1, 11):
            self.move(start[0] + by[0] * step / 10, start[1] + by[1] * step / 10)
        self.button(down=False)

    def press(self, *codes: int) -> None:
        for down, order in ((1, codes), (0, codes[::-1])):
            for code in order:
                self.send(INPUT, 10, struct.pack("<II", code, down))
                time.sleep(0.01)

    def type(self, line: str) -> None:
        for letter in line:
            self.press(KEYS[letter])

    def shortcut(self, letter: str, *more: int) -> None:
        self.press(CONTROL, SHIFT, *more, KEYS[letter])


class Desk:
    """A desktop with a home and a bus of its own."""

    def __init__(self, home: Path, *, scale: float) -> None:
        self.home = home
        self.processes: list[subprocess.Popen[bytes]] = []
        (home / "config").mkdir()
        (home / "config/kxkbrc").write_text(LAYOUT)
        (home / ".profile").write_text("PS1='$ '\n")
        (home / "state").mkdir(mode=0o700)
        others = ("DISPLAY", "SOFYA_", "TMUX", "WAYLAND_DISPLAY")
        self.env = {name: value for name, value in os.environ.items() if not name.startswith(others)}
        self.env |= {
            "HOME": str(home),
            "KWIN_WAYLAND_NO_PERMISSION_CHECKS": "1",
            "SHELL": "/bin/sh",
            "SOFYA_STATE_DIR": str(home / "state"),
            "XDG_CONFIG_HOME": str(home / "config"),
            "XDG_CURRENT_DESKTOP": "KDE",
            "XDG_RUNTIME_DIR": str(home),
        }
        for folder in ("bin", "box"):
            (home / folder).mkdir(mode=0o700)
        (home / "bin/ssh").write_text(SSH.format(home))
        (home / "bin/ssh").chmod(0o700)
        for name, program in (("sofya", "sofya-cli"), ("sofya-server", "sofya-server")):
            (home / "bin" / name).symlink_to(PROGRAMS / program)
        self.app = home / "installed/sofya"
        self.install()
        self.env["PATH"] = f"{home}/bin:{self.env['PATH']}"
        address = f"unix:path={home}/bus"
        (home / "bus.xml").write_text(BUS.format(home))
        self.run("dbus-daemon", "--nofork", f"--config-file={home}/bus.xml")
        self.env["DBUS_SESSION_BUS_ADDRESS"] = address
        self.until("a bus", (home / "bus").exists)
        size = ("--width", str(int(1600 * scale)), "--height", str(int(1000 * scale)))
        self.run("kwin_wayland", "--virtual", "--no-lockscreen", *size, "--socket", "desk")
        self.until("a desktop", (home / "desk").exists)
        self.env |= {"WAYLAND_DISPLAY": "desk", "XDG_SESSION_TYPE": "wayland"}
        self.bus = dbus.bus.BusConnection(address)
        self.until("KWin on the bus", lambda: self.bus.name_has_owner("org.kde.KWin"))
        self.hands = Hands(home / "desk")
        self.said = home / "said"
        self.run(sys.executable, __file__, "notices", str(self.said))
        self.until("somebody who shows notifications", self.said.exists)
        if scale != 1:
            subprocess.run(["kscreen-doctor", f"output.1.scale.{scale}"], env=self.env, check=True, capture_output=True)

    def install(self) -> None:
        """Puts the app in its place, or another one there, as an update does: what runs goes on without its file."""
        self.app.parent.mkdir(exist_ok=True)
        for name in ("sofya", "sofya-server"):
            shutil.copy2(PROGRAMS / name, self.app.parent / "new")
            (self.app.parent / "new").replace(self.app.parent / name)

    def run(self, *command: str) -> subprocess.Popen[bytes]:
        with (self.home / "log").open("ab") as log:
            process = subprocess.Popen(command, env=self.env, cwd=self.home, stdout=log, stderr=log)
        self.processes.insert(0, process)
        return process

    def close(self) -> None:
        for process in self.processes:
            process.terminate()
        for process in self.processes:
            process.wait()

    def until(self, what: str, done: Callable[[], object]) -> None:
        end = time.monotonic() + PATIENCE
        while not done():
            if time.monotonic() > end:
                sys.exit(f"it never came to this: {what}\n{(self.home / 'log').read_text()[-3000:]}")
            time.sleep(0.02)
        print(f"ok: {what}", flush=True)

    def ask(self, path: str, interface: str) -> Any:  # noqa: ANN401, it's whatever is there
        return dbus.Interface(self.bus.get_object("org.kde.KWin", path), interface)

    def windows(self, of: str = "sofya") -> list[dict[str, Any]]:
        found = self.ask("/WindowsRunner", "org.kde.krunner1").Match("")
        kwin = self.ask("/KWin", "org.kde.KWin")
        windows = [kwin.getWindowInfo(one) for one in {str(match[0]).split("_", 1)[1] for match in found}]
        return [window for window in windows if of in str(window.get("resourceClass"))]  # none if it has just gone

    def window(self) -> dict[str, Any]:
        return self.windows()[0]

    def script(self, line: str) -> None:
        file = self.home / f"{time.monotonic_ns()}.js"
        file.write_text(line)
        scripts = self.ask("/Scripting", "org.kde.kwin.Scripting")
        scripts.loadScript(str(file))
        scripts.start()

    def come_back(self) -> None:
        """Gives the keyboard to the app, which a box had."""
        self.script("workspace.activeWindow = workspace.windowList().find(w => `${w.resourceClass}`.includes('sofya'))")
        time.sleep(0.3)

    def sofya(self, *words: str) -> str:
        command = [PROGRAMS / "sofya-cli", *words]
        return subprocess.run(command, env=self.env, check=True, capture_output=True, text=True).stdout

    def panes(self, what: str) -> list[str]:
        return self.sofya("list-panes", "-a", "-F", f"#{{{what}}}").split()

    def screen(self, pane: str = "%1") -> str:
        return self.sofya("capture-pane", "-t", pane)

    def rows(self) -> int:
        """What the program in the first window knows of its size."""
        asked = ["stty", "-F", f"/proc/{self.panes('pane_pid')[0]}/fd/0", "size"]
        return int(subprocess.run(asked, check=True, capture_output=True, text=True).stdout.split()[0])


def shape_window(desk: Desk) -> None:
    hands, (x, y, width, height) = desk.hands, (float(desk.window()[side]) for side in ("x", "y", "width", "height"))
    hands.drag((x + width / 2, y + 20), (100, 60))
    desk.until("its bar moves it", lambda: (desk.window()["x"], desk.window()["y"]) == (x + 100, y + 60))
    rows = desk.rows()
    hands.drag((x + 100 + width, y + 60 + height), (-200, -100))
    desk.until("its corner gives it another size", lambda: desk.window()["width"] < width - 150)
    desk.until("and its program hears of it", lambda: desk.rows() < rows)
    before = desk.window()
    hands.click(before["x"] + before["width"] - FULL, before["y"] + 20)
    desk.until("a button fills the screen with it", lambda: desk.window()["maximizeHorizontal"])
    after = desk.window()
    hands.click(after["x"] + after["width"] - FULL, after["y"] + 20)
    desk.until("and undoes that", lambda: desk.window()["width"] == before["width"])
    hands.press(F11)
    desk.until("F11 has the whole screen", lambda: desk.window()["fullscreen"])
    hands.press(F11)
    desk.until("and gives it back", lambda: not desk.window()["fullscreen"])


def hide_flood(desk: Desk) -> None:
    """One window waits for nothing that the desktop doesn't do for another that nobody sees."""
    hands = desk.hands
    hands.shortcut("n")
    desk.until("another window", lambda: len(desk.windows()) > 1)
    desk.until("with a prompt", lambda: "$" in desk.screen("%2"))
    hands.type("yes flood\n")
    desk.until("prints without end", lambda: "flood\nflood" in desk.screen("%2"))
    hands.shortcut("m")
    desk.until("and leaves the screen", lambda: any(window["minimized"] for window in desk.windows()))
    time.sleep(1)
    other = next(window for window in desk.windows() if not window["minimized"])
    hands.click(other["x"] + 300, other["y"] + 300)
    hands.type("echo still here\n")
    desk.until("the first one goes on", lambda: "\nstill here" in desk.screen())
    show = "w.minimized = false; workspace.activeWindow = w"
    desk.script(f"workspace.windowList().filter(w => w.minimized).forEach(w => {{ {show} }})")
    desk.until("the other is back", lambda: not any(window["minimized"] for window in desk.windows()))
    hands.press(CONTROL, KEYS["c"])
    desk.until("and hears Control C", lambda: desk.screen("%2").rstrip().endswith("$"))
    hands.type("exit\n")
    desk.until("it goes with its shell", lambda: len(desk.windows()) == 1)


def write_letters(desk: Desk) -> None:
    hands = desk.hands
    hands.type("cat\n")
    desk.until("a program that reads", lambda: "$ cat\n" in desk.screen())
    hands.press(TILDE)
    hands.type("a")
    hands.press(ACUTE)
    hands.type("e")
    hands.press(CEDILLA)
    hands.press(SHIFT, TILDE)
    hands.type("o\n")
    desk.until("accents wait for their letters", lambda: "\nãéçô\nãéçô" in desk.screen())


def ask_first(desk: Desk) -> None:
    hands = desk.hands
    subprocess.run(["wl-copy", "one\ntwo\n"], env=desk.env, check=True)
    for key, answer, times in ((ESCAPE, "no", 0), (ENTER, "yes", 2)):
        hands.shortcut("v")
        desk.until("it asks before it pastes lines there", lambda: desk.windows("kdialog"))
        time.sleep(0.7)  # it takes no key before it's drawn
        hands.press(key)
        desk.until(f"a key says {answer}", lambda: not desk.windows("kdialog"))
        desk.until("and that's what is done", lambda times=times: desk.screen().count("two") == times)
        desk.come_back()
    hands.shortcut("w", ALT)
    desk.until("it asks before it ends what runs", lambda: desk.windows("kdialog"))
    time.sleep(0.7)
    hands.press(ESCAPE)
    desk.until("and leaves it", lambda: not desk.windows("kdialog") and desk.panes("pane_id") == ["%1"])
    desk.come_back()
    hands.press(CONTROL, KEYS["c"])


def call(desk: Desk) -> None:
    line = r"sleep 1; printf '\033]777;notify;Built;<b>all</b> & well\007'"
    desk.sofya("type", "-t", "%1", "--enter", "--no-wait", "--anyway", line)
    desk.hands.shortcut("t")
    shows = lambda: desk.sofya("ls", "-F", "#{session_attached}").split()  # noqa: E731
    desk.until("a tab", lambda: shows() == ["0", "1"])
    desk.until("the desktop shows what a program says", lambda: "Built|" in desk.said.read_text())
    desk.until("as it is, and not as HTML", lambda: "&lt;b&gt;all&lt;/b&gt; &amp; well" in desk.said.read_text())
    desk.until("and a click leads there", lambda: shows() == ["1", "0"])
    desk.hands.press(CONTROL, KEYS["1"] + 1)  # nothing of ours
    desk.hands.press(ALT, KEYS["2"])
    desk.until("Alt and 2 is the second tab", lambda: shows() == ["0", "1"])


def copy(desk: Desk) -> None:
    pane = desk.panes("pane_id")[-1]
    desk.until("its prompt", lambda: "$" in desk.screen(pane))
    subprocess.run(["wl-copy", "echo from outside"], env=desk.env, check=True)
    desk.hands.shortcut("v")
    desk.until("one line needs no question", lambda: "$ echo from outside" in desk.screen(pane))
    desk.hands.press(ENTER)
    desk.until("and runs", lambda: "\nfrom outside" in desk.screen(pane))
    paste = ["wl-paste", "--no-newline"]
    hangs = desk.run("wl-copy", "--foreground", "from one that hangs")
    asked = [*paste, "--list-types"]
    desk.until("another has the clipboard", lambda: subprocess.run(asked, env=desk.env, check=False).returncode == 0)
    os.kill(hangs.pid, signal.SIGSTOP)
    desk.hands.shortcut("v")
    desk.hands.type("echo goes on\n")
    desk.until("one that hangs doesn't hold the window", lambda: "\ngoes on" in desk.screen(pane))
    os.kill(hangs.pid, signal.SIGCONT)
    subprocess.run(["wl-copy", "echo after that"], env=desk.env, check=True)
    desk.hands.shortcut("v")
    desk.until("and the next paste is of the next one", lambda: "$ echo after that" in desk.screen(pane))
    desk.hands.press(ENTER)
    desk.until("and runs too", lambda: "\nafter that" in desk.screen(pane))
    desk.hands.shortcut("a")
    desk.hands.shortcut("c")
    read = lambda: subprocess.run(paste, env=desk.env, check=False, capture_output=True, text=True).stdout  # noqa: E731
    desk.until("others get what is copied", lambda: "\nfrom outside\n" in read())


def start_again(desk: Desk) -> None:
    """As by the menu, while it runs, and after an update."""
    desk.install()
    tabs = len(desk.panes("pane_id"))
    other = desk.run(str(desk.app))
    desk.until("a second start leaves", lambda: other.poll() == 0)
    desk.until("with one more tab here", lambda: len(desk.panes("pane_id")) > tabs and len(desk.windows()) == 1)
    desk.hands.type("exit\n")
    desk.until("which closes as any other", lambda: len(desk.panes("pane_id")) == tabs)


def send_there(desk: Desk) -> None:
    """A picture in the clipboard goes to the machine of the tab."""
    there = desk.env | {"SOFYA_STATE_DIR": str(desk.home / "box")}

    def screen() -> str:
        command = [PROGRAMS / "sofya-cli", "capture-pane", "-t", "%1"]
        return subprocess.run(command, env=there, check=False, capture_output=True, text=True).stdout

    desk.run(str(PROGRAMS / "sofya"), "--host", "box")
    desk.until("a tab of another machine", lambda: "$" in screen())
    desk.hands.type("cat\n")
    desk.until("hears the keyboard", lambda: "$ cat\n" in screen())
    picture = b"\x89PNG and the rest"
    copy_it = ["wl-copy", "--type", "image/png"]
    subprocess.run(copy_it, env=desk.env, check=True, input=picture)
    desk.hands.shortcut("v")
    came = lambda: [file.read_bytes() for file in (desk.home / "box").glob("files/*/picture.png")]  # noqa: E731
    desk.until("a picture goes there", lambda: came() == [picture])
    desk.until("and its path is typed", lambda: "/picture.png" in screen().replace("\n", ""))
    (desk.home / "picture").write_bytes(picture)
    with (desk.home / "picture").open("rb") as file:
        hangs = subprocess.Popen([*copy_it, "--foreground"], env=desk.env, stdin=file)
    desk.processes.insert(0, hangs)
    time.sleep(0.5)
    os.kill(hangs.pid, signal.SIGSTOP)
    desk.hands.shortcut("v")
    desk.hands.type("\ngoes on\n")
    desk.until("one that doesn't come holds nobody", lambda: "goes on" in screen())
    os.kill(hangs.pid, signal.SIGCONT)
    desk.hands.press(CONTROL, KEYS["c"])
    desk.hands.type("exit\n")
    desk.until("and the tab goes with its shell", lambda: not screen())


def lose_bar(desk: Desk) -> None:
    hands, rows = desk.hands, desk.rows()
    hands.press(ALT, KEYS["1"])
    hands.shortcut("d", ALT)
    desk.until("with no bar the terminal has its room", lambda: desk.rows() > rows)
    time.sleep(0.3)
    window = desk.window()
    corner = window["x"] + window["width"] - 2, window["y"] + window["height"] - 2
    hands.drag(corner, (-150, -100))
    desk.until("a corner of ours pulls it", lambda: desk.window()["width"] < window["width"] - 100)
    window = desk.window()
    hands.drag((window["x"] + window["width"] / 2, window["y"] + 8), (-120, 60))
    desk.until("and the handle moves it", lambda: desk.window()["x"] < window["x"] - 90)
    hands.shortcut("d", ALT)
    desk.until("it takes its bar again", lambda: desk.rows() < rows)
    time.sleep(0.5)  # and then its place, a moment later


def walk(desk: Desk) -> None:
    app = desk.run(str(desk.app))
    desk.until("a window", desk.windows)
    desk.until("with a prompt", lambda: "$" in desk.screen())
    desk.hands.type("echo hello\n")
    desk.until("hears the keyboard", lambda: "\nhello" in desk.screen())
    for step in (shape_window, hide_flood, write_letters, ask_first, call, copy, start_again, send_there, lose_bar):
        step(desk)
    window = desk.window()
    desk.hands.click(window["x"] + window["width"] - CROSS, window["y"] + 20)
    desk.until("the cross closes it", lambda: not desk.windows())
    desk.until("and the app leaves with its last window", lambda: app.poll() == 0)


def show_notices(said: Path) -> None:
    """Stands for the desktop's own: writes down what it's asked to show, and has somebody click on it."""
    import dbus.mainloop.glib  # noqa: PLC0415  # ty: ignore[import-not-found]
    import dbus.service  # noqa: PLC0415  # ty: ignore[import-not-found]
    from gi.repository import GLib  # noqa: PLC0415  # ty: ignore[import-not-found]

    name, path = "org.freedesktop.Notifications", "/org/freedesktop/Notifications"

    class Notices(dbus.service.Object):
        @dbus.service.method(name, in_signature="susssasa{sv}i", out_signature="u")
        def Notify(  # noqa: N802
            self,
            _app: str,
            _before: int,
            _icon: str,
            title: str,
            body: str,
            _ways: list[str],
            _hints: dict[str, object],
            _for: int,
        ) -> int:
            with said.open("a") as file:
                file.write(f"{title}|{body}\n")
            GLib.timeout_add(500, lambda: self.ActionInvoked(7, "default"))
            return 7

        @dbus.service.signal(name, signature="us")
        def ActionInvoked(self, number: int, action: str) -> None:  # noqa: N802
            pass

    bus = dbus.SessionBus(mainloop=dbus.mainloop.glib.DBusGMainLoop())
    kept = Notices(bus, path), dbus.service.BusName(name, bus)
    said.touch()
    GLib.MainLoop().run()
    del kept


def main() -> None:
    if sys.argv[1:2] == ["notices"]:
        return show_notices(Path(sys.argv[2]))
    for scale in (1, 1.5):
        print(f"-- a screen of scale {scale}")
        with tempfile.TemporaryDirectory(prefix="sofya-") as home:
            desk = Desk(Path(home), scale=scale)
            try:
                walk(desk)
            finally:
                for folder in ("state", "box"):
                    desk.env["SOFYA_STATE_DIR"] = str(desk.home / folder)
                    for number in desk.panes("pane_id"):
                        desk.sofya("kill-window", "-t", number)
                desk.close()
    return None


if __name__ == "__main__":
    main()
