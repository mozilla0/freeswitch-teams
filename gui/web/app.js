// Weboberfläche für den FreeSWITCH-Teams-SBC
// Kein Framework, keine externen Abhängigkeiten. Inhalte werden nur über textContent gesetzt.
"use strict";

const $ = (sel) => document.querySelector(sel);
const $$ = (sel) => Array.from(document.querySelectorAll(sel));

// Anzeige für Ja/Nein-Werte; gespeichert wird weiterhin true/false
const OPTION_KEYS = { true: "on", false: "off", maennlich: "voice.male", weiblich: "voice.female", eigene: "own", arpeggio: "melody1", klavier: "melody2" };
function optionText(o) {
  if (o === "") return t("off");
  if (/^\d$/.test(o)) return `*${o}`;
  return OPTION_KEYS[o] ? t(OPTION_KEYS[o]) : o;
}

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
  constructor(status, message, reauth = false) { super(message); this.status = status; this.reauth = reauth; }
}

let me = null;
let clusterRole = null; // null = einzelner SBC, sonst "primary" oder "secondary"

async function api(method, path, body, { poll = false, base = "/api" } = {}) {
  const opts = { method, credentials: "same-origin", headers: { "X-Requested-With": "sbc-gui" } };
  if (poll) opts.headers["X-SBC-Poll"] = "1";
  if (body !== undefined) {
    opts.headers["Content-Type"] = "application/json";
    opts.body = JSON.stringify(body);
  }
  const res = await fetch(base + path, opts);
  let data = null;
  if (res.status !== 204) {
    try { data = await res.json(); } catch { data = null; }
  }
  if (!res.ok) {
    let msg = (data && data.error) || t("err.http", res.status);
    const reauth = msg.startsWith("REAUTH:");
    if (reauth) {
      msg = translateServer(msg.replace(/^REAUTH:\s*/, ""));
      showReauth(msg);
    } else if (res.status === 401) {
      showLogin();
    }
    throw new ApiError(res.status, reauth ? msg : translateServer(msg), reauth);
  }
  return data;
}

// ---------------------------------------------------------------------------
// Formatierung (Schweizer Format)
// ---------------------------------------------------------------------------

const pad = (n) => String(n).padStart(2, "0");

function dateCH(d) {
  if (!(d instanceof Date) || isNaN(d)) return "–";
  return `${pad(d.getDate())}.${pad(d.getMonth() + 1)}.${d.getFullYear()}`;
}

function timeCH(d) {
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

function numCH(n) {
  return String(n).replace(/\B(?=(\d{3})+(?!\d))/g, "'");
}

function duration(sec) {
  sec = Math.max(0, Math.floor(sec));
  const d = Math.floor(sec / 86400), h = Math.floor((sec % 86400) / 3600);
  const m = Math.floor((sec % 3600) / 60), s = sec % 60;
  if (d > 0) return t("dur.d", d, h, m);
  if (h > 0) return t("dur.h", h, m);
  if (m > 0) return t("dur.m", m, s);
  return t("dur.s", s);
}

function clock(sec) {
  sec = Math.max(0, Math.floor(sec));
  const h = Math.floor(sec / 3600), m = Math.floor((sec % 3600) / 60), s = sec % 60;
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}

function pill(text, kind, title) { return el("span", { class: `pill ${kind}`, text, title }); }

function expiryPill(days) {
  if (typeof days !== "number") return "";
  const kind = days <= 14 ? "bad" : days <= 30 ? "warn" : "ok";
  return pill(days < 0 ? t("expired") : t("daysLeft", numCH(days)), kind);
}

function gatewayReachable(g) {
  return g.status === "UP" ? pill(t("reachable"), "ok") : pill(g.status === "DOWN" ? t("unreachable") : g.status || "?", "bad");
}

function gatewayRegistration(g) {
  const s = g.state || "";
  if (s === "REGED") return pill(t("registered"), "ok");
  if (s === "NOREG") return pill(t("noRegistration"), "neutral");
  if (s === "TRYING" || s === "REGISTER" || s === "UNREGED") return pill(s, "warn");
  return pill(s || "?", "bad");
}

const isAdmin = () => me && me.role === "admin";

// ---------------------------------------------------------------------------
// Anmeldung
// ---------------------------------------------------------------------------

let timers = [];
let logSource = null;
let reauthActive = false;

function showLogin() {
  timers.forEach(clearInterval);
  timers = [];
  if (logSource) { logSource.close(); logSource = null; }
  me = null;
  $("#app-view").hidden = true;
  $("#login-view").hidden = false;
  const err = new URLSearchParams(location.search).get("login_error");
  $("#login-error").textContent = translateServer(err || "");
  if (location.pathname !== "/login") history.replaceState(null, "", "/login");
}

function showReauth(msg) {
  reauthActive = true;
  setBanner(msg, true, { label: t("reauth"), run: () => { location.href = "/auth/login?reauth=1"; } });
}

async function showApp() {
  $("#login-view").hidden = true;
  $("#app-view").hidden = false;
  if (location.pathname !== "/") history.replaceState(null, "", "/" + location.hash);

  $("#user-name").textContent = me.name || me.upn;
  $("#user-name").title = me.upn;
  $("#user-role").textContent = isAdmin() ? t("role.admin") : t("role.reader");
  $("#version-link").textContent = t("version", me.version);
  if (me.sbc_fqdn) $("#fqdn").textContent = me.sbc_fqdn;
  $$(".admin-only").forEach((n) => { n.hidden = !isAdmin(); });
  $("#readonly-hint").hidden = isAdmin();

  switchTab(location.hash.replace("#", "") || "overview");
  refreshStatus();
  refreshCalls();
  timers.push(setInterval(refreshStatus, 5000));
  timers.push(setInterval(refreshCalls, 3000));
  if (isAdmin()) startLog();
}

$("#logout").addEventListener("click", async () => {
  try {
    const r = await api("POST", "/logout", undefined, { base: "/auth" });
    location.href = r.logout_url || "/login";
  } catch {
    location.href = "/login";
  }
});

// ---------------------------------------------------------------------------
// Bereiche
// ---------------------------------------------------------------------------

function switchTab(name) {
  const btn = $(`.menu button[data-tab="${name}"]`);
  if (!$(`#tab-${name}`) || (btn && btn.hidden)) name = "overview";
  $$(".menu button").forEach((b) => b.classList.toggle("active", b.dataset.tab === name));
  $$(".tab").forEach((t) => { t.hidden = t.id !== `tab-${name}`; });
  history.replaceState(null, "", `#${name}`);
  if (name === "settings") loadSettings();
  if (name === "log") scrollLog();
  if (name === "history") loadHistory();
  if (name === "version") loadVersion();
}

$$(".menu button").forEach((b) => b.addEventListener("click", () => switchTab(b.dataset.tab)));
$("#version-link").addEventListener("click", (e) => { e.preventDefault(); switchTab("version"); });

// ---------------------------------------------------------------------------
// Übersicht
// ---------------------------------------------------------------------------

function setBanner(text, bad = false, action = null) {
  const b = $("#banner");
  b.hidden = !text;
  b.replaceChildren(el("span", { text: text || "" }));
  if (action) b.append(el("button", { class: "btn secondary small-btn", text: action.label, onclick: action.run }));
  b.classList.toggle("bad", bad);
}

async function cancelShutdown() {
  try {
    await api("POST", "/actions/cancel-shutdown");
    const btn = $("#cancel-shutdown");
    if (btn) btn.remove();
  } catch (err) {
    if (!err.reauth) alert(err.message);
  }
  refreshStatus();
}

async function syncNow() {
  try {
    const r = await api("POST", "/cluster/sync");
    if (r.sync && !r.sync.ok) alert(t("syncFailed", r.sync.error));
  } catch (err) {
    if (!err.reauth) alert(err.message);
  }
  refreshStatus();
}

const ROLE_LABEL = { primary: "role.primary", secondary: "role.secondary" };

function renderCluster(c) {
  const card = $("#cluster-card");
  const before = clusterRole;
  clusterRole = c ? c.role : null;
  // Spalte «Knoten» erst jetzt bekannt: Listen neu zeichnen
  if (before !== clusterRole) { renderHistory(); refreshCalls(); }
  card.hidden = !c;
  if (!c) return;
  const localHash = c.nodes[0] && c.nodes[0].settings_hash;
  $("#cluster-nodes").replaceChildren(...c.nodes.map((n, i) => el("tr", {},
    el("td", { text: i === 0 ? t("thisNode", n.name) : n.name }),
    el("td", { text: ROLE_LABEL[n.role] ? t(ROLE_LABEL[n.role]) : n.role }),
    el("td", {}, n.reachable ? pill(t("reachable"), "ok") : pill(t("unreachable"), "bad")),
    el("td", { text: n.reachable ? `${n.version}` : "–" }),
    el("td", { text: n.reachable ? duration(n.uptime_sec) : "–" }),
    el("td", { text: n.reachable && n.sessions ? numCH(Math.ceil(n.sessions.active / 2)) : "–" }),
    el("td", {}, n.reachable ? pill(t("gwOf", n.gateways_up - (n.provider_registered ? 1 : 0), n.gateways_total - 1),
      n.gateways_up >= n.gateways_total ? "ok" : "warn") : "–"),
    el("td", {}, n.reachable ? pill(n.provider_registered ? t("registered") : t("notRegistered"), n.provider_registered ? "ok" : "bad") : "–"),
    el("td", {}, !n.reachable ? "–" : i === 0 ? pill(t("reference"), "neutral")
      : pill(n.settings_hash === localHash ? t("same") : t("differs"), n.settings_hash === localHash ? "ok" : "bad")),
  )));
  if (c.role !== "primary") {
    $("#cluster-nodes").append(el("tr", {}, el("td", { colspan: 9, class: "muted",
      text: t("clusterManaged") })));
  }
}

function renderRecording(r) {
  const show = isAdmin() && r && (r.active || r.pending > 0);
  $("#recording-card").hidden = !show;
  if (!show) return;
  $("#rec-target").replaceChildren(r.upload_configured ? pill(r.target === "sharepoint" ? "SharePoint" : "Webhook", "ok")
    : pill(t("rec.missing", r.local_days), "bad"));
  $("#rec-pending").textContent = numCH(r.pending);
  $("#rec-last").textContent = r.last_upload ? `${dateCH(new Date(r.last_upload * 1000))} ${timeCH(new Date(r.last_upload * 1000))}` : "–";
  const d = r.directory || {};
  $("#rec-error").textContent = [r.last_error, d.error && `Microsoft Graph: ${d.error}`].filter(Boolean).join(" · ") || "–";
}

async function refreshStatus() {
  let st;
  try {
    st = await api("GET", "/status", undefined, { poll: true });
  } catch (err) {
    if (err.status !== 401) setBanner(t("banner.fsDown", err.message), true);
    return;
  }

  const entraDays = st.entra_cert ? st.entra_cert.days_left : null;
  if (reauthActive) {
    // Hinweis zur erneuten Anmeldung stehen lassen
  } else if (st.shutdown_pending) {
    setBanner(t("banner.shutdown"), false,
      isAdmin() ? { label: t("cancelRestart"), run: cancelShutdown } : null);
  } else if (st.settings_pending) {
    setBanner(t("banner.pending"));
  } else if (st.cluster && st.cluster.settings_differ) {
    setBanner(t("banner.differ"), true,
      isAdmin() ? { label: t("syncNow"), run: syncNow } : null);
  } else if (st.fraud_alert) {
    setBanner(t("banner.fraud", numCH(st.fraud_alert.count), numCH(st.fraud_alert.limit)), true,
      isAdmin() ? { label: t("openHistory"), run: () => switchTab("history") } : null);
  } else if (st.abuse_alert) {
    const top = (st.abuse_alert.top || [])[0];
    setBanner(t("banner.abuse", numCH(st.abuse_alert.count), numCH(st.abuse_alert.limit), (top && top.from) || "–"), true,
      isAdmin() ? { label: t("openHistory"), run: () => switchTab("history") } : null);
  } else if (st.tls_verify_off) {
    setBanner(t("banner.tlsOff"), true);
  } else if (st.rtp_unprotected) {
    setBanner(t("banner.rtpOn"), true);
  } else if (st.provider_open) {
    setBanner(t("banner.providerOpen"), true);
  } else if (typeof entraDays === "number" && entraDays <= 30) {
    setBanner(t("banner.entraCert", entraDays), entraDays <= 14);
  } else {
    setBanner("");
  }

  if (st.sbc_fqdn) $("#fqdn").textContent = st.sbc_fqdn;
  renderCluster(st.cluster);
  renderRecording(st.recording);
  $("#ov-version").textContent = st.version || "–";
  $("#ov-uptime").textContent = duration(st.uptime_sec);
  // FreeSWITCH zählt Sitzungen: Ein Gespräch über den SBC belegt zwei (Provider- und Teams-Seite).
  const calls = (n) => Math.ceil(n / 2);
  $("#ov-sessions").textContent = t("sessionsOf", numCH(calls(st.sessions.active)), numCH(Math.floor(st.sessions.max / 2)));
  $("#ov-sessions").title = t("sessionsTitle", numCH(st.sessions.active), numCH(st.sessions.max));
  $("#ov-peak").textContent = t("concurrent", numCH(calls(st.sessions.peak)));

  const cert = st.cert;
  if (cert) {
    $("#ov-cert-subject").textContent = cert.subject;
    $("#ov-cert-issuer").textContent = cert.issuer;
    const d = new Date(cert.not_after.replace(" ", "T"));
    $("#ov-cert-until").replaceChildren(dateCH(d) + " ", expiryPill(cert.days_left));
  } else {
    $("#ov-cert-subject").textContent = t("noInfo");
  }

  if (st.entra_cert) {
    $("#ov-entra-subject").textContent = st.entra_cert.subject;
    $("#ov-entra-sha1").textContent = st.entra_cert.sha1;
    $("#ov-entra-until").replaceChildren(dateCH(new Date(st.entra_cert.not_after * 1000)) + " ", expiryPill(entraDays));
  }

  const gw = $("#gateways");
  gw.replaceChildren(...st.gateways.map((g) => el("tr", {},
    el("td", { text: g.name }),
    el("td", { text: g.profile }),
    el("td", { class: "muted", text: (g.proxy || "").replace(/^sips?:/, "") }),
    el("td", {}, gatewayReachable(g)),
    el("td", {}, gatewayRegistration(g)),
    el("td", { text: g.ping_ms != null ? `${g.ping_ms.toFixed(0)} ms` : "–" }),
    el("td", { text: `${numCH(g.calls_in)} / ${numCH(g.calls_out)}` }),
    el("td", { text: `${numCH(g.failed_in)} / ${numCH(g.failed_out)}` }),
  )));
  if (!st.gateways.length) gw.replaceChildren(el("tr", {}, el("td", { colspan: 8, class: "muted", text: t("noGateways") })));

  $("#profiles").replaceChildren(...st.profiles.map((p) => el("tr", {},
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
    out.textContent = `${btn.textContent}: ${r.result ? translateServer(r.result) : "OK"}`;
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
  if (a.startsWith("sofia/teams/")) return t("dir.teamsProvider");
  if (a.startsWith("sofia/provider/")) return t("dir.providerTeams");
  return c.direction || "–";
}

// Verschlüsselung je Seite: Teams immer mit SRTP, Provider meist ohne
function srtpText(c) {
  const side = (ch) => ((ch || "").startsWith("sofia/teams/") ? "Teams" : t("ov.provider"));
  return [[c.a_channel, c.a_secure], [c.b_channel, c.b_secure]]
    .filter(([ch]) => ch)
    .map(([ch, sec]) => `${side(ch)} ${sec ? t("yes") : t("no")}`)
    .join(" · ") || "–";
}

// Ton-Prüfung: kommen auf beiden Seiten RTP-Pakete an?
const MEDIA_SIDES = [["provider", "Provider"], ["teams", "Teams"]];
function mediaCell(c) {
  const m = c.media || {};
  const parts = MEDIA_SIDES.filter(([k]) => m[k]).map(([k, base]) => {
    const label = k === "provider" ? t("ov.provider") : base;
    const s = m[k];
    const mos = s.mos ? ` · MOS ${String(s.mos).replace(".", ",")}` : "";
    const title = t("mediaTitle", label, s.in_packets, s.out_packets, mos);
    if (s.state === "ok") return pill(`${label} ✓`, "ok", title);
    if (s.state === "silent") return pill(t(`noAudioFrom.${k}`), "bad", title);
    return pill(`${label} …`, "neutral", title);
  });
  return parts.length ? parts : [document.createTextNode("–")];
}

async function refreshCalls() {
  let data;
  try { data = await api("GET", "/calls", undefined, { poll: true }); } catch { return; }
  const calls = data.calls || [];
  const badge = $("#calls-badge");
  badge.hidden = calls.length === 0;
  badge.textContent = String(calls.length);
  $("#calls-empty").hidden = calls.length > 0;
  const now = Date.now() / 1000;
  const showNode = clusterRole === "primary";
  $$("#tab-calls .node-col").forEach((n) => { n.hidden = !showNode; });
  $("#calls").replaceChildren(...calls.map((c) => el("tr", {},
    showNode ? el("td", { text: c.node || "–" }) : null,
    el("td", { text: c.created_epoch ? timeCH(new Date(c.created_epoch * 1000)) : "–" }),
    el("td", { text: c.created_epoch ? clock(now - c.created_epoch) : "–" }),
    el("td", { text: callDirection(c) }),
    el("td", { text: c.cid_num || "–" }),
    el("td", { text: c.dest || "–" }),
    el("td", {}, pill(c.callstate || "?", c.callstate === "ACTIVE" ? "ok" : "warn")),
    el("td", { class: "media-cell" }, ...mediaCell(c)),
    el("td", { text: [c.a_codec, c.b_codec].filter(Boolean).join(" / ") || "–" }),
    el("td", { text: srtpText(c) }),
    isAdmin() ? el("td", {}, el("button", {
      class: "btn danger small-btn", text: t("hangup"),
      onclick: async (e) => {
        if (!confirm(t("hangupConfirm", c.cid_num || "", c.dest || ""))) return;
        e.target.disabled = true;
        const q = c.node ? `?node=${encodeURIComponent(c.node)}` : "";
        try { await api("POST", `/calls/${c.uuid}/hangup${q}`); } catch (err) { if (!err.reauth) alert(err.message); }
        refreshCalls();
      },
    })) : null,
  )));
}

// ---------------------------------------------------------------------------
// Anrufverlauf (nur Admins)
// ---------------------------------------------------------------------------

const DIRECTION_KEYS = { "provider-teams": "dir.providerTeams", "teams-provider": "dir.teamsProvider", refer: "hist.refer" };
const directionText = (d) => (DIRECTION_KEYS[d] ? t(DIRECTION_KEYS[d]) : "–");

// Häufige Ursachen verständlich anzeigen
const CAUSES = {
  NORMAL_CLEARING: ["cause.ended", "ok"],
  SUCCESS: ["cause.ended", "ok"],
  USER_BUSY: ["cause.busy", "warn"],
  NO_ANSWER: ["cause.noAnswer", "warn"],
  NO_USER_RESPONSE: ["cause.noAnswer", "warn"],
  ORIGINATOR_CANCEL: ["cause.cancelled", "neutral"],
  CALL_REJECTED: ["cause.rejected", "warn"],
  UNALLOCATED_NUMBER: ["cause.unallocated", "bad"],
  NO_ROUTE_DESTINATION: ["cause.noRoute", "bad"],
  NORMAL_TEMPORARY_FAILURE: ["cause.tempFailure", "bad"],
  RECOVERY_ON_TIMER_EXPIRE: ["cause.timeout", "bad"],
  GATEWAY_DOWN: ["cause.gatewayDown", "bad"],
  INCOMPATIBLE_DESTINATION: ["cause.incompatible", "bad"],
};

function historyResult(c) {
  if (c.blocked) {
    const p = pill(t(`blocked.${c.blocked}`), "bad");
    p.title = [c.cause, c.sip_status && `SIP ${c.sip_status}`].filter(Boolean).join(" · ");
    return p;
  }
  if (c.answer > 0 && (c.cause === "NORMAL_CLEARING" || c.cause === "SUCCESS" || !c.cause)) {
    return pill(t("hist.answered"), "ok");
  }
  const [key, kind] = CAUSES[c.cause] || [null, "bad"];
  const p = pill(key ? t(key) : c.cause || "?", kind);
  p.title = [c.cause, c.sip_status && `SIP ${c.sip_status}`].filter(Boolean).join(" · ");
  return p;
}

let historyRows = [];

async function loadHistory() {
  const days = $("#history-days").value;
  let data;
  try { data = await api("GET", `/history?days=${encodeURIComponent(days)}`); } catch (err) {
    $("#history-note").textContent = err.message;
    return;
  }
  historyRows = data.calls || [];
  homeCountry = String(data.country_code || "41");
  $("#history-note").textContent = data.enabled
    ? t("hist.note", data.retention_days)
    : t("hist.off");
  if (data.peer_error) $("#history-note").textContent += t("hist.peerError", data.peer_error);
  renderHistory();
}

let homeCountry = "41";

// Externe Nummer eines Gesprächs (die Gegenseite beim Provider)
function externalNumber(c) {
  return c.direction === "teams-provider" ? c.to : c.from;
}

// inland | ausland | "" (unbekannt, z. B. unterdrückt)
function region(c) {
  const n = (externalNumber(c) || "").replace(/\s/g, "");
  if (!/\d/.test(n)) return "";
  const intl = n.startsWith("+") ? n.slice(1) : n.startsWith("00") ? n.slice(2) : null;
  if (intl === null) return "inland"; // national (0…) oder Kurznummer (112, 1818)
  return intl.startsWith(homeCountry) ? "inland" : "ausland";
}

function resultKind(c) {
  if (c.blocked) return "blocked";
  if (c.answer > 0) return "answered";
  if (c.cause === "USER_BUSY") return "busy";
  if (["NO_ANSWER", "NO_USER_RESPONSE", "ORIGINATOR_CANCEL"].includes(c.cause)) return "missed";
  return "failed";
}

function filteredHistory() {
  const q = $("#history-filter").value.replace(/\s/g, "");
  const dir = $("#history-direction").value;
  const res = $("#history-result").value;
  const reg = $("#history-region").value;
  const rec = $("#history-recorded").checked;
  const aud = $("#history-audio").checked;
  return historyRows.filter((c) => (!q || (c.from || "").includes(q) || (c.to || "").includes(q))
    && (!dir || c.direction === dir)
    && (!res || resultKind(c) === res)
    && (!reg || region(c) === reg)
    && (!rec || c.recorded)
    && (!aud || c.audio));
}

// Kleines Symbol: Schweizerkreuz (bzw. Haus bei anderer Ländervorwahl) für Inland, Globus für Ausland
const SVG_NS = "http://www.w3.org/2000/svg";
function svgEl(tag, attrs) {
  const n = document.createElementNS(SVG_NS, tag);
  for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, v);
  return n;
}
function regionIcon(c) {
  const r = region(c);
  if (!r) return null;
  const svg = svgEl("svg", { viewBox: "0 0 16 16", width: "16", height: "16", class: `region-icon ${r}`, "aria-hidden": "true" });
  if (r === "inland" && homeCountry === "41") {
    svg.append(svgEl("rect", { x: "0", y: "0", width: "16", height: "16", rx: "3", class: "ch-bg" }),
      svgEl("path", { d: "M6.5 3h3v3.5H13v3H9.5V13h-3V9.5H3v-3h3.5z", class: "ch-cross" }));
  } else if (r === "inland") {
    svg.append(svgEl("path", { d: "M8 2 2 7.5V14h4.5v-4h3v4H14V7.5z", class: "globe" }));
  } else {
    svg.append(svgEl("circle", { cx: "8", cy: "8", r: "6.5", class: "globe" }),
      svgEl("ellipse", { cx: "8", cy: "8", rx: "2.8", ry: "6.5", class: "globe" }),
      svgEl("path", { d: "M1.5 8h13M2.6 4.6h10.8M2.6 11.4h10.8", class: "globe" }));
  }
  const wrap = el("span", { class: "region", title: r === "inland" ? t("hist.inland") : t("hist.abroad") }, svg);
  return wrap;
}

function numberCell(c, key) {
  const v = c[key] || "–";
  const ext = (c.direction === "teams-provider" ? "to" : "from") === key;
  return el("td", { class: "num" }, ext ? regionIcon(c) : null, v);
}

function renderHistory() {
  const rows = filteredHistory();
  $("#history-empty").hidden = rows.length > 0;
  $$("#tab-history .node-col").forEach((n) => { n.hidden = clusterRole !== "primary"; });
  $("#history-count").textContent = rows.length ? t("hist.count", numCH(rows.length)) : "";
  const cols = clusterRole === "primary" ? 8 : 7;
  $("#history").replaceChildren(...rows.flatMap((c) => {
    const start = new Date(c.start * 1000);
    const key = c.uuid || `${c.start}-${c.from}`;
    const open = historyOpen.has(key);
    const toggle = () => {
      if (historyOpen.has(key)) historyOpen.delete(key); else historyOpen.add(key);
      renderHistory();
    };
    const row = el("tr", { class: "history-row" + (open ? " open" : ""), tabindex: "0", "aria-expanded": String(open),
      title: t("hist.clickDetails"), onclick: toggle,
      onkeydown: (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); toggle(); } } },
      clusterRole === "primary" ? el("td", { text: c.node || "–" }) : null,
      el("td", { text: `${dateCH(start)} ${timeCH(start)}` }),
      el("td", { text: directionText(c.direction) }),
      numberCell(c, "from"),
      numberCell(c, "to"),
      el("td", { text: c.answer > 0 ? clock(c.billsec) : "–" }),
      el("td", {}, historyResult(c), c.recorded ? pill(t("recorded"), "neutral") : null,
        c.audio ? pill(translateServer(c.audio), "bad") : null),
      el("td", { text: c.codec || "–" }),
    );
    return open ? [row, el("tr", { class: "history-detail" }, el("td", { colspan: String(cols) }, historyDetail(c)))] : [row];
  }));
}

const historyOpen = new Set();

// Wer hat aufgelegt? (Sicht der eingehenden Seite)
const HANGUP_BY = { recv_bye: "by.caller", recv_cancel: "by.callerBefore", send_bye: "by.callee", send_refuse: "by.refused", send_cancel: "by.sbc" };
const hangupText = (h) => (HANGUP_BY[h] ? t(HANGUP_BY[h]) : h || "–");

const SIDE_LABEL = { provider: "Provider", teams: "Teams" };

function legValue(leg, k) {
  if (!leg) return "–";
  const v = leg[k];
  switch (k) {
    case "srtp": return v ? t("srtpYes") : t("no");
    case "mos": return v ? `${String(v.toFixed(1)).replace(".", ",")} ${v >= 4 ? t("mos.good") : v >= 3.6 ? t("mos.ok") : t("mos.bad")}` : "–";
    case "rx_packets": case "tx_packets": return numCH(v || 0);
    case "rx_flaws": {
      if (!leg.rx_packets) return "–";
      const pct = (100 * (v || 0)) / leg.rx_packets;
      return `${numCH(v || 0)} (${pct.toFixed(1).replace(".", ",")} %)`;
    }
    default: return v || "–";
  }
}

// Aufnahme abspielen, solange sie noch auf dem SBC liegt (wird erst beim Klick geladen)
function recordingCell(c) {
  if (!c.recorded) return document.createTextNode(t("rec.none"));
  if (!c.recording_local) {
    return document.createTextNode(t("rec.gone"));
  }
  const q = c.node ? `?node=${encodeURIComponent(c.node)}` : "";
  const audio = el("audio", { controls: true, preload: "none", class: "announce-audio", src: `/api/recordings/${encodeURIComponent(c.uuid)}${q}` });
  audio.addEventListener("click", (e) => e.stopPropagation());
  return el("div", { class: "rec-cell" }, audio,
    el("span", { class: "small sub", text: t("rec.stereo") }));
}

function historyDetail(c) {
  // Spalten immer Provider | Teams, egal welche Seite angerufen hat
  const legs = [c.a, c.b].filter(Boolean);
  const bySide = (s) => legs.find((l) => l.side === s);
  const p = bySide("provider") || (c.direction === "provider-teams" ? c.a : c.b);
  const tm = bySide("teams") || (c.direction === "teams-provider" ? c.a : c.b);
  const ring = c.answer > 0 ? c.answer - c.start : c.end - c.start;
  const general = [
    [t("d.start"), `${dateCH(new Date(c.start * 1000))} ${timeCH(new Date(c.start * 1000))}`],
    [c.answer > 0 ? t("d.untilAnswer") : t("d.untilCancel"), `${ring} s`],
    [t("d.talk"), c.answer > 0 ? clock(c.billsec) : t("d.notAnswered")],
    [t("d.hungUpBy"), hangupText(c.hangup_by)],
    [t("d.result"), [c.cause, c.sip_status && `SIP ${c.sip_status}`].filter(Boolean).join(" · ") || "–"],
    [t("d.audio"), c.audio ? translateServer(c.audio) : (legs.length ? t("d.noIssue") : "–")],
    ["UUID", c.uuid || "–"],
  ];
  const legRows = [
    [t("l.ip"), "ip"],
    [t("l.ua"), "user_agent"],
    [t("l.gateway"), "gateway"],
    [t("l.callId"), "call_id"],
    [t("l.codecIn"), "codec_in"],
    [t("l.codecOut"), "codec_out"],
    [t("l.srtp"), "srtp"],
    [t("l.rx"), "rx_packets"],
    [t("l.tx"), "tx_packets"],
    [t("l.lost"), "rx_flaws"],
    [t("l.mos"), "mos"],
  ];
  const kv = el("dl", { class: "detail-kv" }, ...general.flatMap(([k, v]) => [el("dt", { text: k }), el("dd", { text: v })]),
    el("dt", { text: t("d.recording") }), el("dd", {}, recordingCell(c)));
  const table = legs.length ? el("table", { class: "detail-legs" },
    el("thead", {}, el("tr", {}, el("th", { text: "" }), el("th", { text: t("l.providerSide") }), el("th", { text: t("l.teamsSide") }))),
    el("tbody", {}, ...legRows.map(([label, k]) => el("tr", {},
      el("th", { text: label, scope: "row" }), el("td", { text: legValue(p, k) }), el("td", { text: legValue(tm, k) })))),
  ) : el("p", { class: "sub small", text: t("l.noLegs") });
  return el("div", { class: "detail" }, kv, table);
}

// Verlauf als CSV (Excel-tauglich: Semikolon, UTF-8 mit BOM)
function exportHistory() {
  const rows = filteredHistory();
  const side = (c, s) => [c.a, c.b].filter(Boolean).find((l) => l.side === s) || {};
  const head = t("csv.head").split(";");
  const iso = (t) => (t ? `${dateCH(new Date(t * 1000))} ${timeCH(new Date(t * 1000))}` : "");
  const lines = rows.map((c) => {
    const p = side(c, "provider"); const tm = side(c, "teams");
    return [c.node, iso(c.start), iso(c.answer), iso(c.end), c.billsec, directionText(c.direction), c.from, c.to,
      c.blocked ? t(`blocked.${c.blocked}`) : c.cause, c.sip_status, hangupText(c.hangup_by), region(c) === "inland" ? t("hist.inland") : region(c) === "ausland" ? t("hist.abroad") : "", c.codec, translateServer(c.audio), c.recorded ? t("yes") : t("no"),
      p.ip, p.user_agent, p.rx_packets, p.rx_flaws, p.mos, tm.ip, tm.gateway, tm.rx_packets, tm.rx_flaws, tm.mos,
      tm.srtp === undefined ? "" : (tm.srtp ? t("yes") : t("no")), c.call_id, c.uuid];
  });
  const esc = (v) => {
    const s = v === undefined || v === null ? "" : String(v);
    // Formeln in Excel verhindern
    const safe = /^[=+\-@]/.test(s) && !/^\+\d/.test(s) ? `'${s}` : s;
    return /[;"\n]/.test(safe) ? `"${safe.replace(/"/g, '""')}"` : safe;
  };
  const csv = "\ufeff" + [head, ...lines].map((r) => r.map(esc).join(";")).join("\r\n");
  const url = URL.createObjectURL(new Blob([csv], { type: "text/csv;charset=utf-8" }));
  const a = el("a", { href: url, download: `${t("csv.file")}-${new Date().toISOString().slice(0, 10)}.csv` });
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

$("#history-days").addEventListener("change", loadHistory);
$("#history-filter").addEventListener("input", renderHistory);
$$("#tab-history .hf").forEach((n) => n.addEventListener("change", renderHistory));
$("#history-export").addEventListener("click", exportHistory);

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
    const data = await api("GET", "/logs?limit=500", undefined, { poll: true });
    data.lines.forEach(appendLog);
    scrollLog();
  } catch { /* egal */ }
  if (logSource) logSource.close();
  logSource = new EventSource("/api/logs/stream");
  logSource.onopen = () => { $("#log-state").textContent = t("log.connected"); };
  logSource.onerror = () => { $("#log-state").textContent = t("log.reconnect"); };
  logSource.onmessage = (e) => {
    if ($("#log-pause").checked) return;
    appendLog(e.data);
    scrollLog();
  };
  logSource.addEventListener("gap", () => appendLog(t("log.gap")));
}

$("#log-filter").addEventListener("input", () => {
  for (const div of $("#log").children) div.hidden = !logMatches(div.textContent);
});
$("#log-clear").addEventListener("click", () => $("#log").replaceChildren());

// ---------------------------------------------------------------------------
// Einstellungen
// ---------------------------------------------------------------------------

const SOURCE_KEYS = { gui: "src.gui", env: "src.env", standard: "src.standard" };

function settingsResult(text, ok) {
  const r = $("#settings-result");
  r.textContent = text;
  r.className = "small " + (ok ? "ok" : "bad");
}

async function loadSettings() {
  let data;
  try { data = await api("GET", "/settings"); } catch (err) { settingsResult(err.message, false); return; }
  rememberFields(data.fields);
  const groups = new Map();
  for (const f of data.fields) {
    if (!groups.has(f.group)) groups.set(f.group, []);
    groups.get(f.group).push(f);
  }
  // Einklappbare Gruppen; geöffnete Gruppen bleiben beim Neuladen offen
  const open = new Set($$("#settings-fields details[open]").map((d) => d.dataset.group));
  const firstLoad = !$("#settings-fields details");
  const secondary = clusterRole === "secondary";
  $("#secondary-hint").hidden = !secondary;
  $("#settings-actions").hidden = !isAdmin() || secondary;
  $("#settings-fields").replaceChildren(...[...groups].map(([name, fields], i) => el("details",
    { class: "group", "data-group": name, open: firstLoad ? i === 0 : open.has(name) },
    el("summary", {}, el("span", { text: groupText(name) }), el("span", { class: "count", text: t("set.count", fields.length) })),
    ...fields.map((f) => renderField(f, secondary)),
  )));
}

$("#settings-expand").addEventListener("click", () => $$("#settings-fields details").forEach((d) => { d.open = true; }));
$("#settings-collapse").addEventListener("click", () => $$("#settings-fields details").forEach((d) => { d.open = false; }));

function syncText(sync) {
  if (!sync) return "";
  return sync.ok ? t("sync.ok") : t("sync.failed", sync.error);
}

function renderField(f, locked = false) {
  const id = `set-${f.key}`;
  const ro = !isAdmin() || locked;
  let input;
  if (f.kind === "select") {
    input = el("select", { id, name: f.key, disabled: ro },
      ...f.options.map((o) => el("option", { value: o, text: optionText(o), selected: o === f.value })));
  } else if (f.kind === "password") {
    input = el("input", { id, name: f.key, type: "password", autocomplete: "new-password", readonly: ro,
      placeholder: f.is_set ? t("pw.set") : t("pw.unset") });
  } else {
    input = el("input", { id, name: f.key, type: f.kind === "number" ? "number" : "text", value: f.value, readonly: ro });
  }
  const helpId = `help-${f.key}`;
  const ft = fieldText(f);
  const help = el("div", { class: "help", id: helpId, hidden: true, text: ft.help });
  const info = el("button", {
    type: "button", class: "info-btn", text: "i",
    "aria-label": t("infoAbout", ft.label), "aria-expanded": "false", "aria-controls": helpId, title: t("infoAbout", ft.label),
    onclick: () => {
      help.hidden = !help.hidden;
      info.setAttribute("aria-expanded", String(!help.hidden));
    },
  });
  if (f.help) input.setAttribute("aria-describedby", helpId);
  return el("div", { class: "field" },
    el("div", { class: "field-label" },
      el("label", { for: id }, ft.label, el("span", { class: "src", text: `(${SOURCE_KEYS[f.source] ? t(SOURCE_KEYS[f.source]) : f.source})` })),
      f.help ? info : null,
    ),
    input,
    f.help ? help : null,
    SOUND_FIELDS[f.key] ? soundBox(SOUND_FIELDS[f.key], input, ro) : null,
    f.key === "ALERT_MAIL_FROM" && !ro ? testMailBox() : null,
  );
}

// Test-Mail mit den gespeicherten Werten von Absender und Empfänger
function testMailBox() {
  const msg = el("span", { class: "small" });
  const btn = el("button", { type: "button", class: "btn secondary small-btn", text: t("act.testMail"),
    onclick: async () => {
      btn.disabled = true;
      msg.className = "small";
      msg.textContent = "…";
      try {
        const r = await api("POST", "/actions/test-mail");
        msg.textContent = translateServer(r.result);
        msg.className = "small ok";
      } catch (err) {
        msg.textContent = err.message;
        msg.className = "small bad";
      } finally {
        btn.disabled = false;
      }
    } });
  return el("div", { class: "announce" },
    el("div", { class: "announce-upload" }, btn, msg),
    el("span", { class: "small sub", text: t("mail.testHint") }));
}

// Ansage und Wartemusik: anhören, eigene Datei hochladen oder löschen
const SOUND_FIELDS = {
  RECORDING_ANNOUNCEMENT_VOICE: { kind: "announcement", name: "sound.announcement", fallback: "sound.fallbackMale" },
  HOLD_MUSIC_TRACK: { kind: "hold", name: "sound.hold", fallback: "sound.fallbackMelody" },
};

function soundBox(cfg, select, ro) {
  const base = `/api/sounds/${cfg.kind}`;
  const audio = el("audio", { controls: true, preload: "none", class: "announce-audio" });
  const status = el("span", { class: "small" });
  const msg = el("span", { class: "small" });
  const setSrc = () => { audio.src = `${base}/${encodeURIComponent(select.value)}`; };
  select.addEventListener("change", setSrc);
  setSrc();
  const name = t(cfg.name);
  const file = el("input", { type: "file", accept: "audio/*,.wav,.mp3,.m4a,.aac,.ogg,.flac", "aria-label": t("sound.choose", name) });
  const show = (info) => {
    const c = info && info.custom;
    status.textContent = c
      ? t("sound.custom", name, String(c.seconds ?? "?").replace(".", ","), c.modified ? `${dateCH(new Date(c.modified * 1000))} ${timeCH(new Date(c.modified * 1000))}` : "")
      : t("sound.noCustom", name);
    del.hidden = !c || ro;
  };
  const report = (text, ok) => { msg.textContent = text; msg.className = "small " + (ok ? "ok" : "bad"); };
  const upload = el("button", { type: "button", class: "btn secondary", text: t("upload"),
    onclick: async () => {
      const f = file.files[0];
      if (!f) { report(t("sound.chooseFirst"), false); return; }
      if (f.size > 25 * 1024 * 1024) { report(t("sound.tooBig"), false); return; }
      upload.disabled = true;
      report(t("sound.converting"), true);
      try {
        const res = await fetch(base, { method: "POST", credentials: "same-origin",
          headers: { "X-Requested-With": "sbc-gui", "Content-Type": "application/octet-stream" }, body: f });
        const data = await res.json().catch(() => null);
        if (!res.ok) {
          const m = (data && data.error) || t("err.http", res.status);
          const text = translateServer(m.replace(/^REAUTH:\s*/, ""));
          if (m.startsWith("REAUTH:")) showReauth(text);
          throw new Error(text);
        }
        show(data);
        file.value = "";
        select.value = "eigene";
        setSrc();
        report(t("sound.uploaded") + syncText(data.sync), !data.sync || data.sync.ok);
      } catch (err) {
        report(err.message, false);
      } finally {
        upload.disabled = false;
      }
    } });
  const del = el("button", { type: "button", class: "btn secondary", text: t("sound.delete"), hidden: true,
    onclick: async () => {
      if (!confirm(t("sound.deleteConfirm", name, t(cfg.fallback)))) return;
      try { const r = await api("DELETE", `/sounds/${cfg.kind}`); show(r); setSrc(); report(t("sound.deleted") + syncText(r.sync), true); }
      catch (err) { report(err.message, false); }
    } });
  api("GET", `/sounds/${cfg.kind}`).then(show).catch(() => show(null));
  return el("div", { class: "announce" },
    audio,
    status,
    ro ? null : el("div", { class: "announce-upload" }, file, upload, del),
    msg,
  );
}

$("#settings-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  if (!isAdmin()) return;
  const values = {};
  for (const input of $$("#settings-fields [name]")) values[input.name] = input.value;
  try {
    const r = await api("PUT", "/settings", { values });
    settingsResult(t("set.saved") + syncText(r.sync), !r.sync || r.sync.ok);
    loadSettings();
    refreshStatus();
  } catch (err) {
    settingsResult(err.message, false);
  }
});

async function applySettings(mode) {
  const both = clusterRole === "primary";
  const text = mode === "now"
    ? t(both ? "apply.nowBoth" : "apply.now")
    : t(both ? "apply.gracefulBoth" : "apply.graceful");
  if (!confirm(text)) return;
  try {
    const r = await api("POST", "/apply", { mode });
    let msg = mode === "now"
      ? (r.staggered ? t("apply.staggered") : t("apply.restarting"))
      : t("apply.scheduled");
    if (r.peer && !r.peer.ok) msg += t("apply.peerFailed", r.peer.error);
    settingsResult(msg, !(r.peer && !r.peer.ok));
    if (mode === "graceful") offerCancel();
    setTimeout(refreshStatus, 3000);
  } catch (err) {
    settingsResult(err.message, false);
  }
}

function offerCancel() {
  if ($("#cancel-shutdown")) return;
  const btn = el("button", { type: "button", id: "cancel-shutdown", class: "btn secondary", text: t("cancelRestart"),
    onclick: async () => { await cancelShutdown(); settingsResult(t("restartCancelled"), true); } });
  $(".form-actions").append(btn);
}

$("#apply-graceful").addEventListener("click", () => applySettings("graceful"));
$("#apply-now").addEventListener("click", () => applySettings("now"));
$("#settings-reset").addEventListener("click", async () => {
  if (!confirm(t("reset.confirm"))) return;
  try {
    await api("DELETE", "/settings");
    settingsResult(t("reset.done"), true);
    loadSettings();
  } catch (err) {
    settingsResult(err.message, false);
  }
});

// ---------------------------------------------------------------------------
// Version
// ---------------------------------------------------------------------------

// Text mit `Code` in Knoten umwandeln (ohne innerHTML)
function inlineCode(text) {
  return text.split("`").map((part, i) => (i % 2 === 1 ? el("code", { text: part }) : document.createTextNode(part)));
}

async function loadVersion() {
  let v;
  try { v = await api("GET", "/version"); } catch { return; }
  const build = [t("version", v.version), t("ver.commit", v.commit)];
  if (v.build_date) build.push(t("ver.build", v.build_date));
  $("#build-info").textContent = build.join(" · ");
  $("#changelog").replaceChildren(...v.releases.map((r) => el("div", { class: "card release" },
    el("h2", {}, r.version, el("span", { class: "date", text: r.date ? dateCH(new Date(r.date)) : "" })),
    ...r.sections.flatMap((s) => [el("h3", { text: s.title }), el("ul", {}, ...s.items.map((i) => el("li", {}, ...inlineCode(i))))]),
  )));
}

// ---------------------------------------------------------------------------
// Start
// ---------------------------------------------------------------------------

// Sprache wechseln: statische Texte sofort, Listen und Einstellungen neu zeichnen
$$("select.lang-select").forEach((s) => s.addEventListener("change", () => setLang(s.value)));
document.addEventListener("langchange", () => {
  if (!me) { showLogin(); return; }
  $("#user-role").textContent = isAdmin() ? t("role.admin") : t("role.reader");
  $("#version-link").textContent = t("version", me.version);
  refreshStatus();
  refreshCalls();
  renderHistory();
  if (!$("#tab-settings").hidden) loadSettings();
  if (!$("#tab-version").hidden) loadVersion();
});
applyI18n();

(async () => {
  try {
    me = await api("GET", "/me");
    showApp();
  } catch {
    showLogin();
  }
})();
