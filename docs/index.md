---
title: The agentic terminal that remembers the work
description: "Symbiote is a native terminal workspace for macOS and Linux where persistent shells, coding agents, approval gates, and remote daemons share one manifest/v1 protocol."
permalink: /
section: terminal workspace
---

<div class="marketing-home">
  <section class="pf-hero">
    <a class="pf-announce" href="https://github.com/AnuragAmbuj/Symbiote/releases/tag/v0.3.0" target="_blank" rel="noopener">
      <span>v0.3.0 · Matte UI, Changes dock &amp; manifest/v1 parity</span>
      <span aria-hidden="true">›</span>
    </a>
    <h1>The agentic terminal built for you and your agents.</h1>
    <p class="pf-hero-lead">Persistent shells, splits, approval gates, and remote daemons unified behind one validated <code>manifest/v1</code> protocol.</p>
    <div class="pf-cta-row">
      <a class="pf-btn-primary" href="https://github.com/AnuragAmbuj/Symbiote/releases/tag/v0.3.0" target="_blank" rel="noopener">Download v0.3.0</a>
      <a class="pf-btn-secondary" href="https://github.com/AnuragAmbuj/Symbiote" target="_blank" rel="noopener">Star on GitHub</a>
    </div>
    <p class="pf-os-note">Free &amp; open source · macOS &amp; Linux · MIT license</p>
    <div class="pf-hero-frame">
      <video autoplay loop muted playsinline preload="metadata" poster="{{ '/assets/screenshots/workspace.png' | relative_url }}" aria-label="Symbiote workspace demo showing spaces, command palette, splits, attention inbox, remote boxes, settings, and day theme">
        <source src="{{ '/assets/symbiote-demo.mp4' | relative_url }}" type="video/mp4">
        <img src="{{ '/assets/screenshots/workspace.png' | relative_url }}" alt="Symbiote workspace with matte elevated cards, minimal status dots, and agent sidebar">
      </video>
    </div>
  </section>

  <div class="pf-divider" aria-hidden="true"></div>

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

  <div class="pf-divider" aria-hidden="true"></div>

  <section id="product">
    <div class="section-head">
      <div>
        <span class="eyebrow">Built the right way</span>
        <h2>Three surfaces, one live protocol.</h2>
      </div>
      <p>Every button, shortcut, script, and MCP tool invokes the same validated <code>manifest/v1</code> command on <code>symd</code>.</p>
    </div>

    <div class="pf-accordion" data-accordion>
      <div class="pf-acc-list">
        <div class="pf-acc-item is-open">
          <button type="button" aria-expanded="true">
            <span>Approval Policy &amp; Safety</span>
            <span class="pf-acc-icon" aria-hidden="true">+</span>
          </button>
          <div class="pf-acc-body">
            <p>Read-only calls flow freely while destructive commands (<code>rm -rf</code>, <code>git push --force</code>), <code>pane.close</code>, and <code>box.connect</code> queue into the Attention Inbox before bytes hit a PTY.</p>
            <a href="{{ '/agents/' | relative_url }}">Read agents &amp; policy docs ›</a>
          </div>
        </div>
        <div class="pf-acc-item">
          <button type="button" aria-expanded="false">
            <span>Worktree Spaces &amp; Recipes</span>
            <span class="pf-acc-icon" aria-hidden="true">+</span>
          </button>
          <div class="pf-acc-body">
            <p>Spin up isolated Git worktrees with <code>space.new --worktree</code> and declare repeatable multi-pane environments in <code>.symbiote.toml</code> for local or remote daemons.</p>
            <a href="{{ '/workspaces/' | relative_url }}">Read workspace recipes docs ›</a>
          </div>
        </div>
        <div class="pf-acc-item">
          <button type="button" aria-expanded="false">
            <span>Remote Daemon Provisioning</span>
            <span class="pf-acc-icon" aria-hidden="true">+</span>
          </button>
          <div class="pf-acc-body">
            <p>Install a supervised remote <code>symd</code> and agent hooks over SSH from the CLI or right inside <strong>Settings → Servers</strong>, surviving lid-close and network drops.</p>
            <a href="{{ '/remote-daemon/' | relative_url }}">Read remote daemon docs ›</a>
          </div>
        </div>
      </div>

      <div class="pf-acc-preview">
        <div class="pf-acc-preview-panel">
          <span class="pf-acc-kicker">manifest/v1 · policy</span>
          <pre><code>sym approval.policy --enabled true
sym approval.list
sym approval.approve --id apr-1
sym approval.deny --id apr-2</code></pre>
        </div>
        <div class="pf-acc-preview-panel" hidden>
          <span class="pf-acc-kicker">.symbiote.toml · recipe</span>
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
        <div class="pf-acc-preview-panel" hidden>
          <span class="pf-acc-kicker">ssh · remote symd</span>
          <pre><code>sym remote setup --host build.example.com --name build --with-agent
sym remote use build
sym remote logs --lines 50</code></pre>
        </div>
      </div>
    </div>
  </section>

  <div class="pf-divider" aria-hidden="true"></div>

  <section id="under-the-hood">
    <div class="section-head">
      <div>
        <span class="eyebrow">Under the hood</span>
        <h2>Native, fast, and daemon-owned.</h2>
      </div>
      <p>Minimalist matte chrome built on Rust, GPU-accelerated rendering, and a clean client/daemon boundary.</p>
    </div>
    <div class="pf-arch-grid">
      <article class="pf-arch-card">
        <svg viewBox="0 0 180 74" fill="none" aria-hidden="true">
          <rect x="20" y="14" width="140" height="46" rx="8" stroke="rgba(255,255,255,0.14)" stroke-width="1.2"/>
          <path d="M40 37h64" stroke="rgba(255,255,255,0.35)" stroke-width="2" stroke-linecap="round"/>
          <path d="M40 46h38" stroke="#5eead4" stroke-width="2" stroke-linecap="round"/>
          <circle cx="140" cy="37" r="4" fill="#5eead4"/>
        </svg>
        <h3>Rust</h3>
        <p>Zero garbage collection, predictable memory footprint, and single-binary distribution for macOS and Linux.</p>
      </article>
      <article class="pf-arch-card">
        <svg viewBox="0 0 180 74" fill="none" aria-hidden="true">
          <rect x="18" y="12" width="44" height="50" rx="6" stroke="rgba(255,255,255,0.14)" stroke-width="1.2"/>
          <rect x="68" y="12" width="94" height="22" rx="6" stroke="#5eead4" stroke-width="1.2"/>
          <rect x="68" y="40" width="44" height="22" rx="6" stroke="rgba(255,255,255,0.14)" stroke-width="1.2"/>
          <rect x="118" y="40" width="44" height="22" rx="6" stroke="rgba(255,255,255,0.14)" stroke-width="1.2"/>
        </svg>
        <h3>GPUI</h3>
        <p>Hardware-accelerated Metal and WGPU grid rendering with native IME composition and crisp typography.</p>
      </article>
      <article class="pf-arch-card">
        <svg viewBox="0 0 180 74" fill="none" aria-hidden="true">
          <circle cx="90" cy="37" r="14" stroke="#5eead4" stroke-width="1.3"/>
          <circle cx="34" cy="22" r="5" fill="rgba(255,255,255,0.35)"/>
          <circle cx="34" cy="52" r="5" fill="rgba(255,255,255,0.35)"/>
          <circle cx="146" cy="37" r="5" fill="rgba(255,255,255,0.35)"/>
          <path d="M39 22l37 12M39 52l37-12M104 37h37" stroke="rgba(255,255,255,0.18)" stroke-width="1.2"/>
        </svg>
        <h3>symd</h3>
        <p>Owns PTYs, scrollback, OSC 133 spans, hooks, and buffers so closing any window never kills your work.</p>
      </article>
      <article class="pf-arch-card">
        <svg viewBox="0 0 180 74" fill="none" aria-hidden="true">
          <rect x="26" y="16" width="128" height="12" rx="4" stroke="rgba(255,255,255,0.14)" stroke-width="1.2"/>
          <rect x="26" y="33" width="128" height="12" rx="4" stroke="#5eead4" stroke-width="1.2"/>
          <rect x="26" y="50" width="90" height="12" rx="4" stroke="rgba(255,255,255,0.14)" stroke-width="1.2"/>
        </svg>
        <h3>manifest/v1</h3>
        <p>One typed command schema shared across the desktop app, the <code>sym</code> CLI, and the stdio MCP server.</p>
      </article>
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

  <section class="pf-closing">
    <img src="{{ '/assets/symbiote.svg' | relative_url }}" width="40" height="40" alt="">
    <h2>Have fun with Symbiote.</h2>
    <p>Persistent shells, calm matte cards, and one protocol for humans and coding agents.</p>
    <div class="pf-cta-row">
      <a class="pf-btn-primary" href="https://github.com/AnuragAmbuj/Symbiote/releases/tag/v0.3.0" target="_blank" rel="noopener">Download v0.3.0</a>
      <a class="pf-btn-secondary" href="{{ '/installation/' | relative_url }}">Install guide</a>
    </div>
  </section>

  <div class="pf-divider" aria-hidden="true"></div>

  <footer class="pf-footer">
    <div class="pf-footer-grid">
      <div class="pf-footer-col">
        <p>Product</p>
        <a href="{{ '/' | relative_url }}#features">Features</a>
        <a href="{{ '/workspaces/' | relative_url }}">Workspaces &amp; recipes</a>
        <a href="{{ '/remote-daemon/' | relative_url }}">Remote daemon</a>
        <a href="{{ '/installation/' | relative_url }}">Download</a>
      </div>
      <div class="pf-footer-col">
        <p>Docs</p>
        <a href="{{ '/architecture/' | relative_url }}">Architecture</a>
        <a href="{{ '/agents/' | relative_url }}">Agents &amp; policy</a>
        <a href="{{ '/commands/' | relative_url }}">CLI reference</a>
        <a href="{{ '/security/' | relative_url }}">Security model</a>
      </div>
      <div class="pf-footer-col">
        <p>Project</p>
        <a href="https://github.com/AnuragAmbuj/Symbiote" target="_blank" rel="noopener">GitHub ↗</a>
        <a href="https://github.com/AnuragAmbuj/Symbiote/releases" target="_blank" rel="noopener">Releases ↗</a>
        <a href="https://github.com/AnuragAmbuj/Symbiote/issues" target="_blank" rel="noopener">Issues ↗</a>
      </div>
    </div>
    <div class="pf-footer-bottom">
      <span>v0.3.0 · Built by <a href="https://anuragambuj.com" target="_blank" rel="noopener">Anurag Ambuj</a> &amp; <a href="https://chesster.in" target="_blank" rel="noopener">chesster.in</a> · MIT license.</span>
      <span>macOS &amp; Linux</span>
    </div>
  </footer>
</div>
