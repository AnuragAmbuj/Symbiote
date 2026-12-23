/* Symbiote web interactions: theme, nav drawer, TOC, pager, demos, command explorer, remote builder. */
(function () {
  "use strict";

  var root = document.documentElement;
  var body = document.body;
  var base = body ? body.dataset.baseurl || "" : "";
  var reduceMotion = window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  function $(selector, scope) {
    return (scope || document).querySelector(selector);
  }

  function $$(selector, scope) {
    return Array.prototype.slice.call((scope || document).querySelectorAll(selector));
  }

  function escapeHtml(value) {
    return String(value).replace(/[&<>"']/g, function (ch) {
      return { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[ch];
    });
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
      if (meta) meta.setAttribute("content", next === "light" ? "#f7f8fc" : "#0c0e14");
    });
  }

  /* Mobile navigation drawer ----------------------------------------- */
  var navToggle = $("[data-nav-toggle]");
  var mobileDrawer = $("[data-mobile-nav]");
  if (navToggle && mobileDrawer) {
    function setDrawer(open) {
      mobileDrawer.hidden = !open;
      navToggle.setAttribute("aria-expanded", String(open));
      if (body) body.style.overflow = open ? "hidden" : "";
    }
    navToggle.addEventListener("click", function () {
      setDrawer(mobileDrawer.hidden);
    });
    $$("a", mobileDrawer).forEach(function (link) {
      link.addEventListener("click", function () { setDrawer(false); });
    });
    document.addEventListener("keydown", function (event) {
      if (event.key === "Escape" && !mobileDrawer.hidden) {
        setDrawer(false);
        navToggle.focus();
      }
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
    button.textContent = "Copy";
    button.addEventListener("click", function () {
      var code = pre.querySelector("code");
      var text = (code || pre).innerText;
      var done = function () {
        button.textContent = "Copied";
        window.setTimeout(function () {
          button.textContent = "Copy";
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

  /* Generic tabs (surface showcase + visual tour) -------------------- */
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
        var next = event.key === "ArrowRight"
          ? (index + 1) % buttons.length
          : (index - 1 + buttons.length) % buttons.length;
        buttons[next].focus();
        select(next);
      });
    });
    var initiallySelected = buttons.findIndex(function (button) {
      return button.getAttribute("aria-selected") === "true";
    });
    select(initiallySelected < 0 ? 0 : initiallySelected);
  });

  /* Split accordion (Paneflow-style feature switcher) ---------------- */
  $$("[data-accordion]").forEach(function (group) {
    var items = $$(".pf-acc-item", group);
    var panels = $$(".pf-acc-preview-panel", group);
    if (!items.length) return;
    function activate(idx) {
      items.forEach(function (item, i) {
        var open = i === idx;
        item.classList.toggle("is-open", open);
        var btn = item.querySelector("button");
        if (btn) btn.setAttribute("aria-expanded", String(open));
      });
      panels.forEach(function (panel, i) {
        panel.hidden = i !== idx;
      });
    }
    items.forEach(function (item, idx) {
      var btn = item.querySelector("button");
      if (btn) {
        btn.addEventListener("click", function () { activate(idx); });
      }
    });
    activate(0);
  });

  /* Doc page TOC, anchor links & prev/next pagination ---------------- */
  if (body && body.classList.contains("page-doc")) {
    var content = $("#main");
    var tocRail = $("[data-toc-rail]");
    var tocList = $("[data-toc-list]");
    var headings = content ? $$("h2, h3", content) : [];
    if (tocRail && tocList && headings.length > 1) {
      var seenIds = {};
      var links = [];
      headings.forEach(function (heading) {
        var titleText = heading.textContent.trim();
        var id = heading.id;
        if (!id) {
          id = titleText.toLowerCase()
            .replace(/[^a-z0-9]+/g, "-")
            .replace(/^-|-$/g, "") || "section";
          if (seenIds[id]) {
            seenIds[id] += 1;
            id += "-" + seenIds[id];
          } else {
            seenIds[id] = 1;
          }
          heading.id = id;
        }
        var anchor = document.createElement("a");
        anchor.className = "heading-anchor";
        anchor.href = "#" + id;
        anchor.setAttribute("aria-label", "Link to section");
        anchor.textContent = "#";
        heading.appendChild(anchor);

        var tocLink = document.createElement("a");
        tocLink.className = "toc-link" + (heading.tagName === "H3" ? " is-h3" : "");
        tocLink.href = "#" + id;
        tocLink.textContent = titleText;
        tocList.appendChild(tocLink);
        links.push({ heading: heading, link: tocLink });
      });
      tocRail.hidden = false;

      if (links.length) {
        function updateActiveHeading() {
          var activeIndex = 0;
          var nearBottom = (window.innerHeight + window.scrollY) >= (document.documentElement.scrollHeight - 40);
          if (nearBottom) {
            activeIndex = links.length - 1;
          } else {
            links.forEach(function (item, idx) {
              if (item.heading.getBoundingClientRect().top <= 130) activeIndex = idx;
            });
          }
          links.forEach(function (item, idx) {
            item.link.classList.toggle("is-active", idx === activeIndex);
          });
        }
        window.addEventListener("scroll", updateActiveHeading, { passive: true });
        window.addEventListener("resize", updateActiveHeading);
        updateActiveHeading();
      }
    }

    var pager = $("[data-doc-pager]");
    var sideLinks = $$("[data-doc-sidebar] .side-link");
    if (pager && sideLinks.length) {
      var currentIdx = sideLinks.findIndex(function (el) { return el.classList.contains("is-current"); });
      if (currentIdx !== -1) {
        var prev = currentIdx > 0 ? sideLinks[currentIdx - 1] : null;
        var next = currentIdx < sideLinks.length - 1 ? sideLinks[currentIdx + 1] : null;
        pager.innerHTML =
          (prev
            ? '<a class="pager-card" href="' + prev.getAttribute("href") + '"><small>← Previous</small><strong>' + escapeHtml(prev.textContent.trim()) + "</strong></a>"
            : "<div></div>") +
          (next
            ? '<a class="pager-card is-next" href="' + next.getAttribute("href") + '"><small>Next →</small><strong>' + escapeHtml(next.textContent.trim()) + "</strong></a>"
            : "<div></div>");
      }
    }
  }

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
        { text: "$ sym remote setup --host build.example.com --name build" },
        { text: "Preparing remote symd on build.example.com at /home/me/.symbiote/symd.sock", tone: "out" },
        { text: "Remote symd is ready (systemd user unit symbiote-symd.service).", tone: "ok" },
        { text: "Remote endpoint: SYMBIOTE_SSH_HOST=build.example.com SYMBIOTE_REMOTE_SOCKET=/home/me/.symbiote/symd.sock", tone: "out" },
        { text: "$ sym remote list", tone: "out" },
        { text: "* build  build.example.com:22 (daemon /home/me/.symbiote/symd.sock)", tone: "ok" },
        { text: "$ sym remote logs --lines 2" },
        { text: "symd 0.2.1 listening on /home/me/.symbiote/symd.sock", tone: "ok" },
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
        window.setTimeout(function () { addLine(line); }, i * 85);
      });
    }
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
    var catsBar = $("[data-command-cats]", explorer);
    var list = $("[data-command-list]", explorer);
    var detail = $("[data-command-detail]", explorer);
    var count = $("[data-command-count]", explorer);
    var commands = [];
    var activeCategory = "all";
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
        detail.innerHTML = '<p class="cmd-empty">No command matches that filter.</p>';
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

    function renderCategories() {
      if (!catsBar) return;
      var cats = ["all"];
      commands.forEach(function (cmd) {
        if (cmd.category && cats.indexOf(cmd.category) === -1) cats.push(cmd.category);
      });
      catsBar.innerHTML = "";
      cats.forEach(function (cat) {
        var btn = document.createElement("button");
        btn.type = "button";
        btn.className = "cmd-cat";
        btn.setAttribute("aria-pressed", String(activeCategory === cat));
        btn.textContent = cat;
        btn.addEventListener("click", function () {
          activeCategory = cat;
          selected = 0;
          renderCategories();
          renderList();
        });
        catsBar.appendChild(btn);
      });
    }

    function renderList() {
      var query = (search.value || "").trim().toLowerCase();
      var filtered = commands.filter(function (command) {
        if (activeCategory !== "all" && command.category !== activeCategory) return false;
        if (!query) return true;
        return (command.name + " " + (command.summary || "")).toLowerCase().indexOf(query) !== -1;
      });
      if (count) count.textContent = filtered.length + " / " + commands.length + " commands";
      if (search && commands.length) search.placeholder = "Search " + commands.length + " commands… (press /)";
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
        renderCategories();
        renderList();
      })
      .catch(function () {
        list.innerHTML = '<p class="cmd-empty">Command data could not be loaded. Run <code>sym commands --json</code> to inspect the manifest.</p>';
      });
  }

  /* Remote setup builder -------------------------------------------- */
  $$("[data-remote-builder]").forEach(function (builder) {
    var host = $("[data-remote-host]", builder);
    var name = $("[data-remote-name]", builder);
    var socket = $("[data-remote-socket]", builder);
    var binary = $("[data-remote-binary]", builder);
    var port = $("[data-remote-port]", builder);
    var withAgent = $("[data-remote-with-agent]", builder);
    var noStart = $("[data-remote-no-start]", builder);
    var noSelect = $("[data-remote-no-select]", builder);
    var output = $("[data-remote-output]", builder);

    function argument(value, flag) {
      if (!value) return "";
      return " " + flag + " " + (/[\s"]/.test(value) ? JSON.stringify(value) : value);
    }

    function update() {
      var command = "sym remote setup --host " + (host.value || "build.example.com");
      command += argument(name.value, "--name");
      command += argument(port.value, "--port");
      command += argument(socket.value, "--remote-socket");
      command += argument(binary.value, "--binary");
      if (withAgent.checked) command += " --with-agent";
      if (noStart.checked) command += " --no-start";
      if (noSelect.checked) command += " --no-select";
      output.textContent = command + "\n\n# inspect the saved servers\nsym remote list\n\n# follow the supervised daemon\nsym remote logs --lines 50";
    }

    [host, name, socket, binary, port].forEach(function (input) {
      input.addEventListener("input", update);
      input.addEventListener("change", update);
    });
    [withAgent, noStart, noSelect].forEach(function (input) {
      input.addEventListener("change", update);
    });
    update();
  });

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
