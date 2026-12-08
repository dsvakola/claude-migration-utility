import {
  api,
  errorMessage,
  type AppInfo,
  type BackupPhase,
  type BackupProgress,
  type BackupReport,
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

function showView(view: "home" | "scan" | "job"): void {
  homeView.hidden = view !== "home";
  scanView.hidden = view !== "scan";
  jobView.hidden = view !== "job";
  setResting(view === "home" ? READY : restingStatus);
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
    const onClose = (): void => finish(false);
    confirmYes.onclick = () => finish(true);
    confirmNo.onclick = () => finish(false);
    confirmDialog.addEventListener("close", onClose);
    hideMenu();
    confirmDialog.showModal();
    confirmNo.focus();
  });
}

// ---------- Backup and check ----------

type JobKind = "backup" | "verify";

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

let jobKind: JobKind = "backup";
let paused = false;
let resultPath = "";
let lastPhase: BackupPhase | null = null;
let samples: { t: number; bytes: number }[] = [];

const PHASE_LABEL: Record<BackupPhase, string> = {
  preparing: "Finding the files",
  writing: "Backing up",
  verifying: "Checking the backup file",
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
  resultPath = path;
  jobTitle.textContent = kind === "backup" ? "Creating the backup" : "Checking a backup file";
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
  setStatus(kind === "backup" ? "Backing up…" : "Checking the backup file…");
}

function endJob(): void {
  jobRunning = false;
  jobTitle.textContent = jobKind === "backup" ? "Backup" : "Backup file check";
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
    lastPhase = p.phase;
    samples = [];
  }
  const now = performance.now();
  if (!paused) samples.push({ t: now, bytes: p.bytesDone });
  while (samples.length > 2 && now - (samples[0]?.t ?? now) > 4000) samples.shift();

  const pct = p.bytesTotal > 0 ? Math.min(100, (p.bytesDone / p.bytesTotal) * 100) : 0;
  const label = PHASE_LABEL[p.phase];
  jobPhase.textContent = paused ? `${label} (paused)` : `${label}…`;
  jobPercent.textContent = p.phase === "preparing" ? "" : `${Math.floor(pct)}%`;
  jobFill.style.width = p.phase === "preparing" ? "0%" : `${pct}%`;
  jobCurrent.textContent = p.current;

  if (p.phase === "preparing") {
    jobCount.textContent = "Listing the files in the ticked folders";
  } else if (p.phase === "writing") {
    jobCount.textContent = `${formatCount(p.filesDone)} of ${plural(p.filesTotal, "file")} · ${formatBytes(p.bytesDone)} of ${formatBytes(p.bytesTotal)}`;
  } else {
    jobCount.textContent = `${plural(p.filesDone, "file")} checked · ${formatBytes(p.bytesDone)} of ${formatBytes(p.bytesTotal)} read`;
  }

  const first = samples[0];
  const last = samples[samples.length - 1];
  if (!paused && first && last && last.t - first.t > 800 && p.phase !== "preparing") {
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
  if (lastPhase) jobPhase.textContent = paused ? `${PHASE_LABEL[lastPhase]} (paused)` : `${PHASE_LABEL[lastPhase]}…`;
  setStatus(paused ? "Paused. Click Resume to continue." : "Continuing…");
  await api.pauseBackup(paused);
}

async function cancelJob(): Promise<void> {
  if (!jobRunning) return;
  const backup = jobKind === "backup" && lastPhase !== "verifying";
  const ok = await confirmBox(
    backup ? "Stop the backup?" : "Stop checking?",
    backup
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
  resultBack.hidden = jobKind !== "backup" || !report;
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
resultBack.addEventListener("click", () => showView(report ? "scan" : "home"));
el("result-done").addEventListener("click", () => showView("home"));

// ---------- Global context menu and keyboard ----------

document.addEventListener("contextmenu", (e) => {
  e.preventDefault();
  if (aboutDialog.open || confirmDialog.open) return;
  showMenu(appMenuEntries(), e.clientX, e.clientY);
});

document.addEventListener("keydown", (e) => {
  if (e.key === "F1") {
    e.preventDefault();
    showAbout();
  } else if (e.key === "Escape") {
    if (isMenuOpen()) hideMenu();
    else if (confirmDialog.open) return;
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
}

void init();
