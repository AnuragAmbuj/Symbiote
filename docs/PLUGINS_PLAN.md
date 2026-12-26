# Symbiote Plugins, Extensions & Monetization Plan

> **Status:** Draft for discussion — no implementation started yet.

## Why Symbiote Is Well-Positioned for Plugins

Symbiote already routes every action through one typed boundary:

- **`manifest/v1`** — validated command schema shared across `sym-ui`, `sym` CLI, and stdio MCP.
- **`symd`** — daemon-owned state, PTYs, scrollback, lifecycle hooks (`on-pane-exited`, `on-agent-needs-input`, `on-pane-activity`), and `approval.policy` gates.
- **Native UI surfaces** — right-hand dock (`Changes | Files`), floating popups (`popup.open`), viewer panes (`image.open`), status bar, and sidebar badges.
- **Remote daemon parity** — plugins hosted in `symd` automatically work identically on local and remote hosts.

---

## Architecture (3 Progressive Tiers)

### Tier 1 — Process / Manifest Plugins (MVP)

A plugin lives in `~/.config/symbiote/plugins/<id>/` containing a `plugin.toml` manifest and an executable (Rust, Go, Python, Node, or shell).

```toml
id = "acme.pr-review"
name = "PR Review Dock"
version = "0.1.0"
description = "Review diffs and post inline PR comments beside agent panes"
entrypoint = "bin/pr-review"
permissions = ["pty:read", "ui:dock", "ui:popup", "net:api.github.com"]
```

Capabilities:
- **Custom commands:** registers `ext.<plugin>.<cmd>` into `symd`, automatically exposed to `sym` CLI, Command Palette (`⌘K`), and MCP.
- **Event hooks:** subscribes to `on-pane-exited`, `on-agent-needs-input`, `on-pane-activity`, `on-space-created`.
- **UI contribution points (terminal-wide):**
  - Right-hand **dock tab** (alongside `Changes | Files`).
  - **Floating popup** (`popup.open`).
  - **Custom viewer pane** (same pattern as `image.open` — SVGs, CSV tables, JSON trees, PDFs, Markdown/Mermaid).
  - **Status bar & sidebar items** (compact monochrome chips/dots).
- **Proposed `manifest/v1` surface:** `plugin.{list,install,enable,disable,remove,info}` + `sym plugin ...` CLI.

### Tier 2 — Sandboxed WASM Runtime

Optional `wasm32-wasip1` host (e.g., `wasmtime`) inside `symd`:
- Enforces explicit capability grants declared in `plugin.toml` (`pty:read`, `pty:write`, `fs:workspace`, `net:<host>`, `ui:dock`, `ui:popup`).
- Ties directly into `approval.policy` so destructive or privileged actions queue for user approval.
- Single `.wasm` artifact runs across macOS, Linux, ARM64, and x86-64.

### Tier 3 — Remote Daemon & Team Parity

- Plugins installed on a remote `symd` expose the same commands, hooks, and UI surfaces to every connected client with zero duplicated client setup.

---

## High-Value Terminal-Wide Plugin Ideas

- **Rich Asset Viewers:** Markdown, Mermaid, SVG, CSV, JSON tree, PDF viewer panes (extending `image.open`).
- **PR & Issue Review Dock:** Diff review, inline comments, checks, and merge controls beside agent panes.
- **Agent Orchestrators:** Multi-agent playbooks, token/cost trackers, eval dashboards.
- **DevOps / Cloud Panels:** Kubernetes pod logs, Docker stats, SSH tunnel manager, Terraform approval gates.
- **Theme & Layout Packs:** Curated `.symbiote.toml` recipes and minimalist monochrome themes.

---

## Security & Trust Model

- Capability permissions reviewed at install time and displayed in **Settings → Plugins**.
- Destructive host calls remain subject to `approval.policy`.
- Process plugins run as unprivileged user subprocesses; Tier 2 WASM plugins run fully sandboxed with explicit host imports.
- Signed manifests (Ed25519) for marketplace verification and offline license checks (no phone-home required).

---

## Monetization Routes (MIT Open Core)

| Route | How it works | Revenue model |
| :--- | :--- | :--- |
| **Plugin Marketplace** | Curated free community + paid pro plugins. Offline-verifiable Ed25519 license tokens validated locally in `symd`. | **80/20 or 85/15** revenue share on paid plugins |
| **Symbiote Pro / Cloud** | Keep local terminal, `symd`, `manifest/v1`, and plugin SDK MIT/free. Charge for encrypted workspace sync, zero-config remote relay tunnels, and cloud recipe/history backup. | **\$8–\$15/mo** individual, **\$15–\$25/seat** team |
| **Enterprise Governance** | Private internal plugin registry, signed org-wide `approval.policy` packs (audit logs/SOC2), SSO/SAML, air-gapped builds, and SLA support. | Annual team/enterprise contracts |

**Recommended strategy:** **Open Core (MIT) + Marketplace + Team/Cloud** — free core maximizes adoption, Marketplace builds an ecosystem without lock-in, and Cloud/Team drives predictable recurring revenue.

---

## Open Questions to Discuss

1. **First-party vs. third-party focus:** Should we ship 2–3 killer first-party plugins alongside Tier 1 (e.g., PR Review, JSON/CSV viewer, Token Tracker) to set the design bar?
2. **UI rendering contract for plugins:** Structured JSON/declarative schema (keeps matte minimalist consistency and works over remote daemons) vs. HTML/WebView?
3. **Distribution & install:** Local path + GitHub Releases + registry URL in v1, or wait for a hosted marketplace?
4. **Pricing & licensing:** Launch free-only marketplace first to grow catalog, or support paid Ed25519 licenses from day one?
5. **CLI & SDK:** Ship a tiny `sym-plugin-sdk` crate + starter template for Rust and TypeScript/Python?
