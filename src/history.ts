import { invoke } from "@tauri-apps/api/core";
import { saveConversationMarkdown } from "./export";
import { IS_WEB } from "./platform";
import type { Source } from "./provider_api";

export interface HistoryMessage {
  question: string;
  images: string[];
  answer: string;
  model: string;
  sources: Source[];
  web: boolean;
  model_id?: string | null;
}

export interface ConversationDetail {
  id: number;
  title: string;
  provider: string;
  model: string;
  created_at: number;
  messages: HistoryMessage[];
}

interface ConversationSummary {
  id: number;
  title: string;
  provider: string;
  model: string;
  updated_at: number;
  pinned: boolean;
}

// Dragging a pinned row: how long to hold it, and how far it may move meanwhile.
const HOLD_MOUSE_MS = 250;
const HOLD_TOUCH_MS = 400;
const HOLD_SLOP_PX = 8;
const EDGE_SCROLL_PX = 30;
const EDGE_SCROLL_STEP = 6;

interface RowDrag {
  row: HTMLElement;
  pointerId: number;
  x: number;
  y: number;
  timer: number;
  frame: number;
  touch: boolean;
  active: boolean;
  // The pinned rows as they were when the drag started.
  original: HTMLElement[];
}

function pinIcon(filled: boolean): SVGSVGElement {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("width", "13");
  svg.setAttribute("height", "13");
  svg.setAttribute("fill", filled ? "currentColor" : "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", "2");
  svg.setAttribute("stroke-linejoin", "round");
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("aria-hidden", "true");
  const head = document.createElementNS(ns, "path");
  head.setAttribute("d", "M9 3h6l-1 7 4 3v2H6v-2l4-3z");
  const needle = document.createElementNS(ns, "path");
  needle.setAttribute("d", "M12 15v6");
  svg.append(head, needle);
  return svg;
}

export interface HistoryPanel {
  toggle: () => void;
  close: (silent?: boolean) => void;
  isOpen: () => boolean;
  isViewing: () => boolean;
  viewing: () => ConversationDetail | null;
  isListOpen: () => boolean;
  focusSearch: () => void;
  open: () => Promise<void>;
  showList: () => Promise<void>;
}

export function initHistoryPanel(opts: {
  renderConversation: (body: HTMLElement, conv: ConversationDetail) => void;
  onOpen: () => void;
  onClose?: () => void;
  onViewChange?: (conv: ConversationDetail | null) => void;
  onDeleted?: (id: number) => void;
}): HistoryPanel {
  const panel = document.getElementById("history") as HTMLDivElement;
  const search = document.getElementById("history-search") as HTMLInputElement;
  const list = document.getElementById("history-list") as HTMLDivElement;
  const view = document.getElementById("history-view") as HTMLDivElement;
  const viewTitle = document.getElementById("history-view-title") as HTMLSpanElement;
  const viewBody = document.getElementById("history-view-body") as HTMLDivElement;
  const results = document.getElementById("results") as HTMLDivElement;
  const btn = document.getElementById("history-btn") as HTMLButtonElement;
  const exportBtn = document.getElementById("history-export") as HTMLButtonElement;
  const deleteBtn = document.getElementById("history-delete") as HTMLButtonElement;
  const closeBtn = document.getElementById("history-close") as HTMLButtonElement;

  let viewing: ConversationDetail | null = null;
  let debounce = 0;
  // Web only: a conversation still loading when the page changed is not shown.
  let navigation = 0;

  async function refreshList() {
    const query = search.value;
    const items = await invoke<ConversationSummary[]>("history_list", {
      query,
      limit: 100,
    });
    // Pins hidden by a search would lose their places, so no reordering then.
    const reorderable = query.trim() === "";
    cancelDrag();
    list.textContent = "";
    if (items.length === 0) {
      const empty = document.createElement("div");
      empty.className = "history-empty";
      empty.textContent = "기록이 없습니다";
      list.appendChild(empty);
      return;
    }
    items.forEach((it) => {
      const row = document.createElement("div");
      row.className = "history-item";
      row.tabIndex = 0;
      row.dataset.id = String(it.id);
      if (it.pinned) row.classList.add("pinned");
      const title = document.createElement("div");
      title.className = "history-title";
      title.textContent = it.title;
      const meta = document.createElement("div");
      meta.className = "history-meta";
      meta.textContent = `${new Date(it.updated_at).toLocaleString()} · ${it.provider}`;
      const pin = document.createElement("button");
      pin.className = "history-item-pin";
      pin.type = "button";
      pin.tabIndex = -1;
      pin.title = it.pinned ? "고정 해제" : "고정";
      pin.appendChild(pinIcon(it.pinned));
      pin.addEventListener("click", async (e) => {
        e.stopPropagation();
        try {
          await invoke("history_pin", { id: it.id, pinned: !it.pinned });
        } catch (_) {
          // ignore; list is refreshed below
        }
        await refreshList();
        const same = findRow(it.id);
        if (same) same.focus();
        else search.focus();
      });
      const del = document.createElement("button");
      del.className = "history-item-delete";
      del.type = "button";
      del.tabIndex = -1;
      del.title = "삭제";
      del.textContent = "✕";
      del.addEventListener("click", async (e) => {
        e.stopPropagation();
        try {
          await invoke("history_delete", { id: it.id });
          opts.onDeleted?.(it.id);
        } catch (_) {
          // ignore; list is refreshed below
        }
        await refreshList();
        search.focus();
      });
      row.appendChild(title);
      row.appendChild(meta);
      row.appendChild(pin);
      row.appendChild(del);
      if (it.pinned && reorderable) {
        row.addEventListener("pointerdown", (e) => startPress(row, e));
        // A long touch would open the context menu.
        row.addEventListener("contextmenu", (e) => e.preventDefault());
      }
      row.addEventListener("click", () => openConversation(it.id));
      row.addEventListener("keydown", (e) => {
        if (e.target !== row) return;
        if (it.pinned && e.altKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
          e.preventDefault();
          if (reorderable) movePinned(row, e.key === "ArrowUp" ? -1 : 1);
        } else if (e.key === "Enter") {
          e.preventDefault();
          openConversation(it.id);
        } else if (e.key === "ArrowDown") {
          const next = row.nextElementSibling as HTMLElement | null;
          if (next) {
            e.preventDefault();
            next.focus();
          }
        } else if (e.key === "ArrowUp") {
          e.preventDefault();
          const prev = row.previousElementSibling as HTMLElement | null;
          if (prev) prev.focus();
          else search.focus();
        }
      });
      list.appendChild(row);
    });
  }

  function findRow(id: number) {
    return list.querySelector<HTMLElement>(`.history-item[data-id="${id}"]`);
  }

  function pinnedRows() {
    return Array.from(list.querySelectorAll<HTMLElement>(".history-item.pinned"));
  }

  function isPinnedRow(el: Element | null): el is HTMLElement {
    return !!el && el.classList.contains("pinned");
  }

  // Saves the order of the pinned rows as they are on screen.
  async function saveOrder(focusId: number | null) {
    const ids = pinnedRows().map((r) => Number(r.dataset.id));
    try {
      await invoke("history_reorder_pins", { ids });
    } catch (_) {
      // ignore; list is refreshed below
    }
    await refreshList();
    if (focusId !== null) findRow(focusId)?.focus();
  }

  // The neighbour is moved, not the row itself, so the row keeps the focus.
  function movePinned(row: HTMLElement, step: -1 | 1) {
    const other = step < 0 ? row.previousElementSibling : row.nextElementSibling;
    if (!isPinnedRow(other)) return;
    list.insertBefore(other, step < 0 ? row.nextSibling : row);
    row.scrollIntoView({ block: "nearest" });
    saveOrder(Number(row.dataset.id));
  }

  let drag: RowDrag | null = null;
  // The click that ends a drag must not open the conversation.
  let suppressClick = false;
  let suppressTimer = 0;

  function startPress(row: HTMLElement, e: PointerEvent) {
    if (drag || !e.isPrimary || e.button !== 0) return;
    if ((e.target as Element).closest("button")) return;
    if (pinnedRows().length < 2) return;
    const hold = e.pointerType === "mouse" ? HOLD_MOUSE_MS : HOLD_TOUCH_MS;
    drag = {
      row,
      pointerId: e.pointerId,
      x: e.clientX,
      y: e.clientY,
      timer: window.setTimeout(activateDrag, hold),
      frame: 0,
      touch: e.pointerType === "touch",
      active: false,
      original: [],
    };
    window.addEventListener("pointermove", onDragMove);
    window.addEventListener("pointerup", onDragEnd);
    window.addEventListener("pointercancel", onDragEnd);
  }

  function activateDrag() {
    if (!drag) return;
    const { row, pointerId } = drag;
    drag.active = true;
    drag.original = pinnedRows();
    try {
      row.setPointerCapture(pointerId);
    } catch (_) {
      // the pointer is already gone
    }
    row.classList.add("dragging");
    clearTimeout(suppressTimer);
    suppressClick = true;
    window.addEventListener("pointerup", releaseClick);
    window.addEventListener("pointercancel", releaseClick);
    window.addEventListener("keydown", onDragKey, true);
    if (drag.touch) navigator.vibrate?.(10);
    drag.frame = requestAnimationFrame(autoScroll);
  }

  // The click follows the release, on touch screens not at once.
  function releaseClick() {
    window.removeEventListener("pointerup", releaseClick);
    window.removeEventListener("pointercancel", releaseClick);
    suppressTimer = window.setTimeout(() => (suppressClick = false), 300);
  }

  // Ends the press or drag; returns it.
  function endDrag() {
    const ended = drag;
    if (!ended) return null;
    drag = null;
    clearTimeout(ended.timer);
    cancelAnimationFrame(ended.frame);
    ended.row.classList.remove("dragging");
    window.removeEventListener("pointermove", onDragMove);
    window.removeEventListener("pointerup", onDragEnd);
    window.removeEventListener("pointercancel", onDragEnd);
    window.removeEventListener("keydown", onDragKey, true);
    return ended;
  }

  // Ends it and puts the rows back.
  function cancelDrag() {
    const ended = endDrag();
    if (!ended?.active) return;
    const anchor = list.querySelector(".history-item:not(.pinned)");
    for (const r of ended.original) list.insertBefore(r, anchor);
  }

  function onDragMove(e: PointerEvent) {
    if (!drag || e.pointerId !== drag.pointerId) return;
    if (!drag.active) {
      // A scroll or a swipe, not a hold.
      if (Math.hypot(e.clientX - drag.x, e.clientY - drag.y) > HOLD_SLOP_PX) endDrag();
      return;
    }
    e.preventDefault();
    drag.y = e.clientY;
    moveDragged(drag.row, drag.y);
  }

  function onDragEnd(e: PointerEvent) {
    if (!drag || e.pointerId !== drag.pointerId) return;
    const ended = endDrag();
    if (!ended?.active) return;
    if (pinnedRows().every((r, i) => r === ended.original[i])) return;
    const focused = document.activeElement === ended.row;
    saveOrder(focused ? Number(ended.row.dataset.id) : null);
  }

  function onDragKey(e: KeyboardEvent) {
    if (e.key !== "Escape") return;
    // The panel stays open.
    e.preventDefault();
    e.stopImmediatePropagation();
    cancelDrag();
  }

  // Moves the other pinned rows past the dragged one (moving it would drop the capture).
  function moveDragged(row: HTMLElement, y: number) {
    const middle = (el: Element) => {
      const rect = el.getBoundingClientRect();
      return rect.top + rect.height / 2;
    };
    let other = row.previousElementSibling;
    while (isPinnedRow(other) && y < middle(other)) {
      list.insertBefore(other, row.nextSibling);
      other = row.previousElementSibling;
    }
    other = row.nextElementSibling;
    while (isPinnedRow(other) && y > middle(other)) {
      list.insertBefore(other, row);
      other = row.nextElementSibling;
    }
  }

  function autoScroll() {
    if (!drag) return;
    const rect = list.getBoundingClientRect();
    const step =
      drag.y < rect.top + EDGE_SCROLL_PX
        ? -EDGE_SCROLL_STEP
        : drag.y > rect.bottom - EDGE_SCROLL_PX
          ? EDGE_SCROLL_STEP
          : 0;
    if (step) {
      const before = list.scrollTop;
      list.scrollTop += step;
      if (list.scrollTop !== before) moveDragged(drag.row, drag.y);
    }
    drag.frame = requestAnimationFrame(autoScroll);
  }

  // There from the start and not passive: keeps a touch drag from scrolling the list.
  list.addEventListener(
    "touchmove",
    (e) => {
      if (drag?.active && e.cancelable) e.preventDefault();
    },
    { passive: false },
  );
  list.addEventListener("pointerdown", () => {
    if (!drag?.active) suppressClick = false;
  }, true);
  list.addEventListener(
    "click",
    (e) => {
      if (!suppressClick) return;
      e.preventDefault();
      e.stopPropagation();
    },
    true,
  );

  async function openConversation(id: number) {
    cancelDrag();
    const mine = ++navigation;
    const conv = await invoke<ConversationDetail>("history_get", { id });
    if (IS_WEB && mine !== navigation) return;
    viewing = conv;
    viewTitle.textContent = conv.title;
    viewBody.textContent = "";
    opts.renderConversation(viewBody, conv);
    panel.hidden = true;
    view.hidden = false;
    results.hidden = true;
    opts.onViewChange?.(conv);
  }

  async function showList() {
    navigation++;
    viewing = null;
    opts.onViewChange?.(null);
    view.hidden = true;
    viewBody.textContent = "";
    panel.hidden = false;
    results.hidden = true;
    await refreshList();
    // On the web this would open the on-screen keyboard.
    if (!IS_WEB) search.focus();
  }

  async function open() {
    opts.onOpen();
    search.value = "";
    await showList();
  }

  function close(silent = false) {
    cancelDrag();
    navigation++;
    viewing = null;
    opts.onViewChange?.(null);
    panel.hidden = true;
    view.hidden = true;
    viewBody.textContent = "";
    results.hidden = false;
    if (!silent) opts.onClose?.();
  }

  function isOpen() {
    return !panel.hidden || !view.hidden;
  }

  btn.addEventListener("click", () => {
    if (isOpen()) close();
    else open();
  });

  list.tabIndex = -1;

  search.addEventListener("keydown", (e) => {
    if (e.key !== "ArrowDown" || e.isComposing || e.keyCode === 229) return;
    if (e.ctrlKey || e.shiftKey || e.altKey || e.metaKey) return;
    const first = list.querySelector(".history-item") as HTMLElement | null;
    if (first) {
      e.preventDefault();
      first.focus();
    }
  });

  search.addEventListener("input", () => {
    clearTimeout(debounce);
    debounce = window.setTimeout(refreshList, 200);
  });

  exportBtn.addEventListener("click", async () => {
    if (!viewing) return;
    try {
      await saveConversationMarkdown(viewing);
    } catch (_) {
      // dialog or write failed; nothing to do
    }
  });

  deleteBtn.addEventListener("click", async () => {
    if (!viewing) return;
    if (!window.confirm("이 기록을 삭제할까요?")) return;
    const delId = viewing.id;
    await invoke("history_delete", { id: delId });
    opts.onDeleted?.(delId);
    await showList();
  });

  closeBtn.addEventListener("click", () => {
    showList();
  });

  return {
    toggle: () => (isOpen() ? close() : open()),
    close,
    isOpen,
    isViewing: () => !view.hidden,
    viewing: () => viewing,
    isListOpen: () => !panel.hidden,
    focusSearch: () => {
      if (!IS_WEB) search.focus();
    },
    open,
    showList,
  };
}
