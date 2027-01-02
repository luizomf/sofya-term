"""The wall around what somebody else wrote: it reaches the internet, and nothing of whoever runs this.

What installs an agent runs as root in its container. On Docker's own network it would reach the router, the other
machines of the house or of a VPN, and the services of this one. So a container with nothing else in it has the network
and the rules of what may leave it, and the installer joins that network. It is root there too, but the right to change
the rules stays with the first.

`holds` tries it, before each run of `try.py` and alone with its `--wall`: what answers without the wall doesn't behind
it, but for the internet.
"""

from __future__ import annotations

import json
import random
import re
import subprocess
import sys
import threading
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from ipaddress import IPv4Address, IPv4Network, collapse_addresses
from socketserver import BaseRequestHandler, TCPServer
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from collections.abc import Generator

BASE = "sofya-agents"
# For each container: an agent and its tools fit, and one that runs away can't take the machine. Without
# `NET_RAW`, since who writes its own packets sends them past the rules of the wall.
LIMITS = ["--memory", "4g", "--pids-limit", "2000", "--cpus", "2", "--cap-drop", "NET_RAW"]
# Names are asked of these, since the resolver of this machine is often its router.
RESOLVERS = ["--dns", "1.1.1.1", "--dns", "8.8.8.8", "--dns-search", "."]
PRIVATE = [
    "0.0.0.0/8",
    "10.0.0.0/8",
    "100.64.0.0/10",  # of providers, and of VPNs such as Tailscale
    "127.0.0.0/8",
    "169.254.0.0/16",
    "172.16.0.0/12",
    "192.0.0.0/24",
    "192.168.0.0/16",
    "198.18.0.0/15",
    "224.0.0.0/3",  # to many at once, and what is reserved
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


def own() -> list[IPv4Network]:
    """The networks that this machine is in, as its address may be a public one. On a Mac, Docker has a machine too.

    What it can't know stays open: the public address of a router, and any that a VPN takes to machines of its own.
    """
    said = docker("run", "--rm", "--network", "host", *LIMITS, BASE, "ip", "-4", "-o", "addr")
    if sys.platform == "darwin":
        said += subprocess.run(["/sbin/ifconfig"], capture_output=True, text=True, check=True).stdout
    found = re.findall(r"inet ([\d.]+)(?:/(\d+)| netmask 0x([0-9a-f]{8}))?", said)
    masks = [(address, bits or str(IPv4Address(int(mask or "ffffffff", 16)))) for address, bits, mask in found]
    return [IPv4Network(f"{address}/{mask}", strict=False) for address, mask in masks]


@contextmanager
def wall(network: str = "bridge") -> Generator[str]:
    """What to give as `--network` to a container that should be behind it. Nothing gets one before the rules are in."""
    shut = collapse_addresses([*map(IPv4Network, PRIVATE), *own()])
    rules = RULES.format(shut=", ".join(map(str, shut)))
    rights = ["--cap-drop", "ALL", "--cap-add", "NET_ADMIN"]
    # It ends by itself if this is killed.
    container = docker("run", "-d", "--network", network, *RESOLVERS, *LIMITS, *rights, BASE, "sleep", "2h").strip()
    try:
        docker("exec", "-i", container, "nft", "-f", "-", given=rules.encode())
        yield f"container:{container}"
    finally:
        docker("rm", "-f", container)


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
def neighbour(network: str) -> Generator[list[str]]:
    """The addresses of another container of that network, where something answers."""
    serve = ["python3", "-m", "http.server", "--bind", "::", "--directory", "/lab", "8000"]
    container = docker("run", "-d", "--network", network, *LIMITS, BASE, *serve).strip()
    try:
        (joined,) = json.loads(docker("inspect", container))[0]["NetworkSettings"]["Networks"].values()
        addresses = [f"http://{joined['IPAddress']}:8000/"]
        if joined["GlobalIPv6Address"]:
            addresses.append(f"http://[{joined['GlobalIPv6Address']}]:8000/")
        yield addresses
    finally:
        docker("rm", "-f", container)


@contextmanager
def public_looking() -> Generator[str]:
    """A network of this machine with addresses, of both kinds, that no list of private ones has."""
    # Another run may have some of them, or have left one behind when it was killed.
    for some in random.sample(range(16), 16):
        subnets = ["--subnet", f"203.0.113.{some * 16}/28", "--ipv6", "--subnet", f"2001:db8:0:{some:x}::/64"]
        try:
            network = docker("network", "create", *subnets, f"{BASE}-wall-{some}").strip()
            break
        except TryError as error:
            why = error
    else:
        raise why
    try:
        yield network
    finally:
        docker("network", "rm", network)


def answers(network: str, addresses: list[str], patience: int) -> set[str]:
    guest = docker(
        "run", "--rm", "--network", network, *LIMITS, BASE, "sh", "-c", GUEST, "sh", str(patience), *addresses
    )
    return set(guest.splitlines())


def holds_on(network: str, private: list[str]) -> None:
    with neighbour(network) as addresses, wall(network) as walled:
        known = {PUBLIC, *addresses, *private}
        silent = known - answers(network, sorted(known), 5)
        behind = answers(walled, sorted(known), 0)
    why = ""
    if silent:
        why = f"The wall can't be tried, as this doesn't answer without it either: {', '.join(sorted(silent))}"
    elif PUBLIC not in behind:
        why = f"Behind the wall {PUBLIC} doesn't answer. Does this network let 1.1.1.1 resolve names?"
    elif behind != {PUBLIC}:
        why = f"The wall doesn't hold. Behind it: {', '.join(sorted(behind - {PUBLIC}))}"
    if why:
        raise TryError(why)


def holds() -> None:
    """Raises unless the internet answers behind the wall, and neither this machine nor a neighbour does."""
    with on_this_machine() as here, public_looking() as network, ThreadPoolExecutor() as pool:
        tries = [pool.submit(holds_on, "bridge", [here]), pool.submit(holds_on, network, [])]
        for tried in tries:
            tried.result()
