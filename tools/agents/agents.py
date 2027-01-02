"""Each agent that is tried: where it comes from, and what it takes to have it talk to the made-up model alone.

The files go in its home, which is empty before. They answer what it would ask at first, such as which model to use,
and turn off what it would fetch. Whether it trusts the folder is left for it to ask, where a key can answer that. None
has a key or a login that is worth anything.
"""

from __future__ import annotations

import json
from dataclasses import dataclass, field

from model import ADDRESS

HOME = "/home/me"
WORK = f"{HOME}/work"
OPENAI = f"{ADDRESS}/v1"
# Of nobody. Claude Code asks whether to use a key that it finds, unless its last letters are in its settings.
KEY = "a-key-of-nobody-00000000000000000000"
ESCAPE, CONTROL_C, ENTER, DOWN = "\x1b", "\x03", "\r", "\x1b[B"


@dataclass(frozen=True)
class Agent:
    # For people, as `docs/agents.md` calls it.
    title: str
    # `npm:` and a package, `github:` and a repository with releases, or `manifest:` and where its installer looks.
    source: str
    # What its user types to begin it, and to end it.
    start: str
    quit: str
    files: dict[str, str] = field(default_factory=dict)
    environment: dict[str, str] = field(default_factory=dict)
    # The keys that allow what it asks, and that stop it while it works.
    yes: str = ENTER
    stop: str = ESCAPE
    # A command that it asks about before it runs it, which leaves a file named `allowed`.
    command: str = "touch allowed"
    # The keys that answer what it asks when it first begins in a folder, for one whose files can't answer that.
    trust: str = ""
    # Whether it asks that again each time it begins.
    trusts_again: bool = False
    # The kind of agent that it can start for any task, where its tool wants that said.
    helper: str = "general-purpose"


def folder(name: str) -> str:
    return f"{WORK}/{name}"


CLAUDE = Agent(
    title="Claude Code",
    source="npm:@anthropic-ai/claude-code",
    start="claude --permission-mode default",
    quit="/exit",
    files={
        ".claude.json": json.dumps(
            {
                "hasCompletedOnboarding": True,
                "theme": "dark",
                "customApiKeyResponses": {"approved": [KEY[-20:]], "rejected": []},
            }
        ),
    },
    # Its first answer to whether it trusts the folder is no.
    trust=DOWN + ENTER,
    environment={
        "ANTHROPIC_API_KEY": KEY,
        "ANTHROPIC_BASE_URL": ADDRESS,
        "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1",
        "DISABLE_AUTOUPDATER": "1",
    },
)

PI = Agent(
    title="Pi",
    source="npm:@earendil-works/pi-coding-agent",
    start="pi",
    quit="/quit",
    files={
        ".pi/agent/models.json": json.dumps(
            {
                "providers": {
                    "mock": {
                        "baseUrl": OPENAI,
                        "api": "openai-completions",
                        "apiKey": "mock",
                        "models": [{"id": "mock"}],
                    },
                },
            }
        ),
        ".pi/agent/settings.json": json.dumps({"defaultProvider": "mock", "defaultModel": "mock"}),
    },
)

CODEX = Agent(
    title="Codex",
    source="npm:@openai/codex",
    start="codex",
    quit="/quit",
    yes="y",
    files={
        ".codex/config.toml": f"""
model = "mock"
model_provider = "mock"
approval_policy = "on-request"
sandbox_mode = "read-only"
check_for_update_on_startup = false
[model_providers.mock]
name = "mock"
base_url = "{OPENAI}"
wire_api = "responses"
env_key = "OPENAI_API_KEY"
[projects."{folder("codex")}"]
trust_level = "trusted"
""",
    },
    environment={"OPENAI_API_KEY": "mock"},
)

COPILOT = Agent(
    title="Copilot",
    source="npm:@github/copilot",
    start="copilot",
    quit="/exit",
    stop=CONTROL_C,
    trust=ENTER,
    trusts_again=True,
    environment={"COPILOT_PROVIDER_BASE_URL": OPENAI, "COPILOT_MODEL": "mock", "COPILOT_OFFLINE": "true"},
)

QWEN = Agent(
    title="Qwen Code",
    source="npm:@qwen-code/qwen-code",
    # By itself it has a model decide what it may run.
    start="qwen --approval-mode default",
    quit="/quit",
    files={
        ".qwen/settings.json": json.dumps(
            {
                "security": {"auth": {"selectedType": "openai"}},
                "model": {"name": "mock"},
                "general": {"enableAutoUpdate": False},
                "privacy": {"usageStatisticsEnabled": False},
                # An Enter on its empty line sends the prompt that it suggests, and a round needs one that begins
                # nothing.
                "ui": {"enableFollowupSuggestions": False},
            }
        ),
        ".qwen/trustedFolders.json": json.dumps({folder("qwen"): "TRUST_FOLDER"}),
    },
    environment={"OPENAI_API_KEY": "mock", "OPENAI_BASE_URL": OPENAI, "OPENAI_MODEL": "mock"},
)

KIMI = Agent(
    helper="coder",
    title="Kimi Code",
    source="npm:@moonshot-ai/kimi-code",
    start="kimi",
    quit="/exit",
    files={
        ".kimi-code/config.toml": f"""
default_model = "mock"
[providers.mock]
type = "openai"
base_url = "{OPENAI}"
api_key = "mock"
[models.mock]
provider = "mock"
model = "mock"
max_context_size = 100000
""",
    },
    # Or the first Enter lands on its offer to update.
    environment={"KIMI_CODE_NO_AUTO_UPDATE": "1"},
    trust=ENTER,
)

CRUSH = Agent(
    title="Crush",
    source="npm:@charmland/crush",
    start="crush",
    quit=CONTROL_C,
    # One Escape only asks whether to stop.
    stop=ESCAPE + ESCAPE,
    # In a folder with a file in it, it begins by asking whether to look at the project: no.
    trust="\t" + ENTER,
    files={
        ".config/crush/crush.json": json.dumps(
            {
                "options": {"disable_metrics": True, "disable_provider_auto_update": True},
                "providers": {
                    "mock": {
                        "name": "mock",
                        "type": "openai-compat",
                        "base_url": OPENAI,
                        "api_key": "mock",
                        "models": [
                            {"id": "mock", "name": "mock", "context_window": 100000, "default_max_tokens": 1000}
                        ],
                    },
                },
                "models": {
                    "large": {"provider": "mock", "model": "mock"},
                    "small": {"provider": "mock", "model": "mock"},
                },
            }
        ),
    },
)

GROK = Agent(
    title="Grok Build",
    source="npm:@xai-official/grok",
    start="grok",
    quit="/quit",
    stop=CONTROL_C,
    # It runs a `touch` without asking, after a look of its own.
    command="cp /etc/hostname allowed",
    files={
        ".grok/config.toml": f"""
[models]
default = "mock"
[model.mock]
model = "mock"
base_url = "{OPENAI}"
api_key = "mock"
context_window = 100000
""",
    },
)

OPENCODE = Agent(
    helper="general",
    title="OpenCode",
    source="github:anomalyco/opencode",
    start="opencode",
    quit=CONTROL_C,
    # One Escape only asks whether to stop.
    stop=ESCAPE + ESCAPE,
    files={
        ".config/opencode/opencode.json": json.dumps(
            {
                "autoupdate": False,
                "model": "mock/mock",
                "permission": {"bash": "ask"},
                "provider": {
                    "mock": {
                        "npm": "@ai-sdk/openai-compatible",
                        "name": "mock",
                        "options": {"baseURL": OPENAI, "apiKey": "mock"},
                        "models": {"mock": {"name": "mock"}},
                    },
                },
            }
        ),
    },
)

GEMINI_SETTINGS = {
    "security": {"auth": {"selectedType": "gemini-api-key"}},
    "general": {"enableAutoUpdate": False},
    "privacy": {"usageStatisticsEnabled": False},
}

GEMINI = Agent(
    helper="generalist",
    title="Gemini CLI",
    source="npm:@google/gemini-cli",
    start="gemini",
    quit="/quit",
    files={
        ".gemini/settings.json": json.dumps(GEMINI_SETTINGS),
    },
    trust=ENTER,
    environment={"GEMINI_API_KEY": "mock", "GOOGLE_GEMINI_BASE_URL": ADDRESS},
)

AGY = Agent(
    title="Antigravity CLI",
    source="manifest:https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests",
    start="agy",
    quit="/quit",
    files={
        ".gemini/antigravity-cli/settings.json": json.dumps(
            {
                "modelProvider": "gemini",
                "enableTelemetry": False,
            }
        ),
        ".gemini/antigravity-cli/cache/onboarding.json": json.dumps(
            {
                "consumerOnboardingComplete": True,
                "enterpriseOnboardingComplete": False,
                "onboardingComplete": True,
            }
        ),
    },
    environment={"GEMINI_API_KEY": "mock", "GOOGLE_GEMINI_BASE_URL": ADDRESS, "AGY_CLI_DISABLE_AUTO_UPDATE": "1"},
    trust=ENTER,
)

AGENTS = {
    "claude": CLAUDE,
    "pi": PI,
    "qwen": QWEN,
    "grok": GROK,
    "crush": CRUSH,
    "codex": CODEX,
    "copilot": COPILOT,
    "kimi": KIMI,
    "opencode": OPENCODE,
    "agy": AGY,
    "gemini": GEMINI,
}
