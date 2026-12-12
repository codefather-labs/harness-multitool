// Multitool Harness Browser — Manifest V3 service worker (CON-233, IF-29).
// Connects to `multitool chrome native-host` via Chrome Native Messaging (`dev.harness_multitool.chrome`)
// and executes live tab operations for any model/adapter connected to `multitool-daemon`.

const HOST_NAME = "dev.harness_multitool.chrome";
const CHUNK_SIZE = 600 * 1024; // stay well under Chrome Native Messaging 1 MB message limit
const MAX_OBSERVE_ITEMS = 200;
const MULTITOOL_GROUP_TITLE = "Multitool";
const MULTITOOL_GROUP_COLOR = "orange";

let port = null;
let connected = false;
let lastError = null;
let reconnectTimer = null;
const groupLocks = new Map(); // windowId -> Promise chain

// Per-tab CDP observation buffers (console & network).
const observed = new Map(); // tabId -> { attached: boolean, console: [], network: [] }

function getObserveState(tabId) {
  let state = observed.get(tabId);
  if (!state) {
    state = { attached: false, console: [], network: [] };
    observed.set(tabId, state);
  }
  return state;
}

function pushRing(arr, item) {
  arr.push(item);
  if (arr.length > MAX_OBSERVE_ITEMS) arr.shift();
}

chrome.debugger.onEvent.addListener((source, method, params) => {
  const tabId = source.tabId;
  if (tabId == null) return;
  const state = getObserveState(tabId);
  if (method === "Runtime.consoleAPICalled") {
    const args = (params.args || []).map((a) => (a.value !== undefined ? String(a.value) : a.description || a.type || ""));
    pushRing(state.console, {
      level: params.type || "log",
      text: args.join(" "),
      ts: params.timestamp || Date.now(),
    });
  } else if (method === "Runtime.exceptionThrown") {
    const details = params.exceptionDetails || {};
    pushRing(state.console, {
      level: "error",
      text: (details.exception && details.exception.description) || details.text || "Uncaught exception",
      ts: params.timestamp || Date.now(),
    });
  } else if (method === "Network.responseReceived") {
    const res = params.response || {};
    pushRing(state.network, {
      requestId: params.requestId,
      url: res.url,
      status: res.status,
      mimeType: res.mimeType,
      type: params.type,
      ts: Date.now(),
    });
  } else if (method === "Network.loadingFailed") {
    pushRing(state.network, {
      requestId: params.requestId,
      error: params.errorText || "failed",
      type: params.type,
      ts: Date.now(),
    });
  }
});

chrome.debugger.onDetach.addListener((source) => {
  if (source.tabId != null) {
    const state = observed.get(source.tabId);
    if (state) state.attached = false;
  }
});

chrome.tabs.onRemoved.addListener((tabId) => {
  observed.delete(tabId);
});

async function ensureDebugger(tabId) {
  const state = getObserveState(tabId);
  if (state.attached) return;
  await chrome.debugger.attach({ tabId }, "1.3");
  state.attached = true;
  await chrome.debugger.sendCommand({ tabId }, "Runtime.enable");
  await chrome.debugger.sendCommand({ tabId }, "Network.enable");
}

function postSafe(msg) {
  if (!port) return;
  try {
    port.postMessage(msg);
  } catch (err) {
    lastError = String(err);
    connected = false;
    port = null;
    scheduleReconnect();
  }
}

async function sendReply(id, ok, result, error) {
  let tabsCount = null;
  try {
    const tabs = await chrome.tabs.query({});
    tabsCount = tabs.length;
  } catch (_) {}

  const payload = { type: "reply", id, ok, result: ok ? result : null, error: ok ? null : String(error || "unknown error"), tabs_count: tabsCount };
  const serialized = JSON.stringify(payload);
  if (serialized.length <= CHUNK_SIZE) {
    postSafe(payload);
    return;
  }
  // Split oversized replies (e.g. full-page PNG screenshots) into <600 KB chunks.
  const total = Math.ceil(serialized.length / CHUNK_SIZE);
  for (let i = 0; i < total; i++) {
    postSafe({
      type: "chunk",
      id,
      index: i,
      total,
      data: serialized.slice(i * CHUNK_SIZE, (i + 1) * CHUNK_SIZE),
    });
  }
}

function scheduleReconnect(delayMs = 3000) {
  if (reconnectTimer) clearTimeout(reconnectTimer);
  reconnectTimer = setTimeout(() => {
    reconnectTimer = null;
    connectNative();
  }, delayMs);
}

async function connectNative() {
  if (port) return;
  try {
    const p = chrome.runtime.connectNative(HOST_NAME);
    port = p;
    connected = true;
    lastError = null;

    p.onMessage.addListener((msg) => {
      if (!msg || typeof msg !== "object") return;
      if (msg.type === "cmd" && msg.id && msg.op) {
        handleCommand(msg.op, msg.params || {})
          .then((res) => sendReply(msg.id, true, res, null))
          .catch((err) => sendReply(msg.id, false, null, err && err.message ? err.message : String(err)));
      }
    });

    p.onDisconnect.addListener(() => {
      const err = chrome.runtime.lastError;
      lastError = err ? err.message : "disconnected";
      connected = false;
      port = null;
      scheduleReconnect(3000);
    });

    let tabsCount = 0;
    try {
      tabsCount = (await chrome.tabs.query({})).length;
    } catch (_) {}
    postSafe({
      type: "hello",
      extension_version: chrome.runtime.getManifest().version,
      browser: navigator.userAgent,
      tabs_count: tabsCount,
    });
  } catch (err) {
    lastError = String(err);
    connected = false;
    port = null;
    scheduleReconnect(5000);
  }
}

async function resolveTab(tabId) {
  if (tabId != null) {
    return await chrome.tabs.get(Number(tabId));
  }
  const [active] = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
  if (active) return active;
  const all = await chrome.tabs.query({});
  if (all.length > 0) return all[0];
  throw new Error("No open browser tabs found");
}

async function waitForTabComplete(tabId, timeoutMs = 15000) {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    const tab = await chrome.tabs.get(tabId);
    if (tab.status === "complete") return tab;
    await new Promise((r) => setTimeout(r, 150));
  }
  return await chrome.tabs.get(tabId);
}

async function ensureMultitoolTabGroup(tab) {
  if (!tab || tab.id == null || tab.pinned) return null;
  if (!chrome.tabs || typeof chrome.tabs.group !== "function" || !chrome.tabGroups) return null;
  const windowKey = tab.windowId != null ? tab.windowId : "default";
  const prev = groupLocks.get(windowKey) || Promise.resolve();
  let release;
  const gate = new Promise((resolve) => {
    release = resolve;
  });
  const chain = prev.then(() => gate);
  groupLocks.set(windowKey, chain);
  await prev;
  try {
    const query = { title: MULTITOOL_GROUP_TITLE };
    if (tab.windowId != null) query.windowId = tab.windowId;
    const groups = await chrome.tabGroups.query(query);
    if (groups && groups.length > 0) {
      const groupId = groups[0].id;
      if (tab.groupId !== groupId) {
        await chrome.tabs.group({ groupId, tabIds: [tab.id] });
      }
      return groupId;
    }
    const groupOpts = { tabIds: [tab.id] };
    if (tab.windowId != null) groupOpts.createProperties = { windowId: tab.windowId };
    const groupId = await chrome.tabs.group(groupOpts);
    await chrome.tabGroups.update(groupId, {
      title: MULTITOOL_GROUP_TITLE,
      color: MULTITOOL_GROUP_COLOR,
      collapsed: false,
    });
    return groupId;
  } catch (_) {
    return null;
  } finally {
    release();
    if (groupLocks.get(windowKey) === chain) groupLocks.delete(windowKey);
  }
}

async function handleTabs(params) {
  const action = params.action || "list";
  if (action === "list") {
    const tabs = await chrome.tabs.query({});
    return {
      tabs: tabs.map((t) => ({
        id: t.id,
        window_id: t.windowId,
        group_id: t.groupId != null ? t.groupId : -1,
        active: Boolean(t.active),
        title: t.title || "",
        url: t.url || "",
        status: t.status || "",
      })),
    };
  }
  if (action === "open") {
    const tab = await chrome.tabs.create({ url: params.url || "about:blank", active: params.active !== false });
    await ensureMultitoolTabGroup(tab);
    if (params.url && params.wait !== false) {
      const done = await waitForTabComplete(tab.id, 15000);
      return { id: done.id, title: done.title || "", url: done.url || "", status: done.status || "" };
    }
    return { id: tab.id, title: tab.title || "", url: tab.url || "", status: tab.status || "" };
  }
  if (action === "close") {
    const tab = await resolveTab(params.tab_id);
    await chrome.tabs.remove(tab.id);
    return { closed: tab.id };
  }
  if (action === "activate") {
    const tab = await resolveTab(params.tab_id);
    await ensureMultitoolTabGroup(tab);
    await chrome.tabs.update(tab.id, { active: true });
    if (tab.windowId != null) {
      try {
        await chrome.windows.update(tab.windowId, { focused: true });
      } catch (_) {}
    }
    return { id: tab.id, title: tab.title || "", url: tab.url || "" };
  }
  throw new Error(`Unknown tabs action: ${action}`);
}

async function handleNavigate(params) {
  const tab = await resolveTab(params.tab_id);
  await ensureMultitoolTabGroup(tab);
  const action = params.action || "goto";
  if (action === "goto") {
    if (!params.url) throw new Error("url is required for navigate goto");
    await chrome.tabs.update(tab.id, { url: params.url });
  } else if (action === "back") {
    await chrome.tabs.goBack(tab.id);
  } else if (action === "forward") {
    await chrome.tabs.goForward(tab.id);
  } else if (action === "reload") {
    await chrome.tabs.reload(tab.id);
  } else {
    throw new Error(`Unknown navigate action: ${action}`);
  }
  const done = await waitForTabComplete(tab.id, params.timeout_ms || 15000);
  return { id: done.id, title: done.title || "", url: done.url || "", status: done.status || "" };
}

async function handleRead(params) {
  const tab = await resolveTab(params.tab_id);
  await ensureMultitoolTabGroup(tab);
  const mode = params.mode || "tree";
  const selector = params.selector || null;
  const maxChars = Number(params.max_chars || 20000);

  const [{ result }] = await chrome.scripting.executeScript({
    target: { tabId: tab.id },
    func: (modeArg, selectorArg, maxCharsArg) => {
      const root = selectorArg ? document.querySelector(selectorArg) : document.body || document.documentElement;
      if (!root) return { error: `Selector not found: ${selectorArg}` };
      const clip = (s) => (s.length > maxCharsArg ? s.slice(0, maxCharsArg) + "\n…[truncated]" : s);

      if (modeArg === "text") {
        return { url: location.href, title: document.title, text: clip((root.innerText || "").trim()) };
      }
      if (modeArg === "html") {
        return { url: location.href, title: document.title, html: clip(root.outerHTML || "") };
      }

      // Compact interactive DOM/accessibility tree with stable ephemeral refs e1..eN.
      window.__multitoolRefs = Object.create(null);
      let nextRef = 1;
      const lines = [];
      const interactiveTags = new Set(["A", "BUTTON", "INPUT", "TEXTAREA", "SELECT", "OPTION", "SUMMARY", "LABEL"]);
      const walk = (el, depth) => {
        if (!el || el.nodeType !== 1 || lines.length >= 400) return;
        const tag = el.tagName;
        if (tag === "SCRIPT" || tag === "STYLE" || tag === "NOSCRIPT" || tag === "SVG") return;
        const style = getComputedStyle(el);
        const isFileInput = tag === "INPUT" && (el.type || "").toLowerCase() === "file";
        if ((style.display === "none" || style.visibility === "hidden") && !isFileInput) return;

        const role = el.getAttribute("role") || "";
        const isInteractive =
          interactiveTags.has(tag) ||
          el.isContentEditable ||
          el.hasAttribute("onclick") ||
          ["button", "link", "textbox", "checkbox", "radio", "combobox", "tab", "menuitem"].includes(role);
        const isHeading = /^H[1-6]$/.test(tag);
        const directText = Array.from(el.childNodes)
          .filter((n) => n.nodeType === 3)
          .map((n) => n.textContent.trim())
          .filter(Boolean)
          .join(" ")
          .slice(0, 140);
        const label = (
          el.getAttribute("aria-label") ||
          el.getAttribute("placeholder") ||
          el.getAttribute("title") ||
          directText ||
          (isInteractive ? (el.innerText || "").trim().slice(0, 100) : "")
        ).replace(/\s+/g, " ").trim();

        if (isInteractive || isHeading || (directText && depth < 12)) {
          const ref = isInteractive ? `e${nextRef++}` : null;
          if (ref) window.__multitoolRefs[ref] = el;
          const indent = "  ".repeat(Math.min(depth, 8));
          const kind = isFileInput ? 'input[type="file"]' : role || tag.toLowerCase();
          const val = tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" ? ` value=${JSON.stringify(el.value || "")}` : "";
          const accept = isFileInput && el.getAttribute("accept") ? ` accept=${JSON.stringify(el.getAttribute("accept"))}` : "";
          const href = tag === "A" && el.getAttribute("href") ? ` href=${JSON.stringify(el.getAttribute("href").slice(0, 120))}` : "";
          lines.push(`${indent}${ref ? `[${ref}] ` : ""}${kind}${label ? ` "${label}"` : ""}${accept}${val}${href}`);
        }
        for (const child of el.children) walk(child, depth + 1);
      };
      walk(root, 0);
      return {
        url: location.href,
        title: document.title,
        refs: nextRef - 1,
        tree: clip(lines.join("\n")),
      };
    },
    args: [mode, selector, maxChars],
  });
  if (result && result.error) throw new Error(result.error);
  return result;
}

async function handleAct(params) {
  const tab = await resolveTab(params.tab_id);
  await ensureMultitoolTabGroup(tab);
  const action = params.action;
  if (!action) throw new Error("action is required");

  if (action === "wait") {
    const ms = Math.min(Number(params.timeout_ms || 1000), 30000);
    await new Promise((r) => setTimeout(r, ms));
    return { waited_ms: ms };
  }

  // Native local file upload via CDP DOM.setFileInputFiles (works under strict CSP and on hidden
  // <input type="file"> without opening a system file picker, CON-233).
  if (action === "upload_file") {
    const rawFiles = Array.isArray(params.paths)
      ? params.paths
      : params.file_path
        ? [params.file_path]
        : [];
    const files = rawFiles.map((p) => String(p || "").trim()).filter(Boolean);
    if (files.length === 0) {
      throw new Error("paths (or file_path) is required for upload_file");
    }
    await ensureDebugger(tab.id);
    await chrome.debugger.sendCommand({ tabId: tab.id }, "DOM.enable");
    const doc = await chrome.debugger.sendCommand({ tabId: tab.id }, "DOM.getDocument", {
      depth: -1,
      pierce: true,
    });
    const rootNodeId = doc && doc.root ? doc.root.nodeId : 0;
    let nodeId = 0;
    let markerToken = null;
    try {
      if (!params.ref && params.selector && rootNodeId) {
        try {
          const found = await chrome.debugger.sendCommand({ tabId: tab.id }, "DOM.querySelector", {
            nodeId: rootNodeId,
            selector: params.selector,
          });
          nodeId = found && found.nodeId ? found.nodeId : 0;
        } catch (_) {
          nodeId = 0;
        }
      }
      if (!nodeId && !params.ref && !params.selector && rootNodeId) {
        try {
          const found = await chrome.debugger.sendCommand({ tabId: tab.id }, "DOM.querySelector", {
            nodeId: rootNodeId,
            selector: 'input[type="file"]',
          });
          nodeId = found && found.nodeId ? found.nodeId : 0;
        } catch (_) {
          nodeId = 0;
        }
      }
      if (!nodeId && rootNodeId) {
        markerToken = `mt-upload-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
        const [{ result: tagged }] = await chrome.scripting.executeScript({
          target: { tabId: tab.id },
          func: (refArg, selArg, token) => {
            const deepQuery = (root, sel) => {
              const direct = root.querySelector(sel);
              if (direct) return direct;
              for (const node of root.querySelectorAll("*")) {
                if (node.shadowRoot) {
                  const inside = deepQuery(node.shadowRoot, sel);
                  if (inside) return inside;
                }
              }
              return null;
            };
            let el = null;
            if (refArg && window.__multitoolRefs && window.__multitoolRefs[refArg]) {
              el = window.__multitoolRefs[refArg];
            }
            if (!el && selArg) el = deepQuery(document, selArg);
            if (!el) el = deepQuery(document, 'input[type="file"]');
            if (!el) return { found: false };
            el.setAttribute("data-multitool-upload-target", token);
            return { found: true, tag: el.tagName, type: el.type || "" };
          },
          args: [params.ref || null, params.selector || null, markerToken],
        });
        if (tagged && tagged.found) {
          const doc2 = await chrome.debugger.sendCommand({ tabId: tab.id }, "DOM.getDocument", {
            depth: -1,
            pierce: true,
          });
          const found = await chrome.debugger.sendCommand({ tabId: tab.id }, "DOM.querySelector", {
            nodeId: doc2 && doc2.root ? doc2.root.nodeId : rootNodeId,
            selector: `[data-multitool-upload-target="${markerToken}"]`,
          });
          nodeId = found && found.nodeId ? found.nodeId : 0;
        }
      }
      if (!nodeId) {
        throw new Error(
          `File input element not found (ref=${params.ref || ""}, selector=${params.selector || 'input[type="file"]'})`
        );
      }
      await chrome.debugger.sendCommand({ tabId: tab.id }, "DOM.setFileInputFiles", {
        nodeId,
        files,
      });
      return { ok: true, action: "upload_file", files, count: files.length };
    } finally {
      if (markerToken) {
        try {
          await chrome.scripting.executeScript({
            target: { tabId: tab.id },
            func: (token) => {
              const el = document.querySelector(`[data-multitool-upload-target="${token}"]`);
              if (el) el.removeAttribute("data-multitool-upload-target");
            },
            args: [markerToken],
          });
        } catch (_) {}
      }
    }
  }

  // Coordinate click/hover/press_key via CDP when (x, y) is provided.
  if ((action === "click" || action === "double_click" || action === "right_click" || action === "hover") && params.x != null && params.y != null) {
    await ensureDebugger(tab.id);
    const x = Number(params.x);
    const y = Number(params.y);
    const button = action === "right_click" ? "right" : "left";
    const clickCount = action === "double_click" ? 2 : 1;
    await chrome.debugger.sendCommand({ tabId: tab.id }, "Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
    if (action !== "hover") {
      await chrome.debugger.sendCommand({ tabId: tab.id }, "Input.dispatchMouseEvent", { type: "mousePressed", x, y, button, clickCount });
      await chrome.debugger.sendCommand({ tabId: tab.id }, "Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button, clickCount });
    }
    return { ok: true, action, x, y };
  }

  const [{ result }] = await chrome.scripting.executeScript({
    target: { tabId: tab.id },
    func: (p) => {
      const findTarget = () => {
        if (p.ref && window.__multitoolRefs && window.__multitoolRefs[p.ref]) return window.__multitoolRefs[p.ref];
        if (p.selector) return document.querySelector(p.selector);
        return document.activeElement || document.body;
      };
      const el = findTarget();
      if (!el && p.action !== "scroll" && p.action !== "press_key") {
        return { error: `Element not found (ref=${p.ref || ""}, selector=${p.selector || ""})` };
      }
      if (el && el.scrollIntoView) {
        try { el.scrollIntoView({ block: "center", inline: "center" }); } catch (_) {}
      }
      switch (p.action) {
        case "click":
          el.focus && el.focus();
          el.click();
          return { ok: true, action: "click", tag: el.tagName };
        case "double_click":
          el.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, cancelable: true }));
          return { ok: true, action: "double_click", tag: el.tagName };
        case "right_click":
          el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2 }));
          return { ok: true, action: "right_click", tag: el.tagName };
        case "hover":
          el.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
          el.dispatchEvent(new MouseEvent("mouseenter", { bubbles: true }));
          return { ok: true, action: "hover", tag: el.tagName };
        case "fill":
        case "type": {
          const text = String(p.text ?? p.value ?? "");
          el.focus && el.focus();
          if ("value" in el) {
            el.value = p.action === "fill" ? text : (el.value || "") + text;
            el.dispatchEvent(new Event("input", { bubbles: true }));
            el.dispatchEvent(new Event("change", { bubbles: true }));
          } else if (el.isContentEditable) {
            el.textContent = p.action === "fill" ? text : (el.textContent || "") + text;
            el.dispatchEvent(new Event("input", { bubbles: true }));
          }
          return { ok: true, action: p.action, length: text.length };
        }
        case "select": {
          const val = String(p.value ?? p.text ?? "");
          el.value = val;
          el.dispatchEvent(new Event("change", { bubbles: true }));
          return { ok: true, action: "select", value: el.value };
        }
        case "press_key": {
          const key = String(p.key || "Enter");
          const target = el || document.activeElement || document.body;
          target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true }));
          target.dispatchEvent(new KeyboardEvent("keyup", { key, bubbles: true, cancelable: true }));
          if (key === "Enter" && target.form) {
            try { target.form.requestSubmit(); } catch (_) {}
          }
          return { ok: true, action: "press_key", key };
        }
        case "scroll": {
          const dy = Number(p.delta_y ?? 500);
          const dx = Number(p.delta_x ?? 0);
          window.scrollBy(dx, dy);
          return { ok: true, action: "scroll", scroll_x: window.scrollX, scroll_y: window.scrollY };
        }
        default:
          return { error: `Unknown act action: ${p.action}` };
      }
    },
    args: [params],
  });
  if (result && result.error) throw new Error(result.error);
  return result;
}

async function evalViaCdp(tabId, code) {
  await ensureDebugger(tabId);
  const run = async (expression) =>
    await chrome.debugger.sendCommand({ tabId }, "Runtime.evaluate", {
      expression,
      awaitPromise: true,
      returnByValue: true,
    });
  const errOf = (res) => {
    const ex = res && res.exceptionDetails;
    if (!ex) return null;
    return (ex.exception && ex.exception.description) || ex.text || "Runtime.evaluate failed";
  };
  // Try async statement block first, then expression-style script (e.g. `document.title`).
  const stmtRes = await run(`(async () => { ${code} })()`);
  const stmtErr = errOf(stmtRes);
  if (!stmtErr) {
    const hasVal = stmtRes && stmtRes.result && stmtRes.result.type !== "undefined";
    if (hasVal) {
      return { value: "value" in stmtRes.result ? stmtRes.result.value : null };
    }
    const exprRes = await run(`(${code})`);
    if (!errOf(exprRes) && exprRes && exprRes.result && "value" in exprRes.result) {
      return { value: exprRes.result.value };
    }
    return { value: null };
  }
  const exprRes = await run(`(${code})`);
  const exprErr = errOf(exprRes);
  if (!exprErr) {
    return { value: exprRes && exprRes.result && "value" in exprRes.result ? exprRes.result.value : null };
  }
  throw new Error(exprErr || stmtErr);
}

async function handleEval(params) {
  const tab = await resolveTab(params.tab_id);
  await ensureMultitoolTabGroup(tab);
  if (!params.script) throw new Error("script is required");
  // When debugger is already attached to this tab, CDP Runtime.evaluate avoids page CSP issues immediately.
  if (getObserveState(tab.id).attached) {
    return await evalViaCdp(tab.id, params.script);
  }
  const [{ result }] = await chrome.scripting.executeScript({
    target: { tabId: tab.id },
    world: "MAIN",
    func: async (code) => {
      try {
        const fn = new Function(`return (async () => { ${code} })();`);
        let val = await fn();
        if (val === undefined) {
          // Also support expression-style scripts like `document.title`
          const expr = new Function(`return (${code});`);
          val = await expr();
        }
        return { ok: true, value: val === undefined ? null : JSON.parse(JSON.stringify(val)) };
      } catch (err) {
        try {
          const expr = new Function(`return (${code});`);
          const val = await expr();
          return { ok: true, value: val === undefined ? null : JSON.parse(JSON.stringify(val)) };
        } catch (err2) {
          return { ok: false, error: String(err2 && err2.message ? err2.message : err) };
        }
      }
    },
    args: [params.script],
  });
  if (result && result.ok) {
    return { value: result.value };
  }
  const errMsg = (result && result.error) || "eval failed";
  // Transparently bypass strict page CSP (`unsafe-eval` blocked on LinkedIn, X, GitHub, etc.) via CDP Runtime.evaluate (CON-233).
  if (/Content Security Policy|unsafe-eval|EvalError/i.test(errMsg)) {
    return await evalViaCdp(tab.id, params.script);
  }
  throw new Error(errMsg);
}

async function handleScreenshot(params) {
  const tab = await resolveTab(params.tab_id);
  await ensureMultitoolTabGroup(tab);
  if (params.full_page) {
    await ensureDebugger(tab.id);
    const shot = await chrome.debugger.sendCommand({ tabId: tab.id }, "Page.captureScreenshot", {
      format: "png",
      captureBeyondViewport: true,
    });
    return { png_base64: shot.data, tab_id: tab.id, url: tab.url || "", full_page: true };
  }
  await chrome.tabs.update(tab.id, { active: true });
  const dataUrl = await chrome.tabs.captureVisibleTab(tab.windowId, { format: "png" });
  const prefix = "data:image/png;base64,";
  const pngBase64 = dataUrl.startsWith(prefix) ? dataUrl.slice(prefix.length) : dataUrl;
  return { png_base64: pngBase64, tab_id: tab.id, url: tab.url || "", full_page: false };
}

async function handleObserve(params) {
  const tab = await resolveTab(params.tab_id);
  await ensureMultitoolTabGroup(tab);
  const kind = params.kind || "console";
  const limit = Math.min(Number(params.limit || 50), MAX_OBSERVE_ITEMS);

  if (kind === "cookies") {
    const cookies = await chrome.cookies.getAll({ url: tab.url });
    return {
      url: tab.url,
      cookies: cookies.slice(0, limit).map((c) => ({
        name: c.name,
        domain: c.domain,
        path: c.path,
        secure: c.secure,
        http_only: c.httpOnly,
        same_site: c.sameSite,
      })),
    };
  }

  await ensureDebugger(tab.id);
  const state = getObserveState(tab.id);
  const list = kind === "network" ? state.network : state.console;
  const items = list.slice(-limit);
  if (params.clear) list.length = 0;
  return { tab_id: tab.id, kind, count: items.length, items };
}

async function handleCommand(op, params) {
  switch (op) {
    case "tabs":
      return await handleTabs(params);
    case "navigate":
      return await handleNavigate(params);
    case "read":
      return await handleRead(params);
    case "act":
      return await handleAct(params);
    case "eval":
      return await handleEval(params);
    case "screenshot":
      return await handleScreenshot(params);
    case "observe":
      return await handleObserve(params);
    default:
      throw new Error(`Unsupported chrome op: ${op}`);
  }
}

chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
  if (msg && msg.type === "popup_status") {
    chrome.tabs.query({}).then((tabs) => {
      sendResponse({ connected, lastError, tabsCount: tabs.length, hostName: HOST_NAME, extensionId: chrome.runtime.id });
    });
    return true;
  }
  if (msg && msg.type === "popup_reconnect") {
    if (port) {
      try { port.disconnect(); } catch (_) {}
      port = null;
      connected = false;
    }
    connectNative().then(() => sendResponse({ connected, lastError }));
    return true;
  }
});

chrome.alarms.create("multitool-keepalive", { periodInMinutes: 1 });
chrome.alarms.onAlarm.addListener((alarm) => {
  if (alarm.name === "multitool-keepalive" && !port) connectNative();
});

chrome.runtime.onStartup.addListener(() => connectNative());
chrome.runtime.onInstalled.addListener(() => connectNative());
connectNative();
