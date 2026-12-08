import { api, errorMessage, type AppInfo, type ScanProgress, type ScanReport } from "./api";
import { formatBytes, formatCount, plural } from "./format";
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

let info: AppInfo | null = null;
let report: ScanReport | null = null;
let scanning = false;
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
  if (scanning) return;
  setStatus(statusFor(e.target) ?? restingStatus);
});
document.addEventListener("focusin", (e) => {
  if (scanning) return;
  const text = statusFor(e.target);
  if (text) setStatus(text);
});
document.documentElement.addEventListener("mouseleave", () => {
  if (!scanning) setStatus(restingStatus);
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

function showView(view: "home" | "scan"): void {
  homeView.hidden = view !== "home";
  scanView.hidden = view !== "scan";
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

// ---------- Global context menu and keyboard ----------

document.addEventListener("contextmenu", (e) => {
  e.preventDefault();
  if (aboutDialog.open) return;
  showMenu(appMenuEntries(), e.clientX, e.clientY);
});

document.addEventListener("keydown", (e) => {
  if (e.key === "F1") {
    e.preventDefault();
    showAbout();
  } else if (e.key === "Escape") {
    if (isMenuOpen()) hideMenu();
    else if (scanning) void cancelScan();
  } else if (e.key === "F5" || (e.ctrlKey && (e.key === "r" || e.key === "R"))) {
    e.preventDefault(); // no page reloads in a desktop app
    if (!scanView.hidden && !scanning && e.key === "F5") void startScan();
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
