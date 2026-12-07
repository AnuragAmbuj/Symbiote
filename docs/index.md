---
title: A terminal that remembers the work
description: "Symbiote is a native terminal workspace where shells outlive the window and people, agents, and remote servers share one command surface."
permalink: /
section: terminal workspace
---

<div class="marketing-home">
  <section class="hero-wrap">
    <div class="hero-copy">
      <span class="hero-kicker"><span class="status-dot"></span> macOS + Linux · open source</span>
      <h1>The terminal<br>that remembers<br><span>the work.</span></h1>
      <p class="hero-lead">Symbiote keeps your shells, layout, and context alive in a background daemon. Open the window when you need it, let an agent work in the same panes, or run the whole workspace on a remote server over SSH.</p>
      <div class="actions">
        <a class="button primary" href="{{ '/installation/' | relative_url }}">Download Symbiote <span aria-hidden="true">→</span></a>
        <a class="button" href="{{ '/first-session/' | relative_url }}">Take the tour</a>
      </div>
      <div class="hero-proof" aria-label="Product facts">
        <span>one manifest for UI, CLI, MCP</span>
        <span>real PTYs, not a simulated shell</span>
        <span>no account, no cloud relay</span>
      </div>
    </div>
    <div class="hero-visual">
      <div class="visual-glow"></div>
      <div class="shot-frame">
        <img src="{{ '/assets/screenshots/workspace.png' | relative_url }}" alt="Symbiote workspace with project spaces, grouped tabs, a split terminal, and an agent status badge">
      </div>
      <div class="agent-callout"><span class="status-dot"></span><div><strong>Needs your input</strong><small>release agent is waiting in pane-2</small></div><code>sym agent.status</code></div>
      <div class="visual-caption"><span class="status-dot"></span> The daemon owns the panes. The window is just a view.</div>
    </div>
  </section>

  <section class="proof-strip reveal" aria-label="Symbiote principles">
    <div><strong>Persistent</strong><span>Shells live in a daemon, not a window</span></div>
    <div><strong>Native</strong><span>Real PTYs and your own shell environment</span></div>
    <div><strong>Agent-ready</strong><span>One protocol across people and tools</span></div>
    <div><strong>Remote</strong><span>Run the workspace on a server over SSH</span></div>
  </section>

  <section class="section-head reveal" id="product">
    <div>
      <span class="eyebrow">Three surfaces, one workspace</span>
      <h2>The window, the CLI, and an agent are all clients.</h2>
    </div>
    <p>There is no hidden privileged path. Every action is a manifest command, validated by the daemon, whether it came from a click, a shell script, or an MCP tool. That is what makes the shared workspace trustworthy.</p>
  </section>

  <section class="reveal">
    <div class="demo-tabs" data-tabs>
      <div class="demo-tablist" role="tablist" aria-label="Symbiote surfaces">
        <button type="button" role="tab" aria-selected="true" aria-controls="surface-gui" id="tab-gui">Desktop</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="surface-cli" id="tab-cli" tabindex="-1">CLI</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="surface-agent" id="tab-agent" tabindex="-1">Agents</button>
        <button type="button" role="tab" aria-selected="false" aria-controls="surface-remote" id="tab-remote" tabindex="-1">Remote</button>
      </div>
      <div class="demo-panel" role="tabpanel" id="surface-gui" aria-labelledby="tab-gui">
        <h3>A native workspace with Liquid Glass chrome.</h3>
        <p>Spaces on the left, Safari-style pill tabs, four-way splits, a command palette, and a native Settings window. The app connects to the daemon and paints a live snapshot; closing it never stops a shell.</p>
        <a class="text-link" href="{{ '/first-session/' | relative_url }}">Open the first-session guide <span>→</span></a>
      </div>
      <div class="demo-panel" role="tabpanel" id="surface-cli" aria-labelledby="tab-cli" hidden>
        <h3>The whole workspace is scriptable.</h3>
        <p>Every UI action has a CLI command. Inspect panes, send input, wait for output, manage tabs, switch themes, or expose the same surface to MCP.</p>
        <pre><code>sym list
sym pane.dump --pane pane-2 --lines 40
sym pane.send --pane pane-2 --text 'cargo test'
sym pane.wait --pane pane-2 --pattern 'test result' --timeout_ms 60000</code></pre>
      </div>
      <div class="demo-panel" role="tabpanel" id="surface-agent" aria-labelledby="tab-agent" hidden>
        <h3>Agents report attention, not just activity.</h3>
        <p>Lifecycle hooks and MCP tools map into the same <code>agent.status</code> command, so the sidebar can show working, done, failed, or needs-input beside the pane the agent is using.</p>
        <pre><code>sym agent.status --pane pane-2 \
  --state needs-input \
  --detail 'Approve the release build?'</code></pre>
      </div>
      <div class="demo-panel" role="tabpanel" id="surface-remote" aria-labelledby="tab-remote" hidden>
        <h3>Put the daemon where the work is.</h3>
        <p><code>sym remote setup</code> uploads a matching <code>symd</code>, installs a systemd user unit or launchd agent, verifies the daemon over SSH, and saves it as the default endpoint for the GUI, CLI, and MCP.</p>
        <pre><code>sym remote setup --host build.example.com
sym remote logs --lines 50
sym remote restart</code></pre>
      </div>
    </div>
  </section>

  <section class="section-head reveal">
    <div>
      <span class="eyebrow">Try the command surface</span>
      <h2>See what the daemon actually reports.</h2>
    </div>
    <p>These are representative transcripts from a local workspace. The output is deliberately plain text: easy for a person to read, easy for an agent or a script to parse.</p>
  </section>

  <section class="reveal">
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

  <section class="section-head reveal">
    <div>
      <span class="eyebrow">The context switch is the problem</span>
      <h2>Stop rebuilding the picture of your work.</h2>
    </div>
    <p>Terminals are where software gets made, but terminal work is scattered across windows, tabs, and agent transcripts. Symbiote gives all of it one persistent home.</p>
  </section>

  <section class="story-grid reveal">
    <article class="story-card story-card-wide">
      <div class="story-content">
        <div class="story-number">01 / STAY IN FLOW</div>
        <h3>Close the window.<br>Keep the work.</h3>
        <p>The background daemon owns your workspace and real pseudo-terminals. Hide or reopen the desktop client without throwing away a build, a shell, or a carefully arranged investigation.</p>
        <a class="text-link" href="{{ '/architecture/' | relative_url }}">Understand the daemon model <span>→</span></a>
      </div>
      <div class="mini-terminal" aria-hidden="true"><span class="mini-top"><i></i><i></i><i></i><b>api · tests</b></span><code><em>~/work/api</em> $ cargo test<br>running 57 tests...<br><strong>test result: ok</strong><br><em>~/work/api</em> $ <span class="cursor"></span></code></div>
    </article>
    <article class="story-card">
      <div class="story-number">02 / SHARE CONTEXT</div>
      <h3>People and agents,<br>same workspace.</h3>
      <p>Your agent can read pane output, send input, and report when it needs you. You see the same live terminal—not a second, disconnected transcript.</p>
      <a class="text-link" href="{{ '/agents/' | relative_url }}">Explore agent integration <span>→</span></a>
    </article>
    <article class="story-card">
      <div class="story-number">03 / KEEP YOUR TOOLS</div>
      <h3>Your shell stays<br>your shell.</h3>
      <p>Every pane runs a real PTY. Your shell, dotfiles, completions, SSH configuration, and command-line tools behave as expected.</p>
      <a class="text-link" href="{{ '/workspaces/' | relative_url }}">See how workspaces fit together <span>→</span></a>
    </article>
  </section>

  <section class="section-head reveal">
    <div>
      <span class="eyebrow">A model that scales with the task</span>
      <h2>Spaces for context. Tabs for intent. Panes for action.</h2>
    </div>
    <p>Move from a project-wide view to the exact shell you need without losing your place.</p>
  </section>
  <section class="model-row reveal">
    <article><span class="model-glyph">◫</span><h3>Spaces</h3><p>Keep projects and contexts separate. Jump between them without closing the shells inside.</p></article>
    <article><span class="model-glyph">▤</span><h3>Tabs &amp; groups</h3><p>Collect related work into tabs and color-coded groups. Reorder them as the task changes.</p></article>
    <article><span class="model-glyph">▦</span><h3>Terminal panes</h3><p>Split, resize, zoom, and focus real interactive shells in the layout that suits the moment.</p></article>
  </section>

  <section class="section-head reveal">
    <div>
      <span class="eyebrow">Local, SSH-backed, or fully remote</span>
      <h2>Choose where the daemon lives.</h2>
    </div>
    <p>Remote Boxes start SSH shells under the local daemon. Remote daemon mode moves the daemon itself to the server, so the workspace, PTYs, and agent state live where the code lives.</p>
  </section>
  <section class="reveal">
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

  <section class="agent-feature reveal">
    <div class="agent-copy">
      <span class="eyebrow">A terminal agents can actually use</span>
      <h2>Shared tools.<br>Visible work.<br>Human in the loop.</h2>
      <p>The <code>sym</code> CLI and MCP server expose the same versioned command manifest as the desktop app. That gives agents a documented way to inspect a pane, run a task, and tell you when they are blocked—without a hidden privileged channel.</p>
      <ul class="check-list">
        <li>Read terminal output and workspace state</li>
        <li>Send shell input through the pane's PTY</li>
        <li>Report working, done, failed, or needs-input</li>
        <li>Use MCP, CLI, or supported lifecycle hooks</li>
      </ul>
      <a class="button" href="{{ '/agents/' | relative_url }}">Read the agent guide <span aria-hidden="true">→</span></a>
    </div>
    <div class="agent-visual">
      <div class="shot-frame">
        <img src="{{ '/assets/screenshots/settings-agents.png' | relative_url }}" alt="Symbiote agent settings showing supported agent integrations">
      </div>
      <div class="agent-callout"><span class="status-dot"></span><div><strong>Needs your input</strong><small>Agent is waiting in pane-3</small></div><code>sym agent.status</code></div>
    </div>
  </section>

  <section class="remote-band reveal">
    <div>
      <span class="eyebrow">Your machine or somewhere else</span>
      <h2>Bring remote work into the same flow.</h2>
    </div>
    <div class="remote-copy">
      <p>Remote Boxes open SSH-backed spaces. Remote daemon mode goes further: it installs and supervises <code>symd</code> on a server, then forwards its Unix socket through OpenSSH. Local clients and server-side agents share one workspace, and neither needs a public TCP listener.</p>
      <a class="text-link" href="{{ '/remote-daemon/' | relative_url }}">Explore remote daemon mode <span>→</span></a>
    </div>
  </section>

  <section class="screenshot-section reveal">
    <div class="section-head">
      <div>
        <span class="eyebrow">Designed for the desktop</span>
        <h2>Everything in reach. Nothing in the way.</h2>
      </div>
      <div class="section-aside">
        <p>Native controls, focused layouts, and a terminal that stays out of the way.</p>
        <a class="text-link" href="{{ '/settings/' | relative_url }}">Explore settings &amp; themes <span>→</span></a>
      </div>
    </div>
    <div class="screenshot-gallery">
      <figure class="wide"><img src="{{ '/assets/screenshots/workspace.png' | relative_url }}" alt="Symbiote workspace with project spaces, grouped tabs, and a live terminal pane"><figcaption><span>The workspace: spaces, grouped tabs, and a live pane.</span><code>workspace</code></figcaption></figure>
      <figure><img src="{{ '/assets/screenshots/workspace-collapsed.png' | relative_url }}" alt="Symbiote with the sidebar collapsed for a full-width terminal"><figcaption><span>Collapse the sidebar when the terminal should own the screen.</span><code>workspace-collapsed</code></figcaption></figure>
      <figure><img src="{{ '/assets/screenshots/settings-appearance.png' | relative_url }}" alt="Appearance settings with themes and color controls"><figcaption><span>Make the workspace feel like yours.</span><code>settings-appearance</code></figcaption></figure>
      <figure><img src="{{ '/assets/screenshots/settings-typography.png' | relative_url }}" alt="Typography settings for terminal font family and size"><figcaption><span>Type that fits the display and the task.</span><code>settings-typography</code></figcaption></figure>
      <figure><img src="{{ '/assets/screenshots/settings-terminal.png' | relative_url }}" alt="Terminal settings for cursor, padding, contrast, and scrollback"><figcaption><span>Cursor, padding, contrast, scrollback.</span><code>settings-terminal</code></figcaption></figure>
      <figure><img src="{{ '/assets/screenshots/settings-agents.png' | relative_url }}" alt="Agent settings showing one-click integration setup"><figcaption><span>One-click setup for the agents you already use.</span><code>settings-agents</code></figcaption></figure>
      <figure><img src="{{ '/assets/screenshots/settings-shortcuts.png' | relative_url }}" alt="Keyboard shortcut reference inside Symbiote"><figcaption><span>The shortcut reference lives with the app.</span><code>settings-shortcuts</code></figcaption></figure>
    </div>
  </section>

  <section class="getting-started reveal">
    <div class="start-copy">
      <span class="eyebrow">Start in a few minutes</span>
      <h2>Make room for your next idea.</h2>
      <p>Download a release or build from source. Official builds are available for macOS and Linux; Windows builds are being prepared.</p>
    </div>
    <div class="start-actions">
      <a class="button primary" href="{{ '/installation/' | relative_url }}">Install Symbiote <span aria-hidden="true">→</span></a>
      <a class="button" href="{{ '/first-session/' | relative_url }}">Read the first-session guide</a>
      <a class="text-link" href="https://github.com/AnuragAmbuj/Symbiote" target="_blank" rel="noopener">Browse source on GitHub ↗</a>
    </div>
  </section>

  <section class="reveal" aria-label="Download packages">
    <div class="package-grid">
      <article class="package-card">
        <span class="tag live">available</span>
        <h3>macOS</h3>
        <p>Apple Silicon and Intel app bundles for macOS 13 or newer. Unsigned and not notarized.</p>
        <a class="button" href="https://github.com/AnuragAmbuj/Symbiote/releases" target="_blank" rel="noopener">Download for Mac ↗</a>
      </article>
      <article class="package-card">
        <span class="tag live">available</span>
        <h3>Linux</h3>
        <p>Ubuntu 22.04+ tarballs for x86-64 and ARM64, with a per-user installer for binaries, desktop entry, and icon.</p>
        <a class="button" href="https://github.com/AnuragAmbuj/Symbiote/releases" target="_blank" rel="noopener">Download for Linux ↗</a>
      </article>
      <article class="package-card is-soon">
        <span class="tag">in progress</span>
        <h3>Windows</h3>
        <p>Windows support requires a ConPTY and named-pipe transport. It is not part of this release; follow the repository for the build.</p>
        <a class="button" href="https://github.com/AnuragAmbuj/Symbiote" target="_blank" rel="noopener">Follow progress ↗</a>
      </article>
    </div>
  </section>

  <section class="docs-index reveal">
    <div class="section-head">
      <div>
        <span class="eyebrow">The field guide</span>
        <h2>Go deeper.</h2>
      </div>
      <p>Product guides, setup instructions, and technical references for making Symbiote your own.</p>
    </div>
    <div class="docs-card-grid">
      <a href="{{ '/installation/' | relative_url }}"><small>GETTING STARTED</small><strong>Installation</strong><span>Find your platform package and get running →</span></a>
      <a href="{{ '/first-session/' | relative_url }}"><small>GETTING STARTED</small><strong>First session</strong><span>Learn the workspace with a practical tour →</span></a>
      <a href="{{ '/architecture/' | relative_url }}"><small>PRODUCT</small><strong>Architecture</strong><span>How the daemon, clients, and protocol fit →</span></a>
      <a href="{{ '/workspaces/' | relative_url }}"><small>PRODUCT</small><strong>Spaces, tabs &amp; panes</strong><span>Organize local and remote work →</span></a>
      <a href="{{ '/remote-boxes/' | relative_url }}"><small>PRODUCT</small><strong>Remote Boxes</strong><span>Connect SSH hosts and remote shells →</span></a>
      <a href="{{ '/remote-daemon/' | relative_url }}"><small>PRODUCT</small><strong>Remote daemon</strong><span>Install and supervise symd on a server →</span></a>
      <a href="{{ '/keyboard-shortcuts/' | relative_url }}"><small>GUIDE</small><strong>Keyboard shortcuts</strong><span>Move through work without losing flow →</span></a>
      <a href="{{ '/settings/' | relative_url }}"><small>GUIDE</small><strong>Settings &amp; themes</strong><span>Tune the terminal's look and behavior →</span></a>
      <a href="{{ '/agents/' | relative_url }}"><small>GUIDE</small><strong>Agents &amp; MCP</strong><span>Connect coding agents to shared panes →</span></a>
      <a href="{{ '/commands/' | relative_url }}"><small>REFERENCE</small><strong>CLI reference</strong><span>Search and use the command surface →</span></a>
      <a href="{{ '/security/' | relative_url }}"><small>REFERENCE</small><strong>Security model</strong><span>Understand local sockets, trust, and scope →</span></a>
      <a href="{{ '/troubleshooting/' | relative_url }}"><small>HELP</small><strong>Troubleshooting</strong><span>Diagnose setup and runtime issues →</span></a>
    </div>
  </section>

  <footer class="marketing-footer"><a class="brand" href="{{ '/' | relative_url }}"><img src="{{ '/assets/symbiote.svg' | relative_url }}" width="30" height="30" alt=""><span>Symbiote</span></a><span>Terminal work, together. Open source under the MIT license.</span><a href="https://github.com/AnuragAmbuj/Symbiote" target="_blank" rel="noopener">GitHub ↗</a></footer>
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
