import { api, errorMessage, type AppInfo } from "./api";

const READY = "Ready";

function el<T extends HTMLElement>(id: string): T {
  const node = document.getElementById(id);
  if (!node) throw new Error(`Missing element #${id}`);
  return node as T;
}

const statusMessage = el<HTMLSpanElement>("status-message");
const statusVersion = el<HTMLSpanElement>("status-version");
const aboutDialog = el<HTMLDialogElement>("about-dialog");
const contextMenu = el<HTMLDivElement>("context-menu");

let info: AppInfo | null = null;

// ---------- Status bar ----------

function setStatus(text: string): void {
  statusMessage.textContent = text;
}

function statusFor(target: EventTarget | null): string | null {
  if (!(target instanceof Element)) return null;
  const holder = target.closest<HTMLElement>("[data-status]");
  return holder?.dataset.status ?? null;
}

document.addEventListener("mouseover", (e) => {
  setStatus(statusFor(e.target) ?? READY);
});
document.addEventListener("focusin", (e) => {
  const text = statusFor(e.target);
  if (text) setStatus(text);
});
document.documentElement.addEventListener("mouseleave", () => setStatus(READY));

// ---------- Links (opened by Rust with fixed addresses) ----------

async function run(action: () => Promise<void>, busy: string): Promise<void> {
  setStatus(busy);
  try {
    await action();
    setStatus(READY);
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
  hideContextMenu();
  if (!aboutDialog.open) aboutDialog.showModal();
  setStatus("About Claude Migration Utility");
}

el("about-button").addEventListener("click", showAbout);
el("about-close").addEventListener("click", () => aboutDialog.close());
aboutDialog.addEventListener("close", () => setStatus(READY));
aboutDialog.addEventListener("click", (e) => {
  // Click on the backdrop closes the dialog.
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

// ---------- Context menu ----------

function hideContextMenu(): void {
  contextMenu.hidden = true;
}

function showContextMenu(x: number, y: number): void {
  contextMenu.hidden = false;
  const { innerWidth: w, innerHeight: h } = window;
  const r = contextMenu.getBoundingClientRect();
  contextMenu.style.left = `${Math.min(x, w - r.width - 4)}px`;
  contextMenu.style.top = `${Math.min(y, h - r.height - 4)}px`;
  contextMenu.querySelector<HTMLButtonElement>("button")?.focus();
}

document.addEventListener("contextmenu", (e) => {
  e.preventDefault();
  if (aboutDialog.open) return;
  showContextMenu(e.clientX, e.clientY);
});
document.addEventListener("mousedown", (e) => {
  if (!contextMenu.hidden && !contextMenu.contains(e.target as Node)) hideContextMenu();
});
window.addEventListener("blur", hideContextMenu);
window.addEventListener("resize", hideContextMenu);

contextMenu.addEventListener("click", (e) => {
  const button = (e.target as Element).closest<HTMLButtonElement>("button[data-action]");
  if (!button) return;
  hideContextMenu();
  switch (button.dataset.action) {
    case "about":
      showAbout();
      break;
    case "website":
      void openWebsite();
      break;
    case "email":
      void openEmail();
      break;
  }
});

// ---------- Keyboard ----------

document.addEventListener("keydown", (e) => {
  if (e.key === "F1") {
    e.preventDefault();
    showAbout();
  } else if (e.key === "Escape" && !contextMenu.hidden) {
    hideContextMenu();
  } else if (e.key === "F5" || (e.ctrlKey && (e.key === "r" || e.key === "R"))) {
    e.preventDefault(); // no page reloads in a desktop app
  }
});

// ---------- Start-up ----------

async function init(): Promise<void> {
  try {
    info = await api.getAppInfo();
    statusVersion.textContent = `${info.organization} | v${info.version}`;
    fillAbout(info);
  } catch (e) {
    setStatus(`Could not read application details: ${errorMessage(e)}`);
  }
}

void init();
