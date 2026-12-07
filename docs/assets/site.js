/* Symbiote docs interactions: theme, terminal demos, command explorer, remote builder. */
(function () {
  "use strict";

  var root = document.documentElement;
  var base = document.body ? document.body.dataset.baseurl || "" : "";
  var reduceMotion = window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  function $(selector, scope) {
    return (scope || document).querySelector(selector);
  }

  function $$(selector, scope) {
    return Array.prototype.slice.call((scope || document).querySelectorAll(selector));
  }

  /* Theme ------------------------------------------------------------ */
  var toggle = $("[data-theme-toggle]");
  if (toggle) {
    toggle.addEventListener("click", function () {
      var next = root.dataset.theme === "light" ? "dark" : "light";
      root.dataset.theme = next;
      try {
        localStorage.setItem("symbiote-theme", next);
      } catch (error) {}
      var meta = document.querySelector('meta[name="theme-color"]');
      if (meta) meta.setAttribute("content", next === "light" ? "#f4f5e9" : "#070b09");
    });
  }

  /* Scroll progress -------------------------------------------------- */
  var progress = $("[data-scroll-progress]");
  function updateProgress() {
    if (!progress) return;
    var height = document.documentElement.scrollHeight - window.innerHeight;
    var value = height > 0 ? Math.min(1, window.scrollY / height) : 0;
    progress.style.width = (value * 100).toFixed(2) + "%";
  }
  window.addEventListener("scroll", updateProgress, { passive: true });
  window.addEventListener("resize", updateProgress);
  updateProgress();

  /* Copy buttons ----------------------------------------------------- */
  $$("pre").forEach(function (pre) {
    if (pre.closest(".interactive-term") || pre.hasAttribute("data-no-copy")) return;
    var button = document.createElement("button");
    button.type = "button";
    button.className = "copy-button";
    button.textContent = "copy";
    button.addEventListener("click", function () {
      var code = pre.querySelector("code");
      var text = (code || pre).innerText;
      var done = function () {
        button.textContent = "copied";
        window.setTimeout(function () {
          button.textContent = "copy";
        }, 1400);
      };
      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(text).then(done, done);
      } else {
        var area = document.createElement("textarea");
        area.value = text;
        document.body.appendChild(area);
        area.select();
        try { document.execCommand("copy"); } catch (error) {}
        document.body.removeChild(area);
        done();
      }
    });
    pre.appendChild(button);
  });

  /* Generic tabs ----------------------------------------------------- */
  $$("[data-tabs]").forEach(function (group) {
    var buttons = $$("[role=tab]", group);
    var panels = $$("[role=tabpanel]", group);
    if (!buttons.length) return;
    function select(index) {
      buttons.forEach(function (button, i) {
        button.setAttribute("aria-selected", String(i === index));
        button.tabIndex = i === index ? 0 : -1;
      });
      panels.forEach(function (panel, i) {
        panel.hidden = i !== index;
      });
    }
    buttons.forEach(function (button, index) {
      button.addEventListener("click", function () { select(index); });
      button.addEventListener("keydown", function (event) {
        if (event.key !== "ArrowRight" && event.key !== "ArrowLeft") return;
        event.preventDefault();
        var next = event.key === "ArrowRight" ? (index + 1) % buttons.length : (index - 1 + buttons.length) % buttons.length;
        buttons[next].focus();
        select(next);
      });
    });
    var initiallySelected = buttons.findIndex(function (button) { return button.getAttribute("aria-selected") === "true"; });
    select(initiallySelected < 0 ? 0 : initiallySelected);
  });

  /* Terminal demo ---------------------------------------------------- */
  var demos = {
    list: {
      lines: [
        { text: "$ sym list" },
        { text: "* space-1 (main)", tone: "ok" },
        { text: "    > tab-1 (api)" },
        { text: "        * pane-1 (shell)" },
        { text: "        * pane-2 (shell)   [Working] running tests", tone: "warn" },
        { text: "$ ", cursor: true }
      ]
    },
    split: {
      lines: [
        { text: "$ sym pane.split --pane pane-1 --dir down" },
        { text: "split pane-1 down -> pane-2", tone: "ok" },
        { text: "$ sym pane.send --pane pane-2 --text 'cargo test --workspace'" },
        { text: "sent 27 bytes to pane-2", tone: "out" },
        { text: "$ sym pane.wait --pane pane-2 --pattern 'test result' --timeout_ms 60000" },
        { text: "test result: ok. 57 passed; 0 failed", tone: "ok" },
        { text: "$ ", cursor: true }
      ]
    },
    agent: {
      lines: [
        { text: "$ sym agent.status --pane pane-2 --state needs-input \\", tone: "out" },
        { text: "    --detail 'Approve the release build?'", tone: "out" },
        { text: "pane-2 is NeedsInput: Approve the release build?", tone: "ok" },
        { text: "$ sym list", tone: "out" },
        { text: "* space-1 (main)  1 needs you", tone: "warn" },
        { text: "    > tab-1 (api)" },
        { text: "        * pane-2 (shell)  [NeedsInput] Approve the release build?", tone: "warn" },
        { text: "$ ", cursor: true }
      ]
    },
    remote: {
      lines: [
        { text: "$ sym remote setup --host build.example.com" },
        { text: "Preparing remote symd on build.example.com at /home/me/.symbiote/symd.sock", tone: "out" },
        { text: "Remote symd is ready (systemd user unit symbiote-symd.service).", tone: "ok" },
        { text: "Remote endpoint: SYMBIOTE_SSH_HOST=build.example.com SYMBIOTE_REMOTE_SOCKET=/home/me/.symbiote/symd.sock", tone: "out" },
        { text: "Saved this server as the default target for local sym clients; `sym remote local` switches back.", tone: "out" },
        { text: "$ sym remote logs --lines 3" },
        { text: "symd 0.1.0 listening on /home/me/.symbiote/symd.sock", tone: "ok" },
        { text: "$ ", cursor: true }
      ]
    }
  };

  function renderDemo(name) {
    var panel = $("[data-terminal-output]");
    if (!panel || !demos[name]) return;
    panel.innerHTML = "";
    var index = 0;
    function addLine(line) {
      var span = document.createElement("span");
      span.className = "term-line " + (line.tone ? "term-" + line.tone : "");
      if (line.cursor) {
        span.innerHTML = '<span class="term-prompt">$ </span><span class="term-cursor" aria-hidden="true"></span>';
      } else {
        span.innerHTML = escapeHtml(line.text);
      }
      panel.appendChild(span);
      if (index < demos[name].lines.length - 1) panel.appendChild(document.createTextNode("\n"));
      index += 1;
      panel.scrollTop = panel.scrollHeight;
    }
    if (reduceMotion) {
      demos[name].lines.forEach(addLine);
    } else {
      demos[name].lines.forEach(function (line, i) {
        window.setTimeout(function () { addLine(line); }, i * 110);
      });
    }
  }

  function escapeHtml(value) {
    return String(value).replace(/[&<>"']/g, function (ch) {
      return { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[ch];
    });
  }

  var chips = $$("[data-term-demo]");
  if (chips.length) {
    chips.forEach(function (chip) {
      chip.addEventListener("click", function () {
        chips.forEach(function (other) { other.setAttribute("aria-pressed", String(other === chip)); });
        renderDemo(chip.dataset.termDemo);
      });
    });
    renderDemo(chips[0].dataset.termDemo || "list");
  }

  /* Command explorer ------------------------------------------------- */
  var explorer = $("[data-command-explorer]");
  if (explorer) {
    var search = $("[data-command-search]", explorer);
    var list = $("[data-command-list]", explorer);
    var detail = $("[data-command-detail]", explorer);
    var count = $("[data-command-count]", explorer);
    var commands = [];
    var selected = 0;

    function commandInvocation(command) {
      var args = (command.args || []).map(function (arg) {
        var placeholder = arg.kind === "enum" && arg.values && arg.values.length
          ? arg.values[0]
          : arg.kind === "number"
            ? "N"
            : "<" + arg.name + ">";
        return "--" + arg.name + " " + placeholder;
      }).join(" ");
      return "sym " + command.name + (args ? " " + args : "");
    }

    function renderDetail(command) {
      if (!command) {
        detail.innerHTML = '<p class="cmd-empty">No command matches that search.</p>';
        return;
      }
      var args = (command.args || []).map(function (arg) {
        var meta = [arg.kind + (arg.required ? " · required" : " · optional")];
        if (arg.default !== null && arg.default !== undefined) meta.push("default: " + JSON.stringify(arg.default));
        if (arg.values && arg.values.length) meta.push("values: " + arg.values.join(", "));
        return "<li><strong>--" + escapeHtml(arg.name) + "</strong><small>" + escapeHtml(meta.join(" · ")) + "<br>" + escapeHtml(arg.summary || "") + "</small></li>";
      }).join("");
      detail.innerHTML =
        "<h3>" + escapeHtml(command.name) + "</h3>" +
        "<p>" + escapeHtml(command.summary || "") + "</p>" +
        "<h4>Invocation</h4>" +
        "<pre><code>" + escapeHtml(commandInvocation(command)) + "</code></pre>" +
        "<h4>Arguments</h4>" +
        (args ? '<ul class="cmd-args">' + args + "</ul>" : '<p class="cmd-empty">No arguments.</p>');
    }

    function renderList() {
      var query = (search.value || "").trim().toLowerCase();
      var filtered = commands.filter(function (command) {
        if (!query) return true;
        return (command.name + " " + (command.summary || "")).toLowerCase().indexOf(query) !== -1;
      });
      if (count) count.textContent = filtered.length + " / " + commands.length + " commands";
      list.innerHTML = "";
      filtered.forEach(function (command, index) {
        var button = document.createElement("button");
        button.type = "button";
        button.className = "cmd-row";
        button.setAttribute("aria-selected", String(index === selected));
        button.innerHTML = "<code>" + escapeHtml(command.name) + "</code><span>" + escapeHtml(command.summary || "") + "</span>";
        button.addEventListener("click", function () {
          selected = index;
          $$(".cmd-row", list).forEach(function (row) { row.setAttribute("aria-selected", "false"); });
          button.setAttribute("aria-selected", "true");
          renderDetail(command);
        });
        list.appendChild(button);
      });
      if (filtered.length) {
        selected = Math.min(selected, filtered.length - 1);
        $$(".cmd-row", list).forEach(function (row, index) {
          row.setAttribute("aria-selected", String(index === selected));
        });
        renderDetail(filtered[selected]);
      } else {
        renderDetail(null);
      }
    }

    search.addEventListener("input", function () { selected = 0; renderList(); });
    fetch(base + "/assets/commands.json")
      .then(function (response) { return response.json(); })
      .then(function (data) {
        commands = (data.commands || []).slice().sort(function (a, b) { return a.name.localeCompare(b.name); });
        renderList();
      })
      .catch(function () {
        list.innerHTML = '<p class="cmd-empty">Command data could not be loaded. Run <code>sym commands --json</code> to inspect the manifest.</p>';
      });
  }

  /* Remote setup builder -------------------------------------------- */
  $$("[data-remote-builder]").forEach(function (builder) {
    var host = $("[data-remote-host]", builder);
    var socket = $("[data-remote-socket]", builder);
    var binary = $("[data-remote-binary]", builder);
    var port = $("[data-remote-port]", builder);
    var noStart = $("[data-remote-no-start]", builder);
    var noSelect = $("[data-remote-no-select]", builder);
    var output = $("[data-remote-output]", builder);

    function argument(value, flag) {
      if (!value) return "";
      return " " + flag + " " + (/[\s"]/.test(value) ? JSON.stringify(value) : value);
    }

    function update() {
      var command = "sym remote setup --host " + (host.value || "build.example.com");
      command += argument(port.value, "--port");
      command += argument(socket.value, "--remote-socket");
      command += argument(binary.value, "--binary");
      if (noStart.checked) command += " --no-start";
      if (noSelect.checked) command += " --no-select";
      output.textContent = command + "\n\n# inspect the saved target\nsym remote status\n\n# follow the supervised daemon\nsym remote logs --lines 50";
    }

    [host, socket, binary, port].forEach(function (input) {
      input.addEventListener("input", update);
      input.addEventListener("change", update);
    });
    [noStart, noSelect].forEach(function (input) {
      input.addEventListener("change", update);
    });
    update();
  });

  /* Reveal on scroll ------------------------------------------------- */
  var reveal = $$(".reveal");
  if (reveal.length) {
    if (reduceMotion || !("IntersectionObserver" in window)) {
      reveal.forEach(function (el) { el.classList.add("is-visible"); });
    } else {
      var observer = new IntersectionObserver(function (entries) {
        entries.forEach(function (entry) {
          if (entry.isIntersecting) {
            entry.target.classList.add("is-visible");
            observer.unobserve(entry.target);
          }
        });
      }, { rootMargin: "0px 0px -8% 0px", threshold: 0.05 });
      reveal.forEach(function (el) { observer.observe(el); });
    }
  }

  /* "/" focuses the command search on the reference page. */
  document.addEventListener("keydown", function (event) {
    if (event.key !== "/" || event.metaKey || event.ctrlKey || event.altKey) return;
    var active = document.activeElement;
    if (active && /input|textarea|select/i.test(active.tagName)) return;
    var target = document.querySelector("[data-command-search]");
    if (target) {
      event.preventDefault();
      target.focus();
    }
  });
})();
