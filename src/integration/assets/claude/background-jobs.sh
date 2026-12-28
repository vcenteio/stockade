#!/bin/sh
# installed by stockade
# managed by stockade; reinstalling or updating the integration overwrites this file.
# add custom hooks beside this file instead of editing it.
#
# Tells stockade which background jobs a turn left running, so the agent shows as
# waiting instead of idle. Prompts are only checked for their kind, never sent.

set -eu

[ "${STOCKADE_ENV:-}" = "1" ] || exit 0
[ -n "${STOCKADE_SOCKET_PATH:-}" ] || exit 0
[ -n "${STOCKADE_PANE_ID:-}" ] || exit 0
command -v python3 >/dev/null 2>&1 || exit 0

# The program is passed as an argument because the hook input arrives on stdin.
exec python3 -c '
import json, os, socket, sys, time

try:
    event = json.load(sys.stdin)
except Exception:
    raise SystemExit(0)
if not isinstance(event, dict) or event.get("agent_id"):
    raise SystemExit(0)
if "CURSOR_VERSION" in os.environ or "cursor_version" in event:
    raise SystemExit(0)

seq = time.time_ns()
params = {
    "pane_id": os.environ["STOCKADE_PANE_ID"],
    "source": "herdr:claude",
    "agent": "claude",
    "seq": seq,
}
name = event.get("hook_event_name")
if name == "Stop":
    tasks = event.get("background_tasks")
    if not isinstance(tasks, list):
        raise SystemExit(0)
    params["turn"] = {"phase": "ended", "jobs": [
        {
            "id": str(task["id"]),
            "kind": str(task.get("type") or ""),
            "label": str(task.get("description") or ""),
        }
        for task in tasks
        if isinstance(task, dict) and task.get("id") and task.get("status") in (None, "running", "pending")
    ]}
elif name == "UserPromptSubmit":
    # Claude submits a notification itself when a job ends; only a real message moves on.
    resumed = str(event.get("prompt") or "").lstrip().startswith("<task-notification>")
    params["turn"] = {"phase": "started", "by_user": not resumed}
else:
    raise SystemExit(0)

request = {"id": "herdr:claude:%d" % seq, "method": "pane.report_background_jobs", "params": params}
try:
    client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    client.settimeout(0.5)
    client.connect(os.environ["STOCKADE_SOCKET_PATH"])
    client.sendall((json.dumps(request) + "\n").encode())
    client.recv(4096)
    client.close()
except Exception:
    pass
'
