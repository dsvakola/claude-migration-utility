// A small context-menu component shared by every screen.

export interface MenuAction {
  label: string;
  run: () => void;
  shortcut?: string;
  status?: string;
  disabled?: boolean;
}

export type MenuEntry = MenuAction | "separator";

let menuEl: HTMLDivElement | null = null;
let actions: MenuAction[] = [];

function ensureMenu(): HTMLDivElement {
  if (menuEl) return menuEl;
  const el = document.createElement("div");
  el.className = "context-menu";
  el.setAttribute("role", "menu");
  el.hidden = true;
  el.addEventListener("click", (e) => {
    const button = (e.target as Element).closest<HTMLButtonElement>("button[data-index]");
    if (!button || button.disabled) return;
    const action = actions[Number(button.dataset.index)];
    hideMenu();
    action?.run();
  });
  el.addEventListener("keydown", (e) => {
    const buttons = [...el.querySelectorAll<HTMLButtonElement>("button:not(:disabled)")];
    const i = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const next = e.key === "ArrowDown" ? (i + 1) % buttons.length : (i - 1 + buttons.length) % buttons.length;
      buttons[next]?.focus();
    } else if (e.key === "Escape") {
      e.preventDefault();
      hideMenu();
    }
  });
  document.body.appendChild(el);
  document.addEventListener("mousedown", (e) => {
    if (!el.hidden && !el.contains(e.target as Node)) hideMenu();
  });
  window.addEventListener("blur", hideMenu);
  window.addEventListener("resize", hideMenu);
  menuEl = el;
  return el;
}

export function hideMenu(): void {
  if (menuEl) menuEl.hidden = true;
}

export function isMenuOpen(): boolean {
  return menuEl !== null && !menuEl.hidden;
}

export function showMenu(entries: MenuEntry[], x: number, y: number): void {
  const el = ensureMenu();
  actions = [];
  el.replaceChildren();
  for (const entry of entries) {
    if (entry === "separator") {
      el.appendChild(document.createElement("hr"));
      continue;
    }
    const b = document.createElement("button");
    b.type = "button";
    b.setAttribute("role", "menuitem");
    b.dataset.index = String(actions.length);
    b.disabled = entry.disabled === true;
    if (entry.status) b.dataset.status = entry.status;
    const label = document.createElement("span");
    label.textContent = entry.label;
    b.appendChild(label);
    if (entry.shortcut) {
      const k = document.createElement("kbd");
      k.textContent = entry.shortcut;
      b.appendChild(k);
    }
    el.appendChild(b);
    actions.push(entry);
  }
  el.hidden = false;
  const r = el.getBoundingClientRect();
  el.style.left = `${Math.max(4, Math.min(x, window.innerWidth - r.width - 4))}px`;
  el.style.top = `${Math.max(4, Math.min(y, window.innerHeight - r.height - 4))}px`;
  el.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
}
