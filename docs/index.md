---
title: A terminal that works with you
description: "Meet Symbiote: persistent terminal workspaces, native desktop workflows, and a shared command surface for people and coding agents."
permalink: /
section: workspaces for people and agents
---

<div class="marketing-home">
  <section class="hero-wrap">
    <div class="hero-copy">
      <span class="eyebrow">A new kind of terminal workspace</span>
      <h1>Your work<br><span>keeps running.</span><br>Your context<br><span>stays close.</span></h1>
      <p class="hero-lead">Symbiote is a native terminal for macOS and Linux where your shells outlive the window—and coding agents can work in the same spaces, tabs, and panes you do.</p>
      <div class="actions">
        <a class="button primary" href="{{ '/installation/' | relative_url }}">Get Symbiote <span aria-hidden="true">→</span></a>
        <a class="button" href="{{ '/first-session/' | relative_url }}">Take the quick tour</a>
      </div>
      <p class="hero-meta">Open source · MIT licensed · macOS 13+ and Linux</p>
    </div>
    <div class="hero-visual">
      <div class="visual-glow"></div>
      <div class="shot-frame">
        <img src="{{ '/assets/screenshots/workspace.png' | relative_url }}" alt="Symbiote workspace with project spaces, grouped tabs, and a live terminal pane">
      </div>
      <div class="visual-caption"><span class="status-dot"></span> One workspace, shared by app, CLI, and agents</div>
    </div>
  </section>

  <section class="proof-strip" aria-label="Symbiote principles">
    <div><strong>Persistent</strong><span>Shells live in a daemon, not a window</span></div>
    <div><strong>Native</strong><span>Real PTYs and your own shell environment</span></div>
    <div><strong>Agent-ready</strong><span>One protocol across people and tools</span></div>
    <div><strong>Yours</strong><span>Local-first, open source, no account</span></div>
  </section>

  <section class="section-head">
    <div>
      <span class="eyebrow">The context switch is the problem</span>
      <h2>Stop rebuilding the picture of your work.</h2>
    </div>
    <p>Terminals are where software gets made, but terminal work is scattered: windows disappear, commands become invisible, and agents operate somewhere else. Symbiote gives all that work one persistent home.</p>
  </section>

  <section class="story-grid">
    <article class="story-card story-card-wide">
      <div class="story-content">
        <div class="story-number">01 / STAY IN FLOW</div>
        <h3>Close the window.<br>Keep the work.</h3>
        <p>The background daemon owns your workspace and real pseudo-terminals. Hide or reopen the desktop client without throwing away a build, a shell, or a carefully arranged investigation.</p>
        <a class="text-link" href="{{ '/architecture/' | relative_url }}">Understand the daemon model <span>→</span></a>
      </div>
      <div class="mini-terminal" aria-hidden="true"><span class="mini-top"><i></i><i></i><i></i><b>api · tests</b></span><code><em>~/work/api</em> $ cargo test<br>running 42 tests...<br><strong>test result: ok</strong><br><em>~/work/api</em> $ <span class="cursor"></span></code></div>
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

  <section class="section-head">
    <div>
      <span class="eyebrow">A model that scales with the task</span>
      <h2>Spaces for context. Tabs for intent. Panes for action.</h2>
    </div>
    <p>Move from a project-wide view to the exact shell you need without losing your place.</p>
  </section>
  <section class="model-row">
    <article><span class="model-glyph">◫</span><h3>Spaces</h3><p>Keep projects and contexts separate. Jump between them without closing the shells inside.</p></article>
    <article><span class="model-glyph">▤</span><h3>Tabs &amp; groups</h3><p>Collect related work into tabs and color-coded groups. Reorder them as the task changes.</p></article>
    <article><span class="model-glyph">▦</span><h3>Terminal panes</h3><p>Split, resize, zoom, and focus real interactive shells in the layout that suits the moment.</p></article>
  </section>

  <section class="agent-feature">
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

  <section class="remote-band">
    <div>
      <span class="eyebrow">Your machine or somewhere else</span>
      <h2>Bring remote work into the same flow.</h2>
    </div>
    <div class="remote-copy">
      <p>Remote Boxes open SSH-backed spaces. Tabs and panes created inside inherit the connection, while your local UI keeps the familiar organization and controls.</p>
      <a class="text-link" href="{{ '/remote-boxes/' | relative_url }}">Explore Remote Boxes <span>→</span></a>
    </div>
  </section>

  <section class="screenshot-section">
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
    <div class="screenshot-pair">
      <figure><img src="{{ '/assets/screenshots/settings-appearance.png' | relative_url }}" alt="Appearance settings with themes and color controls"><figcaption>Make the workspace feel like yours.</figcaption></figure>
      <figure><img src="{{ '/assets/screenshots/workspace.png' | relative_url }}" alt="Symbiote's terminal workspace"><figcaption>Keep the whole task in view.</figcaption></figure>
    </div>
  </section>

  <section class="getting-started">
    <div class="start-copy">
      <span class="eyebrow">Start in a few minutes</span>
      <h2>Make room for your next idea.</h2>
      <p>Download a release or build from source. Then open a shell and let Symbiote keep your context close.</p>
    </div>
    <div class="start-actions">
      <a class="button primary" href="{{ '/installation/' | relative_url }}">Install Symbiote <span aria-hidden="true">→</span></a>
      <a class="button" href="{{ '/first-session/' | relative_url }}">Read the first-session guide</a>
      <a class="text-link" href="https://github.com/AnuragAmbuj/Symbiote" target="_blank" rel="noopener">Browse source on GitHub ↗</a>
    </div>
  </section>

  <section class="docs-index">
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
      <a href="{{ '/keyboard-shortcuts/' | relative_url }}"><small>GUIDE</small><strong>Keyboard shortcuts</strong><span>Move through work without losing flow →</span></a>
      <a href="{{ '/settings/' | relative_url }}"><small>GUIDE</small><strong>Settings &amp; themes</strong><span>Tune the terminal's look and behavior →</span></a>
      <a href="{{ '/agents/' | relative_url }}"><small>GUIDE</small><strong>Agents &amp; MCP</strong><span>Connect coding agents to shared panes →</span></a>
      <a href="{{ '/commands/' | relative_url }}"><small>REFERENCE</small><strong>CLI reference</strong><span>Discover and use the command surface →</span></a>
      <a href="{{ '/security/' | relative_url }}"><small>REFERENCE</small><strong>Security model</strong><span>Understand local sockets, trust, and scope →</span></a>
      <a href="{{ '/troubleshooting/' | relative_url }}"><small>HELP</small><strong>Troubleshooting</strong><span>Diagnose common setup and runtime issues →</span></a>
      <a href="{{ '/faq/' | relative_url }}"><small>HELP</small><strong>FAQ</strong><span>Quick answers to common questions →</span></a>
    </div>
  </section>

  <footer class="marketing-footer"><a class="brand" href="{{ '/' | relative_url }}"><img src="{{ '/assets/mark.svg' | relative_url }}" width="30" height="30" alt=""><span>Symbiote</span></a><span>Terminal work, together. Open source under the MIT license.</span><a href="https://github.com/AnuragAmbuj/Symbiote" target="_blank" rel="noopener">GitHub ↗</a></footer>
</div>
