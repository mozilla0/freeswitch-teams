// Weboberfläche für den FreeSWITCH-Teams-SBC
// Kein Framework, keine externen Abhängigkeiten. Inhalte werden nur über textContent gesetzt.
"use strict";

const $ = (sel) => document.querySelector(sel);
const $$ = (sel) => Array.from(document.querySelectorAll(sel));

// Anzeige für Ja/Nein-Werte; gespeichert wird weiterhin true/false
const OPTION_LABELS = { true: "Ein", false: "Aus", maennlich: "Männliche Stimme", weiblich: "Weibliche Stimme", eigene: "Eigene Datei", arpeggio: "Melodie 1 (Arpeggio)", klavier: "Melodie 2 (E-Piano)" };
function optionText(o) {
  if (o === "") return "Aus";
  if (/^\d$/.test(o)) return `*${o}`;
  return OPTION_LABELS[o] || o;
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
    let msg = (data && data.error) || `Fehler ${res.status}`;
    const reauth = msg.startsWith("REAUTH:");
    if (reauth) {
      msg = msg.replace(/^REAUTH:\s*/, "");
      showReauth(msg);
    } else if (res.status === 401) {
      showLogin();
    }
    throw new ApiError(res.status, msg, reauth);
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
  if (d > 0) return `${d} T ${h} h ${m} min`;
  if (h > 0) return `${h} h ${m} min`;
  if (m > 0) return `${m} min ${s} s`;
  return `${s} s`;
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
  return pill(days < 0 ? "abgelaufen" : `noch ${numCH(days)} Tage`, kind);
}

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
  $("#login-error").textContent = err || "";
  if (location.pathname !== "/login") history.replaceState(null, "", "/login");
}

function showReauth(msg) {
  reauthActive = true;
  setBanner(msg, true, { label: "Neu anmelden", run: () => { location.href = "/auth/login?reauth=1"; } });
}

async function showApp() {
  $("#login-view").hidden = true;
  $("#app-view").hidden = false;
  if (location.pathname !== "/") history.replaceState(null, "", "/" + location.hash);

  $("#user-name").textContent = me.name || me.upn;
  $("#user-name").title = me.upn;
  $("#user-role").textContent = isAdmin() ? "SBC.Admin" : "SBC.Reader (nur lesen)";
  $("#version-link").textContent = `Version ${me.version}`;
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
    if (r.sync && !r.sync.ok) alert(`Abgleich fehlgeschlagen: ${r.sync.error}`);
  } catch (err) {
    if (!err.reauth) alert(err.message);
  }
  refreshStatus();
}

const ROLE_LABEL = { primary: "Primär", secondary: "Sekundär" };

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
    el("td", { text: n.name + (i === 0 ? " (dieser)" : "") }),
    el("td", { text: ROLE_LABEL[n.role] || n.role }),
    el("td", {}, n.reachable ? pill("erreichbar", "ok") : pill("nicht erreichbar", "bad")),
    el("td", { text: n.reachable ? `${n.version}` : "–" }),
    el("td", { text: n.reachable ? duration(n.uptime_sec) : "–" }),
    el("td", { text: n.reachable && n.sessions ? numCH(Math.ceil(n.sessions.active / 2)) : "–" }),
    el("td", {}, n.reachable ? pill(`${n.gateways_up - (n.provider_registered ? 1 : 0)} von ${n.gateways_total - 1} erreichbar`,
      n.gateways_up >= n.gateways_total ? "ok" : "warn") : "–"),
    el("td", {}, n.reachable ? pill(n.provider_registered ? "registriert" : "nicht registriert", n.provider_registered ? "ok" : "bad") : "–"),
    el("td", {}, !n.reachable ? "–" : i === 0 ? pill("Referenz", "neutral")
      : pill(n.settings_hash === localHash ? "gleich" : "abweichend", n.settings_hash === localHash ? "ok" : "bad")),
  )));
  if (c.role !== "primary") {
    $("#cluster-nodes").append(el("tr", {}, el("td", { colspan: 9, class: "muted",
      text: "Dieser Knoten wird vom Primärknoten verwaltet. Status beider Knoten und Einstellungen siehe dort." })));
  }
}

function renderRecording(r) {
  const show = isAdmin() && r && (r.active || r.pending > 0);
  $("#recording-card").hidden = !show;
  if (!show) return;
  $("#rec-target").replaceChildren(r.upload_configured ? pill(r.target === "sharepoint" ? "SharePoint" : "Webhook", "ok")
    : pill(`fehlt – Aufnahmen bleiben ${r.local_days} Tage lokal`, "bad"));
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
    if (err.status !== 401) setBanner(`FreeSWITCH nicht erreichbar: ${err.message}`, true);
    return;
  }

  const entraDays = st.entra_cert ? st.entra_cert.days_left : null;
  if (reauthActive) {
    // Hinweis zur erneuten Anmeldung stehen lassen
  } else if (st.shutdown_pending) {
    setBanner("Neustart vorgemerkt: FreeSWITCH startet neu, sobald gerade kein Gespräch läuft.", false,
      isAdmin() ? { label: "Neustart abbrechen", run: cancelShutdown } : null);
  } else if (st.settings_pending) {
    setBanner("Geänderte Einstellungen sind gespeichert, aber noch nicht übernommen (Einstellungen › Übernehmen).");
  } else if (st.cluster && st.cluster.settings_differ) {
    setBanner("Die Einstellungen auf dem Sekundärknoten weichen ab (z. B. weil er beim Speichern nicht erreichbar war).", true,
      isAdmin() ? { label: "Jetzt abgleichen", run: syncNow } : null);
  } else if (st.fraud_alert) {
    setBanner(`Missbrauchsverdacht: ${numCH(st.fraud_alert.count)} Anrufe ins Ausland in der letzten Stunde (Warngrenze ${numCH(st.fraud_alert.limit)}). Verlauf prüfen und betroffene Konten sperren.`, true,
      isAdmin() ? { label: "Verlauf öffnen", run: () => switchTab("history") } : null);
  } else if (st.tls_verify_off) {
    setBanner("Die TLS-Prüfung zu Teams ist ausgeschaltet (TLS_VERIFY_POLICY=none). Nur zur Fehlersuche verwenden.", true);
  } else if (typeof entraDays === "number" && entraDays <= 30) {
    setBanner(`Das Zertifikat der App bei Entra ID läuft in ${entraDays} Tagen ab. Siehe README «Zertifikat erneuern».`, entraDays <= 14);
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
  $("#ov-sessions").textContent = `${numCH(calls(st.sessions.active))} von ${numCH(Math.floor(st.sessions.max / 2))}`;
  $("#ov-sessions").title = `${numCH(st.sessions.active)} von ${numCH(st.sessions.max)} Sitzungen`;
  $("#ov-peak").textContent = `${numCH(calls(st.sessions.peak))} gleichzeitig`;

  const cert = st.cert;
  if (cert) {
    $("#ov-cert-subject").textContent = cert.subject;
    $("#ov-cert-issuer").textContent = cert.issuer;
    const d = new Date(cert.not_after.replace(" ", "T"));
    $("#ov-cert-until").replaceChildren(dateCH(d) + " ", expiryPill(cert.days_left));
  } else {
    $("#ov-cert-subject").textContent = "Keine Angaben";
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
  if (!st.gateways.length) gw.replaceChildren(el("tr", {}, el("td", { colspan: 8, class: "muted", text: "Keine Gateways" })));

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

// Verschlüsselung je Seite: Teams immer mit SRTP, Provider meist ohne
function srtpText(c) {
  const side = (ch) => ((ch || "").startsWith("sofia/teams/") ? "Teams" : "Provider");
  return [[c.a_channel, c.a_secure], [c.b_channel, c.b_secure]]
    .filter(([ch]) => ch)
    .map(([ch, sec]) => `${side(ch)} ${sec ? "ja" : "nein"}`)
    .join(" · ") || "–";
}

// Ton-Prüfung: kommen auf beiden Seiten RTP-Pakete an?
const MEDIA_SIDES = [["provider", "Provider", "vom Provider"], ["teams", "Teams", "von Teams"]];
function mediaCell(c) {
  const m = c.media || {};
  const parts = MEDIA_SIDES.filter(([k]) => m[k]).map(([k, label, from]) => {
    const s = m[k];
    const mos = s.mos ? ` · MOS ${String(s.mos).replace(".", ",")}` : "";
    const title = `Von ${label} empfangen: ${s.in_packets} Pakete, an ${label} gesendet: ${s.out_packets} Pakete${mos}`;
    if (s.state === "ok") return pill(`${label} ✓`, "ok", title);
    if (s.state === "silent") return pill(`kein Ton ${from}`, "bad", title);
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
      class: "btn danger small-btn", text: "Beenden",
      onclick: async (e) => {
        if (!confirm(`Gespräch ${c.cid_num || ""} → ${c.dest || ""} beenden?`)) return;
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

const DIRECTIONS = {
  "provider-teams": "Provider → Teams",
  "teams-provider": "Teams → Provider",
  refer: "Weiterleitung",
  other: "–",
};

// Häufige Ursachen verständlich anzeigen
const CAUSES = {
  NORMAL_CLEARING: ["Beendet", "ok"],
  SUCCESS: ["Beendet", "ok"],
  USER_BUSY: ["Besetzt", "warn"],
  NO_ANSWER: ["Keine Antwort", "warn"],
  NO_USER_RESPONSE: ["Keine Antwort", "warn"],
  ORIGINATOR_CANCEL: ["Abgebrochen", "neutral"],
  CALL_REJECTED: ["Abgelehnt", "warn"],
  UNALLOCATED_NUMBER: ["Nummer unbekannt", "bad"],
  NO_ROUTE_DESTINATION: ["Kein Weg zum Ziel", "bad"],
  NORMAL_TEMPORARY_FAILURE: ["Vorübergehend gestört", "bad"],
  RECOVERY_ON_TIMER_EXPIRE: ["Zeitüberschreitung", "bad"],
  GATEWAY_DOWN: ["Gateway nicht erreichbar", "bad"],
  INCOMPATIBLE_DESTINATION: ["Medien nicht kompatibel", "bad"],
};

function historyResult(c) {
  if (c.answer > 0 && (c.cause === "NORMAL_CLEARING" || c.cause === "SUCCESS" || !c.cause)) {
    return pill("Beantwortet", "ok");
  }
  const [text, kind] = CAUSES[c.cause] || [c.cause || "?", "bad"];
  const p = pill(text, kind);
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
    ? `Gespeichert werden nur Metadaten (Zeit, Nummern, Dauer, Ergebnis), keine Inhalte. Einträge werden nach ${data.retention_days} Tagen gelöscht.`
    : "Der Anrufverlauf ist ausgeschaltet (CDR_RETENTION_DAYS=0).";
  if (data.peer_error) $("#history-note").textContent += ` Sekundärknoten nicht erreichbar: ${data.peer_error}`;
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
  const wrap = el("span", { class: "region", title: r === "inland" ? "Inland" : "Ausland" }, svg);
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
  $("#history-count").textContent = rows.length ? `${numCH(rows.length)} Gespräche` : "";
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
      title: "Klicken für Details", onclick: toggle,
      onkeydown: (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); toggle(); } } },
      clusterRole === "primary" ? el("td", { text: c.node || "–" }) : null,
      el("td", { text: `${dateCH(start)} ${timeCH(start)}` }),
      el("td", { text: DIRECTIONS[c.direction] || "–" }),
      numberCell(c, "from"),
      numberCell(c, "to"),
      el("td", { text: c.answer > 0 ? clock(c.billsec) : "–" }),
      el("td", {}, historyResult(c), c.recorded ? pill("aufgezeichnet", "neutral") : null,
        c.audio ? pill(c.audio, "bad") : null),
      el("td", { text: c.codec || "–" }),
    );
    return open ? [row, el("tr", { class: "history-detail" }, el("td", { colspan: String(cols) }, historyDetail(c)))] : [row];
  }));
}

const historyOpen = new Set();

// Wer hat aufgelegt? (Sicht der eingehenden Seite)
const HANGUP_BY = {
  recv_bye: "Anrufer",
  recv_cancel: "Anrufer (vor der Annahme)",
  send_bye: "Angerufener bzw. SBC",
  send_refuse: "Abgewiesen (SBC oder Ziel)",
  send_cancel: "SBC (Abbruch)",
};

const SIDE_LABEL = { provider: "Provider", teams: "Teams" };

function legValue(leg, k) {
  if (!leg) return "–";
  const v = leg[k];
  switch (k) {
    case "srtp": return v ? "ja (SRTP)" : "nein";
    case "mos": return v ? `${String(v.toFixed(1)).replace(".", ",")} ${v >= 4 ? "(gut)" : v >= 3.6 ? "(ordentlich)" : "(schlecht)"}` : "–";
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
  if (!c.recorded) return document.createTextNode("keine");
  if (!c.recording_local) {
    return document.createTextNode("aufgezeichnet, nicht mehr auf dem SBC (an das Aufzeichnungssystem übertragen oder gelöscht)");
  }
  const q = c.node ? `?node=${encodeURIComponent(c.node)}` : "";
  const audio = el("audio", { controls: true, preload: "none", class: "announce-audio", src: `/api/recordings/${encodeURIComponent(c.uuid)}${q}` });
  audio.addEventListener("click", (e) => e.stopPropagation());
  return el("div", { class: "rec-cell" }, audio,
    el("span", { class: "small sub", text: "Links Anrufer, rechts Angerufener (Stereo). Jedes Anhören wird im Log vermerkt." }));
}

function historyDetail(c) {
  // Spalten immer Provider | Teams, egal welche Seite angerufen hat
  const legs = [c.a, c.b].filter(Boolean);
  const bySide = (s) => legs.find((l) => l.side === s);
  const p = bySide("provider") || (c.direction === "provider-teams" ? c.a : c.b);
  const t = bySide("teams") || (c.direction === "teams-provider" ? c.a : c.b);
  const ring = c.answer > 0 ? c.answer - c.start : c.end - c.start;
  const general = [
    ["Beginn", `${dateCH(new Date(c.start * 1000))} ${timeCH(new Date(c.start * 1000))}`],
    [c.answer > 0 ? "Bis zur Annahme" : "Dauer bis Abbruch", `${ring} s`],
    ["Gesprächsdauer", c.answer > 0 ? clock(c.billsec) : "nicht angenommen"],
    ["Aufgelegt von", HANGUP_BY[c.hangup_by] || c.hangup_by || "–"],
    ["Ergebnis", [c.cause, c.sip_status && `SIP ${c.sip_status}`].filter(Boolean).join(" · ") || "–"],
    ["Ton", c.audio || (legs.length ? "keine Auffälligkeit" : "–")],
    ["UUID", c.uuid || "–"],
  ];
  const legRows = [
    ["IP-Adresse", "ip"],
    ["Gegenstelle", "user_agent"],
    ["Gateway", "gateway"],
    ["SIP Call-ID", "call_id"],
    ["Codec empfangen", "codec_in"],
    ["Codec gesendet", "codec_out"],
    ["Verschlüsselt", "srtp"],
    ["Pakete empfangen", "rx_packets"],
    ["Pakete gesendet", "tx_packets"],
    ["Verloren/verspätet", "rx_flaws"],
    ["Sprachqualität (MOS)", "mos"],
  ];
  const kv = el("dl", { class: "detail-kv" }, ...general.flatMap(([k, v]) => [el("dt", { text: k }), el("dd", { text: v })]),
    el("dt", { text: "Aufnahme" }), el("dd", {}, recordingCell(c)));
  const table = legs.length ? el("table", { class: "detail-legs" },
    el("thead", {}, el("tr", {}, el("th", { text: "" }), el("th", { text: "Provider-Seite" }), el("th", { text: "Teams-Seite" }))),
    el("tbody", {}, ...legRows.map(([label, k]) => el("tr", {},
      el("th", { text: label, scope: "row" }), el("td", { text: legValue(p, k) }), el("td", { text: legValue(t, k) })))),
  ) : el("p", { class: "sub small", text: "Keine Angaben zu den Gesprächsseiten (Eintrag aus einer älteren Version)." });
  return el("div", { class: "detail" }, kv, table);
}

// Verlauf als CSV (Excel-tauglich: Semikolon, UTF-8 mit BOM)
function exportHistory() {
  const rows = filteredHistory();
  const side = (c, s) => [c.a, c.b].filter(Boolean).find((l) => l.side === s) || {};
  const head = ["Knoten", "Beginn", "Angenommen", "Ende", "Dauer (s)", "Richtung", "Von", "Nach", "Ergebnis", "SIP-Status",
    "Aufgelegt von", "Gegenseite", "Codec", "Ton", "Aufgezeichnet",
    "Provider IP", "Provider Gegenstelle", "Provider Pakete empfangen", "Provider verloren", "Provider MOS",
    "Teams IP", "Teams Gateway", "Teams Pakete empfangen", "Teams verloren", "Teams MOS", "Teams SRTP", "Call-ID", "UUID"];
  const iso = (t) => (t ? `${dateCH(new Date(t * 1000))} ${timeCH(new Date(t * 1000))}` : "");
  const lines = rows.map((c) => {
    const p = side(c, "provider"); const t = side(c, "teams");
    return [c.node, iso(c.start), iso(c.answer), iso(c.end), c.billsec, DIRECTIONS[c.direction] || c.direction, c.from, c.to,
      c.cause, c.sip_status, HANGUP_BY[c.hangup_by] || c.hangup_by, region(c) === "inland" ? "Inland" : region(c) === "ausland" ? "Ausland" : "", c.codec, c.audio, c.recorded ? "ja" : "nein",
      p.ip, p.user_agent, p.rx_packets, p.rx_flaws, p.mos, t.ip, t.gateway, t.rx_packets, t.rx_flaws, t.mos,
      t.srtp === undefined ? "" : (t.srtp ? "ja" : "nein"), c.call_id, c.uuid];
  });
  const esc = (v) => {
    const s = v === undefined || v === null ? "" : String(v);
    // Formeln in Excel verhindern
    const safe = /^[=+\-@]/.test(s) && !/^\+\d/.test(s) ? `'${s}` : s;
    return /[;"\n]/.test(safe) ? `"${safe.replace(/"/g, '""')}"` : safe;
  };
  const csv = "\ufeff" + [head, ...lines].map((r) => r.map(esc).join(";")).join("\r\n");
  const url = URL.createObjectURL(new Blob([csv], { type: "text/csv;charset=utf-8" }));
  const a = el("a", { href: url, download: `anrufverlauf-${new Date().toISOString().slice(0, 10)}.csv` });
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
    el("summary", {}, el("span", { text: name }), el("span", { class: "count", text: `${fields.length} Einstellungen` })),
    ...fields.map((f) => renderField(f, secondary)),
  )));
}

$("#settings-expand").addEventListener("click", () => $$("#settings-fields details").forEach((d) => { d.open = true; }));
$("#settings-collapse").addEventListener("click", () => $$("#settings-fields details").forEach((d) => { d.open = false; }));

function syncText(sync) {
  if (!sync) return "";
  return sync.ok ? " Auf den Sekundärknoten übertragen." : ` Sekundärknoten nicht erreicht (${sync.error}) – später «Jetzt abgleichen» in der Übersicht.`;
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
      placeholder: f.is_set ? "•••••••• (gesetzt)" : "nicht gesetzt" });
  } else {
    input = el("input", { id, name: f.key, type: f.kind === "number" ? "number" : "text", value: f.value, readonly: ro });
  }
  const helpId = `help-${f.key}`;
  const help = el("div", { class: "help", id: helpId, hidden: true, text: f.help });
  const info = el("button", {
    type: "button", class: "info-btn", text: "i",
    "aria-label": `Info zu ${f.label}`, "aria-expanded": "false", "aria-controls": helpId, title: `Info zu ${f.label}`,
    onclick: () => {
      help.hidden = !help.hidden;
      info.setAttribute("aria-expanded", String(!help.hidden));
    },
  });
  if (f.help) input.setAttribute("aria-describedby", helpId);
  return el("div", { class: "field" },
    el("div", { class: "field-label" },
      el("label", { for: id }, f.label, el("span", { class: "src", text: `(${SOURCE_LABEL[f.source] || f.source})` })),
      f.help ? info : null,
    ),
    input,
    f.help ? help : null,
    SOUND_FIELDS[f.key] ? soundBox(SOUND_FIELDS[f.key], input, ro) : null,
  );
}

// Ansage und Wartemusik: anhören, eigene Datei hochladen oder löschen
const SOUND_FIELDS = {
  RECORDING_ANNOUNCEMENT_VOICE: { kind: "announcement", name: "Ansage", fallback: "die männliche Stimme" },
  HOLD_MUSIC_TRACK: { kind: "hold", name: "Wartemusik", fallback: "Melodie 1" },
};

function soundBox(cfg, select, ro) {
  const base = `/api/sounds/${cfg.kind}`;
  const audio = el("audio", { controls: true, preload: "none", class: "announce-audio" });
  const status = el("span", { class: "small" });
  const msg = el("span", { class: "small" });
  const setSrc = () => { audio.src = `${base}/${encodeURIComponent(select.value)}`; };
  select.addEventListener("change", setSrc);
  setSrc();
  const file = el("input", { type: "file", accept: "audio/*,.wav,.mp3,.m4a,.aac,.ogg,.flac", "aria-label": `Eigene ${cfg.name} auswählen` });
  const show = (info) => {
    const c = info && info.custom;
    status.textContent = c
      ? `Eigene ${cfg.name}: ${String(c.seconds ?? "?").replace(".", ",")} s, hochgeladen ${c.modified ? timeCH(new Date(c.modified * 1000)) : ""}`
      : `Keine eigene ${cfg.name} hochgeladen.`;
    del.hidden = !c || ro;
  };
  const report = (text, ok) => { msg.textContent = text; msg.className = "small " + (ok ? "ok" : "bad"); };
  const upload = el("button", { type: "button", class: "btn secondary", text: "Hochladen",
    onclick: async () => {
      const f = file.files[0];
      if (!f) { report("Bitte zuerst eine Datei auswählen.", false); return; }
      if (f.size > 25 * 1024 * 1024) { report("Die Datei ist grösser als 25 MB.", false); return; }
      upload.disabled = true;
      report("Wird umgewandelt …", true);
      try {
        const res = await fetch(base, { method: "POST", credentials: "same-origin",
          headers: { "X-Requested-With": "sbc-gui", "Content-Type": "application/octet-stream" }, body: f });
        const data = await res.json().catch(() => null);
        if (!res.ok) {
          const m = (data && data.error) || `Fehler ${res.status}`;
          if (m.startsWith("REAUTH:")) showReauth(m.replace(/^REAUTH:\s*/, ""));
          throw new Error(m.replace(/^REAUTH:\s*/, ""));
        }
        show(data);
        file.value = "";
        select.value = "eigene";
        setSrc();
        report("Hochgeladen. «Eigene Datei» ist ausgewählt – speichern und «Übernehmen», damit sie gilt." + syncText(data.sync), !data.sync || data.sync.ok);
      } catch (err) {
        report(err.message, false);
      } finally {
        upload.disabled = false;
      }
    } });
  const del = el("button", { type: "button", class: "btn secondary", text: "Eigene löschen", hidden: true,
    onclick: async () => {
      if (!confirm(`Eigene ${cfg.name} löschen? Ist «Eigene Datei» gewählt, gilt danach ${cfg.fallback}.`)) return;
      try { const r = await api("DELETE", `/sounds/${cfg.kind}`); show(r); setSrc(); report("Gelöscht." + syncText(r.sync), true); }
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
    settingsResult("Gespeichert. Wirksam nach «Übernehmen»." + syncText(r.sync), !r.sync || r.sync.ok);
    loadSettings();
    refreshStatus();
  } catch (err) {
    settingsResult(err.message, false);
  }
});

async function applySettings(mode) {
  const both = clusterRole === "primary";
  const text = mode === "now"
    ? (both
      ? "Beide Knoten jetzt nacheinander neu starten? Zuerst der Sekundärknoten, danach dieser. Gespräche auf dem jeweiligen Knoten werden getrennt."
      : "FreeSWITCH jetzt neu starten? Alle laufenden Gespräche werden getrennt.")
    : (both
      ? "Beide Knoten neu starten, sobald dort gerade kein Gespräch läuft? Bis dahin werden Anrufe normal vermittelt."
      : "FreeSWITCH neu starten, sobald gerade kein Gespräch läuft? Bis dahin werden Anrufe normal vermittelt.");
  if (!confirm(text)) return;
  try {
    const r = await api("POST", "/apply", { mode });
    let msg = mode === "now"
      ? (r.staggered ? "Neustart läuft: zuerst der Sekundärknoten, danach dieser (bis 3 Minuten) …" : "FreeSWITCH startet neu …")
      : "Neustart vorgemerkt. Mit «Neustart abbrechen» lässt er sich zurücknehmen.";
    if (r.peer && !r.peer.ok) msg += ` Sekundärknoten nicht erreicht: ${r.peer.error}`;
    settingsResult(msg, !(r.peer && !r.peer.ok));
    if (mode === "graceful") offerCancel();
    setTimeout(refreshStatus, 3000);
  } catch (err) {
    settingsResult(err.message, false);
  }
}

function offerCancel() {
  if ($("#cancel-shutdown")) return;
  const btn = el("button", { type: "button", id: "cancel-shutdown", class: "btn secondary", text: "Neustart abbrechen",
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
// Version
// ---------------------------------------------------------------------------

// Text mit `Code` in Knoten umwandeln (ohne innerHTML)
function inlineCode(text) {
  return text.split("`").map((part, i) => (i % 2 === 1 ? el("code", { text: part }) : document.createTextNode(part)));
}

async function loadVersion() {
  let v;
  try { v = await api("GET", "/version"); } catch { return; }
  const build = [`Version ${v.version}`, `Commit ${v.commit}`];
  if (v.build_date) build.push(`Build ${v.build_date}`);
  $("#build-info").textContent = build.join(" · ");
  $("#changelog").replaceChildren(...v.releases.map((r) => el("div", { class: "card release" },
    el("h2", {}, r.version, el("span", { class: "date", text: r.date ? dateCH(new Date(r.date)) : "" })),
    ...r.sections.flatMap((s) => [el("h3", { text: s.title }), el("ul", {}, ...s.items.map((i) => el("li", {}, ...inlineCode(i))))]),
  )));
}

// ---------------------------------------------------------------------------
// Start
// ---------------------------------------------------------------------------

(async () => {
  try {
    me = await api("GET", "/me");
    showApp();
  } catch {
    showLogin();
  }
})();
