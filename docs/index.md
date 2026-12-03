---
title: A terminal built for shared work
description: Meet Symbiote, a native agentic terminal for persistent workspaces, human workflows, and coding agents.
permalink: /
---

<section class="home-hero">
  <span class="eyebrow">A native terminal for macOS and Ubuntu</span>
  <h1>One workspace. Your shells. Your agents.</h1>
  <p class="lead">Symbiote keeps terminal sessions alive in a daemon and gives the desktop app, command line, and coding agents one safe, shared way to work with them.</p>
  <div class="actions">
    <a class="button primary" href="{{ '/installation/' | relative_url }}">Install Symbiote</a>
    <a class="button" href="https://github.com/AnuragAmbuj/Symbiote/releases/latest">Browse releases ↗</a>
  </div>
  <div class="hero-terminal"><span class="prompt">$</span> sym list<br><span class="prompt">$</span> sym split --dir down<br><span class="prompt">$</span> sym commands --json</div>
</section>

<h2>Work that stays connected</h2>
<p>Symbiote is a workspace for interactive terminal work, not a wrapper around a shell. A background daemon owns the panes and their real PTYs. The UI, CLI, and agents connect to that shared workspace, so closing the window does not end a running shell.</p>

<img class="preview" src="https://raw.githubusercontent.com/AnuragAmbuj/Symbiote/mainline/assets/screenshots/workspace.png" alt="Symbiote showing terminal panes and workspace tabs">

<div class="feature-grid">
  <article class="feature-card">
    <span class="eyebrow">Persistent by design</span>
    <h3>Keep sessions alive</h3>
    <p>Separate spaces into tabs and panes. Shells continue running when the window closes, and the UI reconnects to the daemon.</p>
  </article>
  <article class="feature-card">
    <span class="eyebrow">Human + agent</span>
    <h3>Share the same workspace</h3>
    <p>Agents use the same validated command manifest as the app and CLI. They can inspect output, send input, and report status without a hidden control path.</p>
  </article>
  <article class="feature-card">
    <span class="eyebrow">Shell-native</span>
    <h3>Keep your terminal habits</h3>
    <p>Symbiote passes terminal input through a PTY. Your shell and its completion plugins still handle Tab completion.</p>
  </article>
  <article class="feature-card">
    <span class="eyebrow">Remote ready</span>
    <h3>Connect SSH workspaces</h3>
    <p>Remote Boxes open SSH-backed spaces whose new tabs and panes inherit the remote connection.</p>
  </article>
</div>

## Find your way around

- [Install the macOS or Ubuntu package]({{ '/installation/' | relative_url }})
- [Create your first workspace]({{ '/first-session/' | relative_url }})
- [Learn how spaces, tabs, and panes fit together]({{ '/workspaces/' | relative_url }})
- [Configure appearance, terminal behavior, and themes]({{ '/settings/' | relative_url }})
- [Connect coding agents]({{ '/agents/' | relative_url }})
- [Use the CLI and discover commands]({{ '/commands/' | relative_url }})

> **Project status:** Symbiote is under active development. Release artifacts are unsigned and are not notarized on macOS. Check the [repository](https://github.com/AnuragAmbuj/Symbiote) for current source, known limitations, and release notes.
