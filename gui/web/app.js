// Weboberfläche für den FreeSWITCH-Teams-SBC
// Kein Framework, keine externen Abhängigkeiten. Inhalte werden nur über textContent gesetzt.
"use strict";

const $ = (sel) => document.querySelector(sel);
const $$ = (sel) => Array.from(document.querySelectorAll(sel));

function el(tag, attrs = {}, ...children) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === undefined || v === null || v === false) continue;
    if (k === "class") node.className = v;
    else if (k === "text") node.textContent = v;
    else if (k.startsWith("on")) node.addEventListener(k.slice(2), v);
    else node.setAttribute(k, v === true ? "" : v);
  }
  for (const c of children) {
    if (c === null || c === undefined) continue;
    node.append(c instanceof Node ? c : document.createTextNode(String(c)));
  }
  return node;
}

class ApiError extends Error {
  constructor(status, message) { super(message); this.status = status; }
}

async function api(method, path, body) {
  const opts = { method, credentials: "same-origin", headers: { "X-Requested-With": "sbc-gui" } };
  if (body !== undefined) {
    opts.headers["Content-Type"] = "application/json";
    opts.body = JSON.stringify(body);
  }
  const res = await fetch("/api" + path, opts);
  if (res.status === 401 && path !== "/login") {
    showLogin();
    throw new ApiError(401, "Nicht angemeldet");
  }
  let data = null;
  if (res.status !== 204) {
    try { data = await res.json(); } catch { data = null; }
  }
  if (!res.ok) throw new ApiError(res.status, (data && data.error) || `Fehler ${res.status}`);
  return data;
}

// ---------------------------------------------------------------------------
// Formatierung
// ---------------------------------------------------------------------------

function duration(sec) {
  sec = Math.max(0, Math.floor(sec));
  const d = Math.floor(sec / 86400), h = Math.floor((sec % 86400) / 3600);
  const m = Math.floor((sec % 3600) / 60), s = sec % 60;
  if (d > 0) return `${d} T ${h} h ${m} min`;
  if (h > 0) return `${h} h ${m} min`;
  if (m > 0) return `${m} min ${s} s`;
  return `${s} s`;
}

function clock(sec) {
  sec = Math.max(0, Math.floor(sec));
  const h = Math.floor(sec / 3600), m = Math.floor((sec % 3600) / 60), s = sec % 60;
  const pad = (n) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}

function pill(text, kind) { return el("span", { class: `pill ${kind}`, text }); }

function gatewayReachable(g) {
  return g.status === "UP" ? pill("erreichbar", "ok") : pill(g.status === "DOWN" ? "nicht erreichbar" : g.status || "?", "bad");
}

function gatewayRegistration(g) {
  const s = g.state || "";
  if (s === "REGED") return pill("registriert", "ok");
  if (s === "NOREG") return pill("ohne Registrierung", "neutral");
  if (s === "TRYING" || s === "REGISTER" || s === "UNREGED") return pill(s, "warn");
  return pill(s || "?", "bad");
}

// ---------------------------------------------------------------------------
// Anmeldung
// ---------------------------------------------------------------------------

let timers = [];
let logSource = null;

function showLogin() {
  timers.forEach(clearInterval);
  timers = [];
  if (logSource) { logSource.close(); logSource = null; }
  $("#app-view").hidden = true;
  $("#login-view").hidden = false;
  $("#login-form input[name=username]").focus();
}

async function showApp() {
  $("#login-view").hidden = true;
  $("#app-view").hidden = false;
  try {
    const me = await api("GET", "/me");
    $("#fqdn").textContent = me.sbc_fqdn || "";
  } catch { /* egal */ }
  switchTab(location.hash.replace("#", "") || "overview");
  refreshStatus();
  refreshCalls();
  timers.push(setInterval(refreshStatus, 5000));
  timers.push(setInterval(refreshCalls, 3000));
  startLog();
}

$("#login-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const form = e.target;
  const btn = form.querySelector("button");
  btn.disabled = true;
  $("#login-error").textContent = "";
  try {
    await api("POST", "/login", { username: form.username.value, password: form.password.value });
    form.password.value = "";
    showApp();
  } catch (err) {
    $("#login-error").textContent = err.message;
  } finally {
    btn.disabled = false;
  }
});

$("#logout").addEventListener("click", async () => {
  try { await api("POST", "/logout"); } catch { /* egal */ }
  showLogin();
});

// ---------------------------------------------------------------------------
// Tabs
// ---------------------------------------------------------------------------

function switchTab(name) {
  if (!$(`#tab-${name}`)) name = "overview";
  $$(".tabs button").forEach((b) => b.classList.toggle("active", b.dataset.tab === name));
  $$(".tab").forEach((t) => { t.hidden = t.id !== `tab-${name}`; });
  history.replaceState(null, "", `#${name}`);
  if (name === "settings") loadSettings();
  if (name === "log") scrollLog();
}

$$(".tabs button").forEach((b) => b.addEventListener("click", () => switchTab(b.dataset.tab)));

// ---------------------------------------------------------------------------
// Übersicht
// ---------------------------------------------------------------------------

function setBanner(text, bad = false, action = null) {
  const b = $("#banner");
  b.hidden = !text;
  b.replaceChildren(text || "");
  if (action) b.append(" ", el("button", { class: "ghost", text: action.label, onclick: action.run }));
  b.classList.toggle("bad", bad);
}

async function cancelShutdown() {
  try {
    await api("POST", "/actions/cancel-shutdown");
    const btn = $("#cancel-shutdown");
    if (btn) btn.remove();
  } catch (err) {
    alert(err.message);
  }
  refreshStatus();
}

let lastStatusOk = true;

async function refreshStatus() {
  let st;
  try {
    st = await api("GET", "/status");
  } catch (err) {
    if (err.status === 401) return;
    lastStatusOk = false;
    setBanner(`FreeSWITCH nicht erreichbar: ${err.message}`, true);
    return;
  }
  lastStatusOk = true;

  if (st.shutdown_pending) {
    setBanner("Neustart vorgemerkt: FreeSWITCH startet neu, sobald gerade kein Gespräch läuft.", false,
      { label: "Neustart abbrechen", run: cancelShutdown });
  } else if (st.settings_pending) {
    setBanner("Geänderte Einstellungen sind gespeichert, aber noch nicht übernommen (Einstellungen › Übernehmen).");
  } else {
    setBanner("");
  }

  if (st.sbc_fqdn) $("#fqdn").textContent = st.sbc_fqdn;
  $("#ov-version").textContent = st.version || "–";
  $("#ov-uptime").textContent = duration(st.uptime_sec);
  $("#ov-sessions").textContent = `${st.sessions.active} von ${st.sessions.max}`;
  $("#ov-peak").textContent = String(st.sessions.peak);

  const cert = st.cert;
  if (cert) {
    $("#ov-cert-subject").textContent = cert.subject;
    $("#ov-cert-issuer").textContent = cert.issuer;
    const until = $("#ov-cert-until");
    until.replaceChildren(cert.not_after + " ");
    if (typeof cert.days_left === "number") {
      const kind = cert.days_left < 7 ? "bad" : cert.days_left < 21 ? "warn" : "ok";
      until.append(pill(cert.days_left < 0 ? "abgelaufen" : `noch ${cert.days_left} Tage`, kind));
    }
  } else {
    $("#ov-cert-subject").textContent = "Keine Angaben";
  }

  const gw = $("#gateways");
  gw.replaceChildren(...st.gateways.map((g) => el("tr", {},
    el("td", { text: g.name }),
    el("td", { text: g.profile }),
    el("td", { class: "muted", text: (g.proxy || "").replace(/^sips?:/, "") }),
    el("td", {}, gatewayReachable(g)),
    el("td", {}, gatewayRegistration(g)),
    el("td", { text: g.ping_ms != null ? `${g.ping_ms.toFixed(0)} ms` : "–" }),
    el("td", { text: `${g.calls_in} / ${g.calls_out}` }),
    el("td", { text: `${g.failed_in} / ${g.failed_out}` }),
  )));
  if (!st.gateways.length) gw.replaceChildren(el("tr", {}, el("td", { colspan: 8, class: "muted", text: "Keine Gateways" })));

  const pr = $("#profiles");
  pr.replaceChildren(...st.profiles.map((p) => el("tr", {},
    el("td", { text: p.name }),
    el("td", { class: "muted", text: p.data }),
    el("td", {}, pill(p.state, p.state.startsWith("RUNNING") ? "ok" : "bad")),
  )));
}

$$("[data-action]").forEach((btn) => btn.addEventListener("click", async () => {
  if (btn.dataset.confirm && !confirm(btn.dataset.confirm)) return;
  btn.disabled = true;
  const out = $("#action-result");
  out.textContent = "…";
  try {
    const r = await api("POST", `/actions/${btn.dataset.action}`);
    out.textContent = `${btn.textContent}: ${r.result || "OK"}`;
    setTimeout(refreshStatus, 1000);
  } catch (err) {
    out.textContent = `${btn.textContent}: ${err.message}`;
  } finally {
    btn.disabled = false;
  }
}));

// ---------------------------------------------------------------------------
// Gespräche
// ---------------------------------------------------------------------------

function callDirection(c) {
  const a = c.a_channel || "";
  if (a.startsWith("sofia/teams/")) return "Teams → Provider";
  if (a.startsWith("sofia/provider/")) return "Provider → Teams";
  return c.direction || "–";
}

function srtp(c) {
  const a = c.a_secure ? "🔒" : "–";
  const b = c.b_secure ? "🔒" : "–";
  return `${a} / ${b}`;
}

async function refreshCalls() {
  let data;
  try { data = await api("GET", "/calls"); } catch { return; }
  const calls = data.calls || [];
  const badge = $("#calls-badge");
  badge.hidden = calls.length === 0;
  badge.textContent = String(calls.length);
  $("#calls-empty").hidden = calls.length > 0;
  const now = Date.now() / 1000;
  $("#calls").replaceChildren(...calls.map((c) => el("tr", {},
    el("td", { text: c.created_epoch ? new Date(c.created_epoch * 1000).toLocaleTimeString("de-CH") : "–" }),
    el("td", { text: c.created_epoch ? clock(now - c.created_epoch) : "–" }),
    el("td", { text: callDirection(c) }),
    el("td", { text: c.cid_num || "–" }),
    el("td", { text: c.dest || "–" }),
    el("td", {}, pill(c.callstate || "?", c.callstate === "ACTIVE" ? "ok" : "warn")),
    el("td", { text: [c.a_codec, c.b_codec].filter(Boolean).join(" / ") || "–" }),
    el("td", { text: srtp(c) }),
    el("td", {}, el("button", {
      class: "danger", text: "Beenden",
      onclick: async (e) => {
        if (!confirm(`Gespräch ${c.cid_num || ""} → ${c.dest || ""} beenden?`)) return;
        e.target.disabled = true;
        try { await api("POST", `/calls/${c.uuid}/hangup`); } catch (err) { alert(err.message); }
        refreshCalls();
      },
    })),
  )));
}

// ---------------------------------------------------------------------------
// Log
// ---------------------------------------------------------------------------

const LOG_MAX = 2000;

function logClass(line) {
  if (/\[(ERR|CRIT|ALERT)\]/.test(line)) return "l-err";
  if (/\[WARNING\]/.test(line)) return "l-warn";
  if (/\[NOTICE\]/.test(line)) return "l-notice";
  if (/\[DEBUG\]/.test(line)) return "l-debug";
  return "";
}

function logMatches(line) {
  const f = $("#log-filter").value.trim().toLowerCase();
  return !f || line.toLowerCase().includes(f);
}

function appendLog(line) {
  const pre = $("#log");
  const div = el("div", { class: logClass(line), text: line });
  div.hidden = !logMatches(line);
  pre.append(div);
  while (pre.childElementCount > LOG_MAX) pre.firstElementChild.remove();
}

function scrollLog() {
  if ($("#log-follow").checked) {
    const pre = $("#log");
    pre.scrollTop = pre.scrollHeight;
  }
}

async function startLog() {
  $("#log").replaceChildren();
  try {
    const data = await api("GET", "/logs?limit=500");
    data.lines.forEach(appendLog);
    scrollLog();
  } catch { /* egal */ }
  if (logSource) logSource.close();
  logSource = new EventSource("/api/logs/stream");
  logSource.onopen = () => { $("#log-state").textContent = "verbunden"; };
  logSource.onerror = () => { $("#log-state").textContent = "Verbindung unterbrochen – neuer Versuch …"; };
  logSource.onmessage = (e) => {
    if ($("#log-pause").checked) return;
    appendLog(e.data);
    scrollLog();
  };
  logSource.addEventListener("gap", () => appendLog("… (Zeilen übersprungen)"));
}

$("#log-filter").addEventListener("input", () => {
  for (const div of $("#log").children) div.hidden = !logMatches(div.textContent);
});
$("#log-clear").addEventListener("click", () => $("#log").replaceChildren());

// ---------------------------------------------------------------------------
// Einstellungen
// ---------------------------------------------------------------------------

const SOURCE_LABEL = { gui: "Weboberfläche", env: ".env", standard: "Standard" };

function settingsResult(text, ok) {
  const r = $("#settings-result");
  r.textContent = text;
  r.className = "small " + (ok ? "ok" : "bad");
}

async function loadSettings() {
  let data;
  try { data = await api("GET", "/settings"); } catch (err) { settingsResult(err.message, false); return; }
  const container = $("#settings-fields");
  const groups = new Map();
  for (const f of data.fields) {
    if (!groups.has(f.group)) groups.set(f.group, []);
    groups.get(f.group).push(f);
  }
  container.replaceChildren(...[...groups].map(([name, fields]) => el("fieldset", { class: "group" },
    el("legend", { text: name }),
    ...fields.map(renderField),
  )));
}

function renderField(f) {
  const id = `set-${f.key}`;
  let input;
  if (f.kind === "select") {
    input = el("select", { id, name: f.key },
      ...f.options.map((o) => el("option", { value: o, text: o, selected: o === f.value })));
  } else if (f.kind === "password") {
    input = el("input", { id, name: f.key, type: "password", autocomplete: "new-password",
      placeholder: f.is_set ? "•••••••• (gesetzt)" : "nicht gesetzt" });
  } else {
    input = el("input", { id, name: f.key, type: f.kind === "number" ? "number" : "text", value: f.value });
  }
  return el("div", { class: "field" },
    el("label", { for: id }, f.label, el("span", { class: "src muted", text: `(${SOURCE_LABEL[f.source] || f.source})` })),
    input,
    el("div", { class: "help", text: f.help }),
  );
}

$("#settings-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const values = {};
  for (const input of $$("#settings-fields [name]")) values[input.name] = input.value;
  try {
    await api("PUT", "/settings", { values });
    settingsResult("Gespeichert. Wirksam nach «Übernehmen».", true);
    loadSettings();
    refreshStatus();
  } catch (err) {
    settingsResult(err.message, false);
  }
});

async function applySettings(mode) {
  const text = mode === "now"
    ? "FreeSWITCH jetzt neu starten? Alle laufenden Gespräche werden getrennt."
    : "FreeSWITCH neu starten, sobald gerade kein Gespräch läuft? Bis dahin werden Anrufe normal vermittelt.";
  if (!confirm(text)) return;
  try {
    await api("POST", "/apply", { mode });
    settingsResult(mode === "now"
      ? "FreeSWITCH startet neu …"
      : "Neustart vorgemerkt. Mit «Neustart abbrechen» lässt er sich zurücknehmen.", true);
    if (mode === "graceful") offerCancel();
    setTimeout(refreshStatus, 3000);
  } catch (err) {
    settingsResult(err.message, false);
  }
}

function offerCancel() {
  if ($("#cancel-shutdown")) return;
  const btn = el("button", { id: "cancel-shutdown", text: "Neustart abbrechen",
    onclick: async () => { await cancelShutdown(); settingsResult("Neustart abgebrochen.", true); } });
  $(".form-actions").append(btn);
}

$("#apply-graceful").addEventListener("click", () => applySettings("graceful"));
$("#apply-now").addEventListener("click", () => applySettings("now"));
$("#settings-reset").addEventListener("click", async () => {
  if (!confirm("Alle in der Weboberfläche geänderten Werte verwerfen? Danach gelten wieder die Werte aus der .env (nach «Übernehmen»).")) return;
  try {
    await api("DELETE", "/settings");
    settingsResult("Zurückgesetzt. Wirksam nach «Übernehmen».", true);
    loadSettings();
  } catch (err) {
    settingsResult(err.message, false);
  }
});

// ---------------------------------------------------------------------------
// Start
// ---------------------------------------------------------------------------

(async () => {
  try {
    await api("GET", "/me");
    showApp();
  } catch {
    showLogin();
  }
})();
