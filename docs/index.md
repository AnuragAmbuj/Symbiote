---
title: A terminal that remembers the work
description: "Symbiote is a native terminal workspace where persistent shells outlive the window and people, agents, and remote servers share one command surface."
permalink: /
section: terminal workspace
---

<div class="marketing-home">
  <section class="hero-wrap">
    <div class="hero-copy">
      <div class="hero-brand-row">
        <span class="eyebrow"><span class="status-dot"></span> v0.2.1 · macOS + Linux · MIT</span>
      </div>
      <h1>The terminal that <span>remembers the work.</span></h1>
      <p class="hero-lead">Symbiote keeps your spaces, Safari-style tab groups, real pseudo-terminals, and agent state alive inside a background daemon. Reopen the desktop app anytime, script it from the CLI, or run the workspace on a remote host over SSH.</p>
      <div class="actions">
        <a class="button primary" href="{{ '/installation/' | relative_url }}">Download Symbiote <span aria-hidden="true">→</span></a>
        <a class="button" href="{{ '/first-session/' | relative_url }}">Read the tour</a>
        <a class="button" href="{{ '/commands/' | relative_url }}">CLI Reference</a>
      </div>
      <div class="hero-proof" aria-label="Product facts">
        <span>One versioned manifest for UI, CLI &amp; MCP</span>
        <span>Real PTYs &amp; shell completions</span>
        <span>Profiles + TOML config</span>
      </div>
    </div>

    <div class="hero-visual">
      <div class="visual-glow" aria-hidden="true"></div>
      <div class="shot-frame">
        <img src="{{ '/assets/screenshots/workspace.png' | relative_url }}" alt="Symbiote workspace with project spaces, color-coded tab groups, split terminal panes, and agent badges">
        <div class="shot-caption-bar">
          <span><span class="status-dot"></span> Daemon owns the panes · UI paints live state</span>
          <code>sym agent.status</code>
        </div>
      </div>
    </div>
  </section>

  <section class="proof-strip" aria-label="Symbiote principles">
    <div>
      <strong>Persistent</strong>
      <span>Shells, splits, and scrollback live in <code>symd</code>, not inside a disposable GUI window.</span>
    </div>
    <div>
      <strong>Native</strong>
      <span>Real PTYs, native Keychain SSH secrets, Tab shell completion, and Liquid Glass chrome.</span>
    </div>
    <div>
      <strong>Agent-ready</strong>
      <span>MCP, CLI, and Claude/OpenCode hooks share one validated <code>manifest/v1</code> protocol.</span>
    </div>
    <div>
      <strong>Configurable</strong>
      <span>Switch built-in profiles in Settings or declare shells, env vars, and custom presets in <code>config.toml</code>.</span>
    </div>
  </section>

  <section id="product">
    <div class="section-head">
      <div>
        <span class="eyebrow">Three surfaces, one workspace</span>
        <h2>The window, the CLI, and an agent are equal clients.</h2>
      </div>
      <p>There is no privileged hidden path. Every action passes through the daemon's validated command manifest—whether triggered by a click, a shell script, or an MCP tool.</p>
    </div>

    <div class="demo-tabs" data-tabs>
      <div class="demo-tablist" role="tablist" aria-label="Symbiote surfaces">
        <button type="button" role="tab" aria-selected="true" aria-controls="surface-gui" id="tab-gui">Desktop App</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="surface-cli" id="tab-cli" tabindex="-1">CLI</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="surface-agent" id="tab-agent" tabindex="-1">Agents &amp; MCP</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="surface-remote" id="tab-remote" tabindex="-1">Remote Daemon</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="surface-config" id="tab-config" tabindex="-1">Profiles &amp; TOML</button>
      </div>
      <div class="demo-panel" role="tabpanel" id="surface-gui" aria-labelledby="tab-gui">
        <h3>A native workspace with Liquid Glass chrome and tab groups.</h3>
        <p>Project Spaces on the left, Chrome-style color-coded pill tab groups, four-way split panes, a <kbd>⌘K</kbd> command palette, and a dedicated native Settings window. Closing the window never stops a shell.</p>
        <a class="text-link" href="{{ '/first-session/' | relative_url }}">Open the first-session guide <span>→</span></a>
      </div>
      <div class="demo-panel" role="tabpanel" id="surface-cli" aria-labelledby="tab-cli" hidden>
        <h3>Every UI capability is scriptable from the terminal.</h3>
        <p>Inspect panes, send input, wait for regex patterns, manage tab groups, switch themes, or hot-reload configuration. Output stays clean for humans and JSON-ready with <code>--json</code>.</p>
        <pre><code>sym list
sym pane.dump --pane pane-2 --lines 40
sym pane.send --pane pane-2 --text 'cargo test'
sym pane.wait --pane pane-2 --pattern 'test result' --timeout_ms 60000</code></pre>
      </div>
      <div class="demo-panel" role="tabpanel" id="surface-agent" aria-labelledby="tab-agent" hidden>
        <h3>Agents report attention, not just noisy logs.</h3>
        <p>One-click hook setup wires Claude Code, Codex, OpenCode, and MCP into the shared <code>agent.status</code> command so the Attention Inbox surfaces <em>working</em>, <em>done</em>, <em>failed</em>, or <em>needs-input</em> right next to the pane.</p>
        <pre><code>sym agent.status --pane pane-2 \
  --state needs-input \
  --detail 'Approve the database migration?'</code></pre>
      </div>
      <div class="demo-panel" role="tabpanel" id="surface-remote" aria-labelledby="tab-remote" hidden>
        <h3>Run the daemon directly on your build or GPU server.</h3>
        <p><code>sym remote setup</code> stages matching <code>symd</code> and <code>sym</code> binaries, installs a supervised systemd user unit or launchd agent, writes optional server-side agent files, and forwards its Unix socket over OpenSSH with no open public ports. Saved profiles appear in <strong>Settings → Servers</strong>.</p>
        <pre><code>sym remote setup --host build.example.com --name build --with-agent
sym remote list
sym remote use build
sym remote logs --lines 50</code></pre>
      </div>
      <div class="demo-panel" role="tabpanel" id="surface-config" aria-labelledby="tab-config" hidden>
        <h3>Profiles in Settings, full power-user overrides in <code>config.toml</code>.</h3>
        <p>Apply presets like <em>Compact</em>, <em>Presentation</em>, <em>High Contrast</em>, or <em>Liquid Glass</em> in one click, or configure <code>shell</code>, <code>shell_args</code>, <code>cwd</code>, <code>[terminal.env]</code>, and custom <code>[profiles.&lt;name&gt;]</code> blocks in <code>~/.config/symbiote/config.toml</code>.</p>
        <pre><code>[terminal]
shell = "/bin/zsh"
cwd = "~/Developer"
background_opacity = 0.92
bold_is_bright = true
option_as_alt = true</code></pre>
      </div>
    </div>
  </section>

  <section>
    <div class="section-head">
      <div>
        <span class="eyebrow">Try the command surface</span>
        <h2>See what the daemon actually reports.</h2>
      </div>
      <p>Representative outputs from a live <code>symd</code> workspace. Plain text for humans, structured JSON on demand with <code>--json</code>.</p>
    </div>
    <div class="term-chips" aria-label="Choose a terminal transcript">
      <button type="button" class="term-chip" data-term-demo="list" aria-pressed="true">sym list</button>
      <button type="button" class="term-chip" data-term-demo="split" aria-pressed="false">split + wait</button>
      <button type="button" class="term-chip" data-term-demo="agent" aria-pressed="false">agent attention</button>
      <button type="button" class="term-chip" data-term-demo="remote" aria-pressed="false">remote setup</button>
    </div>
    <div class="interactive-term">
      <div class="term-bar"><i></i><i></i><i></i><b>sym · local daemon</b></div>
      <pre data-terminal-output aria-live="polite"></pre>
    </div>
  </section>

  <section>
    <div class="section-head">
      <div>
        <span class="eyebrow">Stay in flow</span>
        <h2>Built for long-lived engineering work.</h2>
      </div>
      <p>Software work spans builds, remote hosts, and AI coding sessions. Symbiote keeps all of it organized in one persistent home.</p>
    </div>
    <div class="story-grid">
      <article class="story-card story-card-wide">
        <div>
          <div class="story-number">01 / PERSISTENT SESSIONS</div>
          <h3>Close the window. Keep the work.</h3>
          <p><code>symd</code> owns your pseudo-terminals and scrollback history. Quit or reopen the GUI anytime—or let <code>sym</code> auto-start the daemon when you invoke a command.</p>
          <a class="text-link" href="{{ '/architecture/' | relative_url }}">Understand the daemon model <span>→</span></a>
        </div>
        <div class="mini-terminal" aria-hidden="true">
          <span class="mini-top"><i></i><i></i><i></i><b>api · tests</b></span>
          <code><em>~/work/api</em> $ cargo test<br>running 65 tests...<br><strong>test result: ok</strong><br><em>~/work/api</em> $ <span class="cursor"></span></code>
        </div>
      </article>
      <article class="story-card">
        <div class="story-number">02 / SHARED CONTEXT</div>
        <h3>People and agents, same workspace.</h3>
        <p>Your agent reads the same terminal grid, sends input through the PTY, and surfaces blockers in the Attention Inbox—never hidden in a disconnected chat log.</p>
        <a class="text-link" href="{{ '/agents/' | relative_url }}">Explore agent integration <span>→</span></a>
      </article>
      <article class="story-card">
        <div class="story-number">03 / REAL ENVIRONMENT</div>
        <h3>Your shell stays your shell.</h3>
        <p>Every pane allocates a real PTY with native Tab completion, dotfiles, SSH agent forwarding, and custom environment variables from <code>config.toml</code>.</p>
        <a class="text-link" href="{{ '/workspaces/' | relative_url }}">See how workspaces fit together <span>→</span></a>
      </article>
    </div>
  </section>

  <section>
    <div class="section-head">
      <div>
        <span class="eyebrow">Designed for focus</span>
        <h2>Tour the desktop application.</h2>
      </div>
      <div class="section-aside">
        <p>Inspect every workspace view and the native Settings window.</p>
        <a class="text-link" href="{{ '/settings/' | relative_url }}">Explore settings, profiles &amp; TOML <span>→</span></a>
      </div>
    </div>

    <div data-tabs>
      <div class="tour-tabs" role="tablist" aria-label="Application screenshots">
        <button type="button" role="tab" aria-selected="true" aria-controls="shot-workspace" id="tab-shot-workspace">Workspace</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="shot-collapsed" id="tab-shot-collapsed" tabindex="-1">Collapsed</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="shot-terminal" id="tab-shot-terminal" tabindex="-1">Terminal &amp; Profiles</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="shot-appearance" id="tab-shot-appearance" tabindex="-1">Appearance</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="shot-typography" id="tab-shot-typography" tabindex="-1">Typography</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="shot-agents" id="tab-shot-agents" tabindex="-1">Agents</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="shot-shortcuts" id="tab-shot-shortcuts" tabindex="-1">Shortcuts</button>
      </div>
      <div class="tour-panel" role="tabpanel" id="shot-workspace" aria-labelledby="tab-shot-workspace">
        <img src="{{ '/assets/screenshots/workspace.png' | relative_url }}" alt="Symbiote workspace with project spaces, color-coded tab groups, and live terminal">
        <div class="tour-meta"><strong>Workspace View</strong><span>Project spaces, Chrome-style color tab groups, agent priorities, and Remote Boxes.</span></div>
      </div>
      <div class="tour-panel" role="tabpanel" id="shot-collapsed" aria-labelledby="tab-shot-collapsed" hidden>
        <img src="{{ '/assets/screenshots/workspace-collapsed.png' | relative_url }}" alt="Symbiote with collapsed sidebar for maximum terminal width">
        <div class="tour-meta"><strong>Collapsed Rail</strong><span>Hide labels with ⌘B / ⌘\ so the terminal panes take center stage.</span></div>
      </div>
      <div class="tour-panel" role="tabpanel" id="shot-terminal" aria-labelledby="tab-shot-terminal" hidden>
        <img src="{{ '/assets/screenshots/settings-terminal.png' | relative_url }}" alt="Terminal settings showing built-in profiles, cursor options, opacity, and TOML reload">
        <div class="tour-meta"><strong>Terminal Customization &amp; Profiles</strong><span>One-click presets, opacity, line height, Option-as-Alt, copy-on-select, and config.toml hot reload.</span></div>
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
        <div class="tour-meta"><strong>Keyboard Shortcuts</strong><span>In-app reference for tab groups, 4-way splits, zoom, and pane navigation.</span></div>
      </div>
    </div>
  </section>

  <section>
    <div class="section-head">
      <div>
        <span class="eyebrow">Local, SSH-backed, or fully remote</span>
        <h2>Choose where the daemon lives.</h2>
      </div>
      <p>Use Remote Boxes for SSH shells under your local daemon, or Remote Daemon mode to run <code>symd</code> directly on a remote host over OpenSSH.</p>
    </div>
    <div class="flow-toggle" role="group" aria-label="Choose a connection model">
      <button type="button" data-flow="local" aria-pressed="true">Local daemon</button>
      <button type="button" data-flow="boxes" aria-pressed="false">Remote Boxes</button>
      <button type="button" data-flow="remote" aria-pressed="false">Remote daemon</button>
    </div>
    <div class="flow-stage" data-flow-stage>
      <div class="flow-row" data-flow-clients>
        <div class="flow-box">Desktop UI</div>
        <div class="flow-box">sym CLI</div>
        <div class="flow-box">Agents / MCP</div>
      </div>
      <div class="flow-arrow" data-flow-wire>manifest/v1 · local Unix socket</div>
      <div class="flow-box accent" data-flow-daemon><strong>symd</strong> · spaces, tabs, panes, PTYs</div>
      <div class="flow-arrow" data-flow-down>one real PTY per local pane</div>
      <div class="flow-row" data-flow-shells>
        <div class="flow-box">your shell</div>
        <div class="flow-box">your tools</div>
        <div class="flow-box">SSH process</div>
      </div>
      <p class="flow-caption" data-flow-caption>Everything runs on this machine. Closing the window leaves the daemon and its shells running.</p>
    </div>
  </section>

  <section class="getting-started">
    <div>
      <span class="eyebrow">Start in minutes</span>
      <h2>Ready to open your first workspace?</h2>
      <p>Download prebuilt bundles for macOS and Linux, or compile directly from Cargo workspace source.</p>
    </div>
    <div class="start-actions">
      <a class="button primary" href="{{ '/installation/' | relative_url }}">Install Symbiote →</a>
      <a class="button" href="{{ '/first-session/' | relative_url }}">First-session guide</a>
      <a class="text-link" href="https://github.com/AnuragAmbuj/Symbiote" target="_blank" rel="noopener">Browse source on GitHub ↗</a>
    </div>
  </section>

  <section aria-label="Download packages">
    <div class="package-grid">
      <article class="package-card">
        <span class="tag live">Available</span>
        <h3>macOS</h3>
        <p>Universal &amp; Apple Silicon app bundles for macOS 13+ with Liquid Glass chrome and Keychain integration.</p>
        <a class="button" href="https://github.com/AnuragAmbuj/Symbiote/releases" target="_blank" rel="noopener">Download for Mac ↗</a>
      </article>
      <article class="package-card">
        <span class="tag live">Available</span>
        <h3>Linux</h3>
        <p>Ubuntu 22.04+ tarballs for x86-64 and ARM64 with per-user install script, desktop entry, and systemd unit support.</p>
        <a class="button" href="https://github.com/AnuragAmbuj/Symbiote/releases" target="_blank" rel="noopener">Download for Linux ↗</a>
      </article>
      <article class="package-card is-soon">
        <span class="tag">Roadmap</span>
        <h3>Windows</h3>
        <p>Native ConPTY and named-pipe transport are planned; track progress on the main repository.</p>
        <a class="button" href="https://github.com/AnuragAmbuj/Symbiote" target="_blank" rel="noopener">Follow progress ↗</a>
      </article>
    </div>
  </section>

  <section class="docs-index">
    <div class="section-head">
      <div>
        <span class="eyebrow">Documentation</span>
        <h2>Go deeper.</h2>
      </div>
      <p>Guides, architecture notes, configuration references, and the full searchable CLI manifest.</p>
    </div>
    <div class="docs-card-grid">
      <a href="{{ '/installation/' | relative_url }}"><small>GETTING STARTED</small><strong>Installation</strong><span>Platform packages and source builds →</span></a>
      <a href="{{ '/first-session/' | relative_url }}"><small>GETTING STARTED</small><strong>First session</strong><span>Hands-on tour of panes and splits →</span></a>
      <a href="{{ '/architecture/' | relative_url }}"><small>PRODUCT</small><strong>Architecture</strong><span>Daemon ownership and manifest protocol →</span></a>
      <a href="{{ '/workspaces/' | relative_url }}"><small>PRODUCT</small><strong>Spaces, tabs &amp; panes</strong><span>Tab groups and multi-pane workflows →</span></a>
      <a href="{{ '/remote-boxes/' | relative_url }}"><small>PRODUCT</small><strong>Remote Boxes</strong><span>SSH hosts, keys &amp; Keychain relogin →</span></a>
      <a href="{{ '/remote-daemon/' | relative_url }}"><small>PRODUCT</small><strong>Remote daemon</strong><span>Supervise symd over SSH →</span></a>
      <a href="{{ '/keyboard-shortcuts/' | relative_url }}"><small>GUIDE</small><strong>Keyboard shortcuts</strong><span>Splits, tab groups &amp; focus chords →</span></a>
      <a href="{{ '/settings/' | relative_url }}"><small>GUIDE</small><strong>Settings, profiles &amp; TOML</strong><span>14+ terminal controls &amp; config.toml →</span></a>
      <a href="{{ '/agents/' | relative_url }}"><small>GUIDE</small><strong>Agents &amp; MCP</strong><span>Claude, Codex, OpenCode &amp; hooks →</span></a>
      <a href="{{ '/commands/' | relative_url }}"><small>REFERENCE</small><strong>CLI reference</strong><span>Searchable 56-command explorer →</span></a>
      <a href="{{ '/security/' | relative_url }}"><small>REFERENCE</small><strong>Security model</strong><span>Sockets, SSH trust &amp; permissions →</span></a>
      <a href="{{ '/troubleshooting/' | relative_url }}"><small>HELP</small><strong>Troubleshooting</strong><span>Diagnose setup and daemon issues →</span></a>
    </div>
  </section>

  <footer class="marketing-footer">
    <a class="brand" href="{{ '/' | relative_url }}"><img src="{{ '/assets/symbiote.svg' | relative_url }}" width="26" height="26" alt=""><span>Symbiote</span></a>
    <span>Terminal work, together. Open source under the MIT license.</span>
    <a href="https://github.com/AnuragAmbuj/Symbiote" target="_blank" rel="noopener">GitHub ↗</a>
  </footer>
</div>

<script>
  (function () {
    var flows = {
      local: {
        wire: "manifest/v1 · local Unix socket",
        daemon: "<strong>symd</strong> · spaces, tabs, panes, PTYs",
        down: "one real PTY per local pane",
        shells: ["your shell", "your tools", "SSH process"],
        caption: "Everything runs on this machine. Closing the window leaves the daemon and its shells running."
      },
      boxes: {
        wire: "manifest/v1 · local Unix socket",
        daemon: "<strong>symd</strong> · local workspace · SSH spawn spec",
        down: "OpenSSH session per remote pane",
        shells: ["remote shell", "remote tools", "remote files"],
        caption: "Remote Boxes start SSH shells under the local daemon, so the workspace stays local while commands run on the host."
      },
      remote: {
        wire: "manifest/v1 · SSH-forwarded Unix socket",
        daemon: "<strong>symd</strong> · runs on the server · owned by systemd/launchd",
        down: "one real PTY per pane on the server",
        shells: ["server shell", "server tools", "server files"],
        caption: "Remote daemon mode moves the daemon to the server. The local GUI, CLI, and server-side agents share one remote workspace."
      }
    };
    var buttons = Array.prototype.slice.call(document.querySelectorAll("[data-flow]"));
    var stage = document.querySelector("[data-flow-stage]");
    if (!buttons.length || !stage) return;
    function choose(name) {
      var flow = flows[name];
      if (!flow) return;
      buttons.forEach(function (button) { button.setAttribute("aria-pressed", String(button.dataset.flow === name)); });
      stage.querySelector("[data-flow-wire]").textContent = flow.wire;
      stage.querySelector("[data-flow-daemon]").innerHTML = flow.daemon;
      stage.querySelector("[data-flow-down]").textContent = flow.down;
      var shells = stage.querySelectorAll("[data-flow-shells] .flow-box");
      flow.shells.forEach(function (label, index) { if (shells[index]) shells[index].textContent = label; });
      stage.querySelector("[data-flow-caption]").textContent = flow.caption;
    }
    buttons.forEach(function (button) {
      button.addEventListener("click", function () { choose(button.dataset.flow); });
    });
  })();
</script>
