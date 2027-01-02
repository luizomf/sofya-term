"""Tests the app on a hidden desktop: KWin with a virtual screen, and something that types, clicks and looks.

`just test-desktop` runs this, on a Linux with KDE's window manager. It stops at the first failure.
"""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import time
from importlib import import_module as system_module  # what the system's Python has, and no checker knows of
from itertools import count
from pathlib import Path
from typing import TYPE_CHECKING, Any

if TYPE_CHECKING:
    from collections.abc import Callable

dbus = system_module("dbus")
dbus_bus = system_module("dbus.bus")
ROOT = Path(__file__).parents[2]
PROGRAMS = ROOT / "target/debug"
APP = "io.github.luizomf.sofya-term"
PATIENCE = 10.0
# How long the app waits for what another program copied: for a list of files, and then for a text or a picture.
GIVES_UP = 3.2
# How long the desktop reads nothing. Half of that was enough for the app to fill its socket.
HANGS = 8.0
FAKE_INPUT = "org_kde_kwin_fake_input"
# Wayland's numbers for objects, and the length of a message's header.
DISPLAY, LIST, OVER, INPUT = 1, 2, 3, 4
HEAD = 8
# The codes of the kernel.
LEFT, MIDDLE = 0x110, 0x112
ESCAPE, TAB, ENTER, CONTROL, SHIFT, ALT, F11, UP, LEFTWARDS, DOWN = 1, 15, 28, 29, 42, 56, 87, 103, 105, 108
KEYS = dict(zip("1234567890-=", range(2, 14), strict=True)) | {" ": 57, "\n": ENTER, ",": 51, ".": 52, "/": 53}
for row, first in (("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)):
    KEYS |= {letter: first + index for index, letter in enumerate(row)}
ABOVE_TAB = 41
# Where these keys are on a Brazilian keyboard.
TILDE, ACUTE, CEDILLA = 40, 26, 39
# KDE's title bar: its height, and the distance of two buttons from its right end.
BAR, CROSS, FULL = 46, 19, 49
# Where the icon that hides the panel is, at the end of its search: from the right end of the window, and from the top
# of what the app draws.
PIN = 31, 30
NOTICES, NOTICES_PATH = "org.freedesktop.Notifications", "/org/freedesktop/Notifications"
# As on many desktops, this bus only starts the program that shows notifications, once somebody sends one. KDE's own
# programs would crash here, one after the other.
BUS = """<busconfig><type>session</type><listen>unix:path={0}/bus</listen><auth>EXTERNAL</auth>
<servicedir>{0}/services</servicedir><policy context="default">
<allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>"""
# Says that somebody records the screen, and takes a while for it.
RECORDING = """#!/bin/sh
sleep 0.8
echo '[{"info": {"state": "running", "props": {"media.class": "Stream/Output/Video"}}}]'
"""
# In place of ssh to another machine: its state is a folder, and the command runs here.
SSH = r"""#!/bin/sh
for line; do :; done
export HOME={0} SOFYA_STATE_DIR={0}/box
case $line in "env PATH="*) exec sh -c "$(echo "$line" | sed 's/^env PATH="[^"]*"/env PATH="$PATH"/')" ;; esac
"""
# Takes the whole screen and the mouse, and prints what it gets until Control C.
WITH_MOUSE = (
    r"(trap : INT; printf '\033[?1049h\033[?1000h\033[?1006h'; cat -v; printf '\033[?1006l\033[?1000l\033[?1049l')"
)
# The same for a machine without Sofya, which gets the one of the test.
BARE = """#!/bin/sh
for line; do :; done
export HOME={0}/bare PATH=/usr/bin:/bin SOFYA_STATE_DIR={0}/bare/state
exec sh -c "$line"
"""
# The first is Brazilian. The second has the quotes on a dead key, which is where the first has its tilde, and its key
# above Tab is an accent, which waits for a letter.
LAYOUT = "[Layout]\nLayoutList=br,us\nVariantList=,intl\nUse=true\n"


def text(value: str) -> bytes:
    raw = value.encode() + b"\0"
    return struct.pack("<I", len(raw)) + raw + b"\0" * (-len(raw) % 4)


class Hands:
    """Types and clicks, with the few messages of Wayland that this takes."""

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

    def button(self, *, down: bool, code: int = LEFT) -> None:
        self.send(INPUT, 2, struct.pack("<II", code, down))
        time.sleep(0.03)

    def click(self, x: float, y: float, code: int = LEFT) -> None:
        self.move(x, y)
        self.button(down=True, code=code)
        self.button(down=False, code=code)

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

    def hold(self, code: int, *, down: bool) -> None:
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
        for file, place in (("desktop", "applications"), ("svg", "icons/hicolor/scalable/apps")):
            (home / "data" / place).mkdir(parents=True)
            shutil.copy(ROOT / f"tools/linux/sofya.{file}", home / f"data/{place}/{APP}.{file}")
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
            "XDG_DATA_HOME": str(home / "data"),
            "XDG_RUNTIME_DIR": str(home),
        }
        for folder in ("bin", "box"):
            (home / folder).mkdir(mode=0o700)
        (home / "bin/ssh").write_text(SSH.format(home))
        (home / "bin/ssh").chmod(0o700)
        for name, program in (("sofya", "sofya-cli"), ("sofya-server", "sofya-server")):
            (home / "bin" / name).symlink_to(PROGRAMS / program)
        self.env["SOFYA_KITS"] = str(self.pack())
        self.app = home / "installed/sofya"
        self.install()
        self.env["PATH"] = f"{home}/bin:{self.env['PATH']}"
        address = f"unix:path={home}/bus"
        (home / "bus.xml").write_text(BUS.format(home))
        self.said, self.word, self.told = home / "said", home / "word", home / "told"
        self.said.touch()
        (home / "services").mkdir()
        shows = f"{sys.executable} {__file__} notices {self.said} {self.word} {self.told}"
        (home / f"services/{NOTICES}.service").write_text(f"[D-BUS Service]\nName={NOTICES}\nExec={shows}\n")
        self.run("dbus-daemon", "--nofork", f"--config-file={home}/bus.xml")
        self.env["DBUS_SESSION_BUS_ADDRESS"] = address
        self.until("a bus", (home / "bus").exists)
        size = ("--width", str(int(1600 * scale)), "--height", str(int(1000 * scale)))
        self.kwin = self.run("kwin_wayland", "--virtual", "--no-lockscreen", *size, "--socket", "desk")
        self.until("a desktop", (home / "desk").exists)
        self.env |= {"WAYLAND_DISPLAY": "desk", "XDG_SESSION_TYPE": "wayland"}
        self.bus = dbus_bus.BusConnection(address)
        self.until("KWin on the bus", lambda: self.bus.name_has_owner("org.kde.KWin"))
        self.hands = Hands(home / "desk")
        if scale != 1:
            subprocess.run(["kscreen-doctor", f"output.1.scale.{scale}"], env=self.env, check=True, capture_output=True)

    def pack(self) -> Path:
        """What the app installs on a machine without Sofya, as made by `tools/kits.sh`."""
        kits = self.home / "kits"
        kits.mkdir()
        for name, program in (("sofya", "sofya-cli"), ("sofya-server", "sofya-server")):
            (kits / name).write_text(f'#!/bin/sh\nexec {PROGRAMS / program} "$@"\n')
            (kits / name).chmod(0o755)
        kit = kits / f"{os.uname().machine}.tar.gz"
        subprocess.run(["tar", "-czf", kit, "-C", kits, "sofya", "sofya-server"], check=True)
        (kits / "about").write_text(f"100\n{os.uname().machine} {hashlib.sha256(kit.read_bytes()).hexdigest()}\n")
        return kits

    def install(self) -> None:
        """Installs the app, or replaces it as an update does: what runs goes on without its file."""
        self.app.parent.mkdir(exist_ok=True)
        for name in ("sofya", "sofya-server"):
            shutil.copy2(PROGRAMS / name, self.app.parent / "new")
            (self.app.parent / "new").replace(self.app.parent / name)

    def run(self, *command: str, **more: str) -> subprocess.Popen[bytes]:
        with (self.home / "log").open("ab") as log:
            process = subprocess.Popen(command, env=self.env | more, cwd=self.home, stdout=log, stderr=log)
        self.processes.insert(0, process)
        return process

    def start(self) -> subprocess.Popen[bytes]:
        self.running = self.run(str(self.app))
        self.until("a window", self.windows)
        return self.running

    def close(self) -> None:
        for process in self.processes:
            process.terminate()
            process.send_signal(signal.SIGCONT)  # one that was made to hang hears nothing until then
        for process in self.processes:
            process.wait()

    def until(self, what: str, done: Callable[[], object], patience: float = PATIENCE) -> None:
        end = time.monotonic() + patience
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

    def icon(self) -> str:
        found = self.ask("/WindowsRunner", "org.kde.krunner1").Match("")
        return next(str(match[2]) for match in found if match[1] == "Sofya" or APP in str(match))

    def window(self) -> dict[str, Any]:
        return self.windows()[0]

    def script(self, line: str) -> None:
        file = self.home / f"{time.monotonic_ns()}.js"
        file.write_text(line)
        scripts = self.ask("/Scripting", "org.kde.kwin.Scripting")
        scripts.loadScript(str(file))
        scripts.start()

    def scheme(self) -> str:
        """The file with the colors of the title bar."""
        window = "workspace.windowList().find(w => `${w.resourceClass}`.includes('sofya'))"
        self.script(f"callDBus('{NOTICES}', '{NOTICES_PATH}', '{NOTICES}', 'Tell', `${{{window}.colorScheme}}`)")
        time.sleep(0.1)
        return self.told.read_text() if self.told.exists() else ""

    def set_layout(self, number: int) -> None:
        layouts = dbus.Interface(self.bus.get_object("org.kde.keyboard", "/Layouts"), "org.kde.KeyboardLayouts")
        layouts.setLayout(dbus.UInt32(number))
        self.until(f"layout {number}", lambda: layouts.getLayout() == number)

    def come_back(self) -> None:
        """Gives the keyboard back to the app, after a box had it."""
        self.script("workspace.activeWindow = workspace.windowList().find(w => `${w.resourceClass}`.includes('sofya'))")
        time.sleep(0.3)

    def sofya(self, *words: str) -> str:
        command = [PROGRAMS / "sofya-cli", *words]
        return subprocess.run(command, env=self.env, check=True, capture_output=True, text=True).stdout

    def panes(self, what: str) -> list[str]:
        return self.sofya("list-panes", "-a", "-F", f"#{{{what}}}").split()

    def screen(self, pane: str = "%1") -> str:
        return self.sofya("capture-pane", "-t", pane)

    def leave(self) -> None:
        """Goes to the other program, which gets a token there that lets a window come to the front."""
        self.word.unlink(missing_ok=True)
        self.hands.click(50, 150)
        self.until("the user is elsewhere", lambda: self.word.exists() and self.word.read_text())

    def middle(self) -> tuple[float, float]:
        window = self.window()
        return window["x"] + window["width"] / 2, window["y"] + window["height"] / 2

    def read(self, *more: str) -> str:
        """What the clipboard has, or what was selected last."""
        paste = ["wl-paste", "--no-newline", *more]
        return subprocess.run(paste, env=self.env, check=False, capture_output=True, text=True).stdout

    def size(self) -> list[int]:
        """What the program in the first window knows of its size: rows, and then columns."""
        asked = ["stty", "-F", f"/proc/{self.panes('pane_pid')[0]}/fd/0", "size"]
        return [int(side) for side in subprocess.run(asked, check=True, capture_output=True, text=True).stdout.split()]

    def rows(self) -> int:
        return self.size()[0]

    def pin(self, bar: int, where: str) -> None:
        """The key shows the panel beside the terminal, and a click on the icon at the end of its search hides it.

        The desktop's title bar takes no button from an app, so the panel has the icon under that bar too.
        """
        window, wide = self.window(), self.size()[1]
        self.hands.press(CONTROL, SHIFT, ALT, KEYS["s"])
        self.until(f"{where}, the key shows the panel beside the terminal", lambda: self.size()[1] < wide - 20)
        self.hands.click(window["x"] + window["width"] - PIN[0], window["y"] + bar + PIN[1])
        self.until("and a click on its icon hides it", lambda: self.size()[1] == wide)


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


def split_it(desk: Desk) -> None:
    """Shells side by side, by the keys and with a real keyboard."""
    hands, rows, before = desk.hands, desk.rows(), desk.panes("pane_id")
    hands.press(ALT, KEYS["1"])

    def split(what: str, *more: int) -> str:
        known = desk.panes("pane_id")
        new = lambda: [pane for pane in desk.panes("pane_id") if pane not in known]  # noqa: E731
        hands.shortcut("d", *more)
        desk.until(what, new)
        pane = new()[0]
        desk.until("with a prompt", lambda: "$" in desk.screen(pane))
        return pane

    right = split("another shell at its right")
    hands.type("echo right\n")
    desk.until("has the keyboard", lambda: "\nright" in desk.screen(right))
    hands.press(CONTROL, ALT, LEFTWARDS)
    time.sleep(0.3)
    below = split("and one below the first", ALT)
    desk.until("takes half of its rows", lambda: desk.rows() < rows / 2)
    hands.press(CONTROL, ALT, UP)
    time.sleep(0.3)
    hands.type("echo first\n")
    desk.until("an arrow goes back", lambda: "\nfirst" in desk.screen(before[0]))
    for pane in (right, below):
        desk.sofya("kill-pane", "-t", pane)
    desk.until("it's alone again", lambda: desk.panes("pane_id") == before and desk.rows() == rows)


def hide_flood(desk: Desk) -> None:
    """The desktop doesn't paint a window that nobody sees, and the others don't wait for that."""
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


def stall(desk: Desk) -> None:
    """The window survives a desktop that reads nothing for some seconds, as on a machine that swaps."""
    # It never ends, and sets a new title for the window each time.
    (desk.home / "flood").write_text("while :; do n=$((n + 1)); printf '\\033]2;%s\\007flood %s\\n' $n $n; done\n")
    desk.hands.type("sh flood\n")
    desk.until("prints without end again", lambda: desk.screen().startswith("flood"))
    desk.kwin.send_signal(signal.SIGSTOP)
    time.sleep(HANGS)
    desk.kwin.send_signal(signal.SIGCONT)
    desk.until("the app is there after its desktop hung", lambda: desk.running.poll() is None and desk.windows())
    desk.hands.press(CONTROL, KEYS["c"])
    desk.until("and hears Control C too", lambda: desk.screen().rstrip().endswith("$"))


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


def compose_key(desk: Desk) -> None:
    """A quote that only comes with a space is a key after Control B too."""
    hands, quotes, before = desk.hands, TILDE, desk.panes("pane_id")
    layouts = dbus.Interface(desk.bus.get_object("org.kde.keyboard", "/Layouts"), "org.kde.KeyboardLayouts")
    layouts.setLayout(1)
    desk.until("another keyboard", lambda: layouts.getLayout() == 1)
    hands.press(CONTROL, KEYS["b"])
    hands.press(quotes)
    hands.press(KEYS[" "])
    hands.type("composed\n")
    desk.until("a quote that means nothing is not typed", lambda: "\ncomposed\ncomposed" in desk.screen())
    hands.press(CONTROL, KEYS["b"])
    hands.press(SHIFT, quotes)
    hands.press(KEYS[" "])
    desk.until("and two of them split", lambda: len(desk.panes("pane_id")) == len(before) + 1)
    new = next(pane for pane in desk.panes("pane_id") if pane not in before)
    desk.sofya("kill-pane", "-t", new)
    desk.until("it's alone again", lambda: desk.panes("pane_id") == before)
    layouts.setLayout(0)
    desk.until("the first keyboard", lambda: layouts.getLayout() == 0)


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
    if desk.bus.name_has_owner(NOTICES):  # a box may have had it start
        buses = dbus.Interface(desk.bus.get_object("org.freedesktop.DBus", "/"), "org.freedesktop.DBus")
        os.kill(buses.GetConnectionUnixProcessID(NOTICES), signal.SIGTERM)
    desk.until("nobody shows notifications yet", lambda: not desk.bus.name_has_owner(NOTICES))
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


def number_icon(desk: Desk) -> None:
    log = desk.home / "log"
    before = len(log.read_text())
    said = lambda: log.read_text()[before:]  # noqa: E731
    desk.run("dbus-monitor", "--session", "interface='com.canonical.Unity.LauncherEntry'")
    desk.until("somebody listens, as a dock does", lambda: "NameLost" in said())
    desk.hands.shortcut("u", ALT)
    desk.hands.press(ALT, KEYS["1"])
    desk.until("a window marked as not seen counts on the icon", lambda: "int64 1" in said())
    desk.until("which is that of the app", lambda: f"application://{APP}.desktop" in said())
    desk.hands.press(ALT, KEYS["2"])
    desk.until("until its user is there", lambda: "int64 0" in said())


def record(desk: Desk) -> None:
    """While the screen is recorded no notification shows, and no window waits to find out whether it is."""
    pane, recorder = desk.panes("pane_id")[-1], desk.home / "bin/pw-dump"
    recorder.write_text(RECORDING)
    recorder.chmod(0o700)
    desk.sofya("type", "-t", "%1", "--enter", "--no-wait", "--anyway", r"printf '\033]9;Private\007'")
    time.sleep(1)
    desk.hands.type("echo meanwhile\n")
    desk.until("what is typed doesn't wait", lambda: "\nmeanwhile" in desk.screen(pane), 1)
    time.sleep(1)
    desk.until("nothing shows in a recording", lambda: "Private" not in desk.said.read_text())
    recorder.unlink()
    desk.until("and it does once that is over", lambda: "Private" in desk.said.read_text())
    desk.until("where a click leads", lambda: desk.sofya("ls", "-F", "#{session_attached}").split() == ["1", "0"])
    desk.hands.press(ALT, KEYS["2"])


def dress(desk: Desk) -> None:
    """The title bar has the colors of the theme, also of another one, and keeps them."""
    settings = desk.home / "config/sofya"
    desk.until("the title bar has our colors", lambda: desk.scheme().startswith(f"{desk.home}/state/bar/"))
    before = desk.scheme()
    theme = json.loads((ROOT / "docs/settings.md").read_text().split("```json")[2].split("```")[0])
    theme["colors"]["background"] = "#123456"
    settings.mkdir()
    (settings / "theme.json").write_text(json.dumps(theme))
    (settings / "settings.json").write_text('{"theme": "theme.json"}')
    for what in ("those of another theme once the settings are read again", "and they stay when nothing changed"):
        desk.hands.press(CONTROL, SHIFT, KEYS[","])
        time.sleep(0.5)
        desk.until(what, lambda: "/bar/123456-" in desk.scheme())
    (settings / "settings.json").unlink()
    desk.hands.press(CONTROL, SHIFT, KEYS[","])
    desk.until("and those of before", lambda: desk.scheme() == before)


def copy(desk: Desk) -> None:
    pane = desk.panes("pane_id")[-1]
    desk.until("its prompt", lambda: "$" in desk.screen(pane))
    subprocess.run(["wl-copy", "echo from outside"], env=desk.env, check=True)
    desk.hands.shortcut("v")
    desk.until("one line needs no question", lambda: "$ echo from outside" in desk.screen(pane))
    desk.hands.press(ENTER)
    desk.until("and runs", lambda: "\nfrom outside" in desk.screen(pane))
    hangs = desk.run("wl-copy", "--foreground", "from one that hangs")
    desk.until("another has the clipboard", lambda: desk.read() == "from one that hangs")
    os.kill(hangs.pid, signal.SIGSTOP)
    desk.hands.shortcut("v")
    desk.hands.type("echo goes on\n")
    desk.until("one that hangs doesn't hold the window", lambda: "\ngoes on" in desk.screen(pane), 0.7)
    time.sleep(GIVES_UP)
    os.kill(hangs.pid, signal.SIGCONT)
    subprocess.run(["wl-copy", "echo after that"], env=desk.env, check=True)
    desk.hands.shortcut("v")
    desk.until("and the next paste is of the next one", lambda: "$ echo after that" in desk.screen(pane))
    desk.hands.press(ENTER)
    desk.until("and runs too", lambda: "\nafter that" in desk.screen(pane))
    desk.hands.shortcut("a")
    desk.hands.shortcut("c")
    desk.until("others get what is copied", lambda: "\nfrom outside\n" in desk.read())


def select(desk: Desk) -> None:
    """The middle button pastes what the mouse has selected, here and in other programs."""
    hands, pane, at = desk.hands, desk.panes("pane_id")[-1], desk.middle()
    subprocess.run(["wl-copy", "from the clipboard"], env=desk.env, check=True)
    subprocess.run(["wl-copy", "--primary", "echo from the mouse"], env=desk.env, check=True)
    hands.click(*at, MIDDLE)
    desk.until(
        "the middle button pastes what was selected elsewhere", lambda: "$ echo from the mouse" in desk.screen(pane)
    )
    hands.press(ENTER)
    desk.until("once", lambda: desk.screen(pane).count("from the mouse") == 2)  # noqa: PLR2004, as it's typed and as it's printed
    window = desk.window()
    top = window["x"] + 12, window["y"] + BAR + 50  # there are two tabs, in a row of their own
    hands.drag(top, (100, 0))
    said = lambda: desk.read("--primary")  # noqa: E731
    desk.until("others get what is selected here", lambda: said() and f"\n{said()}" in f"\n{desk.screen(pane)}")
    whole = said()
    hands.press(SHIFT, LEFTWARDS)
    desk.until("and after a key makes it shorter", lambda: said() and whole.startswith(said()) and said() != whole)
    desk.until("and the clipboard stays as it was", lambda: desk.read() == "from the clipboard")
    hangs = desk.run("wl-copy", "--primary", "--foreground", "from one that hangs")
    desk.until("another has something selected", lambda: said() == "from one that hangs")
    os.kill(hangs.pid, signal.SIGSTOP)
    hands.click(*at, MIDDLE)
    hands.type("echo no wait\n")
    desk.until("a click doesn't wait for one that hangs", lambda: "\nno wait" in desk.screen(pane), 0.7)
    time.sleep(GIVES_UP)
    os.kill(hangs.pid, signal.SIGCONT)
    subprocess.run(["wl-copy", "--primary", "pasted"], env=desk.env, check=True)
    desk.sofya("type", "-t", pane, "--enter", "--no-wait", WITH_MOUSE)
    desk.until("a program that has the mouse", lambda: "$" not in desk.screen(pane))
    hands.click(*at, MIDDLE)
    desk.until("gets the button", lambda: "^[[<1;" in desk.screen(pane))
    hands.send(INPUT, 10, struct.pack("<II", SHIFT, 1))
    hands.click(*at, MIDDLE)
    hands.send(INPUT, 10, struct.pack("<II", SHIFT, 0))
    desk.until("and what was selected only with Shift", lambda: desk.screen(pane).count("pasted") == 1)
    hands.press(CONTROL, KEYS["c"])
    desk.until("and is over", lambda: "$" in desk.screen(pane))


def drag_in(desk: Desk) -> None:
    hands, pane = desk.hands, desk.panes("pane_id")[-1]
    files = [desk.home / name for name in ("a file.txt", "another")]
    for file in files:
        file.write_text("")
    done = desk.home / "dragged"
    desk.run(sys.executable, __file__, "other", str(desk.word), str(done), *map(str, files))
    desk.until("another program", lambda: desk.windows("another.program"))
    desk.script(
        "workspace.windowList().filter(w => `${w.resourceClass}`.includes('another.program'))"
        ".forEach(w => { w.frameGeometry = {x: 0, y: 0, width: 300, height: 200}; workspace.raiseWindow(w) })"
    )
    desk.until("in a corner", lambda: desk.windows("another.program")[0]["x"] == 0)
    to = desk.middle()
    for name, at, typed in (
        ("files are typed as their paths", (50, 150), f"$ {desk.home}/a\\ file.txt {desk.home}/another"),
        ("a text as it is", (150, 150), "$ echo dragged"),
        ("also one that says that it's a file", (250, 150), f"$ {files[1].as_uri()}"),
    ):
        done.unlink(missing_ok=True)
        hands.drag(at, (to[0] - at[0], to[1] - at[1]))
        # A line that goes on in the next one may lose the space where it was cut.
        desk.until(name, lambda typed=typed: typed.replace(" ", "") in "".join(desk.screen(pane).split()))
        desk.until("and the other program hears that they came", done.exists)
        desk.come_back()
        hands.press(CONTROL, KEYS["c"])
    for number in range(1, 6):
        desk.leave()
        subprocess.run(["wl-copy", "--primary", f"round {number}"], env=desk.env, check=True)
        hands.click(*to, MIDDLE)
        desk.until("the click that brings the window pastes too", lambda n=number: f"$ round {n}" in desk.screen(pane))
        hands.press(CONTROL, KEYS["c"])


def come_forward(desk: Desk) -> None:
    """A window comes to the front, with the keyboard, when its user is elsewhere and wants it."""
    hands, pane = desk.hands, desk.panes("pane_id")[-1]
    desk.leave()
    desk.sofya("type", "-t", pane, "--enter", "--no-wait", r"sleep 1; printf '\007'")
    hide = "workspace.windowList().filter(w => w.demandsAttention).forEach(w => { w.minimized = true })"
    desk.until("one that rings asks for attention", lambda: desk.script(hide) or desk.window()["minimized"])
    line = r"sleep 1; printf '\033]9;Done\007'"
    desk.sofya("type", "-t", pane, "--enter", "--no-wait", line)
    desk.until("what a program says is shown", lambda: "Done" in desk.said.read_text())
    desk.until("a click on it brings the window back", lambda: not desk.window()["minimized"])
    time.sleep(0.3)
    hands.type("echo in front\n")
    desk.until("with the keyboard", lambda: "\nin front" in desk.screen(pane))
    hands.shortcut("n")
    desk.until("another window", lambda: len(desk.windows()) > 1)
    other = desk.panes("pane_id")[-1]
    desk.until("and its prompt", lambda: "$" in desk.screen(other))
    hands.type("sofya attach -t ")
    hands.press(SHIFT, KEYS["5"])
    hands.type(f"{pane[1:]}\n")
    desk.until("one that asks for what the first shows", lambda: "attach" in desk.screen(other))
    time.sleep(0.5)
    hands.type("echo back here\n")
    desk.until("gives it the keyboard", lambda: "\nback here" in desk.screen(pane))
    desk.sofya("kill-window", "-t", other)
    desk.until("and goes", lambda: len(desk.windows()) == 1)


def go_back(desk: Desk) -> None:
    """Control and the key above Tab, by what KWin says when Control goes up, or the keyboard goes elsewhere."""
    hands, words = desk.hands, count()

    def until_in(pane: str, what: str) -> None:
        hands.type(f"echo word{(word := next(words))}\n")
        desk.until(what, lambda: f"\nword{word}" in desk.screen(pane))

    first = desk.panes("pane_id")[-1]
    hands.shortcut("t")
    desk.until("another tab", lambda: desk.panes("pane_id")[-1] != first)
    second = desk.panes("pane_id")[-1]
    desk.until("with its prompt", lambda: "$" in desk.screen(second))
    until_in(second, "and the keyboard")
    for pane in (first, second):
        hands.press(CONTROL, ABOVE_TAB)
        until_in(pane, "a tap goes back, and the next key is for that window")
    for pane in (first, second):
        desk.set_layout(1)
        hands.press(CONTROL, ABOVE_TAB)
        until_in(pane, "with a layout where it's an accent, the next letter has none")
        desk.set_layout(0)
    hands.hold(CONTROL, down=True)
    hands.press(ABOVE_TAB)
    time.sleep(0.5)
    hands.hold(CONTROL, down=False)
    until_in(first, "so does a Control that stays down for a while, once it's up")
    hands.hold(CONTROL, down=True)
    hands.press(ABOVE_TAB)
    hands.press(SHIFT, ABOVE_TAB)
    time.sleep(0.5)
    hands.hold(CONTROL, down=False)
    until_in(first, "Shift goes back up, to where they were")
    hands.hold(CONTROL, down=True)
    hands.press(ABOVE_TAB)
    time.sleep(0.5)
    desk.leave()
    hands.hold(CONTROL, down=False)
    desk.come_back()
    until_in(first, "whoever goes to another app in the middle is where they were")
    hands.press(CONTROL, ABOVE_TAB)
    until_in(second, "and the key goes back as before")
    desk.sofya("kill-window", "-t", second)
    desk.until("the other tab goes", lambda: desk.panes("pane_id")[-1] == first)


def open_link(desk: Desk) -> None:
    """The program that opens an address comes to the front, with the token of the desktop."""
    hands, pane, opened = desk.hands, desk.panes("pane_id")[-1], desk.home / "opened"
    (desk.home / "bin/xdg-open").write_text(f'#!/bin/sh\necho "$1 $XDG_ACTIVATION_TOKEN." > {opened}\n')
    (desk.home / "bin/xdg-open").chmod(0o700)
    hands.shortcut("k")
    desk.sofya("type", "-t", pane, "--enter", "--no-wait", "--anyway", "echo; echo http://a.b/c")
    desk.until("an address", lambda: "\nhttp://a.b/c" in desk.screen(pane))
    top = desk.screen(pane).split("\n").index("http://a.b/c")
    window = desk.window()
    at = window["x"] + 30, window["y"] + BAR + 50 + 18 * top  # as in `select`
    hands.send(INPUT, 10, struct.pack("<II", CONTROL, 1))
    hands.move(*at)
    time.sleep(0.3)
    hands.click(at[0] + 2, at[1])
    hands.send(INPUT, 10, struct.pack("<II", CONTROL, 0))
    desk.until("opens with a click", lambda: opened.exists() and opened.read_text().startswith("http://a.b/c "))
    desk.until("in front", lambda: opened.read_text().strip() != "http://a.b/c .")
    hands.press(CONTROL, KEYS[","])
    desk.until("a key opens the page about the settings", lambda: "/docs/settings.md " in opened.read_text())
    before = desk.screen(pane)
    for down in (1, 0):
        for code in (CONTROL, KEYS[","]):
            hands.send(INPUT, 10, struct.pack("<II", code, down))
        time.sleep(1)
    desk.until("and types nothing when it's held", lambda: desk.screen(pane) == before)
    file = desk.home / "config/sofya/settings.json"
    file.parent.mkdir(parents=True, exist_ok=True)
    file.write_text("{}")
    hands.press(CONTROL, KEYS[","])
    desk.until("and then their file", lambda: opened.read_text().startswith(f"{file} "))
    desk.until("in front too", lambda: opened.read_text().strip() != f"{file} .")
    (desk.home / "bin/xdg-open").write_text("#!/bin/sh\nexit 3\n")
    hands.press(CONTROL, KEYS[","])
    desk.until("or says where it is", lambda: f"No program opened {file}" in desk.said.read_text())
    file.unlink()


def start_again(desk: Desk) -> None:
    """The app is opened again as by the menu: while it runs, and after an update."""
    desk.install()
    tabs = len(desk.panes("pane_id"))
    desk.leave()
    other = desk.run(str(desk.app), XDG_ACTIVATION_TOKEN=desk.word.read_text(), DESKTOP_STARTUP_ID="another")
    desk.until("a second start leaves", lambda: other.poll() == 0)
    desk.until("with one more tab here", lambda: len(desk.panes("pane_id")) > tabs and len(desk.windows()) == 1)
    pane = desk.panes("pane_id")[-1]
    desk.until("which has a prompt", lambda: "$" in desk.screen(pane))
    desk.hands.type("env\n")
    env = lambda: desk.sofya("capture-pane", "-t", pane, "-S", "-")  # noqa: E731
    desk.until("and the keyboard", lambda: "\nHOME=" in env() and env().rstrip().endswith("$"))
    desk.until("and nothing of how it was started", lambda: "XDG_ACT" not in env() and "STARTUP" not in env())
    desk.hands.type("exit\n")
    desk.until("it closes as any other", lambda: len(desk.panes("pane_id")) == tabs)


def send_there(desk: Desk) -> None:
    """A picture or a file in the clipboard goes to the machine of the tab, and nothing that only says that it's one."""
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
    secret = desk.home / "a secret"
    secret.write_text("of here")
    subprocess.run(["wl-copy", secret.as_uri()], env=desk.env, check=True)
    desk.hands.shortcut("v")
    desk.until("a text that says that it's a file is a text", lambda: secret.as_uri() in screen().replace("\n", ""))
    time.sleep(0.5)
    sent = lambda: [file.read_text() for file in (desk.home / "box").glob("files/*/a secret")]  # noqa: E731
    desk.until("and the file stays here", lambda: not sent())
    subprocess.run(["wl-copy", "--type", "text/uri-list", f"{secret.as_uri()}\r\n"], env=desk.env, check=True)
    desk.hands.shortcut("v")
    desk.until("one that was copied as a file goes", lambda: sent() == ["of here"])
    (desk.home / "picture").write_bytes(picture)
    with (desk.home / "picture").open("rb") as file:
        hangs = subprocess.Popen([*copy_it, "--foreground"], env=desk.env, stdin=file)
    desk.processes.insert(0, hangs)
    time.sleep(0.5)
    os.kill(hangs.pid, signal.SIGSTOP)
    desk.hands.shortcut("v")
    desk.hands.type("\ngoes on\n")
    desk.until("one that doesn't come holds nobody", lambda: "goes on" in screen())
    time.sleep(GIVES_UP)
    os.kill(hangs.pid, signal.SIGCONT)
    desk.hands.press(CONTROL, KEYS["c"])
    desk.hands.type("exit\n")
    desk.until("and the tab goes with its shell", lambda: not screen())


def put_there(desk: Desk) -> None:
    """A machine without Sofya gets it once its user types a word, which no line for a shell would be."""
    bare = desk.home / "bare"
    bare.mkdir()
    ssh = desk.home / "bin/ssh"
    before = ssh.read_text()
    ssh.write_text(BARE.format(desk.home))
    word = [KEYS[letter] for letter in "install"]
    noes = [[KEYS[key] for key in f"{line}\n"] for line in ("", "ps", "yes", "sofya", "install sofya")]
    noes += [ESCAPE], [TAB, ENTER], [DOWN, ENTER], [*word, ESCAPE]
    for keys, answer in (*((one, "no") for one in noes), ([*word, ENTER], "yes")):
        asks = desk.run(str(PROGRAMS / "sofya"), "--host", "bare")
        desk.until("it asks before it puts anything there", lambda: desk.windows("kdialog"))
        time.sleep(0.7)
        for key in keys:
            desk.hands.press(key)
        desk.until(f"a key says {answer}", lambda asks=asks: asks.poll() is not None)
        if (asks.returncode == 0) != (answer == "yes") or any(bare.iterdir()) != (answer == "yes"):
            sys.exit(f"{keys}: it said {asks.returncode}, and there is {[*bare.rglob('*')]}")
        desk.come_back()
    there = desk.env | {"SOFYA_STATE_DIR": str(bare / "state")}
    ls = [bare / ".local/bin/sofya", "list-panes", "-a", "-F", "#{pane_id}"]
    desk.until("and it's there", lambda: subprocess.run(ls, env=there, check=False, capture_output=True).stdout)
    desk.hands.type("exit\n")
    desk.until(
        "the tab goes with its shell",
        lambda: not subprocess.run(ls, env=there, check=False, capture_output=True).stdout,
    )
    ssh.write_text(before)


def lose_bar(desk: Desk) -> None:
    hands, rows = desk.hands, desk.rows()
    hands.press(ALT, KEYS["1"])
    desk.pin(BAR, "under the bar of KDE")
    hands.press(CONTROL, SHIFT, F11)
    desk.until("with no bar the terminal has its room", lambda: desk.rows() > rows)
    time.sleep(0.3)
    desk.pin(0, "with no bar")
    window = desk.window()
    corner = window["x"] + window["width"] - 2, window["y"] + window["height"] - 2
    hands.drag(corner, (-150, -100))
    desk.until("a corner of ours pulls it", lambda: desk.window()["width"] < window["width"] - 100)
    window = desk.window()
    hands.drag((window["x"] + window["width"] / 2, window["y"] + 8), (-120, 60))
    desk.until("and the handle moves it", lambda: desk.window()["x"] < window["x"] - 90)
    hands.press(CONTROL, SHIFT, F11)
    desk.until("it takes its bar again", lambda: desk.rows() < rows)
    time.sleep(0.5)  # and then its place, a moment later


def quit_and_return(desk: Desk) -> None:
    """What was open comes back, after the app quits by its key and after a logout."""
    app, hands = desk.running, desk.hands
    tabs = lambda: desk.sofya("ls", "-F", "#{session_name} #{session_attached}")  # noqa: E731
    before = tabs()
    hands.type("cat\n")
    desk.until("something runs", lambda: "$ cat" in desk.screen(desk.panes("pane_id")[0]))
    for key, answer in ((ESCAPE, "stays"), (ENTER, "leaves")):
        hands.shortcut("q")
        desk.until("it asks before it quits", lambda: desk.windows("kdialog"))
        time.sleep(0.7)
        hands.press(key)
        desk.until("the question goes", lambda: not desk.windows("kdialog"))
        desk.until(f"and the app {answer}", lambda key=key: (app.poll() is None) == (key == ESCAPE))
        desk.come_back()
    app = desk.start()
    desk.until("each tab is where it was", lambda: tabs() == before)
    desk.until("with what runs there", lambda: "$ cat" in desk.screen(desk.panes("pane_id")[0]))
    rows = desk.rows()
    hands.press(CONTROL, SHIFT, F11)
    desk.until("it has no bar", lambda: desk.rows() > rows)
    # The part of KDE that knows of a logout. It can't reach anything outside of here.
    ends = desk.run("ksmserver", DBUS_SYSTEM_BUS_ADDRESS="unix:path=/no/such/bus")
    desk.until("a desktop with a session", lambda: desk.bus.name_has_owner("org.kde.ksmserver"))
    session = desk.bus.get_object("org.kde.ksmserver", "/KSMServer")
    desk.until("that ends", dbus.Interface(session, "org.kde.KSMServerInterface").closeSession)
    desk.ask("/Session", "org.kde.KWin.Session").closeWaylandWindows()
    desk.until("closes the window", lambda: app.poll() == 0)
    ends.terminate()
    desk.until("and is gone", lambda: not desk.bus.name_has_owner("org.kde.ksmserver"))
    desk.start()
    desk.until("and it's back the next time", lambda: tabs() == before)
    app, first = desk.running, desk.panes("pane_id")[0]
    desk.until("and what ran goes on", lambda: "$ cat" in desk.screen(first))
    desk.until("still with no bar", lambda: desk.rows() > rows)
    hands.press(CONTROL, SHIFT, F11)
    desk.until("until it's asked for", lambda: desk.rows() == rows)
    hands.shortcut("q")
    desk.until("it asks once more", lambda: desk.windows("kdialog"))
    time.sleep(0.7)
    hands.press(TAB)
    hands.press(ENTER)
    desk.until("and leaves with what ran", lambda: app.poll() == 0)
    desk.until("and with every shell", lambda: set(desk.panes("window_asleep")) == {"1"})
    desk.start()
    desk.until("each tab is where it was", lambda: tabs() == before)
    desk.until("with a new shell", lambda: desk.screen(first).strip() == "$")


def walk(desk: Desk) -> None:
    desk.start()
    desk.until("with the icon of the app", lambda: desk.icon() == APP)
    desk.until("with a prompt", lambda: "$" in desk.screen())
    desk.hands.type("echo hello\n")
    desk.until("hears the keyboard", lambda: "\nhello" in desk.screen())
    for step in (
        shape_window,
        hide_flood,
        stall,
        write_letters,
        compose_key,
        ask_first,
        call,
        number_icon,
        record,
        dress,
        copy,
        select,
        drag_in,
        come_forward,
        go_back,
        open_link,
        start_again,
        send_there,
        put_there,
        split_it,
        lose_bar,
        quit_and_return,
    ):
        step(desk)
    window = desk.window()
    desk.hands.click(window["x"] + window["width"] - CROSS, window["y"] + 20)
    desk.until("the cross closes it", lambda: not desk.windows())
    desk.until("and the app leaves with its last window", lambda: desk.running.poll() == 0)


def show_notices(said: Path, word: Path, told: Path) -> None:
    """In place of the desktop's notifications: writes down what it gets, and acts as if somebody clicked on it."""
    loop, service, glib = (system_module(name) for name in ("dbus.mainloop.glib", "dbus.service", "gi.repository.GLib"))
    name, path = NOTICES, NOTICES_PATH
    numbers = count(7)

    class Notices(service.Object):
        @service.method(name, in_signature="susssasa{sv}i", out_signature="u")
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
            number = next(numbers)
            glib.timeout_add(500, self.click, number)
            return number

        @service.method(name, in_signature="s")
        def Tell(self, what: str) -> None:  # noqa: N802
            told.write_text(what)

        def click(self, number: int) -> None:
            if word.exists():
                self.ActivationToken(number, word.read_text())
            self.ActionInvoked(number, "default")

        @service.signal(name, signature="us")
        def ActivationToken(self, number: int, word: str) -> None:  # noqa: N802
            pass

        @service.signal(name, signature="us")
        def ActionInvoked(self, number: int, action: str) -> None:  # noqa: N802
            pass

    bus = dbus.SessionBus(mainloop=loop.DBusGMainLoop())
    kept = Notices(bus, path), service.BusName(name, bus)
    glib.MainLoop().run()
    del kept


def show_other(word: Path, done: Path, files: list[Path]) -> None:
    """Another program, with files to drag at its left, then a text, and one that reads as a file.

    A click gets the desktop's word.
    """
    gi = system_module("gi")
    gi.require_version("Gtk", "4.0")
    gdk, gio, gtk = (system_module(f"gi.repository.{name}") for name in ("Gdk", "Gio", "Gtk"))

    def label(text: str, value: object) -> object:
        label, source = gtk.Label(label=text, hexpand=True, vexpand=True), gtk.DragSource()
        source.set_content(gdk.ContentProvider.new_for_value(value))
        source.connect("drag-end", lambda *_: done.touch())
        label.add_controller(source)
        click = gtk.GestureClick()
        click.connect("released", lambda *_: word.write_text(ask_for_word()))
        label.add_controller(click)
        return label

    def ask_for_word() -> str:
        starts = gio.AppInfo.create_from_commandline("true", None, gio.AppInfoCreateFlags.SUPPORTS_STARTUP_NOTIFICATION)
        return gdk.Display.get_default().get_app_launch_context().get_startup_notify_id(starts, [])

    def begin(app: object) -> None:
        parts = gtk.Box(homogeneous=True)
        parts.append(label("files", gdk.FileList.new_from_list([gio.File.new_for_path(str(file)) for file in files])))
        parts.append(label("text", "echo dragged"))
        parts.append(label("address", files[-1].as_uri()))
        gtk.ApplicationWindow(application=app, child=parts, default_width=300, default_height=200).present()

    app = gtk.Application(application_id="another.program")
    app.connect("activate", begin)
    app.run()


def main() -> None:
    if sys.argv[1:2] == ["other"]:
        return show_other(Path(sys.argv[2]), Path(sys.argv[3]), [Path(file) for file in sys.argv[4:]])
    if sys.argv[1:2] == ["notices"]:
        return show_notices(*map(Path, sys.argv[2:5]))
    for scale in (1, 1.5):
        print(f"-- a screen of scale {scale}")
        with tempfile.TemporaryDirectory(prefix="sofya-") as home:
            desk = Desk(Path(home), scale=scale)
            try:
                walk(desk)
            finally:
                for folder in filter(lambda one: (desk.home / one).exists(), ("state", "box", "bare/state")):
                    desk.env["SOFYA_STATE_DIR"] = str(desk.home / folder)
                    for number in desk.panes("pane_id"):
                        desk.sofya("kill-window", "-t", number)
                desk.close()
    return None


if __name__ == "__main__":
    main()
