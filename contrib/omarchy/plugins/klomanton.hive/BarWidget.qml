pragma ComponentBehavior: Bound

import QtQuick
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui

BarWidget {
  id: root
  moduleName: "klomanton.hive"

  // Path to the daemon's status snapshot (spec §11). The default mirrors the
  // daemon's `[bar].status_file` default under XDG_STATE_HOME; tests and the
  // preview override it through this `statusFile` property, for example with
  // `omarchy agent look plugin <dir> --set statusFile=/tmp/status.json`.
  property string statusFile: (Quickshell.env("XDG_STATE_HOME") || (Quickshell.env("HOME") || "") + "/.local/state") + "/hive/status.json"

  // Parsed status.json snapshot. Kept as a property so the widget never holds
  // raw shell input in a display or command sink.
  property var status: ({})
  property real clockSec: Math.floor(Date.now() / 1000)

  // Stale after ten seconds without a fresh updated_at: the daemon is gone.
  readonly property int staleSeconds: 10
  readonly property int maxStatusBytes: 262144

  // Kept out of Item's own property names (state, visible, enabled, ...).
  readonly property bool daemonAlive: {
    var snapshot = root.status
    if (!snapshot || typeof snapshot !== "object" || Array.isArray(snapshot)) return false
    var daemon = snapshot.daemon
    if (!daemon || typeof daemon !== "object") return false
    var pid = daemon.pid
    if (typeof pid !== "number" || !isFinite(pid) || pid <= 0) return false
    var updated = snapshot.updated_at
    if (typeof updated !== "number" || !isFinite(updated) || updated <= 0) return false
    var age = root.clockSec - updated
    // The daemon is absent when status.json is missing, unreadable, or stale.
    return age <= root.staleSeconds
  }

  readonly property int runningCount: root.countIn(root.status, "running")
  readonly property int waitingCount: root.countIn(root.status, "waiting")
  readonly property int errorCount: root.countIn(root.status, "error")

  readonly property bool hasAttention: root.waitingCount > 0 || root.errorCount > 0

  readonly property string labelText: {
    // md-play for running, md-bell for waiting, md-shield_alert for errors.
    var parts = ["\u{F040A}" + Commons.I18n.formatNumber(root.runningCount)]
    if (root.waitingCount > 0) parts.push("\u{F009A}" + Commons.I18n.formatNumber(root.waitingCount))
    if (root.errorCount > 0) parts.push("\u{F0ECC}" + Commons.I18n.formatNumber(root.errorCount))
    return parts.join(" ")
  }

  // Hidden whenever the daemon is absent, so a stopped daemon leaves no dead
  // glyph sitting in the bar. The test checks this visibility logic.
  visible: root.daemonAlive
  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  // ---- parsing and sanitising -----------------------------------------

  function countIn(object, key) {
    if (!object || typeof object !== "object") return 0
    var counts = object.counts
    if (!counts || typeof counts !== "object") return 0
    var value = counts[key]
    if (typeof value !== "number" || !isFinite(value) || value <= 0) return 0
    return Math.min(9999, Math.floor(value))
  }

  // Plain-text helper for every value that comes from status.json: drop
  // control characters and markup-shaped angle brackets, collapse whitespace,
  // and clip to a bounded length before display.
  function cleanText(value, maxLength) {
    var text = value === undefined || value === null ? "" : String(value)
    text = text.replace(/[\u0000-\u001f\u007f]+/g, " ")
    text = text.replace(/[<>]/g, "")
    text = text.replace(/\s+/g, " ").trim()
    if (text.length > maxLength) text = text.slice(0, Math.max(0, maxLength - 1)) + "…"
    return text
  }

  function validSession(session) {
    if (!session || typeof session !== "object" || Array.isArray(session)) return false
    var id = session.id
    if (typeof id !== "string" || id.length === 0 || id.length > 128) return false
    return /^[A-Za-z0-9._-]+$/.test(id)
  }

  function sessionsFrom(object) {
    var source = object && Array.isArray(object.sessions) ? object.sessions : []
    var result = []
    var limit = Math.min(source.length, 100)
    for (var i = 0; i < limit; i++) {
      if (root.validSession(source[i])) result.push(source[i])
    }
    return result
  }

  function sessionPriority(state) {
    if (state === "waiting_user") return 0
    if (state === "error") return 1
    if (state === "running") return 2
    return 3
  }

  // Maps the daemon's session state enum to a translated human-readable label;
  // unknown or hostile values fall back to a fixed string instead of raw input.
  function stateLabel(state) {
    var key = state === undefined || state === null ? "" : String(state)
    if (key === "created") return strings.t("state.created")
    if (key === "queued") return strings.t("state.queued")
    if (key === "starting") return strings.t("state.starting")
    if (key === "idle") return strings.t("state.idle")
    if (key === "running") return strings.t("state.running")
    if (key === "waiting_user") return strings.t("state.waiting_user")
    if (key === "compacting") return strings.t("state.compacting")
    if (key === "done") return strings.t("state.done")
    if (key === "error") return strings.t("state.error")
    if (key === "stopped") return strings.t("state.stopped")
    if (key === "interrupted") return strings.t("state.interrupted")
    return strings.t("state.unknown")
  }

  function pickSession(object) {
    var sessions = root.sessionsFrom(object)
    var best = null
    var bestPriority = 99
    for (var i = 0; i < sessions.length; i++) {
      var priority = root.sessionPriority(String(sessions[i].state || ""))
      if (priority < bestPriority) {
        best = sessions[i]
        bestPriority = priority
      }
      if (bestPriority === 0) break
    }
    return best
  }

  function buildTooltip(object) {
    var lines = []
    lines.push(strings.t("tooltip.summary")
      .arg(Commons.I18n.formatNumber(root.runningCount))
      .arg(Commons.I18n.formatNumber(root.waitingCount))
      .arg(Commons.I18n.formatNumber(root.errorCount)))
    var sessions = root.sessionsFrom(object)
    var shown = Math.min(sessions.length, 8)
    for (var i = 0; i < shown; i++) {
      var session = sessions[i]
      var project = root.cleanText(session.project, 24)
      var title = root.cleanText(session.title, 48)
      var state = root.stateLabel(session.state)
      var label = title !== "" ? title : (project !== "" ? project : root.cleanText(session.id, 48))
      lines.push(strings.t("tooltip.session")
        .arg(project !== "" ? project : "—")
        .arg(label)
        .arg(state))
    }
    if (sessions.length === 0) {
      lines.push(strings.t("tooltip.none"))
    } else if (sessions.length > shown) {
      var hidden = sessions.length - shown
      lines.push(strings.tn("tooltip.more", hidden).arg(Commons.I18n.formatNumber(hidden)))
    }
    return lines.join("\n")
  }

  function applyStatus(raw) {
    var text = raw === undefined || raw === null ? "" : String(raw)
    if (text.length > root.maxStatusBytes) text = ""
    var parsed = null
    if (text !== "") {
      try {
        parsed = JSON.parse(text)
      } catch (error) {
        parsed = null
      }
    }
    root.status = parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : ({})
    root.clockSec = Math.floor(Date.now() / 1000)
  }

  function focusMostRelevantSession() {
    var session = root.pickSession(root.status)
    if (!session) return
    var sessionId = String(session.id)
    // Strict allowlist before the id ever reaches a shell command.
    if (!/^[A-Za-z0-9._-]+$/.test(sessionId)) return
    if (!root.bar || typeof root.bar.run !== "function") return
    root.bar.run("hive-cli focus " + Util.shellQuote(sessionId))
  }

  readonly property string tooltipText: root.daemonAlive ? root.buildTooltip(root.status) : ""

  Translations {
    id: strings
    directory: Qt.resolvedUrl("i18n")
  }

  FileView {
    id: statusView
    path: root.statusFile
    watchChanges: true
    printErrors: false
    onPathChanged: reload()
    onFileChanged: reload()
    onLoaded: root.applyStatus(text())
    onLoadFailed: root.applyStatus("")
  }

  // Fallback poll every 2 s (spec §11) plus staleness recheck, even while the
  // file does not exist yet and watchChanges cannot observe it.
  Timer {
    interval: 2000
    running: true
    repeat: true
    triggeredOnStart: true
    onTriggered: {
      root.clockSec = Math.floor(Date.now() / 1000)
      statusView.reload()
    }
  }

  WidgetButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    text: root.labelText
    active: root.hasAttention
    tooltipText: root.tooltipText
    onPressed: function(mouseButton) {
      if (mouseButton === Qt.LeftButton) root.focusMostRelevantSession()
    }
  }
}
