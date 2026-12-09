// Virtual-scrolling tree of scan results with tri-state check boxes.
// Only the visible rows exist in the DOM, so long lists stay fast.

import type { ScanGroup, ScanItem, ScanReport } from "./api";
import { escapeHtml, formatBytes, formatCount } from "./format";

export const ROW_HEIGHT = 30;
const OVERSCAN = 8;

export type CheckState = "on" | "off" | "mixed";

export interface Node {
  key: string;
  level: number;
  label: string;
  group: ScanGroup;
  item: ScanItem | null; // null for group rows
  children: Node[];
  parent: Node | null;
}

export interface Totals {
  bytes: number;
  files: number;
  items: number;
  skippedBytes: number;
}

export interface TreeEvents {
  onSelectionChange: () => void;
  onFocusChange: (node: Node | null) => void;
  onContextMenu: (node: Node | null, x: number, y: number) => void;
}

const ICONS: Record<string, string> = {
  group:
    '<svg viewBox="0 0 16 16"><rect x="1.5" y="2.5" width="13" height="11" rx="2" fill="none" stroke="currentColor" stroke-width="1.3"/><path d="M1.5 6h13" stroke="currentColor" stroke-width="1.3"/></svg>',
  folder:
    '<svg viewBox="0 0 16 16"><path d="M1.5 4.2c0-.7.5-1.2 1.2-1.2h3.4l1.5 1.6h5.7c.7 0 1.2.5 1.2 1.2v6.5c0 .7-.5 1.2-1.2 1.2H2.7c-.7 0-1.2-.5-1.2-1.2z" fill="currentColor" opacity=".9"/></svg>',
  file: '<svg viewBox="0 0 16 16"><path d="M3.5 1.5h6l3 3v10h-9z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round"/><path d="M9.5 1.5v3h3" fill="none" stroke="currentColor" stroke-width="1.3"/></svg>',
  tool: '<svg viewBox="0 0 16 16"><path d="M10.8 1.6a3.6 3.6 0 0 0-4 4.9L1.9 11.4a1.4 1.4 0 0 0 2 2l4.9-4.9a3.6 3.6 0 0 0 4.9-4l-2.1 2.1-1.8-.4-.4-1.8z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round"/></svg>',
  variable:
    '<svg viewBox="0 0 16 16"><path d="M5 3C3.5 3 3.5 4.5 3.5 6S2 8 2 8s1.5 0 1.5 2-0 3 1.5 3M11 3c1.5 0 1.5 1.5 1.5 3S14 8 14 8s-1.5 0-1.5 2 0 3-1.5 3" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/></svg>',
};

const LOCK =
  '<svg viewBox="0 0 16 16" class="lock"><rect x="3.5" y="7" width="9" height="7" rx="1.5" fill="currentColor"/><path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2" fill="none" stroke="currentColor" stroke-width="1.4"/></svg>';

/** "620 MB of 11.2 GB" when only part is selected, otherwise just the size. */
function sizeOf(selected: number, total: number): string {
  return selected === total
    ? formatBytes(total)
    : `${formatBytes(selected)} <span class="muted">of ${formatBytes(total)}</span>`;
}

export class ScanTree {
  private readonly body: HTMLElement;
  private readonly spacer: HTMLElement;
  private readonly rowsEl: HTMLElement;
  private readonly events: TreeEvents;

  private roots: Node[] = [];
  private visible: Node[] = [];
  private expanded = new Set<string>();
  private checked = new Map<string, boolean>(); // leaf key -> checked
  private userChoice = new Map<string, boolean>(); // survives rescans
  private focusIndex = -1;

  constructor(body: HTMLElement, events: TreeEvents) {
    this.body = body;
    this.events = events;
    this.spacer = document.createElement("div");
    this.spacer.className = "tree-spacer";
    this.rowsEl = document.createElement("div");
    this.rowsEl.className = "tree-rows";
    this.spacer.appendChild(this.rowsEl);
    body.replaceChildren(this.spacer);

    body.addEventListener("scroll", () => this.render());
    new ResizeObserver(() => this.render()).observe(body);
    body.addEventListener("click", (e) => this.onClick(e));
    body.addEventListener("dblclick", (e) => {
      const i = this.indexAt(e);
      const node = i >= 0 ? this.visible[i] : undefined;
      if (node && node.children.length > 0 && !(e.target as Element).closest(".check")) {
        this.toggleExpand(node);
      }
    });
    body.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      e.stopPropagation();
      const i = this.indexAt(e);
      if (i >= 0) this.setFocus(i);
      this.events.onContextMenu(i >= 0 ? (this.visible[i] ?? null) : null, e.clientX, e.clientY);
    });
    body.addEventListener("keydown", (e) => this.onKey(e));
  }

  // ---------- Data ----------

  load(report: ScanReport): void {
    const roots: Node[] = [];
    const firstLoad = this.roots.length === 0;
    this.checked.clear();
    for (const group of report.groups) {
      const g: Node = { key: `group:${group.id}`, level: 0, label: group.label, group, item: null, children: [], parent: null };
      for (const item of group.items) {
        const n = this.makeNode(item, group, g, 1);
        g.children.push(n);
      }
      roots.push(g);
      if (firstLoad) this.expanded.add(g.key);
    }
    this.roots = roots;
    this.rebuild();
  }

  private makeNode(item: ScanItem, group: ScanGroup, parent: Node, level: number): Node {
    const n: Node = { key: item.id, level, label: item.label, group, item, children: [], parent };
    for (const c of item.children) n.children.push(this.makeNode(c, group, n, level + 1));
    if (n.children.length === 0) {
      const choice = item.locked ? undefined : this.userChoice.get(n.key);
      this.checked.set(n.key, choice ?? item.selected);
    }
    return n;
  }

  // ---------- Selection ----------

  private leaves(node: Node, out: Node[] = []): Node[] {
    if (node.children.length === 0) {
      if (node.item) out.push(node);
    } else {
      for (const c of node.children) this.leaves(c, out);
    }
    return out;
  }

  state(node: Node): CheckState {
    const leaves = this.leaves(node);
    if (leaves.length === 0) return "off";
    let on = 0;
    for (const l of leaves) if (this.checked.get(l.key)) on++;
    return on === 0 ? "off" : on === leaves.length ? "on" : "mixed";
  }

  isLocked(node: Node): boolean {
    const leaves = this.leaves(node);
    return leaves.length > 0 && leaves.every((l) => l.item?.locked === true);
  }

  setChecked(node: Node, value: boolean): void {
    for (const l of this.leaves(node)) {
      if (l.item?.locked) continue;
      this.checked.set(l.key, value);
      this.userChoice.set(l.key, value);
    }
    this.render();
    this.events.onSelectionChange();
  }

  toggle(node: Node): void {
    if (this.isLocked(node)) return;
    this.setChecked(node, this.state(node) !== "on");
  }

  /** Restores the recommended selection everywhere. */
  resetToDefaults(): void {
    this.userChoice.clear();
    for (const r of this.roots) {
      for (const l of this.leaves(r)) this.checked.set(l.key, l.item?.selected ?? false);
    }
    this.render();
    this.events.onSelectionChange();
  }

  totals(node?: Node): Totals {
    const t: Totals = { bytes: 0, files: 0, items: 0, skippedBytes: 0 };
    const nodes = node ? [node] : this.roots;
    for (const n of nodes) {
      for (const l of this.leaves(n)) {
        const it = l.item;
        if (!it) continue;
        if (this.checked.get(l.key)) {
          t.bytes += it.sizeBytes;
          t.files += it.fileCount;
          t.items++;
          t.skippedBytes += it.excludedBytes;
        } else {
          t.skippedBytes += it.sizeBytes + it.excludedBytes;
        }
      }
    }
    return t;
  }

  private totalSize(node: Node): number {
    let s = 0;
    for (const l of this.leaves(node)) s += l.item?.sizeBytes ?? 0;
    return s;
  }

  /** True when the leaf item with this id is ticked. */
  isCheckedId(id: string): boolean {
    return this.checked.get(id) ?? false;
  }

  /** IDs of the checked items, for the backup step. */
  selectedIds(): string[] {
    return [...this.checked].filter(([, v]) => v).map(([k]) => k);
  }

  // ---------- Expand / collapse ----------

  private rebuild(): void {
    const out: Node[] = [];
    const walk = (n: Node): void => {
      out.push(n);
      if (n.children.length > 0 && this.expanded.has(n.key)) n.children.forEach(walk);
    };
    this.roots.forEach(walk);
    this.visible = out;
    this.spacer.style.height = `${out.length * ROW_HEIGHT}px`;
    if (this.focusIndex >= out.length) this.focusIndex = out.length - 1;
    this.render();
  }

  toggleExpand(node: Node, open?: boolean): void {
    if (node.children.length === 0) return;
    const want = open ?? !this.expanded.has(node.key);
    if (want) this.expanded.add(node.key);
    else this.expanded.delete(node.key);
    this.rebuild();
  }

  expandAll(open: boolean): void {
    const walk = (n: Node): void => {
      if (n.children.length > 0) {
        if (open) this.expanded.add(n.key);
        else this.expanded.delete(n.key);
        n.children.forEach(walk);
      }
    };
    this.roots.forEach(walk);
    this.rebuild();
  }

  // ---------- Focus and keyboard ----------

  focused(): Node | null {
    return this.visible[this.focusIndex] ?? null;
  }

  private setFocus(i: number): void {
    if (this.visible.length === 0) return;
    this.focusIndex = Math.max(0, Math.min(i, this.visible.length - 1));
    const top = this.focusIndex * ROW_HEIGHT;
    if (top < this.body.scrollTop) this.body.scrollTop = top;
    else if (top + ROW_HEIGHT > this.body.scrollTop + this.body.clientHeight) {
      this.body.scrollTop = top + ROW_HEIGHT - this.body.clientHeight;
    }
    this.render();
    this.events.onFocusChange(this.focused());
  }

  private onKey(e: KeyboardEvent): void {
    const node = this.focused();
    const page = Math.max(1, Math.floor(this.body.clientHeight / ROW_HEIGHT) - 1);
    switch (e.key) {
      case "ArrowDown":
        this.setFocus(this.focusIndex + 1);
        break;
      case "ArrowUp":
        this.setFocus(this.focusIndex - 1);
        break;
      case "PageDown":
        this.setFocus(this.focusIndex + page);
        break;
      case "PageUp":
        this.setFocus(this.focusIndex - page);
        break;
      case "Home":
        this.setFocus(0);
        break;
      case "End":
        this.setFocus(this.visible.length - 1);
        break;
      case "ArrowRight":
        if (node && node.children.length > 0) {
          if (!this.expanded.has(node.key)) this.toggleExpand(node, true);
          else this.setFocus(this.focusIndex + 1);
        }
        break;
      case "ArrowLeft":
        if (node && node.children.length > 0 && this.expanded.has(node.key)) this.toggleExpand(node, false);
        else if (node?.parent) this.setFocus(this.visible.indexOf(node.parent));
        break;
      case " ":
        if (node) this.toggle(node);
        break;
      case "ContextMenu":
        if (node) {
          const r = this.body.getBoundingClientRect();
          const y = r.top + this.focusIndex * ROW_HEIGHT - this.body.scrollTop + ROW_HEIGHT;
          this.events.onContextMenu(node, r.left + 40, y);
        }
        break;
      default:
        return;
    }
    e.preventDefault();
  }

  private indexAt(e: MouseEvent): number {
    const row = (e.target as Element).closest<HTMLElement>(".row");
    return row ? Number(row.dataset.index) : -1;
  }

  private onClick(e: MouseEvent): void {
    const i = this.indexAt(e);
    if (i < 0) return;
    const node = this.visible[i];
    if (!node) return;
    const target = e.target as Element;
    if (target.closest(".chevron")) this.toggleExpand(node);
    else if (target.closest(".check")) this.toggle(node);
    this.setFocus(i);
  }

  // ---------- Rendering ----------

  render(): void {
    const h = this.body.clientHeight;
    const first = Math.max(0, Math.floor(this.body.scrollTop / ROW_HEIGHT) - OVERSCAN);
    const last = Math.min(this.visible.length, Math.ceil((this.body.scrollTop + h) / ROW_HEIGHT) + OVERSCAN);
    let html = "";
    for (let i = first; i < last; i++) {
      const node = this.visible[i];
      if (node) html += this.rowHtml(node, i);
    }
    this.rowsEl.innerHTML = html;
    // Positions are set through the DOM, not style="" attributes: the
    // content security policy blocks inline style attributes.
    for (const row of this.rowsEl.children) {
      const r = row as HTMLElement;
      r.style.top = `${Number(r.dataset.index) * ROW_HEIGHT}px`;
      const name = r.firstElementChild as HTMLElement | null;
      if (name) name.style.paddingLeft = `${Number(r.dataset.indent) + 6}px`;
    }
  }

  private rowHtml(node: Node, i: number): string {
    const it = node.item;
    const hasKids = node.children.length > 0;
    const open = this.expanded.has(node.key);
    const state = this.state(node);
    const locked = this.isLocked(node);
    const kind = it ? (it.kind === "folder" ? "folder" : it.kind) : "group";

    let size = "";
    let files = "";
    let note = "";
    if (!it) {
      const sel = this.totals(node);
      size = sizeOf(sel.bytes, this.totalSize(node));
      note = escapeHtml(node.group.description);
    } else {
      if (it.kind === "file" || it.kind === "folder") {
        if (!it.missing) {
          size = hasKids ? sizeOf(this.totals(node).bytes, it.sizeBytes) : formatBytes(it.sizeBytes);
          files = formatCount(it.fileCount);
        }
      }
      note = escapeHtml(it.note);
      if (it.excludedBytes > 0) note += ` <span class="muted">(${formatBytes(it.excludedBytes)} skipped)</span>`;
    }

    const classes = ["row"];
    if (!it) classes.push("group-row");
    if (i === this.focusIndex) classes.push("focused");
    if (it?.missing) classes.push("missing");
    if (it?.advice === "credential") classes.push("credential");
    if (state === "off" && it) classes.push("unchecked");

    const status = it ? `${it.path || it.label}${it.note ? " — " + it.note : ""}` : `${node.label}: ${node.group.description}`;
    const indent = node.level * 20;
    const chevron = hasKids
      ? `<span class="chevron${open ? " open" : ""}" aria-hidden="true"><svg viewBox="0 0 16 16"><path d="M6 3.5 10.5 8 6 12.5" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg></span>`
      : '<span class="chevron"></span>';
    const check = locked
      ? `<span class="check locked" title="Cannot be selected">${LOCK}</span>`
      : `<span class="check ${state}" role="checkbox" aria-checked="${state === "mixed" ? "mixed" : state === "on"}"></span>`;

    return `<div class="${classes.join(" ")}" data-index="${i}" data-indent="${indent}" data-status="${escapeHtml(status)}" role="treeitem" aria-level="${node.level + 1}"${hasKids ? ` aria-expanded="${open}"` : ""}>
<div class="c-name">${chevron}${check}<span class="icon ${kind}">${ICONS[kind] ?? ""}</span><span class="label" title="${escapeHtml(it?.path ?? node.label)}">${escapeHtml(node.label)}</span></div>
<div class="c-size">${size}</div><div class="c-files">${files}</div><div class="c-note" title="${escapeHtml(it?.note ?? node.group.description)}">${note}</div></div>`;
  }
}
