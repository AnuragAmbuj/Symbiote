#!/usr/bin/env python3
"""
Black-box end-to-end QA suite for Symbiote (`symd`, `sym`, hooks, persistence,
agent history/resume, remote boxes, clipboard, and clean shutdown).

Runs completely isolated inside a temporary sandbox directory using
SYMBIOTE_SOCKET, SYMBIOTE_STATE, SYMBIOTE_CONFIG, SYMBIOTE_CRASH_DIR, and HOME
so the user's live ~/.symbiote workspace is never touched.
"""

import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent
SYMD_BIN = Path(os.environ.get("SYMD_BIN", ROOT / "target/debug/symd"))
SYM_BIN = Path(os.environ.get("SYM_BIN", ROOT / "target/debug/sym"))
HOOK_SCRIPT = ROOT / "hooks/sym-agent-hook.sh"


class QAFailure(RuntimeError):
    pass


class BlackBoxQA:
    def __init__(self) -> None:
        self.tmp = Path(tempfile.mkdtemp(prefix="symbiote-qa-"))
        self.home = self.tmp / "home"
        self.home.mkdir(parents=True, exist_ok=True)
        self.socket = self.tmp / "symd.sock"
        self.state = self.tmp / "state.json"
        self.config = self.tmp / "config.toml"
        self.remote_config = self.tmp / "shared-config" / "remote.json"
        self.crashes = self.tmp / "crashes"
        self.env = os.environ.copy()
        self.env.update(
            {
                "HOME": str(self.home),
                "SYMBIOTE_SOCKET": str(self.socket),
                "SYMBIOTE_STATE": str(self.state),
                "SYMBIOTE_CONFIG": str(self.config),
                "SYMBIOTE_REMOTE_CONFIG": str(self.remote_config),
                "SYMBIOTE_CRASH_DIR": str(self.crashes),
                "PATH": f"{SYM_BIN.parent}:{self.env.get('PATH', '')}",
            }
        )
        self.daemon: subprocess.Popen | None = None
        self.passed = 0

    def cleanup(self) -> None:
        if self.daemon and self.daemon.poll() is None:
            self.daemon.terminate()
            try:
                self.daemon.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.daemon.kill()
        shutil.rmtree(self.tmp, ignore_errors=True)

    def check(self, name: str, cond: bool, detail: str = "") -> None:
        if not cond:
            raise QAFailure(f"FAIL [{name}]: {detail}")
        self.passed += 1
        print(f"  [PASS] {name}")

    def run_sym(self, *args: str, expect_ok: bool = True) -> subprocess.CompletedProcess:
        proc = subprocess.run(
            [str(SYM_BIN), "--socket", str(self.socket), *args],
            env=self.env,
            text=True,
            capture_output=True,
            timeout=15,
        )
        if expect_ok and proc.returncode != 0:
            raise QAFailure(
                f"sym {' '.join(args)} exited {proc.returncode}:\n"
                f"stdout={proc.stdout}\nstderr={proc.stderr}"
            )
        return proc

    def run_sym_json(self, *args: str) -> dict:
        proc = self.run_sym(*args, "--json")
        try:
            return json.loads(proc.stdout)
        except json.JSONDecodeError as exc:
            raise QAFailure(f"Invalid JSON from sym {' '.join(args)}: {exc}\n{proc.stdout}")

    def start_daemon(self) -> None:
        self.daemon = subprocess.Popen(
            [str(SYMD_BIN), "--socket", str(self.socket), "--yes"],
            env=self.env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        deadline = time.time() + 10.0
        while time.time() < deadline:
            if self.socket.exists():
                probe = self.run_sym("list", expect_ok=False)
                if probe.returncode == 0:
                    return
            if self.daemon.poll() is not None:
                err = self.daemon.stderr.read() if self.daemon.stderr else ""
                raise QAFailure(f"symd exited early ({self.daemon.returncode}): {err}")
            time.sleep(0.1)
        raise QAFailure("Timed out waiting for symd socket")

    def stop_daemon_sigterm(self) -> None:
        assert self.daemon is not None
        self.daemon.send_signal(signal.SIGTERM)
        rc = self.daemon.wait(timeout=8)
        self.check("daemon SIGTERM clean exit", rc == 0, f"rc={rc}")
        self.daemon = None

    def run_all(self) -> None:
        print(f"Running Symbiote Black-Box QA in {self.tmp}")
        self.check("sym binary exists", SYM_BIN.is_file(), str(SYM_BIN))
        self.check("symd binary exists", SYMD_BIN.is_file(), str(SYMD_BIN))

        # 1. CLI static & manifest checks
        ver = self.run_sym("--version")
        self.check("sym --version", "sym" in ver.stdout.lower(), ver.stdout)

        manifest = json.loads(self.run_sym("commands", "--json").stdout)
        names = {c["name"] for c in manifest["commands"]}
        for required in ("agent.history", "agent.resume", "agent.status", "box.add", "space.new"):
            self.check(f"manifest includes {required}", required in names, str(names))

        skill_md = self.run_sym("skill").stdout
        self.check("sym skill outputs frontmatter", skill_md.startswith("---\nname: symbiote-terminal"))

        # 2. Start daemon & workspace operations
        self.start_daemon()
        self.run_sym("space.new", "--name", "qa-space")
        self.run_sym("tab.new")
        self.run_sym("tab_group.new", "--name", "qa-group", "--color", "#7aa2f7")
        snap = self.run_sym_json("session.snapshot")
        focused_pane = snap["focused_pane"]
        self.check("session.snapshot has focused_pane", bool(focused_pane))
        self.run_sym("pane.split", "--pane", focused_pane, "--dir", "right")
        snap = self.run_sym_json("session.snapshot")
        focused_pane = snap["focused_pane"]
        self.run_sym("pane.send", "--pane", focused_pane, "--text", "echo QA_PTY_OK\n")
        wait_res = self.run_sym(
            "pane.wait", "--pane", focused_pane, "--pattern", "QA_PTY_OK", "--timeout_ms", "5000"
        )
        self.check("pane.send + pane.wait", "QA_PTY_OK" in wait_res.stdout, wait_res.stdout)

        # 3. Theme, clipboard, config
        self.run_sym("theme.set", "--name", "tokyo-night")
        self.run_sym("theme.font", "--family", "JetBrains Mono", "--size", "13.5")
        self.run_sym("clipboard.set", "--text", "qa-clip-123")
        clip = self.run_sym_json("clipboard.get")
        self.check("clipboard roundtrip", clip.get("text") == "qa-clip-123", repr(clip))
        self.run_sym("config.reload")

        # 4. Agent hooks (SessionStart skill auto-load, Resuming, PreToolUse, TaskCompleted, Title)
        claude_skill = self.home / ".claude/skills/symbiote-terminal/SKILL.md"
        claude_skill.parent.mkdir(parents=True, exist_ok=True)
        claude_skill.write_text(skill_md)

        hook_env = self.env.copy()
        hook_env["SYMBIOTE_PANE_ID"] = focused_pane

        start_hook = subprocess.run(
            [str(HOOK_SCRIPT)],
            input=json.dumps(
                {
                    "hook_event_name": "SessionStart",
                    "source": "resume",
                    "session_title": "QA Hook Work Title",
                }
            ),
            env=hook_env,
            text=True,
            capture_output=True,
            timeout=10,
        )
        self.check("hook SessionStart exits 0", start_hook.returncode == 0, start_hook.stderr)
        self.check(
            "hook SessionStart auto-loads SKILL.md",
            "name: symbiote-terminal" in start_hook.stdout,
            start_hook.stdout[:120],
        )

        dump_after_start = self.run_sym_json("pane.dump", "--pane", focused_pane, "--format", "json")
        self.check(
            "hook SessionStart(resume) sets agent_detail=resumed",
            dump_after_start["agent_detail"] == "resumed",
            str(dump_after_start),
        )

        subprocess.run(
            [str(HOOK_SCRIPT)],
            input=json.dumps(
                {
                    "hook_event_name": "PreToolUse",
                    "tool_name": "Bash",
                    "tool_input": {"command": "cargo test"},
                    "session_title": "Running QA Cargo Tests",
                }
            ),
            env=hook_env,
            text=True,
            capture_output=True,
            timeout=10,
            check=True,
        )
        dump_working = self.run_sym_json("pane.dump", "--pane", focused_pane, "--format", "json")
        self.check(
            "hook PreToolUse sets working state & detail",
            dump_working["agent"] == "working"
            and "Bash: cargo test" in dump_working["agent_detail"],
            str(dump_working),
        )

        # 5. Agent History discovery & agent.resume
        proj_dir = self.home / ".claude/projects/-tmp-qa-proj"
        proj_dir.mkdir(parents=True, exist_ok=True)
        session_id = "11111111-2222-3333-4444-555555555555"
        (proj_dir / f"{session_id}.jsonl").write_text(
            json.dumps(
                {
                    "type": "user",
                    "cwd": str(self.tmp),
                    "message": {"role": "user", "content": "Black-box QA Claude session"},
                }
            )
            + "\n"
        )
        hist = self.run_sym_json("agent.history", "--agent", "claude", "--limit", "10")
        sessions = hist["sessions"]
        self.check(
            "agent.history discovers seeded Claude session",
            any(s["id"] == session_id and s["title"] == "Black-box QA Claude session" for s in sessions),
            str(sessions),
        )

        resumed = self.run_sym_json(
            "agent.resume",
            "--agent",
            "claude",
            "--session",
            session_id,
            "--cwd",
            str(self.tmp),
            "--title",
            "QA Resumed Claude",
        )
        resumed_pane = resumed["pane"]
        self.check("agent.resume returns pane id", bool(resumed_pane), str(resumed))

        # 6. Remote box add/list/remove
        self.run_sym(
            "box.add",
            "--name",
            "qa-box",
            "--host",
            "user@example.invalid",
            "--port",
            "2222",
            "--ssh_config",
            "/tmp/qa-ssh-config",
        )
        boxes_json = self.run_sym_json("box.list")
        self.check(
            "box.list includes qa-box",
            any(b["name"] == "qa-box" for b in boxes_json),
            str(boxes_json),
        )
        self.check(
            "box.add persists ssh_config",
            any(b.get("ssh_config") == "/tmp/qa-ssh-config" for b in boxes_json),
            str(boxes_json),
        )
        box_id = next(b["id"] for b in boxes_json if b["name"] == "qa-box")

        # 6b. Remote endpoint profiles (list/use/remove/local) without SSH.
        self.remote_config.parent.mkdir()
        self.remote_config.parent.chmod(0o750)
        self.remote_config.write_text(
            json.dumps(
                {
                    "version": 1,
                    "active": "qa-build",
                    "endpoints": [
                        {
                            "name": "qa-build",
                            "host": "build.qa.invalid",
                            "remote_socket": "/home/qa/.symbiote/symd.sock",
                            "port": 2222,
                        },
                        {
                            "name": "qa-staging",
                            "host": "staging.qa.invalid",
                            "remote_socket": "/home/qa/.symbiote/symd.sock",
                        },
                    ],
                }
            )
        )
        listing = self.run_sym("remote", "list").stdout
        self.check(
            "remote list marks the active profile",
            "* qa-build" in listing and "qa-staging" in listing,
            listing,
        )
        with self.remote_config.open() as previous:
            self.run_sym("remote", "use", "qa-staging")
            self.check(
                "remote use preserves an existing reader's snapshot",
                json.load(previous)["active"] == "qa-build",
                "the open profile store changed during selection",
            )
        self.check(
            "remote use keeps the store private without changing its parent",
            self.remote_config.stat().st_mode & 0o777 == 0o600
            and self.remote_config.parent.stat().st_mode & 0o777 == 0o750,
            "unexpected profile file or directory permissions",
        )
        listing = self.run_sym("remote", "list").stdout
        self.check("remote use selects a profile", "* qa-staging" in listing, listing)
        missing = self.run_sym("remote", "use", "does-not-exist", expect_ok=False)
        self.check(
            "remote use rejects an unknown profile",
            missing.returncode != 0 and "no saved remote endpoint" in missing.stderr,
            missing.stderr,
        )
        conflict = self.run_sym(
            "remote", "setup", "--host", "h.invalid", "--box", box_id, expect_ok=False
        )
        self.check(
            "remote setup rejects --host with --box",
            conflict.returncode != 0 and "not both" in conflict.stderr,
            conflict.stderr,
        )
        self.run_sym("remote", "remove", "qa-build")
        listing = self.run_sym("remote", "list").stdout
        self.check("remote remove drops only that profile", "qa-build" not in listing and "qa-staging" in listing, listing)
        self.run_sym("remote", "local")
        listing = self.run_sym("remote", "list").stdout
        self.check(
            "remote local keeps profiles while clearing active",
            "qa-staging" in listing and "* " not in listing,
            listing,
        )
        self.run_sym("box.remove", "--box_id", box_id)

        # 7. SIGTERM persistence & automatic restore (spaces, tabs, theme, agent_session)
        self.stop_daemon_sigterm()
        self.check("state.json written on SIGTERM", self.state.is_file(), str(self.state))

        self.start_daemon()
        restored = self.run_sym_json("session.snapshot")
        restored_spaces = [s["name"] for s in restored["spaces"]]
        self.check("auto-restore preserves qa-space", "qa-space" in restored_spaces, str(restored_spaces))
        self.check(
            "auto-restore preserves theme",
            restored["theme"]["name"] == "tokyo-night",
            str(restored["theme"]["name"]),
        )
        restored_panes = [
            p
            for s in restored["spaces"]
            for t in s["tabs"]
            for p in t["panes"]
        ]
        self.check(
            "auto-restore preserves pane agent_session",
            any(
                (p.get("agent_session") or {}).get("session_id") == session_id
                for p in restored_panes
            ),
            str(restored_panes),
        )

        # 8. Clean SIGTERM shutdown removes socket
        self.stop_daemon_sigterm()
        self.check("SIGTERM removes socket", not self.socket.exists(), str(self.socket))
        print(f"\nALL {self.passed} BLACK-BOX QA CHECKS PASSED.")


def main() -> int:
    qa = BlackBoxQA()
    try:
        qa.run_all()
        return 0
    except QAFailure as err:
        print(f"\n{err}", file=sys.stderr)
        return 1
    finally:
        qa.cleanup()


if __name__ == "__main__":
    raise SystemExit(main())
