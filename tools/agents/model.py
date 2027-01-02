"""A model that costs nothing and answers what the round tells it to, so that how an agent is at each moment is known.

It speaks the four ways in which the agents ask: Anthropic's messages, OpenAI's responses and chat completions, and
Gemini's. A request with tools is a step of a turn: it's held until the round says how to answer it, with words, with a
command to run or with a failure. Any other is the agent's own, such as a title for the conversation, and is answered
at once.
"""

from __future__ import annotations

import json
import re
import select
import socket
import threading
import time
import uuid
from dataclasses import dataclass, field
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from queue import Empty, Queue
from typing import Any

PORT = 8099
ADDRESS = f"http://127.0.0.1:{PORT}"
# How a tool that runs a command is called, in one agent or another.
RUNS_COMMANDS = re.compile(
    r"bash|shell|shell_command|exec_command|run_shell_command|run_command|execute|run_terminal_cmd|run_terminal_command|terminal",
    re.IGNORECASE,
)
# What comes back after a tool ran, or wasn't allowed to.
RESULTS = ("tool_result", '"role": "tool"', "function_call_output", "functionResponse", "custom_tool_call_output")
# What Gemini CLI asks before a turn, to choose a model for it.
ROUTE = '{"model_choice":"flash","reasoning":"x","next_speaker":"user","complexity_score":1,"complexity_reasoning":"x"}'
REFUSAL = {
    "type": "error",
    "error": {"type": "invalid_request_error", "code": 400, "status": "INVALID_ARGUMENT", "message": "It fails."},
}
# How a tool that starts another agent is called.
STARTS_AGENTS = re.compile(
    r"agent|task|subagent|spawn_subagent|spawn_agent|invoke_subagent|invoke_agent|agent_dispatch", re.IGNORECASE
)
# What has a command go on after its call came back, for a tool that takes one of these.
BEHIND = {
    "run_in_background": True,
    "is_background": True,
    "background": True,
    "detach": True,
    "mode": "async",
    "block_until_ms": 0,
    "yield_time_ms": 1000,
    "WaitMsBeforeAsync": 1000,
}
# In what an agent asks a model about a tool that it's about to run, and the answer that lets it.
REVIEW = "shouldBlock"
MAY_RUN = json.dumps({"thinking": "", "shouldBlock": False, "reason": ""})
# Between the name of a group of tools and that of one of them.
OF = "::"
# A request with this word in it is of an agent that another one started, and waits for its answer as a turn does.
OTHER = "mango"
Json = dict[str, Any]
# How much of the last thing said is kept of each request.
LAST = 400


@dataclass
class Answer:
    words: str = ""
    command: str = ""
    # Whether the command should go on after its call came back.
    stays: bool = False
    # What another agent is started for, and which kind of agent, where that has to be said.
    task: str = ""
    kind: str = ""
    fails: bool = False


@dataclass
class Asked:
    """A step of a turn that waits for its answer."""

    path: str
    body: Json
    # All that the agent sent, as text: what was said before is in it.
    said: str
    has_result: bool
    answer: Queue[Answer] = field(default_factory=Queue)
    dropped: threading.Event = field(default_factory=threading.Event)
    answered: threading.Event = field(default_factory=threading.Event)
    # The tool that the answer called, and with what. None if the agent has no tool for what was asked.
    called: tuple[str, Json] | None = None

    def say(self, words: str) -> None:
        self.answer.put(Answer(words=words))

    def run(self, command: str, *, stays: bool = False) -> None:
        self.answer.put(Answer(command=command, stays=stays))

    def start(self, task: str, kind: str) -> None:
        """Has it start another agent of this kind, with this to do."""
        self.answer.put(Answer(task=task, kind=kind))

    def is_done(self) -> tuple[str, Json] | None:
        """Waits until the answer went, and says which tool it called."""
        self.answered.wait()
        return self.called

    def fail(self) -> None:
        self.answer.put(Answer(fails=True))


class Model:
    def __init__(self) -> None:
        self.asked: Queue[Asked] = Queue()
        # Every request, for whoever has to find out why a round went wrong.
        self.heard: list[Json] = []
        # The tools that the agent has, each with the names of what it takes.
        self.tools: dict[str, list[str]] = {}
        handler = type("Handler", (Handler,), {"asked": self.asked, "heard": self.heard, "tools": self.tools})
        self.server = ThreadingHTTPServer(("127.0.0.1", PORT), handler)
        self.server.daemon_threads = True
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def next(self, patience: float) -> Asked | None:
        """The next step of a turn, if the agent asks for one in time."""
        try:
            return self.asked.get(timeout=patience)
        except Empty:
            return None


def tools_of(body: Json) -> list[Json]:
    tools = body.get("tools") or []
    if tools and "functionDeclarations" in tools[0]:
        return [function for tool in tools for function in tool.get("functionDeclarations", [])]
    plain = [tool.get("function", tool) for tool in tools]
    # Some come in a group, and are called by its name and their own.
    grouped = [
        inner | {"name": f"{tool['name']}{OF}{inner['name']}"} for tool in plain for inner in tool.get("tools", [])
    ]
    return plain + grouped


def schema_of(tool: Json) -> Json:
    return tool.get("parameters") or tool.get("input_schema") or tool.get("parametersJsonSchema") or {}


def call_for(tools: list[Json], command: str, *, stays: bool) -> tuple[str, Json] | None:
    """The name and the arguments that have the agent run this command."""
    for tool in tools:
        name = tool.get("name") or tool.get("type") or ""
        if not RUNS_COMMANDS.fullmatch(name):
            continue
        schema = schema_of(tool)
        kinds = schema.get("properties", {})
        behind = {key: value for key, value in BEHIND.items() if stays and is_taken(kinds.get(key), value)}
        # Where the tool has no word for it, the shell has.
        line = f"({command} > /dev/null 2>&1 &)" if stays and not behind else command
        arguments = {}
        for key, kind in kinds.items():
            if key in {"command", "cmd", "CommandLine"}:
                arguments[key] = ["sh", "-c", line] if kind.get("type") == "array" else line
            elif key == "description":
                arguments[key] = "A command"
            elif key == "sandbox_permissions":
                arguments[key] = "require_escalated"
            elif key == "justification":
                arguments[key] = "May I?"
            elif key in behind:
                arguments[key] = behind[key]
            elif key in schema.get("required", []):
                arguments[key] = any_value(kind)
        return name, arguments
    return None


def is_taken(kind: Json | None, value: object) -> bool:
    """Whether a tool has this argument, and takes this for it."""
    return kind is not None and value in kind.get("enum", [value])


def start_for(tools: list[Json], task: str, kind_of_agent: str) -> tuple[str, Json] | None:
    """The name and the arguments that have the agent start another one for this, and not wait for it where it can."""
    for tool in tools:
        name = tool.get("name") or tool.get("type") or ""
        if not STARTS_AGENTS.fullmatch(name.split(OF)[-1]) or "tools" in tool:
            continue
        schema = schema_of(tool)
        arguments = {}
        for key, kind in schema.get("properties", {}).items():
            if key.lower() in {"prompt", "message", "task", "instructions"}:
                arguments[key] = task
            elif key in {"run_in_background", "background"}:
                arguments[key] = True
            elif key == "mode" and "background" in kind.get("enum", []):
                arguments[key] = "background"
            elif key in {"agent", "agent_name", "agent_type", "subagent_type", "TypeName"} and not kind.get("enum"):
                arguments[key] = kind_of_agent
            elif key in schema.get("required", []):
                arguments[key] = kind.get("default") or any_value(kind)
        return name, arguments
    return None


def any_value(kind: Json) -> object:
    """What a required argument takes, when it doesn't matter."""
    if kind.get("enum"):
        return kind["enum"][0]
    values = {"string": "x", "integer": 1000, "number": 1000, "boolean": False, "array": [], "object": {}}
    name = kind.get("type")
    return values.get(name, "x") if isinstance(name, str) else "x"


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    asked: Queue[Asked]
    heard: list[Json]
    tools: dict[str, list[str]]

    def log_message(self, format: str, *args: object) -> None:  # noqa: A002, its name in the class that this is
        pass

    def do_GET(self) -> None:
        self.whole({"object": "list", "data": [{"id": "mock", "object": "model", "created": 1, "owned_by": "nobody"}]})

    def do_POST(self) -> None:
        raw = self.rfile.read(int(self.headers.get("content-length") or 0))
        try:
            body = json.loads(raw)
        except ValueError:
            body = {}
        if "ountTokens" in self.path or "count_tokens" in self.path:
            return self.whole({"input_tokens": 5, "totalTokens": 5})
        tools = tools_of(body)
        items = body.get("messages") or body.get("input") or body.get("contents") or []
        last = json.dumps(items[-1]) if isinstance(items, list) and items else ""
        has_result = any(word in last for word in RESULTS)
        heard = {"at": time.time(), "path": self.path, "tools": len(tools), "result": has_result, "last": last[-LAST:]}
        self.heard.append(heard)
        if not tools and (REVIEW in last or OTHER not in last):
            # One asks a model whether a tool may run. To start an agent, yes. A command is left for its user to allow,
            # as it is after an answer that says nothing.
            words = MAY_RUN if REVIEW in last and "tool: task" in last else "A few words."
            self.reply(body, Answer(words=words), tools)
            return None
        for tool in tools:
            self.tools[tool.get("name") or tool.get("type") or ""] = list(schema_of(tool).get("properties", {}))
        asked = Asked(self.path, body, json.dumps(items), has_result=has_result)
        self.asked.put(asked)
        answer = self.wait_for(asked)
        if answer:
            try:
                asked.called = self.reply(body, answer, tools)
                heard["called"] = asked.called
            except OSError:
                asked.dropped.set()
        asked.answered.set()
        return None

    def wait_for(self, asked: Asked) -> Answer | None:
        """The answer, unless the agent hangs up first, as when its user stops it."""
        while True:
            try:
                return asked.answer.get(timeout=0.05)
            except Empty:
                pass
            readable, _, _ = select.select([self.connection], [], [], 0)
            if readable and not self.is_there():
                asked.dropped.set()
                self.close_connection = True
                return None

    def is_there(self) -> bool:
        """Whether the agent still waits at the other end. Some close it, and some reset it."""
        try:
            return bool(self.connection.recv(1, socket.MSG_PEEK))
        except OSError:
            return False

    def reply(self, body: Json, answer: Answer, tools: list[Json]) -> tuple[str, Json] | None:
        """Sends the answer, and says which tool it called."""
        if answer.fails:
            self.whole(REFUSAL, status=400)
            return None
        call = call_for(tools, answer.command, stays=answer.stays) if answer.command else None
        call = start_for(tools, answer.task, answer.kind) if answer.task else call
        words = answer.words or "It has no tool for that."
        number = uuid.uuid4().hex[:12]
        if "/messages" in self.path:
            self.as_anthropic(body, words, call, number)
        elif "/responses" in self.path:
            self.as_responses(body, words, call, number)
        elif "enerateContent" in self.path:
            self.as_gemini(words, call)
        elif "/chat/completions" in self.path:
            self.as_completions(body, words, call, number)
        else:
            self.whole({})
        return call

    def whole(self, answer: Json, status: int = 200) -> None:
        data = json.dumps(answer).encode()
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def begin_events(self) -> None:
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("connection", "close")
        self.end_headers()
        self.close_connection = True

    def event(self, data: Json | bytes, name: str = "") -> None:
        head = f"event: {name}\n".encode() if name else b""
        self.wfile.write(head + b"data: " + (data if isinstance(data, bytes) else json.dumps(data).encode()) + b"\n\n")
        self.wfile.flush()

    def as_anthropic(self, body: Json, words: str, call: tuple[str, Json] | None, number: str) -> None:
        block: Json = {"type": "text", "text": words}
        if call:
            block = {"type": "tool_use", "id": "toolu_" + number, "name": call[0], "input": call[1]}
        stop = "tool_use" if call else "end_turn"
        message = {
            "id": "msg_" + number,
            "type": "message",
            "role": "assistant",
            "model": body.get("model"),
            "content": [block],
            "stop_reason": stop,
            "stop_sequence": None,
            "usage": {"input_tokens": 5, "output_tokens": 5},
        }
        if not body.get("stream"):
            return self.whole(message)
        self.begin_events()
        self.event(
            {"type": "message_start", "message": message | {"content": [], "stop_reason": None}}, "message_start"
        )
        start = block | {"input": {}} if call else {"type": "text", "text": ""}
        self.event({"type": "content_block_start", "index": 0, "content_block": start}, "content_block_start")
        delta = {"type": "text_delta", "text": words}
        if call:
            delta = {"type": "input_json_delta", "partial_json": json.dumps(call[1])}
        self.event({"type": "content_block_delta", "index": 0, "delta": delta}, "content_block_delta")
        self.event({"type": "content_block_stop", "index": 0}, "content_block_stop")
        ends = {"stop_reason": stop, "stop_sequence": None}
        self.event({"type": "message_delta", "delta": ends, "usage": {"output_tokens": 5}}, "message_delta")
        self.event({"type": "message_stop"}, "message_stop")
        return None

    def as_responses(self, body: Json, words: str, call: tuple[str, Json] | None, number: str) -> None:
        text = {"type": "output_text", "text": words, "annotations": []}
        item: Json = {"type": "message", "id": "msg_" + number, "role": "assistant", "content": [text]}
        if call:
            group, _, name = call[0].rpartition(OF)
            item = {"type": "function_call", "id": "fc_" + number, "call_id": "call_" + number, "name": name}
            item |= {"namespace": group} if group else {}
            item["arguments"] = json.dumps(call[1])
        item["status"] = "completed"
        usage: Json = {"input_tokens": 5, "output_tokens": 5, "total_tokens": 10}
        usage |= {"input_tokens_details": {"cached_tokens": 0}, "output_tokens_details": {"reasoning_tokens": 0}}
        response: Json = {"id": "resp_" + number, "object": "response", "created_at": 1, "status": "completed"}
        response |= {"model": body.get("model"), "output": [item], "usage": usage}
        if not body.get("stream"):
            return self.whole(response)
        self.begin_events()
        events: list[tuple[str, Json]] = [("response.created", {"response": response | {"output": []}})]
        part = {"item_id": item["id"], "output_index": 0}
        begun = item | {"status": "in_progress"} | ({"arguments": ""} if call else {"content": []})
        events.append(("response.output_item.added", {"output_index": 0, "item": begun}))
        if call:
            events.append(("response.function_call_arguments.delta", part | {"delta": item["arguments"]}))
            events.append(("response.function_call_arguments.done", part | {"arguments": item["arguments"]}))
        else:
            part |= {"content_index": 0}
            events.append(("response.content_part.added", part | {"part": text | {"text": ""}}))
            events.append(("response.output_text.delta", part | {"delta": words}))
            events.append(("response.output_text.done", part | {"text": words}))
            events.append(("response.content_part.done", part | {"part": text}))
        events.append(("response.output_item.done", {"output_index": 0, "item": item}))
        events.append(("response.completed", {"response": response}))
        for sequence, (name, event) in enumerate(events):
            self.event({"type": name, "sequence_number": sequence} | event, name)
        return None

    def as_gemini(self, words: str, call: tuple[str, Json] | None) -> None:
        part: Json = {"functionCall": {"name": call[0], "args": call[1]}} if call else {"text": words}
        usage = {"promptTokenCount": 5, "candidatesTokenCount": 5, "totalTokenCount": 10}
        if "stream" not in self.path:
            part = {"text": ROUTE}
        candidate = {"content": {"role": "model", "parts": [part]}, "finishReason": "STOP", "index": 0}
        answer = {"candidates": [candidate], "usageMetadata": usage, "modelVersion": "mock"}
        if "stream" not in self.path:
            return self.whole(answer)
        self.begin_events()
        self.event(answer)
        return None

    def as_completions(self, body: Json, words: str, call: tuple[str, Json] | None, number: str) -> None:
        message: Json = {"role": "assistant", "content": words}
        if call:
            function = {"name": call[0], "arguments": json.dumps(call[1])}
            calls = [{"index": 0, "id": "call_" + number, "type": "function", "function": function}]
            message = {"role": "assistant", "content": None, "tool_calls": calls}
        ends = "tool_calls" if call else "stop"
        base = {"id": "c" + number, "created": 1, "model": body.get("model")}
        usage = {"prompt_tokens": 5, "completion_tokens": 5, "total_tokens": 10}
        if not body.get("stream"):
            choice = {"index": 0, "message": message, "finish_reason": ends}
            return self.whole(base | {"object": "chat.completion", "choices": [choice], "usage": usage})
        self.begin_events()
        chunk = base | {"object": "chat.completion.chunk"}
        self.event(chunk | {"choices": [{"index": 0, "delta": message, "finish_reason": None}]})
        self.event(chunk | {"choices": [{"index": 0, "delta": {}, "finish_reason": ends}], "usage": usage})
        self.event(b"[DONE]")
        return None
