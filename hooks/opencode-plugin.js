/**
 * Symbiote status bridge for OpenCode.
 *
 * Forwards OpenCode lifecycle events to `hooks/sym-agent-hook.sh`, which reports
 * `agent.status` to the Symbiote daemon. Symbiote's "Connect Detected Agents"
 * action copies this file to `~/.config/opencode/plugins/symbiote.js`, where
 * OpenCode loads it automatically.
 *
 * Supports both plugin APIs from one entrypoint:
 * - OpenCode 1.18.29+ calls `server()` and uses the returned hooks.
 * - OpenCode 2 reads `id` and `setup(ctx)`.
 *
 * The adapter is inert outside Symbiote: if neither a Symbiote pane/socket is in
 * the environment nor an explicit pane is configured, it does nothing, and any
 * missing hook or `sym` binary is ignored so OpenCode is never interrupted.
 *
 * Optional plugin options: { pane, socket, hookScript }. The same values can be
 * supplied with SYMBIOTE_PANE_ID, SYMBIOTE_SOCKET and SYMBIOTE_HOOK_SCRIPT.
 */

import { spawn } from "node:child_process"
import { existsSync, readFileSync } from "node:fs"
import os from "node:os"
import path from "node:path"

let lastReport = ""

function optionsFrom(value) {
  return value && typeof value === "object" ? value : {}
}

function resolveHookScript(options) {
  const explicit = options.hookScript || process.env.SYMBIOTE_HOOK_SCRIPT
  if (explicit) return explicit
  const installed = path.join(os.homedir(), ".symbiote", "hooks", "sym-agent-hook.sh")
  return existsSync(installed) ? installed : null
}

function insideSymbiote(options) {
  return Boolean(
    options.pane ||
      process.env.SYMBIOTE_PANE_ID ||
      process.env.SYMBIOTE_SOCKET ||
      process.env.TERM_PROGRAM === "Symbiote",
  )
}

function send(options, state, detail, title) {
  const hook = resolveHookScript(options)
  if (!hook || !insideSymbiote(options)) return

  const text = detail == null ? "" : String(detail)
  const titleText = title == null ? "" : String(title).trim()
  const key = `${state}\u0000${text}\u0000${titleText}`
  if (key === lastReport) return
  lastReport = key

  const args = ["--state", state]
  if (text) args.push("--detail", text)
  if (titleText) args.push("--title", titleText)
  if (options.pane) args.push("--pane", String(options.pane))
  if (options.socket) args.push("--socket", String(options.socket))

  try {
    const child = spawn(hook, args, {
      stdio: "ignore",
      detached: true,
      env: process.env,
    })
    child.on("error", () => {})
    child.unref()
  } catch {
    // Never surface adapter failures to OpenCode.
  }
}

function summarize(input) {
  if (!input || typeof input !== "object") return ""
  const value =
    input.command ??
    input.filePath ??
    input.filepath ??
    input.path ??
    input.pattern ??
    input.query ??
    input.description ??
    input.url
  if (Array.isArray(value)) return value.join(" ").replace(/\s+/g, " ").trim()
  if (typeof value === "string") return value.replace(/\s+/g, " ").trim()
  return ""
}

function toolDetail(tool, input) {
  const name = tool || "tool"
  const summary = summarize(input)
  return summary ? `${name}: ${summary}` : name
}

function errorText(error) {
  if (!error) return "session error"
  if (typeof error === "string") return error
  return (
    error.message ||
    error.name ||
    (error.data && error.data.message) ||
    "session error"
  )
}

function mapEvent(event) {
  if (!event || typeof event !== "object") return null
  const props = event.properties ?? event.data ?? {}
  switch (event.type) {
    case "session.created":
      return {
        state: "idle",
        detail: "ready",
        title: props.info?.title ?? props.title,
      }
    case "session.resuming":
      return {
        state: "working",
        detail: "resuming",
        title: props.info?.title ?? props.title,
      }
    case "session.resumed":
      return {
        state: "idle",
        detail: "resumed",
        title: props.info?.title ?? props.title,
      }
    case "session.updated":
      return props.info?.title
        ? { state: "working", detail: "active", title: props.info.title }
        : null
    case "session.idle":
      return { state: "done", detail: "finished" }
    case "session.error":
      return {
        state: "failed",
        detail: errorText(props.error ?? event.error),
      }
    case "session.status": {
      const status = props.status?.type ?? props.status
      if (status === "busy") return { state: "working", detail: "working" }
      if (status === "retry") return { state: "working", detail: "retrying" }
      if (status === "idle") return { state: "done", detail: "finished" }
      return null
    }
    case "session.execution.started":
    case "session.step.started":
      return { state: "working", detail: "thinking" }
    case "session.execution.succeeded":
      return { state: "done", detail: "finished" }
    case "session.execution.failed":
      return {
        state: "failed",
        detail: errorText(props.error ?? event.error),
      }
    case "session.execution.interrupted":
      return { state: "idle", detail: "interrupted" }
    case "session.tool.called":
      return {
        state: "working",
        detail: toolDetail(props.tool ?? props.name, props.input ?? props.args),
      }
    case "session.tool.success":
      return { state: "working", detail: `ran ${props.tool ?? props.name ?? "tool"}` }
    case "session.tool.failed":
      return {
        state: "failed",
        detail: `${props.tool ?? props.name ?? "tool"}: ${errorText(props.error)}`,
      }
    case "session.retry.scheduled":
      return { state: "working", detail: "retrying" }
    case "session.compaction.started":
      return { state: "working", detail: "compacting" }
    case "session.compaction.ended":
      return { state: "working", detail: "compacted" }
    case "session.compaction.failed":
      return {
        state: "failed",
        detail: errorText(props.error ?? event.error),
      }
    case "session.renamed":
      return props.title ? { state: "working", detail: "active", title: props.title } : null
    case "permission.asked":
    case "permission.updated":
      return {
        state: "needs-input",
        detail: props.title || props.permission || props.type || "needs approval",
      }
    case "permission.replied":
      return { state: "working", detail: "resumed" }
    case "session.compacted":
      return { state: "working", detail: "compacted" }
    default:
      return null
  }
}

function loadSymbioteSkill() {
  const candidates = [
    path.join(os.homedir(), ".config", "opencode", "skills", "symbiote-terminal", "SKILL.md"),
    path.join(os.homedir(), ".agents", "skills", "symbiote-terminal", "SKILL.md"),
  ]
  for (const file of candidates) {
    try {
      if (existsSync(file)) return readFileSync(file, "utf8")
    } catch {
      // Ignore unreadable skill files.
    }
  }
  return null
}

function v1Hooks(options) {
  return {
    "experimental.chat.system.transform": async (_input, output) => {
      if (!insideSymbiote(options) || !Array.isArray(output?.system)) return
      const skill = loadSymbioteSkill()
      if (skill && !output.system.some((entry) => String(entry).includes("name: symbiote-terminal"))) {
        output.system.push(skill)
      }
    },
    "chat.message": async () => send(options, "working", "thinking"),
    "tool.execute.before": async (input) =>
      send(options, "working", toolDetail(input?.tool, input?.args ?? input?.input)),
    "tool.execute.after": async (input, output) => {
      const failure = output?.metadata?.error
      if (failure) {
        send(
          options,
          "failed",
          `${toolDetail(input?.tool, input?.args)}: ${errorText(failure)}`,
        )
      } else {
        send(options, "working", `ran ${input?.tool ?? "tool"}`)
      }
    },
    "permission.ask": async (input) =>
      send(
        options,
        "needs-input",
        input?.title || input?.permission || input?.type || "needs approval",
      ),
    event: async ({ event } = {}) => {
      if (String(event?.type ?? "").startsWith("tool.execute.")) return
      const mapped = mapEvent(event)
      if (mapped) send(options, mapped.state, mapped.detail, mapped.title)
    },
  }
}

export default {
  id: "symbiote",

  // OpenCode 2 entrypoint.
  async setup(ctx) {
    const options = optionsFrom(ctx?.options)

    if (ctx?.session?.hook) {
      await ctx.session.hook("prompt", () => {
        send(options, "working", "thinking")
      })
    }

    if (ctx?.tool?.hook) {
      await ctx.tool.hook("execute.before", (event) => {
        send(options, "working", toolDetail(event?.tool, event?.input))
      })

      await ctx.tool.hook("execute.after", (event) => {
        if (event?.status === "error") {
          send(
            options,
            "failed",
            `${event?.tool ?? "tool"}: ${errorText(event?.error)}`,
          )
        } else {
          send(options, "working", `ran ${event?.tool ?? "tool"}`)
        }
      })
    }

    const controller = new AbortController()
    void (async () => {
      if (!ctx?.event?.subscribe) return
      for await (const event of ctx.event.subscribe({ signal: controller.signal })) {
        const mapped = mapEvent(event)
        if (mapped) send(options, mapped.state, mapped.detail, mapped.title)
      }
    })().catch(() => {})

    return () => controller.abort()
  },

  // OpenCode 1 entrypoint (object form, 1.18.29 and newer).
  async server(_input, options) {
    return v1Hooks(optionsFrom(options))
  },
}
