---
title: CLI reference
description: "Search the versioned command manifest and see arguments, defaults, and invocation patterns."
permalink: /commands/
section: reference
---

<div class="content">
  <div class="section-head">
    <div>
      <span class="eyebrow">Reference</span>
      <h1>CLI reference</h1>
      <p class="lead">The command surface is a versioned manifest. The desktop app, the CLI, and the MCP server all use it. Press <kbd>/</kbd> to focus search.</p>
    </div>
  </div>

  <div class="command-explorer" data-command-explorer>
    <div class="cmd-toolbar">
      <input type="search" class="cmd-search" placeholder="Search 57 commands…" data-command-search aria-label="Search commands">
      <span class="cmd-count" data-command-count></span>
    </div>
    <div class="cmd-body">
      <div class="cmd-list" data-command-list role="list"></div>
      <div class="cmd-detail" data-command-detail aria-live="polite"></div>
    </div>
  </div>

  <p class="muted">The manifest above is generated from <code>sym commands --json</code> on a running daemon. It is refreshed for each documentation build, so argument names, defaults, and required flags stay accurate.</p>

  <h2 id="core">Core commands</h2>
  <table>
    <thead><tr><th>Command</th><th>Purpose</th></tr></thead>
    <tbody>
      <tr><td><code>sym list</code></td><td>Print the current workspace tree: spaces, tabs, panes, and agent statuses.</td></tr>
      <tr><td><code>sym snapshot</code></td><td>Emit the full workspace JSON snapshot for scripts and tools.</td></tr>
      <tr><td><code>sym pane.dump</code></td><td>Read recent output from a pane's terminal buffer.</td></tr>
      <tr><td><code>sym pane.send</code></td><td>Send text or a sequence of keys to a pane.</td></tr>
      <tr><td><code>sym pane.send_keys</code></td><td>Send a named key sequence, such as Enter or Ctrl-C.</td></tr>
      <tr><td><code>sym pane.wait</code></td><td>Block until output matches a pattern or a timeout expires.</td></tr>
      <tr><td><code>sym pane.split</code></td><td>Split an existing pane horizontally or vertically.</td></tr>
      <tr><td><code>sym pane.close</code></td><td>Close a pane and stop its PTY.</td></tr>
    </tbody>
  </table>

  <h2 id="workspaces">Workspaces and tabs</h2>
  <table>
    <thead><tr><th>Command</th><th>Purpose</th></tr></thead>
    <tbody>
      <tr><td><code>sym tab.create</code></td><td>Create a tab in the active space.</td></tr>
      <tr><td><code>sym tab.close</code></td><td>Close a tab and its panes.</td></tr>
      <tr><td><code>sym tab.rename</code></td><td>Rename a tab.</td></tr>
      <tr><td><code>sym space.create</code></td><td>Create a new workspace space.</td></tr>
      <tr><td><code>sym space.rename</code></td><td>Rename a space.</td></tr>
      <tr><td><code>sym tab.move</code></td><td>Move a tab between spaces.</td></tr>
    </tbody>
  </table>

  <h2 id="agents">Agents</h2>
  <table>
    <thead><tr><th>Command</th><th>Purpose</th></tr></thead>
    <tbody>
      <tr><td><code>sym agent.status</code></td><td>Report working, done, failed, or needs-input for a pane.</td></tr>
      <tr><td><code>sym agent.clear</code></td><td>Clear an agent status badge.</td></tr>
      <tr><td><code>sym mcp.serve</code></td><td>Start the MCP server for agent integrations.</td></tr>
    </tbody>
  </table>

  <h2 id="remote">Remote daemon</h2>
  <table>
    <thead><tr><th>Command</th><th>Purpose</th></tr></thead>
    <tbody>
      <tr><td><code>sym remote setup</code></td><td>Upload and supervise <code>symd</code> on a remote host over SSH.</td></tr>
      <tr><td><code>sym remote status</code></td><td>Inspect the saved remote endpoint and daemon state.</td></tr>
      <tr><td><code>sym remote start</code></td><td>Start the remote daemon through the supervisor.</td></tr>
      <tr><td><code>sym remote stop</code></td><td>Stop the remote daemon and keep the saved endpoint.</td></tr>
      <tr><td><code>sym remote restart</code></td><td>Restart the remote daemon via the supervisor.</td></tr>
      <tr><td><code>sym remote logs</code></td><td>Read recent remote daemon logs.</td></tr>
      <tr><td><code>sym remote local</code></td><td>Switch the active target back to the local daemon.</td></tr>
      <tr><td><code>sym remote use</code></td><td>Activate a saved remote endpoint.</td></tr>
      <tr><td><code>sym remote forget</code></td><td>Remove a saved remote endpoint.</td></tr>
    </tbody>
  </table>

  <h2 id="remote-boxes">Remote Boxes</h2>
  <table>
    <thead><tr><th>Command</th><th>Purpose</th></tr></thead>
    <tbody>
      <tr><td><code>sym ssh.add</code></td><td>Add an SSH host as a Remote Box.</td></tr>
      <tr><td><code>sym ssh.remove</code></td><td>Remove a configured Remote Box.</td></tr>
      <tr><td><code>sym ssh.list</code></td><td>List configured Remote Boxes.</td></tr>
    </tbody>
  </table>

  <h2 id="settings">Settings and themes</h2>
  <table>
    <thead><tr><th>Command</th><th>Purpose</th></tr></thead>
    <tbody>
      <tr><td><code>sym theme.set</code></td><td>Apply a theme to the desktop app.</td></tr>
      <tr><td><code>sym theme.list</code></td><td>List available themes.</td></tr>
      <tr><td><code>sym settings.get</code></td><td>Read a persisted setting.</td></tr>
      <tr><td><code>sym settings.set</code></td><td>Write a persisted setting.</td></tr>
    </tbody>
  </table>
</div>
