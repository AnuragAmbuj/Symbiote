---
title: The agentic terminal that remembers the work
description: "Symbiote is a native terminal workspace for macOS and Linux where persistent shells, coding agents, approval gates, and remote daemons share one manifest/v1 protocol."
permalink: /
section: terminal workspace
---

<div class="marketing-home">
  <section class="hero-wrap">
    <div class="hero-copy">
      <div class="hero-brand-row">
        <span class="eyebrow"><span class="status-dot"></span> v0.3.0 · macOS + Linux · MIT</span>
      </div>
      <h1>The terminal built for <span>people &amp; coding agents.</span></h1>
      <p class="hero-lead">Most terminals bolt AI onto a chat sidebar. Symbiote runs every space, split, scrollback buffer, approval gate, and remote daemon through one validated <code>manifest/v1</code> protocol — so your desktop window, the <code>sym</code> CLI, and every coding agent share the exact same live workspace.</p>
      <div class="actions">
        <a class="button primary" href="https://github.com/AnuragAmbuj/Symbiote/releases/tag/v0.3.0" target="_blank" rel="noopener">Download v0.3.0 <span aria-hidden="true">→</span></a>
        <a class="button" href="{{ '/installation/' | relative_url }}">Install guide</a>
        <a class="button" href="{{ '/commands/' | relative_url }}">CLI Reference</a>
      </div>
      <div class="hero-proof" aria-label="Product highlights">
        <span>Zero-loss daemon sessions</span>
        <span>Kitty CSI u + GPUI IME</span>
        <span>Protocol-level approval gates</span>
      </div>
    </div>

    <div class="hero-visual">
      <div class="visual-glow" aria-hidden="true"></div>
      <div class="shot-frame">
        <img src="{{ '/assets/screenshots/workspace.png' | relative_url }}" alt="Symbiote v0.3.0 workspace with mint-on-obsidian theme, project spaces, flat OpenCode-style tabs, split panes, and agent status indicators">
        <div class="shot-caption-bar">
          <span><span class="status-dot"></span> Mint-on-obsidian · live Metal/WGPU grid</span>
          <code>sym space.up</code>
        </div>
      </div>
    </div>
  </section>

  <section class="proof-strip" aria-label="Symbiote architecture pillars">
    <div>
      <strong>Daemon-owned state</strong>
      <span><code>symd</code> owns PTYs, scrollback, OSC 133 command spans, and named buffers. Closing the window never kills a shell.</span>
    </div>
    <div>
      <strong>Daily-driver terminal</strong>
      <span>Scrollback search (<code>⌘F</code>), OSC 8 &amp; path links (<code>⌘Click</code>), double/triple-click, Kitty CSI u, IME composition, and file drop.</span>
    </div>
    <div>
      <strong>Protocol-layer safety</strong>
      <span>Gate destructive <code>pane.send</code>, <code>pane.close</code>, and <code>box.connect</code> calls inside the Attention Inbox before bytes hit a PTY.</span>
    </div>
    <div>
      <strong>Local &amp; remote parity</strong>
      <span>Provision supervised remote <code>symd</code> + agent hooks over SSH from the CLI or right inside <strong>Settings → Servers</strong>.</span>
    </div>
  </section>

  <section id="features">
    <div class="section-head">
      <div>
        <span class="eyebrow">New in v0.3.0</span>
        <h2>Everything you expect from a terminal — plus an agent control plane.</h2>
      </div>
      <p>Built from the ground up around persistent daemon ownership, strict <code>manifest/v1</code> parity, and zero hidden UI-only paths.</p>
    </div>

    <div class="bento-grid">
      <article class="bento-card bento-wide">
        <span class="bento-kicker">01 / Policy &amp; Safety</span>
        <h3>Agent Action Policy &amp; Approval Gates</h3>
        <p>Toggle daemon-level gating with <code>approval.policy</code>. Read-only calls (<code>list</code>, <code>pane.dump</code>, <code>pane.search</code>) always flow freely; destructive commands (<code>rm -rf</code>, <code>git push --force</code>, <code>git reset --hard</code>), <code>pane.close</code>, and <code>box.connect</code> queue into the Attention Inbox for one-click <strong>Approve</strong> or <strong>Deny</strong>.</p>
        <div class="bento-meta">approval.{policy, list, approve, deny}</div>
      </article>

      <article class="bento-card">
        <span class="bento-kicker">02 / Search</span>
        <h3>Scrollback Search</h3>
        <p>Press <code>⌘F</code> / <code>Ctrl+Shift+F</code> for instant viewport match highlighting and full scrollback jumps backed by <code>pane.search</code> with context lines.</p>
        <div class="bento-meta">pane.search --context 2</div>
      </article>

      <article class="bento-card">
        <span class="bento-kicker">03 / Input &amp; IME</span>
        <h3>Kitty CSI u &amp; Native IME</h3>
        <p><code>Shift+Enter</code>, <code>Ctrl+Enter</code>, <code>Shift+Space</code>, and <code>Shift+Backspace</code> emit CSI u sequences for Claude Code, OpenCode, and Neovim — alongside GPUI <code>EntityInputHandler</code> preedit composition.</p>
        <div class="bento-meta">\x1b[13;2u · preedit overlay</div>
      </article>

      <article class="bento-card bento-wide">
        <span class="bento-kicker">04 / Orchestration</span>
        <h3>Git Worktree Spaces, Recipes &amp; Pane Handoff</h3>
        <p>Spin up isolated branch worktrees with <code>space.new --worktree feat/x</code>, declare reusable multi-pane environments in <code>.symbiote.toml</code> (<code>sym space.up</code>), and pass structured output between panes with <code>pane.handoff</code>.</p>
        <div class="bento-meta">space.new --worktree · space.up · pane.handoff</div>
      </article>

      <article class="bento-card">
        <span class="bento-kicker">05 / Telemetry</span>
        <h3>OSC 133 Command Blocks</h3>
        <p>Incremental prompt/command/exit-code scanning surfaces the last command summary in both the status bar and Attention Inbox cards, paired with <code>±N files</code> Git dirty badges.</p>
        <div class="bento-meta">OSC 133;A/B/C/D · git_dirty_count</div>
      </article>

      <article class="bento-card">
        <span class="bento-kicker">06 / Broadcast</span>
        <h3>Synchronized Panes</h3>
        <p>Toggle <code>SYNC ON</code> in the status bar (<code>tab.sync_panes</code>) to mirror keystrokes across every pane in a tab, or target explicit sets with <code>pane.broadcast</code>.</p>
        <div class="bento-meta">tab.sync_panes · pane.broadcast</div>
      </article>

      <article class="bento-card">
        <span class="bento-kicker">07 / Notifications</span>
        <h3>Bell Feedback &amp; OS Alerts</h3>
        <p><code>bell_mode</code> drives visual border flash and non-blocking system audio, while agent transitions to <em>NeedsInput</em>, <em>Done</em>, or <em>Failed</em> fire native macOS/Linux desktop notifications.</p>
        <div class="bento-meta">visual · audio · desktop notifications</div>
      </article>

      <article class="bento-card">
        <span class="bento-kicker">08 / Daily Ergonomics</span>
        <h3>Links, Selection, Drop &amp; Windows</h3>
        <p><code>⌘Click</code> / <code>Ctrl+Click</code> opens OSC 8 hyperlinks, URLs, and <code>file:line</code> paths. Double/triple-click selects words and lines, typing auto-snaps scrollback, Finder/Nautilus drops escape paths, and <code>⌘⇧N</code> opens concurrent windows.</p>
        <div class="bento-meta">OSC 8 · ExternalPaths · NewWindow</div>
      </article>
    </div>
  </section>

  <section id="product">
    <div class="section-head">
      <div>
        <span class="eyebrow">Three surfaces, one protocol</span>
        <h2>The window, the CLI, and every agent are equal clients.</h2>
      </div>
      <p>Every button, shortcut, script, and MCP tool invokes the same validated <code>manifest/v1</code> command on <code>symd</code>.</p>
    </div>

    <div class="demo-tabs" data-tabs>
      <div class="demo-tablist" role="tablist" aria-label="Symbiote surfaces">
        <button type="button" role="tab" aria-selected="true" aria-controls="surface-recipe" id="tab-recipe">.symbiote.toml</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="surface-policy" id="tab-policy" tabindex="-1">Approval Policy</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="surface-cli" id="tab-cli" tabindex="-1">tmux Parity CLI</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="surface-remote" id="tab-remote" tabindex="-1">Remote Daemon</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="surface-mcp" id="tab-mcp" tabindex="-1">Agents &amp; MCP</button>
      </div>
      <div class="demo-panel" role="tabpanel" id="surface-recipe" aria-labelledby="tab-recipe">
        <h3>Declarative workspace recipes for every repo.</h3>
        <p>Drop a <code>.symbiote.toml</code> in your repository and reconstruct the exact same multi-pane layout locally or on a remote daemon with <code>sym space.up</code>.</p>
        <pre><code>name = "api-dev"

[[tabs]]
title = "backend"
layout = "main-left"

[[tabs.panes]]
cmd = "cargo watch -x run"

[[tabs.panes]]
dir = "right"
cmd = "cargo test"</code></pre>
      </div>
      <div class="demo-panel" role="tabpanel" id="surface-policy" aria-labelledby="tab-policy" hidden>
        <h3>One-click approvals at the protocol boundary.</h3>
        <p>Turn on policy gating and review risky actions right in the Attention Inbox before they ever reach the PTY.</p>
        <pre><code>sym approval.policy --enabled true
sym approval.list
sym approval.approve --id apr-1
sym approval.deny --id apr-2</code></pre>
      </div>
      <div class="demo-panel" role="tabpanel" id="surface-cli" aria-labelledby="tab-cli" hidden>
        <h3>Every tmux workflow, reimagined for agents.</h3>
        <p>Direct exec with exit codes, context-aware scrollback search, layout presets, named snippet buffers, hooks, and live pipe streaming.</p>
        <pre><code>sym pane.split --dir right --cmd "cargo test" --remain_on_exit true
sym tab.layout --preset main-left
sym pane.search --pane pane-2 --query "error" --context 2
sym buffer.set --name stack --text "$(sym pane.dump --pane pane-2 --lines 30)"</code></pre>
      </div>
      <div class="demo-panel" role="tabpanel" id="surface-remote" aria-labelledby="tab-remote" hidden>
        <h3>Run <code>symd</code> directly on your build or GPU server.</h3>
        <p>Stage matching binaries, install a systemd user unit or launchd agent, and configure remote agent tooling from the CLI or by clicking <strong>Setup Agent</strong> in <strong>Settings → Servers</strong>.</p>
        <pre><code>sym remote setup --host build.example.com --name build --with-agent
sym remote use build
sym remote logs --lines 50</code></pre>
      </div>
      <div class="demo-panel" role="tabpanel" id="surface-mcp" aria-labelledby="tab-mcp" hidden>
        <h3>Zero-config stdio MCP server + shared hooks.</h3>
        <p>Connect Claude Code, Gemini CLI, OpenCode, Antigravity, Cursor, and Codex CLI in one click from <strong>Settings → Agents</strong>.</p>
        <pre><code>sym mcp                        # stdio JSON-RPC 2.0 MCP server
sym skill                      # generated Markdown skill
sym pane.handoff --from pane-1 --to pane-2 --lines 60</code></pre>
      </div>
    </div>
  </section>

  <section id="tmux-parity">
    <div class="section-head">
      <div>
        <span class="eyebrow">tmux → agentic manifest/v1</span>
        <h2>Full multiplexer surface, built for automation.</h2>
      </div>
      <p>Every command is validated by <code>manifest/v1</code>, exposed through <code>sym</code>, mirrored as an MCP tool, and safe to compose across local and remote daemons.</p>
    </div>
    <div class="parity-wrap">
      <table class="parity-table">
        <thead>
          <tr>
            <th>tmux concept</th>
            <th>Symbiote <code>manifest/v1</code></th>
            <th>What it unlocks</th>
          </tr>
        </thead>
        <tbody>
          <tr>
            <td><code>split-window &lt;cmd&gt;</code>, <code>remain-on-exit</code>, <code>respawn-pane</code></td>
            <td><code>--cmd</code>, <code>--env</code>, <code>--remain_on_exit</code>, <code>pane.respawn</code>, <code>exit_code</code></td>
            <td>Eliminates prompt-timing races and keeps exited panes open with exit codes and a one-click <strong>Respawn</strong> bar.</td>
          </tr>
          <tr>
            <td><code>copy-mode</code> &amp; scrollback search</td>
            <td><code>pane.search</code> (<code>case_sensitive</code>, <code>context</code>) + <code>⌘F</code> bar</td>
            <td>Search huge logs without blowing token budgets on <code>pane.dump</code>, with instant viewport match highlights.</td>
          </tr>
          <tr>
            <td><code>pipe-pane</code></td>
            <td><code>pane.pipe</code> / <code>pane.unpipe</code></td>
            <td>Stream raw PTY output directly to a file path without polling.</td>
          </tr>
          <tr>
            <td><code>synchronize-panes</code></td>
            <td><code>tab.sync_panes</code> / <code>pane.broadcast</code></td>
            <td>Run the same command across multiple panes or Remote Boxes simultaneously.</td>
          </tr>
          <tr>
            <td><code>select-layout</code> &amp; <code>rotate-window</code></td>
            <td><code>tab.layout</code> (<code>tiled</code>, <code>even-h</code>, <code>even-v</code>, <code>main-left</code>, <code>equalize</code>), <code>tab.rotate</code></td>
            <td>Orchestrator agents can spawn worker panes and arrange them in one call.</td>
          </tr>
          <tr>
            <td><code>break-pane</code> &amp; <code>join-pane</code></td>
            <td><code>pane.break</code> / <code>pane.join</code></td>
            <td>Promote noisy splits to their own tab or pull a live log beside an active pane.</td>
          </tr>
          <tr>
            <td><code>display-popup</code></td>
            <td><code>popup.open</code> / <code>popup.close</code></td>
            <td>Ephemeral floating overlays that dismiss cleanly without altering splits.</td>
          </tr>
          <tr>
            <td><code>monitor-activity</code> &amp; <code>monitor-silence</code></td>
            <td><code>pane.monitor</code> (<code>activity</code>, <code>silence_ms</code>)</td>
            <td>Track background builds and deploys with unseen-activity flags cleared on focus.</td>
          </tr>
          <tr>
            <td><code>set-buffer</code> / <code>paste-buffer</code></td>
            <td><code>buffer.{set,get,list,paste,delete}</code></td>
            <td>Named snippet stack for diffs and stack traces that never touches the OS clipboard.</td>
          </tr>
          <tr>
            <td><code>list-clients</code>, <code>detach-client</code>, <code>set-hook</code></td>
            <td><code>client.{list,detach}</code>, <code>hook.{add,list,remove}</code></td>
            <td>Audit/detach subscribers and trigger shell hooks on exit, activity, or <code>needs-input</code>.</td>
          </tr>
        </tbody>
      </table>
    </div>
  </section>

  <section>
    <div class="section-head">
      <div>
        <span class="eyebrow">Desktop tour</span>
        <h2>Rendered straight from the native Metal/WGPU shell.</h2>
      </div>
      <div class="section-aside">
        <p>Fresh v0.3.0 screenshots captured through the real renderer.</p>
        <a class="text-link" href="{{ '/settings/' | relative_url }}">Explore settings &amp; TOML <span>→</span></a>
      </div>
    </div>

    <div data-tabs>
      <div class="tour-tabs" role="tablist" aria-label="Application screenshots">
        <button type="button" role="tab" aria-selected="true" aria-controls="shot-workspace" id="tab-shot-workspace">Workspace</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="shot-split" id="tab-shot-split" tabindex="-1">Split Panes</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="shot-attention" id="tab-shot-attention" tabindex="-1">Attention Inbox</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="shot-servers" id="tab-shot-servers" tabindex="-1">Servers</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="shot-collapsed" id="tab-shot-collapsed" tabindex="-1">Collapsed</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="shot-terminal" id="tab-shot-terminal" tabindex="-1">Terminal &amp; Profiles</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="shot-appearance" id="tab-shot-appearance" tabindex="-1">Appearance</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="shot-typography" id="tab-shot-typography" tabindex="-1">Typography</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="shot-agents" id="tab-shot-agents" tabindex="-1">Agents</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="shot-shortcuts" id="tab-shot-shortcuts" tabindex="-1">Shortcuts</button>
      </div>
      <div class="tour-panel" role="tabpanel" id="shot-workspace" aria-labelledby="tab-shot-workspace">
        <img src="{{ '/assets/screenshots/workspace.png' | relative_url }}" alt="Symbiote workspace with mint-on-obsidian theme, project spaces, flat tabs, and split panes">
        <div class="tour-meta"><strong>Workspace View</strong><span>Spaces, tab groups, live agent borders, OSC 133 command pill, ±N Git dirty badge, and SYNC toggle.</span></div>
      </div>
      <div class="tour-panel" role="tabpanel" id="shot-split" aria-labelledby="tab-shot-split" hidden>
        <img src="{{ '/assets/screenshots/workspace-split.png' | relative_url }}" alt="Symbiote multi-pane split workspace">
        <div class="tour-meta"><strong>Split Panes &amp; Layouts</strong><span>4-way directional splits, draggable dividers, layout presets (tiled, even-h, even-v, main-left, equalize), and rotation.</span></div>
      </div>
      <div class="tour-panel" role="tabpanel" id="shot-attention" aria-labelledby="tab-shot-attention" hidden>
        <img src="{{ '/assets/screenshots/agent-attention.png' | relative_url }}" alt="Symbiote Attention Inbox with approval gates and agent state cards">
        <div class="tour-meta"><strong>Attention Inbox &amp; Approval Gates</strong><span>One-click Approve/Deny for policy-gated actions alongside NeedsInput/Failed panes and OSC 133 last-command summaries.</span></div>
      </div>
      <div class="tour-panel" role="tabpanel" id="shot-servers" aria-labelledby="tab-shot-servers" hidden>
        <img src="{{ '/assets/screenshots/settings-servers.png' | relative_url }}" alt="Symbiote Settings Servers tab with remote profiles and Setup Agent button">
        <div class="tour-meta"><strong>Settings → Servers</strong><span>Manage remote daemon profiles and run one-click Setup Agent provisioning over SSH.</span></div>
      </div>
      <div class="tour-panel" role="tabpanel" id="shot-collapsed" aria-labelledby="tab-shot-collapsed" hidden>
        <img src="{{ '/assets/screenshots/workspace-collapsed.png' | relative_url }}" alt="Symbiote with collapsed sidebar for maximum terminal width">
        <div class="tour-meta"><strong>Collapsed Rail</strong><span>Toggle labels with ⌘B / ⌘\ so your panes own the full window width.</span></div>
      </div>
      <div class="tour-panel" role="tabpanel" id="shot-terminal" aria-labelledby="tab-shot-terminal" hidden>
        <img src="{{ '/assets/screenshots/settings-terminal.png' | relative_url }}" alt="Terminal settings showing built-in profiles, cursor options, bell mode, and TOML reload">
        <div class="tour-meta"><strong>Terminal Customization &amp; Profiles</strong><span>Profiles, cursor style, bell mode (visual/audio), opacity, line height, Option-as-Alt, and config.toml hot reload.</span></div>
      </div>
      <div class="tour-panel" role="tabpanel" id="shot-appearance" aria-labelledby="tab-shot-appearance" hidden>
        <img src="{{ '/assets/screenshots/settings-appearance.png' | relative_url }}" alt="Appearance settings with bundled themes and WCAG contrast checks">
        <div class="tour-meta"><strong>Appearance &amp; WCAG Contrast</strong><span>Bundled and imported Ghostty-compatible themes with live AA/AAA contrast ratings.</span></div>
      </div>
      <div class="tour-panel" role="tabpanel" id="shot-typography" aria-labelledby="tab-shot-typography" hidden>
        <img src="{{ '/assets/screenshots/settings-typography.png' | relative_url }}" alt="Typography settings for monospace font family and point size">
        <div class="tour-meta"><strong>Typography</strong><span>Search installed monospace and Nerd Fonts with live preview cards.</span></div>
      </div>
      <div class="tour-panel" role="tabpanel" id="shot-agents" aria-labelledby="tab-shot-agents" hidden>
        <img src="{{ '/assets/screenshots/settings-agents.png' | relative_url }}" alt="Agent integration panel with one-click hook and MCP installer">
        <div class="tour-meta"><strong>Agent Setup</strong><span>One-click installation for lifecycle hooks, MCP server config, and generated skill docs.</span></div>
      </div>
      <div class="tour-panel" role="tabpanel" id="shot-shortcuts" aria-labelledby="tab-shot-shortcuts" hidden>
        <img src="{{ '/assets/screenshots/settings-shortcuts.png' | relative_url }}" alt="Keyboard shortcuts inspector inside Settings">
        <div class="tour-meta"><strong>Keyboard Shortcuts</strong><span>In-app reference for search, new windows, tab groups, 4-way splits, zoom, and pane navigation.</span></div>
      </div>
    </div>
  </section>

  <section class="getting-started">
    <div>
      <span class="eyebrow">Download v0.3.0</span>
      <h2>Ship faster across every pane and host.</h2>
      <p>Grab prebuilt bundles for macOS (Apple Silicon &amp; Intel) and Linux (Ubuntu x86-64 &amp; ARM64), or build directly from source.</p>
    </div>
    <div class="start-actions">
      <a class="button primary" href="https://github.com/AnuragAmbuj/Symbiote/releases/tag/v0.3.0" target="_blank" rel="noopener">Get v0.3.0 →</a>
      <a class="button" href="{{ '/installation/' | relative_url }}">Install guide</a>
      <a class="text-link" href="https://github.com/AnuragAmbuj/Symbiote" target="_blank" rel="noopener">Browse source on GitHub ↗</a>
    </div>
  </section>

  <section class="docs-index">
    <div class="section-head">
      <div>
        <span class="eyebrow">Documentation</span>
        <h2>Go deeper.</h2>
      </div>
      <p>Complete guides, configuration schemas, security notes, and the live searchable CLI manifest.</p>
    </div>
    <div class="docs-card-grid">
      <a href="{{ '/installation/' | relative_url }}"><small>GETTING STARTED</small><strong>Installation</strong><span>macOS, Ubuntu, and source builds →</span></a>
      <a href="{{ '/first-session/' | relative_url }}"><small>GETTING STARTED</small><strong>First session</strong><span>Hands-on tour of panes and splits →</span></a>
      <a href="{{ '/architecture/' | relative_url }}"><small>PRODUCT</small><strong>Architecture</strong><span>Daemon ownership and manifest/v1 →</span></a>
      <a href="{{ '/workspaces/' | relative_url }}"><small>PRODUCT</small><strong>Workspaces &amp; recipes</strong><span>.symbiote.toml, layouts, sync, piping →</span></a>
      <a href="{{ '/remote-boxes/' | relative_url }}"><small>PRODUCT</small><strong>Remote Boxes</strong><span>SSH hosts, keys &amp; Keychain relogin →</span></a>
      <a href="{{ '/remote-daemon/' | relative_url }}"><small>PRODUCT</small><strong>Remote daemon</strong><span>Supervise symd + agents over SSH →</span></a>
      <a href="{{ '/keyboard-shortcuts/' | relative_url }}"><small>GUIDE</small><strong>Keyboard shortcuts</strong><span>Search, CSI u, splits, new windows →</span></a>
      <a href="{{ '/settings/' | relative_url }}"><small>GUIDE</small><strong>Settings, profiles &amp; TOML</strong><span>Bell mode, themes, config.toml →</span></a>
      <a href="{{ '/agents/' | relative_url }}"><small>GUIDE</small><strong>Agents, MCP &amp; policy</strong><span>Approval gates, handoff, hooks →</span></a>
      <a href="{{ '/commands/' | relative_url }}"><small>REFERENCE</small><strong>CLI reference</strong><span>Live searchable manifest explorer →</span></a>
      <a href="{{ '/security/' | relative_url }}"><small>REFERENCE</small><strong>Security model</strong><span>Sockets, policy gates &amp; SSH trust →</span></a>
      <a href="{{ '/troubleshooting/' | relative_url }}"><small>HELP</small><strong>Troubleshooting</strong><span>Diagnose setup and daemon issues →</span></a>
    </div>
  </section>

  <footer class="marketing-footer">
    <a class="brand" href="{{ '/' | relative_url }}"><img src="{{ '/assets/symbiote.svg' | relative_url }}" width="26" height="26" alt=""><span>Symbiote</span></a>
    <span>v0.3.0 · Built by <a href="https://github.com/AnuragAmbuj" target="_blank" rel="noopener">Anurag Ambuj</a> &amp; <a href="https://chesster.in" target="_blank" rel="noopener">chesster.in</a> · MIT license.</span>
    <a href="https://github.com/AnuragAmbuj/Symbiote" target="_blank" rel="noopener">GitHub ↗</a>
  </footer>
</div>
