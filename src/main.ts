import {
  api,
  errorMessage,
  type AppInfo,
  type BackupPhase,
  type BackupProgress,
  type BackupReport,
  type EnvPlan,
  type InstallReport,
  type Prerequisite,
  type RestoreRecord,
  type RestoreReport,
  type RestoreSetup,
  type RuleSuggestion,
  type SpaceIssue,
  type SourcePlan,
  type ScanItem,
  type ScanProgress,
  type ScanReport,
  type VerifyReport,
} from "./api";
import { escapeHtml, formatBytes, formatCount, plural } from "./format";
import { hideMenu, isMenuOpen, showMenu, type MenuEntry } from "./menu";
import { ScanTree, type Node } from "./tree";

const READY = "Ready";

function el<T extends HTMLElement>(id: string): T {
  const node = document.getElementById(id);
  if (!node) throw new Error(`Missing element #${id}`);
  return node as T;
}

const statusMessage = el<HTMLSpanElement>("status-message");
const statusVersion = el<HTMLSpanElement>("status-version");
const aboutDialog = el<HTMLDialogElement>("about-dialog");
const homeView = el<HTMLElement>("view-home");
const scanView = el<HTMLElement>("view-scan");
const jobView = el<HTMLElement>("view-job");
const restoreView = el<HTMLElement>("view-restore");

let info: AppInfo | null = null;
let report: ScanReport | null = null;
let scanning = false;
let jobRunning = false;
/** The status bar shows live progress; mouse-over hints are paused. */
const live = (): boolean => scanning || jobRunning;
let restingStatus = READY; // what the status bar shows when the mouse is idle

// ---------- Status bar ----------

function setStatus(text: string): void {
  statusMessage.textContent = text;
}

function setResting(text: string): void {
  restingStatus = text;
  setStatus(text);
}

function statusFor(target: EventTarget | null): string | null {
  if (!(target instanceof Element)) return null;
  const holder = target.closest<HTMLElement>("[data-status]");
  return holder?.dataset.status ?? null;
}

document.addEventListener("mouseover", (e) => {
  if (live()) return;
  setStatus(statusFor(e.target) ?? restingStatus);
});
document.addEventListener("focusin", (e) => {
  if (live()) return;
  const text = statusFor(e.target);
  if (text) setStatus(text);
});
document.documentElement.addEventListener("mouseleave", () => {
  if (!live()) setStatus(restingStatus);
});

// ---------- Links (opened by Rust with fixed addresses) ----------

async function run(action: () => Promise<void>, busy: string): Promise<void> {
  setStatus(busy);
  try {
    await action();
    setStatus(restingStatus);
  } catch (e) {
    setStatus(errorMessage(e));
  }
}

const openWebsite = (): Promise<void> => run(api.openWebsite, "Opening the website…");
const openEmail = (): Promise<void> => run(api.openEmail, "Opening your e-mail program…");

// ---------- About box ----------

function fillAbout(a: AppInfo): void {
  el("about-title").textContent = a.name;
  el("about-version").textContent = `Version ${a.version}`;
  el("about-developers").textContent = a.developers;
  el("about-organization").textContent = a.organization;
  el("about-website").textContent = a.website;
  el("about-email").textContent = a.email;
  el("about-copyright").textContent = a.copyright;
}

function showAbout(): void {
  hideMenu();
  if (!aboutDialog.open) aboutDialog.showModal();
  setStatus("About Claude Migration Utility");
}

el("about-button").addEventListener("click", showAbout);
el("about-close").addEventListener("click", () => aboutDialog.close());
aboutDialog.addEventListener("close", () => setStatus(restingStatus));
aboutDialog.addEventListener("click", (e) => {
  if (e.target === aboutDialog) aboutDialog.close();
});
el("about-website").addEventListener("click", (e) => {
  e.preventDefault();
  void openWebsite();
});
el("about-email").addEventListener("click", (e) => {
  e.preventDefault();
  void openEmail();
});

function appMenuEntries(): MenuEntry[] {
  return [
    { label: "About Claude Migration Utility", shortcut: "F1", run: showAbout, status: "Show version and developer information" },
    "separator",
    { label: "Visit website", run: () => void openWebsite(), status: "Open https://vsa.edu.in/software/ in your browser" },
    { label: "Send e-mail", run: () => void openEmail(), status: "Write to softinquiry@vsa.edu.in" },
  ];
}

// ---------- Views ----------

function showView(view: "home" | "scan" | "job" | "restore"): void {
  homeView.hidden = view !== "home";
  scanView.hidden = view !== "scan";
  jobView.hidden = view !== "job";
  restoreView.hidden = view !== "restore";
  setResting(view === "home" ? READY : restingStatus);
  if (view === "scan" && report) requestAnimationFrame(() => tree.render());
  if (view === "home") {
    const b = el<HTMLButtonElement>("scan-button");
    b.textContent = report ? "Open scan results" : "Scan this PC";
    b.dataset.status = report
      ? "Return to the last scan; its selection is kept (Scan again refreshes it)"
      : "Find everything that belongs to Claude on this PC";
  }
}

// ---------- Scan ----------

const progressBox = el<HTMLDivElement>("scan-progress");
const progressPhase = el<HTMLElement>("progress-phase");
const progressPath = el<HTMLElement>("progress-path");
const progressCount = el<HTMLElement>("progress-count");
const progressFill = el<HTMLDivElement>("progress-fill");
const treeBody = el<HTMLDivElement>("tree-body");
const treeEmpty = el<HTMLDivElement>("tree-empty");
const summarySelected = el<HTMLElement>("summary-selected");
const summaryDetail = el<HTMLElement>("summary-detail");
const createButton = el<HTMLButtonElement>("create-button");
const busyButtons = ["rescan-button", "add-folder-button", "add-file-button", "defaults-button"].map((id) =>
  el<HTMLButtonElement>(id),
);

const tree = new ScanTree(treeBody, {
  onSelectionChange: updateSummary,
  onFocusChange: (node) => {
    if (node?.item) setStatus(`${node.item.path || node.item.label}${node.item.note ? " — " + node.item.note : ""}`);
  },
  onContextMenu: (node, x, y) => showMenu(treeMenu(node), x, y),
});

function updateSummary(): void {
  if (!report) return;
  const t = tree.totals();
  summarySelected.textContent = `Selected: ${formatBytes(t.bytes)} in ${plural(t.files, "file")}`;
  summaryDetail.textContent = `${plural(t.items, "item")} selected · ${formatBytes(t.skippedBytes)} skipped (caches, program files, rebuildable folders, sign-in data)`;
  createButton.disabled = scanning || t.items === 0;
}

function onProgress(p: ScanProgress): void {
  progressPhase.textContent = `Step ${p.step} of ${p.totalSteps}: ${p.phase}`;
  progressPath.textContent = p.path;
  progressCount.textContent = `${formatCount(p.files)} files · ${formatBytes(p.bytes)}`;
  progressFill.style.width = `${Math.round(((p.step - 1) / Math.max(1, p.totalSteps)) * 100)}%`;
  setStatus(`Scanning ${p.phase.toLowerCase()}…`);
}

function setBusy(busy: boolean): void {
  scanning = busy;
  progressBox.hidden = !busy;
  for (const b of busyButtons) b.disabled = busy;
  createButton.disabled = busy || !report || tree.selectedIds().length === 0;
  if (busy) {
    progressFill.style.width = "0%";
    progressPhase.textContent = "Preparing…";
    progressPath.textContent = "";
    progressCount.textContent = "";
  }
}

async function startScan(): Promise<void> {
  if (scanning) return;
  showView("scan");
  setBusy(true);
  setStatus("Scanning this PC…");
  try {
    const r = await api.scanEnvironment(onProgress);
    report = r;
    tree.load(r);
    treeEmpty.hidden = true;
    updateSummary();
    const projects = r.groups.find((g) => g.id === "projects")?.items.filter((i) => !i.missing).length ?? 0;
    setResting(`Scan finished in ${(r.durationMs / 1000).toFixed(1)} s · ${plural(projects, "project folder")} found`);
    treeBody.focus();
  } catch (e) {
    const msg = errorMessage(e);
    setResting(msg);
    if (!report) {
      treeEmpty.hidden = false;
      treeEmpty.textContent = msg;
      summarySelected.textContent = "Nothing scanned yet";
      summaryDetail.textContent = "";
    }
  } finally {
    setBusy(false);
  }
}

async function cancelScan(): Promise<void> {
  if (!scanning) return;
  setStatus("Cancelling…");
  await api.cancelScan();
}

async function addPaths(folders: boolean): Promise<void> {
  try {
    setStatus(folders ? "Choose folders to add…" : "Choose files to add…");
    const s = await api.addExtraPaths(folders);
    if (s === null) {
      setStatus(restingStatus);
      return;
    }
    await startScan();
  } catch (e) {
    setResting(errorMessage(e));
  }
}

async function removeAdded(node: Node): Promise<void> {
  if (!node.item) return;
  try {
    await api.removeExtraPath(node.item.path);
    await startScan();
    setResting(`Removed "${node.item.label}" from the list. Nothing was deleted from disk.`);
  } catch (e) {
    setResting(errorMessage(e));
  }
}

async function copyPath(path: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(path);
    setStatus(`Copied: ${path}`);
  } catch {
    setStatus("Could not copy to the clipboard.");
  }
}

function treeMenu(node: Node | null): MenuEntry[] {
  const entries: MenuEntry[] = [];
  const it = node?.item ?? null;
  if (node) {
    const hasPath = !!it?.path && !it.missing && (it.kind === "file" || it.kind === "folder" || it.kind === "tool");
    entries.push(
      { label: "Show in File Explorer", disabled: !hasPath, run: () => it && void run(() => api.revealPath(it.path), "Opening File Explorer…"), status: "Open the folder that contains this item" },
      { label: "Copy path", disabled: !it?.path, run: () => it && void copyPath(it.path), status: "Copy the full path to the clipboard" },
      "separator",
    );
    const locked = tree.isLocked(node);
    entries.push(
      { label: "Select", shortcut: "Space", disabled: locked || tree.state(node) === "on", run: () => tree.setChecked(node, true), status: "Include this in the backup" },
      { label: "Deselect", disabled: locked || tree.state(node) === "off", run: () => tree.setChecked(node, false), status: "Leave this out of the backup" },
    );
    if (node.children.length > 0) {
      entries.push(
        "separator",
        { label: "Expand", disabled: false, run: () => tree.toggleExpand(node, true) },
        { label: "Collapse", run: () => tree.toggleExpand(node, false) },
      );
    }
    entries.push("separator");
  }
  entries.push(
    { label: "Recommended selection", run: () => tree.resetToDefaults(), status: "Restore the recommended check-box selection" },
    { label: "Expand all", run: () => tree.expandAll(true) },
    { label: "Collapse all", run: () => tree.expandAll(false) },
    "separator",
    { label: "Add folder…", disabled: scanning, run: () => void addPaths(true) },
    { label: "Add file…", disabled: scanning, run: () => void addPaths(false) },
  );
  if (it?.userAdded) {
    entries.push({ label: "Remove from list", disabled: scanning, run: () => void removeAdded(node as Node), status: "Remove this added item from the list (nothing is deleted)" });
  }
  entries.push("separator", { label: "Scan again", shortcut: "F5", disabled: scanning, run: () => void startScan() });
  return entries;
}

el("scan-button").addEventListener("click", () => {
  if (report) showView("scan");
  else void startScan();
});
el("back-button").addEventListener("click", () => showView("home"));
el("rescan-button").addEventListener("click", () => void startScan());
el("cancel-button").addEventListener("click", () => void cancelScan());
el("add-folder-button").addEventListener("click", () => void addPaths(true));
el("add-file-button").addEventListener("click", () => void addPaths(false));
el("defaults-button").addEventListener("click", () => {
  tree.resetToDefaults();
  setStatus("Recommended selection restored");
});
el("expand-button").addEventListener("click", () => tree.expandAll(true));
el("collapse-button").addEventListener("click", () => tree.expandAll(false));

// ---------- Confirm dialog ----------

const confirmDialog = el<HTMLDialogElement>("confirm-dialog");
const confirmYes = el<HTMLButtonElement>("confirm-yes");
const confirmNo = el<HTMLButtonElement>("confirm-no");

/** Asks a question; resolves true for `yes`. `bodyHtml` must be escaped. */
function confirmBox(title: string, bodyHtml: string, yes: string, no: string): Promise<boolean> {
  el("confirm-title").textContent = title;
  el("confirm-body").innerHTML = bodyHtml;
  confirmYes.textContent = yes;
  confirmNo.textContent = no;
  return new Promise((resolve) => {
    const finish = (value: boolean): void => {
      confirmDialog.removeEventListener("close", onClose);
      confirmYes.onclick = null;
      confirmNo.onclick = null;
      if (confirmDialog.open) confirmDialog.close();
      resolve(value);
    };
    // A late "close" event of an earlier box must not close this one.
    const onClose = (): void => {
      if (!confirmDialog.open) finish(false);
    };
    confirmYes.onclick = () => finish(true);
    confirmNo.onclick = () => finish(false);
    confirmDialog.addEventListener("close", onClose);
    hideMenu();
    confirmDialog.showModal();
    confirmNo.focus();
  });
}

// ---------- Backup and check ----------

type JobKind = "backup" | "verify" | "restore" | "undo";

const jobTitle = el<HTMLElement>("job-title");
const jobFile = el<HTMLElement>("job-file");
const jobRunningBox = el<HTMLDivElement>("job-running");
const jobPhase = el<HTMLElement>("job-phase");
const jobPercent = el<HTMLElement>("job-percent");
const jobFill = el<HTMLDivElement>("job-fill");
const jobCount = el<HTMLElement>("job-count");
const jobSpeed = el<HTMLElement>("job-speed");
const jobCurrent = el<HTMLElement>("job-current");
const jobPause = el<HTMLButtonElement>("job-pause");
const jobResult = el<HTMLDivElement>("job-result");
const resultReveal = el<HTMLButtonElement>("result-reveal");
const resultBack = el<HTMLButtonElement>("result-back");
const resultUndo = el<HTMLButtonElement>("result-undo");

let jobKind: JobKind = "backup";
let paused = false;
let resultPath = "";
let lastPhase: BackupPhase | null = null;
let samples: { t: number; bytes: number }[] = [];
/** A restore has passed its writing phase (its last check follows). */
let seenWriting = false;

const PHASE_LABEL: Record<BackupPhase, string> = {
  preparing: "Finding the files",
  writing: "Backing up",
  verifying: "Checking the backup file",
};

function phaseLabel(p: BackupPhase): string {
  if (jobKind !== "restore") return PHASE_LABEL[p];
  if (p === "writing") return "Restoring files";
  if (p === "verifying") return seenWriting ? "Checking the restored files" : "Checking the backup file";
  return "Preparing";
}

const JOB_TITLE: Record<JobKind, [string, string]> = {
  backup: ["Creating the backup", "Backup"],
  verify: ["Checking a backup file", "Backup file check"],
  restore: ["Restoring", "Restore"],
  undo: ["Undoing a restore", "Undo restore"],
};

/** Name of a project folder ("Edita" for "H:\\Claude\\Edita"). */
function lastPart(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

/** Projects that exist in several places with none or more than one copy ticked. */
function duplicateIssues(): string[] {
  const items = report?.groups.find((g) => g.id === "projects")?.items ?? [];
  const byId = new Map(items.map((i) => [i.id, i]));
  const sets = new Map<string, ScanItem[]>();
  for (const i of items) {
    if (!i.copyOf) continue;
    const list = sets.get(i.copyOf) ?? [];
    list.push(i);
    sets.set(i.copyOf, list);
  }
  const issues: string[] = [];
  for (const [mainId, copies] of sets) {
    const main = byId.get(mainId);
    const all = main ? [main, ...copies] : copies;
    const ticked = all.filter((i) => tree.isCheckedId(i.id));
    const name = escapeHtml(lastPart(all[0]?.path ?? ""));
    if (ticked.length === 0) {
      issues.push(`<b>${name}</b>: no copy is ticked (${all.map((i) => escapeHtml(i.path)).join(", ")})`);
    } else if (ticked.length > 1) {
      issues.push(`<b>${name}</b>: ${ticked.length} copies are ticked (${ticked.map((i) => escapeHtml(i.path)).join(", ")})`);
    }
  }
  return issues;
}

function startJob(kind: JobKind, path: string): void {
  jobKind = kind;
  jobRunning = true;
  paused = false;
  lastPhase = null;
  samples = [];
  seenWriting = false;
  resultPath = path;
  jobTitle.textContent = JOB_TITLE[kind][0];
  jobFile.textContent = path;
  jobRunningBox.hidden = false;
  jobResult.hidden = true;
  jobPause.textContent = "Pause";
  jobPhase.textContent = "Preparing…";
  jobPercent.textContent = "";
  jobFill.style.width = "0%";
  jobCount.textContent = "";
  jobSpeed.textContent = "";
  jobCurrent.textContent = "";
  showView("job");
  setStatus(kind === "backup" ? "Backing up…" : kind === "restore" ? "Restoring…" : "Checking the backup file…");
}

function endJob(): void {
  jobRunning = false;
  jobTitle.textContent = JOB_TITLE[jobKind][1];
  jobRunningBox.hidden = true;
  jobResult.hidden = false;
  el<HTMLButtonElement>("result-done").focus();
}

function timeText(seconds: number): string {
  if (!isFinite(seconds) || seconds < 0) return "";
  const s = Math.max(1, Math.round(seconds));
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} min ${s % 60} s`;
  return `${Math.floor(m / 60)} h ${m % 60} min`;
}

function onJobProgress(p: BackupProgress): void {
  if (p.phase !== lastPhase) {
    if (lastPhase === "writing") seenWriting = true;
    lastPhase = p.phase;
    samples = [];
  }
  const now = performance.now();
  if (!paused) samples.push({ t: now, bytes: p.bytesDone });
  while (samples.length > 2 && now - (samples[0]?.t ?? now) > 4000) samples.shift();

  const pct = p.bytesTotal > 0 ? Math.min(100, (p.bytesDone / p.bytesTotal) * 100) : 0;
  const label = phaseLabel(p.phase);
  jobPhase.textContent = paused ? `${label} (paused)` : `${label}…`;
  jobPercent.textContent = p.phase === "preparing" ? "" : `${Math.floor(pct)}%`;
  jobFill.style.width = p.phase === "preparing" ? "0%" : `${pct}%`;
  jobCurrent.textContent = p.current;

  if (p.phase === "preparing") {
    jobCount.textContent = "Listing the files in the ticked folders";
  } else if (jobKind === "restore" && p.phase === "verifying" && seenWriting) {
    jobCount.textContent = `${formatCount(p.filesDone)} of ${plural(p.filesTotal, "file")} checked`;
  } else if (p.phase === "writing") {
    jobCount.textContent = `${formatCount(p.filesDone)} of ${plural(p.filesTotal, "file")} · ${formatBytes(p.bytesDone)} of ${formatBytes(p.bytesTotal)}`;
  } else {
    jobCount.textContent = `${plural(p.filesDone, "file")} checked · ${formatBytes(p.bytesDone)} of ${formatBytes(p.bytesTotal)} read`;
  }

  const first = samples[0];
  const last = samples[samples.length - 1];
  const counting = jobKind === "restore" && p.phase === "verifying" && seenWriting;
  if (counting) {
    jobSpeed.textContent = "";
  } else if (!paused && first && last && last.t - first.t > 800 && p.phase !== "preparing") {
    const speed = ((last.bytes - first.bytes) / (last.t - first.t)) * 1000;
    const left = speed > 0 ? (p.bytesTotal - p.bytesDone) / speed : NaN;
    const leftText = timeText(left);
    jobSpeed.textContent = `${formatBytes(speed)}/s${leftText ? ` · about ${leftText} left` : ""}`;
  } else if (paused) {
    jobSpeed.textContent = "Paused";
  }
  setStatus(p.phase === "preparing" ? `${label}…` : `${label} — ${Math.floor(pct)}%${paused ? " (paused)" : ""}`);
}

async function togglePause(): Promise<void> {
  if (!jobRunning) return;
  paused = !paused;
  samples = [];
  jobPause.textContent = paused ? "Resume" : "Pause";
  jobPause.dataset.status = paused ? "Continue the work" : "Pause the work; nothing is lost";
  jobSpeed.textContent = paused ? "Paused" : "";
  if (lastPhase) jobPhase.textContent = paused ? `${phaseLabel(lastPhase)} (paused)` : `${phaseLabel(lastPhase)}…`;
  setStatus(paused ? "Paused. Click Resume to continue." : "Continuing…");
  await api.pauseBackup(paused);
}

async function cancelJob(): Promise<void> {
  if (!jobRunning) return;
  const backup = jobKind === "backup" && lastPhase !== "verifying";
  const restoring = jobKind === "restore" && (lastPhase === "writing" || seenWriting);
  const ok = await confirmBox(
    jobKind === "restore" ? "Stop the restore?" : backup ? "Stop the backup?" : "Stop checking?",
    jobKind === "restore"
      ? restoring
        ? "<p>Files restored so far stay in place. You can put everything back with <b>Undo this restore</b>.</p>"
        : "<p>Nothing on this PC has been changed yet.</p>"
      : backup
        ? "<p>The half-written backup file is removed. Nothing else on this PC is changed.</p>"
        : "<p>The backup file is not changed. You can check it again later.</p>",
    "Stop",
    "Continue",
  );
  if (ok && jobRunning) {
    setStatus("Stopping…");
    await api.cancelBackup();
  }
}

type Fact = [string, string];

function showResult(
  state: "ok" | "warn" | "error",
  title: string,
  sub: string,
  facts: Fact[],
  listTitle: string,
  list: string[],
): void {
  const head = el("result-head");
  head.className = `result-head ${state}`;
  el("result-icon").innerHTML =
    state === "ok"
      ? '<svg viewBox="0 0 24 24" width="28" height="28"><circle cx="12" cy="12" r="11" fill="currentColor"/><path d="M7 12.5l3.2 3.2L17 9" fill="none" stroke="#fff" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/></svg>'
      : state === "warn"
        ? '<svg viewBox="0 0 24 24" width="28" height="28"><path d="M12 2 23 21H1z" fill="currentColor"/><path d="M12 9v5" stroke="#fff" stroke-width="2.2" stroke-linecap="round"/><circle cx="12" cy="17.5" r="1.3" fill="#fff"/></svg>'
        : '<svg viewBox="0 0 24 24" width="28" height="28"><circle cx="12" cy="12" r="11" fill="currentColor"/><path d="M8 8l8 8M16 8l-8 8" stroke="#fff" stroke-width="2.2" stroke-linecap="round"/></svg>';
  el("result-title").textContent = title;
  el("result-sub").textContent = sub;
  el("result-facts").innerHTML = facts.map(([k, v]) => `<dt>${escapeHtml(k)}</dt><dd>${escapeHtml(v)}</dd>`).join("");
  const box = el("result-list");
  box.hidden = list.length === 0;
  el("result-list-title").textContent = listTitle;
  el("result-items").innerHTML = list.map((t) => `<li>${escapeHtml(t)}</li>`).join("");
  resultReveal.hidden = state === "error" || !resultPath;
  resultReveal.textContent = jobKind === "restore" || jobKind === "undo" ? "Show restore record" : "Show in File Explorer";
  resultBack.hidden = !((jobKind === "backup" && report) || (jobKind === "restore" && setup));
  resultBack.textContent = jobKind === "restore" ? "Back to restore choices" : "Back to the list";
  resultUndo.hidden = true;
}

function showBackupResult(r: BackupReport): void {
  resultPath = r.path;
  const v = r.verify;
  const ratio = r.bytes > 0 ? Math.round((r.archiveBytes / r.bytes) * 100) : 100;
  const facts: Fact[] = [
    ["Backed up", `${plural(r.files, "file")}, ${formatBytes(r.bytes)}`],
    ["Backup file size", `${formatBytes(r.archiveBytes)} (${ratio}% of the original size)`],
    ["Time taken", timeText(r.durationMs / 1000)],
    ["Check", v ? (v.ok ? `Every file read back and matched (${plural(v.files, "file")})` : `${plural(v.problems.length, "problem")} found`) : "Not done (stopped)"],
  ];
  if (r.skippedCount > 0) facts.push(["Left out", `${plural(r.skippedCount, "file or folder", "files or folders")} could not be read`]);
  if (r.incomplete.length > 0) facts.push(["Changed while copying", `${plural(r.incomplete.length, "file")} (will not be restored)`]);
  if (r.replacedAs) facts.push(["Earlier file kept as", r.replacedAs]);

  let listTitle = "";
  let list: string[] = [];
  if (v && !v.ok) {
    listTitle = "Problems found by the check";
    list = v.problems;
  } else if (r.skippedCount > 0 || r.incomplete.length > 0) {
    listTitle = "Left out or changed while copying";
    list = [...r.skipped.map((s) => `${s.path} — ${s.reason}`), ...r.incomplete.map((p) => `${p} — changed while it was being copied`)];
  }
  const state = v?.ok ? (list.length ? "warn" : "ok") : "warn";
  const title = !v ? "Backup saved, but not checked" : v.ok ? "Backup saved and checked" : "Backup saved, but the check found problems";
  showResult(state, title, r.path, facts, listTitle, list);
  setResting(v?.ok ? `Backup saved: ${r.path}` : title);
}

function showVerifyResult(v: VerifyReport, path: string): void {
  const h = v.header;
  const facts: Fact[] = [];
  if (h) {
    facts.push(["Made on", `${h.computerName} (user ${h.userName}), ${h.createdLocal}`]);
    facts.push(["Contents", `${plural(h.sources.length, "folder or file", "folders and files")} selected, ${plural(h.tools.length, "tool")} to install`]);
  }
  facts.push(["Checked", `${plural(v.files, "file")}, ${formatBytes(v.bytes)}`]);
  if (v.skippedWhenMade > 0) facts.push(["Left out when made", plural(v.skippedWhenMade, "item")]);
  if (v.incompleteWhenMade > 0) facts.push(["Changed while copying", plural(v.incompleteWhenMade, "file")]);
  showResult(
    v.ok ? "ok" : "error",
    v.ok ? "The backup file is complete and undamaged" : "The backup file has problems",
    path,
    facts,
    v.ok ? "" : "Problems",
    v.problems,
  );
  setResting(v.ok ? "Backup file checked: no problems" : "The backup file has problems");
}

function showJobError(title: string, message: string): void {
  showResult("error", title, message, [], "", []);
  setResting(message);
}

async function createBackup(): Promise<void> {
  if (!report || jobRunning || scanning) return;
  const ids = tree.selectedIds();
  if (ids.length === 0) {
    setStatus("Tick at least one item to back up.");
    return;
  }
  const issues = duplicateIssues();
  if (issues.length > 0) {
    const go = await confirmBox(
      "Check the project copies",
      `<p>These projects exist in more than one place:</p><ul>${issues.map((i) => `<li>${i}</li>`).join("")}</ul><p>Usually exactly one copy of each project should be ticked: the one you work in.</p>`,
      "Back up anyway",
      "Go back and fix",
    );
    if (!go) {
      setStatus("Fix the ticks, then click Create backup again.");
      return;
    }
  }
  setStatus("Choose where to save the backup…");
  let dest: string | null;
  try {
    dest = await api.chooseBackupFile();
  } catch (e) {
    setResting(errorMessage(e));
    return;
  }
  if (!dest) {
    setStatus(restingStatus);
    return;
  }
  startJob("backup", dest);
  try {
    showBackupResult(await api.createBackup(ids, dest, onJobProgress));
  } catch (e) {
    showJobError("The backup was not created", errorMessage(e));
  } finally {
    endJob();
  }
}

async function checkBackupFile(): Promise<void> {
  if (jobRunning || scanning) return;
  setStatus("Choose a backup file to check…");
  let path: string | null;
  try {
    path = await api.chooseBackupToOpen();
  } catch (e) {
    setResting(errorMessage(e));
    return;
  }
  if (!path) {
    setStatus(restingStatus);
    return;
  }
  startJob("verify", path);
  try {
    showVerifyResult(await api.verifyBackup(path, onJobProgress), path);
  } catch (e) {
    showJobError("The check did not finish", errorMessage(e));
  } finally {
    endJob();
  }
}

createButton.addEventListener("click", () => void createBackup());
el("check-file-button").addEventListener("click", () => void checkBackupFile());
jobPause.addEventListener("click", () => void togglePause());
el("job-cancel").addEventListener("click", () => void cancelJob());
resultReveal.addEventListener("click", () => void run(() => api.revealPath(resultPath), "Opening File Explorer…"));
resultBack.addEventListener("click", () => showView(jobKind === "restore" && setup ? "restore" : report ? "scan" : "home"));
el("result-done").addEventListener("click", () => showView("home"));

// ---------- Restore ----------

const mapTable = el<HTMLDivElement>("map-table");
const srcTable = el<HTMLDivElement>("src-table");
const updatePaths = el<HTMLInputElement>("update-paths");
const restoreStart = el<HTMLButtonElement>("restore-start");
const runningBanner = el<HTMLDivElement>("running-banner");
const undoListButton = el<HTMLButtonElement>("undo-list-button");
const restoresDialog = el<HTMLDialogElement>("restores-dialog");

let restorePath = "";
let setup: RestoreSetup | null = null;
let rules: RuleSuggestion[] = [];
let sources: SourcePlan[] = [];
const chosen = new Set<number>();
let previewTimer = 0;
let previewSeq = 0;
let lastRestoreId = "";

function ruleLabel(r: RuleSuggestion, home: string): string {
  if (r.kind === "profile") return `User folder of ${home}`;
  return `Drive ${r.from.slice(0, 2)}${r.missing ? " — not on this PC" : ""}`;
}

function renderMap(): void {
  if (!setup) return;
  const h = setup.plan.header;
  const rows = rules.map(
    (r, i) => `<div class="map-row${r.missing ? " missing" : ""}" data-rule="${i}">
      <div class="map-from" title="${escapeHtml(r.from)}">${escapeHtml(r.from)}<small>${escapeHtml(ruleLabel(r, h.computerName))}</small></div>
      <div class="map-arrow" aria-hidden="true">→</div>
      <input type="text" spellcheck="false" value="${escapeHtml(r.to)}" aria-label="New place for ${escapeHtml(r.from)}"
             data-status="Type the place on this PC, or click Browse" />
      <button type="button" class="secondary" data-browse="${i}" data-status="Choose the folder on this PC">Browse…</button>
    </div>`,
  );
  mapTable.innerHTML =
    `<div class="map-row head"><div>On ${escapeHtml(h.computerName)}</div><div></div><div>On this PC</div><div></div></div>` + rows.join("");
}

function sourceNote(s: SourcePlan): string {
  if (s.problem) return `<div class="src-note problem">${escapeHtml(s.problem)}</div>`;
  if (s.exists)
    return `<div class="src-note exists">Already on this PC: files that differ are copied to the restore record before they are replaced.</div>`;
  return "";
}

function renderSources(): void {
  const rows = sources.map((s) => {
    const on = chosen.has(s.index) && !s.problem;
    return `<div class="src-row" data-src="${s.index}" data-status="${escapeHtml(`${s.from} → ${s.to}`)}">
      <input type="checkbox" ${on ? "checked" : ""} ${s.problem ? "disabled" : ""} aria-label="Restore ${escapeHtml(s.label)}" />
      <div class="src-name">
        <strong>${escapeHtml(s.label)}</strong><span class="group">${escapeHtml(s.group)}</span>
        <div class="src-path" title="${escapeHtml(s.from)} → ${escapeHtml(s.to)}">${escapeHtml(s.from)} → <b>${escapeHtml(s.to)}</b></div>
        ${sourceNote(s)}
      </div>
      <div class="src-num">${s.files ? formatCount(s.files) : ""}</div>
      <div class="src-num">${s.bytes ? formatBytes(s.bytes) : ""}</div>
    </div>`;
  });
  srcTable.innerHTML = `<div class="src-row head"><div></div><div>Folder or file</div><div class="src-num">Files</div><div class="src-num">Size</div></div>` + rows.join("");
  updateRestoreSummary();
}

function picked(): SourcePlan[] {
  return sources.filter((s) => chosen.has(s.index) && !s.problem);
}

let spaceIssues: SpaceIssue[] = [];
/** Whole backup size when the backup has no per-item sizes, else null. */
let unsizedTotal: number | null = null;
let spaceTimer = 0;
let spaceSeq = 0;

function showSpace(): void {
  const banner = el<HTMLDivElement>("space-banner");
  banner.hidden = spaceIssues.length === 0;
  const hard = spaceIssues.filter((i) => !i.estimated);
  el("space-text").textContent = spaceIssues.length
    ? `Low disk space. ${spaceIssues.map((i) => i.message).join(" ")} ${hard.length ? "Free some space, choose another place, or tick fewer items." : "Check that there is enough room before restoring."}`
    : "";
}

function scheduleSpaceCheck(): void {
  window.clearTimeout(spaceTimer);
  spaceTimer = window.setTimeout(() => void refreshSpace(), 250);
}

async function refreshSpace(): Promise<SpaceIssue[]> {
  if (!restorePath) return [];
  const seq = ++spaceSeq;
  try {
    const issues = await api.checkSpace(
      restorePath,
      rules.map(({ from, to }) => ({ from, to })),
      picked().map((s) => s.index),
    );
    if (seq === spaceSeq) {
      spaceIssues = issues;
      showSpace();
    }
    return issues;
  } catch {
    return [];
  }
}

function updateRestoreSummary(): void {
  scheduleSpaceCheck();
  const list = picked();
  const files = list.reduce((n, s) => n + s.files, 0);
  const bytes = list.reduce((n, s) => n + s.bytes, 0);
  const blocked = sources.filter((s) => chosen.has(s.index) && s.problem).length;
  el("restore-selected").textContent = !list.length
    ? "Nothing selected"
    : unsizedTotal !== null
      ? `Selected: size not recorded (whole backup ${formatBytes(unsizedTotal)})`
      : `Selected: ${formatBytes(bytes)} in ${plural(files, "file")}`;
  el("restore-detail").textContent =
    `${plural(list.length, "item")} of ${sources.length} selected` +
    (blocked ? ` · ${plural(blocked, "item")} need a new place first` : "");
  restoreStart.disabled = list.length === 0 || jobRunning || installingId !== null;
}

function showRunning(names: string[]): void {
  runningBanner.hidden = names.length === 0;
  el("running-text").textContent = names.length
    ? `Claude is running (${names.join(", ")}). Close Claude Desktop and Claude Code before restoring, or they may write over the restored settings.`
    : "";
}

function schedulePreview(): void {
  window.clearTimeout(previewTimer);
  previewTimer = window.setTimeout(() => void refreshPreview(), 300);
}

async function refreshPreview(): Promise<void> {
  const seq = ++previewSeq;
  try {
    const plan = await api.previewRestore(restorePath, rules.map(({ from, to }) => ({ from, to })));
    if (seq !== previewSeq) return;
    sources = plan.sources;
    unsizedTotal = plan.sizesKnown ? null : plan.header.plannedBytes;
    renderSources();
    void loadEnv();
  } catch (e) {
    setStatus(errorMessage(e));
  }
}

async function openRestore(): Promise<void> {
  if (jobRunning || scanning) return;
  setStatus("Choose the backup file to restore…");
  let path: string | null;
  try {
    path = await api.chooseBackupToOpen();
  } catch (e) {
    setResting(errorMessage(e));
    return;
  }
  if (!path) {
    setStatus(restingStatus);
    return;
  }
  setStatus("Reading the backup file…");
  try {
    const s = await api.prepareRestore(path);
    restorePath = path;
    setup = s;
    rules = s.rules.map((r) => ({ ...r }));
    sources = s.plan.sources;
    unsizedTotal = s.plan.sizesKnown ? null : s.plan.header.plannedBytes;
    chosen.clear();
    for (const src of sources) if (!src.problem) chosen.add(src.index);
    const h = s.plan.header;
    el("restore-from").textContent = `${lastPart(path)} · made on ${h.computerName} (user ${h.userName}), ${h.createdLocal}`;
    renderMap();
    renderSources();
    showRunning(s.running);
    spaceIssues = [];
    showSpace();
    prereqs = [];
    installResult.clear();
    envPlans = [];
    envTouched = false;
    renderEnv();
    void loadPrereqs();
    void loadEnv();
    showView("restore");
    setResting(`Backup opened: ${plural(sources.length, "folder or file", "folders and files")}. Check the places, then click Restore.`);
  } catch (e) {
    setResting(errorMessage(e));
  }
}

function resetRules(): void {
  if (!setup) return;
  rules = setup.rules.map((r) => ({ ...r }));
  renderMap();
  schedulePreview();
  setStatus("Suggested places restored");
}

async function browseRule(i: number): Promise<void> {
  const r = rules[i];
  if (!r) return;
  try {
    const dir = await api.chooseFolder(r.to);
    if (!dir) return;
    r.to = dir;
    renderMap();
    schedulePreview();
    setStatus(`${r.from} now goes to ${dir}`);
  } catch (e) {
    setStatus(errorMessage(e));
  }
}

async function startRestore(): Promise<void> {
  if (!setup || jobRunning) return;
  const list = picked();
  if (list.length === 0) return;
  const running = await api.runningClaude().catch(() => [] as string[]);
  showRunning(running);
  if (running.length > 0) {
    const go = await confirmBox(
      "Claude is still running",
      `<p>${escapeHtml(running.join(", "))} is running. It may write over the restored settings when it closes.</p><p>Close Claude Desktop and Claude Code first, then click Restore again.</p>`,
      "Restore anyway",
      "Go back",
    );
    if (!go) {
      setStatus("Close Claude, then click Restore again.");
      return;
    }
  }
  const space = await refreshSpace();
  const hard = space.filter((i) => !i.estimated);
  if (hard.length > 0) {
    setResting(`Not enough free space. ${hard.map((i) => i.message).join(" ")}`);
    return;
  }
  if (space.length > 0) {
    const go = await confirmBox(
      "There may not be enough room",
      `<p>${space.map((i) => escapeHtml(i.message)).join("<br />")}</p><p>This backup was made before sizes were recorded per item, so the exact room needed is not known. If a drive fills up, the restore stops and can be undone.</p>`,
      "Restore anyway",
      "Go back",
    );
    if (!go) {
      setStatus("Free some space, then click Restore again.");
      return;
    }
  }
  const files = list.reduce((n, s) => n + s.files, 0);
  const bytes = list.reduce((n, s) => n + s.bytes, 0);
  const existing = list.filter((s) => s.exists).length;
  const ok = await confirmBox(
    "Restore now?",
    `<p>${plural(list.length, "item")}${unsizedTotal === null ? `, ${plural(files, "file")} (${formatBytes(bytes)})` : ""} will be restored to these places:</p>
     <ul>${list.map((s) => `<li>${escapeHtml(s.to)}</li>`).join("")}</ul>
     ${envChosen.size && envPlans.some((v) => envChosen.has(v.name) && !v.same) ? `<p>User variables to set: ${escapeHtml(envPlans.filter((v) => envChosen.has(v.name) && !v.same).map((v) => v.name).join(", "))}.</p>` : ""}
     <p>The backup file is checked first. ${existing ? `${plural(existing, "place")} already exist${existing === 1 ? "s" : ""}: every file that differs is copied to a restore record before it is replaced. ` : ""}You can undo the whole restore afterwards.</p>`,
    "Restore",
    "Cancel",
  );
  if (!ok) {
    setStatus(restingStatus);
    return;
  }
  startJob("restore", restorePath);
  try {
    showRestoreResult(
      await api.startRestore(
        restorePath,
        {
          sources: list.map((s) => s.index),
          rules: rules.map(({ from, to }) => ({ from, to })),
          updatePaths: updatePaths.checked,
          environment: envPlans.filter((v) => envChosen.has(v.name) && !v.same).map((v) => v.name),
        },
        onJobProgress,
      ),
    );
  } catch (e) {
    showJobError("Nothing was restored", errorMessage(e));
  } finally {
    endJob();
    void refreshUndoLink();
  }
}

function showRestoreResult(r: RestoreReport): void {
  resultPath = r.journalDir;
  lastRestoreId = lastPart(r.journalDir);
  const facts: Fact[] = [
    ["Restored", `${plural(r.written, "file")}, ${formatBytes(r.bytes)}`],
  ];
  if (r.unchanged) facts.push(["Already up to date", plural(r.unchanged, "file")]);
  if (r.replaced) facts.push(["Replaced", `${plural(r.replaced, "file")} (earlier versions kept in the restore record)`]);
  if (r.pathsUpdated.length) facts.push(["Paths updated in", plural(r.pathsUpdated.length, "settings file")]);
  if (r.historyRenamed) facts.push(["Project history moved", plural(r.historyRenamed, "project")]);
  if (r.variables.length) facts.push(["Variables set", r.variables.join(", ")]);
  facts.push(["Check after restoring", r.cancelled ? "Not done (stopped)" : `${formatCount(r.verified)} of ${plural(r.written, "file")} read back and matched`]);
  facts.push(["Time taken", timeText(r.durationMs / 1000)]);
  facts.push(["Restore record", r.journalDir]);
  const state = r.cancelled || r.problems.length ? "warn" : "ok";
  const title = r.cancelled
    ? "Restore stopped part way"
    : r.problems.length
      ? "Restored, with problems"
      : "Restore finished and checked";
  const [listTitle, list] = r.problems.length
    ? ["Problems", r.problems]
    : ["Settings files with updated paths", r.pathsUpdated];
  showResult(state, title, restorePath, facts, listTitle, list);
  resultUndo.hidden = r.written === 0;
  setResting(title);
}

async function undoRestore(rec: { id: string; files: number; replaced: number; createdLocal: string }): Promise<void> {
  if (jobRunning) return;
  const ok = await confirmBox(
    "Undo this restore?",
    `<p>Restore of ${escapeHtml(rec.createdLocal)}: the earlier versions of ${plural(rec.replaced, "replaced file")} are put back, and the ${plural(rec.files - rec.replaced, "file")} it added are moved to the restore record's <b>undone</b> folder.</p><p>Nothing is deleted: the current versions, including any changes made after the restore, are kept in that folder.</p>`,
    "Undo restore",
    "Cancel",
  );
  if (!ok) return;
  jobKind = "undo";
  jobRunning = true;
  setStatus("Undoing the restore…");
  try {
    const u = await api.undoRestore(rec.id);
    jobRunning = false;
    jobTitle.textContent = JOB_TITLE.undo[1];
    jobFile.textContent = "";
    jobRunningBox.hidden = true;
    jobResult.hidden = false;
    resultPath = u.undoneDir;
    const facts: Fact[] = [
      ["Put back", plural(u.putBack, "earlier file")],
      ["Moved aside", `${plural(u.movedAside, "file")} → ${u.undoneDir}`],
      ["Empty folders removed", formatCount(u.foldersRemoved)],
      ...(u.variablesRestored ? ([["Variables put back", formatCount(u.variablesRestored)]] as Fact[]) : []),
    ];
    showResult(u.problems.length ? "warn" : "ok", u.problems.length ? "Undone, with problems" : "The restore was undone", "", facts, "Problems", u.problems);
    resultReveal.hidden = u.movedAside === 0;
    showView("job");
    setResting(u.problems.length ? "Undone, with problems" : "The restore was undone");
  } catch (e) {
    jobRunning = false;
    setResting(errorMessage(e));
  } finally {
    jobRunning = false;
    void refreshUndoLink();
  }
}

async function refreshUndoLink(): Promise<RestoreRecord[]> {
  try {
    const list = await api.listRestores();
    undoListButton.hidden = list.length === 0;
    return list;
  } catch {
    return [];
  }
}

function canUndo(r: RestoreRecord): boolean {
  return !r.undone && (r.files > 0 || r.variables > 0);
}

async function renderRestoreList(): Promise<void> {
  const list = await refreshUndoLink();
  const box = el("restore-list");
  const total = list.reduce((n, r) => n + r.bytes, 0);
  el("restores-total").textContent = list.length ? `${plural(list.length, "record")} · ${formatBytes(total)} in all` : "";
  box.innerHTML = list.length
    ? list
        .map(
          (r, i) => `<div class="restore-item" data-status="${escapeHtml(r.dir)}">
        <div><strong>${escapeHtml(r.createdLocal)}</strong> — from ${escapeHtml(r.sourceComputer)}
          <small>${plural(r.files, "file")} written, ${formatCount(r.replaced)} replaced${r.variables ? `, ${plural(r.variables, "variable")}` : ""}${r.finished ? "" : " · stopped part way"}${r.undone ? " · undone" : ""} · record ${formatBytes(r.bytes)}</small></div>
        <button type="button" class="secondary" data-undo="${i}" ${canUndo(r) ? "" : "disabled"} data-status="Put back what this restore replaced">${r.undone ? "Undone" : "Undo"}</button>
        <button type="button" class="secondary" data-remove="${i}" data-status="Move this record to the Recycle Bin to free ${escapeHtml(formatBytes(r.bytes))}">Remove…</button>
      </div>`,
        )
        .join("")
    : `<div class="restore-item"><div class="muted">No restore records.</div></div>`;
  box.onclick = (e) => {
    const t = e.target as Element;
    const u = t.closest<HTMLButtonElement>("button[data-undo]");
    const rec = u && !u.disabled ? list[Number(u.dataset.undo)] : undefined;
    if (rec) {
      restoresDialog.close();
      void undoRestore(rec);
      return;
    }
    const rm = t.closest<HTMLButtonElement>("button[data-remove]");
    const old = rm ? list[Number(rm.dataset.remove)] : undefined;
    if (old) void removeRecord(old);
  };
}

async function removeRecord(r: RestoreRecord): Promise<void> {
  const ok = await confirmBox(
    "Remove this restore record?",
    `<p>Restore of <b>${escapeHtml(r.createdLocal)}</b> from ${escapeHtml(r.sourceComputer)}: its record (${escapeHtml(formatBytes(r.bytes))}) is moved to the Recycle Bin.</p>
     <p>The restored files on this PC stay as they are.${canUndo(r) ? " This restore can then no longer be undone, unless you put the record back from the Recycle Bin." : ""}</p>`,
    "Move to Recycle Bin",
    "Cancel",
  );
  if (!ok) return;
  setStatus("Moving the record to the Recycle Bin…");
  try {
    await api.removeRestoreRecord(r.id);
    setResting(`Record of ${r.createdLocal} moved to the Recycle Bin (${formatBytes(r.bytes)} freed)`);
  } catch (e) {
    setStatus(errorMessage(e));
  }
  if (restoresDialog.open) await renderRestoreList();
}

async function showRestores(): Promise<void> {
  await renderRestoreList();
  hideMenu();
  if (!restoresDialog.open) restoresDialog.showModal();
}

mapTable.addEventListener("change", (e) => {
  const input = e.target as HTMLInputElement;
  const row = input.closest<HTMLElement>("[data-rule]");
  const r = row ? rules[Number(row.dataset.rule)] : undefined;
  if (!r || input.type !== "text") return;
  r.to = input.value.trim();
  schedulePreview();
});
mapTable.addEventListener("click", (e) => {
  const b = (e.target as Element).closest<HTMLButtonElement>("button[data-browse]");
  if (b) void browseRule(Number(b.dataset.browse));
});
srcTable.addEventListener("change", (e) => {
  const input = e.target as HTMLInputElement;
  const row = input.closest<HTMLElement>("[data-src]");
  if (!row) return;
  const i = Number(row.dataset.src);
  if (input.checked) chosen.add(i);
  else chosen.delete(i);
  updateRestoreSummary();
});
srcTable.addEventListener("click", (e) => {
  const row = (e.target as Element).closest<HTMLElement>("[data-src]");
  if (!row || (e.target as Element).closest("input")) return;
  const box = row.querySelector<HTMLInputElement>("input[type=checkbox]");
  if (!box || box.disabled) return;
  box.checked = !box.checked;
  box.dispatchEvent(new Event("change", { bubbles: true }));
});
srcTable.addEventListener("contextmenu", (e) => {
  const row = (e.target as Element).closest<HTMLElement>("[data-src]");
  const s = row ? sources.find((x) => x.index === Number(row.dataset.src)) : undefined;
  if (!s) return;
  e.preventDefault();
  e.stopPropagation();
  const on = chosen.has(s.index);
  const set = (v: boolean): void => {
    if (v) chosen.add(s.index);
    else chosen.delete(s.index);
    renderSources();
  };
  showMenu(
    [
      { label: "Show target in File Explorer", disabled: !s.exists, run: () => void run(() => api.revealPath(s.to), "Opening File Explorer…"), status: "Open the place on this PC" },
      { label: "Copy target path", run: () => void copyPath(s.to), status: "Copy the place on this PC" },
      { label: "Copy original path", run: () => void copyPath(s.from), status: "Copy the place on the backed-up PC" },
      "separator",
      { label: "Select", disabled: on || !!s.problem, run: () => set(true) },
      { label: "Deselect", disabled: !on, run: () => set(false) },
      "separator",
      { label: "Select all", run: () => { for (const x of sources) if (!x.problem) chosen.add(x.index); renderSources(); } },
      { label: "Select none", run: () => { chosen.clear(); renderSources(); } },
    ],
    e.clientX,
    e.clientY,
  );
});

el("restore-button").addEventListener("click", () => {
  if (setup) showView("restore");
  else void openRestore();
});
el("restore-back").addEventListener("click", () => showView("home"));
el("restore-open").addEventListener("click", () => void openRestore());
el("restore-reset").addEventListener("click", resetRules);
el("running-recheck").addEventListener("click", () => {
  void api.runningClaude().then((r) => {
    showRunning(r);
    setStatus(r.length ? "Claude is still running" : "Claude is closed. You can restore now.");
  });
});
restoreStart.addEventListener("click", () => void startRestore());
undoListButton.addEventListener("click", () => void showRestores());
el("restores-close").addEventListener("click", () => restoresDialog.close());
resultUndo.addEventListener("click", () => {
  const id = lastRestoreId;
  void api.listRestores().then((list) => {
    const rec = list.find((r) => r.id === id);
    if (rec) void undoRestore(rec);
  });
});

// ---------- Programs and user variables (restore) ----------

const prqTable = el<HTMLDivElement>("prq-table");
const prqInstallAll = el<HTMLButtonElement>("prq-install-all");
const prqRecheck = el<HTMLButtonElement>("prq-recheck");
const envSection = el<HTMLDivElement>("env-section");
const envTable = el<HTMLDivElement>("env-table");

let prereqs: Prerequisite[] = [];
let prqChecking = false;
let installingId: string | null = null;
let installLine = "";
const installResult = new Map<string, InstallReport | string>();
let envPlans: EnvPlan[] = [];
const envChosen = new Set<string>();
let envTouched = false;

/** Missing, installable, and not installed during this session. */
function needsInstall(p: Prerequisite): boolean {
  const r = installResult.get(p.id);
  return !p.installed && !!p.package && !(typeof r === "object" && r.ok);
}

function prqState(p: Prerequisite): [string, string] {
  if (installingId === p.id) return ["state", installLine || "Starting winget…"];
  const r = installResult.get(p.id);
  if (typeof r === "string") return ["state failed", r];
  if (r && !r.ok) return ["state failed", r.message];
  if (p.installed) {
    const v = p.version ? ` ${p.version}` : "";
    return ["state ok", r?.restartNeeded ? `Installed${v} · restart Windows` : `Installed${v}`];
  }
  if (r?.ok) return ["state ok", r.restartNeeded ? "Installed · restart Windows" : "Installed just now"];
  return ["state missing", p.package ? "Not installed" : "Not installed · install it by hand"];
}

function renderPrereqs(): void {
  if (prqChecking && prereqs.length === 0) {
    prqTable.innerHTML = `<div class="src-row prq-row"><div class="muted">Looking for the programs on this PC…</div><div></div><div></div></div>`;
    return;
  }
  const busy = installingId !== null || jobRunning;
  const rows = prereqs.map((p) => {
    const [cls, text] = prqState(p);
    const was = p.oldVersion ? `Version ${p.oldVersion} on the old PC` : "On the old PC";
    const button =
      installingId === p.id
        ? `<button type="button" class="secondary" data-stop="1" data-status="Stop this installation">Stop</button>`
        : needsInstall(p)
          ? `<button type="button" class="secondary" data-install="${escapeHtml(p.id)}" ${busy ? "disabled" : ""} data-status="Install ${escapeHtml(p.name)} with winget (${escapeHtml(p.package)})">Install</button>`
          : "";
    return `<div class="src-row prq-row" data-prq="${escapeHtml(p.id)}">
      <div class="src-name"><strong>${escapeHtml(p.name)}</strong><div class="src-path">${escapeHtml(was)}${p.package ? ` · ${escapeHtml(p.package)}` : ""}</div></div>
      <div class="${cls}" title="${escapeHtml(text)}">${escapeHtml(text)}</div>
      <div>${button}</div>
    </div>`;
  });
  prqTable.innerHTML = rows.join("") || `<div class="src-row prq-row"><div class="muted">The backup lists no programs.</div><div></div><div></div></div>`;
  const missing = prereqs.filter(needsInstall);
  prqInstallAll.disabled = busy || missing.length === 0;
  prqRecheck.disabled = busy || prqChecking;
}

async function loadPrereqs(): Promise<void> {
  if (!restorePath) return;
  prqChecking = true;
  renderPrereqs();
  try {
    prereqs = await api.checkPrerequisites(restorePath);
  } catch (e) {
    setStatus(errorMessage(e));
  } finally {
    prqChecking = false;
    renderPrereqs();
  }
}

async function confirmInstall(list: Prerequisite[]): Promise<boolean> {
  return confirmBox(
    list.length === 1 ? `Install ${list[0]?.name ?? ""}?` : `Install ${list.length} programs?`,
    `<ul>${list.map((p) => `<li>${escapeHtml(p.name)} <span class="muted">(${escapeHtml(p.package)})</span></li>`).join("")}</ul>
     <p>winget downloads each program from its publisher and accepts its licence for you. Windows may ask for permission; click <b>Yes</b> there. This needs an internet connection.</p>`,
    "Install",
    "Cancel",
  );
}

async function installOne(p: Prerequisite): Promise<boolean> {
  installingId = p.id;
  installLine = "";
  installResult.delete(p.id);
  renderPrereqs();
  updateRestoreSummary();
  setStatus(`Installing ${p.name}…`);
  let ok = false;
  try {
    const r = await api.installPrerequisite(p.id, p.oldVersion, (line) => {
      installLine = line;
      const row = prqTable.querySelector<HTMLElement>(`[data-prq="${CSS.escape(p.id)}"] .state`);
      if (row) {
        row.textContent = line;
        row.title = line;
      }
    });
    installResult.set(p.id, r);
    ok = r.ok;
    setStatus(`${p.name}: ${r.message}`);
  } catch (e) {
    installResult.set(p.id, errorMessage(e));
    setStatus(`${p.name}: ${errorMessage(e)}`);
  } finally {
    installingId = null;
    renderPrereqs();
    updateRestoreSummary();
  }
  return ok;
}

async function installPrereqs(list: Prerequisite[]): Promise<void> {
  if (list.length === 0 || installingId || jobRunning) return;
  if (!(await confirmInstall(list))) return;
  let done = 0;
  for (const p of list) {
    const ok = await installOne(p);
    if (ok) done++;
    else if (String(installResult.get(p.id)).startsWith("The installation was stopped")) break;
  }
  await loadPrereqs();
  setResting(`${plural(done, "program")} of ${list.length} installed`);
}

function renderEnv(): void {
  envSection.hidden = envPlans.length === 0;
  envTable.innerHTML = envPlans
    .map((v) => {
      const on = envChosen.has(v.name) && !v.same;
      const detail = v.same
        ? "Already set on this PC"
        : v.isPath
          ? `Adds ${plural(v.added.length, "entry", "entries")}: <b>${escapeHtml(v.added.join("; "))}</b>`
          : `${v.current === null ? "New" : `Now: ${escapeHtml(v.current)}`} → <b>${escapeHtml(v.newValue)}</b>`;
      return `<div class="src-row env-row" data-env="${escapeHtml(v.name)}" data-status="${escapeHtml(v.isPath ? v.added.join("; ") || v.name : `${v.name} = ${v.newValue}`)}">
        <input type="checkbox" ${on ? "checked" : ""} ${v.same ? "disabled" : ""} aria-label="Set ${escapeHtml(v.name)}" />
        <div class="src-name"><strong>${escapeHtml(v.name)}</strong><div class="env-value">${detail}</div></div>
      </div>`;
    })
    .join("");
}

async function loadEnv(): Promise<void> {
  if (!restorePath) return;
  try {
    envPlans = await api.planEnvironment(restorePath, rules.map(({ from, to }) => ({ from, to })));
    if (!envTouched) {
      envChosen.clear();
      for (const v of envPlans) if (!v.same) envChosen.add(v.name);
    }
    renderEnv();
  } catch (e) {
    setStatus(errorMessage(e));
  }
}

prqTable.addEventListener("click", (e) => {
  const t = e.target as Element;
  if (t.closest("button[data-stop]")) {
    void api.cancelBackup();
    setStatus("Stopping the installation…");
    return;
  }
  const b = t.closest<HTMLButtonElement>("button[data-install]");
  const p = b && !b.disabled ? prereqs.find((x) => x.id === b.dataset.install) : undefined;
  if (p) void installPrereqs([p]);
});
prqInstallAll.addEventListener("click", () => {
  void installPrereqs(prereqs.filter(needsInstall));
});
prqRecheck.addEventListener("click", () => {
  installResult.clear();
  void loadPrereqs().then(() => setStatus("Programs checked again"));
});
envTable.addEventListener("change", (e) => {
  const input = e.target as HTMLInputElement;
  const row = input.closest<HTMLElement>("[data-env]");
  const name = row?.dataset.env;
  if (!name) return;
  envTouched = true;
  if (input.checked) envChosen.add(name);
  else envChosen.delete(name);
});

// ---------- Global context menu and keyboard ----------

document.addEventListener("contextmenu", (e) => {
  e.preventDefault();
  if (aboutDialog.open || confirmDialog.open || restoresDialog.open) return;
  showMenu(appMenuEntries(), e.clientX, e.clientY);
});

document.addEventListener("keydown", (e) => {
  if (e.key === "F1") {
    e.preventDefault();
    showAbout();
  } else if (e.key === "Escape") {
    if (isMenuOpen()) hideMenu();
    else if (confirmDialog.open || restoresDialog.open) return;
    else if (scanning) void cancelScan();
    else if (jobRunning) void cancelJob();
  } else if (e.key === "F5" || (e.ctrlKey && (e.key === "r" || e.key === "R"))) {
    e.preventDefault(); // no page reloads in a desktop app
    if (!scanView.hidden && !scanning && !jobRunning && e.key === "F5") void startScan();
  }
});

// ---------- Start-up ----------

async function init(): Promise<void> {
  try {
    info = await api.getAppInfo();
    statusVersion.textContent = `${info.organization} | v${info.version}`;
    fillAbout(info);
  } catch (e) {
    setResting(`Could not read application details: ${errorMessage(e)}`);
  }
  void refreshUndoLink();
}

void init();
