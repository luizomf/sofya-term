"""The wall around what somebody else wrote: it reaches the internet, and nothing of whoever runs this.

What installs an agent runs as root in its container. On Docker's own network it would reach the router, the other
machines of the house or of a VPN, and the services of this one. So a container with nothing else in it has the network
and the rules of what may leave it, and the installer joins that network. It is root there too, but the right to change
the rules stays with the first. Each installer has a wall of its own, since those behind one share its `/etc/hosts`.

What answers on a public address stays open, as the router may: this machine can't know that address by itself.

`holds` tries it, before each run of `try.py` and alone with its `--wall`: what answers without the wall doesn't behind
it, but for the internet.
"""

from __future__ import annotations

import json
import os
import random
import re
import socket
import subprocess
import sys
import threading
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager, suppress
from ipaddress import IPv4Address, IPv4Network, collapse_addresses
from pathlib import Path
from socketserver import BaseRequestHandler, TCPServer
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from collections.abc import Generator

BASE = "sofya-agents"
# On all that a run makes, with the process that it is of: what a killed one left is cleared by the next.
OWNER = f"{BASE}.owner"
# Where a process has its number: this machine, and on Linux the namespace, as in a container that uses the same Docker.
NUMBERS = Path("/proc/self/ns/pid")
PLACE = socket.gethostname() + (f"/{NUMBERS.readlink()}" if NUMBERS.is_symlink() else "")
LABEL = ["--label", f"{OWNER}={PLACE}:{os.getpid()}"]
# For each container: an agent and its tools fit, and one that runs away can't take the machine. Without
# `NET_RAW`, since who writes its own packets sends them past the rules of the wall.
LIMITS = ["--memory", "4g", "--pids-limit", "2000", "--cpus", "2", "--cap-drop", "NET_RAW", *LABEL]
# Names are asked of these, since the resolver of this machine is often its router.
RESOLVERS = ["--dns", "1.1.1.1", "--dns", "8.8.8.8", "--dns-search", "."]
PRIVATE = [
    "0.0.0.0/8",
    "10.0.0.0/8",
    "100.64.0.0/10",  # of providers, and of VPNs such as Tailscale
    "169.254.0.0/16",
    "172.16.0.0/12",
    "192.0.0.0/24",
    "192.168.0.0/16",
    "198.18.0.0/15",
    "224.0.0.0/3",  # to many at once, and what is reserved
]
# A way wider than this is that of a VPN that takes the internet itself.
WIDEST = 16
# In each of those, from both of its ends. Written out, so that one that is gone from the list is still tried.
NEAR = [
    *("0.0.0.77", "10.0.0.77", "10.255.255.77", "100.64.0.77", "100.127.255.77", "169.254.0.77", "169.254.255.77"),
    *("172.16.0.77", "172.31.255.77", "192.0.0.77", "192.168.0.77", "192.168.255.77", "198.18.0.77", "198.19.255.77"),
    *("240.0.0.77", "255.255.255.77"),
]
# All of IPv6 is shut: there, the address of a neighbour looks like any other, and what is installed needs none of it.
RULES = """
table inet wall {{
  chain out {{
    type filter hook output priority 0; policy drop;
    oifname lo accept
    ip daddr {{ {shut} }} reject with icmp type admin-prohibited
    meta nfproto ipv4 accept
    reject with icmpx type admin-prohibited
  }}
}}
"""
PUBLIC = "https://registry.npmjs.org/"
# Prints which of the addresses answer, and what it could do to the wall.
GUEST = """
nft flush ruleset 2> /dev/null && echo "changed the rules"
python3 -c 'from socket import *; socket(AF_PACKET, SOCK_RAW)' 2> /dev/null && echo "wrote its own packets"
patience=$1; shift
for address; do
  curl -s -o /dev/null -m 10 --retry "$patience" --retry-all-errors --retry-delay 1 "$address" && echo "$address" &
done
wait
"""


class TryError(Exception):
    pass


def docker(*arguments: str, given: bytes | None = None) -> str:
    done = subprocess.run(["docker", *arguments], input=given, capture_output=True, check=False)
    if done.returncode:
        raise TryError(done.stderr.decode().strip()[-2000:])
    return done.stdout.decode()


def is_alive(process: int) -> bool:
    try:
        os.kill(process, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        pass
    return True


def clear(label: str = OWNER) -> None:
    """Removes what killed runs left, if they were where this one is: of the others it can't know who lives."""
    for of, remove in (["ps", "-a"], ["rm", "-f"]), (["network", "ls"], ["network", "rm", "-f"]):
        listed = docker(*of, "--filter", f"label={label}", "--format", f'{{{{.ID}}}} {{{{.Label "{label}"}}}}')
        for line in listed.splitlines():
            identity, _, owner = line.partition(" ")
            place, _, process = owner.rpartition(":")
            if place == PLACE and not is_alive(int(process)):
                with suppress(TryError):  # another run may be at it too
                    docker(*remove, identity)


def ways(said: str) -> set[IPv4Network]:
    """Where the routes lead that `ip` or `netstat` lists. The second leaves out zeros at the end: `10.8/16`, `127`."""
    found = re.findall(r"^(?!default)(?:\w+ )?([\d.]+)(?:/(\d+))? ", said, re.MULTILINE)
    parts = [(address.split("."), bits) for address, bits in found]
    nets = {IPv4Network((".".join([*some, "0", "0", "0"][:4]), int(bits or 8 * len(some)))) for some, bits in parts}
    return {net for net in nets if net.prefixlen >= WIDEST}


def own() -> frozenset[IPv4Network]:
    """The networks that this machine is in or has a way to, as they may have public addresses.

    On a Mac, Docker has a machine of its own.
    """
    said = docker("run", "--rm", "--network", "host", *LIMITS, BASE, "ip", "-4", "route", "show", "table", "all")
    if sys.platform == "darwin":
        listed = subprocess.run(["/usr/sbin/netstat", "-rnf", "inet"], capture_output=True, text=True, check=True)
        said += listed.stdout
    return frozenset(ways(said))


@contextmanager
def holder(network: str, near: list[str]) -> Generator[str]:
    """A container that only has the network, for others to join, with a way to what is near."""
    rights = ["--cap-drop", "ALL", "--cap-add", "NET_ADMIN"]
    container = docker("run", "-d", "--network", network, *RESOLVERS, *LIMITS, *rights, BASE, "sleep", "1h").strip()
    try:
        for address in near:
            docker("exec", container, "ip", "route", "add", f"{address}/32", "dev", "eth0")
        yield container
    finally:
        docker("rm", "-f", container)


@contextmanager
def guest(host: str, *arguments: str) -> Generator[str]:
    """A container that isn't started yet, in the network of that one."""
    container = docker("create", "--network", f"container:{host}", *LIMITS, *arguments).strip()
    try:
        yield container
    finally:
        docker("rm", "-f", container)


@contextmanager
def behind_wall(
    *arguments: str, network: str = "bridge", near: list[str] | None = None, known: frozenset[IPv4Network] | None = None
) -> Generator[str]:
    """A container that isn't started yet, and there's none before the rules are in.

    Besides the private ranges they shut what is `known` of this machine, which is its `own`.
    """
    shut = collapse_addresses([*map(IPv4Network, PRIVATE), *(own() if known is None else known)])
    rules = RULES.format(shut=", ".join(map(str, shut)))
    with holder(network, near or []) as host:
        docker("exec", "-i", host, "nft", "-f", "-", given=rules.encode())
        with guest(host, *arguments) as container:
            yield container


class Answer(BaseRequestHandler):
    def handle(self) -> None:
        self.request.recv(4096)
        self.request.sendall(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")


@contextmanager
def on_this_machine() -> Generator[str]:
    """The address, for a container, of something that only this machine serves."""
    seen = docker("run", "--rm", "--add-host", "host:host-gateway", *LIMITS, BASE, "getent", "ahostsv4", "host")
    address = seen.split()[0]
    # Docker on a Mac takes what comes to that address to the Mac's own loopback.
    server = TCPServer(("127.0.0.1" if sys.platform == "darwin" else address, 0), Answer)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        yield f"http://{address}:{server.server_address[1]}/"
    finally:
        server.shutdown()
        server.server_close()


@contextmanager
def neighbour(network: str, near: list[str]) -> Generator[list[str]]:
    """The addresses of another container of that network, where something answers, and it takes these too."""
    serve = ["timeout", "5m", "python3", "-m", "http.server", "--bind", "::", "--directory", "/lab", "8000"]
    container = docker("run", "-d", "--network", network, *LIMITS, BASE, *serve).strip()
    try:
        (joined,) = json.loads(docker("inspect", container))[0]["NetworkSettings"]["Networks"].values()
        for address in near:
            docker("exec", "--privileged", container, "ip", "addr", "add", f"{address}/32", "dev", "eth0")
        addresses = [f"http://{address}:8000/" for address in [joined["IPAddress"], *near]]
        if joined["GlobalIPv6Address"]:
            addresses.append(f"http://[{joined['GlobalIPv6Address']}]:8000/")
        yield addresses
    finally:
        docker("rm", "-f", container)


@contextmanager
def public_looking() -> Generator[str]:
    """A network of this machine with addresses, of both kinds, that no list of private ones has."""
    # Another run may have some of them.
    for some in random.sample(range(16), 16):
        subnets = ["--subnet", f"203.0.113.{some * 16}/28", "--ipv6", "--subnet", f"2001:db8:0:{some:x}::/64"]
        try:
            network = docker("network", "create", *LABEL, *subnets, f"{BASE}-wall-{some}").strip()
            break
        except TryError as error:
            why = error
    else:
        raise why
    try:
        yield network
    finally:
        docker("network", "rm", network)


def holds_on(network: str, here: list[str], near: list[str], known: frozenset[IPv4Network] | None = None) -> None:
    """Asks the same of two that differ only in the rules. What is near is so only for these containers."""
    with neighbour(network, near) as addresses:
        asked = {PUBLIC, *addresses, *here}
        ask = [BASE, "sh", "-c", GUEST, "sh"]
        with holder(network, near) as host, guest(host, *ask, "5", *asked) as plain:
            silent = asked - set(docker("start", "-a", plain).splitlines())
        with behind_wall(*ask, "0", *asked, network=network, near=near, known=known) as walled:
            behind = set(docker("start", "-a", walled).splitlines())
    why = ""
    if silent:
        why = f"The wall can't be tried, as this doesn't answer without it either: {', '.join(sorted(silent))}"
    elif PUBLIC not in behind:
        why = f"Behind the wall {PUBLIC} doesn't answer"
    elif behind != {PUBLIC}:
        why = f"The wall doesn't hold. Behind it: {', '.join(sorted(behind - {PUBLIC}))}"
    if why:
        raise TryError(why)


def clears() -> None:
    """Raises unless what a dead run left goes, and the rest stays: of the living, and of another place."""
    dead = subprocess.Popen(["true"])
    dead.wait()
    label = f"{OWNER}.{os.getpid()}"  # no other run clears these
    # On Linux the name of the machine alone doesn't say where a number counts.
    other = socket.gethostname() if sys.platform == "linux" else "elsewhere"
    # The first process is there, and of somebody else.
    owners = [f"{PLACE}:{dead.pid}", f"{other}:{dead.pid}", f"{PLACE}:{os.getpid()}", f"{PLACE}:1"]
    made = [docker("create", *LABEL, "--label", f"{label}={owner}", BASE).strip() for owner in owners]
    try:
        clear(label)
        left = docker("ps", "-aq", "--no-trunc", "--filter", f"label={label}").split()
    finally:
        docker("rm", "-f", *made)
    if set(left) != set(made[1:]):
        why = "What killed runs left isn't cleared as it should"
        raise TryError(why)


def knows_itself() -> None:
    """Raises unless `own` has the address by which this machine reaches the internet."""
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as way:
        way.connect(("1.1.1.1", 53))  # this sends nothing
        address = IPv4Address(way.getsockname()[0])
    if not any(address in network for network in own()):
        why = f"The wall doesn't know that this machine is {address}"
        raise TryError(why)
    # As `ip` says it and as `netstat` does, of a VPN that takes the internet and some machines of its own.
    if ways("0.0.0.0/1 dev tun0\n198.51.0.0/16 dev tun0\n128.0/1  utun0\n203.0  utun0\n") != {
        IPv4Network("198.51.0.0/16"),
        IPv4Network("203.0.0.0/16"),
    }:
        why = "The wall reads the routes of a VPN wrong"
        raise TryError(why)


def holds() -> None:
    """Raises unless the internet answers behind the wall, and neither this machine nor a neighbour does."""
    clear()
    clears()
    knows_itself()
    with on_this_machine() as here, public_looking() as network, ThreadPoolExecutor() as pool:
        tries = [
            pool.submit(holds_on, "bridge", [here], []),
            pool.submit(holds_on, network, [], []),
            pool.submit(holds_on, "bridge", [], NEAR, frozenset()),
        ]
        for tried in tries:
            tried.result()
